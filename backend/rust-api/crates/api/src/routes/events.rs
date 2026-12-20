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

//! `GET /api/v1/events` — kênh realtime (Server-Sent Events) thay socket.io
//! `NotificationGateway` của Nest.
//!
//! Vì sao SSE chứ không WebSocket: mọi thứ cần đẩy đều là **một chiều**
//! (server → trình duyệt: có thông báo mới, đơn đổi trạng thái). SSE đi qua
//! HTTP thường nên nginx hiện tại proxy được, không cần nâng cấp giao thức,
//! và tự động reconnect phía client.
//!
//! Cách ly tenant: kênh phát local là `broadcast` trong RAM; mỗi subscriber
//! chỉ nhận event có `tenant_id` trùng tenant trong JWT (super admin nhận tất
//! cả) và event gắn `user_id` chỉ tới đúng người đó.
//!
//! Đa replica: `publish` gửi `pg_notify` trên kênh `smartlogi_events` dạng
//! phong bì JSON `{origin, event}`; mỗi replica mở một connection LISTEN riêng
//! (task nền `spawn_listener`) và đẩy event của replica khác vào `broadcast`
//! local. Mất connection LISTEN ⇒ reconnect backoff + polling bảng
//! `notifications` định kỳ để không mất thông báo đã ghi DB.

use std::collections::{HashSet, VecDeque};
use std::convert::Infallible;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use axum::{
    extract::State,
    response::sse::{Event, KeepAlive, Sse},
    routing::get,
    Router,
};
use chrono::{DateTime, Duration as ChronoDuration, NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::postgres::PgListener;
use sqlx::{PgPool, Row};
use tokio::sync::broadcast;
use tokio_stream::{wrappers::BroadcastStream, Stream, StreamExt};

use crate::{auth::AuthUser, state::AppState};

/// Số event giữ cho client chậm. Trình duyệt chậm hơn mức này sẽ nhận
/// `Lagged` và bỏ qua các event cũ — đúng hơn là giữ RAM tăng vô hạn.
const CHANNEL_CAPACITY: usize = 256;
/// Kênh PostgreSQL LISTEN/NOTIFY dùng chung giữa các replica.
pub const EVENT_CHANNEL: &str = "smartlogi_events";
/// Nhịp poll bảng `notifications` (fallback khi LISTEN rớt, và là lưới an
/// toàn cho thông báo đã ghi DB).
const POLL_INTERVAL: Duration = Duration::from_secs(2);
/// Backoff reconnect LISTEN.
const RECONNECT_BASE: Duration = Duration::from_secs(1);
const RECONNECT_MAX: Duration = Duration::from_secs(30);
/// Cửa sổ lùi khi poll để bắt kịp bản ghi commit trễ; dedupe theo id chống lặp.
const POLL_OVERLAP_SECS: i64 = 5;
const POLL_LIMIT: i64 = 200;
/// Giới hạn an toàn cho payload `pg_notify` (Postgres NOTIFY tối đa ~8000 byte;
/// chừa headroom cho phong bì `{origin, event}`).
pub(crate) const PG_NOTIFY_LIMIT_BYTES: usize = 7500;
/// Số id thông báo đã phát gần đây dùng để chống trùng giữa NOTIFY và poll.
const SEEN_CAPACITY: usize = 4096;

/// Cắt chuỗi theo số byte tối đa mà không phá ký tự UTF-8.
pub(crate) fn truncate_utf8_bytes(input: &str, max_bytes: usize) -> &str {
    if input.len() <= max_bytes {
        return input;
    }
    let mut end = max_bytes;
    while end > 0 && !input.is_char_boundary(end) {
        end -= 1;
    }
    &input[..end]
}

/// Một event đẩy tới trình duyệt.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TenantEvent {
    pub tenant_id: String,
    /// `Some` = chỉ gửi cho đúng user này; `None` = mọi user trong tenant.
    pub user_id: Option<String>,
    /// Tên event SSE (`notification`, `order`, …).
    pub kind: String,
    pub payload: Value,
}

/// Phong bì gửi qua `pg_notify`; `origin` để replica gửi không tự nhận lại
/// event đã phát local (tránh gửi trùng cho SSE cùng máy).
#[derive(Debug, Serialize, Deserialize)]
struct WireEvent {
    origin: String,
    event: TenantEvent,
}

fn replica_id() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| uuid::Uuid::new_v4().to_string())
}

struct SeenIds {
    order: VecDeque<String>,
    ids: HashSet<String>,
}

