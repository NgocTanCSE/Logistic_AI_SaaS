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

//! Xác thực: login tenant/mobile, refresh, quên/đổi mật khẩu, profile,
//! danh sách tenant cho ô chọn ở trang đăng nhập, và verify API key.
//!
//! Bám sát `auth.service.ts` của bản Nest cũ:
//! - access token 1 ngày, refresh 7 ngày, cùng secret với Nest;
//! - role phải nằm trong allow-list của portal;
//! - quyền là hợp của mọi role;
//! - mật khẩu là bcrypt, verify trong `spawn_blocking`;
//! - quên mật khẩu sinh token ngẫu nhiên, chỉ lưu SHA-256 trong DB, gửi liên
//!   kết đặt lại qua `notify_transport` (email thật theo `EMAIL_PROVIDER`).

use std::time::Duration;

use axum::{
    extract::{OriginalUri, Query, State},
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
    auth::{find_client_api_key, hash_api_key, AuthUser},
    error::ApiError,
    jwt,
    notify_transport::{self, Delivery, Kind},
    routes::net::ClientIp,
    state::AppState,
};

const RESET_TOKEN_TTL_MINUTES: i64 = 15;
const DEFAULT_APP_BASE_URL: &str = "http://localhost:4200";
const FIND_TENANT_SQL: &str = r#"SELECT id, slug, status FROM "Tenant" WHERE slug = $1 LIMIT 1"#;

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
    ("tenant", &["TENANT_ADMIN", "TENANT_USER"]),
    // Cửa đăng nhập chung: nhận mọi vai trò nội bộ của tenant rồi FE tự chuyển
    // về đúng site theo vai trò. Không dùng để gọi API nghiệp vụ (portal_group
    // vẫn xếp nhóm Staff, nên phạm vi route giữ nguyên như portal "tenant").
    (
        "staff",
        &[
            "TENANT_ADMIN",
            "TENANT_USER",
            "WAREHOUSE_MANAGER",
            "WAREHOUSE_STAFF",
            "LOGISTICS_MANAGER",
            "ACCOUNTANT",
        ],
    ),
    (
        "warehouse",
        &["TENANT_ADMIN", "WAREHOUSE_MANAGER", "WAREHOUSE_STAFF"],
    ),
    ("logistics", &["TENANT_ADMIN", "LOGISTICS_MANAGER"]),
    ("accounting", &["TENANT_ADMIN", "ACCOUNTANT"]),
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
    permissions: Vec<String>,
    /// App tài khoản vào được + trang mở đầu tiên. FE dùng để chuyển hướng
    /// ngay sau đăng nhập và dựng app switcher; không phải đoán từ `role`.
    apps: Vec<domain::AppRef>,
    landing: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MobileLoginResponse {
    ok: bool,
    access_token: String,
    refresh_token: String,
    role: String,
    permissions: Vec<String>,
    apps: Vec<domain::AppRef>,
    landing: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RefreshResponse {
    ok: bool,
    access_token: String,
    refresh_token: String,
    role: String,
    permissions: Vec<String>,
    apps: Vec<domain::AppRef>,
    landing: String,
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
    permissions: Vec<String>,
    apps: Vec<domain::AppRef>,
    landing: String,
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

type ApiKeyRow = (String, Vec<String>, Option<DbTime>, Option<DbTime>, String);

struct TenantSession {
    access_token: String,
    refresh_token: String,
    role: String,
    role_names: Vec<String>,
    permissions: Vec<String>,
    slug: String,
    portal: String,
    apps: Vec<domain::AppRef>,
}

fn normalize_portal(value: Option<&str>) -> Option<&'static str> {
    match value {
        None => Some("tenant"),
        Some("tenant") => Some("tenant"),
        Some("staff") => Some("staff"),
        Some("warehouse") => Some("warehouse"),
        Some("logistics") => Some("logistics"),
        Some("accounting") => Some("accounting"),
        Some("pack-station") => Some("pack-station"),
        Some("customer") => Some("customer"),
        Some("mobile") => Some("mobile"),
        _ => None,
    }
}

fn allowed_roles(portal: &str) -> &'static [&'static str] {
    PORTAL_ALLOWED_ROLES
        .iter()
        .find(|(name, _)| *name == portal)
        .map(|(_, roles)| *roles)
        .unwrap_or(&[])
}

