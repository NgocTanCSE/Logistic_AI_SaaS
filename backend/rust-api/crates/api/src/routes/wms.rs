use axum::{routing::any, Router};
use domain::Permission;

use crate::{auth::AuthUser, error::ApiError, state::AppState};

/// Module WMS — KHUNG CHỜ PORT. Mọi path (products, waves, tasks, equipment,
/// packing-sessions) chỉ kiểm một cổng quyền `tasks:read` rồi trả 501; chưa có
/// kiểm quyền riêng theo từng nhóm. Logic thật ở `backend/core-api`.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/wms/products", any(guard))
        .route("/wms/products/:id", any(guard))
        .route("/wms/waves", any(guard))
        .route("/wms/waves/:id", any(guard))
        .route("/wms/waves/allocate", any(guard))
        .route("/wms/tasks", any(guard))
        .route("/wms/tasks/:id", any(guard))
        .route("/wms/tasks/:id/confirm", any(guard))
        .route("/wms/equipment", any(guard))
        .route("/wms/equipment/:id", any(guard))
        .route("/wms/packing-sessions", any(guard))
        .route("/wms/packing-sessions/:id", any(guard))
        .route("/wms/packing-sessions/:id/seal", any(guard))
}

async fn guard(user: AuthUser) -> ApiError {
    match user.require(Permission::TasksRead) {
        Ok(()) => ApiError::NotImplemented,
        Err(error) => error,
    }
}
