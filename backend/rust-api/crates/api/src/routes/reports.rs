use axum::{routing::any, Router};

use crate::{auth::AuthUser, error::ApiError, state::AppState};

/// Báo cáo tenant — KHUNG CHỜ PORT: tổng hợp, đúng hạn, chi phí, đội xe.
///
/// Handler CHỈ kiểm người gọi đã xác thực, KHÔNG kiểm quyền `report:read` (khác
/// với các module khác), rồi trả 501; số liệu thật ở `backend/core-api` — nơi
/// có kiểm quyền đầy đủ.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/reports/summary", any(guard))
        .route("/reports/on-time", any(guard))
        .route("/reports/costs", any(guard))
        .route("/reports/fleet", any(guard))
}

async fn guard(_user: AuthUser) -> ApiError {
    ApiError::NotImplemented
}
