//! `GET /api/v1/events` — kênh realtime (Server-Sent Events) thay socket.io
//! `NotificationGateway` của Nest.
//!
//! Vì sao SSE chứ không WebSocket: mọi thứ cần đẩy đều là **một chiều**
//! (server → trình duyệt: có thông báo mới, đơn đổi trạng thái). SSE đi qua
//! HTTP thường nên nginx hiện tại proxy được, không cần nâng cấp giao thức,
//! và tự động reconnect phía client.
//!
//! Cách ly tenant: kênh phát là `broadcast` trong RAM; mỗi subscriber chỉ nhận
//! event có `tenant_id` trùng tenant trong JWT (super admin nhận tất cả) và
//! event gắn `user_id` chỉ tới đúng người đó.
//!
//! Giới hạn đã biết: `broadcast` nằm trong tiến trình, nên nhiều replica cần
//! một bus dùng chung (Redis/NATS). Một instance thì đúng.

use std::convert::Infallible;
use std::time::Duration;

use axum::{
    extract::State,
    response::sse::{Event, KeepAlive, Sse},
    routing::get,
    Router,
};
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tokio_stream::{wrappers::BroadcastStream, Stream, StreamExt};

use crate::{auth::AuthUser, state::AppState};

/// Số event giữ cho client chậm. Trình duyệt chậm hơn mức này sẽ nhận
/// `Lagged` và bỏ qua các event cũ — đúng hơn là giữ RAM tăng vô hạn.
const CHANNEL_CAPACITY: usize = 256;

/// Một event đẩy tới trình duyệt.
#[derive(Debug, Clone)]
pub struct TenantEvent {
    pub tenant_id: String,
    /// `Some` = chỉ gửi cho đúng user này; `None` = mọi user trong tenant.
    pub user_id: Option<String>,
    /// Tên event SSE (`notification`, `order`, …).
    pub kind: String,
    pub payload: Value,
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

/// Phát một event. Không có subscriber ⇒ `Err(SendError)`, bỏ qua: thông báo
/// vẫn đã ghi DB, realtime chỉ là kênh phụ.
pub fn publish(state: &AppState, event: TenantEvent) {
    let _ = state.events.send(event);
}

/// Tiện dụng: phát thông báo vừa ghi cho đúng người nhận.
pub fn notify_user(state: &AppState, tenant_id: &str, user_id: &str, payload: Value) {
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
    );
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
}
