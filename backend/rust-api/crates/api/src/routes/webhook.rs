// Copyright 2026 SmartLogi contributors

// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at

//     http://www.apache.org/licenses/LICENSE-2.0

// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Gửi webhook ra ngoài — thay `backend/webhook-service` (Go).
//!
//! Hợp đồng giữ nguyên để core-api/outbox không phải đổi:
//! - `POST /api/v1/inbound/webhooks/deliver` (`{id,url,event,secretToken,idempotencyKey,body}`)
//! - `GET  /api/v1/inbound/webhooks/status?id=...`
//! - `GET|POST /api/v1/inbound/webhooks/webhooks`, `GET|PUT|DELETE .../webhooks/{id}`
//! - `GET  /api/v1/inbound/webhooks/health`
//!
//! Bảo mật giữ như bản Go:
//! - `WEBHOOK_AUTH_TOKEN` so sánh constant-time; thiếu ⇒ 503, không mở cửa.
//! - Chặn SSRF: chỉ https (trừ khi `ALLOW_INSECURE_WEBHOOKS=true`), từ chối IP
//!   loopback/link-local/private và host dạng số thập phân/octal/hex.
//! - Mỗi lần gửi validate lại URL vì URL lấy từ DB có thể bị đổi sau khi tạo.
//! - Không theo redirect (redirect có thể trỏ vào địa chỉ nội bộ).
//!
//! Idempotency lưu trong PostgreSQL (`webhook_idempotency`, tạo idempotent
//! trong `bootstrap.rs`) để nhiều replica dùng chung; webhook gửi đi trong
//! `tokio::spawn` với backoff luỹ thừa 2^i giây, tối đa 5 lần; mỗi lần cập nhật
//! `webhook_deliveries`.

use std::{net::IpAddr, sync::Arc, time::Duration};

use axum::{
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{PgPool, Row};

use crate::{error::ApiError, state::AppState};

use infra::DbTime;

/// Module này thay service Go nên **không** nằm trong hợp đồng Nest: gateway
/// chuyển `/api/v1/inbound/webhooks/*` thẳng vào đây.
pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/health", get(health))
        .route("/deliver", post(deliver))
        .route("/status", get(status))
        .route("/webhooks", get(list_webhooks).post(create_webhook))
        .route(
            "/webhooks/{id}",
            get(webhook_detail)
                .put(update_webhook)
                .delete(delete_webhook),
        )
}

const MAX_RETRIES: u32 = 5;
const MAX_RESPONSE_BODY: usize = 64 * 1024;

fn require_service_token(state: &AppState, headers: &HeaderMap) -> Result<(), ApiError> {
    let expected = state.config.webhook_auth_token.as_deref().ok_or_else(|| {
        ApiError::Unavailable(
            "Chưa cấu hình WEBHOOK_AUTH_TOKEN nên không nhận được yêu cầu gửi webhook.".to_string(),
        )
    })?;
    let provided = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if crate::auth::constant_time_eq(provided, &format!("Bearer {expected}")) {
        Ok(())
    } else {
        Err(ApiError::Unauthorized)
    }
}

async fn health() -> Json<Value> {
    Json(json!({ "status": "ok", "service": "webhook-service" }))
}

#[derive(Debug, Clone, Deserialize)]
pub struct DeliveryRequest {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub event: String,
    #[serde(rename = "secretToken", default)]
    pub secret_token: String,
    #[serde(rename = "idempotencyKey", default)]
    pub idempotency_key: String,
    #[serde(default)]
    pub body: Value,
}

async fn deliver(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(mut request): Json<DeliveryRequest>,
) -> Result<Json<Value>, ApiError> {
    require_service_token(&state, &headers)?;

    if request.url.trim().is_empty() {
        return Err(ApiError::BadRequest("url là bắt buộc.".to_string()));
    }
    if request.event.trim().is_empty() {
        return Err(ApiError::BadRequest("event là bắt buộc.".to_string()));
    }
    // Cột `webhook_deliveries.event` là `varchar(100)` và gửi lên header
    // `X-Webhook-Event`; dài hơn hoặc chứa ký tự không ASCII làm INSERT lỗi
    // hoặc `reqwest` từ chối header ⇒ retry vô ích mà không ai biết lý do.
    if request.event.len() > 100 || !request.event.is_ascii() {
        return Err(ApiError::BadRequest(
            "event phải ≤ 100 ký tự ASCII.".to_string(),
        ));
    }
    if request.idempotency_key.len() > 255 || !request.idempotency_key.is_ascii() {
        return Err(ApiError::BadRequest(
            "idempotencyKey phải ≤ 255 ký tự ASCII.".to_string(),
        ));
    }

    // Chặn SSRF trước khi đưa vào hàng đợi.
    validate_url(&state.config, &request.url).await?;

    if request.id.trim().is_empty() {
        request.id = uuid::Uuid::new_v4().to_string();
    } else {
        // `save_delivery` bind `id`/`webhook_id` dạng `::uuid`; id không phải UUID
        // làm Postgres lỗi 22P02 ⇒ mất dòng trạng thái và caller vẫn thấy
        // "queued". Kiểm trước để nhận 400 rõ ràng.
        uuid::Uuid::parse_str(request.id.trim())
            .map_err(|_| ApiError::BadRequest("id phải là UUID.".to_string()))?;
    }
    let delivery_id = request.id.clone();
    let idempotency_scope = request.url.trim().to_string();

    // Giữ chỗ nguyên tử trong PostgreSQL: hai request cùng key tới đồng thời
    // (kể cả ở hai replica khác nhau) chỉ một cái đi tiếp.
    match state
        .reserve(&idempotency_scope, &request.idempotency_key)
        .await
    {
        Ok(true) => {}
        Ok(false) => {
            tracing::info!(key = %request.idempotency_key, "webhook: bỏ qua trùng khoá idempotency");
            return Ok(Json(json!({
                "ok": true,
                "message": "Webhook already delivered",
                "deliveryId": delivery_id,
                "duplicate": true,
            })));
        }
        Err(error) => {
            // Không giữ chỗ được ⇒ từ chối thay vì gửi trùng (fail-closed).
            tracing::error!(
                error = %error,
                key = %request.idempotency_key,
                "webhook: không giữ được khoá idempotency"
            );
            return Err(ApiError::Database(error));
        }
    }

    let shared = Arc::new(state.clone());
    tokio::spawn(async move {
        deliver_once(shared, request).await;
    });

    Ok(Json(json!({
        "ok": true,
        "message": "Webhook queued for delivery",
        "deliveryId": delivery_id,
    })))
}

