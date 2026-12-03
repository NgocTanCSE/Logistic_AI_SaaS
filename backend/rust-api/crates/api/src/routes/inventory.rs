use axum::{routing::any, Router};
use domain::Permission;

use crate::{auth::AuthUser, error::ApiError, state::AppState};

/// Tồn kho — KHUNG CHỜ PORT. Mọi handler trả 501 sau khi kiểm quyền; hành vi
/// thật vẫn ở `backend/core-api`.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/inventory", any(guard))
        .route("/inventory/:id", any(guard))
        .route("/inventory/adjust", any(guard))
        .route("/inventory/receive", any(guard))
        .route("/inventory/putaway-suggestion", any(guard))
        .route("/inventory/ledger", any(guard))
        .route("/inventory/ledger/:id", any(guard))
        .route("/inventory/cycle-counts", any(guard))
        .route("/inventory/cycle-counts/:id", any(guard))
        .route("/inventory/cycle-counts/:id/submit", any(guard))
        .route("/inventory/cycle-counts/:id/approve", any(guard))
}

/// Gate: kiểm quyền read rồi trả 501.
async fn guard(user: AuthUser) -> ApiError {
    match user.require(Permission::InventoryRead) {
        Ok(()) => ApiError::NotImplemented,
        Err(error) => error,
    }
}