fn seen_ids() -> &'static Mutex<SeenIds> {
    static SEEN: OnceLock<Mutex<SeenIds>> = OnceLock::new();
    SEEN.get_or_init(|| {
        Mutex::new(SeenIds {
            order: VecDeque::new(),
            ids: HashSet::new(),
        })
    })
}

fn notification_id(event: &TenantEvent) -> Option<&str> {
    // Chỉ dedupe event `notification` (giữa pg_notify và poll fallback).
    // Event nghiệp vụ như `order`/`return` có thể cùng `id` qua nhiều lần đổi
    // trạng thái — dedupe theo `id` sẽ nuốt mất các cập nhật sau.
    if event.kind != "notification" {
        return None;
    }
    event.payload.get("id").and_then(Value::as_str).or_else(|| {
        event
            .payload
            .get("data")
            .and_then(|data| data.get("id"))
            .and_then(Value::as_str)
    })
}

/// Ghi nhận id thông báo; trả `true` nếu lần đầu thấy (cần phát).
fn mark_seen(id: &str) -> bool {
    let mut guard = match seen_ids().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if !guard.ids.insert(id.to_string()) {
        return false;
    }
    guard.order.push_back(id.to_string());
    while guard.order.len() > SEEN_CAPACITY {
        if let Some(old) = guard.order.pop_front() {
            guard.ids.remove(&old);
        }
    }
    true
}

/// Trả `true` nếu event chưa từng phát (event không có id thông báo luôn
/// được phát).
fn first_delivery(event: &TenantEvent) -> bool {
    match notification_id(event) {
        Some(id) => mark_seen(id),
        None => true,
    }
}

/// Tạo kênh phát dùng chung cho cả tiến trình.
pub fn channel() -> broadcast::Sender<TenantEvent> {
    broadcast::channel(CHANNEL_CAPACITY).0
}

/// `/events` không nằm trong hợp đồng Nest (287 route) — đây là route mới thay
/// socket.io. Vì vậy nó được ghép trực tiếp vào nhánh protected trong
/// `routes::protected_router`, không khai trong `MODULES` (nếu khai, test
/// `ported_paths_exist_in_contract` sẽ đỏ).
pub fn protected_router() -> Router<AppState> {
    Router::new().route("/events", get(stream_events))
}

async fn stream_events(
    State(state): State<AppState>,
    user: AuthUser,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let receiver = state.events.subscribe();
    let claims = user.0.clone();
    let is_platform = claims.role == "SUPER_ADMIN"
        && (claims.tenant_slug.is_empty() || claims.schema_name == "public");

    let stream = BroadcastStream::new(receiver).filter_map(move |message| {
        // `Lagged` nghĩa là client chậm hơn tốc độ phát; bỏ qua lô cũ và tiếp
        // tục, không đóng kết nối.
        let event = message.ok()?;

        let same_tenant = event.tenant_id == claims.tenant_id
            || event.tenant_id == claims.tenant_slug
            || event.tenant_id == claims.schema_name;
        if !is_platform && !same_tenant {
            return None;
        }

        if let Some(user_id) = &event.user_id {
            if !is_platform && *user_id != claims.sub {
                return None;
            }
        }

        Some(Ok(Event::default()
            .event(event.kind)
            .data(event.payload.to_string())))
    });

    Sse::new(stream).keep_alive(
        // Comment giữ kết nối sống qua proxy/NAT. 20 s ngắn hơn timeout 60 s
        // của nginx và 30 s của TimeoutLayer (route này không đi qua layer đó).
        KeepAlive::new()
            .interval(Duration::from_secs(20))
            .text("keep-alive"),
    )
}

/// Kết quả đóng gói event cho `pg_notify`, luôn đảm bảo ≤ `PG_NOTIFY_LIMIT_BYTES`.
#[derive(Debug, PartialEq, Eq)]
enum NotifyPayload {
    Full(String),
    /// Event quá lớn: chỉ gửi `{id, topic, truncated: true}` để HTTP refresh.
    Minimal(String),
    /// Ngay cả event tối giản cũng không vừa giới hạn (bất thường) ⇒ bỏ pg_notify.
    Skip,
}

/// Tìm id định danh của event từ payload (top-level hoặc fallback các key nghiệp vụ).
fn event_entity_id(event: &TenantEvent) -> Option<&str> {
    event
        .payload
        .get("id")
        .and_then(Value::as_str)
        .or_else(|| {
            event
                .payload
                .get("data")
                .and_then(|data| data.get("id"))
                .and_then(Value::as_str)
        })
        .or_else(|| {
            ["orderId", "deliveryId", "sosId", "returnId"]
                .iter()
                .find_map(|key| event.payload.get(*key).and_then(Value::as_str))
        })
}