fn throttle(state: &AppState, ip: &ClientIp, bucket: &str, limit: u32) -> Result<(), ApiError> {
    let key = format!("{bucket}:{}", ip.as_str());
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

/// Token đặt lại mật khẩu gồm 32 byte ngẫu nhiên dạng hex (64 ký tự). DB chỉ
/// lưu bản băm SHA-256 của token này, không lưu plaintext.
fn generate_reset_token() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

fn hash_reset_token(raw_token: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(raw_token.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn constant_time_eq(left: &str, right: &str) -> bool {
    let left = left.as_bytes();
    let right = right.as_bytes();
    if left.len() != right.len() {
        return false;
    }
    left.iter()
        .zip(right.iter())
        .fold(0u8, |acc, (a, b)| acc | (a ^ b))
        == 0
}

/// Token gửi lên chỉ hợp lệ khi băm SHA-256 khớp giá trị đã lưu và chưa hết
/// hạn. Giá trị rỗng hoặc thiếu hạn luôn bị từ chối.
fn reset_token_is_valid(
    stored_hash: Option<&str>,
    expiry: Option<DbTime>,
    presented_raw: &str,
    now: DbTime,
) -> bool {
    let Some(stored_hash) = stored_hash else {
        return false;
    };
    if presented_raw.is_empty() || expiry.is_none_or(|value| value <= now) {
        return false;
    }
    constant_time_eq(stored_hash, &hash_reset_token(presented_raw))
}

/// Gom giá trị query theo RFC 3986 (chỉ giữ ký tự unreserved).
fn encode_query_component(raw: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded = String::with_capacity(raw.len());
    for byte in raw.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(*byte as char);
            }
            other => {
                encoded.push('%');
                encoded.push(HEX[(other >> 4) as usize] as char);
                encoded.push(HEX[(other & 0x0f) as usize] as char);
            }
        }
    }
    encoded
}

fn reset_path_for_portal(portal: Option<&str>) -> Option<&'static str> {
    let portal = portal?.trim().to_ascii_lowercase();
    match portal.as_str() {
        "tenant" | "staff" | "oms" => Some("/ops/reset-password"),
        "warehouse" | "wms" => Some("/warehouse/reset-password"),
        "logistics" | "tms" => Some("/logistics/reset-password"),
        "accounting" | "fin" => Some("/accounting/reset-password"),
        "pack" | "pack-station" => Some("/pack/reset-password"),
        "customer" | "client" => Some("/client/reset-password"),
        "mobile" | "driver" => Some("/driver/reset-password"),
        "admin" | "platform" => Some("/admin/reset-password"),
        _ => None,
    }
}

/// Chọn trang đặt lại mật khẩu của đúng portal: ưu tiên header `X-Portal`,
/// sau đó suy ra từ đường dẫn endpoint (mobile/client/admin/tenant). Không rõ
/// thì mặc định về `/ops/reset-password` của cổng nhân viên.
fn reset_path_from_request(portal_header: Option<&str>, endpoint: &str) -> &'static str {
    if let Some(path) = reset_path_for_portal(portal_header) {
        return path;
    }
    let endpoint = endpoint.trim().to_ascii_lowercase();
    if endpoint.contains("/mobile/") {
        "/driver/reset-password"
    } else if endpoint.contains("/client/") {
        "/client/reset-password"
    } else if endpoint.contains("/admin/") {
        "/admin/reset-password"
    } else if endpoint.contains("/warehouse/") {
        "/warehouse/reset-password"
    } else if endpoint.contains("/logistics/") {
        "/logistics/reset-password"
    } else if endpoint.contains("/accounting/") {
        "/accounting/reset-password"
    } else if endpoint.contains("/pack/") {
        "/pack/reset-password"
    } else {
        "/ops/reset-password"
    }
}

fn app_base_url() -> String {
    std::env::var("APP_BASE_URL")
        .ok()
        .map(|value| value.trim().trim_end_matches('/').to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_APP_BASE_URL.to_string())
}

fn build_reset_link(base_url: &str, reset_path: &str, raw_token: &str, email: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    let base = if base.is_empty() {
        DEFAULT_APP_BASE_URL
    } else {
        base
    };
    let path = if reset_path.starts_with('/') {
        reset_path.to_string()
    } else {
        format!("/{reset_path}")
    };
    format!(
        "{base}{path}?token={}&email={}",
        encode_query_component(raw_token),
        encode_query_component(email.trim())
    )
}

fn reset_email_body(full_name: &str, link: &str) -> String {
    let greeting = if full_name.trim().is_empty() {
        "Xin chào,".to_string()
    } else {
        format!("Xin chào {},", full_name.trim())
    };
    format!(
        "{greeting}\n\n\
         Có yêu cầu đặt lại mật khẩu cho tài khoản SmartLogi của bạn.\n\
         Mở liên kết sau để chọn mật khẩu mới (hết hạn sau {RESET_TOKEN_TTL_MINUTES} phút):\n\
         {link}\n\n\
         Nếu bạn không yêu cầu, hãy bỏ qua email này; mật khẩu hiện tại vẫn giữ nguyên.\n"
    )
}

fn reset_email(to: &str, full_name: &str, link: &str) -> Delivery {
    Delivery {
        kind: Kind::Email,
        to: to.trim().to_string(),
        subject: "Đặt lại mật khẩu SmartLogi".to_string(),
        body: reset_email_body(full_name, link),
    }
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
    // Chỉ tra đúng cột `slug`: không fallback sang `db_schema_name`, nếu không
    // slug `public` (tên schema mặc định) có thể khớp nhầm tenant khác.
    let row: Option<(String, String, String)> = sqlx::query_as(FIND_TENANT_SQL)
        .bind(tenant_slug_key(slug))
        .fetch_optional(pool)
        .await?;

    Ok(row.map(|(id, slug, status)| TenantRow { id, slug, status }))
}

