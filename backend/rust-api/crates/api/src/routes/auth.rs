//! Xác thực: login tenant/mobile, refresh, quên/đổi mật khẩu, profile,
//! danh sách tenant cho ô chọn ở trang đăng nhập, và verify API key.
//!
//! Bám sát `backend/core-api/src/modules/iam/auth/auth.service.ts`:
//! - access token 1 ngày, refresh 7 ngày, cùng secret với Nest;
//! - role phải nằm trong allow-list của portal;
//! - quyền là hợp của mọi role;
//! - mật khẩu là bcrypt, verify trong `spawn_blocking`.
//!
//! Route Google chưa port (cần verify ID token + Google client id) nên trả
//! 501 có chủ đích; gói B1b sẽ làm.

use std::net::SocketAddr;
use std::time::Duration;

use axum::{
    extract::{ConnectInfo, Query, State},
    http::HeaderMap,
    routing::{get, post},
    Json, Router,
};
use domain::Claims;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use infra::DbTime;

use crate::{
    auth::{peer_key, AuthUser},
    error::ApiError,
    jwt,
    state::AppState,
};

const RESET_TOKEN_TTL_MINUTES: i64 = 15;

/// Path public đã port — dùng cho `routes::MODULES` và test chống khai trùng.
pub const PUBLIC_PATHS: &[&str] = &[
    "POST /api/v1/auth/login",
    "POST /api/v1/tenant/auth/login",
    "POST /api/v1/tenant/auth/google",
    "POST /api/v1/auth/refresh-token",
    "POST /api/v1/tenant/auth/refresh",
    "POST /api/v1/tenant/auth/forgot-password",
    "POST /api/v1/tenant/auth/reset-password",
    "GET /api/v1/tenant/auth/tenants",
    "POST /api/v1/mobile/auth/login",
    "POST /api/v1/mobile/auth/google",
    "POST /api/v1/mobile/auth/refresh",
    "POST /api/v1/mobile/auth/forgot-password",
    "POST /api/v1/mobile/auth/reset-password",
    "POST /api/v1/api-keys/verify",
    "POST /api/v1/client/auth/login",
    "POST /api/v1/client/auth/google",
    "POST /api/v1/client/auth/refresh",
    "POST /api/v1/client/auth/forgot-password",
    "POST /api/v1/client/auth/reset-password",
    "POST /api/v1/admin/auth/login",
    "POST /api/v1/admin/auth/google",
    "POST /api/v1/admin/auth/refresh",
    "POST /api/v1/admin/auth/forgot-password",
    "POST /api/v1/admin/auth/reset-password",
];

/// Path cần JWT đã port.
pub const PROTECTED_PATHS: &[&str] = &[
    "POST /api/v1/tenant/auth/change-password",
    "GET /api/v1/tenant/auth/profile",
    "PATCH /api/v1/tenant/auth/profile",
    "POST /api/v1/client/auth/change-password",
    "GET /api/v1/client/auth/profile",
    "PATCH /api/v1/client/auth/profile",
    "POST /api/v1/admin/auth/change-password",
    "GET /api/v1/admin/auth/profile",
    "PATCH /api/v1/admin/auth/profile",
];

const PORTAL_ALLOWED_ROLES: &[(&str, &[&str])] = &[
    (
        "tenant",
        &[
            "TENANT_ADMIN",
            "TENANT_USER",
            "WAREHOUSE_MANAGER",
            "WAREHOUSE_STAFF",
            "LOGISTICS_MANAGER",
            "DRIVER",
        ],
    ),
    (
        "pack-station",
        &["TENANT_ADMIN", "WAREHOUSE_MANAGER", "WAREHOUSE_STAFF"],
    ),
    ("customer", &["CUSTOMER_CLIENT"]),
    ("mobile", &["DRIVER"]),
];

pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/auth/login", post(deprecated_login))
        .route("/tenant/auth/login", post(tenant_login))
        .route("/tenant/auth/google", post(tenant_google))
        .route("/auth/refresh-token", post(legacy_refresh))
        .route("/tenant/auth/refresh", post(tenant_refresh))
        .route("/tenant/auth/forgot-password", post(tenant_forgot))
        .route("/tenant/auth/reset-password", post(tenant_reset))
        .route("/tenant/auth/tenants", get(list_tenants))
        .route("/mobile/auth/login", post(mobile_login))
        .route("/mobile/auth/google", post(mobile_google))
        .route("/mobile/auth/refresh", post(mobile_refresh))
        .route("/mobile/auth/forgot-password", post(tenant_forgot))
        .route("/mobile/auth/reset-password", post(tenant_reset))
        .route("/api-keys/verify", post(verify_api_key))
        // B2 — client + admin (Google còn 501, xem B1b/B2b).
        .route("/client/auth/login", post(client_login))
        .route("/client/auth/google", post(client_google))
        .route("/client/auth/refresh", post(client_refresh))
        .route("/client/auth/forgot-password", post(tenant_forgot))
        .route("/client/auth/reset-password", post(tenant_reset))
        .route("/admin/auth/login", post(admin_login))
        .route("/admin/auth/google", post(admin_google))
        .route("/admin/auth/refresh", post(admin_refresh))
        .route("/admin/auth/forgot-password", post(admin_forgot))
        .route("/admin/auth/reset-password", post(admin_reset))
}

pub fn protected_router() -> Router<AppState> {
    Router::new()
        .route("/tenant/auth/change-password", post(change_password))
        .route(
            "/tenant/auth/profile",
            get(get_profile).patch(update_profile),
        )
        .route("/client/auth/change-password", post(change_password))
        .route(
            "/client/auth/profile",
            get(get_profile).patch(update_profile),
        )
        .route("/admin/auth/change-password", post(admin_change_password))
        .route(
            "/admin/auth/profile",
            get(admin_profile).patch(admin_update_profile),
        )
}

