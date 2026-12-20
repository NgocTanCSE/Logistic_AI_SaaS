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

//! Gọi `PUT /api/v1/*` cho các route mà `shared::api` chưa có hàm `put`.
//!
//! `shared::api` chỉ expose `get`/`post`/`patch`/`del` (`shared/src/api.rs`),
//! trong khi `PUT /notifications/read` và `PUT /notifications/read-all`
//! (`tenant_notify.rs:52-53`) bắt buộc đúng phương thức `PUT`. Không được sửa
//! `shared/**` trong phạm vi này nên trang thông báo dùng helper nhỏ dưới đây:
//! cùng tiền tố `/api/v1`, cùng header `Authorization`/`x-tenant-slug`/
//! `x-portal` như `shared::api::send`, và cùng cách phân loại lỗi
//! (`ApiError::message()`).

use gloo_net::http::Request;
use serde_json::Value;

use shared::api::{ApiError, BASE};
use shared::auth::{self, Portal};

fn classify(status: u16, body: &str) -> ApiError {
    let parsed: Option<Value> = serde_json::from_str(body).ok();
    let message = parsed
        .as_ref()
        .and_then(|value| value.get("message"))
        .and_then(Value::as_str)
        .map(str::to_string);
    match status {
        401 => ApiError::Unauthorized,
        403 => ApiError::Forbidden,
        404 => ApiError::NotFound(message.unwrap_or_else(|| "Không tìm thấy dữ liệu.".to_string())),
        409 => ApiError::Conflict(
            message.unwrap_or_else(|| "Dữ liệu đã thay đổi, vui lòng tải lại.".to_string()),
        ),
        400..=499 => {
            ApiError::BadRequest(message.unwrap_or_else(|| "Yêu cầu không hợp lệ.".to_string()))
        }
        _ => ApiError::Server(
            message.unwrap_or_else(|| "Lỗi máy chủ. Vui lòng thử lại sau.".to_string()),
        ),
    }
}

/// Gọi `PUT /api/v1{path}` với thân JSON. Chỉ dùng cho hai route đánh dấu đã
/// đọc của `tenant_notify.rs`.
pub async fn put(portal: Portal, path: &str, body: &Value) -> Result<Value, ApiError> {
    let url = format!("{BASE}{path}");
    let session = auth::current(portal);

    let mut request = Request::put(&url).header("Content-Type", "application/json");
    if let Some(portal_name) = portal.portal_header() {
        request = request.header("x-portal", portal_name);
    }
    if let Some(session) = &session {
        if !session.token.is_empty() {
            request = request.header("Authorization", &format!("Bearer {}", session.token));
        }
        if portal.shares_staff_session() && !session.slug.is_empty() {
            request = request.header("x-tenant-slug", &session.slug);
        }
    }

    let request = request
        .json(body)
        .map_err(|error| ApiError::Network(error.to_string()))?;
    let response = request
        .send()
        .await
        .map_err(|error| ApiError::Network(error.to_string()))?;
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|error| ApiError::Network(error.to_string()))?;

    if (200..300).contains(&status) {
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        return serde_json::from_str(&text)
            .map_err(|error| ApiError::Server(format!("Phản hồi không phải JSON: {error}")));
    }

    let error = classify(status, &text);
    if error == ApiError::Unauthorized {
        // Cùng hành vi với `shared::api`: xoá phiên + về trang đăng nhập, trừ
        // khi chính request auth thất bại (không xảy ra ở hai route này).
        if !path.contains("/auth/") {
            auth::clear(portal);
            if let Some(window) = web_sys::window() {
                let _ = window.location().set_href(portal.login_path());
            }
        }
    }
    Err(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_maps_status_like_shared_api() {
        assert_eq!(classify(403, ""), ApiError::Forbidden);
        assert_eq!(classify(401, ""), ApiError::Unauthorized);
        assert_eq!(
            classify(400, r#"{"message":"notificationIds array is required"}"#),
            ApiError::BadRequest("notificationIds array is required".to_string())
        );
        assert_eq!(
            classify(503, r#"{"message":"Kênh EMAIL chưa cấu hình"}"#),
            ApiError::Server("Kênh EMAIL chưa cấu hình".to_string())
        );
    }
}
