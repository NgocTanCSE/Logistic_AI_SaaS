//! Ghép router công khai và router cần JWT.
//!
//! Toàn bộ route chưa port nằm trong `contract.rs` (sinh từ controller Nest).
//! Router dựng từ bảng đó nên method + path luôn khớp hợp đồng; handler tạm
//! trả 501. Khi port một gói B1..B15, thay handler tương ứng và xoá path khỏi
//! `REAL_ROUTES` nếu cần.
//!
//! `REAL_PATHS` là các path đã có router thật (`health`, `auth`); contract
//! router bỏ qua để không khai báo trùng — axum panic khi hai route cùng path.

pub mod auth;
pub mod contract;
pub mod health;
pub mod meta;

use crate::{auth::AuthUser, error::ApiError, state::AppState};
use axum::{
    routing::{delete, get, patch, post, put, MethodRouter},
    Router,
};

/// Path đã có handler thật ở module riêng.
const REAL_PATHS: &[&str] = &[
    "/api/v1/health",
    "/api/v1/auth/login",
    "/api/v1/tenant/auth/login",
    "/api/v1/tenant/auth/google",
    "/api/v1/tenant/auth/refresh",
    "/api/v1/tenant/auth/forgot-password",
    "/api/v1/tenant/auth/reset-password",
    "/api/v1/tenant/auth/tenants",
    "/api/v1/tenant/auth/change-password",
    "/api/v1/tenant/auth/profile",
    "/api/v1/mobile/auth/login",
    "/api/v1/mobile/auth/google",
    "/api/v1/mobile/auth/refresh",
    "/api/v1/mobile/auth/forgot-password",
    "/api/v1/mobile/auth/reset-password",
    "/api/v1/api-keys/verify",
    // B2 — client + admin auth (Google còn pending).
    "/api/v1/client/auth/login",
    "/api/v1/client/auth/google",
    "/api/v1/client/auth/refresh",
    "/api/v1/client/auth/forgot-password",
    "/api/v1/client/auth/reset-password",
    "/api/v1/client/auth/change-password",
    "/api/v1/client/auth/profile",
    "/api/v1/admin/auth/login",
    "/api/v1/admin/auth/google",
    "/api/v1/admin/auth/refresh",
    "/api/v1/admin/auth/forgot-password",
    "/api/v1/admin/auth/reset-password",
    "/api/v1/admin/auth/change-password",
    "/api/v1/admin/auth/profile",
];

/// Nhánh công khai: health, meta, login + route public chưa port (501).
pub fn public_router() -> Router<AppState> {
    Router::new()
        .merge(health::router())
        .merge(meta::router())
        .merge(auth::public_router())
        .merge(contract_router(true))
}

/// Nhánh cần JWT. Middleware `authenticate` + `tenant_scope` gắn ở `app::router`.
pub fn protected_router() -> Router<AppState> {
    auth::protected_router().merge(contract_router(false))
}

fn contract_router(public: bool) -> Router<AppState> {
    let mut router = Router::new();

    for def in contract::ROUTES {
        if def.public != public || REAL_PATHS.contains(&def.path) {
            continue;
        }

        // Router đã nest dưới `/api/v1` nên cắt tiền tố khi đăng ký.
        let path = def.path.strip_prefix("/api/v1").unwrap_or(def.path);
        router = router.route(path, method_router(def.method, public));
    }

    router
}

fn method_router(method: &str, public: bool) -> MethodRouter<AppState> {
    match (method, public) {
        ("GET", true) => get(public_pending),
        ("POST", true) => post(public_pending),
        ("PATCH", true) => patch(public_pending),
        ("PUT", true) => put(public_pending),
        ("DELETE", true) => delete(public_pending),
        ("GET", false) => get(protected_pending),
        ("POST", false) => post(protected_pending),
        ("PATCH", false) => patch(protected_pending),
        ("PUT", false) => put(protected_pending),
        ("DELETE", false) => delete(protected_pending),
        _ => get(protected_pending),
    }
}

/// Route public chưa port: không đòi JWT, trả 501 thay vì 401.
async fn public_pending() -> ApiError {
    ApiError::NotImplemented
}

/// Route cần JWT nhưng chưa port: `AuthUser` đảm bảo 401 trước khi trả 501.
async fn protected_pending(_user: AuthUser) -> ApiError {
    ApiError::NotImplemented
}
