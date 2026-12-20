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

//! Đọc biến môi trường với mặc định, bỏ khoảng trắng và dấu `/` cuối URL.

/// Biến môi trường dạng chuỗi, đã trim; rỗng ⇒ `None`.
pub fn opt(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// Biến môi trường dạng chuỗi với mặc định.
pub fn text(key: &str, default: &str) -> String {
    opt(key).unwrap_or_else(|| default.to_string())
}

/// Base URL (bỏ `/` cuối), mặc định `http://127.0.0.1:8082`.
///
/// Nhận cả `BASE` (script sweep) và `RUST_URL` (script load/soak) như bản cũ.
pub fn base_url(default: &str) -> String {
    let raw = opt("BASE")
        .or_else(|| opt("RUST_URL"))
        .or_else(|| opt("ADMIN_URL"))
        .unwrap_or_else(|| default.to_string());
    raw.trim_end_matches('/').to_string()
}

/// Base URL chỉ từ một biến cụ thể (không fallback), cho script cần URL riêng.
pub fn url_from(key: &str, default: &str) -> String {
    opt(key)
        .unwrap_or_else(|| default.to_string())
        .trim_end_matches('/')
        .to_string()
}

/// Biến môi trường dạng số thực.
pub fn number(key: &str, default: f64) -> f64 {
    opt(key)
        .and_then(|value| value.parse::<f64>().ok())
        .unwrap_or(default)
}

/// Biến môi trường dạng số nguyên không dấu.
pub fn integer(key: &str, default: u64) -> u64 {
    opt(key)
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(default)
}

/// Cờ `=1` / `=true` (không phân biệt hoa thường).
pub fn flag(key: &str) -> bool {
    opt(key)
        .map(|value| value == "1" || value.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

/// Danh sách phân tách bằng dấu phẩy, bỏ phần tử rỗng.
pub fn list(key: &str) -> Vec<String> {
    opt(key)
        .map(|value| {
            value
                .split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default()
}
