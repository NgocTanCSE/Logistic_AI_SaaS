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

//! Thông báo, webhook ra ngoài (đăng ký + nhận), API key, metrics, health/ready.
//!
//! - `POST /notifications/send`: chặn `WEBHOOK` (SSRF vào mạng nội bộ/metadata
//!   cloud); 3 kênh EMAIL/SMS/PUSH gửi thật qua `notify_transport` theo provider
//!   cấu hình trong env, thiếu cấu hình/provider lỗi trả 503 kèm lý do thay vì
//!   báo "đã gửi" giả.
//! - Tạo/sửa/xoá webhook và gửi thông báo đều ghi audit trong transaction
//!   tenant; audit không bao giờ chứa `secret_token` của webhook.
//! - `POST /webhooks/stripe` cần verify chữ ký Stripe (HMAC) và raw body.

use axum::{
    extract::{Path, State},
    routing::{get, post, put},
    Json, Router,
};
use domain::Permission;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{Postgres, Transaction};

use crate::{
    auth::AuthUser,
    error::ApiError,
    routes::{
        audit::{self, Entry},
        net::ClientIp,
        support::{guard, iso, opt_iso, tx_of},
    },
    state::AppState,
};

use infra::{DbTime, TenantTx};

pub const PUBLIC_PATHS: &[&str] = &[];

pub const PROTECTED_PATHS: &[&str] = &[
    "GET /api/v1/notifications",
    "GET /api/v1/notifications/unread-count",
    "PUT /api/v1/notifications/read",
    "PUT /api/v1/notifications/read-all",
    "POST /api/v1/notifications/send",
    "GET /api/v1/webhooks",
    "POST /api/v1/webhooks",
    "PATCH /api/v1/webhooks/{id}",
    "DELETE /api/v1/webhooks/{id}",
    "GET /api/v1/metrics",
    "GET /api/v1/health/ready",
];

pub fn public_router() -> Router<AppState> {
    Router::new()
}

pub fn protected_router() -> Router<AppState> {
    Router::new()
        .route("/notifications", get(list_notifications))
        .route("/notifications/unread-count", get(unread_count))
        .route("/notifications/read", put(mark_read))
        .route("/notifications/read-all", put(mark_all_read))
        .route("/notifications/send", post(send_notification))
        .route("/webhooks", get(list_webhooks).post(create_webhook))
        .route(
            "/webhooks/{id}",
            axum::routing::patch(update_webhook).delete(remove_webhook),
        )
        .route("/metrics", get(metrics))
        .route("/health/ready", get(health_ready))
}

async fn ctx(
    tx: &TenantTx,
) -> Result<tokio::sync::MutexGuard<'_, Option<Transaction<'static, Postgres>>>, ApiError> {
    guard(tx).await
}

// ---------------------------------------------------------------------------
// Notifications
// ---------------------------------------------------------------------------

/// `(id, type, title, body, channel, priority, entity_type, entity_id,
/// is_read, read_at, created_at)`.
#[allow(clippy::type_complexity)]
type NotificationRow = (
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    bool,
    Option<DbTime>,
    DbTime,
);

fn notification_json(row: &NotificationRow) -> Value {
    json!({
        "id": row.0,
        "type": row.1,
        "title": row.2,
        "body": row.3,
        "channel": row.4,
        "priority": row.5,
        "entityType": row.6,
        "entityId": row.7,
        "isRead": row.8,
        "readAt": opt_iso(row.9),
        "createdAt": iso(row.10),
    })
}

const NOTIFICATION_SELECT: &str = "id, \"type\", title, body, channel, priority, \
     entity_type, entity_id, is_read, read_at, created_at";

async fn list_notifications(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let rows: Vec<NotificationRow> = sqlx::query_as(&format!(
        "SELECT {NOTIFICATION_SELECT} FROM notifications WHERE user_id = $1 \
         ORDER BY created_at DESC LIMIT 50"
    ))
    .bind(&user.0.sub)
    .fetch_all(&mut **tx)
    .await?;

    Ok(Json(json!({
        "ok": true,
        "data": rows.iter().map(notification_json).collect::<Vec<_>>(),
    })))
}

