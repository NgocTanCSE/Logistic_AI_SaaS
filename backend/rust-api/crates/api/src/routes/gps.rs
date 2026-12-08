//! Nhận điểm GPS từ thiết bị — thay `backend/gps-ingestion-service` (Go).
//!
//! Giữ nguyên hợp đồng hiện có:
//! - `POST /api/v1/gps/ingest` (gateway đang đổi path thành `/gps/batch`), xác
//!   thực bằng `GPS_AUTH_TOKEN` thay vì JWT người dùng;
//! - `GET /api/v1/gps` và `GET /api/v1/gps/health` cho health aggregation;
//! - UDP `:8091` (đổi bằng `UDP_PORT`, `0` để tắt) nhận JSON từng điểm.
//!
//! Khác bản Go ở chỗ **không** cần `DB_SCHEMA`: mỗi driver được tra tenant, rồi
//! mở transaction với `search_path` + `app.tenant_id` của tenant đó, nên RLS vẫn
//! áp dụng và một binary phục vụ được nhiều tenant.

use std::net::SocketAddr;

use axum::{
    extract::State,
    http::HeaderMap,
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::{error::ApiError, state::AppState};

use infra::DbTime;

/// Module này thay service Go nên **không** nằm trong hợp đồng Nest: gateway
/// chuyển thẳng `/api/v1/gps/ingest` vào đây.
pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/", get(health))
        .route("/health", get(health))
        .route("/ingest", post(gps_batch))
}

fn require_device_token(state: &AppState, headers: &HeaderMap) -> Result<(), ApiError> {
    let expected = state.config.gps_auth_token.as_deref().ok_or_else(|| {
        ApiError::Unavailable(
            "Chưa cấu hình GPS_AUTH_TOKEN nên không nhận được dữ liệu thiết bị.".to_string(),
        )
    })?;
    if let Some(value) = headers.get("authorization").and_then(|v| v.to_str().ok()) {
        if crate::auth::constant_time_eq(value, &format!("Bearer {expected}")) {
            return Ok(());
        }
    }
    Err(ApiError::Unauthorized)
}

async fn health() -> Json<Value> {
    Json(json!({ "status": "ok", "service": "gps-ingestion" }))
}

#[derive(Debug, Clone, Deserialize)]
struct GpsPoint {
    #[serde(rename = "driver_id", alias = "driverId", default)]
    driver_id: String,
    #[serde(rename = "trip_id", alias = "tripId", default)]
    trip_id: Option<String>,
    #[serde(default)]
    lat: f64,
    #[serde(default)]
    lng: f64,
    #[serde(default)]
    speed: Option<f64>,
    #[serde(default)]
    heading: Option<f64>,
    #[serde(rename = "is_offline_cached", alias = "isOfflineCached", default)]
    is_offline_cached: bool,
    #[serde(default)]
    timestamp: Option<DbTime>,
}

#[derive(Debug, Deserialize)]
struct BatchRequest {
    #[serde(default)]
    points: Vec<GpsPoint>,
}

/// Toạ độ hợp lệ và tốc độ không vô lý (>150 là nhiễu GPS, như bản Go).
/// Một điểm GPS hợp lệ.
///
/// `speed` phải trong `0..=150` km/h: chỉ chặn `> 150` thì `-500` (thiết bị lỗi
/// hoặc gói rác) vẫn được ghi và làm hỏng báo cáo quãng đường/tốc độ.
fn point_is_valid(point: &GpsPoint) -> bool {
    !point.driver_id.trim().is_empty()
        && (-90.0..=90.0).contains(&point.lat)
        && (-180.0..=180.0).contains(&point.lng)
        && point
            .speed
            .map(|speed| (0.0..=150.0).contains(&speed))
            .unwrap_or(true)
        && point
            .heading
            .map(|heading| (0.0..=360.0).contains(&heading))
            .unwrap_or(true)
}

