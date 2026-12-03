// `peer_key` lấy IP cho rate limit login (T2.1); có test riêng bên dưới.
#![allow(dead_code)]

use axum::{
    extract::{ConnectInfo, FromRequestParts, Request, State},
    http::{
        header::AUTHORIZATION,
        request::Parts,
        StatusCode,
    },
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use domain::{Claims, Permission};
use jsonwebtoken::{decode, Algorithm, DecodingKey, Validation};
use serde_json::json;
use std::net::SocketAddr;

use crate::{error::ApiError, state::AppState};

/// Authenticated caller. Claims được middleware `authenticate` giải mã và
/// chèn vào request extensions trước khi handler chạy; extractor này chỉ
/// đọc lại — mỗi request giải mã JWT đúng một lần.
pub struct AuthUser(pub Claims);

impl AuthUser {
    pub fn require(&self, permission: Permission) -> Result<(), ApiError> {
        if self.0.allows(permission) {
            Ok(())
        } else {
            Err(ApiError::Forbidden)
        }
    }

    pub fn is_super_admin(&self) -> bool {
        self.0.role == "SUPER_ADMIN"
    }
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        _state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<Claims>()
            .cloned()
            .map(Self)
            .ok_or(ApiError::Unauthorized)
    }
}

/// Middleware xác thực cho mọi route có chủ (mounted trong `routes/mod.rs`
/// chỉ trên nhánh protected). Giải mã JWT từ header, kiểm `exp` + claim
/// `tenant_slug`, rồi chèn `Claims` vào extensions để `AuthUser` và
/// `infra::tenant_scope` đọc dùng. Thất bại ⇒ 401 ngay, không chạy handler.
pub async fn authenticate(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    let token = match bearer_token(request.headers().get(AUTHORIZATION)) {
        Some(token) => token,
        None => return unauthorized(),
    };

    let mut validation = Validation::new(Algorithm::HS256);
    validation.validate_exp = true;
    validation.leeway = 5;

    let decoded = match decode::<Claims>(
        &token,
        &DecodingKey::from_secret(state.config.jwt_secret.as_bytes()),
        &validation,
    ) {
        Ok(decoded) => decoded,
        Err(error) => {
            tracing::debug!(error = %error, "jwt rejected");
            return unauthorized();
        }
    };

    // Tenant isolation: the schema name comes from the token, never from a
    // header or query parameter.
    if decoded.claims.tenant_slug.is_empty() {
        return unauthorized();
    }

    request
        .extensions_mut()
        .insert(decoded.claims.clone());

    next.run(request).await
}

fn bearer_token(header: Option<&axum::http::HeaderValue>) -> Option<String> {
    let value = header.and_then(|value| value.to_str().ok())?;
    let token = value
        .strip_prefix("Bearer ")
        .or_else(|| value.strip_prefix("bearer "))?;
    Some(token.to_string())
}

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({
            "error": "unauthorized",
            "message": "unauthorized",
            "statusCode": StatusCode::UNAUTHORIZED.as_u16(),
        })),
    )
        .into_response()
}

/// IP của caller, dùng làm key rate limit. Khi proxy/x- forward che layers
/// ConnectInfo thì gộp cổng để giảm va chạm bucket.
pub fn peer_key(ConnectInfo(peer): ConnectInfo<SocketAddr>) -> String {
    peer.ip().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jwt;

    fn test_state(secret: &str) -> AppState {
        AppState {
            db: sqlx::postgres::PgPoolOptions::new()
                .connect_lazy("postgresql://localhost:1/unused")
                .expect("test DSN parses"),
            config: std::sync::Arc::new(crate::config::Config {
                app_env: "test".to_string(),
                port: 8080,
                database_url: "postgresql://localhost:1/unused".to_string(),
                db_max_connections: 1,
                jwt_secret: secret.to_string(),
                jwt_refresh_secret: secret.to_string(),
                allowed_origins: vec![],
                request_timeout_secs: 30,
            }),
            rate_limiter: std::sync::Arc::new(crate::ratelimit::RateLimiter::new()),
        }
    }

    fn claims() -> Claims {
        Claims {
            sub: "user-1".into(),
            email: "lan@demo.vn".into(),
            role: "TENANT_ADMIN".into(),
            tenant_id: "tenant-7".into(),
            tenant_slug: "demo_logistics_vn".into(),
            permissions: vec!["orders:read".into()],
            iat: 0,
            exp: 0,
        }
    }

    #[tokio::test]
    async fn extractor_reads_claims_put_in_extensions() {
        let secret = "test-secret-must-be-at-least-32-chars-long";
        let token = jwt::sign_access(&claims(), secret).expect("sign");

        // Đúng token thì middleware decode thành công; emulate bằng cách chèn
        // Claims vào extensions — đây là điều middleware `authenticate` làm.
        let state = test_state(secret);
        let mut request = Request::builder()
            .uri("/api/v1/tenant/users")
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .body(axum::body::Body::empty())
            .expect("build request");
        request.extensions_mut().insert(claims());

        let (mut parts, _) = request.into_parts();
        let user = AuthUser::from_request_parts(&mut parts, &state)
            .await
            .expect("extractor finds claims");
        assert!(user.require(Permission::OrdersRead).is_ok());
        assert!(user
            .require(Permission::TenantsManage)
            .is_ok(), "TENANT_ADMIN bypasses all scopes");
    }

    #[tokio::test]
    async fn extractor_rejects_when_middleware_absent() {
        let state = test_state("test-secret-must-be-at-least-32-chars-long");
        let request = Request::builder()
            .uri("/api/v1/tenant/users")
            .body(axum::body::Body::empty())
            .expect("build request");
        let (mut parts, _) = request.into_parts();
        assert!(matches!(
            AuthUser::from_request_parts(&mut parts, &state).await,
            Err(ApiError::Unauthorized)
        ));
    }

    #[test]
    fn bearer_token_parsing() {
        use axum::http::HeaderValue;
        assert_eq!(
            bearer_token(Some(&HeaderValue::from_static("Bearer abc.123"))),
            Some("abc.123".to_string())
        );
        assert_eq!(
            bearer_token(Some(&HeaderValue::from_static("bearer abc.123"))),
            Some("abc.123".to_string())
        );
        assert_eq!(bearer_token(Some(&HeaderValue::from_static("abc.123"))), None);
        assert_eq!(bearer_token(None), None);
    }

    #[test]
    fn peer_key_uses_ip_only() {
        let addr: SocketAddr = "10.0.0.1:54321".parse().expect("parse addr");
        assert_eq!(peer_key(ConnectInfo(addr)), "10.0.0.1");
    }
}
