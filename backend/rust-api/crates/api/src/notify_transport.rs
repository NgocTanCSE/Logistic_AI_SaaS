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

//! Transport gửi thông báo thật: email (SendGrid), SMS (Twilio), push (FCM).
//!
//! `POST /notifications/send` gọi đúng nhà cung cấp cấu hình trong env; không
//! cấu hình thì trả lỗi 503 kèm lý do thay vì `{ok:true}` giả (người vận hành
//! sẽ tưởng khách đã nhận).
//!
//! `APP_ENV=production` + provider `console` bị chặn trừ khi đặt
//! `ALLOW_CONSOLE_NOTIFICATIONS=true` (theo đúng `ProviderFactory` của Nest).
//! Nhờ vậy không thể deploy production mà thông báo chỉ ghi log.

use serde_json::Value;

use crate::{
    config::{self, Config},
    error::ApiError,
};

/// Một thông báo cần gửi đi.
#[derive(Debug, Clone)]
pub struct Delivery {
    pub kind: Kind,
    pub to: String,
    pub subject: String,
    pub body: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Email,
    Sms,
    Push,
}

impl Kind {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "EMAIL" => Some(Self::Email),
            "SMS" => Some(Self::Sms),
            "PUSH" => Some(Self::Push),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Email => "EMAIL",
            Self::Sms => "SMS",
            Self::Push => "PUSH",
        }
    }
}

/// Provider đang cấu hình cho từng kênh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Console,
    Sendgrid,
    Twilio,
    Fcm,
}

impl Provider {
    fn parse(raw: Option<&str>) -> Self {
        match raw
            .unwrap_or("console")
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "sendgrid" => Self::Sendgrid,
            "twilio" => Self::Twilio,
            "fcm" => Self::Fcm,
            _ => Self::Console,
        }
    }
}

fn env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// Gửi một thông báo. Trả `Ok(())` khi nhà cung cấp đã nhận (2xx hoặc console).
///
/// Mọi lỗi mạng/HTTP đều thành `ApiError` để caller báo đúng là **chưa gửi được**,
/// không nuốt lỗi thành công.
pub async fn deliver(config: &Config, delivery: &Delivery) -> Result<(), ApiError> {
    let provider = match delivery.kind {
        Kind::Email => Provider::parse(env("EMAIL_PROVIDER").as_deref()),
        Kind::Sms => Provider::parse(env("SMS_PROVIDER").as_deref()),
        Kind::Push => Provider::parse(env("PUSH_PROVIDER").as_deref()),
    };

    if provider == Provider::Console {
        let allow_console = env("ALLOW_CONSOLE_NOTIFICATIONS")
            .map(|value| value.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        if config.app_env == "production" && !allow_console {
            return Err(ApiError::Unavailable(format!(
                "Kênh {} đang dùng provider console ở production; đặt provider thật \
                 (EMAIL_PROVIDER=sendgrid, SMS_PROVIDER=twilio, PUSH_PROVIDER=fcm) \
                 hoặc ALLOW_CONSOLE_NOTIFICATIONS=true nếu chấp nhận không gửi thật.",
                delivery.kind.as_str()
            )));
        }
        tracing::info!(
            kind = delivery.kind.as_str(),
            to = %delivery.to,
            subject = %delivery.subject,
            "notification ghi log (provider console)"
        );
        return Ok(());
    }

    match provider {
        Provider::Sendgrid => send_sendgrid(delivery).await,
        Provider::Twilio => send_twilio(delivery).await,
        Provider::Fcm => send_fcm(delivery).await,
        Provider::Console => Ok(()),
    }
}

fn client() -> Result<reqwest::Client, ApiError> {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|error| ApiError::Internal(format!("không tạo được HTTP client: {error}")))
}

/// Payload SendGrid v3 — tách thuần để test không cần mạng.
fn sendgrid_payload(delivery: &Delivery, from: &str) -> Value {
    serde_json::json!({
        "personalizations": [{ "to": [{ "email": delivery.to }] }],
        "from": { "email": from },
        "subject": delivery.subject,
        "content": [{ "type": "text/plain", "value": delivery.body }],
    })
}

/// SendGrid v3: `POST /v3/mail/send`, Bearer `SENDGRID_API_KEY`.
async fn send_sendgrid(delivery: &Delivery) -> Result<(), ApiError> {
    let api_key = env("SENDGRID_API_KEY").ok_or_else(|| {
        ApiError::Unavailable("EMAIL_PROVIDER=sendgrid nhưng thiếu SENDGRID_API_KEY.".to_string())
    })?;
    let from = env("EMAIL_FROM").ok_or_else(|| {
        ApiError::Unavailable("EMAIL_PROVIDER=sendgrid nhưng thiếu EMAIL_FROM.".to_string())
    })?;
    if !delivery.to.contains('@') {
        return Err(ApiError::BadRequest(format!(
            "Email người nhận không hợp lệ: {}",
            delivery.to
        )));
    }
    let url = config::sendgrid_api_url();
    post_sendgrid(&url, &api_key, &from, delivery).await
}

