use axum::{routing::any, Router};
use domain::Permission;

use crate::{auth::AuthUser, error::ApiError, state::AppState};

/// Đơn hàng — KHUNG CHỜ PORT, không phải bản đang chạy.
///
/// Mỗi path được khai báo cụ thể (không dùng `*rest` vì matchit không cho một
/// node có `:id` vừa có wildcard `*rest`), nhưng handler chỉ kiểm quyền rồi trả
/// 501. Hành vi thật nằm ở `backend/core-api` cho tới khi module này được port.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/orders", any(guard))
        .route("/orders/:id", any(guard))
        .route("/orders/track/:code", any(guard))
        .route("/orders/assign-trip", any(guard))
        .route("/orders/:id/status", any(guard))
        .route("/orders/:id/partial", any(guard))
        .route("/orders/:id/reschedule", any(guard))
        .route("/orders/:id/live", any(guard))
        .route("/orders/:id/sla", any(guard))
}

/// Gate: kiểm quyền read rồi trả 501 (khung chờ port).
async fn guard(user: AuthUser) -> ApiError {
    match user.require(Permission::OrdersRead) {
        Ok(()) => ApiError::NotImplemented,
        Err(error) => error,
    }
}
