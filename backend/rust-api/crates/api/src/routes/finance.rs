use axum::{routing::any, Router};
use domain::Permission;

use crate::{auth::AuthUser, error::ApiError, state::AppState};

/// Tài chính — KHUNG CHỜ PORT. Mọi path (COD, bank-transactions, expenses,
/// invoices) dùng chung một cổng quyền `billing:read` rồi trả 501, chưa tách
/// quyền theo từng nhóm; logic thật ở `backend/core-api`.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/finance/cod-remittances", any(guard))
        .route("/finance/cod-remittances/:id", any(guard))
        .route("/finance/cod-remittances/:id/submit", any(guard))
        .route("/finance/cod-remittances/:id/reconcile", any(guard))
        .route("/finance/bank-transactions", any(guard))
        .route("/finance/bank-transactions/:id", any(guard))
        .route("/finance/expenses", any(guard))
        .route("/finance/expenses/:id", any(guard))
        .route("/finance/expenses/:id/decision", any(guard))
        .route("/finance/invoices", any(guard))
        .route("/finance/invoices/:id", any(guard))
        .route("/finance/invoices/:id/payments", any(guard))
}

async fn guard(user: AuthUser) -> ApiError {
    match user.require(Permission::BillingRead) {
        Ok(()) => ApiError::NotImplemented,
        Err(error) => error,
    }
}