/// Khoá tra tenant là chính slug đã trim, không biến đổi `-` thành `_`.
fn tenant_slug_key(slug: &str) -> &str {
    slug.trim()
}

async fn find_tenant_by_id(pool: &PgPool, id: &str) -> Result<Option<TenantRow>, ApiError> {
    let row: Option<(String, String, String)> =
        sqlx::query_as(r#"SELECT id, slug, status FROM "Tenant" WHERE id = $1 LIMIT 1"#)
            .bind(id)
            .fetch_optional(pool)
            .await?;

    Ok(row.map(|(id, slug, status)| TenantRow { id, slug, status }))
}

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

    // Vai trò chính: ưu tiên vai trò mà site đang đăng nhập nhận.
    //
    // Không khớp thì chỉ nhân nhượng **trong nhóm nhân viên** (một quản lý kho
    // đăng nhập ở cổng nhân viên chung vẫn phải vào được). Cổng customer và
    // mobile giữ đúng allow-list: khách hàng / tài xế không đi qua cửa của nhân
    // viên chỉ vì họ mang thêm một vai trò nào đó.
    let is_staff_portal = matches!(
        portal,
        "tenant" | "staff" | "warehouse" | "logistics" | "accounting" | "pack-station"
    );
    let role = match allowed_roles(portal)
        .iter()
        .copied()
        .find(|allowed| role_names.iter().any(|name| name == allowed))
    {
        Some(role) => role.to_string(),
        None if is_staff_portal => domain::Role::ALL
            .iter()
            .map(|role| role.as_str())
            .find(|name| {
                role_names.iter().any(|value| value == name)
                    && domain::Role::from_claim(name)
                        .is_some_and(|role| role.portal_group() == domain::PortalGroup::Staff)
            })
            .map(str::to_string)
            .ok_or(ApiError::Forbidden)?,
        None => return Err(ApiError::Forbidden),
    };

    let permissions: Vec<(String, String)> = sqlx::query_as(
        "SELECT DISTINCT rp.resource, rp.action FROM role_permissions rp \
         JOIN user_roles ur ON ur.role_id = rp.role_id WHERE ur.user_id = $1",
    )
    .bind(&user.id)
    .fetch_all(&mut **tx)
    .await?;

    let mut permissions: Vec<String> = permissions
        .into_iter()
        .map(|(resource, action)| format!("{resource}:{action}"))
        .collect();

    // Hợp quyền mặc định của **mọi** vai trò đã gán, không chỉ vai trò chính:
    // người vừa quản lý kho vừa điều phối phải có cả `inventory:adjust` lẫn
    // `trips:dispatch` trong token, nếu không FE ẩn mất tab của app thứ hai và
    // backend từ chối chính công việc họ được giao.
    //
    // Bảng `custom_roles` trong DB có thể cũ hơn (seed bỏ qua khi DB đã có dữ
    // liệu), nên phải hợp thêm default của `domain` — backend vốn fallback theo
    // vai trò (`Claims::allows`), token phải khớp.
    for name in &role_names {
        let Some(role) = domain::Role::from_claim(name) else {
            continue;
        };
        for permission in role.default_permissions() {
            let owned = (*permission).to_string();
            if !permissions.contains(&owned) {
                permissions.push(owned);
            }
        }
    }
    permissions.sort();
    permissions.dedup();

    let _ = sqlx::query("UPDATE tenant_users SET last_login = now() WHERE id = $1")
        .bind(&user.id)
        .execute(&mut **tx)
        .await;

    // App tính từ **toàn bộ** vai trò, không phải site đang đăng nhập: một
    // quản lý kho đăng nhập ở cổng nhân viên vẫn thấy cả app kho và đóng gói.
    let apps: Vec<domain::AppRef> = domain::apps_for_roles(&role_names)
        .into_iter()
        .map(domain::AppRef::from)
        .collect();
    if apps.is_empty() {
        return Err(ApiError::Forbidden);
    }

    Ok(TenantSession {
        access_token: String::new(),
        refresh_token: String::new(),
        role,
        role_names,
        permissions,
        slug: tenant.slug.clone(),
        portal: portal.to_string(),
        apps,
    })
}

fn sign_session(
    tenant: &TenantRow,
    user: &TenantUserRow,
    mut session: TenantSession,
    access_secret: &str,
    refresh_secret: &str,
) -> Result<TenantSession, ApiError> {
    let claims = Claims {
        sub: user.id.clone(),
        email: user.email.clone(),
        role: session.role.clone(),
        tenant_id: tenant.id.clone(),
        tenant_slug: tenant.slug.clone(),
        schema_name: "public".to_string(),
        roles: session.role_names.clone(),
        permissions: session.permissions.clone(),
        portal: session.portal.clone(),
        apps: session.apps.clone(),
        iat: 0,
        exp: 0,
    };

    session.access_token = jwt::sign_access(&claims, access_secret)
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    session.refresh_token = jwt::sign_refresh(&user.id, &tenant.id, refresh_secret)
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    Ok(session)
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

    let mut tx = open_schema_tx(&state.db, "public", &tenant.id).await?;
    let user = load_user_by_email(&mut tx, email)
        .await?
        .ok_or(ApiError::Unauthorized)?;

    if user.password_hash.is_empty()
        || !bcrypt_verify(password.to_string(), user.password_hash.clone()).await
    {
        return Err(ApiError::Unauthorized);
    }

    let session = session_data(&mut tx, &tenant, &user, portal).await?;
    let session = sign_session(
        &tenant,
        &user,
        session,
        &state.config.jwt_secret,
        &state.config.jwt_refresh_secret,
    )?;
    tx.commit().await?;
    Ok(session)
}