async fn unread_count(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM notifications WHERE user_id = $1 AND NOT is_read")
            .bind(&user.0.sub)
            .fetch_one(&mut **tx)
            .await?;

    Ok(Json(json!({ "ok": true, "count": count })))
}

#[derive(Debug, Deserialize)]
struct MarkReadBody {
    #[serde(rename = "notificationIds", default)]
    notification_ids: Vec<String>,
}

async fn mark_read(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<MarkReadBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["oms", "wms", "pack", "tms", "fin", "customer", "driver"])?;
    if body.notification_ids.is_empty() {
        return Err(ApiError::BadRequest(
            "notificationIds array is required".to_string(),
        ));
    }
    if body.notification_ids.len() > 200 {
        return Err(ApiError::BadRequest(
            "Tối đa 200 thông báo mỗi lần.".to_string(),
        ));
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    // Lọc `user_id` để không đánh dấu hộ thông báo của người khác.
    let result = sqlx::query(
        "UPDATE notifications SET is_read = true, read_at = now() \
         WHERE id = ANY($1) AND user_id = $2 AND NOT is_read",
    )
    .bind(&body.notification_ids)
    .bind(&user.0.sub)
    .execute(&mut **tx)
    .await?;

    Ok(Json(json!({
        "ok": true,
        "message": format!("Marked {} notifications as read", result.rows_affected()),
    })))
}

async fn mark_all_read(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["oms", "wms", "pack", "tms", "fin", "customer", "driver"])?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let result = sqlx::query(
        "UPDATE notifications SET is_read = true, read_at = now() \
         WHERE user_id = $1 AND NOT is_read",
    )
    .bind(&user.0.sub)
    .execute(&mut **tx)
    .await?;

    Ok(Json(json!({
        "ok": true,
        "message": format!("Marked {} notifications as read", result.rows_affected()),
    })))
}

async fn send_notification(
    State(state): State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["oms", "wms", "pack", "tms", "fin", "customer", "driver"])?;
    user.require(Permission::NotificationsRead)?;

    // Webhook nhận URL tuỳ ý từ body là SSRF vào mạng nội bộ / metadata cloud.
    // Webhook nghiệp vụ đi qua webhook-service + outbox.
    if body
        .get("type")
        .and_then(Value::as_str)
        .map(|kind| kind.trim().eq_ignore_ascii_case("WEBHOOK"))
        .unwrap_or(false)
    {
        return Err(ApiError::BadRequest(
            "Webhook được gửi qua webhook-service, không nhận URL tuỳ ý ở endpoint này."
                .to_string(),
        ));
    }

    let delivery = crate::notify_transport::from_body(&body)?;
    // Gửi thật qua provider đã cấu hình. Lỗi mạng/HTTP trả 503 kèm chi tiết:
    // người vận hành phải phân biệt được "đã gửi" và "chưa gửi".
    crate::notify_transport::deliver(&state.config, &delivery).await?;

    let mut guard = ctx(&tx).await?;
    let dbtx = tx_of(&mut guard)?;
    audit::record(
        dbtx,
        Entry::new(&user, &ip, "NOTIFICATION_SENT", "Notification").with_new(json!({
            "channel": delivery.kind.as_str(),
            "to": &delivery.to,
            "subject": &delivery.subject,
        })),
    )
    .await?;

    Ok(Json(json!({
        "ok": true,
        "channel": delivery.kind.as_str(),
        "to": delivery.to,
        "message": format!("Đã gửi {} tới {}.", delivery.kind.as_str(), delivery.to),
    })))
}

// ---------------------------------------------------------------------------
// Webhook đăng ký
// ---------------------------------------------------------------------------