/// Gửi webhook, ghi trạng thái sau mỗi lần thử.
async fn deliver_once(state: Arc<AppState>, request: DeliveryRequest) {
    let delivery_id = request.id.clone();
    let payload = serde_json::to_vec(&request.body).unwrap_or_else(|_| b"null".to_vec());

    let mut attempted_at = DbTime::now();
    save_delivery(
        &state.db,
        &DeliveryRow {
            id: &delivery_id,
            webhook_id: &request.id,
            url: &request.url,
            event: &request.event,
            status: "PENDING",
            attempts: 0,
            last_status_code: None,
            last_error: None,
            idempotency_key: &request.idempotency_key,
            created_at: DbTime::now(),
            last_attempted_at: attempted_at,
            completed_at: None,
        },
    )
    .await;

    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        // Không theo redirect: URL đích đã validate, redirect có thể trỏ nội bộ.
        .redirect(reqwest::redirect::Policy::none())
        .build()
    {
        Ok(client) => client,
        Err(error) => {
            tracing::error!(error = %error, "webhook: không tạo được HTTP client");
            return;
        }
    };

    for attempt in 1..=MAX_RETRIES {
        // Validate lại mỗi lần gửi: URL trong DB có thể đã bị sửa sau khi tạo.
        if let Err(error) = validate_url(&state.config, &request.url).await {
            tracing::error!(%delivery_id, error = %error, "webhook: URL bị từ chối");
            attempted_at = DbTime::now();
            save_delivery(
                &state.db,
                &DeliveryRow {
                    id: &delivery_id,
                    webhook_id: &request.id,
                    url: &request.url,
                    event: &request.event,
                    status: "FAILED",
                    attempts: attempt,
                    last_status_code: None,
                    last_error: Some(&format!("invalid url: {error}")),
                    idempotency_key: &request.idempotency_key,
                    created_at: attempted_at,
                    last_attempted_at: attempted_at,
                    completed_at: Some(attempted_at),
                },
            )
            .await;
            return;
        }

        let mut builder = client
            .post(&request.url)
            .header("Content-Type", "application/json")
            .header("X-Webhook-Event", &request.event)
            .header("X-Webhook-Delivery-Id", &delivery_id)
            .body(payload.clone());

        if !request.idempotency_key.is_empty() {
            builder = builder.header("Idempotency-Key", &request.idempotency_key);
        }

        if !request.secret_token.is_empty() {
            let signature = hmac_sha256_hex(&request.secret_token, &payload);
            builder = builder
                .header("X-Webhook-Signature", signature)
                .header("X-Webhook-Timestamp", DbTime::now().timestamp().to_string());
        }

        let result = builder.send().await;
        attempted_at = DbTime::now();

        match result {
            Ok(response) if response.status().is_success() => {
                let status_code = response.status().as_u16();
                drain(response).await;
                tracing::info!(%delivery_id, url = %request.url, status_code, "webhook: đã gửi");
                save_delivery(
                    &state.db,
                    &DeliveryRow {
                        id: &delivery_id,
                        webhook_id: &request.id,
                        url: &request.url,
                        event: &request.event,
                        status: "DELIVERED",
                        attempts: attempt,
                        last_status_code: Some(status_code),
                        last_error: None,
                        idempotency_key: &request.idempotency_key,
                        created_at: attempted_at,
                        last_attempted_at: attempted_at,
                        completed_at: Some(attempted_at),
                    },
                )
                .await;
                if let Err(error) = state
                    .mark(request.url.trim(), &request.idempotency_key)
                    .await
                {
                    tracing::warn!(
                        error = %error,
                        key = %request.idempotency_key,
                        "webhook: không đánh dấu được hoàn tất idempotency"
                    );
                }
                return;
            }
            Ok(response) => {
                let status_code = response.status().as_u16();
                let preview: String = drain(response).await.chars().take(512).collect();
                if !preview.trim().is_empty() {
                    tracing::warn!(%delivery_id, body = %preview, "webhook: phản hồi lỗi");
                }
                let message = format!(
                    "attempt {attempt}: {} ({})",
                    StatusCode::from_u16(status_code)
                        .map(|code| code.canonical_reason().unwrap_or("ERROR").to_string())
                        .unwrap_or_else(|_| "ERROR".to_string()),
                    String::new()
                );
                save_delivery(
                    &state.db,
                    &DeliveryRow {
                        id: &delivery_id,
                        webhook_id: &request.id,
                        url: &request.url,
                        event: &request.event,
                        status: "PENDING",
                        attempts: attempt,
                        last_status_code: Some(status_code),
                        last_error: Some(&message),
                        idempotency_key: &request.idempotency_key,
                        created_at: attempted_at,
                        last_attempted_at: attempted_at,
                        completed_at: None,
                    },
                )
                .await;
            }
            Err(error) => {
                let is_timeout = error.is_timeout();
                let message = format!("attempt {attempt}: ERROR ({error})");
                tracing::warn!(%delivery_id, %error, "webhook: gửi thất bại");
                save_delivery(
                    &state.db,
                    &DeliveryRow {
                        id: &delivery_id,
                        webhook_id: &request.id,
                        url: &request.url,
                        event: &request.event,
                        status: "PENDING",
                        attempts: attempt,
                        last_status_code: None,
                        last_error: Some(&message),
                        idempotency_key: &request.idempotency_key,
                        created_at: attempted_at,
                        last_attempted_at: attempted_at,
                        completed_at: None,
                    },
                )
                .await;
                let _ = is_timeout;
            }
        }

        if attempt < MAX_RETRIES {
            // Backoff 2^attempt giây + jitter tới 25%; bản Go cũng vậy.
            let base = 1_u64 << attempt;
            let jitter = pseudo_jitter(base);
            tracing::info!(%delivery_id, attempt, wait = base + jitter, "webhook: thử lại");
            tokio::time::sleep(Duration::from_secs(base + jitter)).await;
        }
    }

    tracing::error!(%delivery_id, "webhook: hết lượt thử");
    save_delivery(
        &state.db,
        &DeliveryRow {
            id: &delivery_id,
            webhook_id: &request.id,
            url: &request.url,
            event: &request.event,
            status: "FAILED",
            attempts: MAX_RETRIES,
            last_status_code: None,
            last_error: Some("hết số lần thử"),
            idempotency_key: &request.idempotency_key,
            created_at: attempted_at,
            last_attempted_at: attempted_at,
            completed_at: Some(DbTime::now()),
        },
    )
    .await;
}