async fn refresh_session(
    state: &AppState,
    refresh_token: &str,
    portal: &str,
) -> Result<TenantSession, ApiError> {
    let payload = jwt::verify_refresh(refresh_token, &state.config.jwt_refresh_secret)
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

    let mut tx = open_schema_tx(&state.db, "public", &tenant.id).await?;
    let user = load_user_by_id(&mut tx, &payload.sub)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    if user.status != "ACTIVE" {
        return Err(ApiError::Unauthorized);
    }

    let session = session_data(&mut tx, &tenant, &user, portal).await?;
    let session = sign_session(
        &tenant,
        &user,
        session,
        &state.config.jwt_secret,
        &state.config.jwt_refresh_secret,
    )?;
    tx.commit().await?;
    Ok(session)
}

async fn tenant_login(
    State(state): State<AppState>,
    ip: ClientIp,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<LoginResponse>, ApiError> {
    throttle(&state, &ip, "tenant-login", 5)?;
    let slug = required_slug(&headers)?;
    let (email, password) = credentials(&body)?;
    let portal = normalize_portal(header_value(&headers, "x-portal"))
        .ok_or_else(|| ApiError::BadRequest("x-portal không hợp lệ.".to_string()))?;
    let session = login_tenant(&state, &slug, &email, &password, portal).await?;

    Ok(Json(LoginResponse {
        ok: true,
        access_token: session.access_token,
        refresh_token: session.refresh_token,
        role: session.role,
        slug: session.slug,
        permissions: session.permissions,
        landing: session
            .apps
            .first()
            .map(|app| app.path.clone())
            .unwrap_or_default(),
        apps: session.apps,
    }))
}

async fn mobile_login(
    State(state): State<AppState>,
    ip: ClientIp,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<MobileLoginResponse>, ApiError> {
    throttle(&state, &ip, "mobile-login", 5)?;
    let slug = required_slug(&headers)?;
    let (email, password) = credentials(&body)?;
    let session = login_tenant(&state, &slug, &email, &password, "mobile").await?;

    Ok(Json(MobileLoginResponse {
        ok: true,
        access_token: session.access_token,
        refresh_token: session.refresh_token,
        role: session.role,
        permissions: session.permissions,
        landing: session
            .apps
            .first()
            .map(|app| app.path.clone())
            .unwrap_or_default(),
        apps: session.apps,
    }))
}

async fn tenant_refresh(
    State(state): State<AppState>,
    ip: ClientIp,
    Json(body): Json<Value>,
) -> Result<Json<RefreshResponse>, ApiError> {
    refresh_response(&state, &ip, &body, "tenant").await
}

async fn mobile_refresh(
    State(state): State<AppState>,
    ip: ClientIp,
    Json(body): Json<Value>,
) -> Result<Json<RefreshResponse>, ApiError> {
    refresh_response(&state, &ip, &body, "mobile").await
}

async fn refresh_response(
    state: &AppState,
    ip: &ClientIp,
    body: &Value,
    portal: &str,
) -> Result<Json<RefreshResponse>, ApiError> {
    throttle(state, ip, "refresh", 10)?;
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
        landing: session
            .apps
            .first()
            .map(|app| app.path.clone())
            .unwrap_or_default(),
        apps: session.apps,
    }))
}

async fn tenant_google(
    State(state): State<AppState>,
    ip: ClientIp,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<LoginResponse>, ApiError> {
    throttle(&state, &ip, "tenant-google", 5)?;
    let slug = required_slug(&headers)?;
    let portal = normalize_portal(header_value(&headers, "x-portal"))
        .ok_or_else(|| ApiError::BadRequest("x-portal không hợp lệ.".to_string()))?;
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
        permissions: session.permissions,
        landing: session
            .apps
            .first()
            .map(|app| app.path.clone())
            .unwrap_or_default(),
        apps: session.apps,
    }))
}

async fn mobile_google(
    State(state): State<AppState>,
    ip: ClientIp,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<MobileLoginResponse>, ApiError> {
    throttle(&state, &ip, "mobile-google", 5)?;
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
        permissions: session.permissions,
        landing: session
            .apps
            .first()
            .map(|app| app.path.clone())
            .unwrap_or_default(),
        apps: session.apps,
    }))
}

async fn client_google(
    State(state): State<AppState>,
    ip: ClientIp,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<MobileLoginResponse>, ApiError> {
    throttle(&state, &ip, "client-google", 5)?;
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
        permissions: session.permissions,
        landing: session
            .apps
            .first()
            .map(|app| app.path.clone())
            .unwrap_or_default(),
        apps: session.apps,
    }))
}