/// `(id, client_id, client_name, url, events, is_active, created_at, updated_at)`.
#[allow(clippy::type_complexity)]
type WebhookRow = (
    String,
    String,
    Option<String>,
    String,
    // `client_webhooks.events` là `text` chứa JSON mảng (schema.prisma khai
    // `events String`), **không** phải `text[]`. Decode thành `Vec<String>` làm
    // mọi lần đọc danh sách webhook trả 500 ngay khi có dòng đầu tiên.
    String,
    bool,
    DbTime,
    DbTime,
);

fn webhook_json(row: &WebhookRow) -> Value {
    let events: Value = serde_json::from_str(&row.4).unwrap_or_else(|_| Value::Array(Vec::new()));
    json!({
        "id": row.0,
        "clientId": row.1,
        "clientName": row.2,
        "url": row.3,
        "events": events,
        "isActive": row.5,
        "createdAt": iso(row.6),
        "updatedAt": iso(row.7),
    })
}

const WEBHOOK_SELECT: &str = "w.id, w.client_id, c.name, w.url, w.events, w.is_active, \
     w.created_at, w.updated_at";

async fn list_webhooks(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::ClientsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let rows: Vec<WebhookRow> = sqlx::query_as(&format!(
        "SELECT {WEBHOOK_SELECT} FROM client_webhooks w \
         LEFT JOIN clients c ON c.id = w.client_id \
         WHERE w.deleted_at IS NULL ORDER BY w.created_at DESC"
    ))
    .fetch_all(&mut **tx)
    .await?;

    Ok(Json(Value::Array(rows.iter().map(webhook_json).collect())))
}

#[derive(Debug, Deserialize)]
struct WebhookBody {
    #[serde(rename = "clientId", default)]
    client_id: Option<String>,
    #[serde(default)]
    url: String,
    #[serde(default)]
    events: Vec<String>,
}

/// Chỉ nhận http/https tuyệt đối; chặn `file:`, `gopher:`, và host nội bộ để
/// tránh SSRF khi webhook-service gọi ra. `pub` để module customer dùng lại —
/// cùng một lỗ phải cùng một chỗ chặn.
pub fn validate_webhook_url(raw: &str) -> Result<(), ApiError> {
    let url = raw.trim();
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    else {
        return Err(ApiError::BadRequest(
            "Webhook phải dùng http hoặc https.".to_string(),
        ));
    };

    let host = rest
        .split(['/', ':', '?', '#'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();

    if host.is_empty() {
        return Err(ApiError::BadRequest("Webhook thiếu host.".to_string()));
    }

    let blocked = host == "localhost"
        || host == "0.0.0.0"
        || host == "[::1]"
        || host.ends_with(".local")
        || host.starts_with("127.")
        || host.starts_with("10.")
        || host.starts_with("192.168.")
        || host.starts_with("169.254.")
        || (host.starts_with("172.")
            && host
                .split('.')
                .nth(1)
                .and_then(|part| part.parse::<u8>().ok())
                .map(|second| (16..=31).contains(&second))
                .unwrap_or(false));

    if blocked {
        return Err(ApiError::BadRequest(
            "Webhook không được trỏ vào địa chỉ nội bộ.".to_string(),
        ));
    }

    Ok(())
}

async fn create_webhook(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<WebhookBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["customer", "oms"])?;
    user.require(Permission::ClientsManage)?;
    validate_webhook_url(&body.url)?;
    if body.events.is_empty() {
        return Err(ApiError::BadRequest(
            "Cần ít nhất một sự kiện đăng ký.".to_string(),
        ));
    }
    let client_id = body
        .client_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ApiError::BadRequest("clientId là bắt buộc.".to_string()))?;

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let exists: Option<String> =
        sqlx::query_scalar("SELECT id FROM clients WHERE id = $1 AND deleted_at IS NULL")
            .bind(client_id)
            .fetch_optional(&mut **tx)
            .await?;
    if exists.is_none() {
        return Err(ApiError::NotFound);
    }

    // Secret dùng để ký payload; sinh mới mỗi webhook, không tái dùng.
    let secret = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );

    // Cột `events` là TEXT chứa mảng JSON (không phải text[]); bind
    // `Vec<String>` trực tiếp sẽ lỗi kiểu của Postgres.
    let events_json = serde_json::to_string(&body.events)
        .map_err(|error| ApiError::BadRequest(format!("events không hợp lệ: {error}")))?;

    let row: WebhookRow = sqlx::query_as(
        "INSERT INTO client_webhooks (client_id, url, events, secret_token, is_active, id, updated_at) \
         VALUES ($1, $2, $3, $4, true, gen_random_uuid(), now()) \
         RETURNING id, client_id, (SELECT name FROM clients WHERE id = $1), url, events, \
                   is_active, created_at, updated_at",
    )
    .bind(client_id)
    .bind(body.url.trim())
    .bind(&events_json)
    .bind(&secret)
    .fetch_one(&mut **tx)
    .await?;

    let mut value = webhook_json(&row);
    // Secret chỉ trả một lần lúc tạo — sau đó không đọc lại được.
    if let Some(object) = value.as_object_mut() {
        object.insert("secret".to_string(), Value::String(secret));
    }

    let events_value: Value =
        serde_json::from_str(&row.4).unwrap_or_else(|_| Value::Array(Vec::new()));
    audit::record(
        tx,
        Entry::new(&user, &ip, "WEBHOOK_CREATED", "Webhook")
            .with_resource(&row.0)
            .with_new(json!({
                "clientId": &row.1,
                "clientName": &row.2,
                "url": &row.3,
                "events": events_value,
                "isActive": row.5,
            })),
    )
    .await?;

    Ok(Json(value))
}

