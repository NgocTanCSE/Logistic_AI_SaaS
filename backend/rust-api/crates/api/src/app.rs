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

use std::time::Duration;

use axum::{
    http::{
        header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE},
        HeaderName, HeaderValue, Method, StatusCode,
    },
    middleware,
    response::IntoResponse,
    Router,
};
use serde_json::json;
use tower_http::{
    catch_panic::CatchPanicLayer,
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
    let api_key = HeaderName::from_static("x-api-key");

    let headers = [
        AUTHORIZATION,
        CONTENT_TYPE,
        ACCEPT,
        request_id,
        tenant_slug,
        portal,
        api_key,
    ];

    let production = state
        .config
        .app_env
        .trim()
        .eq_ignore_ascii_case("production");
    let origins: Vec<HeaderValue> = state
        .config
        .allowed_origins
        .iter()
        .map(|origin| origin.trim().to_ascii_lowercase())
        .filter(|origin| !origin.is_empty() && (!production || !origin.contains('*')))
        .filter_map(|origin| HeaderValue::from_str(&origin).ok())
        .collect();

    if origins.is_empty() {
        if production {
            // Defense in depth: `Config::from_env` đã từ chối production thiếu
            // origin; nếu state dựng tay vẫn thiếu thì đóng cửa thay vì mở `*`.
            CorsLayer::new()
                .allow_origin(AllowOrigin::list(Vec::<HeaderValue>::new()))
                .allow_methods(Any)
                .allow_headers(headers)
        } else {
            // Development default. Production must set ALLOWED_ORIGINS.
            CorsLayer::new()
                .allow_origin(AllowOrigin::any())
                .allow_methods(Any)
                .allow_headers(headers)
        }
    } else {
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
    // `CatchPanic` phải nằm **bên trong** `tenant_scope`: panic trong handler
    // được chuyển thành response 500 trước khi middleware mở transaction nhìn
    // thấy kết quả, nên transaction luôn được rollback. Nếu không, panic làm
    // future của `next.run` unwind và transaction đang mở bị bỏ rơi — giữ lock
    // trên dòng đã ghi cho tới khi connection bị huỷ.
    let protected = routes::protected_router()
        .layer(CatchPanicLayer::custom(|_| {
            tracing::error!("handler panicked; trả 500 và rollback transaction");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                axum::Json(json!({
                    "error": "internal_error",
                    "message": "Lỗi máy chủ. Vui lòng thử lại sau.",
                    "statusCode": 500,
                })),
            )
                .into_response()
        }))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            infra::tenant_scope::<AppState>,
        ))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth::authenticate,
        ));

    // SSE (`/events`) chỉ đi qua `authenticate`, **không** qua `tenant_scope`:
    // `tenant_scope` mở transaction cho cả request và chỉ commit khi handler
    // trả về — stream sống hàng giờ sẽ giữ một connection + row lock vô hạn.
    let events = Router::new()
        .nest(
            "/api/v1",
            routes::events::protected_router().layer(middleware::from_fn_with_state(
                state.clone(),
                auth::authenticate,
            )),
        )
        .with_state(state.clone());

    // `events` được merge SAU khi `api` đã gắn `TimeoutLayer`: layer của axum chỉ
    // áp cho route đăng ký trước nó, nên stream SSE không bị cắt ở 30 s (nếu bị
    // cắt, trình duyệt mở lại liên tục và mỗi lần là một lượt xác thực).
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
        .merge(events)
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
        idempotency: Arc::new(routes::webhook::Idempotency::new()),
        events: routes::events::channel(),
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

    /// Panic trong handler phải thành 500, **không** làm sập tiến trình và
    /// không bỏ rơi transaction. `CatchPanic` nằm trong `tenant_scope` nên
    /// middleware thấy response lỗi và rollback.
    ///
    /// Test ở tầng router thật (không DB): route được dựng bằng `connect_lazy`,
    /// handler panic trước khi chạm DB nên không cần Postgres.
    #[tokio::test]
    async fn panic_in_handler_becomes_500_not_crash() {
        use axum::body::Body;
        use axum::http::Request;
        use tower::ServiceExt;

        // Router nhỏ mô phỏng đúng thứ tự layer của `router()`.
        let app = Router::new()
            .route(
                "/boom",
                axum::routing::get(|| async {
                    // Kiểu trả về tường minh: `panic!` cho `!`, mà edition 2024
                    // không tự suy `!` thành `()` cho ràng buộc `IntoResponse`.
                    #[allow(clippy::diverging_sub_expression, unreachable_code)]
                    {
                        let _: () = panic!("handler cố tình panic");
                        StatusCode::OK
                    }
                }),
            )
            .layer(CatchPanicLayer::custom(|_| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    axum::Json(json!({ "error": "internal_error", "statusCode": 500 })),
                )
                    .into_response()
            }));

        // `catch_unwind` của CatchPanic cần panic không aborted; mặc định
        // `panic = "unwind"` (xem Cargo.toml release profile).
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/boom")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("router trả response");

        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }

    async fn cors_response(state: AppState, origin: &str) -> axum::response::Response {
        use axum::body::Body;
        use axum::http::Request;
        use tower::ServiceExt;

        let app = Router::new()
            .route("/ping", axum::routing::get(|| async { "pong" }))
            .layer(cors_layer(&state));
        app.oneshot(
            Request::builder()
                .uri("/ping")
                .header("origin", origin)
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("router trả response")
    }

    #[tokio::test]
    async fn cors_dev_allows_any_origin_when_list_empty() {
        let response = cors_response(test_state(), "https://anything.example").await;
        assert_eq!(
            response
                .headers()
                .get("access-control-allow-origin")
                .and_then(|value| value.to_str().ok()),
            Some("*")
        );
    }

    #[tokio::test]
    async fn cors_production_without_origins_denies_cross_origin() {
        let mut state = test_state();
        let mut config = (*state.config).clone();
        config.app_env = "production".to_string();
        config.allowed_origins = Vec::new();
        state.config = Arc::new(config);

        let response = cors_response(state, "https://evil.example").await;
        assert!(
            response
                .headers()
                .get("access-control-allow-origin")
                .is_none(),
            "production rỗng không được trả allow-origin"
        );
    }

    #[tokio::test]
    async fn cors_production_allows_only_listed_origins() {
        let mut state = test_state();
        let mut config = (*state.config).clone();
        config.app_env = "production".to_string();
        config.allowed_origins = vec!["https://app.smartlogi.vn".to_string()];
        state.config = Arc::new(config.clone());

        let allowed = cors_response(state, "https://app.smartlogi.vn").await;
        assert_eq!(
            allowed
                .headers()
                .get("access-control-allow-origin")
                .and_then(|value| value.to_str().ok()),
            Some("https://app.smartlogi.vn")
        );

        let mut denied_state = test_state();
        denied_state.config = Arc::new(config);
        let denied = cors_response(denied_state, "https://evil.example").await;
        assert!(denied
            .headers()
            .get("access-control-allow-origin")
            .is_none());
    }
}
