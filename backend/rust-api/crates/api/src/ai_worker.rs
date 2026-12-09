//! Gọi endpoint AI bên ngoài (Cloudflare Worker / OpenAI) từ rust-api.
//!
//! Worker phục vụ `/ai/v1/feedback`, `/ai/v1/predict/*`, `/ai/v1/chat`,
//! `/routing/solve`, và xác thực bằng `AI_WORKER_TOKEN` (Bearer). Trước đây
//! `create_ai_feedback` chỉ ghi DB rồi trả `warning` — nghĩa là phản hồi của
//! con người không bao giờ tới mô hình. Nay gọi thật.
//!
//! Không cấu hình `AI_WORKER_URL` ⇒ bỏ qua và báo rõ là chưa đồng bộ, **không**
//! giả vờ đã gửi. Worker lỗi cũng vậy: phản hồi vẫn được lưu nhưng trả
//! `workerSynced: false` kèm lý do để người vận hành biết.

use serde_json::{json, Value};

use crate::config::Config;

/// Kết quả đồng bộ sang Worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sync {
    pub synced: bool,
    pub detail: String,
}

impl Sync {
    fn skipped(detail: impl Into<String>) -> Self {
        Self {
            synced: false,
            detail: detail.into(),
        }
    }

    fn ok() -> Self {
        Self {
            synced: true,
            detail: String::new(),
        }
    }
}

fn worker_url() -> Option<String> {
    std::env::var("AI_WORKER_URL")
        .ok()
        .map(|value| value.trim().trim_end_matches('/').to_string())
        .filter(|value| !value.is_empty())
}

fn token() -> Option<String> {
    std::env::var("AI_WORKER_TOKEN")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// Body gửi sang `/ai/v1/feedback`. Dựng từ bản ghi đã lưu để hai bên cùng một
/// nội dung, không gửi bản khác với bản trong DB.
pub fn feedback_payload(row: &Value) -> Value {
    json!({
        "modelId": row.get("modelId"),
        "resourceType": row.get("resourceType"),
        "resourceId": row.get("resourceId"),
        "aiPrediction": row.get("aiPrediction"),
        "humanCorrected": row.get("humanCorrected"),
        "confidence": row.get("confidence"),
    })
}

/// Đẩy một phản hồi sang Worker. Không có URL ⇒ `skipped`.
pub async fn push_feedback(_config: &Config, payload: &Value) -> Sync {
    let Some(base) = worker_url() else {
        return Sync::skipped("Chưa cấu hình AI_WORKER_URL; phản hồi chỉ lưu trong DB.");
    };
    let Some(token) = token() else {
        return Sync::skipped("Thiếu AI_WORKER_TOKEN; phản hồi chỉ lưu trong DB.");
    };

    let url = format!("{base}/ai/v1/feedback");
    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
    {
        Ok(client) => client,
        Err(error) => return Sync::skipped(format!("Không tạo được HTTP client: {error}")),
    };

    let response = match client
        .post(&url)
        .bearer_auth(token)
        .json(payload)
        .send()
        .await
    {
        Ok(response) => response,
        Err(error) => return Sync::skipped(format!("Không gọi được AI Worker: {error}")),
    };

    if response.status().is_success() {
        return Sync::ok();
    }

    let status = response.status();
    let detail: String = response
        .text()
        .await
        .unwrap_or_default()
        .chars()
        .take(200)
        .collect();
    Sync::skipped(format!("AI Worker trả {status}: {detail}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_copies_the_stored_row() {
        let row = json!({
            "modelId": "demand-v1",
            "resourceType": "order",
            "resourceId": "o-1",
            "aiPrediction": "120",
            "humanCorrected": "135",
            "confidence": 0.8,
        });
        let payload = feedback_payload(&row);
        assert_eq!(payload["modelId"], "demand-v1");
        assert_eq!(payload["humanCorrected"], "135");
        assert_eq!(payload["confidence"], 0.8);
    }
}