async fn update_webhook(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["customer", "oms"])?;
    user.require(Permission::ClientsManage)?;

    let url = body
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if let Some(url) = url {
        validate_webhook_url(url)?;
    }
    let events = body
        .get("events")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .map(|items| serde_json::to_string(&items))
        .transpose()
        .map_err(|error| ApiError::BadRequest(format!("events không hợp lệ: {error}")))?;
    let is_active = body.get("isActive").and_then(Value::as_bool);

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let old: Option<WebhookRow> = sqlx::query_as(&format!(
        "SELECT {WEBHOOK_SELECT} FROM client_webhooks w \
         LEFT JOIN clients c ON c.id = w.client_id \
         WHERE w.id = $1 AND w.deleted_at IS NULL"
    ))
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;
    let old = old.ok_or(ApiError::NotFound)?;

    let row: Option<WebhookRow> = sqlx::query_as(&format!(
        "UPDATE client_webhooks w SET url = COALESCE($2, w.url), \
           events = COALESCE($3, w.events), is_active = COALESCE($4, w.is_active), \
           updated_at = now() \
         WHERE w.id = $1 AND w.deleted_at IS NULL RETURNING {WEBHOOK_SELECT}"
    ))
    .bind(&id)
    .bind(url)
    .bind(events)
    .bind(is_active)
    .fetch_optional(&mut **tx)
    .await?;

    match row {
        Some(row) => {
            audit::record(
                tx,
                Entry::new(&user, &ip, "WEBHOOK_UPDATED", "Webhook")
                    .with_resource(&id)
                    .with_old(webhook_json(&old))
                    .with_new(webhook_json(&row)),
            )
            .await?;
            Ok(Json(webhook_json(&row)))
        }
        None => Err(ApiError::NotFound),
    }
}