/// Event tối giản để replica khác vẫn đẩy SSE refresh khi payload gốc quá lớn.
fn minimal_notify_event(event: &TenantEvent) -> TenantEvent {
    let topic = event
        .payload
        .get("topic")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or(event.kind.as_str());
    let mut payload = serde_json::Map::new();
    if let Some(id) = event_entity_id(event) {
        payload.insert(
            "id".to_string(),
            Value::String(truncate_utf8_bytes(id, 256).to_string()),
        );
    }
    payload.insert(
        "topic".to_string(),
        Value::String(truncate_utf8_bytes(topic, 256).to_string()),
    );
    payload.insert("truncated".to_string(), Value::Bool(true));
    TenantEvent {
        tenant_id: truncate_utf8_bytes(&event.tenant_id, 256).to_string(),
        user_id: event
            .user_id
            .as_deref()
            .map(|user_id| truncate_utf8_bytes(user_id, 256).to_string()),
        kind: truncate_utf8_bytes(&event.kind, 64).to_string(),
        payload: Value::Object(payload),
    }
}

/// Đóng gói event cho `pg_notify`; nếu vượt `PG_NOTIFY_LIMIT_BYTES` thì thay
/// bằng event tối giản (UTF-8 an toàn), hoặc `Skip` nếu vẫn quá giới hạn.
fn build_notify_payload(
    origin: &str,
    event: &TenantEvent,
) -> Result<NotifyPayload, serde_json::Error> {
    let full = serde_json::to_string(&WireEvent {
        origin: origin.to_string(),
        event: event.clone(),
    })?;
    if full.len() <= PG_NOTIFY_LIMIT_BYTES {
        return Ok(NotifyPayload::Full(full));
    }

    let minimal_event = minimal_notify_event(event);
    let minimal = serde_json::to_string(&WireEvent {
        origin: origin.to_string(),
        event: minimal_event,
    })?;
    if minimal.len() <= PG_NOTIFY_LIMIT_BYTES {
        Ok(NotifyPayload::Minimal(minimal))
    } else {
        Ok(NotifyPayload::Skip)
    }
}

/// Phát một event: gửi local ngay (cho subscriber cùng replica) rồi
/// `pg_notify` để các replica khác nhận qua LISTEN. Không có subscriber ⇒ bỏ
/// qua: thông báo vẫn đã ghi DB, realtime chỉ là kênh phụ.
///
/// Event có payload vượt giới hạn `pg_notify` (Postgres ~8000 byte) vẫn được
/// phát local đầy đủ; bản `pg_notify` chuyển sang event tối giản
/// `{id, topic, truncated: true}` để HTTP replica khác refresh, hoặc bỏ qua
/// `pg_notify` nếu ngay cả bản tối giản cũng không vừa.
pub async fn publish(state: &AppState, event: TenantEvent) {
    if first_delivery(&event) {
        let _ = state.events.send(event.clone());
    }

    let origin = replica_id();
    let payload = match build_notify_payload(origin, &event) {
        Ok(NotifyPayload::Full(payload)) => payload,
        Ok(NotifyPayload::Minimal(payload)) => {
            tracing::warn!(
                kind = %event.kind,
                limit = PG_NOTIFY_LIMIT_BYTES,
                "events: payload vượt giới hạn pg_notify — gửi event tối giản (truncated)"
            );
            payload
        }
        Ok(NotifyPayload::Skip) => {
            tracing::warn!(
                kind = %event.kind,
                limit = PG_NOTIFY_LIMIT_BYTES,
                "events: payload quá lớn ngay cả sau khi rút gọn — bỏ pg_notify, event vẫn phát local"
            );
            return;
        }
        Err(error) => {
            tracing::error!(error = %error, "events: không serialize được event để pg_notify");
            return;
        }
    };
    if let Err(error) = sqlx::query("SELECT pg_notify($1, $2)")
        .bind(EVENT_CHANNEL)
        .bind(&payload)
        .execute(&state.db)
        .await
    {
        tracing::error!(error = %error, "events: pg_notify lỗi; event chỉ còn local/poll fallback");
    }
}

