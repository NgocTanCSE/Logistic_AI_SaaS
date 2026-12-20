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

//! Client HTTP tối giản dùng `reqwest`.
//!
//! Ba script gọi API với ba kiểu đọc kết quả khác nhau: lấy JSON, lấy text để
//! báo lỗi, và đo thời gian. Giữ nguyên ngữ nghĩa của bản JS: luôn đọc hết
//! body (bỏ đọc thì phép đo tải không tính chi phí serialize).

use std::time::Duration;

use serde_json::Value;

/// Kết quả một lần gọi: mã trạng thái + body đã parse (hoặc text nếu không phải JSON).
pub struct Reply {
    pub status: u16,
    pub body: Value,
}

/// Client dùng lại connection pool; timeout rộng để không cắt nhầm request chậm.
pub fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .expect("dựng HTTP client")
}

/// Ghép header chung: JSON + bearer nếu có token.
pub fn headers(token: Option<&str>) -> reqwest::header::HeaderMap {
    use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, CONTENT_TYPE};

    let mut map = HeaderMap::new();
    map.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    if let Some(token) = token {
        if let Ok(value) = HeaderValue::from_str(&format!("Bearer {token}")) {
            map.insert(AUTHORIZATION, value);
        }
    }
    map
}

/// Gửi request và đọc body thành JSON; body không phải JSON giữ dạng chuỗi.
pub async fn send(
    client: &reqwest::Client,
    method: reqwest::Method,
    url: &str,
    token: Option<&str>,
    extra: &[(&str, &str)],
    body: Option<Value>,
) -> anyhow::Result<Reply> {
    let mut request = client.request(method, url).headers(headers(token));
    for (name, value) in extra {
        if let (Ok(name), Ok(value)) = (
            reqwest::header::HeaderName::from_bytes(name.as_bytes()),
            reqwest::header::HeaderValue::from_str(value),
        ) {
            request = request.header(name, value);
        }
    }
    if let Some(payload) = body {
        request = request.body(serde_json::to_vec(&payload)?);
    }

    let response = request.send().await?;
    let status = response.status().as_u16();
    let text = response.text().await?;
    let body = if text.is_empty() {
        Value::Null
    } else {
        serde_json::from_str(&text).unwrap_or(Value::String(text))
    };
    Ok(Reply { status, body })
}

/// Đọc một field dạng chuỗi trong body, chấp nhận cả gốc lẫn trong `data`.
pub fn field<'a>(body: &'a Value, key: &str) -> Option<&'a str> {
    body.get(key).and_then(Value::as_str).or_else(|| {
        body.get("data")
            .and_then(|data| data.get(key))
            .and_then(Value::as_str)
    })
}

/// Mảng `data` của envelope danh sách; trả mảng rỗng nếu không phải.
pub fn rows(body: &Value) -> &[Value] {
    body.get("data")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// Rút gọn body thành một dòng để in lỗi.
pub fn brief(body: &Value, limit: usize) -> String {
    let raw = body.to_string();
    raw.chars().take(limit).collect()
}