/// Jitter 0..=base/4 giây, đủ để tránh đồng loạt khi nhiều webhook cùng lỗi.
fn pseudo_jitter(base: u64) -> u64 {
    let window = (base / 4).max(1);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|delta| delta.subsec_nanos() as u64)
        .unwrap_or(0);
    nanos % window
}

/// Gửi một webhook **ngay** (một lần, không retry) — dùng cho outbox.
///
/// Outbox đã tự lo retry/backoff, nên nếu hàm này retry nữa thì một event lỗi
/// sẽ bị gửi 5×5 lần. Validate URL vẫn bắt buộc mỗi lần gửi.
pub async fn send_now(
    state: &AppState,
    event: &str,
    url: &str,
    secret_token: &str,
    body: &Value,
) -> Result<(), ApiError> {
    validate_url(&state.config, url).await?;

    let payload = serde_json::to_vec(body)
        .map_err(|error| ApiError::BadRequest(format!("body không hợp lệ: {error}")))?;

    let delivery_id = uuid::Uuid::new_v4().to_string();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| ApiError::Internal(format!("không tạo được HTTP client: {error}")))?;

    let mut builder = client
        .post(url)
        .header("Content-Type", "application/json")
        .header("X-Webhook-Event", event)
        .header("X-Webhook-Delivery-Id", &delivery_id)
        .body(payload.clone());

    if !secret_token.is_empty() {
        builder = builder
            .header(
                "X-Webhook-Signature",
                hmac_sha256_hex(secret_token, &payload),
            )
            .header("X-Webhook-Timestamp", DbTime::now().timestamp().to_string());
    }

    match builder.send().await {
        Ok(response) if response.status().is_success() => {
            drain(response).await;
            Ok(())
        }
        Ok(response) => {
            let status = response.status();
            let preview: String = drain(response).await.chars().take(256).collect();
            Err(ApiError::Unavailable(format!(
                "webhook trả {status}: {preview}"
            )))
        }
        Err(error) => Err(ApiError::Unavailable(format!("webhook lỗi mạng: {error}"))),
    }
}

