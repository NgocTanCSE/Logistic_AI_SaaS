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
    /// `JWT_SECRET` (`jwtRefreshSecret()` trong shared-types).
    /// Tách khỏi access secret đúng như Nest (`JWT_REFRESH_SECRET`);
    /// T2.1 dùng khi verify refresh token.
    #[allow(dead_code)]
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
    /// `AI_API_KEY` — token service nội bộ dùng cho nhóm route `/ai/v1/*`
    /// (thay `workers/ai-worker`). Thiếu ⇒ chỉ JWT người dùng mới gọi được.
    pub ai_api_key: Option<String>,
}

fn opt_env(key: &str) -> Option<String> {
    env::var(key)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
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

impl Config {
    pub fn from_env() -> Result<Self> {
        let app_env = env::var("APP_ENV").unwrap_or_else(|_| "development".to_string());

        let database_url = env::var("DATABASE_URL")
            .context("DATABASE_URL is required (same value as backend/core-api)")?;

        let jwt_secret = env::var("JWT_SECRET")
            .unwrap_or_else(|_| "dev-only-change-me-smartlogi-secret-please-rotate".to_string());

        if app_env == "production" && jwt_secret.len() < 32 {
            anyhow::bail!("JWT_SECRET must be at least 32 characters in production");
        }

        let jwt_refresh_secret =
            env::var("JWT_REFRESH_SECRET").unwrap_or_else(|_| jwt_secret.clone());

        let allowed_origins = env::var("ALLOWED_ORIGINS")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToString::to_string)
            .collect();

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
            s3_access_key: opt_env("S3_ACCESS_KEY"),
            s3_secret_key: opt_env("S3_SECRET_KEY"),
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
}
