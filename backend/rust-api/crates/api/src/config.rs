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

use std::{env, net::SocketAddr, str::FromStr};

use anyhow::{Context, Result};

#[derive(Debug, Clone)]
pub struct Config {
    pub app_env: String,
    pub port: u16,
    pub database_url: String,
    pub db_max_connections: u32,
    pub jwt_secret: String,
    /// Refresh tokens: Nest dùng `JWT_REFRESH_SECRET` nếu có, ngược lại dùng
    /// `JWT_SECRET` (mặc định dùng chung access secret nếu không đặt riêng).
    /// Tách khỏi access secret đúng như Nest (`JWT_REFRESH_SECRET`) và dùng
    /// thống nhất khi ký/verify mọi refresh token.
    pub jwt_refresh_secret: String,
    pub allowed_origins: Vec<String>,
    pub request_timeout_secs: u64,
    /// Google OAuth client id cho đăng nhập Google. Thiếu ⇒ login Google trả
    /// 400 kèm lý do, không âm thầm bỏ qua.
    pub google_client_id: Option<String>,
    /// Stripe secret cho payment-intent. Thiếu ⇒ route trả 503.
    pub stripe_secret_key: Option<String>,
    /// Stripe webhook signing secret. Thiếu ⇒ từ chối mọi webhook.
    pub stripe_webhook_secret: Option<String>,
    /// Thư mục `dist` của một portal Leptos. Có giá trị ⇒ binary phục vụ luôn
    /// file tĩnh và fallback SPA, đúng mô hình "một binary, một cổng".
    /// Để trống ⇒ chỉ phục vụ `/api/v1`, gateway/CDN lo phần tĩnh.
    pub static_dir: Option<String>,
    /// Kho S3 cho ảnh POD/chữ ký (LocalStack/MinIO/AWS). Thiếu access/secret
    /// key ⇒ upload POD trả 503 kèm lý do, không âm thầm bỏ qua.
    pub s3_endpoint: Option<String>,
    pub s3_bucket: Option<String>,
    pub s3_region: Option<String>,
    pub s3_access_key: Option<String>,
    pub s3_secret_key: Option<String>,
    /// `GPS_AUTH_TOKEN` — token thiết bị GPS dùng cho `/gps/ingest` (thay
    /// `backend/gps-ingestion-service`). Thiếu ⇒ route đó trả 503.
    pub gps_auth_token: Option<String>,
    /// Cổng UDP nhận điểm GPS (`UDP_PORT`, mặc định 8091). `0` để tắt.
    pub gps_udp_port: u16,
    /// `WEBHOOK_AUTH_TOKEN` — token dịch vụ nội bộ gọi `/inbound/webhooks/*`
    /// (thay `backend/webhook-service`). Thiếu ⇒ nhóm route đó trả 503.
    pub webhook_auth_token: Option<String>,
    /// Cờ cho phép webhook đích dùng `http` thay vì `https` (chỉ môi trường nội bộ).
    pub allow_insecure_webhooks: bool,
    /// `AI_API_KEY` — token service nội bộ dùng cho nhóm route `/ai/v1/*`.
    /// Thiếu ⇒ chỉ JWT người dùng mới gọi được.
    pub ai_api_key: Option<String>,
}

fn opt_env(key: &str) -> Option<String> {
    env::var(key)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// URL mặc định của các provider ngoài. Tách thành hằng số để test và môi
/// trường mock dùng chung một nguồn, và để production vẫn trỏ đúng dịch vụ
/// thật khi biến override để trống.
pub const DEFAULT_APP_BASE_URL: &str = "http://localhost:4200";
pub const DEFAULT_SENDGRID_API_URL: &str = "https://api.sendgrid.com/v3/mail/send";
pub const DEFAULT_TWILIO_API_BASE: &str = "https://api.twilio.com";
pub const DEFAULT_FCM_API_URL: &str = "https://fcm.googleapis.com/fcm/send";
pub const DEFAULT_GOOGLE_JWKS_URL: &str = "https://www.googleapis.com/oauth2/v3/certs";
pub const DEFAULT_STRIPE_API_BASE: &str = "https://api.stripe.com";

/// Chuẩn hoá URL override: trim khoảng trắng, bỏ `/` cuối; rỗng ⇒ default.
/// Hàm thuần để test không cần sửa biến môi trường toàn tiến trình.
pub fn normalized_env_url(raw: Option<&str>, default: &str) -> String {
    raw.map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.trim_end_matches('/').to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| default.trim_end_matches('/').to_string())
}