/// Đọc phần đầu body của response upstream, **dừng ở `MAX_RESPONSE_BODY`**.
///
/// Không dùng `response.bytes()`: nó tải **toàn bộ** body vào RAM rồi mới cắt,
/// nên một upstream trả `Content-Length` lớn (hoặc stream vô hạn) với timeout
/// 30s có thể nạp hàng GB và OOM cả tiến trình — làm chết API của mọi tenant.
/// Bản Go dùng `io.LimitReader` đúng cách này.
async fn drain(mut response: reqwest::Response) -> String {
    let mut buffer: Vec<u8> = Vec::with_capacity(MAX_RESPONSE_BODY.min(8 * 1024));
    // `Ok(None)` = hết body, `Err` = lỗi mạng giữa stream — cả hai dừng và trả
    // phần đã đọc được (không cần phân biệt: body chỉ để ghi log/phản hồi).
    while let Ok(Some(chunk)) = response.chunk().await {
        let room = MAX_RESPONSE_BODY.saturating_sub(buffer.len());
        if room == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..chunk.len().min(room)]);
    }
    String::from_utf8_lossy(&buffer).to_string()
}

fn hmac_sha256_hex(secret: &str, payload: &[u8]) -> String {
    use hmac::{Hmac, Mac};
    use sha2::Sha256;

    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC nhận mọi khoá");
    mac.update(payload);
    let bytes = mac.finalize().into_bytes();
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Chặn SSRF: chỉ https (hoặc http khi bật cờ nội bộ), host phải resolve ra IP
/// công khai.
pub async fn validate_url(config: &crate::config::Config, raw: &str) -> Result<(), ApiError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ApiError::BadRequest("url rỗng.".to_string()));
    }

    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|error| ApiError::BadRequest(format!("url không hợp lệ: {error}")))?;

    match parsed.scheme() {
        "https" => {}
        "http" if config.allow_insecure_webhooks => {}
        "http" => {
            return Err(ApiError::BadRequest(
                "chỉ cho phép https (đặt ALLOW_INSECURE_WEBHOOKS=true nếu thật sự cần http)."
                    .to_string(),
            ))
        }
        other => {
            return Err(ApiError::BadRequest(format!(
                "scheme {other:?} không được phép."
            )))
        }
    }

    let host = parsed
        .host_str()
        .ok_or_else(|| ApiError::BadRequest("url thiếu host.".to_string()))?
        .to_string();

    // Host dạng số thập phân/octal/hex (vd 2130706433, 0x7f000001) lách kiểm tra
    // theo tên miền, nên từ chối trước khi resolve.
    if host.parse::<u64>().is_ok() || host.starts_with("0x") || host.starts_with("0X") {
        return Err(ApiError::BadRequest(
            "host dạng số không được phép.".to_string(),
        ));
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        if !ip_is_public(ip) {
            return Err(ApiError::BadRequest(format!(
                "địa chỉ {ip} không được phép (mạng nội bộ/link-local)."
            )));
        }
    }

    let lookup = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::lookup_host((host.as_str(), parsed.port_or_known_default().unwrap_or(443))),
    )
    .await
    .map_err(|_| ApiError::BadRequest(format!("hết thời gian phân giải host {host:?}.")))?
    .map_err(|error| {
        ApiError::BadRequest(format!("không phân giải được host {host:?}: {error}"))
    })?;

    let mut any = false;
    for addr in lookup {
        any = true;
        if !ip_is_public(addr.ip()) {
            return Err(ApiError::BadRequest(format!(
                "địa chỉ {} không được phép (mạng nội bộ/link-local).",
                addr.ip()
            )));
        }
    }
    if !any {
        return Err(ApiError::BadRequest(format!(
            "host {host:?} không có địa chỉ IP."
        )));
    }

    Ok(())
}

fn ip_is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_broadcast()
                || v4.octets()[0] == 0)
        }
        IpAddr::V6(v6) => {
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                // fc00::/7 unique-local, fe80::/10 link-local
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
                // IPv4-mapped
                || v6.to_ipv4_mapped().map(|v4| !ip_is_public(IpAddr::V4(v4))).unwrap_or(false))
        }
    }
}

/// Một dòng `webhook_deliveries` cần ghi.
struct DeliveryRow<'a> {
    id: &'a str,
    webhook_id: &'a str,
    url: &'a str,
    event: &'a str,
    status: &'a str,
    attempts: u32,
    last_status_code: Option<u16>,
    last_error: Option<&'a str>,
    idempotency_key: &'a str,
    created_at: DbTime,
    last_attempted_at: DbTime,
    completed_at: Option<DbTime>,
}

async fn save_delivery(pool: &PgPool, row: &DeliveryRow<'_>) {
    let query = sqlx::query(
        "INSERT INTO webhook_deliveries \
           (id, webhook_id, url, event, status, attempts, max_retries, last_status_code, \
            last_error, idempotency_key, created_at, last_attempted_at, completed_at) \
         VALUES ($1::uuid, $2::uuid, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13) \
         ON CONFLICT (id) DO UPDATE SET \
           status = EXCLUDED.status, attempts = EXCLUDED.attempts, \
           last_status_code = EXCLUDED.last_status_code, last_error = EXCLUDED.last_error, \
           last_attempted_at = EXCLUDED.last_attempted_at, completed_at = EXCLUDED.completed_at",
    )
    .bind(row.id)
    .bind(row.webhook_id)
    .bind(row.url)
    .bind(row.event)
    .bind(row.status)
    .bind(row.attempts as i32)
    .bind(MAX_RETRIES as i32)
    .bind(row.last_status_code.map(i32::from))
    .bind(row.last_error)
    .bind(row.idempotency_key)
    .bind(row.created_at)
    .bind(row.last_attempted_at)
    .bind(row.completed_at);

    if let Err(error) = query.execute(pool).await {
        tracing::error!(error = %error, delivery_id = %row.id, "webhook: không ghi được trạng thái");
    }
}