/// Tiện dụng: phát thông báo vừa ghi cho đúng người nhận.
pub async fn notify_user(state: &AppState, tenant_id: &str, user_id: &str, payload: Value) {
    publish(
        state,
        TenantEvent {
            tenant_id: tenant_id.to_string(),
            user_id: Some(user_id.to_string()),
            kind: "notification".to_string(),
            payload: payload
                .get("data")
                .cloned()
                .unwrap_or_else(|| json!({ "data": payload })),
        },
    )
    .await;
}

fn forward_local(sender: &broadcast::Sender<TenantEvent>, event: TenantEvent) {
    if !first_delivery(&event) {
        return;
    }
    let _ = sender.send(event);
}

fn handle_notification_payload(
    sender: &broadcast::Sender<TenantEvent>,
    payload: &str,
    local_origin: &str,
) {
    let wire: WireEvent = match serde_json::from_str(payload) {
        Ok(wire) => wire,
        Err(error) => {
            tracing::warn!(error = %error, "events: payload pg_notify không hợp lệ");
            return;
        }
    };
    if wire.origin == local_origin {
        // Replica này đã gửi local ngay trong `publish`.
        return;
    }
    forward_local(sender, wire.event);
}

fn notification_event(
    tenant_id: String,
    user_id: String,
    id: String,
    kind: String,
    title: String,
    body: String,
    is_read: bool,
) -> TenantEvent {
    TenantEvent {
        tenant_id,
        user_id: Some(user_id),
        kind: "notification".to_string(),
        payload: json!({
            "id": id,
            "type": kind,
            "title": title,
            "body": body,
            "isRead": is_read,
        }),
    }
}

/// Poll bảng `notifications` từ mốc `cursor` (lùi `POLL_OVERLAP_SECS` để bắt
/// commit trễ), đẩy các thông báo chưa phát vào `sender` và cập nhật `cursor`.
///
/// Phân trang bằng keyset `(created_at, id)` trong cửa sổ `[since, cutoff]`
/// (cutoff chốt tại `now()` đầu lượt) cho tới khi hết dòng: burst > `POLL_LIMIT`
/// không bị bỏ sót khi cursor nhảy tới `now`. Dedupe theo id vẫn giữ qua
/// `forward_local`/`first_delivery`.
async fn poll_notifications(
    pool: &PgPool,
    cursor: &mut DateTime<Utc>,
    sender: &broadcast::Sender<TenantEvent>,
) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT set_config('app.bypass_rls', 'on', true)")
        .execute(&mut *tx)
        .await?;

    let now_utc: DateTime<Utc> = sqlx::query_scalar("SELECT now()")
        .fetch_one(&mut *tx)
        .await?;
    let since: NaiveDateTime = (*cursor - ChronoDuration::seconds(POLL_OVERLAP_SECS)).naive_utc();
    let cutoff: NaiveDateTime = now_utc.naive_utc();

    let mut last: Option<(NaiveDateTime, String)> = None;
    let mut pending_events = Vec::new();
    loop {
        let rows = if let Some((last_created, last_id)) = &last {
            sqlx::query(
                r#"SELECT tenant_id, user_id, id, "type", title, body, is_read, created_at
                     FROM public.notifications
                    WHERE created_at >= $1
                      AND created_at <= $2
                      AND (created_at, id) > ($3, $4)
                    ORDER BY created_at ASC, id ASC
                    LIMIT $5"#,
            )
            .bind(since)
            .bind(cutoff)
            .bind(*last_created)
            .bind(last_id)
            .bind(POLL_LIMIT)
            .fetch_all(&mut *tx)
            .await?
        } else {
            sqlx::query(
                r#"SELECT tenant_id, user_id, id, "type", title, body, is_read, created_at
                     FROM public.notifications
                    WHERE created_at >= $1
                      AND created_at <= $2
                    ORDER BY created_at ASC, id ASC
                    LIMIT $3"#,
            )
            .bind(since)
            .bind(cutoff)
            .bind(POLL_LIMIT)
            .fetch_all(&mut *tx)
            .await?
        };

        let count = rows.len();
        if count == 0 {
            break;
        }
        for row in rows {
            let created_at: NaiveDateTime = row.try_get("created_at")?;
            let id: String = row.try_get("id")?;
            last = Some((created_at, id.clone()));
            pending_events.push(notification_event(
                row.try_get("tenant_id")?,
                row.try_get("user_id")?,
                id,
                row.try_get("type")?,
                row.try_get("title")?,
                row.try_get("body")?,
                row.try_get("is_read")?,
            ));
        }
        if count < POLL_LIMIT as usize {
            break;
        }
    }

    tx.commit().await?;

    for event in pending_events {
        forward_local(sender, event);
    }

    *cursor = now_utc;
    Ok(())
}