/// Login tổng quát đã bị Nest bỏ; trả 410 để FE cũ chuyển đúng portal.
async fn deprecated_login() -> ApiError {
    ApiError::Gone(
        "Generic login endpoint is deprecated. Use POST /api/v1/admin/auth/login for super admin or POST /api/v1/tenant/auth/login for tenant users."
            .to_string(),
    )
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LoginResponse {
    ok: bool,
    access_token: String,
    refresh_token: String,
    role: String,
    slug: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MobileLoginResponse {
    ok: bool,
    access_token: String,
    refresh_token: String,
    role: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RefreshResponse {
    ok: bool,
    access_token: String,
    refresh_token: String,
    role: String,
    permissions: Vec<String>,
}

#[derive(Debug, Serialize)]
struct MessageResponse {
    ok: bool,
    message: String,
}

#[derive(Debug, Serialize)]
struct TenantsResponse {
    ok: bool,
    data: Vec<TenantOption>,
}

#[derive(Debug, Serialize)]
struct TenantOption {
    slug: String,
    name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProfileResponse {
    id: String,
    email: String,
    full_name: String,
    phone: Option<String>,
    status: String,
    role: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AdminLoginResponse {
    ok: bool,
    access_token: String,
    refresh_token: String,
    role: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AdminProfileResponse {
    id: String,
    email: String,
    full_name: String,
    status: String,
}

struct SystemAdminRow {
    id: String,
    email: String,
    password_hash: String,
    full_name: String,
    status: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ApiKeyResponse {
    valid: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    tenant_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scopes: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
struct TenantQuery {
    #[serde(default)]
    q: String,
}

struct TenantRow {
    id: String,
    slug: String,
    db_schema_name: String,
    status: String,
}

struct TenantUserRow {
    id: String,
    email: String,
    password_hash: String,
    full_name: String,
    phone: Option<String>,
    status: String,
}

/// `(tenant_id, scopes, revoked_at, deleted_at, tenant_status)`.
type ApiKeyRow = (String, Vec<String>, Option<DbTime>, Option<DbTime>, String);

struct TenantSession {
    access_token: String,
    refresh_token: String,
    role: String,
    role_names: Vec<String>,
    permissions: Vec<String>,
    slug: String,
}

fn normalize_portal(value: Option<&str>) -> &'static str {
    match value {
        Some("pack-station") => "pack-station",
        Some("customer") => "customer",
        Some("mobile") => "mobile",
        _ => "tenant",
    }
}

fn allowed_roles(portal: &str) -> &'static [&'static str] {
    PORTAL_ALLOWED_ROLES
        .iter()
        .find(|(name, _)| *name == portal)
        .map(|(_, roles)| *roles)
        .unwrap_or(&[])
}

/// Kiểm tra fixed-window theo IP. Nest gắn `@Throttle` cho từng route auth.
fn throttle(state: &AppState, peer: SocketAddr, bucket: &str, limit: u32) -> Result<(), ApiError> {
    let key = format!("{bucket}:{}", peer_key(ConnectInfo(peer)));
    if state
        .rate_limiter
        .check(&key, limit, Duration::from_secs(60))
    {
        Ok(())
    } else {
        Err(ApiError::TooManyRequests)
    }
}

fn header_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

fn body_string(body: &Value, key: &str) -> Option<String> {
    body.get(key).and_then(Value::as_str).map(str::to_string)
}

fn valid_email(email: &str) -> bool {
    let email = email.trim();
    !email.is_empty()
        && email.contains('@')
        && !email.starts_with('@')
        && !email.ends_with('@')
        && !email.contains(' ')
}

fn require_password(password: &str) -> Result<(), ApiError> {
    if password.len() < 8 {
        return Err(ApiError::BadRequest(
            "Mật khẩu phải có ít nhất 8 ký tự.".to_string(),
        ));
    }
    Ok(())
}

fn required_slug(headers: &HeaderMap) -> Result<String, ApiError> {
    header_value(headers, "x-tenant-slug")
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| ApiError::BadRequest("Missing x-tenant-slug header".to_string()))
}

fn credentials(body: &Value) -> Result<(String, String), ApiError> {
    let email = body_string(body, "email").unwrap_or_default();
    let password = body_string(body, "password").unwrap_or_default();

    if !valid_email(&email) {
        return Err(ApiError::BadRequest("Email không hợp lệ.".to_string()));
    }
    if password.is_empty() {
        return Err(ApiError::BadRequest("Mật khẩu là bắt buộc.".to_string()));
    }
    Ok((email.trim().to_lowercase(), password))
}

async fn bcrypt_verify(password: String, hash: String) -> bool {
    tokio::task::spawn_blocking(move || bcrypt::verify(password, &hash).unwrap_or(false))
        .await
        .unwrap_or(false)
}

pub async fn hash_password(password: String) -> Result<String, ApiError> {
    tokio::task::spawn_blocking(move || bcrypt::hash(password, 10))
        .await
        .map_err(|error| ApiError::Internal(error.to_string()))?
        .map_err(|error| ApiError::Internal(error.to_string()))
}

async fn find_tenant(pool: &PgPool, slug: &str) -> Result<Option<TenantRow>, ApiError> {
    let schema_hint = slug.replace('-', "_");
    let row: Option<(String, String, String, String)> = sqlx::query_as(
        r#"SELECT id, slug, db_schema_name, status FROM "Tenant"
           WHERE slug = $1 OR db_schema_name = $2 LIMIT 1"#,
    )
    .bind(slug)
    .bind(&schema_hint)
    .fetch_optional(pool)
    .await?;

    Ok(row.map(|(id, slug, db_schema_name, status)| TenantRow {
        id,
        slug,
        db_schema_name,
        status,
    }))
}

async fn find_tenant_by_id(pool: &PgPool, id: &str) -> Result<Option<TenantRow>, ApiError> {
    let row: Option<(String, String, String, String)> = sqlx::query_as(
        r#"SELECT id, slug, db_schema_name, status FROM "Tenant" WHERE id = $1 LIMIT 1"#,
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;

    Ok(row.map(|(id, slug, db_schema_name, status)| TenantRow {
        id,
        slug,
        db_schema_name,
        status,
    }))
}

/// Mở transaction đúng schema tenant. `schema_name` lấy từ DB, vẫn validate
/// trước khi nội suy vào `SET LOCAL search_path`.
async fn open_schema_tx(
    pool: &PgPool,
    schema_name: &str,
    tenant_id: &str,
) -> Result<Transaction<'static, Postgres>, ApiError> {
    let schema = infra::safe_schema_name(schema_name).map_err(|error| {
        tracing::warn!(schema = %schema_name, error = %error, "tenant schema rejected");
        ApiError::Unauthorized
    })?;

    let mut tx = pool.begin().await?;
    sqlx::query(&format!("SET LOCAL search_path TO \"{schema}\", public"))
        .execute(&mut *tx)
        .await?;
    sqlx::query("SELECT set_config('app.tenant_id', $1, true)")
        .bind(tenant_id)
        .execute(&mut *tx)
        .await?;
    Ok(tx)
}

async fn load_user_by_email(
    tx: &mut Transaction<'static, Postgres>,
    email: &str,
) -> Result<Option<TenantUserRow>, ApiError> {
    let row: Option<(String, String, String, String, Option<String>, String)> = sqlx::query_as(
        "SELECT id, email, password_hash, full_name, phone, status \
         FROM tenant_users WHERE lower(email) = lower($1) LIMIT 1",
    )
    .bind(email)
    .fetch_optional(&mut **tx)
    .await?;

    Ok(row.map(
        |(id, email, password_hash, full_name, phone, status)| TenantUserRow {
            id,
            email,
            password_hash,
            full_name,
            phone,
            status,
        },
    ))
}

async fn load_user_by_id(
    tx: &mut Transaction<'static, Postgres>,
    id: &str,
) -> Result<Option<TenantUserRow>, ApiError> {
    let row: Option<(String, String, String, String, Option<String>, String)> = sqlx::query_as(
        "SELECT id, email, password_hash, full_name, phone, status \
         FROM tenant_users WHERE id = $1 LIMIT 1",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await?;

    Ok(row.map(
        |(id, email, password_hash, full_name, phone, status)| TenantUserRow {
            id,
            email,
            password_hash,
            full_name,
            phone,
            status,
        },
    ))
}

async fn session_data(
    tx: &mut Transaction<'static, Postgres>,
    tenant: &TenantRow,
    user: &TenantUserRow,
    portal: &str,
) -> Result<TenantSession, ApiError> {
    let roles: Vec<(String,)> = sqlx::query_as(
        "SELECT r.name FROM user_roles ur \
         JOIN custom_roles r ON r.id = ur.role_id WHERE ur.user_id = $1",
    )
    .bind(&user.id)
    .fetch_all(&mut **tx)
    .await?;

    let mut role_names: Vec<String> = Vec::new();
    for (name,) in roles {
        if !name.is_empty() && !role_names.contains(&name) {
            role_names.push(name);
        }
    }

    let role = allowed_roles(portal)
        .iter()
        .find(|allowed| role_names.iter().any(|name| name == *allowed))
        .map(|role| (*role).to_string())
        .ok_or(ApiError::Forbidden)?;

    let permissions: Vec<(String, String)> = sqlx::query_as(
        "SELECT DISTINCT rp.resource, rp.action FROM role_permissions rp \
         JOIN user_roles ur ON ur.role_id = rp.role_id WHERE ur.user_id = $1",
    )
    .bind(&user.id)
    .fetch_all(&mut **tx)
    .await?;

    let permissions: Vec<String> = permissions
        .into_iter()
        .map(|(resource, action)| format!("{resource}:{action}"))
        .collect();

    // Best-effort: login không được fail vì không ghi được last_login.
    let _ = sqlx::query("UPDATE tenant_users SET last_login = now() WHERE id = $1")
        .bind(&user.id)
        .execute(&mut **tx)
        .await;

    Ok(TenantSession {
        access_token: String::new(),
        refresh_token: String::new(),
        role,
        role_names,
        permissions,
        slug: tenant.slug.clone(),
    })
}

fn sign_session(
    tenant: &TenantRow,
    user: &TenantUserRow,
    mut session: TenantSession,
    secret: &str,
) -> Result<TenantSession, ApiError> {
    let claims = Claims {
        sub: user.id.clone(),
        email: user.email.clone(),
        role: session.role.clone(),
        tenant_id: tenant.id.clone(),
        tenant_slug: tenant.slug.clone(),
        schema_name: tenant.db_schema_name.clone(),
        roles: session.role_names.clone(),
        permissions: session.permissions.clone(),
        iat: 0,
        exp: 0,
    };

    session.access_token =
        jwt::sign_access(&claims, secret).map_err(|error| ApiError::Internal(error.to_string()))?;
    session.refresh_token = jwt::sign_refresh(&user.id, &tenant.id, secret)
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    Ok(session)
}

/// Schema thực tế phải đọc cho tenant này.
///
/// `schema.prisma` của core-api **không** khai `multiSchema`, nên Prisma luôn
/// sinh SQL có tên schema `"public"` cứng. Core-api cũng đã được sửa để provision
/// vào `public` + `tenant_id` (xem `admin-tenants.controller.ts`), nhưng **tenant
/// tạo trước bản sửa** vẫn còn `db_schema_name` trỏ một schema riêng để trống
/// trong khi dữ liệu thật nằm ở `public`. Fallback dưới đây giữ các tenant di sản
/// đó đăng nhập được; có thể xoá khi không còn tenant nào như vậy.
///
/// Rust đọc theo schema khai trong `"Tenant"`, đúng thiết kế; nhưng dữ liệu
/// provision bằng core-api sẽ không đăng nhập được. Fallback ở đây chỉ bật khi
/// schema riêng **hoàn toàn không có** `tenant_users` (tức là chưa từng được
/// provision đúng cách), và luôn giữ `app.tenant_id` nên RLS vẫn giới hạn đúng
/// một tenant. Có log cảnh báo để lỗi provision không bị che.
async fn effective_schema(pool: &PgPool, tenant: &TenantRow) -> Result<String, ApiError> {
    if tenant.db_schema_name == "public" {
        return Ok("public".to_string());
    }

    let schema = infra::safe_schema_name(&tenant.db_schema_name).map_err(|error| {
        tracing::warn!(schema = %tenant.db_schema_name, error = %error, "tenant schema rejected");
        ApiError::Unauthorized
    })?;

    let count: i64 = sqlx::query_scalar(&format!(
        "SELECT count(*) FROM \"{schema}\"\".\"tenant_users\""
    ))
    .fetch_one(pool)
    .await
    .unwrap_or(0);

    if count > 0 {
        return Ok(tenant.db_schema_name.clone());
    }

    tracing::warn!(
        tenant = %tenant.slug,
        schema = %tenant.db_schema_name,
        "tenant schema has no user; falling back to public (core-api provisioned users there)"
    );
    Ok("public".to_string())
}

async fn login_tenant(
    state: &AppState,
    slug: &str,
    email: &str,
    password: &str,
    portal: &str,
) -> Result<TenantSession, ApiError> {
    let tenant = find_tenant(&state.db, slug)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    if tenant.status != "ACTIVE" {
        return Err(ApiError::Forbidden);
    }

    let schema = effective_schema(&state.db, &tenant).await?;
    let mut tx = open_schema_tx(&state.db, &schema, &tenant.id).await?;
    let user = load_user_by_email(&mut tx, email)
        .await?
        .ok_or(ApiError::Unauthorized)?;

    if user.password_hash.is_empty()
        || !bcrypt_verify(password.to_string(), user.password_hash.clone()).await
    {
        return Err(ApiError::Unauthorized);
    }

    let session = session_data(&mut tx, &tenant, &user, portal).await?;
    let session = sign_session(&tenant, &user, session, &state.config.jwt_secret)?;
    tx.commit().await?;
    Ok(session)
}

async fn refresh_session(
    state: &AppState,
    refresh_token: &str,
    portal: &str,
) -> Result<TenantSession, ApiError> {
    let payload = jwt::verify_refresh(refresh_token, &state.config.jwt_secret)
        .map_err(|_| ApiError::Unauthorized)?;
    if payload.typ != "refresh" || payload.sub.is_empty() || payload.tenant_id.is_empty() {
        return Err(ApiError::Unauthorized);
    }

    let tenant = find_tenant_by_id(&state.db, &payload.tenant_id)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    if tenant.status != "ACTIVE" {
        return Err(ApiError::Unauthorized);
    }

    let schema = effective_schema(&state.db, &tenant).await?;
    let mut tx = open_schema_tx(&state.db, &schema, &tenant.id).await?;
    let user = load_user_by_id(&mut tx, &payload.sub)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    if user.status != "ACTIVE" {
        return Err(ApiError::Unauthorized);
    }

    let session = session_data(&mut tx, &tenant, &user, portal).await?;
    let session = sign_session(&tenant, &user, session, &state.config.jwt_secret)?;
    tx.commit().await?;
    Ok(session)
}

async fn tenant_login(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<LoginResponse>, ApiError> {
    throttle(&state, peer, "tenant-login", 5)?;
    let slug = required_slug(&headers)?;
    let (email, password) = credentials(&body)?;
    let portal = normalize_portal(header_value(&headers, "x-portal"));
    let session = login_tenant(&state, &slug, &email, &password, portal).await?;

    Ok(Json(LoginResponse {
        ok: true,
        access_token: session.access_token,
        refresh_token: session.refresh_token,
        role: session.role,
        slug: session.slug,
    }))
}

async fn mobile_login(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<MobileLoginResponse>, ApiError> {
    throttle(&state, peer, "mobile-login", 5)?;
    let slug = required_slug(&headers)?;
    let (email, password) = credentials(&body)?;
    let session = login_tenant(&state, &slug, &email, &password, "mobile").await?;

    Ok(Json(MobileLoginResponse {
        ok: true,
        access_token: session.access_token,
        refresh_token: session.refresh_token,
        role: session.role,
    }))
}

async fn tenant_refresh(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(body): Json<Value>,
) -> Result<Json<RefreshResponse>, ApiError> {
    refresh_response(&state, peer, &body, "tenant").await
}

async fn mobile_refresh(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(body): Json<Value>,
) -> Result<Json<RefreshResponse>, ApiError> {
    refresh_response(&state, peer, &body, "mobile").await
}

async fn refresh_response(
    state: &AppState,
    peer: SocketAddr,
    body: &Value,
    portal: &str,
) -> Result<Json<RefreshResponse>, ApiError> {
    throttle(state, peer, "refresh", 10)?;
    let token = body_string(body, "refreshToken")
        .filter(|token| !token.is_empty())
        .ok_or_else(|| ApiError::BadRequest("Missing refresh token".to_string()))?;
    let session = refresh_session(state, &token, portal).await?;

    Ok(Json(RefreshResponse {
        ok: true,
        access_token: session.access_token,
        refresh_token: session.refresh_token,
        role: session.role,
        permissions: session.permissions,
    }))
}

/// Đăng nhập Google cho tenant portal. Tài khoản phải tồn tại; chỉ tenant
/// portal mới tự tạo khi `GOOGLE_AUTO_PROVISION=true` (vai trò thấp nhất).
async fn tenant_google(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<LoginResponse>, ApiError> {
    throttle(&state, peer, "tenant-google", 5)?;
    let slug = required_slug(&headers)?;
    let portal = normalize_portal(header_value(&headers, "x-portal"));
    let credential = body_string(&body, "credential").unwrap_or_default();

    let identity =
        crate::routes::google::verify(&credential, state.config.google_client_id.as_deref())
            .await?;
    let session = login_with_google(&state, &slug, &identity, portal).await?;

    Ok(Json(LoginResponse {
        ok: true,
        access_token: session.access_token,
        refresh_token: session.refresh_token,
        role: session.role,
        slug: session.slug,
    }))
}

async fn mobile_google(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<MobileLoginResponse>, ApiError> {
    throttle(&state, peer, "mobile-google", 5)?;
    let slug = required_slug(&headers)?;
    let credential = body_string(&body, "credential").unwrap_or_default();

    let identity =
        crate::routes::google::verify(&credential, state.config.google_client_id.as_deref())
            .await?;
    let session = login_with_google(&state, &slug, &identity, "mobile").await?;

    Ok(Json(MobileLoginResponse {
        ok: true,
        access_token: session.access_token,
        refresh_token: session.refresh_token,
        role: session.role,
    }))
}

async fn client_google(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<MobileLoginResponse>, ApiError> {
    throttle(&state, peer, "client-google", 5)?;
    let slug = required_slug(&headers)?;
    let credential = body_string(&body, "credential").unwrap_or_default();

    let identity =
        crate::routes::google::verify(&credential, state.config.google_client_id.as_deref())
            .await?;
    let session = login_with_google(&state, &slug, &identity, "customer").await?;

    Ok(Json(MobileLoginResponse {
        ok: true,
        access_token: session.access_token,
        refresh_token: session.refresh_token,
        role: session.role,
    }))
}

async fn admin_google(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(body): Json<Value>,
) -> Result<Json<AdminLoginResponse>, ApiError> {
    throttle(&state, peer, "admin-google", 5)?;
    let credential = body_string(&body, "credential").unwrap_or_default();

    let identity =
        crate::routes::google::verify(&credential, state.config.google_client_id.as_deref())
            .await?;

    let admin = match find_admin_by_email(&state.db, &identity.email).await? {
        Some(admin) => admin,
        None => {
            // Tài khoản Google không bao giờ tự nâng thành SUPER_ADMIN: chỉ
            // email trong allow-list của người vận hành mới được tạo.
            let allow_list = std::env::var("SUPER_ADMIN_GOOGLE_EMAILS")
                .unwrap_or_default()
                .split(',')
                .map(|value| value.trim().to_lowercase())
                .filter(|value| !value.is_empty())
                .collect::<Vec<_>>();

            if !allow_list.contains(&identity.email) {
                return Err(ApiError::Forbidden);
            }

            let full_name = if identity.full_name.trim().is_empty() {
                identity
                    .email
                    .split('@')
                    .next()
                    .unwrap_or_default()
                    .to_string()
            } else {
                identity.full_name.clone()
            };

            let row: (String, String, String, String, String) = sqlx::query_as(
                "INSERT INTO system_admins (email, full_name, password_hash, status, id, updated_at) \
                 VALUES ($1, $2, '', 'ACTIVE', gen_random_uuid(), now()) \
                 RETURNING id, email, password_hash, full_name, status",
            )
            .bind(&identity.email)
            .bind(&full_name)
            .fetch_one(&state.db)
            .await?;

            SystemAdminRow {
                id: row.0,
                email: row.1,
                password_hash: row.2,
                full_name: row.3,
                status: row.4,
            }
        }
    };

    if admin.status != "ACTIVE" {
        return Err(ApiError::Forbidden);
    }

    let claims = admin_claims(&admin);
    Ok(Json(AdminLoginResponse {
        ok: true,
        access_token: jwt::sign_access(&claims, &state.config.jwt_secret)
            .map_err(|error| ApiError::Internal(error.to_string()))?,
        refresh_token: jwt::sign_platform_refresh(&admin.id, &state.config.jwt_secret)
            .map_err(|error| ApiError::Internal(error.to_string()))?,
        role: "SUPER_ADMIN".to_string(),
    }))
}

/// Tra tài khoản theo email trong schema tenant; tự tạo nếu được phép.
async fn login_with_google(
    state: &AppState,
    slug: &str,
    identity: &crate::routes::google::GoogleIdentity,
    portal: &str,
) -> Result<TenantSession, ApiError> {
    let tenant = find_tenant(&state.db, slug)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    if tenant.status != "ACTIVE" {
        return Err(ApiError::Forbidden);
    }

    let mut tx = open_schema_tx(&state.db, &tenant.db_schema_name, &tenant.id).await?;
    let user = match load_user_by_email(&mut tx, &identity.email).await? {
        Some(user) => user,
        None => {
            // Chỉ tenant portal được tự tạo; portal khác phải được cấp quyền
            // trước, nếu không bất kỳ tài khoản Google nào cũng vào được.
            let auto_provision = std::env::var("GOOGLE_AUTO_PROVISION")
                .map(|value| value.trim().eq_ignore_ascii_case("true"))
                .unwrap_or(false);
            if portal != "tenant" || !auto_provision {
                return Err(ApiError::Forbidden);
            }

            let default_role: Option<(String,)> = sqlx::query_as(
                "SELECT id FROM custom_roles WHERE name = 'TENANT_USER' AND deleted_at IS NULL LIMIT 1",
            )
            .fetch_optional(&mut *tx)
            .await?;
            let (role_id,) = default_role.ok_or_else(|| {
                ApiError::BadRequest("Tenant chưa cấu hình vai trò TENANT_USER.".to_string())
            })?;

            let full_name = if identity.full_name.trim().is_empty() {
                identity
                    .email
                    .split('@')
                    .next()
                    .unwrap_or_default()
                    .to_string()
            } else {
                identity.full_name.trim().to_string()
            };

            let row: (String, String, String, String, Option<String>, String) = sqlx::query_as(
                "INSERT INTO tenant_users (email, password_hash, full_name, status, id, updated_at) \
                 VALUES ($1, '', $2, 'ACTIVE', gen_random_uuid(), now()) \
                 RETURNING id, email, password_hash, full_name, phone, status",
            )
            .bind(&identity.email)
            .bind(&full_name)
            .fetch_one(&mut *tx)
            .await?;

            sqlx::query(
                "INSERT INTO user_roles (user_id, role_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            )
            .bind(&row.0)
            .bind(&role_id)
            .execute(&mut *tx)
            .await?;

            TenantUserRow {
                id: row.0,
                email: row.1,
                password_hash: row.2,
                full_name: row.3,
                phone: row.4,
                status: row.5,
            }
        }
    };

    // Tài khoản Google-only có hash rỗng chỉ dùng được Google — không chặn ở
    // đây vì đó chính là trường hợp hợp lệ. Nhưng tài khoản bị vô hiệu hoá thì
    // phải chặn.
    if user.status != "ACTIVE" {
        return Err(ApiError::Forbidden);
    }

    let session = session_data(&mut tx, &tenant, &user, portal).await?;
    let session = sign_session(&tenant, &user, session, &state.config.jwt_secret)?;
    tx.commit().await?;
    Ok(session)
}

/// Route cũ `POST /auth/refresh-token`: ký bằng `JWT_REFRESH_SECRET` và trả
/// **snake_case** (khác 4 route refresh theo portal). Giữ đúng hợp đồng cũ.
async fn legacy_refresh(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    throttle(&state, peer, "legacy-refresh", 10)?;
    let token = body_string(&body, "refreshToken")
        .filter(|token| !token.is_empty())
        .ok_or(ApiError::Unauthorized)?;

    // Token này được Nest ký bằng `jwtRefreshSecret()`, không phải secret
    // access. Dùng nhầm secret sẽ nhận mọi token hết hạn.
    let payload = jwt::verify_refresh(&token, &state.config.jwt_refresh_secret)
        .map_err(|_| ApiError::Unauthorized)?;
    if payload.typ != "refresh" || payload.sub.is_empty() {
        return Err(ApiError::Unauthorized);
    }

    let tenant = find_tenant_by_id(&state.db, &payload.tenant_id)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    if tenant.status != "ACTIVE" {
        return Err(ApiError::Unauthorized);
    }

    let schema = effective_schema(&state.db, &tenant).await?;
    let mut tx = open_schema_tx(&state.db, &schema, &tenant.id).await?;
    let user = load_user_by_id(&mut tx, &payload.sub)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    if user.status != "ACTIVE" {
        return Err(ApiError::Unauthorized);
    }

    let session = session_data(&mut tx, &tenant, &user, "tenant").await?;
    let claims = Claims {
        sub: user.id.clone(),
        email: user.email.clone(),
        role: session.role.clone(),
        tenant_id: tenant.id.clone(),
        tenant_slug: tenant.slug.clone(),
        schema_name: tenant.db_schema_name.clone(),
        roles: session.role_names.clone(),
        permissions: session.permissions.clone(),
        iat: 0,
        exp: 0,
    };

    // Nest ký access 15 phút cho route này (khác 1 ngày của login).
    let access = jwt::sign_access_with_ttl(&claims, &state.config.jwt_secret, 15 * 60)
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    let refresh = jwt::sign_refresh(&user.id, &tenant.id, &state.config.jwt_refresh_secret)
        .map_err(|error| ApiError::Internal(error.to_string()))?;

    tx.commit().await?;

    Ok(Json(json!({
        "access_token": access,
        "refresh_token": refresh,
    })))
}

async fn tenant_forgot(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<MessageResponse>, ApiError> {
    throttle(&state, peer, "forgot", 3)?;

    let Some(slug) = header_value(&headers, "x-tenant-slug").map(str::trim) else {
        return Ok(Json(MessageResponse {
            ok: false,
            message: "Missing x-tenant-slug header".to_string(),
        }));
    };
    if slug.is_empty() {
        return Ok(Json(MessageResponse {
            ok: false,
            message: "Missing x-tenant-slug header".to_string(),
        }));
    }

    let email = body_string(&body, "email").unwrap_or_default();
    let message = MessageResponse {
        ok: true,
        message: "If this email exists, a reset link has been sent.".to_string(),
    };

    let Some(tenant) = find_tenant(&state.db, slug).await? else {
        return Ok(Json(message));
    };
    if tenant.status != "ACTIVE" {
        return Ok(Json(message));
    }

    let mut tx = open_schema_tx(&state.db, &tenant.db_schema_name, &tenant.id).await?;
    if let Some(user) = load_user_by_email(&mut tx, &email).await? {
        let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let expiry = DbTime::now() + chrono::Duration::minutes(RESET_TOKEN_TTL_MINUTES);
        sqlx::query(
            "UPDATE tenant_users SET reset_token = $2, reset_token_expiry = $3 WHERE id = $1",
        )
        .bind(&user.id)
        .bind(&token)
        .bind(expiry)
        .execute(&mut *tx)
        .await?;
        // Email service chưa port. Không log token (bí mật dùng một lần).
        tracing::warn!("password reset token đã tạo nhưng email delivery chưa port");
    }
    tx.commit().await?;

    Ok(Json(message))
}

async fn tenant_reset(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<MessageResponse>, ApiError> {
    throttle(&state, peer, "reset", 5)?;

    let Some(slug) = header_value(&headers, "x-tenant-slug").map(str::trim) else {
        return Ok(Json(MessageResponse {
            ok: false,
            message: "Missing x-tenant-slug header".to_string(),
        }));
    };
    if slug.is_empty() {
        return Ok(Json(MessageResponse {
            ok: false,
            message: "Missing x-tenant-slug header".to_string(),
        }));
    }

    let email = body_string(&body, "email").unwrap_or_default();
    let token = body_string(&body, "token").unwrap_or_default();
    let password = body_string(&body, "password").unwrap_or_default();
    require_password(&password)?;

    let tenant = find_tenant(&state.db, slug)
        .await?
        .ok_or_else(|| ApiError::BadRequest("Invalid tenant.".to_string()))?;

    let mut tx = open_schema_tx(&state.db, &tenant.db_schema_name, &tenant.id).await?;
    let user = load_user_by_email(&mut tx, &email)
        .await?
        .ok_or_else(|| ApiError::BadRequest("Invalid or expired reset token.".to_string()))?;

    let stored: Option<(Option<String>, Option<DbTime>)> =
        sqlx::query_as("SELECT reset_token, reset_token_expiry FROM tenant_users WHERE id = $1")
            .bind(&user.id)
            .fetch_optional(&mut *tx)
            .await?;

    let valid = stored
        .map(|(stored_token, expiry)| {
            stored_token.as_deref() == Some(token.as_str())
                && expiry.map(|value| value > DbTime::now()).unwrap_or(false)
        })
        .unwrap_or(false);
    if !valid {
        return Err(ApiError::BadRequest(
            "Invalid or expired reset token.".to_string(),
        ));
    }

    let password_hash = hash_password(password).await?;
    sqlx::query(
        "UPDATE tenant_users SET password_hash = $2, reset_token = NULL, \
         reset_token_expiry = NULL WHERE id = $1",
    )
    .bind(&user.id)
    .bind(&password_hash)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok(Json(MessageResponse {
        ok: true,
        message: "Password has been reset successfully.".to_string(),
    }))
}

async fn change_password(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<Value>,
) -> Result<Json<MessageResponse>, ApiError> {
    let schema_name = user.0.schema_name.trim();
    if schema_name.is_empty() {
        return Err(ApiError::Unauthorized);
    }

    let old_password = body_string(&body, "oldPassword").unwrap_or_default();
    let new_password = body_string(&body, "newPassword").unwrap_or_default();
    require_password(&new_password)?;

    let mut tx = open_schema_tx(&state.db, schema_name, &user.0.tenant_id).await?;
    let row = load_user_by_id(&mut tx, &user.0.sub)
        .await?
        .ok_or(ApiError::Unauthorized)?;

    if !bcrypt_verify(old_password, row.password_hash.clone()).await {
        return Err(ApiError::Unauthorized);
    }

    let password_hash = hash_password(new_password).await?;
    sqlx::query("UPDATE tenant_users SET password_hash = $2 WHERE id = $1")
        .bind(&row.id)
        .bind(&password_hash)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    Ok(Json(MessageResponse {
        ok: true,
        message: "Password changed successfully.".to_string(),
    }))
}

async fn get_profile(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<ProfileResponse>, ApiError> {
    let schema_name = user.0.schema_name.trim();
    if schema_name.is_empty() {
        return Err(ApiError::Unauthorized);
    }

    let mut tx = open_schema_tx(&state.db, schema_name, &user.0.tenant_id).await?;
    let row = load_user_by_id(&mut tx, &user.0.sub)
        .await?
        .ok_or(ApiError::Unauthorized)?;

    let roles: Vec<(String,)> = sqlx::query_as(
        "SELECT r.name FROM user_roles ur \
         JOIN custom_roles r ON r.id = ur.role_id WHERE ur.user_id = $1",
    )
    .bind(&row.id)
    .fetch_all(&mut *tx)
    .await?;
    let role = roles
        .into_iter()
        .map(|(name,)| name)
        .collect::<Vec<_>>()
        .join(",");

    tx.commit().await?;

    Ok(Json(ProfileResponse {
        id: row.id,
        email: row.email,
        full_name: row.full_name,
        phone: row.phone,
        status: row.status,
        role,
    }))
}

async fn update_profile(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<Value>,
) -> Result<Json<MessageResponse>, ApiError> {
    let schema_name = user.0.schema_name.trim();
    if schema_name.is_empty() {
        return Err(ApiError::Unauthorized);
    }

    let full_name = body_string(&body, "fullName").filter(|value| !value.trim().is_empty());
    let phone = body_string(&body, "phone").filter(|value| !value.trim().is_empty());

    let mut tx = open_schema_tx(&state.db, schema_name, &user.0.tenant_id).await?;
    let result = sqlx::query(
        "UPDATE tenant_users SET full_name = COALESCE($2, full_name), \
         phone = COALESCE($3, phone) WHERE id = $1",
    )
    .bind(&user.0.sub)
    .bind(full_name)
    .bind(phone)
    .execute(&mut *tx)
    .await?;

    if result.rows_affected() == 0 {
        return Err(ApiError::Unauthorized);
    }
    tx.commit().await?;

    Ok(Json(MessageResponse {
        ok: true,
        message: "Profile updated.".to_string(),
    }))
}

async fn list_tenants(
    State(state): State<AppState>,
    Query(query): Query<TenantQuery>,
) -> Result<Json<TenantsResponse>, ApiError> {
    let q = query.q.trim();
    if q.chars().count() < 2 {
        return Ok(Json(TenantsResponse {
            ok: true,
            data: Vec::new(),
        }));
    }

    let pattern = format!("%{q}%");
    let rows: Vec<(String, String)> = sqlx::query_as(
        r#"SELECT slug, name FROM "Tenant"
           WHERE status = 'ACTIVE' AND (name ILIKE $1 OR slug ILIKE $1)
           ORDER BY name LIMIT 5"#,
    )
    .bind(&pattern)
    .fetch_all(&state.db)
    .await?;

    Ok(Json(TenantsResponse {
        ok: true,
        data: rows
            .into_iter()
            .map(|(slug, name)| TenantOption { slug, name })
            .collect(),
    }))
}

async fn verify_api_key(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<ApiKeyResponse>, ApiError> {
    let raw_key = body_string(&body, "key")
        .or_else(|| header_value(&headers, "x-api-key").map(str::to_string))
        .unwrap_or_default();

    if raw_key.is_empty() {
        return Ok(Json(ApiKeyResponse {
            valid: false,
            tenant_id: None,
            scopes: None,
        }));
    }

    let digest = {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(raw_key.as_bytes());
        hex::encode(hasher.finalize())
    };

    let row: Option<ApiKeyRow> = sqlx::query_as(
        r#"SELECT k.tenant_id, k.scopes, k.revoked_at, k.deleted_at, t.status
           FROM tenant_api_keys k JOIN "Tenant" t ON t.id = k.tenant_id
           WHERE k.key_hash = $1 LIMIT 1"#,
    )
    .bind(&digest)
    .fetch_optional(&state.db)
    .await?;

    let Some((tenant_id, scopes, revoked_at, deleted_at, tenant_status)) = row else {
        return Ok(Json(ApiKeyResponse {
            valid: false,
            tenant_id: None,
            scopes: None,
        }));
    };

    if revoked_at.is_some() || deleted_at.is_some() || tenant_status != "ACTIVE" {
        return Ok(Json(ApiKeyResponse {
            valid: false,
            tenant_id: None,
            scopes: None,
        }));
    }

    Ok(Json(ApiKeyResponse {
        valid: true,
        tenant_id: Some(tenant_id),
        scopes: Some(scopes),
    }))
}

async fn client_login(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<MobileLoginResponse>, ApiError> {
    throttle(&state, peer, "client-login", 5)?;
    // Customer portal không gửi `x-portal`; portal do route quyết định, đúng Nest.
    let slug = required_slug(&headers)?;
    let (email, password) = credentials(&body)?;
    let session = login_tenant(&state, &slug, &email, &password, "customer").await?;

    Ok(Json(MobileLoginResponse {
        ok: true,
        access_token: session.access_token,
        refresh_token: session.refresh_token,
        role: session.role,
    }))
}

async fn client_refresh(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(body): Json<Value>,
) -> Result<Json<RefreshResponse>, ApiError> {
    refresh_response(&state, peer, &body, "customer").await
}

fn admin_claims(admin: &SystemAdminRow) -> Claims {
    Claims {
        sub: admin.id.clone(),
        email: admin.email.clone(),
        role: "SUPER_ADMIN".to_string(),
        tenant_id: String::new(),
        tenant_slug: String::new(),
        schema_name: "public".to_string(),
        roles: vec!["SUPER_ADMIN".to_string()],
        permissions: Vec::new(),
        iat: 0,
        exp: 0,
    }
}

async fn find_admin_by_email(
    pool: &PgPool,
    email: &str,
) -> Result<Option<SystemAdminRow>, ApiError> {
    let row: Option<(String, String, String, String, String)> = sqlx::query_as(
        r#"SELECT id, email, password_hash, full_name, status
           FROM system_admins WHERE lower(email) = lower($1) LIMIT 1"#,
    )
    .bind(email)
    .fetch_optional(pool)
    .await?;

    Ok(row.map(
        |(id, email, password_hash, full_name, status)| SystemAdminRow {
            id,
            email,
            password_hash,
            full_name,
            status,
        },
    ))
}

async fn find_admin_by_id(pool: &PgPool, id: &str) -> Result<Option<SystemAdminRow>, ApiError> {
    let row: Option<(String, String, String, String, String)> = sqlx::query_as(
        r#"SELECT id, email, password_hash, full_name, status
           FROM system_admins WHERE id = $1 LIMIT 1"#,
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;

    Ok(row.map(
        |(id, email, password_hash, full_name, status)| SystemAdminRow {
            id,
            email,
            password_hash,
            full_name,
            status,
        },
    ))
}

async fn admin_login(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(body): Json<Value>,
) -> Result<Json<AdminLoginResponse>, ApiError> {
    throttle(&state, peer, "admin-login", 5)?;
    let (email, password) = credentials(&body)?;

    let admin = find_admin_by_email(&state.db, &email)
        .await?
        .ok_or(ApiError::Unauthorized)?;

    // Tài khoản Google-only có hash rỗng ⇒ không đăng nhập bằng mật khẩu được.
    if admin.password_hash.is_empty() || !bcrypt_verify(password, admin.password_hash.clone()).await
    {
        return Err(ApiError::Unauthorized);
    }
    if admin.status != "ACTIVE" {
        return Err(ApiError::Forbidden);
    }

    let claims = admin_claims(&admin);
    Ok(Json(AdminLoginResponse {
        ok: true,
        access_token: jwt::sign_access(&claims, &state.config.jwt_secret)
            .map_err(|error| ApiError::Internal(error.to_string()))?,
        refresh_token: jwt::sign_platform_refresh(&admin.id, &state.config.jwt_secret)
            .map_err(|error| ApiError::Internal(error.to_string()))?,
        role: "SUPER_ADMIN".to_string(),
    }))
}

async fn admin_refresh(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(body): Json<Value>,
) -> Result<Json<AdminLoginResponse>, ApiError> {
    throttle(&state, peer, "admin-refresh", 10)?;
    let token = body_string(&body, "refreshToken")
        .filter(|token| !token.is_empty())
        .ok_or_else(|| ApiError::BadRequest("Missing refresh token".to_string()))?;

    let payload = jwt::verify_platform_refresh(&token, &state.config.jwt_secret)
        .map_err(|_| ApiError::Unauthorized)?;

    // BẮT BUỘC `scope = "platform"`. Không có kiểm này thì refresh token của
    // tenant (cũng có `type = "refresh"`) sẽ mint được access token SUPER_ADMIN.
    // Nest chấp nhận thêm token cũ thiếu `scope`; ở đây không, vì token super
    // admin cũ cũng chỉ sống 7 ngày và không có trong môi trường mới.
    if payload.typ != "refresh" || payload.sub.is_empty() || payload.scope != "platform" {
        return Err(ApiError::Unauthorized);
    }

    let admin = find_admin_by_id(&state.db, &payload.sub)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    if admin.status != "ACTIVE" {
        return Err(ApiError::Unauthorized);
    }

    let claims = admin_claims(&admin);
    Ok(Json(AdminLoginResponse {
        ok: true,
        access_token: jwt::sign_access(&claims, &state.config.jwt_secret)
            .map_err(|error| ApiError::Internal(error.to_string()))?,
        refresh_token: jwt::sign_platform_refresh(&admin.id, &state.config.jwt_secret)
            .map_err(|error| ApiError::Internal(error.to_string()))?,
        role: "SUPER_ADMIN".to_string(),
    }))
}

async fn admin_forgot(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(body): Json<Value>,
) -> Result<Json<MessageResponse>, ApiError> {
    throttle(&state, peer, "admin-forgot", 3)?;
    let email = body_string(&body, "email").unwrap_or_default();
    let message = MessageResponse {
        ok: true,
        message: "If this email exists, a reset link has been sent.".to_string(),
    };

    if let Some(admin) = find_admin_by_email(&state.db, &email).await? {
        let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let expiry = DbTime::now() + chrono::Duration::minutes(RESET_TOKEN_TTL_MINUTES);
        sqlx::query(
            "UPDATE system_admins SET reset_token = $2, reset_token_expiry = $3 WHERE id = $1",
        )
        .bind(&admin.id)
        .bind(&token)
        .bind(expiry)
        .execute(&state.db)
        .await?;
        tracing::warn!("reset token super admin đã tạo nhưng email delivery chưa port");
    }

    Ok(Json(message))
}

async fn admin_reset(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(body): Json<Value>,
) -> Result<Json<MessageResponse>, ApiError> {
    throttle(&state, peer, "admin-reset", 5)?;
    let email = body_string(&body, "email").unwrap_or_default();
    let token = body_string(&body, "token").unwrap_or_default();
    let password = body_string(&body, "password").unwrap_or_default();
    require_password(&password)?;

    let admin = find_admin_by_email(&state.db, &email)
        .await?
        .ok_or_else(|| ApiError::BadRequest("Invalid or expired reset token.".to_string()))?;

    let stored: Option<(Option<String>, Option<DbTime>)> =
        sqlx::query_as("SELECT reset_token, reset_token_expiry FROM system_admins WHERE id = $1")
            .bind(&admin.id)
            .fetch_optional(&state.db)
            .await?;

    let valid = stored
        .map(|(stored_token, expiry)| {
            stored_token.as_deref() == Some(token.as_str())
                && expiry.map(|value| value > DbTime::now()).unwrap_or(false)
        })
        .unwrap_or(false);
    if !valid {
        return Err(ApiError::BadRequest(
            "Invalid or expired reset token.".to_string(),
        ));
    }

    let password_hash = hash_password(password).await?;
    sqlx::query(
        "UPDATE system_admins SET password_hash = $2, reset_token = NULL, \
         reset_token_expiry = NULL WHERE id = $1",
    )
    .bind(&admin.id)
    .bind(&password_hash)
    .execute(&state.db)
    .await?;

    Ok(Json(MessageResponse {
        ok: true,
        message: "Password has been reset successfully.".to_string(),
    }))
}

async fn admin_change_password(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<Value>,
) -> Result<Json<MessageResponse>, ApiError> {
    let old_password = body_string(&body, "oldPassword").unwrap_or_default();
    let new_password = body_string(&body, "newPassword").unwrap_or_default();
    require_password(&new_password)?;

    let admin = find_admin_by_id(&state.db, &user.0.sub)
        .await?
        .ok_or(ApiError::Unauthorized)?;

    // Nest đối chiếu hash hiện tại; tài khoản Google-only có hash rỗng nên
    // không thể đổi mật khẩu bằng mật khẩu cũ.
    if admin.password_hash.is_empty()
        || !bcrypt_verify(old_password, admin.password_hash.clone()).await
    {
        return Err(ApiError::Unauthorized);
    }

    let password_hash = hash_password(new_password).await?;
    sqlx::query("UPDATE system_admins SET password_hash = $2 WHERE id = $1")
        .bind(&admin.id)
        .bind(&password_hash)
        .execute(&state.db)
        .await?;

    Ok(Json(MessageResponse {
        ok: true,
        message: "Password changed successfully.".to_string(),
    }))
}

async fn admin_profile(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<AdminProfileResponse>, ApiError> {
    let admin = find_admin_by_id(&state.db, &user.0.sub)
        .await?
        .ok_or(ApiError::Unauthorized)?;

    Ok(Json(AdminProfileResponse {
        id: admin.id,
        email: admin.email,
        full_name: admin.full_name,
        status: admin.status,
    }))
}

async fn admin_update_profile(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<Value>,
) -> Result<Json<MessageResponse>, ApiError> {
    let full_name = body_string(&body, "fullName").filter(|value| !value.trim().is_empty());

    let result =
        sqlx::query("UPDATE system_admins SET full_name = COALESCE($2, full_name) WHERE id = $1")
            .bind(&user.0.sub)
            .bind(full_name)
            .execute(&state.db)
            .await?;

    if result.rows_affected() == 0 {
        return Err(ApiError::Unauthorized);
    }

    Ok(Json(MessageResponse {
        ok: true,
        message: "Profile updated.".to_string(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portal_defaults_to_tenant() {
        assert_eq!(normalize_portal(None), "tenant");
        assert_eq!(normalize_portal(Some("customer")), "customer");
        assert_eq!(normalize_portal(Some("pack-station")), "pack-station");
        assert_eq!(normalize_portal(Some("mobile")), "mobile");
        assert_eq!(normalize_portal(Some("unknown")), "tenant");
    }

    #[test]
    fn portal_role_lists_match_nest() {
        assert!(allowed_roles("tenant").contains(&"TENANT_ADMIN"));
        assert!(allowed_roles("tenant").contains(&"DRIVER"));
        assert!(!allowed_roles("tenant").contains(&"CUSTOMER_CLIENT"));
        assert_eq!(allowed_roles("customer"), &["CUSTOMER_CLIENT"]);
        assert_eq!(allowed_roles("mobile"), &["DRIVER"]);
        assert!(!allowed_roles("pack-station").contains(&"DRIVER"));
    }

    #[test]
    fn email_validation_is_minimal_but_safe() {
        assert!(valid_email("lan@demo.vn"));
        assert!(!valid_email(""));
        assert!(!valid_email("lan"));
        assert!(!valid_email("@demo.vn"));
        assert!(!valid_email("lan@"));
        assert!(!valid_email("lan @demo.vn"));
    }

    #[test]
    fn password_minimum_is_eight() {
        assert!(require_password("12345678").is_ok());
        assert!(require_password("1234567").is_err());
    }

    #[test]
    fn reset_token_is_64_hex_chars() {
        let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        assert_eq!(token.len(), 64);
        assert!(token.chars().all(|value| value.is_ascii_hexdigit()));
    }

    /// Chống leo thang đặc quyền: refresh token của tenant cũng có
    /// `type = "refresh"`, nhưng thiếu `scope = "platform"` nên không được dùng
    /// để mint access token SUPER_ADMIN.
    #[test]
    fn tenant_refresh_token_cannot_pass_platform_check() {
        let secret = "test-secret-must-be-at-least-32-chars-long";
        let token = jwt::sign_refresh("tenant-user", "tenant-1", secret).expect("sign");

        let payload = jwt::verify_platform_refresh(&token, secret).expect("deserialize");
        assert_ne!(payload.scope, "platform");
        assert_eq!(payload.typ, "refresh");
    }

    #[test]
    fn platform_refresh_token_round_trips() {
        let secret = "test-secret-must-be-at-least-32-chars-long";
        let token = jwt::sign_platform_refresh("admin-1", secret).expect("sign");
        let payload = jwt::verify_platform_refresh(&token, secret).expect("verify");
        assert_eq!(payload.sub, "admin-1");
        assert_eq!(payload.scope, "platform");
        assert_eq!(payload.typ, "refresh");
    }

    #[tokio::test]
    async fn bcrypt_roundtrip() {
        let hash = hash_password("mat-khau-123".to_string())
            .await
            .expect("hash");
        assert!(bcrypt_verify("mat-khau-123".to_string(), hash.clone()).await);
        assert!(!bcrypt_verify("sai".to_string(), hash).await);
    }
}