#[derive(Debug, Deserialize)]
struct StatusQuery {
    #[serde(default)]
    id: String,
}

async fn status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<StatusQuery>,
) -> Result<Json<Value>, ApiError> {
    require_service_token(&state, &headers)?;
    if query.id.trim().is_empty() {
        return Err(ApiError::BadRequest("thiếu tham số id.".to_string()));
    }
    // `$1::uuid` với id không phải UUID làm Postgres trả 22P02 → 500. Kiểm trước
    // để người gõ sai nhận 400 đúng nghĩa, không phải "lỗi máy chủ".
    uuid::Uuid::parse_str(query.id.trim())
        .map_err(|_| ApiError::BadRequest("id phải là UUID.".to_string()))?;

    let row = sqlx::query(
        "SELECT id, webhook_id, url, event, status, attempts, max_retries, \
                COALESCE(last_status_code, 0) AS last_status_code, \
                COALESCE(last_error, '') AS last_error, \
                COALESCE(idempotency_key, '') AS idempotency_key, \
                created_at, COALESCE(last_attempted_at, created_at) AS last_attempted_at, \
                completed_at \
         FROM webhook_deliveries WHERE id = $1::uuid LIMIT 1",
    )
    .bind(&query.id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Database)?;

    let Some(row) = row else {
        return Err(ApiError::NotFound);
    };

    Ok(Json(json!({
        "id": row.try_get::<uuid::Uuid, _>("id").map(|value| value.to_string())?,
        "webhook_id": row.try_get::<uuid::Uuid, _>("webhook_id").map(|value| value.to_string())?,
        "url": row.try_get::<String, _>("url")?,
        "event": row.try_get::<String, _>("event")?,
        "status": row.try_get::<String, _>("status")?,
        "attempts": row.try_get::<i32, _>("attempts")?,
        "max_retries": row.try_get::<i32, _>("max_retries")?,
        "last_status_code": row.try_get::<i32, _>("last_status_code")?,
        "last_error": row.try_get::<String, _>("last_error")?,
        "idempotency_key": row.try_get::<String, _>("idempotency_key")?,
        "created_at": row.try_get::<DbTime, _>("created_at")?,
        "last_attempted_at": row.try_get::<DbTime, _>("last_attempted_at")?,
        "completed_at": row.try_get::<Option<DbTime>, _>("completed_at")?,
    })))
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Webhook {
    #[serde(default)]
    pub id: String,
    #[serde(rename = "clientId", default)]
    pub client_id: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub events: Vec<String>,
    #[serde(rename = "secretToken", default)]
    pub secret_token: Option<String>,
    #[serde(rename = "createdAt", skip_serializing_if = "Option::is_none")]
    pub created_at: Option<DbTime>,
    #[serde(rename = "updatedAt", skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<DbTime>,
}

async fn list_webhooks(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    require_service_token(&state, &headers)?;

    // Danh sách xuyên tenant: mọi bản ghi nằm ở `public.client_webhooks` và
    // bật FORCE ROW LEVEL SECURITY. Service nội bộ không có `app.tenant_id`
    // nên đọc trong transaction bypass ngắn (transaction-local).
    let mut tx = state.db.begin().await.map_err(ApiError::Database)?;
    sqlx::query("SELECT set_config('app.bypass_rls', 'on', true)")
        .execute(&mut *tx)
        .await
        .map_err(ApiError::Database)?;

    let rows = sqlx::query(
        "SELECT id, client_id, url, events, secret_token, created_at, updated_at \
         FROM public.client_webhooks \
         WHERE is_active AND deleted_at IS NULL ORDER BY created_at DESC",
    )
    .fetch_all(&mut *tx)
    .await
    .map_err(ApiError::Database)?;
    let _ = tx.rollback().await;

    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        items.push(
            serde_json::to_value(row_to_webhook(&row)?)
                .map_err(|error| ApiError::Internal(error.to_string()))?,
        );
    }
    Ok(Json(Value::Array(items)))
}

fn row_to_webhook(row: &sqlx::postgres::PgRow) -> Result<Webhook, ApiError> {
    let events: String = row.try_get("events").unwrap_or_else(|_| "[]".to_string());
    Ok(Webhook {
        id: row.try_get("id")?,
        client_id: row.try_get("client_id")?,
        url: row.try_get("url")?,
        events: serde_json::from_str(&events).unwrap_or_default(),
        secret_token: row.try_get("secret_token").ok(),
        created_at: row.try_get("created_at").ok(),
        updated_at: row.try_get("updated_at").ok(),
    })
}