async fn admin_google(
    State(state): State<AppState>,
    ip: ClientIp,
    Json(body): Json<Value>,
) -> Result<Json<AdminLoginResponse>, ApiError> {
    throttle(&state, &ip, "admin-google", 5)?;
    let credential = body_string(&body, "credential").unwrap_or_default();

    let identity =
        crate::routes::google::verify(&credential, state.config.google_client_id.as_deref())
            .await?;

    let admin = match find_admin_by_email(&state.db, &identity.email).await? {
        Some(admin) => admin,
        None => {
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
        permissions: Vec::new(),
        landing: claims
            .apps
            .first()
            .map(|app| app.path.clone())
            .unwrap_or_default(),
        apps: claims.apps.clone(),
    }))
}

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

    let mut tx = open_schema_tx(&state.db, "public", &tenant.id).await?;
    let user = match load_user_by_email(&mut tx, &identity.email).await? {
        Some(user) => user,
        None => {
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

    if user.status != "ACTIVE" {
        return Err(ApiError::Forbidden);
    }

    let session = session_data(&mut tx, &tenant, &user, portal).await?;
    let session = sign_session(
        &tenant,
        &user,
        session,
        &state.config.jwt_secret,
        &state.config.jwt_refresh_secret,
    )?;
    tx.commit().await?;
    Ok(session)
}

async fn legacy_refresh(
    State(state): State<AppState>,
    ip: ClientIp,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    throttle(&state, &ip, "legacy-refresh", 10)?;
    let token = body_string(&body, "refreshToken")
        .filter(|token| !token.is_empty())
        .ok_or(ApiError::Unauthorized)?;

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

    let mut tx = open_schema_tx(&state.db, "public", &tenant.id).await?;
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
        schema_name: "public".to_string(),
        roles: session.role_names.clone(),
        permissions: session.permissions.clone(),
        portal: session.portal.clone(),
        apps: session.apps.clone(),
        iat: 0,
        exp: 0,
    };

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
    ip: ClientIp,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<MessageResponse>, ApiError> {
    throttle(&state, &ip, "forgot", 3)?;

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
    let reset_path = reset_path_from_request(header_value(&headers, "x-portal"), uri.path());

    let Some(tenant) = find_tenant(&state.db, slug).await? else {
        return Ok(Json(message));
    };
    if tenant.status != "ACTIVE" {
        return Ok(Json(message));
    }

    let mut tx = open_schema_tx(&state.db, "public", &tenant.id).await?;
    let Some(user) = load_user_by_email(&mut tx, &email).await? else {
        tx.commit().await?;
        return Ok(Json(message));
    };

    let raw_token = generate_reset_token();
    let token_hash = hash_reset_token(&raw_token);
    let expiry = DbTime::now() + chrono::Duration::minutes(RESET_TOKEN_TTL_MINUTES);
    sqlx::query("UPDATE tenant_users SET reset_token = $2, reset_token_expiry = $3 WHERE id = $1")
        .bind(&user.id)
        .bind(&token_hash)
        .bind(expiry)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    let link = build_reset_link(&app_base_url(), reset_path, &raw_token, &user.email);
    let delivery = reset_email(&user.email, &user.full_name, &link);
    if let Err(error) = notify_transport::deliver(&state.config, &delivery).await {
        // Provider thiếu/sai vẫn trả thông điệp generic để không lộ tài khoản
        // tồn tại; xoá token vừa ghi để không còn token mồ côi dùng được.
        tracing::warn!(
            tenant_id = %tenant.id,
            user_id = %user.id,
            error = %error,
            "gửi email đặt lại mật khẩu thất bại; xoá reset token vừa tạo"
        );
        match open_schema_tx(&state.db, "public", &tenant.id).await {
            Ok(mut cleanup) => {
                let result = sqlx::query(
                    "UPDATE tenant_users SET reset_token = NULL, reset_token_expiry = NULL \
                     WHERE id = $1 AND reset_token = $2",
                )
                .bind(&user.id)
                .bind(&token_hash)
                .execute(&mut *cleanup)
                .await;
                match result {
                    Ok(_) => {
                        if let Err(error) = cleanup.commit().await {
                            tracing::error!(
                                tenant_id = %tenant.id,
                                user_id = %user.id,
                                error = %error,
                                "không commit được việc xoá reset token sau lỗi gửi email"
                            );
                        }
                    }
                    Err(error) => {
                        tracing::error!(
                            tenant_id = %tenant.id,
                            user_id = %user.id,
                            error = %error,
                            "không xoá được reset token sau lỗi gửi email"
                        );
                        let _ = cleanup.rollback().await;
                    }
                }
            }
            Err(error) => {
                tracing::error!(
                    tenant_id = %tenant.id,
                    user_id = %user.id,
                    error = %error,
                    "không mở được transaction xoá reset token sau lỗi gửi email"
                );
            }
        }
    } else {
        tracing::info!(
            tenant_id = %tenant.id,
            user_id = %user.id,
            "đã gửi email đặt lại mật khẩu"
        );
    }

    Ok(Json(message))
}

async fn tenant_reset(
    State(state): State<AppState>,
    ip: ClientIp,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<MessageResponse>, ApiError> {
    throttle(&state, &ip, "reset", 5)?;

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

    let mut tx = open_schema_tx(&state.db, "public", &tenant.id).await?;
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
            reset_token_is_valid(stored_token.as_deref(), expiry, &token, DbTime::now())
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

    let digest = hash_api_key(&raw_key);

    let row: Option<ApiKeyRow> = sqlx::query_as(
        r#"SELECT k.tenant_id, k.scopes, k.revoked_at, k.deleted_at, t.status
           FROM tenant_api_keys k JOIN "Tenant" t ON t.id = k.tenant_id
           WHERE k.key_hash = $1 LIMIT 1"#,
    )
    .bind(&digest)
    .fetch_optional(&state.db)
    .await?;

    let Some((tenant_id, scopes, revoked_at, deleted_at, tenant_status)) = row else {
        if let Some(client) = find_client_api_key(&state.db, &digest).await {
            return Ok(Json(ApiKeyResponse {
                valid: true,
                tenant_id: Some(client.tenant_id),
                scopes: Some(client.scopes),
            }));
        }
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
    ip: ClientIp,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<MobileLoginResponse>, ApiError> {
    throttle(&state, &ip, "client-login", 5)?;

    let slug = required_slug(&headers)?;
    let (email, password) = credentials(&body)?;
    let session = login_tenant(&state, &slug, &email, &password, "customer").await?;

    Ok(Json(MobileLoginResponse {
        ok: true,
        access_token: session.access_token,
        refresh_token: session.refresh_token,
        role: session.role,
        permissions: session.permissions,
        landing: session
            .apps
            .first()
            .map(|app| app.path.clone())
            .unwrap_or_default(),
        apps: session.apps,
    }))
}

async fn client_refresh(
    State(state): State<AppState>,
    ip: ClientIp,
    Json(body): Json<Value>,
) -> Result<Json<RefreshResponse>, ApiError> {
    refresh_response(&state, &ip, &body, "customer").await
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
        portal: "admin".to_string(),
        apps: domain::apps_for_roles(&["SUPER_ADMIN".to_string()])
            .into_iter()
            .map(domain::AppRef::from)
            .collect(),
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
    ip: ClientIp,
    Json(body): Json<Value>,
) -> Result<Json<AdminLoginResponse>, ApiError> {
    throttle(&state, &ip, "admin-login", 5)?;
    let (email, password) = credentials(&body)?;

    let admin = find_admin_by_email(&state.db, &email)
        .await?
        .ok_or(ApiError::Unauthorized)?;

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
        permissions: Vec::new(),
        landing: claims
            .apps
            .first()
            .map(|app| app.path.clone())
            .unwrap_or_default(),
        apps: claims.apps.clone(),
    }))
}

async fn admin_refresh(
    State(state): State<AppState>,
    ip: ClientIp,
    Json(body): Json<Value>,
) -> Result<Json<AdminLoginResponse>, ApiError> {
    throttle(&state, &ip, "admin-refresh", 10)?;
    let token = body_string(&body, "refreshToken")
        .filter(|token| !token.is_empty())
        .ok_or_else(|| ApiError::BadRequest("Missing refresh token".to_string()))?;

    let payload = jwt::verify_platform_refresh(&token, &state.config.jwt_secret)
        .map_err(|_| ApiError::Unauthorized)?;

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
        permissions: Vec::new(),
        landing: claims
            .apps
            .first()
            .map(|app| app.path.clone())
            .unwrap_or_default(),
        apps: claims.apps.clone(),
    }))
}