async fn post_sendgrid(
    url: &str,
    api_key: &str,
    from: &str,
    delivery: &Delivery,
) -> Result<(), ApiError> {
    let payload = sendgrid_payload(delivery, from);
    post_json(
        url,
        client()?.post(url).bearer_auth(api_key).json(&payload),
        "SendGrid",
    )
    .await
}

/// Twilio: `POST /2010-04-01/Accounts/{sid}/Messages.json`, Basic auth.
async fn send_twilio(delivery: &Delivery) -> Result<(), ApiError> {
    let sid = env("TWILIO_ACCOUNT_SID").ok_or_else(|| {
        ApiError::Unavailable("SMS_PROVIDER=twilio nhưng thiếu TWILIO_ACCOUNT_SID.".to_string())
    })?;
    let token = env("TWILIO_AUTH_TOKEN").ok_or_else(|| {
        ApiError::Unavailable("SMS_PROVIDER=twilio nhưng thiếu TWILIO_AUTH_TOKEN.".to_string())
    })?;
    let from = env("TWILIO_FROM_PHONE").ok_or_else(|| {
        ApiError::Unavailable("SMS_PROVIDER=twilio nhưng thiếu TWILIO_FROM_PHONE.".to_string())
    })?;
    if delivery.to.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "Số điện thoại người nhận đang trống.".to_string(),
        ));
    }
    let base = config::twilio_api_base();
    post_twilio(&base, &sid, &token, &from, delivery).await
}

async fn post_twilio(
    base_url: &str,
    sid: &str,
    token: &str,
    from: &str,
    delivery: &Delivery,
) -> Result<(), ApiError> {
    let url = format!(
        "{}/2010-04-01/Accounts/{sid}/Messages.json",
        base_url.trim_end_matches('/')
    );
    let form = [
        ("To", delivery.to.as_str()),
        ("From", from),
        ("Body", delivery.body.as_str()),
    ];

    post_json(
        &url,
        client()?
            .post(&url)
            .basic_auth(sid, Some(token))
            .form(&form),
        "Twilio",
    )
    .await
}

/// Payload FCM legacy HTTP — tách thuần để test không cần mạng.
fn fcm_payload(delivery: &Delivery) -> Value {
    serde_json::json!({
        "to": delivery.to,
        "notification": { "title": delivery.subject, "body": delivery.body },
    })
}

/// FCM legacy HTTP: `POST /fcm/send`, key `FCM_SERVER_KEY`.
async fn send_fcm(delivery: &Delivery) -> Result<(), ApiError> {
    let key = env("FCM_SERVER_KEY").ok_or_else(|| {
        ApiError::Unavailable("PUSH_PROVIDER=fcm nhưng thiếu FCM_SERVER_KEY.".to_string())
    })?;
    if delivery.to.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "Push cần device token của người nhận.".to_string(),
        ));
    }
    let url = config::fcm_api_url();
    post_fcm(&url, &key, delivery).await
}

async fn post_fcm(url: &str, key: &str, delivery: &Delivery) -> Result<(), ApiError> {
    let payload = fcm_payload(delivery);
    post_json(
        url,
        client()?
            .post(url)
            .header("Authorization", format!("key {key}"))
            .json(&payload),
        "FCM",
    )
    .await
}

/// Gửi request đã dựng sẵn; chỉ `2xx` mới là thành công.
async fn post_json(
    url: &str,
    request: reqwest::RequestBuilder,
    provider: &str,
) -> Result<(), ApiError> {
    let response = request
        .send()
        .await
        .map_err(|error| ApiError::Unavailable(format!("{provider} không gọi được: {error}")))?;

    if response.status().is_success() {
        return Ok(());
    }

    let status = response.status();
    let detail = response.text().await.unwrap_or_default();
    let detail: String = detail.chars().take(300).collect();
    Err(ApiError::Unavailable(format!(
        "{provider} trả {status} cho {url}: {detail}"
    )))
}