async fn create_webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(mut body): Json<Webhook>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    require_service_token(&state, &headers)?;

    if body.client_id.trim().is_empty() || body.url.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "clientId và url là bắt buộc.".to_string(),
        ));
    }
    // Cùng lớp lỗi SSRF với /deliver: không lưu URL trỏ vào mạng nội bộ.
    validate_url(&state.config, &body.url).await?;

    if body.id.trim().is_empty() {
        body.id = uuid::Uuid::new_v4().to_string();
    }
    let now = DbTime::now();
    body.created_at = Some(now);
    body.updated_at = Some(now);

    let events = serde_json::to_string(&body.events).unwrap_or_else(|_| "[]".to_string());

    // Tenant suy ra từ chính client trong `public` + RLS, không tin giá trị FE gửi.
    // `client_webhooks` bật FORCE RLS nên ghi qua transaction đã ghim
    // `search_path` + `app.tenant_id`.
    let target = crate::routes::gps::find_tenant_for(&state.db, "clients", "id", &body.client_id)
        .await
        .ok_or_else(|| ApiError::NotFound)?;

    let mut tx = crate::routes::gps::open_tenant_tx(&state.db, &target)
        .await
        .map_err(ApiError::Database)?;

    sqlx::query(
        "INSERT INTO client_webhooks \
           (id, client_id, url, events, secret_token, is_active, created_at, updated_at, tenant_id) \
         VALUES ($1, $2, $3, $4, $5, true, $6, $7, $8)",
    )
    .bind(&body.id)
    .bind(&body.client_id)
    .bind(&body.url)
    .bind(&events)
    .bind(body.secret_token.as_deref())
    .bind(now)
    .bind(now)
    .bind(&target.tenant_id)
    .execute(&mut *tx)
    .await
    .map_err(ApiError::Database)?;

    tx.commit().await.map_err(ApiError::Database)?;

    Ok((
        StatusCode::CREATED,
        Json(serde_json::to_value(body).map_err(|error| ApiError::Internal(error.to_string()))?),
    ))
}

async fn webhook_detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<Value>, ApiError> {
    require_service_token(&state, &headers)?;

    let target = crate::routes::gps::find_tenant_for(&state.db, "client_webhooks", "id", &id)
        .await
        .ok_or(ApiError::NotFound)?;

    let mut tx = crate::routes::gps::open_tenant_tx(&state.db, &target)
        .await
        .map_err(ApiError::Database)?;

    let row = sqlx::query(
        r#"SELECT id, client_id, url, events, secret_token, created_at, updated_at
           FROM client_webhooks WHERE id = $1 LIMIT 1"#,
    )
    .bind(&id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(ApiError::Database)?;

    let Some(row) = row else {
        return Err(ApiError::NotFound);
    };
    let _ = tx.rollback().await;
    Ok(Json(
        serde_json::to_value(row_to_webhook(&row)?)
            .map_err(|error| ApiError::Internal(error.to_string()))?,
    ))
}

async fn update_webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(mut body): Json<Webhook>,
) -> Result<Json<Value>, ApiError> {
    require_service_token(&state, &headers)?;

    if !body.url.trim().is_empty() {
        // Chặn đổi URL sang địa chỉ nội bộ (SSRF) ngay khi cập nhật.
        validate_url(&state.config, &body.url).await?;
    }

    let now = DbTime::now();
    // Chỉ ghi đè `events` khi body thật sự gửi danh sách mới. PUT chỉ có `url`
    // (patch từng phần như Nest cho phép) mà vẫn `events = $2` sẽ **xoá sạch**
    // danh sách sự kiện ⇒ webhook chết im lặng.
    let events = if body.events.is_empty() {
        None
    } else {
        Some(serde_json::to_string(&body.events).unwrap_or_else(|_| "[]".to_string()))
    };

    let target = crate::routes::gps::find_tenant_for(&state.db, "client_webhooks", "id", &id)
        .await
        .ok_or(ApiError::NotFound)?;

    let mut tx = crate::routes::gps::open_tenant_tx(&state.db, &target)
        .await
        .map_err(ApiError::Database)?;

    let result = sqlx::query(
        "UPDATE client_webhooks SET \
           url = COALESCE(NULLIF($1, ''), url), events = COALESCE($2, events), \
           secret_token = COALESCE($3, secret_token), updated_at = $4 \
         WHERE id = $5",
    )
    .bind(&body.url)
    .bind(&events)
    .bind(body.secret_token.as_deref())
    .bind(now)
    .bind(&id)
    .execute(&mut *tx)
    .await
    .map_err(ApiError::Database)?;

    if result.rows_affected() == 0 {
        let _ = tx.rollback().await;
        return Err(ApiError::NotFound);
    }
    tx.commit().await.map_err(ApiError::Database)?;

    body.id = id;
    body.updated_at = Some(now);
    Ok(Json(
        serde_json::to_value(body).map_err(|error| ApiError::Internal(error.to_string()))?,
    ))
}

async fn delete_webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<Value>, ApiError> {
    require_service_token(&state, &headers)?;

    let target = crate::routes::gps::find_tenant_for(&state.db, "client_webhooks", "id", &id)
        .await
        .ok_or(ApiError::NotFound)?;

    let mut tx = crate::routes::gps::open_tenant_tx(&state.db, &target)
        .await
        .map_err(ApiError::Database)?;

    let result = sqlx::query("DELETE FROM client_webhooks WHERE id = $1")
        .bind(&id)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::Database)?;

    if result.rows_affected() == 0 {
        let _ = tx.rollback().await;
        return Err(ApiError::NotFound);
    }
    tx.commit().await.map_err(ApiError::Database)?;
    Ok(Json(json!({ "deleted": true })))
}