async fn admin_forgot(
    State(state): State<AppState>,
    ip: ClientIp,
    Json(body): Json<Value>,
) -> Result<Json<MessageResponse>, ApiError> {
    throttle(&state, &ip, "admin-forgot", 3)?;
    let email = body_string(&body, "email").unwrap_or_default();
    let message = MessageResponse {
        ok: true,
        message: "If this email exists, a reset link has been sent.".to_string(),
    };

    let raw_token = generate_reset_token();
    let token_hash = hash_reset_token(&raw_token);
    if let Some(admin) = find_admin_by_email(&state.db, &email).await? {
        let expiry = DbTime::now() + chrono::Duration::minutes(RESET_TOKEN_TTL_MINUTES);
        sqlx::query(
            "UPDATE system_admins SET reset_token = $2, reset_token_expiry = $3 WHERE id = $1",
        )
        .bind(&admin.id)
        .bind(&token_hash)
        .bind(expiry)
        .execute(&state.db)
        .await?;

        let link = build_reset_link(
            &app_base_url(),
            "/admin/reset-password",
            &raw_token,
            &admin.email,
        );
        let delivery = reset_email(&admin.email, &admin.full_name, &link);
        if let Err(error) = notify_transport::deliver(&state.config, &delivery).await {
            tracing::warn!(
                admin_id = %admin.id,
                error = %error,
                "gửi email đặt lại mật khẩu super admin thất bại; xoá reset token vừa tạo"
            );
            let cleanup = sqlx::query(
                "UPDATE system_admins SET reset_token = NULL, reset_token_expiry = NULL \
                 WHERE id = $1 AND reset_token = $2",
            )
            .bind(&admin.id)
            .bind(&token_hash)
            .execute(&state.db)
            .await;
            if let Err(error) = cleanup {
                tracing::error!(
                    admin_id = %admin.id,
                    error = %error,
                    "không xoá được reset token super admin sau lỗi gửi email"
                );
            }
        } else {
            tracing::info!(
                admin_id = %admin.id,
                "đã gửi email đặt lại mật khẩu super admin"
            );
        }
    }

    Ok(Json(message))
}