/// Dựng `Delivery` từ body của `POST /notifications/send`.
///
/// Body dùng tên trường như Nest: `{ type, to, subject, body }`; chấp nhận
/// `recipient`/`message` làm bí danh vì một số client cũ gửi vậy.
pub fn from_body(body: &Value) -> Result<Delivery, ApiError> {
    let kind_raw = body.get("type").and_then(Value::as_str).unwrap_or_default();
    let kind = Kind::parse(kind_raw).ok_or_else(|| {
        ApiError::BadRequest("Loại thông báo phải là EMAIL, SMS hoặc PUSH.".to_string())
    })?;

    let read = |keys: &[&str]| -> String {
        for key in keys {
            if let Some(value) = body.get(*key).and_then(Value::as_str) {
                let value = value.trim();
                if !value.is_empty() {
                    return value.to_string();
                }
            }
        }
        String::new()
    };

    let to = read(&["to", "recipient", "email", "phone", "deviceToken"]);
    if to.is_empty() {
        return Err(ApiError::BadRequest("Thiếu người nhận (`to`).".to_string()));
    }

    let message = read(&["body", "message", "content"]);
    if message.is_empty() {
        return Err(ApiError::BadRequest("Thiếu nội dung (`body`).".to_string()));
    }

    let subject = read(&["subject", "title"]);
    let subject = if subject.is_empty() {
        format!("SmartLogi {}", kind.as_str())
    } else {
        subject
    };

    Ok(Delivery {
        kind,
        to,
        subject,
        body: message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_all_three_kinds() {
        assert_eq!(Kind::parse("email"), Some(Kind::Email));
        assert_eq!(Kind::parse("SMS"), Some(Kind::Sms));
        assert_eq!(Kind::parse(" Push "), Some(Kind::Push));
        assert_eq!(Kind::parse("WEBHOOK"), None);
        assert_eq!(Kind::parse(""), None);
    }

    #[test]
    fn body_requires_recipient_and_content() {
        let error = from_body(&json!({ "type": "EMAIL", "to": "a@b.vn" })).unwrap_err();
        assert!(matches!(error, ApiError::BadRequest(_)));

        let error = from_body(&json!({ "type": "EMAIL", "body": "hi" })).unwrap_err();
        assert!(matches!(error, ApiError::BadRequest(_)));

        let error = from_body(&json!({ "type": "WEBHOOK", "to": "x", "body": "y" })).unwrap_err();
        assert!(matches!(error, ApiError::BadRequest(_)));
    }

    #[test]
    fn body_accepts_aliases_and_defaults_subject() {
        let delivery =
            from_body(&json!({ "type": "SMS", "recipient": "0901", "message": "Đơn đã giao" }))
                .expect("hợp lệ");
        assert_eq!(delivery.to, "0901");
        assert_eq!(delivery.body, "Đơn đã giao");
        assert_eq!(delivery.subject, "SmartLogi SMS");
    }

    #[test]
    fn provider_defaults_to_console() {
        assert_eq!(Provider::parse(None), Provider::Console);
        assert_eq!(Provider::parse(Some("unknown")), Provider::Console);
        assert_eq!(Provider::parse(Some("SendGrid")), Provider::Sendgrid);
    }

    fn sample_delivery(kind: Kind, to: &str) -> Delivery {
        Delivery {
            kind,
            to: to.to_string(),
            subject: "Thông báo đơn".to_string(),
            body: "Đơn hàng đã được tiếp nhận.".to_string(),
        }
    }

    /// HTTP server nhỏ trên localhost: nhận đúng một request rồi trả response
    /// cố định; tránh gọi mạng thật trong unit test.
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
            let mut data = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let read = socket.read(&mut buf).await.expect("read request");
                if read == 0 {
                    break;
                }
                data.extend_from_slice(&buf[..read]);
                if let Some(pos) = data.windows(4).position(|window| window == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&data[..pos]);
                    let content_length = head
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            if name.trim().eq_ignore_ascii_case("content-length") {
                                value.trim().parse::<usize>().ok()
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    if data.len() >= pos + 4 + content_length {
                        break;
                    }
                }
            }
            let response = format!(
                "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket
                .write_all(response.as_bytes())
                .await
                .expect("write response");
            let _ = socket.shutdown().await;
            String::from_utf8_lossy(&data).into_owned()
        });
        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn sendgrid_request_uses_bearer_and_expected_payload() {
        let (base, handle) = mock_http_once("202 Accepted", "").await;
        let url = format!("{base}/v3/mail/send");
        let delivery = sample_delivery(Kind::Email, "ops@example.vn");

        post_sendgrid(&url, "SG.test-key", "no-reply@smartlogi.vn", &delivery)
            .await
            .expect("SendGrid 202 là thành công");

        let request = handle.await.expect("mock server");
        assert!(request.starts_with("POST /v3/mail/send "));
        let lower = request.to_ascii_lowercase();
        assert!(lower.contains("authorization: bearer sg.test-key"));
        assert!(lower.contains("content-type: application/json"));

        let (_, body) = request.split_once("\r\n\r\n").expect("body");
        let payload: Value = serde_json::from_str(body).expect("payload json");
        assert_eq!(
            payload["personalizations"][0]["to"][0]["email"],
            "ops@example.vn"
        );
        assert_eq!(payload["from"]["email"], "no-reply@smartlogi.vn");
        assert_eq!(payload["subject"], "Thông báo đơn");
        assert_eq!(
            payload["content"][0]["value"],
            "Đơn hàng đã được tiếp nhận."
        );

        // Dựng payload thuần cũng ổn định, không phụ thuộc HTTP.
        assert_eq!(
            sendgrid_payload(&delivery, "a@b.vn")["from"]["email"],
            "a@b.vn"
        );
    }

    #[tokio::test]
    async fn twilio_request_uses_basic_auth_and_form_fields() {
        let (base, handle) = mock_http_once("201 Created", "{}").await;
        let delivery = sample_delivery(Kind::Sms, "+84901234567");

        post_twilio(&base, "AC123", "tok-secret", "+15550001", &delivery)
            .await
            .expect("Twilio 201 là thành công");

        let request = handle.await.expect("mock server");
        assert!(request.starts_with("POST /2010-04-01/Accounts/AC123/Messages.json "));
        let lower = request.to_ascii_lowercase();
        assert!(lower.contains("authorization: basic "));
        assert!(
            !request.contains("tok-secret"),
            "token Basic auth không được gửi dạng plaintext"
        );
        let (_, body) = request.split_once("\r\n\r\n").expect("body");
        assert!(body.contains("To=%2B84901234567"));
        assert!(body.contains("From=%2B15550001"));
        assert!(body.contains("Body="));
    }

    #[tokio::test]
    async fn fcm_request_uses_legacy_key_header_and_notification_payload() {
        let (base, handle) = mock_http_once("200 OK", "{\"success\":1}").await;
        let url = format!("{base}/fcm/send");
        let delivery = sample_delivery(Kind::Push, "device-token-1");

        post_fcm(&url, "fcm-server-secret", &delivery)
            .await
            .expect("FCM 200 là thành công");

        let request = handle.await.expect("mock server");
        assert!(request.starts_with("POST /fcm/send "));
        let lower = request.to_ascii_lowercase();
        assert!(lower.contains("authorization: key fcm-server-secret"));
        let (_, body) = request.split_once("\r\n\r\n").expect("body");
        let payload: Value = serde_json::from_str(body).expect("payload json");
        assert_eq!(payload["to"], "device-token-1");
        assert_eq!(payload["notification"]["title"], "Thông báo đơn");
        assert_eq!(fcm_payload(&delivery)["to"], "device-token-1");
    }

    #[tokio::test]
    async fn provider_http_error_is_unavailable_and_never_exposes_secret() {
        let (base, handle) = mock_http_once("502 Bad Gateway", "upstream down").await;
        let url = format!("{base}/v3/mail/send");
        let delivery = sample_delivery(Kind::Email, "ops@example.vn");

        let error = post_sendgrid(&url, "SG.super-secret", "from@example.vn", &delivery)
            .await
            .expect_err("502 phải lỗi");
        let message = error.to_string();
        assert!(matches!(error, ApiError::Unavailable(_)));
        assert!(message.contains("SendGrid trả 502"));
        assert!(message.contains("upstream down"));
        assert!(!message.contains("SG.super-secret"));
        let _ = handle.await;
    }

    #[tokio::test]
    async fn provider_error_body_is_truncated() {
        let (base, handle) = mock_http_once("500 Internal Server Error", &"x".repeat(500)).await;
        let delivery = sample_delivery(Kind::Push, "token");
        let url = format!("{base}/fcm/send");
        let error = post_fcm(&url, "secret-key", &delivery)
            .await
            .expect_err("500 phải lỗi");
        let message = error.to_string();
        assert!(message.contains("FCM trả 500"));
        assert!(
            message.chars().count() < 400,
            "body lỗi phải bị cắt ngắn: {} ký tự",
            message.chars().count()
        );
        let _ = handle.await;
    }

    #[tokio::test]
    async fn network_error_is_mapped_to_unavailable() {
        // Cổng chưa bind (cổng 1) ⇒ connection refused ngay, không gọi mạng ngoài.
        let delivery = sample_delivery(Kind::Email, "ops@example.vn");
        let error = post_sendgrid(
            "http://127.0.0.1:1/v3/mail/send",
            "SG.secret",
            "from@example.vn",
            &delivery,
        )
        .await
        .expect_err("mất kết nối phải lỗi");
        assert!(matches!(error, ApiError::Unavailable(_)));
        assert!(!error.to_string().contains("SG.secret"));
    }
}