async fn gps_batch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<BatchRequest>,
) -> Result<Json<Value>, ApiError> {
    require_device_token(&state, &headers)?;

    if body.points.is_empty() {
        return Ok(Json(json!({ "ok": true, "received": 0 })));
    }
    if body.points.len() > 5_000 {
        return Err(ApiError::BadRequest(
            "Tối đa 5.000 điểm mỗi lần gửi.".to_string(),
        ));
    }

    // Gom theo driver: mỗi driver thuộc đúng một tenant nên mỗi nhóm được ghi
    // trong một transaction có `search_path` + `app.tenant_id` tương ứng.
    let mut grouped: Vec<(String, Vec<&GpsPoint>)> = Vec::new();
    for point in &body.points {
        if !point_is_valid(point) {
            continue;
        }
        match grouped
            .iter_mut()
            .find(|(driver, _)| driver == &point.driver_id)
        {
            Some((_, points)) => points.push(point),
            None => grouped.push((point.driver_id.clone(), vec![point])),
        }
    }

    let mut accepted = 0_usize;
    let mut skipped = 0_usize;

    for (driver_id, points) in &grouped {
        let Some(target) = tenant_for_driver(&state.db, driver_id).await else {
            skipped += points.len();
            continue;
        };

        let mut tx = match open_tenant_tx(&state.db, &target).await {
            Ok(tx) => tx,
            Err(error) => {
                tracing::error!(%driver_id, error = %error, "gps: không mở được transaction tenant");
                skipped += points.len();
                continue;
            }
        };

        let mut written = 0_usize;
        let mut failure = None;
        for point in points {
            let at = point.timestamp.unwrap_or_else(DbTime::now);
            match insert_point(&mut tx, &point.driver_id, point, at).await {
                Ok(()) => written += 1,
                Err(error) => {
                    failure = Some(error);
                    break;
                }
            }
        }

        if let Some(error) = failure {
            tracing::error!(%driver_id, error = %error, "gps: ghi điểm thất bại");
            let _ = tx.rollback().await;
            skipped += points.len();
            continue;
        }

        // Vị trí mới nhất của tài xế — cùng transaction, không ghi nửa vời.
        if let Some(last) = points.last() {
            if let Err(error) = touch_driver_location(&mut tx, driver_id, last).await {
                tracing::error!(%driver_id, error = %error, "gps: cập nhật vị trí thất bại");
                let _ = tx.rollback().await;
                skipped += points.len();
                continue;
            }
        }

        if let Err(error) = tx.commit().await {
            tracing::error!(%driver_id, error = %error, "gps: commit thất bại");
            skipped += points.len();
            continue;
        }
        accepted += written;
    }

    Ok(Json(
        json!({ "ok": true, "received": accepted, "skipped": skipped }),
    ))
}

/// Tenant đích của một điểm GPS.
pub struct TenantTarget {
    pub tenant_id: String,
    pub schema: String,
}

/// Tra tenant của driver.
///
/// `drivers` nằm trong schema riêng của từng tenant và bật RLS, nên phải thử
/// từng schema khai báo ở bảng platform `Tenant`. Driver id là duy nhất toàn
/// cục nên dừng ở schema tìm thấy đầu tiên. Trả `None` khi driver không thuộc
/// tenant nào còn sống (không ghi rác vào schema khác).
pub async fn tenant_for_driver(pool: &PgPool, driver_id: &str) -> Option<TenantTarget> {
    find_tenant_for(pool, "drivers", "id", driver_id).await
}