async fn admin_reset(
    State(state): State<AppState>,
    ip: ClientIp,
    Json(body): Json<Value>,
) -> Result<Json<MessageResponse>, ApiError> {
    throttle(&state, &ip, "admin-reset", 5)?;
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
            reset_token_is_valid(stored_token.as_deref(), expiry, &token, DbTime::now())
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
        assert_eq!(normalize_portal(None), Some("tenant"));
        assert_eq!(normalize_portal(Some("customer")), Some("customer"));
        assert_eq!(normalize_portal(Some("pack-station")), Some("pack-station"));
        assert_eq!(normalize_portal(Some("mobile")), Some("mobile"));
        assert_eq!(normalize_portal(Some("warehouse")), Some("warehouse"));
        assert_eq!(normalize_portal(Some("logistics")), Some("logistics"));
        assert_eq!(normalize_portal(Some("accounting")), Some("accounting"));
        assert_eq!(normalize_portal(Some("unknown")), None);
    }

    #[test]
    fn portal_role_lists_match_nest() {
        assert!(allowed_roles("tenant").contains(&"TENANT_ADMIN"));
        assert!(allowed_roles("tenant").contains(&"TENANT_USER"));
        assert!(!allowed_roles("tenant").contains(&"CUSTOMER_CLIENT"));
        assert_eq!(allowed_roles("customer"), &["CUSTOMER_CLIENT"]);
        assert_eq!(allowed_roles("mobile"), &["DRIVER"]);
        assert!(!allowed_roles("pack-station").contains(&"DRIVER"));
    }

    /// Cửa nhân viên chung không được nới cho danh tính khác: một tài khoản
    /// khách hàng lỡ được gán thêm vai trò kho vẫn không đăng nhập được ở
    /// /ops/login, vì app của họ là cổng khách hàng.
    #[test]
    fn staff_portal_still_rejects_customer_and_driver_roles() {
        assert!(!allowed_roles("tenant").contains(&"CUSTOMER_CLIENT"));
        assert!(!allowed_roles("tenant").contains(&"DRIVER"));
        assert!(!allowed_roles("staff").contains(&"CUSTOMER_CLIENT"));
        assert!(!allowed_roles("staff").contains(&"DRIVER"));
    }

    #[test]
    fn shared_staff_portal_admits_every_internal_role() {
        for role in [
            "TENANT_ADMIN",
            "TENANT_USER",
            "WAREHOUSE_MANAGER",
            "WAREHOUSE_STAFF",
            "LOGISTICS_MANAGER",
            "ACCOUNTANT",
        ] {
            assert!(
                allowed_roles("staff").contains(&role),
                "cửa đăng nhập chung phải nhận {role}"
            );
        }
        assert!(!allowed_roles("staff").contains(&"DRIVER"));
        assert!(!allowed_roles("staff").contains(&"CUSTOMER_CLIENT"));
        assert!(!allowed_roles("staff").contains(&"SUPER_ADMIN"));
        assert_eq!(normalize_portal(Some("staff")), Some("staff"));
    }

    #[test]
    fn each_stage_portal_admits_only_its_own_roles() {
        assert!(!allowed_roles("tenant").contains(&"DRIVER"));
        assert!(!allowed_roles("tenant").contains(&"WAREHOUSE_STAFF"));
        assert!(!allowed_roles("tenant").contains(&"LOGISTICS_MANAGER"));

        assert!(allowed_roles("warehouse").contains(&"WAREHOUSE_MANAGER"));
        assert!(allowed_roles("warehouse").contains(&"WAREHOUSE_STAFF"));
        assert!(allowed_roles("warehouse").contains(&"TENANT_ADMIN"));
        assert!(!allowed_roles("warehouse").contains(&"LOGISTICS_MANAGER"));

        assert!(allowed_roles("logistics").contains(&"LOGISTICS_MANAGER"));
        assert!(!allowed_roles("logistics").contains(&"WAREHOUSE_STAFF"));

        assert!(allowed_roles("accounting").contains(&"ACCOUNTANT"));
        assert!(allowed_roles("accounting").contains(&"TENANT_ADMIN"));
        assert!(!allowed_roles("accounting").contains(&"WAREHOUSE_STAFF"));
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
        let token = generate_reset_token();
        assert_eq!(token.len(), 64);
        assert!(token.chars().all(|value| value.is_ascii_hexdigit()));
    }

    #[test]
    fn reset_token_is_hashed_with_sha256_and_never_stored_raw() {
        let raw = generate_reset_token();
        let hash = hash_reset_token(&raw);
        assert_eq!(hash.len(), 64);
        assert!(hash.chars().all(|value| value.is_ascii_hexdigit()));
        assert_ne!(hash, raw);
        assert_eq!(hash, hash_reset_token(&raw));
        assert_ne!(hash, hash_reset_token("token-khac"));
        assert_eq!(
            hash_reset_token("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn reset_token_validity_checks_hash_and_expiry() {
        let now = DbTime::now();
        let raw = generate_reset_token();
        let hash = hash_reset_token(&raw);
        let future = now + chrono::Duration::minutes(5);
        let past = now - chrono::Duration::minutes(1);

        assert!(reset_token_is_valid(Some(&hash), Some(future), &raw, now));
        assert!(!reset_token_is_valid(Some(&hash), Some(past), &raw, now));
        assert!(!reset_token_is_valid(Some(&hash), None, &raw, now));
        assert!(!reset_token_is_valid(None, Some(future), &raw, now));
        assert!(!reset_token_is_valid(Some(&hash), Some(future), "", now));
        assert!(!reset_token_is_valid(Some(&raw), Some(future), &raw, now));
        assert!(!reset_token_is_valid(
            Some(&hash),
            Some(future),
            "token-sai",
            now
        ));
    }

    #[test]
    fn reset_link_uses_base_url_path_and_encodes_email() {
        let link = build_reset_link(
            "https://app.smartlogi.vn///",
            "/ops/reset-password",
            "abc123",
            "lan+1@demo.vn",
        );
        assert_eq!(
            link,
            "https://app.smartlogi.vn/ops/reset-password?token=abc123&email=lan%2B1%40demo.vn"
        );
        let fallback = build_reset_link("", "ops/reset-password", "tok", "a@b.vn");
        assert_eq!(
            fallback,
            "http://localhost:4200/ops/reset-password?token=tok&email=a%40b.vn"
        );
    }

    #[test]
    fn reset_path_selects_portal_from_header_or_endpoint() {
        assert_eq!(
            reset_path_from_request(Some("tenant"), "/api/v1/tenant/auth/forgot-password"),
            "/ops/reset-password"
        );
        assert_eq!(
            reset_path_from_request(Some("warehouse"), "/api/v1/tenant/auth/forgot-password"),
            "/warehouse/reset-password"
        );
        assert_eq!(
            reset_path_from_request(Some("logistics"), "/api/v1/tenant/auth/forgot-password"),
            "/logistics/reset-password"
        );
        assert_eq!(
            reset_path_from_request(Some("accounting"), "/api/v1/tenant/auth/forgot-password"),
            "/accounting/reset-password"
        );
        assert_eq!(
            reset_path_from_request(Some("pack-station"), "/api/v1/tenant/auth/forgot-password"),
            "/pack/reset-password"
        );
        assert_eq!(
            reset_path_from_request(None, "/api/v1/mobile/auth/forgot-password"),
            "/driver/reset-password"
        );
        assert_eq!(
            reset_path_from_request(Some("customer"), "/api/v1/tenant/auth/forgot-password"),
            "/client/reset-password"
        );
        assert_eq!(
            reset_path_from_request(None, "/api/v1/admin/auth/forgot-password"),
            "/admin/reset-password"
        );
        assert_eq!(
            reset_path_from_request(None, "/api/v1/tenant/auth/forgot-password"),
            "/ops/reset-password"
        );
        assert_eq!(
            reset_path_from_request(Some("khong-ro"), "/api/v1/tenant/auth/forgot-password"),
            "/ops/reset-password"
        );
    }

    #[test]
    fn reset_email_contains_link_and_expiry_not_raw_token_log() {
        let raw = generate_reset_token();
        let link = build_reset_link(
            "http://localhost:4200",
            "/driver/reset-password",
            &raw,
            "driver@demo.vn",
        );
        let delivery = reset_email("driver@demo.vn", "Tài xế", &link);
        assert_eq!(delivery.kind, Kind::Email);
        assert_eq!(delivery.to, "driver@demo.vn");
        assert!(delivery.body.contains(&link));
        assert!(delivery.body.contains("15 phút"));
        assert!(delivery.subject.contains("Đặt lại mật khẩu"));
    }

    #[test]
    fn find_tenant_query_only_matches_slug() {
        assert!(FIND_TENANT_SQL.contains("WHERE slug = $1"));
        assert!(!FIND_TENANT_SQL.contains("db_schema_name"));
        assert!(!FIND_TENANT_SQL.contains("$2"));
        // Slug "public" tra đúng cột slug, không bị đổi thành schema hint.
        assert_eq!(tenant_slug_key(" public "), "public");
    }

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
    async fn throttle_buckets_are_per_client_ip() {
        let state = crate::app::test_state();
        let first = ClientIp("203.0.113.1".to_string());
        let second = ClientIp("2001:db8::9".to_string());

        for _ in 0..5 {
            assert!(throttle(&state, &first, "tenant-login", 5).is_ok());
        }
        assert!(
            throttle(&state, &first, "tenant-login", 5).is_err(),
            "request thứ 6 từ cùng IP phải bị chặn"
        );

        // IP khác có bucket riêng, kể cả IPv6.
        assert!(throttle(&state, &second, "tenant-login", 5).is_ok());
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
