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

use axum::{
    extract::{FromRequestParts, Request, State},
    http::{header::AUTHORIZATION, request::Parts, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use domain::Claims;
use jsonwebtoken::{decode, Algorithm, DecodingKey, Validation};
use serde_json::json;

use crate::{error::ApiError, state::AppState};
use infra::DbTime;

pub struct AuthUser(pub Claims);

impl AuthUser {
    pub fn require(&self, permission: domain::Permission) -> Result<(), ApiError> {
        if self.0.allows(permission) {
            Ok(())
        } else {
            Err(ApiError::Forbidden)
        }
    }

    /// Kiểm ranh giới app: tài khoản phải được cấp app sở hữu thực thể.
    ///
    /// Dùng ở route **ghi** của một miền nghiệp vụ. Quyền (`Permission`) nói
    /// người dùng được làm gì; `app` nói họ làm việc đó ở sản phẩm nào. Thiếu
    /// lớp này thì app Điều phối gọi được API ghi tồn kho chỉ vì người dùng
    /// mang quyền `inventory:adjust` từ vai trò quản lý kho.
    ///
    /// `SUPER_ADMIN` bỏ qua để trang giám sát nền tảng còn dùng được.
    pub fn require_app(&self, app: &str) -> Result<(), ApiError> {
        if self.0.role == "SUPER_ADMIN" || self.0.can_enter(app) {
            Ok(())
        } else {
            Err(ApiError::Forbidden)
        }
    }

    /// Như `require_app` nhưng nhận nhiều app — dùng cho route ghi mà hơn một
    /// sản phẩm cùng được phép (ví dụ tài xế khai nộp COD, cũng là thao tác của
    /// app Kế toán).
    pub fn require_any_app(&self, apps: &[&str]) -> Result<(), ApiError> {
        if self.0.role == "SUPER_ADMIN" || apps.iter().any(|app| self.0.can_enter(app)) {
            Ok(())
        } else {
            Err(ApiError::Forbidden)
        }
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

pub async fn authenticate(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    // Hai cách xác thực cho route bảo vệ:
    //   1. `Authorization: Bearer <jwt>` — phiên người dùng các portal.
    //   2. `X-API-Key: <key>` (hoặc Bearer là raw API key) — tích hợp hệ thống
    //      ngoài bằng khoá tạo ở `/api-keys`; quyền chỉ gồm `scopes` của khoá.
    // Khoá API được tra hash SHA-256 trong `tenant_api_keys`; token JWT hợp lệ
    // luôn được ưu tiên khi gửi qua Authorization.
    let api_key_header = request
        .headers()
        .get("x-api-key")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);

    let claims = if let Some(raw_key) = api_key_header {
        match api_key_claims(&state, &raw_key).await {
            Some(claims) => claims,
            None => {
                tracing::debug!("api key rejected");
                return unauthorized();
            }
        }
    } else {
        let token = match bearer_token(request.headers().get(AUTHORIZATION)) {
            Some(token) => token,
            None => return unauthorized(),
        };

        let mut validation = Validation::new(Algorithm::HS256);
        validation.validate_exp = true;
        validation.leeway = 5;

        match decode::<Claims>(
            &token,
            &DecodingKey::from_secret(state.config.jwt_secret.as_bytes()),
            &validation,
        ) {
            Ok(decoded) => decoded.claims,
            Err(error) => {
                // Không phải JWT: thử coi Bearer là API key (tiện cho client
                // ngoài chỉ gửi được header Authorization).
                if let Some(claims) = api_key_claims(&state, &token).await {
                    claims
                } else {
                    tracing::debug!(error = %error, "jwt rejected");
                    return unauthorized();
                }
            }
        }
    };

    let has_tenant = !claims.tenant_slug.is_empty() || !claims.schema_name.is_empty();
    let is_platform = claims.role == "SUPER_ADMIN" && claims.schema_name == "public";
    if claims.sub.is_empty() || (!has_tenant && !is_platform) {
        return unauthorized();
    }

    if let Some(header_slug) = request
        .headers()
        .get("x-tenant-slug")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        let token_slug = claims.tenant_slug.trim();
        let token_schema = claims.schema_name.trim();
        let matches_token = header_slug == token_slug
            || header_slug == token_schema
            || header_slug.replace('-', "_") == token_schema;

        if !matches_token && !is_platform {
            tracing::warn!(
                token_slug = %token_slug,
                header_slug = %header_slug,
                "x-tenant-slug does not match token tenant"
            );
            return (
                StatusCode::FORBIDDEN,
                Json(json!({
                    "error": "forbidden",
                    "message": "x-tenant-slug không khớp tenant trong token.",
                    "statusCode": StatusCode::FORBIDDEN.as_u16(),
                })),
            )
                .into_response();
        }
    }

    request.extensions_mut().insert(claims.clone());

    let path = request.uri().path();
    match claims.allows_path(path) {
        Some(true) => {}
        Some(false) => {
            tracing::warn!(
                role = %claims.role,
                portal = %claims.portal,
                path = %path,
                "token portal does not own this route"
            );
            return (
                StatusCode::FORBIDDEN,
                Json(json!({
                    "error": "forbidden",
                    "message": "Tài khoản này không thuộc site của chức năng được gọi.",
                    "statusCode": StatusCode::FORBIDDEN.as_u16(),
                })),
            )
                .into_response();
        }
        None => {
            tracing::warn!(portal = %claims.portal, "unknown portal claim");
            return unauthorized();
        }
    }

    next.run(request).await
}

/// Dựng `Claims` cho một API key tenant hợp lệ.
///
/// Vai trò giả `API_KEY` không map sang `Role` nào nên `Claims::allows` chỉ
/// chấp nhận đúng `scopes` của khoá (hoặc `*`); `apps` gồm các app nhân viên
/// để `allows_path` cho qua route nghiệp vụ tenant nhưng không mở cổng khách
/// hàng / tài xế / admin nền tảng.
fn api_key_claims_from(
    key_id: &str,
    tenant_id: &str,
    tenant_slug: &str,
    scopes: Vec<String>,
) -> Claims {
    let permissions: Vec<String> = scopes
        .into_iter()
        .map(|scope| scope.trim().to_string())
        .filter(|scope| !scope.is_empty())
        .collect();
    let apps: Vec<domain::AppRef> = ["oms", "wms", "pack", "tms", "fin"]
        .iter()
        .filter_map(|id| domain::app_by_id(id))
        .map(domain::AppRef::from)
        .collect();

    Claims {
        sub: format!("api-key:{key_id}"),
        email: String::new(),
        role: "API_KEY".to_string(),
        tenant_id: tenant_id.to_string(),
        tenant_slug: tenant_slug.to_string(),
        schema_name: "public".to_string(),
        roles: vec!["API_KEY".to_string()],
        permissions,
        portal: "tenant".to_string(),
        apps,
        iat: 0,
        exp: 0,
    }
}

/// Băm thô SHA-256 (hex chữ thường) cho API key. Chỉ hash được lưu trong DB,
/// raw key chỉ trả một lần khi tạo/seed.
pub fn hash_api_key(raw_key: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(raw_key.as_bytes());
    format!("{:x}", hasher.finalize())
}

/// Dữ liệu key khách hàng tìm được theo hash.
#[derive(Debug, Clone)]
pub(crate) struct ClientApiKeyMatch {
    pub key_id: String,
    pub scopes: Vec<String>,
    pub tenant_id: String,
    pub tenant_slug: String,
    pub email: String,
}

/// Kiểm trạng thái sống của client API key + client + tenant; tách pure để test
/// revoke/tenant bị khoá không phụ thuộc DB.
pub(crate) fn client_key_is_active(
    revoked_at: Option<DbTime>,
    deleted_at: Option<DbTime>,
    client_deleted_at: Option<DbTime>,
    client_status: &str,
    tenant_status: &str,
) -> bool {
    revoked_at.is_none()
        && deleted_at.is_none()
        && client_deleted_at.is_none()
        && client_status == "ACTIVE"
        && tenant_status == "ACTIVE"
}

/// Tra `client_api_keys` theo hash SHA-256 trong transaction bypass RLS (bảng
/// `clients`/`client_users` có RLS và lúc xác thực chưa biết tenant).
pub(crate) async fn find_client_api_key(
    pool: &sqlx::PgPool,
    digest: &str,
) -> Option<ClientApiKeyMatch> {
    let mut tx = pool.begin().await.ok()?;
    sqlx::query("SELECT set_config('app.bypass_rls', 'on', true)")
        .execute(&mut *tx)
        .await
        .ok()?;

    type Row = (
        String,
        Option<Vec<String>>,
        Option<DbTime>,
        Option<DbTime>,
        String,
        String,
        Option<DbTime>,
        String,
        String,
        Option<String>,
    );

    let row: Option<Row> = sqlx::query_as(
        r#"SELECT k.id, k.scopes, k.revoked_at, k.deleted_at,
                  c.tenant_id, c.status, c.deleted_at, t.slug, t.status,
                  (SELECT cu.email FROM client_users cu
                    WHERE cu.client_id = c.id AND cu.status = 'ACTIVE'
                    ORDER BY cu.email LIMIT 1)
           FROM client_api_keys k
           JOIN clients c ON c.id = k.client_id
           JOIN "Tenant" t ON t.id = c.tenant_id
           WHERE k.key_hash = $1 AND t.deleted_at IS NULL
           LIMIT 1"#,
    )
    .bind(digest)
    .fetch_optional(&mut *tx)
    .await
    .ok()?;

    let _ = tx.rollback().await;

    let (
        key_id,
        scopes,
        revoked_at,
        deleted_at,
        tenant_id,
        client_status,
        client_deleted_at,
        tenant_slug,
        tenant_status,
        email,
    ) = row?;

    let valid = client_key_is_active(
        revoked_at,
        deleted_at,
        client_deleted_at,
        &client_status,
        &tenant_status,
    );
    if !valid {
        return None;
    }

    Some(ClientApiKeyMatch {
        key_id,
        scopes: scopes.unwrap_or_default(),
        tenant_id,
        tenant_slug,
        email: email.unwrap_or_default(),
    })
}

async fn api_key_claims(state: &AppState, raw_key: &str) -> Option<Claims> {
    let raw_key = raw_key.trim();
    if raw_key.is_empty() {
        return None;
    }

    let digest = hash_api_key(raw_key);

    // Bảng `tenant_api_keys` thuộc lớp platform (không RLS), join `Tenant` để
    // kiểm trạng thái; chỉ khoá chưa thu hồi/chưa xoá của tenant ACTIVE mới
    // dùng được.
    let row: Option<(String, String, String, Vec<String>, bool)> = sqlx::query_as(
        r#"SELECT k.id, t.id, t.slug, k.scopes,
                  (k.revoked_at IS NULL AND k.deleted_at IS NULL AND t.status = 'ACTIVE')
           FROM tenant_api_keys k
           JOIN "Tenant" t ON t.id = k.tenant_id
           WHERE k.key_hash = $1
           LIMIT 1"#,
    )
    .bind(&digest)
    .fetch_optional(&state.db)
    .await
    .ok()?;

    if let Some((key_id, tenant_id, tenant_slug, scopes, valid)) = row {
        if !valid {
            return None;
        }
        return Some(api_key_claims_from(
            &key_id,
            &tenant_id,
            &tenant_slug,
            scopes,
        ));
    }

    // Không khớp tenant key: thử client API key (Customer Portal).
    let client = find_client_api_key(&state.db, &digest).await?;
    Some(client_api_key_claims_from(
        &client.key_id,
        &client.tenant_id,
        &client.tenant_slug,
        client.scopes,
        &client.email,
    ))
}

/// Dựng `Claims` cho client API key: role `CUSTOMER_CLIENT`, portal `customer`,
/// nhưng quyền bị giới hạn đúng theo `scopes` (chỉ các quyền thuộc vai trò khách
/// hàng, không wildcard) — `Claims::allows` nhận diện tiền tố `sub` để không
/// fallback sang toàn bộ quyền mặc định của role.
pub(crate) fn client_api_key_claims_from(
    key_id: &str,
    tenant_id: &str,
    tenant_slug: &str,
    scopes: Vec<String>,
    email: &str,
) -> Claims {
    let allowed = domain::Role::CustomerClient.default_permissions();
    let mut permissions: Vec<String> = Vec::new();
    for scope in scopes {
        let scope = scope.trim();
        if scope.is_empty() || scope == "*" || !allowed.contains(&scope) {
            continue;
        }
        if !permissions.iter().any(|existing| existing == scope) {
            permissions.push(scope.to_string());
        }
    }

    let apps: Vec<domain::AppRef> = domain::app_by_id("customer")
        .into_iter()
        .map(domain::AppRef::from)
        .collect();

    Claims {
        sub: format!("client-api-key:{key_id}"),
        email: email.to_string(),
        role: "CUSTOMER_CLIENT".to_string(),
        tenant_id: tenant_id.to_string(),
        tenant_slug: tenant_slug.to_string(),
        schema_name: "public".to_string(),
        roles: vec!["CUSTOMER_CLIENT".to_string()],
        permissions,
        portal: "customer".to_string(),
        apps,
        iat: 0,
        exp: 0,
    }
}

fn bearer_token(header: Option<&axum::http::HeaderValue>) -> Option<String> {
    let value = header.and_then(|value| value.to_str().ok())?;
    let token = value
        .strip_prefix("Bearer ")
        .or_else(|| value.strip_prefix("bearer "))?;
    Some(token.to_string())
}

pub fn constant_time_eq(left: &str, right: &str) -> bool {
    let left = left.as_bytes();
    let right = right.as_bytes();
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0_u8;
    for (a, b) in left.iter().zip(right.iter()) {
        diff |= a ^ b;
    }
    diff == 0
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
            }),
            rate_limiter: std::sync::Arc::new(crate::ratelimit::RateLimiter::new()),
            idempotency: std::sync::Arc::new(crate::routes::webhook::Idempotency),
            events: crate::routes::events::channel(),
        }
    }

    fn claims() -> Claims {
        Claims {
            sub: "user-1".into(),
            email: "lan@demo.vn".into(),
            role: "TENANT_ADMIN".into(),
            tenant_id: "tenant-7".into(),
            tenant_slug: "demo_logistics_vn".into(),
            schema_name: "demo_logistics_vn".into(),
            roles: vec!["TENANT_ADMIN".into()],
            permissions: vec!["orders:read".into()],
            portal: "tenant".into(),
            apps: Vec::new(),
            iat: 0,
            exp: 0,
        }
    }

    #[tokio::test]
    async fn extractor_reads_claims_put_in_extensions() {
        let secret = "test-secret-must-be-at-least-32-chars-long";
        let token = jwt::sign_access(&claims(), secret).expect("sign");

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
        assert_eq!(user.0.role, "TENANT_ADMIN");

        assert!(user.0.allows(domain::Permission::UsersRead));
        assert!(!user.0.allows(domain::Permission::TenantsManage));

        assert!(user.require_app("oms").is_ok());
    }

    #[test]
    fn warehouse_manager_cannot_write_through_the_transport_app() {
        let mut claims = claims();
        claims.role = "WAREHOUSE_MANAGER".into();
        claims.roles = vec!["WAREHOUSE_MANAGER".into()];
        claims.apps = Vec::new();
        let user = AuthUser(claims);

        // App kho sở hữu tồn kho; mang vai trò quản lý kho thì qua.
        assert!(user.require_app("wms").is_ok());
        // Dù token có `inventory:adjust`, app điều phối không được ghi tồn.
        assert!(user.require_app("tms").is_err());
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
        assert_eq!(
            bearer_token(Some(&HeaderValue::from_static("abc.123"))),
            None
        );
        assert_eq!(bearer_token(None), None);
    }

    #[test]
    fn api_key_hash_is_sha256_hex() {
        // SHA-256("abc") chuẩn FIPS 180-4.
        assert_eq!(
            hash_api_key("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_ne!(hash_api_key("key-a"), hash_api_key("key-b"));
        assert_eq!(hash_api_key("key-a").len(), 64);
    }

    #[test]
    fn client_api_key_claims_only_grant_scopes_and_customer_portal() {
        let claims = client_api_key_claims_from(
            "ck1",
            "tenant-7",
            "demo-logistics-vn",
            vec![
                "orders:read".to_string(),
                "clients:manage".to_string(),
                "*".to_string(),
                "users:invite".to_string(),
            ],
            "client@customer.vn",
        );
        assert_eq!(claims.sub, "client-api-key:ck1");
        assert_eq!(claims.email, "client@customer.vn");
        assert_eq!(claims.role, "CUSTOMER_CLIENT");
        assert_eq!(claims.portal, "customer");
        assert_eq!(claims.tenant_id, "tenant-7");
        assert_eq!(claims.schema_name, "public");
        // Chỉ scope hợp lệ của khách được giữ; wildcard và quyền ngoài bị loại.
        assert_eq!(claims.permissions, vec!["orders:read", "clients:manage"]);
        assert!(claims.allows(domain::Permission::OrdersRead));
        assert!(claims.allows(domain::Permission::ClientsManage));
        assert!(
            !claims.allows(domain::Permission::OrdersCreate),
            "role CUSTOMER_CLIENT không được kéo theo quyền ngoài scope"
        );
        assert!(!claims.allows(domain::Permission::UsersInvite));
        assert!(claims.can_enter("customer"));
        assert!(!claims.can_enter("platform"));
        assert_eq!(claims.allows_path("/client/orders"), Some(true));
        assert_eq!(claims.allows_path("/orders"), Some(false));
        assert_eq!(claims.allows_path("/admin/tenants"), Some(false));
    }

    #[test]
    fn revoked_or_inactive_client_api_key_is_rejected() {
        let epoch = DbTime::from(chrono::DateTime::from_timestamp(0, 0).expect("epoch"));
        assert!(client_key_is_active(None, None, None, "ACTIVE", "ACTIVE"));
        assert!(
            !client_key_is_active(Some(epoch), None, None, "ACTIVE", "ACTIVE"),
            "key đã revoke phải bị từ chối ngay"
        );
        assert!(!client_key_is_active(
            None,
            Some(epoch),
            None,
            "ACTIVE",
            "ACTIVE"
        ));
        assert!(!client_key_is_active(
            None, None, None, "INACTIVE", "ACTIVE"
        ));
        assert!(!client_key_is_active(
            None,
            None,
            None,
            "ACTIVE",
            "SUSPENDED"
        ));
        assert!(!client_key_is_active(
            None,
            None,
            Some(epoch),
            "ACTIVE",
            "ACTIVE"
        ));
    }

    #[test]
    fn client_api_key_claims_ignore_unknown_and_wildcard_scopes() {
        let claims = client_api_key_claims_from(
            "ck2",
            "t",
            "s",
            vec!["*".to_string(), "users:invite".to_string()],
            "",
        );
        assert!(claims.permissions.is_empty());
        assert!(!claims.allows(domain::Permission::OrdersRead));
        assert!(!claims.allows(domain::Permission::OrdersCreate));
        assert!(!claims.allows(domain::Permission::TenantsManage));
    }

    #[test]
    fn api_key_claims_only_grant_scopes_and_staff_apps() {
        let claims = api_key_claims_from(
            "k1",
            "tenant-7",
            "demo-logistics-vn",
            vec!["orders:read".to_string(), " ".to_string()],
        );
        assert_eq!(claims.sub, "api-key:k1");
        assert_eq!(claims.role, "API_KEY");
        assert_eq!(claims.schema_name, "public");
        assert!(claims.allows(domain::Permission::OrdersRead));
        assert!(!claims.allows(domain::Permission::OrdersCreate));
        assert!(!claims.allows(domain::Permission::TenantsManage));
        assert!(claims.can_enter("oms"));
        assert!(!claims.can_enter("platform"));
        assert_eq!(claims.allows_path("/orders"), Some(true));
        assert_eq!(claims.allows_path("/client/orders"), Some(false));

        let wildcard = api_key_claims_from("k2", "t", "s", vec!["*".to_string()]);
        assert!(wildcard.allows(domain::Permission::OrdersCreate));
        assert!(!wildcard.can_enter("platform"));
    }
}
