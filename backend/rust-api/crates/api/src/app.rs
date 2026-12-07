use std::time::Duration;

use axum::{
    http::{
        header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE},
        HeaderName, HeaderValue, Method,
    },
    middleware, Router,
};
use tower_http::{
    cors::{AllowOrigin, Any, CorsLayer},
    request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer},
    timeout::TimeoutLayer,
    trace::TraceLayer,
};

use crate::{auth, routes, state::AppState};

fn cors_layer(state: &AppState) -> CorsLayer {
    let request_id = HeaderName::from_static("x-request-id");
    let tenant_slug = HeaderName::from_static("x-tenant-slug");
    let portal = HeaderName::from_static("x-portal");

    let headers = [
        AUTHORIZATION,
        CONTENT_TYPE,
        ACCEPT,
        request_id,
        tenant_slug,
        portal,
    ];

    if state.config.allowed_origins.is_empty() {
        // Development default. Production must set ALLOWED_ORIGINS.
        CorsLayer::new()
            .allow_origin(AllowOrigin::any())
            .allow_methods(Any)
            .allow_headers(headers)
    } else {
        let origins: Vec<HeaderValue> = state
            .config
            .allowed_origins
            .iter()
            .filter_map(|origin| HeaderValue::from_str(origin).ok())
            .collect();

        CorsLayer::new()
            .allow_origin(AllowOrigin::list(origins))
            .allow_methods([
                Method::GET,
                Method::POST,
                Method::PATCH,
                Method::PUT,
                Method::DELETE,
                Method::OPTIONS,
            ])
            .allow_headers(headers)
            .allow_credentials(true)
    }
}

pub fn router(state: AppState) -> Router {
    let timeout = Duration::from_secs(state.config.request_timeout_secs.max(5));
    let cors = cors_layer(&state);

    // Nhánh cần đăng nhập, bọc 2 middleware theo đúng thứ tự của Nest:
    //   authenticate  giải mã JWT, chèn Claims vào extensions
    //   tenant_scope  mở transaction, SET search_path + app.tenant_id, commit sau handler
    //
    // Trong axum, layer gắn SAU là lớp NGOÀI, nên `authenticate` phải được gắn
    // sau `tenant_scope` để nó chạy trước.
    let protected = routes::protected_router()
        .layer(middleware::from_fn_with_state(
            state.clone(),
            infra::tenant_scope::<AppState>,
        ))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth::authenticate,
        ));

    let api = Router::new()
        .nest("/api/v1", routes::public_router().merge(protected))
        .layer(PropagateRequestIdLayer::new(HeaderName::from_static(
            "x-request-id",
        )))
        .layer(SetRequestIdLayer::new(
            HeaderName::from_static("x-request-id"),
            MakeRequestUuid,
        ))
        .layer(TraceLayer::new_for_http())
        .layer(TimeoutLayer::new(timeout))
        .layer(cors)
        .with_state(state.clone());

    // Một binary phục vụ cả API và tĩnh: `STATIC_DIR` trỏ tới `crates/<portal>/dist`.
    // Route không khớp file thì trả `index.html` để router phía client xử lý
    // (deep link `/orders/SLG-...` không được 404).
    match state.config.static_dir.as_deref() {
        Some(dir) => {
            let index = format!("{}/index.html", dir.trim_end_matches('/'));
            api.fallback_service(
                tower_http::services::ServeDir::new(dir)
                    .fallback(tower_http::services::ServeFile::new(index)),
            )
        }
        None => api,
    }
}

#[cfg(test)]
/// Dựng state không cần DB thật. `connect_lazy` chỉ parse URL.
pub(crate) fn test_state() -> AppState {
    use std::sync::Arc;

    use crate::{config::Config, ratelimit::RateLimiter};

    let config = Config {
        app_env: "test".to_string(),
        port: 0,
        database_url: "postgres://user:pass@127.0.0.1:5432/smartlogi".to_string(),
        db_max_connections: 1,
        jwt_secret: "test-only-secret-at-least-32-characters".to_string(),
        jwt_refresh_secret: "test-only-refresh-at-least-32-chars".to_string(),
        allowed_origins: Vec::new(),
        request_timeout_secs: 30,
        google_client_id: None,
        stripe_secret_key: None,
        stripe_webhook_secret: None,
        static_dir: None,
        s3_endpoint: None,
        s3_bucket: None,
        s3_region: None,
        s3_access_key: None,
        s3_secret_key: None,
        gps_auth_token: None,
        gps_udp_port: 0,
        webhook_auth_token: None,
        allow_insecure_webhooks: false,
        ai_api_key: None,
    };

    let db = sqlx::PgPool::connect_lazy(&config.database_url).expect("DATABASE_URL hợp lệ");

    AppState {
        db,
        config: Arc::new(config),
        rate_limiter: Arc::new(RateLimiter::new()),
        idempotency: Arc::new(routes::webhook::Idempotency::default()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    /// axum 0.8 panic ngay khi `.route(":id", ...)`. Test này bắt lỗi đó mà
    /// `cargo check` không thấy.
    #[tokio::test]
    async fn router_builds_without_path_panic() {
        // `connect_lazy` cần Tokio context; test async để có runtime.
        let _router = router(test_state());
    }

    /// `STATIC_DIR` bật nhánh phục vụ tĩnh; router vẫn dựng được (không panic
    /// vì fallback service) và API vẫn giữ nguyên dưới `/api/v1`.
    #[tokio::test]
    async fn router_accepts_static_dir_without_panic() {
        let mut state = test_state();
        let dir = std::env::temp_dir().join("smartlogi-static-test");
        std::fs::create_dir_all(&dir).expect("tạo thư mục");
        std::fs::write(dir.join("index.html"), "<!doctype html><title>t</title>").expect("ghi");

        let mut config = (*state.config).clone();
        config.static_dir = Some(dir.to_string_lossy().to_string());
        state.config = Arc::new(config);

        let _router = router(state);
    }

    #[test]
    fn contract_has_287_routes_and_axum_params() {
        assert_eq!(routes::contract::ROUTES.len(), 287);
        for route in routes::contract::ROUTES {
            assert!(
                !route
                    .path
                    .split('/')
                    .any(|segment| segment.starts_with(':')),
                "path còn cú pháp cũ: {}",
                route.path
            );
        }
    }
}
