//! Transport gửi thông báo thật: email (SendGrid), SMS (Twilio), push (FCM).
//!
//! Trước đây `POST /notifications/send` luôn trả 501 vì chưa có transport. Nay
//! route gọi đúng nhà cung cấp cấu hình trong env; không cấu hình thì trả lỗi
//! 503 kèm lý do thay vì `{ok:true}` giả (người vận hành sẽ tưởng khách đã nhận).
//!
//! `APP_ENV=production` + provider `console` bị chặn trừ khi đặt
//! `ALLOW_CONSOLE_NOTIFICATIONS=true` (theo đúng `ProviderFactory` của Nest).
//! Nhờ vậy không thể deploy production mà thông báo chỉ ghi log.

use serde_json::Value;

use crate::{config::Config, error::ApiError};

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

    let payload = serde_json::json!({
        "personalizations": [{ "to": [{ "email": delivery.to }] }],
        "from": { "email": from },
        "subject": delivery.subject,
        "content": [{ "type": "text/plain", "value": delivery.body }],
    });

    post_json(
        "https://api.sendgrid.com/v3/mail/send",
        client()?
            .post("https://api.sendgrid.com/v3/mail/send")
            .bearer_auth(api_key)
            .json(&payload),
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

    let url = format!("https://api.twilio.com/2010-04-01/Accounts/{sid}/Messages.json");
    let form = [
        ("To", delivery.to.as_str()),
        ("From", from.as_str()),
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

    let payload = serde_json::json!({
        "to": delivery.to,
        "notification": { "title": delivery.subject, "body": delivery.body },
    });

    let url = "https://fcm.googleapis.com/fcm/send";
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
}
