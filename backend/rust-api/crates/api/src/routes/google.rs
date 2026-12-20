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

use crate::{config, error::ApiError};

const JWKS_TTL: Duration = Duration::from_secs(3600);
const JWKS_TIMEOUT: Duration = Duration::from_secs(10);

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
    url: String,
    fetched_at: Instant,
    keys: Vec<Jwk>,
}

fn cache() -> &'static Mutex<Option<CachedJwks>> {
    static CACHE: OnceLock<Mutex<Option<CachedJwks>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

async fn fetch_jwks(url: &str) -> Result<Jwks, ApiError> {
    let client = reqwest::Client::builder()
        .timeout(JWKS_TIMEOUT)
        .build()
        .map_err(|error| ApiError::Internal(format!("không tạo được HTTP client JWKS: {error}")))?;
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|error| ApiError::Internal(format!("không tải được JWKS: {error}")))?;
    if !response.status().is_success() {
        return Err(ApiError::Internal(format!(
            "JWKS trả {}",
            response.status()
        )));
    }
    response
        .json::<Jwks>()
        .await
        .map_err(|error| ApiError::Internal(format!("JWKS không phải JSON: {error}")))
}

/// Lấy khoá theo `kid` từ URL JWKS cụ thể (dùng `GOOGLE_JWKS_URL` hoặc mock
/// localhost trong test). Cache ngắn gắn cả URL để đổi endpoint không dùng
/// nhầm key cũ.
async fn fetch_google_key_from_url(kid: &str, url: &str) -> Result<(String, String), ApiError> {
    // Cache còn hạn thì dùng, tránh gọi Google mỗi lần login.
    {
        let guard = cache()
            .lock()
            .map_err(|_| ApiError::Internal("khoá cache JWKS bị poison".to_string()))?;
        if let Some(cached) = guard.as_ref() {
            if cached.url == url && cached.fetched_at.elapsed() < JWKS_TTL {
                if let Some(key) = cached.keys.iter().find(|key| key.kid == kid) {
                    return Ok((key.n.clone(), key.e.clone()));
                }
            }
        }
    }

    let jwks = fetch_jwks(url).await?;

    let found = jwks
        .keys
        .iter()
        .find(|key| key.kid == kid)
        .map(|key| (key.n.clone(), key.e.clone()));

    if let Ok(mut guard) = cache().lock() {
        *guard = Some(CachedJwks {
            url: url.to_string(),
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
    let jwks_url = config::google_jwks_url();
    verify_against_url(credential, client_id, &jwks_url).await
}

async fn verify_against_url(
    credential: &str,
    client_id: Option<&str>,
    jwks_url: &str,
) -> Result<GoogleIdentity, ApiError> {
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

    let (n, e) = fetch_google_key_from_url(&kid, jwks_url).await?;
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
    use jsonwebtoken::{encode, EncodingKey, Header};
    use serde_json::json;

    const TEST_KID: &str = "test-kid-1";
    const TEST_N: &str = "x4uV0U1nyck-2TFF8X6IMskpEFM8hLvSDTBCb14LxH6odSzd9so-O95m-RJptXL4OyfAebrBd1fNk68COgAVfi8CjcrqonNnvH4wOkgJazSfFGBdvAjSY5y5bceqCxKuIvvoyqwCskoJoRXZPqrYMvf90S0p08zawmrlecY4_nKJeNMlAFlWZ_-qDkc9ZGseOU0s12F_2YusHjHUVcwRL18xYYH6UWVKJqwEZ6n3Yn6AgpwGnzcrOsVV4B9BheFeOO6MSQDpQfsRPzRdgsHub1Uowytk5njBZKxRmrOgnWy0Me6fhGzoiWmxJqU80EaqguttdLec854HIq8Ld_tk1Q";
    const TEST_E: &str = "AQAB";
    const TEST_PRIVATE_PEM: &str = "-----BEGIN PRIVATE KEY-----
MIIEvAIBADANBgkqhkiG9w0BAQEFAASCBKYwggSiAgEAAoIBAQDHi5XRTWfJyT7Z
MUXxfogyySkQUzyEu9INMEJvXgvEfqh1LN32yj473mb5Emm1cvg7J8B5usF3V82T
rwI6ABV+LwKNyuqic2e8fjA6SAlrNJ8UYF28CNJjnLltx6oLEq4i++jKrAKySgmh
Fdk+qtgy9/3RLSnTzNrCauV5xjj+col40yUAWVZn/6oORz1kax45TSzXYX/Zi6we
MdRVzBEvXzFhgfpRZUomrARnqfdifoCCnAafNys6xVXgH0GF4V447oxJAOlB+xE/
NF2Cwe5vVSjDK2TmeMFkrFGas6CdbLQx7p+EbOiJabEmpTzQRqqC6210t5zzngci
rwt3+2TVAgMBAAECggEAAx+6TraJg201IK1WzPsQIstnaywCbImMNkylHZ05TfA1
ru/u4ag05TcMIaYaJY8RN8vdhYpY8Qdc3o0E2eeabolJ3vJoTfbEjvziwGbUTutZ
+jWwAfuZX5nahU906At40m9jK5kZybTDBdSTvBlsnQ+o15d/aiNw4U5PHWLvDXyy
efnsXaMugbSWwKKD2vUX9P7P5P/Qc2CDHcCjwGQm8A/O+7prZ3EFJUffarWOsLGW
4Bv+b3Teu54PLXUmthGbUNvzGMMm37kTXz1HtpBxPYGf+JlFS56FMLjxCpdudVYZ
LouMYo7M63uw0FaQKPC+4aSuTZHcwewrZ7E7ZMcI2QKBgQDoBVbxZsfhUfBcYcg3
SI/NImETcgONdEzXiMfOfwAwRX6X7fczXiblThOVaEP4ZZjBQGNLf4heHujEhYmR
BkbQvdw/pUQ3Bzj2aat6n2HHVbCe25mb7M1DBQ/JqMlPwAzWut6/dibpgtyYCdHC
yUZEUebmB3Bri12N75M+as7xrwKBgQDcKwbYY0mPz+xB5BIdMhN6fIgSdOjQKh7F
DD47egBxk9vY8XIK2i/GlHlR6LL+7NvfxT+U1gAYVwxGnt6BSSFxa0k0An1pJ08O
R6YXUx5UhjbiLR+I4MO+cAvfZBL5V/7sxjmPr6luvIsHI/fH/8oMxNah0As6cYCE
NnFcxLVGuwKBgBrtc7e0jAIUdmbiWlBANaBDGy0ckFj8ZGanUzkd+DGh/x022ve1
N6JpO1CdtzW+5MmY5W0/sd3qjG0yalLQfauAPW2NiqswRWYjwWkL0ldGFKd7KQq1
ouTiU4C9/A8rZNIPAgcKeV2keGGU0ilfHq6TKs8LkfqJRCRS563Yy4e1AoGAUEwo
/PaJN7gfdJCXwqomzH9qqUCWQIV8H2WttMd0Lfg9MEwuyaJ11jkEXkk+Lxd3wY8Q
91ltQ3NL+N2sTP69Ab6dPijCUH2TqaOcAdnAsBcbITZPz/4ZpfT7f4fiG6pqQTSy
faMValu9YOdPUVQK/skzdmSIE9KdiprIkYr0ik0CgYBS8y//grmnn9yvn5/XzjEC
z+8KuBPSwFj75GD3277Rd3703BGKIqsKHfWEJl1uP5Xkr3qv6211LYSwOArdUYHh
jwazkXSYLqBEpb/i0h87D623GU37nepwgmO+zpVfMK3Ibnw2EM3/NJO08DkCEMOs
JVZ5VSwZxBXIRrgcwR6DDQ==
-----END PRIVATE KEY-----";

    fn jwks_json() -> String {
        json!({
            "keys": [{
                "kid": TEST_KID,
                "n": TEST_N,
                "e": TEST_E,
                "kty": "RSA",
                "alg": "RS256",
                "use": "sig",
            }]
        })
        .to_string()
    }

    fn signed_token(kid: &str, audience: &str, email_verified: bool) -> String {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_secs();
        let claims = json!({
            "iss": "https://accounts.google.com",
            "aud": audience,
            "sub": "google-user-1",
            "email": "Lan@Example.VN",
            "email_verified": email_verified,
            "name": "Nguyễn Lan",
            "iat": now,
            "exp": now + 3600,
        });
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some(kid.to_string());
        encode(
            &header,
            &claims,
            &EncodingKey::from_rsa_pem(TEST_PRIVATE_PEM.as_bytes()).expect("test key"),
        )
        .expect("sign test token")
    }

    async fn mock_http_once(
        status_line: &'static str,
        body: &str,
    ) -> (String, tokio::task::JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind localhost");
        let addr = listener.local_addr().expect("local addr");
        let body = body.to_string();
        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut data = vec![0u8; 8192];
            let read = socket.read(&mut data).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&data[..read]).into_owned();
            let response = format!(
                "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
            let _ = socket.shutdown().await;
            request
        });
        (format!("http://{addr}/certs"), handle)
    }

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

    #[tokio::test]
    async fn valid_token_is_verified_against_mock_jwks() {
        let (url, handle) = mock_http_once("200 OK", &jwks_json()).await;
        let token = signed_token(TEST_KID, "client-123", true);

        let identity = verify_against_url(&token, Some("client-123"), &url)
            .await
            .expect("token hợp lệ");
        assert_eq!(identity.email, "lan@example.vn");
        assert_eq!(identity.full_name, "Nguyễn Lan");

        let request = handle.await.expect("mock server");
        assert!(request.starts_with("GET /certs "));
    }

    #[tokio::test]
    async fn wrong_audience_and_unverified_email_are_rejected() {
        let (url, handle) = mock_http_once("200 OK", &jwks_json()).await;
        let wrong_audience = signed_token(TEST_KID, "another-client", true);
        let error = verify_against_url(&wrong_audience, Some("client-123"), &url)
            .await
            .expect_err("sai aud phải lỗi");
        assert!(matches!(error, ApiError::Unauthorized));
        let _ = handle.await;

        let (url, handle) = mock_http_once("200 OK", &jwks_json()).await;
        let unverified = signed_token(TEST_KID, "client-123", false);
        let error = verify_against_url(&unverified, Some("client-123"), &url)
            .await
            .expect_err("email chưa xác minh phải lỗi");
        assert!(matches!(error, ApiError::Unauthorized));
        let _ = handle.await;
    }

    #[tokio::test]
    async fn jwks_http_error_and_malformed_json_are_internal_errors() {
        let (url, handle) = mock_http_once("500 Internal Server Error", "oops").await;
        let error = fetch_google_key_from_url(TEST_KID, &url)
            .await
            .expect_err("HTTP 500 phải lỗi");
        assert!(
            matches!(error, ApiError::Internal(ref message) if message.contains("JWKS trả 500"))
        );
        let _ = handle.await;

        let (url, handle) = mock_http_once("200 OK", "not-json").await;
        let error = fetch_google_key_from_url(TEST_KID, &url)
            .await
            .expect_err("JSON hỏng phải lỗi");
        assert!(
            matches!(error, ApiError::Internal(ref message) if message.contains("không phải JSON"))
        );
        let _ = handle.await;
    }

    #[tokio::test]
    async fn jwks_missing_kid_is_reported() {
        let (url, handle) = mock_http_once("200 OK", &jwks_json()).await;
        let error = fetch_google_key_from_url("other-kid", &url)
            .await
            .expect_err("thiếu kid phải lỗi");
        assert!(matches!(error, ApiError::Internal(ref message) if message.contains("kid")));
        let _ = handle.await;
    }
}
