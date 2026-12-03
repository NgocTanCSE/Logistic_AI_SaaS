pub mod admin;
pub mod ai;
pub mod auth;
pub mod dashboard;
pub mod finance;
pub mod health;
pub mod inventory;
pub mod logistics;
pub mod meta;
pub mod orders;
pub mod reports;
pub mod tenant;
pub mod wms;

use axum::Router;

use crate::state::AppState;

/// Nhánh công khai: health, meta, login. Không có JWT.
///
/// `app::router` lắp `public_router() + protected_router()` dưới `/api/v1`;
/// hàm này không tự lắp protected vì middleware cần `AppState`.
pub fn public_router() -> Router<AppState> {
    Router::new()
        .merge(health::router())
        .merge(meta::router())
        .merge(auth::router())
}

/// Nhánh cần JWT. Không gắn layer ở đây — xem `app::router`.
pub fn protected_router() -> Router<AppState> {
    Router::new()
        .merge(dashboard::router())
        .merge(ai::router())
        .merge(orders::router())
        .merge(inventory::router())
        .merge(wms::router())
        .merge(logistics::router())
        .merge(finance::router())
        .merge(reports::router())
        .merge(tenant::router())
        .merge(admin::router())
}