/// Đọc URL override từ env (nếu có), fallback về default production.
pub fn env_url(key: &str, default: &str) -> String {
    let raw = opt_env(key);
    normalized_env_url(raw.as_deref(), default)
}

/// `APP_BASE_URL` — gốc link trong email (reset mật khẩu...), default local.
#[allow(dead_code)]
pub fn app_base_url() -> String {
    env_url("APP_BASE_URL", DEFAULT_APP_BASE_URL)
}

/// `OSRM_BASE_URL` — base URL OSRM (không gồm `/table/...`). Thiếu ⇒ `None`
/// để VRP fallback haversine × 1.41.
pub fn osrm_base_url() -> Option<String> {
    opt_env("OSRM_BASE_URL").map(|value| value.trim_end_matches('/').to_string())
}

pub fn sendgrid_api_url() -> String {
    env_url("SENDGRID_API_URL", DEFAULT_SENDGRID_API_URL)
}

pub fn twilio_api_base() -> String {
    env_url("TWILIO_API_BASE", DEFAULT_TWILIO_API_BASE)
}

pub fn fcm_api_url() -> String {
    env_url("FCM_API_URL", DEFAULT_FCM_API_URL)
}

pub fn google_jwks_url() -> String {
    env_url("GOOGLE_JWKS_URL", DEFAULT_GOOGLE_JWKS_URL)
}

pub fn stripe_api_base() -> String {
    env_url("STRIPE_API_BASE", DEFAULT_STRIPE_API_BASE)
}

fn flag_env(key: &str) -> bool {
    env::var(key)
        .map(|value| value.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

fn parse_or<T>(key: &str, default: T) -> Result<T>
where
    T: FromStr,
    T::Err: std::fmt::Display,
{
    match env::var(key) {
        Ok(raw) if !raw.trim().is_empty() => raw
            .trim()
            .parse::<T>()
            .map_err(|error| anyhow::anyhow!("{key} is invalid: {error}")),
        _ => Ok(default),
    }
}

/// Chuẩn hoá `ALLOWED_ORIGINS`: tách bằng dấu phẩy, trim, lowercase, bỏ rỗng.
fn parse_allowed_origins(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.to_ascii_lowercase())
        .collect()
}

fn is_production(app_env: &str) -> bool {
    app_env.trim().eq_ignore_ascii_case("production")
}

/// Giá trị mẫu/placeholder không được dùng làm mật khẩu production.
fn is_placeholder_secret(value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    lower.is_empty()
        || lower.starts_with("change_me")
        || matches!(
            lower.as_str(),
            "changeme" | "password" | "postgres" | "secret" | "test" | "admin"
        )
}

/// Tách host khỏi origin/URL để kiểm loopback (không cần crate URL parser).
fn url_host(raw: &str) -> &str {
    let rest = raw
        .trim()
        .split_once("://")
        .map_or(raw.trim(), |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    if let Some(stripped) = authority.strip_prefix('[') {
        stripped.split(']').next().unwrap_or(stripped)
    } else {
        authority.split(':').next().unwrap_or(authority)
    }
}

fn is_loopback_host(raw: &str) -> bool {
    let host = url_host(raw).to_ascii_lowercase();
    host == "localhost"
        || host.ends_with(".localhost")
        || host == "127.0.0.1"
        || host == "::1"
        || host.starts_with("127.")
}

/// Production fail-closed: bắt buộc có origin cụ thể, không wildcard và không
/// trỏ loopback (domain thật đã được TLS terminator công khai).
/// Development giữ hành vi cũ (rỗng = cho phép mọi origin trong `app.rs`).
fn validate_production_cors(app_env: &str, origins: &[String]) -> Result<()> {
    if !is_production(app_env) {
        return Ok(());
    }
    if origins.is_empty() {
        anyhow::bail!(
            "ALLOWED_ORIGINS is required in production (comma-separated origins, e.g. https://app.example.com)"
        );
    }
    if origins.iter().any(|origin| origin.contains('*')) {
        anyhow::bail!("ALLOWED_ORIGINS must not contain wildcard '*' in production");
    }
    if origins.iter().any(|origin| is_loopback_host(origin)) {
        anyhow::bail!("ALLOWED_ORIGINS must not point to localhost/loopback in production");
    }
    Ok(())
}

/// Production: `APP_BASE_URL` dựng link email (reset mật khẩu...). Thiếu hoặc
/// để mặc định localhost sẽ gửi khách link hỏng, nên chặn lúc khởi động.
fn validate_production_base_url(app_env: &str, raw: Option<&str>) -> Result<()> {
    if !is_production(app_env) {
        return Ok(());
    }
    let value = raw
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            anyhow::anyhow!("APP_BASE_URL is required in production (e.g. https://app.example.com)")
        })?;
    if !value.to_ascii_lowercase().starts_with("https://") {
        anyhow::bail!("APP_BASE_URL must use https:// in production");
    }
    if is_loopback_host(value) {
        anyhow::bail!("APP_BASE_URL must not point to localhost/loopback in production");
    }
    Ok(())
}