async fn remove_webhook(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["customer", "oms"])?;
    user.require(Permission::ClientsManage)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let old: Option<WebhookRow> = sqlx::query_as(&format!(
        "SELECT {WEBHOOK_SELECT} FROM client_webhooks w \
         LEFT JOIN clients c ON c.id = w.client_id \
         WHERE w.id = $1 AND w.deleted_at IS NULL"
    ))
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;
    let old = old.ok_or(ApiError::NotFound)?;

    let row: Option<String> = sqlx::query_scalar(
        "UPDATE client_webhooks SET deleted_at = now(), is_active = false, updated_at = now() \
         WHERE id = $1 AND deleted_at IS NULL RETURNING id",
    )
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    if row.is_none() {
        return Err(ApiError::NotFound);
    }

    audit::record(
        tx,
        Entry::new(&user, &ip, "WEBHOOK_DELETED", "Webhook")
            .with_resource(&id)
            .with_old(webhook_json(&old))
            .with_new(json!({ "deleted": true })),
    )
    .await?;

    Ok(Json(json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// Metrics + readiness
// ---------------------------------------------------------------------------

async fn metrics(State(state): State<AppState>, user: AuthUser) -> Result<Json<Value>, ApiError> {
    user.require(Permission::AuditLogsRead)?;

    // Số liệu tiến trình, không phải số liệu nghiệp vụ: chỉ những gì đếm được
    // chính xác (kích thước pool), không bịa request/giây.
    let size = state.db.size() as i64;
    let idle = state.db.num_idle() as i64;

    Ok(Json(json!({
        "service": "smartlogi-rust-api",
        "environment": state.config.app_env,
        "dbPool": { "size": size, "idle": idle, "max": state.config.db_max_connections },
        "contract": "/api/v1",
    })))
}

async fn health_ready(State(state): State<AppState>) -> Json<Value> {
    // `SELECT 1` phân biệt "tiến trình còn sống" với "DB dùng được".
    let db_ok = sqlx::query_scalar::<_, i32>("SELECT 1")
        .fetch_one(&state.db)
        .await
        .is_ok();

    Json(json!({
        "status": if db_ok { "ok" } else { "degraded" },
        "database": if db_ok { "up" } else { "down" },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[allow(unused_imports)]
    use chrono::{DateTime, Utc};

    #[test]
    fn webhook_rejects_internal_hosts() {
        for url in [
            "http://localhost:8080/hook",
            "http://127.0.0.1/hook",
            "http://10.0.0.5/hook",
            "http://192.168.1.10/hook",
            "http://169.254.169.254/latest/meta-data",
            "http://172.16.0.1/hook",
            "http://172.31.255.1/hook",
            "http://something.local/hook",
            "http://0.0.0.0/hook",
        ] {
            assert!(validate_webhook_url(url).is_err(), "phải chặn: {url}");
        }
    }

    #[test]
    fn webhook_accepts_public_hosts() {
        for url in [
            "https://hooks.example.com/smartlogi",
            "http://api.partner.vn:8080/v1/hook",
            // 172.x ngoài dải 16–31 là IP công khai.
            "https://172.32.0.1/hook",
        ] {
            assert!(validate_webhook_url(url).is_ok(), "phải cho: {url}");
        }
    }

    #[test]
    fn webhook_rejects_non_http_schemes() {
        assert!(validate_webhook_url("file:///etc/passwd").is_err());
        assert!(validate_webhook_url("gopher://example.com").is_err());
        assert!(validate_webhook_url("javascript:alert(1)").is_err());
    }

    #[test]
    fn notification_row_maps_camel_case() {
        let row: NotificationRow = (
            "n1".to_string(),
            "ORDER".to_string(),
            Some("Đơn mới".to_string()),
            Some("Chi tiết".to_string()),
            Some("PUSH".to_string()),
            Some("HIGH".to_string()),
            Some("order".to_string()),
            Some("o1".to_string()),
            false,
            None,
            DbTime::from(DateTime::from_timestamp(0, 0).expect("epoch")),
        );
        let value = notification_json(&row);
        assert_eq!(value["isRead"], false);
        assert_eq!(value["type"], "ORDER");
        assert!(value["readAt"].is_null());
    }
}