/// Tra tenant sở hữu một dòng của bảng nghiệp vụ trong schema tenant.
///
/// Bảng nghiệp vụ bật RLS và nằm trong schema riêng của từng tenant, nên phải
/// thử từng schema khai báo ở bảng platform `Tenant`. Dùng cho dịch vụ ngoài
/// (thiết bị GPS, webhook) — nơi chưa có JWT để biết tenant trước.
pub async fn find_tenant_for(
    pool: &PgPool,
    table: &str,
    column: &str,
    value: &str,
) -> Option<TenantTarget> {
    use sqlx::Row;

    if value.trim().is_empty() {
        return None;
    }
    // `table`/`column` là hằng trong code, không lấy từ input; vẫn chặn ký tự
    // lạ để không ai vô tình truyền tham số động vào đây.
    let identifier_ok = |name: &str| {
        !name.is_empty()
            && name
                .chars()
                .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
    };
    if !identifier_ok(table) || !identifier_ok(column) {
        tracing::error!(%table, %column, "gps: tên bảng/cột không hợp lệ");
        return None;
    }

    let schemas: Vec<(String,)> =
        match sqlx::query_as(r#"SELECT "db_schema_name" FROM "Tenant" WHERE "deleted_at" IS NULL"#)
            .fetch_all(pool)
            .await
        {
            Ok(rows) => rows,
            Err(error) => {
                tracing::error!(error = %error, "service: không đọc được danh sách tenant");
                return None;
            }
        };

    // Tra tenant **phải** bật `bypass_rls`: đây là truy vấn trên danh sách schema
    // mà ta chưa biết tenant nào, nên không thể đặt `app.tenant_id` trước. Role
    // ứng dụng (`smartlogi_app`) là NOBYPASSRLS còn bảng nghiệp vụ `FORCE ROW
    // LEVEL SECURITY`, nên nếu để trống GUC thì `tenant_id = NULL` và **mọi**
    // schema trả 0 dòng — GPS và webhook lặng lẽ bỏ toàn bộ dữ liệu.
    //
    // Bản Go cũ tra tenant trong `withPlatform` (bypass) đúng như vậy. Cờ đặt
    // transaction-local nên không rò sang request khác qua pool.
    let mut tx = match pool.begin().await {
        Ok(tx) => tx,
        Err(error) => {
            tracing::error!(error = %error, "service: không mở được transaction tra tenant");
            return None;
        }
    };
    if let Err(error) = sqlx::query("SELECT set_config('app.bypass_rls', 'on', true)")
        .execute(&mut *tx)
        .await
    {
        tracing::error!(error = %error, "service: không bật được bypass_rls");
        let _ = tx.rollback().await;
        return None;
    }

    let mut found = None;
    for (schema,) in schemas {
        let Ok(schema) = infra::safe_schema_name(&schema) else {
            tracing::warn!(raw = %schema, "gps: bỏ qua schema không hợp lệ");
            continue;
        };

        let query =
            format!("SELECT tenant_id::text FROM \"{schema}\".{table} WHERE {column} = $1 LIMIT 1");
        match sqlx::query(&query)
            .bind(value)
            .fetch_optional(&mut *tx)
            .await
        {
            Ok(Some(row)) => {
                let tenant_id: String = row
                    .try_get::<String, _>("tenant_id")
                    .unwrap_or_else(|_| String::new());
                found = Some(TenantTarget { tenant_id, schema });
                break;
            }
            Ok(None) => continue,
            Err(error) => {
                // Schema chưa có bảng này (tenant mới provision một phần) là bình
                // thường; nhưng lỗi quyền/quá tải cần thấy được, không chỉ debug.
                tracing::warn!(%schema, error = %error, "gps: bỏ qua schema không đọc được");
                continue;
            }
        }
    }

    let _ = tx.rollback().await;
    found
}

/// Mở transaction đã ghim `search_path` + `app.tenant_id` cho một tenant.
pub async fn open_tenant_tx(
    pool: &PgPool,
    target: &TenantTarget,
) -> Result<sqlx::Transaction<'static, sqlx::Postgres>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    // `schema` đã qua `safe_schema_name` nên nội suy an toàn.
    sqlx::query(&format!(
        "SET LOCAL search_path TO \"{}\", public",
        target.schema
    ))
    .execute(&mut *tx)
    .await?;
    sqlx::query("SELECT set_config('app.tenant_id', $1, true)")
        .bind(&target.tenant_id)
        .execute(&mut *tx)
        .await?;
    Ok(tx)
}