/// Production: role ứng dụng `smartlogi_app` dùng mật khẩu riêng, không lặp
/// placeholder của compose/example và không trùng mật khẩu superuser Postgres.
/// `db-migrator` thấy cả hai biến nên sẽ chặn stack trước khi API nhận request.
fn validate_production_db(
    app_env: &str,
    app_db_password: Option<&str>,
    postgres_password: Option<&str>,
) -> Result<()> {
    if !is_production(app_env) {
        return Ok(());
    }
    let app = app_db_password
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| anyhow::anyhow!("APP_DB_PASSWORD is required in production"))?;
    if is_placeholder_secret(app) || app.len() < 12 {
        anyhow::bail!(
            "APP_DB_PASSWORD must be a non-placeholder secret of at least 12 characters in production"
        );
    }
    if let Some(pg) = postgres_password
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        if is_placeholder_secret(pg) || pg.len() < 12 {
            anyhow::bail!(
                "POSTGRES_PASSWORD must be a non-placeholder secret of at least 12 characters in production"
            );
        }
        if pg == app {
            anyhow::bail!("APP_DB_PASSWORD must differ from POSTGRES_PASSWORD in production");
        }
    }
    Ok(())
}

/// Production không được dùng credential S3 mặc định `test`/rỗng. Development
/// vẫn dùng LocalStack với key `test` như trước.
fn validate_production_s3(
    app_env: &str,
    access_key: Option<&str>,
    secret_key: Option<&str>,
) -> Result<()> {
    if !is_production(app_env) {
        return Ok(());
    }
    for (name, value) in [("S3_ACCESS_KEY", access_key), ("S3_SECRET_KEY", secret_key)] {
        match value {
            Some(value)
                if !value.trim().is_empty() && !value.trim().eq_ignore_ascii_case("test") => {}
            Some(_) => anyhow::bail!(
                "{name} must not use the development placeholder 'test' in production"
            ),
            None => anyhow::bail!("{name} is required in production (do not use 'test')"),
        }
    }
    Ok(())
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let app_env = env::var("APP_ENV")
            .map(|value| value.trim().to_ascii_lowercase())
            .ok()
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "development".to_string());

        let database_url = env::var("DATABASE_URL").context("DATABASE_URL is required")?;

        const DEV_JWT_SECRET: &str = "dev-only-change-me-smartlogi-secret-please-rotate";
        let jwt_secret = match env::var("JWT_SECRET") {
            Ok(value) => value,
            Err(_) if app_env == "production" => {
                anyhow::bail!("JWT_SECRET is required in production");
            }
            Err(_) => DEV_JWT_SECRET.to_string(),
        };

        if app_env == "production" && (jwt_secret.len() < 32 || jwt_secret == DEV_JWT_SECRET) {
            anyhow::bail!("JWT_SECRET must be at least 32 characters in production");
        }

        let jwt_refresh_secret = match env::var("JWT_REFRESH_SECRET") {
            Ok(value) if !value.trim().is_empty() => value.trim().to_string(),
            _ => jwt_secret.clone(),
        };
        if app_env == "production" && jwt_refresh_secret.len() < 32 {
            anyhow::bail!("JWT_REFRESH_SECRET must be at least 32 characters in production");
        }

        let allowed_origins =
            parse_allowed_origins(&env::var("ALLOWED_ORIGINS").unwrap_or_default());
        validate_production_cors(&app_env, &allowed_origins)?;

        let s3_access_key = opt_env("S3_ACCESS_KEY");
        let s3_secret_key = opt_env("S3_SECRET_KEY");
        validate_production_s3(&app_env, s3_access_key.as_deref(), s3_secret_key.as_deref())?;

        let base_url = opt_env("APP_BASE_URL");
        validate_production_base_url(&app_env, base_url.as_deref())?;
        let app_db_password = opt_env("APP_DB_PASSWORD");
        let postgres_password = opt_env("POSTGRES_PASSWORD");
        validate_production_db(
            &app_env,
            app_db_password.as_deref(),
            postgres_password.as_deref(),
        )?;

        Ok(Self {
            app_env,
            port: parse_or("PORT", 8080u16)?,
            database_url,
            db_max_connections: parse_or("DB_MAX_CONNECTIONS", 10u32)?,
            jwt_secret,
            jwt_refresh_secret,
            allowed_origins,
            request_timeout_secs: parse_or("REQUEST_TIMEOUT_SECS", 30u64)?,
            google_client_id: env::var("GOOGLE_CLIENT_ID")
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty()),
            stripe_secret_key: env::var("STRIPE_SECRET_KEY")
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty()),
            stripe_webhook_secret: env::var("STRIPE_WEBHOOK_SECRET")
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty()),
            static_dir: env::var("STATIC_DIR")
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty()),
            s3_endpoint: opt_env("S3_ENDPOINT"),
            s3_bucket: opt_env("S3_BUCKET"),
            s3_region: opt_env("S3_REGION"),
            s3_access_key,
            s3_secret_key,
            gps_auth_token: opt_env("GPS_AUTH_TOKEN"),
            gps_udp_port: parse_or("UDP_PORT", 8091u16)?,
            webhook_auth_token: opt_env("WEBHOOK_AUTH_TOKEN"),
            allow_insecure_webhooks: flag_env("ALLOW_INSECURE_WEBHOOKS"),
            ai_api_key: opt_env("AI_API_KEY"),
        })
    }

    pub fn socket_addr(&self) -> SocketAddr {
        SocketAddr::from(([0, 0, 0, 0], self.port))
    }

    // Các URL có thể override qua env cho môi trường test/mock. Không thêm
    // field vào `Config` để giữ nguyên các struct literal hiện có; giá trị
    // được đọc tại thời điểm gọi, mặc định vẫn là endpoint production.
    #[allow(dead_code)]
    pub fn app_base_url(&self) -> String {
        app_base_url()
    }

    pub fn osrm_base_url(&self) -> Option<String> {
        osrm_base_url()
    }

    pub fn stripe_api_base(&self) -> String {
        stripe_api_base()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowed_origins_are_trimmed_and_lowercased() {
        let origins =
            parse_allowed_origins(" HTTPS://App.SmartLogi.VN , http://localhost:4200, ,* ");
        assert_eq!(
            origins,
            vec![
                "https://app.smartlogi.vn".to_string(),
                "http://localhost:4200".to_string(),
                "*".to_string(),
            ]
        );
        assert!(parse_allowed_origins(" , ").is_empty());
    }

    #[test]
    fn production_requires_non_empty_concrete_origins() {
        assert!(validate_production_cors("production", &[]).is_err());
        assert!(
            validate_production_cors("production", &["*".to_string()]).is_err(),
            "wildcard bị từ chối"
        );
        assert!(validate_production_cors(
            "production",
            &["https://a.vn".to_string(), "*".to_string()]
        )
        .is_err());
        assert!(
            validate_production_cors("production", &["https://app.smartlogi.vn".to_string()])
                .is_ok()
        );
        assert!(
            validate_production_cors("production", &["http://localhost:4200".to_string()]).is_err()
        );
        assert!(
            validate_production_cors("production", &["https://127.0.0.1:4200".to_string()])
                .is_err()
        );
    }

    #[test]
    fn development_keeps_default_empty_origins() {
        assert!(validate_production_cors("development", &[]).is_ok());
        assert!(validate_production_cors("test", &[]).is_ok());
        assert!(validate_production_s3("development", Some("test"), Some("test")).is_ok());
        assert!(validate_production_base_url("development", None).is_ok());
        assert!(validate_production_db("development", None, None).is_ok());
    }

    #[test]
    fn production_requires_real_base_url() {
        assert!(validate_production_base_url("production", None).is_err());
        assert!(validate_production_base_url("production", Some("")).is_err());
        assert!(validate_production_base_url("production", Some("http://localhost:4200")).is_err());
        assert!(
            validate_production_base_url("production", Some("http://app.smartlogi.vn")).is_err(),
            "production nên dùng https"
        );
        assert!(
            validate_production_base_url("production", Some("https://localhost:4200")).is_err()
        );
        assert!(
            validate_production_base_url("production", Some("https://app.smartlogi.vn")).is_ok()
        );
    }

    #[test]
    fn production_requires_distinct_real_db_passwords() {
        assert!(validate_production_db("production", None, None).is_err());
        assert!(validate_production_db("production", Some("change_me_app"), None).is_err());
        assert!(validate_production_db("production", Some("short"), None).is_err());
        assert!(validate_production_db(
            "production",
            Some("same-strong-password-123"),
            Some("same-strong-password-123")
        )
        .is_err());
        assert!(validate_production_db(
            "production",
            Some("app-strong-password-123"),
            Some("change_me")
        )
        .is_err());
        assert!(validate_production_db(
            "production",
            Some("app-strong-password-123"),
            Some("postgres-strong-password-456")
        )
        .is_ok());
        assert!(
            validate_production_db("production", Some("app-strong-password-123"), None).is_ok()
        );
    }

    #[test]
    fn production_rejects_test_or_missing_s3_credentials() {
        assert!(validate_production_s3("production", Some("test"), Some("test")).is_err());
        assert!(validate_production_s3("production", Some("TEST"), Some("real-secret")).is_err());
        assert!(validate_production_s3("production", None, Some("real-secret")).is_err());
        assert!(validate_production_s3("production", Some("real-key"), None).is_err());
        assert!(
            validate_production_s3("production", Some("real-key"), Some("real-secret")).is_ok()
        );
    }

    #[test]
    fn provider_url_overrides_trim_and_fall_back_to_production_defaults() {
        assert_eq!(
            normalized_env_url(Some("  http://127.0.0.1:9999/  "), DEFAULT_SENDGRID_API_URL),
            "http://127.0.0.1:9999"
        );
        assert_eq!(
            normalized_env_url(Some("   "), DEFAULT_TWILIO_API_BASE),
            DEFAULT_TWILIO_API_BASE
        );
        assert_eq!(
            normalized_env_url(None, DEFAULT_GOOGLE_JWKS_URL),
            DEFAULT_GOOGLE_JWKS_URL
        );
        assert_eq!(DEFAULT_APP_BASE_URL, "http://localhost:4200");
        assert_eq!(
            DEFAULT_SENDGRID_API_URL,
            "https://api.sendgrid.com/v3/mail/send"
        );
        assert_eq!(DEFAULT_TWILIO_API_BASE, "https://api.twilio.com");
        assert_eq!(DEFAULT_FCM_API_URL, "https://fcm.googleapis.com/fcm/send");
        assert_eq!(
            DEFAULT_GOOGLE_JWKS_URL,
            "https://www.googleapis.com/oauth2/v3/certs"
        );
        assert_eq!(DEFAULT_STRIPE_API_BASE, "https://api.stripe.com");
    }
}