/// Sổ idempotency của webhook lưu trong PostgreSQL.
///
/// Struct không giữ state trong RAM; mọi thao tác nhận `&PgPool` để hai replica
/// dùng chung một nguồn sự thật. `scope` khoá theo URL đích (cùng key gửi tới
/// hai đích khác nhau không chặn nhau); TTL 24 giờ khớp bản in-memory cũ.
#[derive(Debug, Default, Clone, Copy)]
pub struct Idempotency;

impl Idempotency {
    /// Thời hạn một khoá idempotency có hiệu lực.
    pub const TTL_HOURS: i64 = 24;

    pub const fn new() -> Self {
        Self
    }

    /// Kiểm một khoá còn hiệu lực chưa — **không** giữ chỗ (chẩn đoán/test).
    #[cfg(test)]
    pub async fn check(&self, pool: &PgPool, scope: &str, key: &str) -> Result<bool, sqlx::Error> {
        if key.is_empty() {
            return Ok(false);
        }
        let found: Option<String> = sqlx::query_scalar(
            "SELECT idempotency_key FROM public.webhook_idempotency \
              WHERE scope = $1 AND idempotency_key = $2 AND expires_at > now() LIMIT 1",
        )
        .bind(scope)
        .bind(key)
        .fetch_optional(pool)
        .await?;
        Ok(found.is_some())
    }

    pub async fn mark(&self, pool: &PgPool, scope: &str, key: &str) -> Result<(), sqlx::Error> {
        if key.is_empty() {
            return Ok(());
        }
        sqlx::query(
            "UPDATE public.webhook_idempotency SET completed_at = now() \
              WHERE scope = $1 AND idempotency_key = $2",
        )
        .bind(scope)
        .bind(key)
        .execute(pool)
        .await?;
        Ok(())
    }

