//! Xác thực Google ID token.
//!
//! Nest dùng `google-auth-library` (tải JWKS, kiểm chữ ký RS256, `aud`, `iss`,
//! `exp`, `email_verified`). Ở đây làm đúng các bước đó bằng `jsonwebtoken` +
//! `reqwest`:
//! 1. đọc header để lấy `kid`;
//! 2. tải JWKS `https://www.googleapis.com/oauth2/v3/certs` (cache 1 giờ);
//! 3. tìm key theo `kid`, dựng `DecodingKey::from_rsa_components(n, e)`;
//! 4. verify RS256 + `aud` = GOOGLE_CLIENT_ID + `iss` thuộc Google;
//! 5. bắt buộc `email` và `email_verified != false`.
//!
//! Không cache JWKS quá lâu: Google xoay khoá, cache cứng sẽ làm login hỏng
//! trong im lặng. Có cache ngắn để không gọi mạng mỗi request.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use jsonwebtoken::{decode, decode_header, Algorithm, DecodingKey, Validation};
use serde::Deserialize;
use serde_json::Value;

use crate::error::ApiError;

const JWKS_URL: &str = "https://www.googleapis.com/oauth2/v3/certs";
const JWKS_TTL: Duration = Duration::from_secs(3600);

#[derive(Debug, Deserialize)]
struct Jwk {
    kid: String,
    n: String,
    e: String,
}

#[derive(Debug, Deserialize)]
struct Jwks {
    keys: Vec<Jwk>,
}

struct CachedJwks {
    fetched_at: Instant,
    keys: Vec<Jwk>,
}

fn cache() -> &'static Mutex<Option<CachedJwks>> {
    static CACHE: OnceLock<Mutex<Option<CachedJwks>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

async fn fetch_google_key(kid: &str) -> Result<(String, String), ApiError> {
    // Cache còn hạn thì dùng, tránh gọi Google mỗi lần login.
    {
        let guard = cache()
            .lock()
            .map_err(|_| ApiError::Internal("khoá cache JWKS bị poison".to_string()))?;
        if let Some(cached) = guard.as_ref() {
            if cached.fetched_at.elapsed() < JWKS_TTL {
                if let Some(key) = cached.keys.iter().find(|key| key.kid == kid) {
                    return Ok((key.n.clone(), key.e.clone()));
                }
            }
        }
    }

    let response = reqwest::get(JWKS_URL)
        .await
        .map_err(|error| ApiError::Internal(format!("không tải được JWKS: {error}")))?;
    if !response.status().is_success() {
        return Err(ApiError::Internal(format!(
            "JWKS trả {}",
            response.status()
        )));
    }

    let jwks: Jwks = response
        .json()
        .await
        .map_err(|error| ApiError::Internal(format!("JWKS không phải JSON: {error}")))?;

    let found = jwks
        .keys
        .iter()
        .find(|key| key.kid == kid)
        .map(|key| (key.n.clone(), key.e.clone()));

    if let Ok(mut guard) = cache().lock() {
        *guard = Some(CachedJwks {
            fetched_at: Instant::now(),
            keys: jwks.keys,
        });
    }

    found.ok_or_else(|| ApiError::Internal("JWKS không có kid yêu cầu".to_string()))
}

/// Thông tin tối thiểu cần cho đăng nhập.
#[derive(Debug)]
pub struct GoogleIdentity {
    pub email: String,
    pub full_name: String,
}

/// `client_id` lấy từ `GOOGLE_CLIENT_ID`; thiếu cấu hình ⇒ 401 có lý do rõ,
/// đúng như Nest (`Google login is not configured`).
pub async fn verify(credential: &str, client_id: Option<&str>) -> Result<GoogleIdentity, ApiError> {
    let client_id = client_id
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            ApiError::BadRequest("Google login chưa cấu hình (thiếu GOOGLE_CLIENT_ID).".to_string())
        })?;
    if credential.trim().is_empty() {
        return Err(ApiError::BadRequest("Thiếu Google credential.".to_string()));
    }

    let header = decode_header(credential).map_err(|_| ApiError::Unauthorized)?;
    if header.alg != Algorithm::RS256 {
        return Err(ApiError::Unauthorized);
    }
    let kid = header.kid.ok_or(ApiError::Unauthorized)?;

    let (n, e) = fetch_google_key(&kid).await?;
    let key = DecodingKey::from_rsa_components(&n, &e)
        .map_err(|_| ApiError::Internal("JWKS có modulus/exponent hỏng".to_string()))?;

    let mut validation = Validation::new(Algorithm::RS256);
    validation.set_audience(&[client_id]);
    validation.set_issuer(&["accounts.google.com", "https://accounts.google.com"]);
    validation.validate_exp = true;

    let token = decode::<Value>(credential, &key, &validation).map_err(|error| {
        tracing::warn!(error = %error, "Google token rejected");
        ApiError::Unauthorized
    })?;

    let claims = token.claims;
    let email = claims
        .get("email")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or(ApiError::Unauthorized)?
        .to_lowercase();

    // `email_verified` phải khác false; thiếu trường này Google vẫn có thể trả,
    // và Nest cũng chấp nhận trường hợp thiếu.
    if claims.get("email_verified").and_then(Value::as_bool) == Some(false) {
        return Err(ApiError::Unauthorized);
    }

    let full_name = claims
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    Ok(GoogleIdentity { email, full_name })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn missing_client_id_is_a_clear_error() {
        let error = verify("token", None).await.expect_err("phải lỗi");
        assert!(
            matches!(error, ApiError::BadRequest(ref message) if message.contains("GOOGLE_CLIENT_ID"))
        );
    }

    #[tokio::test]
    async fn empty_credential_is_rejected_before_network() {
        let error = verify("   ", Some("client")).await.expect_err("phải lỗi");
        assert!(matches!(error, ApiError::BadRequest(_)));
    }

    #[tokio::test]
    async fn malformed_token_is_unauthorized() {
        let error = verify("not-a-jwt", Some("client"))
            .await
            .expect_err("phải lỗi");
        assert!(matches!(error, ApiError::Unauthorized));
    }
}