async fn insert_point(
    tx: &mut sqlx::Transaction<'static, sqlx::Postgres>,
    driver_id: &str,
    point: &GpsPoint,
    at: DbTime,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO gps_tracking_logs \
           (id, driver_id, trip_id, lat, lng, speed, heading, is_offline_cached, \"timestamp\") \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(driver_id)
    .bind(point.trip_id.as_deref().filter(|value| !value.is_empty()))
    .bind(point.lat)
    .bind(point.lng)
    .bind(point.speed.unwrap_or(0.0))
    .bind(point.heading.unwrap_or(0.0))
    .bind(point.is_offline_cached)
    .bind(at)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn touch_driver_location(
    tx: &mut sqlx::Transaction<'static, sqlx::Postgres>,
    driver_id: &str,
    point: &GpsPoint,
) -> Result<(), sqlx::Error> {
    // Chỉ cập nhật khi mốc thời gian **mới hơn** mốc đang lưu.
    //
    // App tài xế flush bộ đệm offline: điểm cũ có thể tới sau điểm mới. Không có
    // điều kiện này thì `last_known_location` và `location_updated_at` nhảy về vị
    // trí cũ, bản đồ điều phối hiển thị sai và bộ lọc "gần nhất" tính sai.
    sqlx::query(
        // `last_known_location` là cột **geometry** (không phải geography), đúng
        // như gps.controller.ts của Nest dùng `ST_MakePoint` trần. Cast
        // `::geography` làm Postgres báo "column is of type geometry but
        // expression is of type geography" ⇒ mọi điểm GPS mất, `skipped` tăng.
        "UPDATE drivers SET last_known_location = \
           ST_SetSRID(ST_MakePoint($2, $3), 4326), \
           location_updated_at = $4, updated_at = now() \
         WHERE id = $1 AND (location_updated_at IS NULL OR location_updated_at < $4)",
    )
    .bind(driver_id)
    .bind(point.lng)
    .bind(point.lat)
    .bind(point.timestamp.unwrap_or_else(DbTime::now))
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Vòng lặp UDP: nhận JSON một điểm mỗi gói (như `processUDPPacket` của Go).
///
/// Chạy nền; lỗi từng gói chỉ log, không làm chết listener.
pub async fn run_udp_listener(state: AppState, port: u16) {
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    let socket = match tokio::net::UdpSocket::bind(addr).await {
        Ok(socket) => socket,
        Err(error) => {
            tracing::error!(%port, error = %error, "gps udp: không bind được cổng");
            return;
        }
    };
    tracing::info!(%port, "gps udp listener ready");

    // Kênh có trần + worker cố định thay vì `tokio::spawn` mỗi gói.
    //
    // UDP **không xác thực** (ai cũng gửi tới :8091, còn spoof được nguồn), và
    // mỗi gói lại quét toàn bộ schema tenant + mở transaction DB. Spawn vô hạn
    // thì flood 50k gói/giây sinh 50k task tranh pool `max_connections = 10`,
    // RAM tăng không giới hạn và API HTTP của mọi tenant bị treo. Bản Go dùng
    // worker pool `NumCPU` + channel 4096 (back-pressure); ở đây làm tương tự và
    // **bỏ gói khi hàng đợi đầy** — GPS chấp nhận mất mẫu hơn là sập hệ thống.
    const QUEUE_DEPTH: usize = 4096;
    const WORKERS: usize = 4;
    let (sender, receiver) = tokio::sync::mpsc::channel::<GpsPoint>(QUEUE_DEPTH);
    let receiver = std::sync::Arc::new(tokio::sync::Mutex::new(receiver));
    for _ in 0..WORKERS {
        let state = state.clone();
        let receiver = std::sync::Arc::clone(&receiver);
        tokio::spawn(async move {
            loop {
                let point = {
                    let mut guard = receiver.lock().await;
                    guard.recv().await
                };
                let Some(point) = point else { break };
                ingest_single(state.clone(), point).await;
            }
        });
    }

    let mut buffer = vec![0_u8; 4096];
    let mut dropped: u64 = 0;
    loop {
        let (size, _peer) = match socket.recv_from(&mut buffer).await {
            Ok(received) => received,
            Err(error) => {
                tracing::warn!(error = %error, "gps udp: lỗi đọc gói");
                continue;
            }
        };

        let point: GpsPoint = match serde_json::from_slice(&buffer[..size]) {
            Ok(point) => point,
            Err(_) => continue,
        };
        if !point_is_valid(&point) {
            continue;
        }

        // Gói UDP không mang JWT: chỉ ghi sau khi tra được tenant của driver.
        if sender.try_send(point).is_err() {
            dropped += 1;
            // Log thưa (mỗi 1000 gói bỏ) để không tự tạo lũ log.
            if dropped % 1000 == 1 {
                tracing::warn!(dropped, "gps udp: hàng đợi đầy, bỏ gói");
            }
        }
    }
}

async fn ingest_single(state: AppState, point: GpsPoint) {
    let Some(target) = tenant_for_driver(&state.db, &point.driver_id).await else {
        tracing::warn!(driver_id = %point.driver_id, "gps udp: driver chưa có tenant");
        return;
    };

    let mut tx = match open_tenant_tx(&state.db, &target).await {
        Ok(tx) => tx,
        Err(error) => {
            tracing::error!(error = %error, "gps udp: mở transaction lỗi");
            return;
        }
    };

    let at = point.timestamp.unwrap_or_else(DbTime::now);
    if let Err(error) = insert_point(&mut tx, &point.driver_id, &point, at).await {
        tracing::error!(error = %error, "gps udp: insert lỗi");
        let _ = tx.rollback().await;
        return;
    }
    if let Err(error) = touch_driver_location(&mut tx, &point.driver_id, &point).await {
        tracing::error!(error = %error, "gps udp: cập nhật vị trí lỗi");
        let _ = tx.rollback().await;
        return;
    }
    if let Err(error) = tx.commit().await {
        tracing::error!(error = %error, "gps udp: commit lỗi");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(driver: &str, lat: f64, lng: f64) -> GpsPoint {
        GpsPoint {
            driver_id: driver.to_string(),
            trip_id: None,
            lat,
            lng,
            speed: Some(30.0),
            heading: Some(90.0),
            is_offline_cached: false,
            timestamp: None,
        }
    }

    #[test]
    fn validates_coordinates_and_speed() {
        assert!(point_is_valid(&point("d1", 10.5, 106.7)));
        assert!(!point_is_valid(&point("d1", 91.0, 106.7)));
        assert!(!point_is_valid(&point("d1", 10.5, 181.0)));
        assert!(!point_is_valid(&point("", 10.5, 106.7)));

        let mut fast = point("d1", 10.5, 106.7);
        fast.speed = Some(151.0);
        assert!(!point_is_valid(&fast));
    }

    #[test]
    fn udp_payload_accepts_go_and_camel_case_shapes() {
        let snake: GpsPoint = serde_json::from_str(
            r#"{"driver_id":"d1","trip_id":"t1","lat":10.5,"lng":106.7,"speed":30,"heading":90}"#,
        )
        .expect("snake_case payload");
        assert_eq!(snake.driver_id, "d1");
        assert_eq!(snake.trip_id.as_deref(), Some("t1"));

        let camel: GpsPoint = serde_json::from_str(
            r#"{"driverId":"d2","lat":10.5,"lng":106.7,"isOfflineCached":true}"#,
        )
        .expect("camelCase payload");
        assert_eq!(camel.driver_id, "d2");
        assert!(camel.is_offline_cached);
    }

    #[test]
    fn empty_batch_is_accepted_by_shape() {
        let parsed: BatchRequest =
            serde_json::from_value(json!({ "points": [] })).expect("rỗng hợp lệ");
        assert!(parsed.points.is_empty());
    }
}