    /// Giữ chỗ **nguyên tử** cho một `idempotencyKey` bằng một câu upsert:
    /// - key rỗng luôn trả `true` (không chặn);
    /// - chưa có khoá ⇒ insert và trả `true`;
    /// - khoá còn hạn ⇒ conflict không update, trả `false`;
    /// - khoá hết hạn ⇒ update làm mới và trả `true`;
    /// - đồng thời dọn các khoá đã hết hạn (theo index `expires_at`).
    pub async fn reserve(
        &self,
        pool: &PgPool,
        scope: &str,
        key: &str,
    ) -> Result<bool, sqlx::Error> {
        if key.is_empty() {
            return Ok(true);
        }
        let row: Option<String> = sqlx::query_scalar(
            r#"WITH pruned AS (
                 DELETE FROM public.webhook_idempotency
                  WHERE expires_at <= now()
                    AND NOT (scope = $1 AND idempotency_key = $2)
               )
               INSERT INTO public.webhook_idempotency
                 (scope, idempotency_key, reserved_at, expires_at)
               VALUES ($1, $2, now(), now() + ($3::bigint * interval '1 hour'))
               ON CONFLICT (scope, idempotency_key) DO UPDATE SET
                 reserved_at = now(),
                 completed_at = NULL,
                 expires_at = EXCLUDED.expires_at
               WHERE public.webhook_idempotency.expires_at <= now()
               RETURNING idempotency_key"#,
        )
        .bind(scope)
        .bind(key)
        .bind(Self::TTL_HOURS)
        .fetch_optional(pool)
        .await?;
        Ok(row.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn empty_idempotency_key_never_blocks() {
        // Key rỗng trả ngay trước khi chạm DB (pool không cần kết nối được).
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgresql://user:pass@127.0.0.1:1/nope")
            .expect("DSN hợp lệ");
        let store = Idempotency::new();
        assert!(store
            .reserve(&pool, "https://example.com/hook", "")
            .await
            .expect("key rỗng không gọi DB"));
        store
            .mark(&pool, "https://example.com/hook", "")
            .await
            .expect("mark key rỗng là no-op");
    }

    #[test]
    fn reserve_sql_is_atomic_and_expires() {
        let source = include_str!("webhook.rs");
        let body = source
            .split_once("pub async fn reserve(")
            .map(|(_, rest)| rest)
            .map(|rest| rest.split("#[cfg(test)]").next().unwrap_or(rest))
            .unwrap_or_default();
        assert!(body.contains("INSERT INTO public.webhook_idempotency"));
        assert!(body.contains("ON CONFLICT (scope, idempotency_key) DO UPDATE"));
        assert!(body.contains("expires_at <= now()"));
        assert!(body.contains("DELETE FROM public.webhook_idempotency"));
        assert!(body.contains("TTL_HOURS"));
    }

    /// Test tích hợp DB thật (chạy khi đặt `TEST_DATABASE_URL`): trùng key bị
    /// chặn, key khác đi tiếp, hết TTL dùng lại được, chưa hết TTL vẫn chặn.
    #[tokio::test]
    async fn idempotency_reserve_is_scoped_atomic_and_expires_in_db() {
        let Ok(url) = std::env::var("TEST_DATABASE_URL") else {
            eprintln!("bỏ qua test DB: thiếu TEST_DATABASE_URL");
            return;
        };
        let pool = PgPool::connect(&url).await.expect("kết nối test DB");
        crate::bootstrap::ensure_platform_tables(&pool)
            .await
            .expect("tạo bảng platform");

        let scope = format!("https://example.com/test-{}", uuid::Uuid::new_v4());
        let key = format!("key-{}", uuid::Uuid::new_v4());
        let store = Idempotency::new();

        assert!(!store.check(&pool, &scope, &key).await.unwrap());
        assert!(
            store.reserve(&pool, &scope, &key).await.unwrap(),
            "lần đầu phải được giữ chỗ"
        );
        assert!(
            !store.reserve(&pool, &scope, &key).await.unwrap(),
            "lần hai cùng khoá phải bị từ chối"
        );
        assert!(store.check(&pool, &scope, &key).await.unwrap());
        assert!(
            store.reserve(&pool, &scope, "other-key").await.unwrap(),
            "khoá khác vẫn đi tiếp"
        );
        assert!(
            store
                .reserve(&pool, "https://example.com/other-scope", &key)
                .await
                .unwrap(),
            "cùng key khác đích không chặn"
        );
        assert!(store.reserve(&pool, &scope, "").await.unwrap());

        store.mark(&pool, &scope, &key).await.unwrap();
        let completed: Option<DbTime> = sqlx::query_scalar(
            "SELECT completed_at FROM public.webhook_idempotency \
              WHERE scope = $1 AND idempotency_key = $2",
        )
        .bind(&scope)
        .bind(&key)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(completed.is_some(), "mark phải ghi completed_at");

        // Hạ expires_at về quá khứ: khoá hết hạn phải được giữ chỗ lại.
        sqlx::query(
            "UPDATE public.webhook_idempotency SET expires_at = now() - interval '1 second' \
              WHERE scope = $1 AND idempotency_key = $2",
        )
        .bind(&scope)
        .bind(&key)
        .execute(&pool)
        .await
        .unwrap();
        assert!(!store.check(&pool, &scope, &key).await.unwrap());
        assert!(
            store.reserve(&pool, &scope, &key).await.unwrap(),
            "sau TTL phải gửi lại được"
        );
        assert!(
            !store.reserve(&pool, &scope, &key).await.unwrap(),
            "sau khi giữ chỗ lại thì vẫn chặn trong TTL mới"
        );

        let _ = sqlx::query("DELETE FROM public.webhook_idempotency WHERE scope = $1")
            .bind(&scope)
            .execute(&pool)
            .await;
        pool.close().await;
    }

    #[test]
    fn hmac_signature_is_stable_hex() {
        let signature = hmac_sha256_hex("secret", b"{\"a\":1}");
        assert_eq!(signature.len(), 64);
        assert!(signature.chars().all(|ch| ch.is_ascii_hexdigit()));
        assert_eq!(signature, hmac_sha256_hex("secret", b"{\"a\":1}"));
        assert_ne!(signature, hmac_sha256_hex("other", b"{\"a\":1}"));
    }

    fn config(allow_insecure: bool) -> crate::config::Config {
        crate::config::Config {
            app_env: "test".to_string(),
            port: 0,
            database_url: "postgres://user:pass@127.0.0.1:5432/smartlogi".to_string(),
            db_max_connections: 1,
            jwt_secret: "test-only-secret-at-least-32-characters".to_string(),
            jwt_refresh_secret: "test-only-refresh-at-least-32-chars".to_string(),
            allowed_origins: Vec::new(),
            request_timeout_secs: 30,
            google_client_id: None,
            stripe_secret_key: None,
            stripe_webhook_secret: None,
            static_dir: None,
            s3_endpoint: None,
            s3_bucket: None,
            s3_region: None,
            s3_access_key: None,
            s3_secret_key: None,
            gps_auth_token: None,
            gps_udp_port: 0,
            webhook_auth_token: None,
            allow_insecure_webhooks: allow_insecure,
            ai_api_key: None,
        }
    }

    #[tokio::test]
    async fn rejects_loopback_private_and_numeric_hosts() {
        let cfg = config(true);
        for url in [
            "http://127.0.0.1/hook",
            "http://localhost:8092/hook",
            "http://10.0.0.5/hook",
            "http://192.168.1.10/hook",
            "http://169.254.169.254/latest/meta-data",
            "http://2130706433/hook",
            "http://0x7f000001/hook",
            "ftp://example.com/hook",
            "not-a-url",
        ] {
            assert!(
                validate_url(&cfg, url).await.is_err(),
                "URL phải bị từ chối: {url}"
            );
        }
    }

    #[tokio::test]
    async fn http_requires_the_insecure_flag() {
        let strict = config(false);
        assert!(validate_url(&strict, "http://example.com/hook")
            .await
            .is_err());
    }

    #[test]
    fn public_ip_filter_allows_routable_only() {
        use std::net::Ipv4Addr;
        assert!(ip_is_public(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8))));
        assert!(!ip_is_public(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))));
        assert!(!ip_is_public(IpAddr::V4(Ipv4Addr::new(192, 168, 0, 1))));
        assert!(!ip_is_public(IpAddr::V4(Ipv4Addr::new(172, 16, 0, 1))));
        assert!(!ip_is_public(IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254))));
    }
}