/// Task nền mỗi replica: giữ một connection LISTEN riêng, reconnect backoff
/// khi rớt, đồng thời poll DB định kỳ làm fallback cho thông báo đã lưu.
pub fn spawn_listener(state: AppState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let local_origin = replica_id().to_string();
        let mut cursor = sqlx::query_scalar::<_, DateTime<Utc>>("SELECT now()")
            .fetch_one(&state.db)
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(error = %error, "events: không lấy được giờ DB; dùng giờ local");
                Utc::now()
            });
        let mut backoff = RECONNECT_BASE;

        loop {
            match PgListener::connect(&state.config.database_url).await {
                Ok(mut listener) => {
                    listener.eager_reconnect(false);
                    if let Err(error) = listener.listen(EVENT_CHANNEL).await {
                        tracing::warn!(
                            error = %error,
                            channel = EVENT_CHANNEL,
                            "events: LISTEN lỗi; thử lại"
                        );
                    } else {
                        tracing::info!(channel = EVENT_CHANNEL, "events: LISTEN đã sẵn sàng");
                        backoff = RECONNECT_BASE;
                        if let Err(error) =
                            poll_notifications(&state.db, &mut cursor, &state.events).await
                        {
                            tracing::warn!(error = %error, "events: poll catch-up lỗi");
                        }

                        loop {
                            tokio::select! {
                                result = listener.try_recv() => {
                                    match result {
                                        Ok(Some(notification)) => {
                                            handle_notification_payload(
                                                &state.events,
                                                notification.payload(),
                                                &local_origin,
                                            );
                                        }
                                        Ok(None) => {
                                            tracing::warn!(
                                                "events: LISTEN mất kết nối; chuyển sang fallback poll"
                                            );
                                            break;
                                        }
                                        Err(error) => {
                                            tracing::warn!(
                                                error = %error,
                                                "events: LISTEN lỗi; chuyển sang fallback poll"
                                            );
                                            break;
                                        }
                                    }
                                }
                                _ = tokio::time::sleep(POLL_INTERVAL) => {
                                    if let Err(error) = poll_notifications(
                                        &state.db,
                                        &mut cursor,
                                        &state.events,
                                    )
                                    .await
                                    {
                                        tracing::warn!(error = %error, "events: fallback poll lỗi");
                                    }
                                }
                            }
                        }
                    }
                }
                Err(error) => {
                    tracing::warn!(
                        error = %error,
                        retry_in = ?backoff,
                        "events: chưa kết nối được LISTEN"
                    );
                }
            }

            // Đang mất LISTEN: poll DB đều đặn trước khi thử reconnect.
            if let Err(error) = poll_notifications(&state.db, &mut cursor, &state.events).await {
                tracing::warn!(error = %error, "events: fallback poll lỗi khi mất LISTEN");
            }
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(RECONNECT_MAX);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn publish_without_subscriber_is_not_an_error() {
        let sender = channel();
        assert!(sender
            .send(TenantEvent {
                tenant_id: "t1".to_string(),
                user_id: None,
                kind: "notification".to_string(),
                payload: json!({}),
            })
            .is_err());
    }

    #[tokio::test]
    async fn subscriber_receives_the_event() {
        let sender = channel();
        let mut receiver = sender.subscribe();
        sender
            .send(TenantEvent {
                tenant_id: "t1".to_string(),
                user_id: Some("u1".to_string()),
                kind: "notification".to_string(),
                payload: json!({ "title": "Đơn mới" }),
            })
            .expect("có subscriber");
        let event = receiver.recv().await.expect("nhận được");
        assert_eq!(event.kind, "notification");
        assert_eq!(event.user_id.as_deref(), Some("u1"));
    }

    #[test]
    fn wire_event_round_trips_and_own_origin_is_skipped() {
        let event = TenantEvent {
            tenant_id: "t1".to_string(),
            user_id: Some("u1".to_string()),
            kind: "notification".to_string(),
            payload: json!({ "id": format!("id-{}", uuid::Uuid::new_v4()), "title": "A" }),
        };
        let wire = WireEvent {
            origin: "replica-a".to_string(),
            event: event.clone(),
        };
        let encoded = serde_json::to_string(&wire).expect("encode");
        let decoded: WireEvent = serde_json::from_str(&encoded).expect("decode");
        assert_eq!(decoded.origin, "replica-a");
        assert_eq!(decoded.event.tenant_id, "t1");
        assert_eq!(decoded.event.payload["title"], "A");

        let sender = channel();
        let mut receiver = sender.subscribe();
        handle_notification_payload(&sender, &encoded, "replica-a");
        assert!(receiver.try_recv().is_err(), "origin trùng phải bỏ qua");

        let mut receiver2 = sender.subscribe();
        handle_notification_payload(&sender, &encoded, "replica-b");
        let received = receiver2.try_recv().expect("origin khác phải nhận");
        assert_eq!(received.tenant_id, "t1");
    }

    #[test]
    fn duplicates_are_dropped_by_notification_id() {
        let id = format!("dup-{}", uuid::Uuid::new_v4());
        let event = TenantEvent {
            tenant_id: "t1".to_string(),
            user_id: Some("u1".to_string()),
            kind: "notification".to_string(),
            payload: json!({ "id": id, "title": "A" }),
        };
        assert!(first_delivery(&event), "lần đầu phát");
        assert!(!first_delivery(&event), "cùng id phải bị chặn trùng");
    }

    #[test]
    fn truncate_utf8_bytes_never_splits_multibyte_chars() {
        let value = "Đơn hàng mới — tiếng Việt";
        for max_bytes in 0..=value.len() + 2 {
            let cut = truncate_utf8_bytes(value, max_bytes);
            assert!(cut.len() <= max_bytes);
            assert!(value.starts_with(cut));
            assert!(std::str::from_utf8(cut.as_bytes()).is_ok());
            assert_eq!(cut.chars().count(), cut.chars().count());
        }
        assert_eq!(truncate_utf8_bytes("abcdef", 3), "abc");
        assert_eq!(truncate_utf8_bytes("abcdef", 0), "");
        assert_eq!(truncate_utf8_bytes("abcdef", 99), "abcdef");
    }

    #[test]
    fn notify_payload_falls_back_to_minimal_when_oversized() {
        let small = TenantEvent {
            tenant_id: "t1".to_string(),
            user_id: Some("u1".to_string()),
            kind: "notification".to_string(),
            payload: json!({ "id": "n1", "title": "A" }),
        };
        match build_notify_payload("origin-a", &small).expect("serialize") {
            NotifyPayload::Full(payload) => {
                assert!(payload.len() <= PG_NOTIFY_LIMIT_BYTES);
                assert!(payload.contains("\"n1\""));
            }
            other => panic!("event nhỏ phải đi full, nhận {other:?}"),
        }

        let huge = "x".repeat(PG_NOTIFY_LIMIT_BYTES + 1000);
        let big = TenantEvent {
            tenant_id: "tenant-1".to_string(),
            user_id: Some("user-1".to_string()),
            kind: "order".to_string(),
            payload: json!({
                "id": "o1",
                "topic": "order.updated",
                "status": "PACKED",
                "recipientAddress": huge,
                "email": "private@example.com"
            }),
        };
        let minimal = match build_notify_payload("origin-a", &big).expect("serialize") {
            NotifyPayload::Minimal(payload) => payload,
            other => panic!("event lớn phải rút gọn, nhận {other:?}"),
        };
        assert!(minimal.len() <= PG_NOTIFY_LIMIT_BYTES);
        let wire: WireEvent = serde_json::from_str(&minimal).expect("wire JSON");
        assert_eq!(wire.event.tenant_id, "tenant-1");
        assert_eq!(wire.event.user_id.as_deref(), Some("user-1"));
        assert_eq!(wire.event.kind, "order");
        assert_eq!(wire.event.payload["truncated"], Value::Bool(true));
        assert_eq!(wire.event.payload["id"], "o1");
        assert_eq!(wire.event.payload["topic"], "order.updated");
        assert!(!minimal.contains("recipientAddress"));
        assert!(!minimal.contains("private@example.com"));
        assert!(minimal.len() < PG_NOTIFY_LIMIT_BYTES / 2);
    }

    #[test]
    fn minimal_notify_event_is_utf8_safe_for_long_fields() {
        let long_vi = "Đơn hàng rất dài ".repeat(100);
        let event = TenantEvent {
            tenant_id: format!("tenant-{long_vi}"),
            user_id: Some(format!("user-{long_vi}")),
            kind: format!("kind-{long_vi}"),
            payload: json!({ "orderId": format!("order-{long_vi}"), "phone": "0909123456" }),
        };
        let minimal = minimal_notify_event(&event);
        assert!(minimal.tenant_id.len() <= 256);
        assert!(minimal.user_id.as_deref().map(str::len).unwrap_or(0) <= 256);
        assert!(minimal.kind.len() <= 64);
        assert_eq!(minimal.payload["truncated"], Value::Bool(true));
        assert!(minimal.payload.get("phone").is_none());
        assert!(minimal.payload.get("id").is_some());
        let encoded = serde_json::to_string(&minimal).expect("encode");
        assert!(encoded.len() <= PG_NOTIFY_LIMIT_BYTES);
    }

    #[test]
    fn business_events_with_same_entity_id_are_not_dropped() {
        let id = format!("order-{}", uuid::Uuid::new_v4());
        let created = TenantEvent {
            tenant_id: "t1".to_string(),
            user_id: None,
            kind: "order".to_string(),
            payload: json!({ "id": id, "topic": "order.created", "status": "NEW" }),
        };
        let updated = TenantEvent {
            tenant_id: "t1".to_string(),
            user_id: None,
            kind: "order".to_string(),
            payload: json!({ "id": id, "topic": "order.updated", "status": "PACKED" }),
        };
        assert!(first_delivery(&created), "đơn mới phải phát");
        assert!(
            first_delivery(&updated),
            "cập nhật cùng id đơn vẫn phải phát"
        );
    }

    /// Test tích hợp DB thật (khi đặt `TEST_DATABASE_URL`): publish gửi
    /// `pg_notify`, listener của replica khác đẩy vào broadcast local, và poll
    /// fallback lấy được thông báo đã ghi DB.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn pg_notify_cross_replica_and_poll_fallback() {
        let Ok(url) = std::env::var("TEST_DATABASE_URL") else {
            eprintln!("bỏ qua test DB: thiếu TEST_DATABASE_URL");
            return;
        };
        let pool = PgPool::connect(&url).await.expect("kết nối test DB");

        // 1) pg_notify phát đi đúng phong bì có origin.
        let mut tap = PgListener::connect(&url).await.expect("tap listener");
        tap.listen(EVENT_CHANNEL).await.expect("listen");
        crate::bootstrap::ensure_platform_tables(&pool)
            .await
            .expect("bảng platform");

        let state = crate::app::test_state();
        let mut state = state;
        state.db = pool.clone();
        let mut config = (*state.config).clone();
        config.database_url = url.clone();
        state.config = std::sync::Arc::new(config);

        let event = TenantEvent {
            tenant_id: "tenant-test".to_string(),
            user_id: Some("user-test".to_string()),
            kind: "notification".to_string(),
            payload: json!({
                "id": format!("notif-{}", uuid::Uuid::new_v4()),
                "type": "ORDER",
                "title": "Test",
                "body": "Body",
                "isRead": false
            }),
        };
        let mut local_rx = state.events.subscribe();
        publish(&state, event.clone()).await;
        let local = tokio::time::timeout(Duration::from_secs(2), local_rx.recv())
            .await
            .expect("local nhận ngay")
            .expect("local recv");
        assert_eq!(local.tenant_id, "tenant-test");

        let notification = tokio::time::timeout(Duration::from_secs(2), tap.recv())
            .await
            .expect("tap nhận notify")
            .expect("tap recv");
        let wire: WireEvent = serde_json::from_str(notification.payload()).expect("wire JSON");
        assert_eq!(wire.origin, replica_id());
        assert_eq!(wire.event.kind, "notification");

        // 2) Listener nhận phong bì từ origin khác và đẩy vào broadcast local.
        let mut remote_rx = state.events.subscribe();
        let remote_wire = WireEvent {
            origin: format!("other-{}", uuid::Uuid::new_v4()),
            event: TenantEvent {
                tenant_id: "tenant-remote".to_string(),
                user_id: None,
                kind: "order".to_string(),
                payload: json!({ "orderId": "o1" }),
            },
        };
        let encoded = serde_json::to_string(&remote_wire).expect("encode");
        let listener_handle = spawn_listener(state.clone());
        // Chờ listener kịp LISTEN: gửi lại notify cho tới khi broadcast local nhận.
        let mut forwarded = None;
        for _ in 0..30 {
            sqlx::query("SELECT pg_notify($1, $2)")
                .bind(EVENT_CHANNEL)
                .bind(&encoded)
                .execute(&pool)
                .await
                .expect("notify remote");
            if let Ok(Ok(received)) =
                tokio::time::timeout(Duration::from_millis(150), remote_rx.recv()).await
            {
                forwarded = Some(received);
                break;
            }
        }
        let forwarded = forwarded.expect("listener nhận remote");
        assert_eq!(forwarded.tenant_id, "tenant-remote");
        listener_handle.abort();
        let _ = listener_handle.await;

        // 3) Poll fallback đọc notification đã ghi DB.
        let notification_id = format!("poll-{}", uuid::Uuid::new_v4());
        let tenant_id = format!("tenant-poll-{}", uuid::Uuid::new_v4());
        let mut tx = pool.begin().await.expect("tx insert notification");
        sqlx::query("SELECT set_config('app.bypass_rls', 'on', true)")
            .execute(&mut *tx)
            .await
            .expect("bypass");
        sqlx::query(
            "INSERT INTO public.notifications \
               (id, tenant_id, user_id, \"type\", title, body, is_read, created_at) \
             VALUES ($1, $2, 'user-poll', 'ORDER', 'Poll', 'Body', false, now())",
        )
        .bind(&notification_id)
        .bind(&tenant_id)
        .execute(&mut *tx)
        .await
        .expect("insert notification");
        tx.commit().await.expect("commit notification");

        let mut poll_rx = state.events.subscribe();
        let mut cursor = Utc::now() - ChronoDuration::seconds(2);
        poll_notifications(&pool, &mut cursor, &state.events)
            .await
            .expect("poll notifications");
        let polled = tokio::time::timeout(Duration::from_secs(2), poll_rx.recv())
            .await
            .expect("poll nhận notification")
            .expect("poll recv");
        assert_eq!(polled.tenant_id, tenant_id);
        assert_eq!(
            polled.payload.get("id").and_then(Value::as_str),
            Some(notification_id.as_str())
        );

        let _ = sqlx::query("DELETE FROM public.notifications WHERE id = $1")
            .bind(&notification_id)
            .execute(&pool)
            .await;

        // 4) Burst > POLL_LIMIT: keyset phân trang phải lấy đủ tất cả, không mất
        // các dòng sau khi cursor nhảy tới now.
        let burst_prefix = format!("burst-{}-", uuid::Uuid::new_v4());
        let burst_tenant = format!("tenant-burst-{}", uuid::Uuid::new_v4());
        let burst_total = (POLL_LIMIT as usize) + 5;
        let mut insert_tx = pool.begin().await.expect("tx burst");
        sqlx::query("SELECT set_config('app.bypass_rls', 'on', true)")
            .execute(&mut *insert_tx)
            .await
            .expect("bypass burst");
        sqlx::query(
            "INSERT INTO public.notifications \
               (id, tenant_id, user_id, \"type\", title, body, is_read, created_at) \
             SELECT $1 || lpad(g::text, 3, '0'), $2, 'user-burst', 'ORDER', \
                    'Burst', 'Body', false, now() \
               FROM generate_series(1, $3::int) AS g",
        )
        .bind(&burst_prefix)
        .bind(&burst_tenant)
        .bind(burst_total as i32)
        .execute(&mut *insert_tx)
        .await
        .expect("insert burst notifications");
        insert_tx.commit().await.expect("commit burst");

        let mut burst_rx = state.events.subscribe();
        let mut burst_cursor = Utc::now() - ChronoDuration::seconds(1);
        poll_notifications(&pool, &mut burst_cursor, &state.events)
            .await
            .expect("poll burst notifications");
        let mut received: HashSet<String> = HashSet::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while received.len() < burst_total && tokio::time::Instant::now() < deadline {
            match tokio::time::timeout(Duration::from_millis(100), burst_rx.recv()).await {
                Ok(Ok(event)) if event.tenant_id == burst_tenant => {
                    if let Some(id) = event.payload.get("id").and_then(Value::as_str) {
                        if id.starts_with(&burst_prefix) {
                            received.insert(id.to_string());
                        }
                    }
                }
                Ok(Ok(_)) => {}
                Ok(Err(_)) => break,
                Err(_) => {}
            }
        }
        assert_eq!(
            received.len(),
            burst_total,
            "poll phải trả đủ burst > POLL_LIMIT ({} dòng)",
            burst_total
        );

        let mut cleanup_tx = pool.begin().await.expect("tx cleanup burst");
        sqlx::query("SELECT set_config('app.bypass_rls', 'on', true)")
            .execute(&mut *cleanup_tx)
            .await
            .expect("bypass cleanup burst");
        sqlx::query("DELETE FROM public.notifications WHERE tenant_id = $1")
            .bind(&burst_tenant)
            .execute(&mut *cleanup_tx)
            .await
            .expect("delete burst notifications");
        cleanup_tx.commit().await.expect("commit cleanup burst");
        pool.close().await;
    }
}
