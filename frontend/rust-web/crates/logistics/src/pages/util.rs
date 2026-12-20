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

//! Tiện ích dùng chung nội bộ crate điều phối: đọc JSON của backend, đổi thời
//! gian local của ô `datetime-local` sang RFC3339 và dựng danh sách lựa chọn.

use serde_json::Value;

use shared::api;
use shared::auth::Portal;

/// Danh sách bản ghi từ envelope `{ data: [...] }` hoặc mảng trần.
pub(crate) fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| value.as_array().cloned())
        .unwrap_or_default()
}

/// Chuỗi của giá trị JSON; số được đổi thành chuỗi, thiếu thì rỗng.
fn value_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        _ => String::new(),
    }
}

/// Chuỗi của khoá `key`; số được đổi thành chuỗi, thiếu thì rỗng.
pub(crate) fn text_of(row: &Value, key: &str) -> String {
    value_text(row.get(key))
}

/// Chuỗi lồng theo đường dẫn `a.b.c`; thiếu mắt nào thì rỗng.
pub(crate) fn nested_text(row: &Value, path: &str) -> String {
    let mut current = row;
    for segment in path.split('.') {
        match current.get(segment) {
            Some(next) => current = next,
            None => return String::new(),
        }
    }
    value_text(Some(current))
}

/// Giá trị hiển thị thay cho ô trống.
pub(crate) fn or_dash(raw: String) -> String {
    if raw.trim().is_empty() {
        "—".to_string()
    } else {
        raw
    }
}

/// Giá trị ô nhập cho số (bỏ phần thập phân `.0` thừa).
pub(crate) fn number_input(row: &Value, key: &str) -> String {
    match row.get(key).and_then(Value::as_f64) {
        Some(value) if value.is_finite() => format!("{}", value.round() as i64),
        _ => String::new(),
    }
}

/// Chuyển giá trị ô `<input type="datetime-local">` (`YYYY-MM-DDTHH:MM`
/// hoặc kèm giây) sang chuỗi RFC3339 mà `chrono::DateTime::parse_from_rfc3339`
/// của backend nhận. Ô HTML không có múi giờ nên gửi giờ địa phương như UTC (`Z`).
pub(crate) fn local_input_to_rfc3339(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.len() < 16 {
        return None;
    }
    let date = trimmed.get(0..10)?;
    let hour = trimmed.get(11..13)?;
    let minute = trimmed.get(14..16)?;
    let bytes = trimmed.as_bytes();
    if bytes[4] != b'-'
        || bytes[7] != b'-'
        || !(bytes[10] == b'T' || bytes[10] == b' ')
        || bytes[13] != b':'
    {
        return None;
    }
    if !bytes
        .iter()
        .take(16)
        .enumerate()
        .all(|(index, byte)| matches!(index, 4 | 7 | 10 | 13) || byte.is_ascii_digit())
    {
        return None;
    }
    let tail = trimmed.get(16..).unwrap_or_default().trim();
    let seconds = if tail.is_empty() {
        "00".to_string()
    } else if let Some(rest) = tail.strip_prefix(':') {
        let value = rest.get(0..2).unwrap_or_default();
        if value.len() != 2
            || !value.bytes().all(|byte| byte.is_ascii_digit())
            || !rest.get(2..).unwrap_or_default().trim().is_empty()
        {
            return None;
        }
        value.to_string()
    } else {
        return None;
    };
    let month: u32 = date.get(5..7)?.parse().ok()?;
    let day: u32 = date.get(8..10)?.parse().ok()?;
    let hour_value: u32 = hour.parse().ok()?;
    let minute_value: u32 = minute.parse().ok()?;
    let second_value: u32 = seconds.parse().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour_value > 23
        || minute_value > 59
        || second_value > 59
    {
        return None;
    }
    Some(format!("{date}T{hour}:{minute}:{seconds}Z"))
}

/// Danh sách lựa chọn tài xế từ `GET /drivers?limit=200` (`id` → tên · trạng thái).
pub(crate) async fn load_driver_options(with_placeholder: Option<&str>) -> Vec<(String, String)> {
    let mut options = Vec::new();
    if let Some(label) = with_placeholder {
        options.push((String::new(), label.to_string()));
    }
    if let Ok(value) = api::get(Portal::Logistics, "/drivers?limit=200").await {
        for row in rows_of(&value) {
            let id = text_of(&row, "id");
            if id.is_empty() {
                continue;
            }
            let name = text_of(&row, "name");
            let status = text_of(&row, "status");
            let label = match (name.is_empty(), status.is_empty()) {
                (false, false) => format!("{name} · {status}"),
                (false, true) => name,
                (true, false) => format!("{id} · {status}"),
                (true, true) => id.clone(),
            };
            options.push((id, label));
        }
    }
    options
}

/// Danh sách lựa chọn xe từ `GET /vehicles?limit=200` (`id` → biển số · trạng thái).
pub(crate) async fn load_vehicle_options(with_placeholder: Option<&str>) -> Vec<(String, String)> {
    let mut options = Vec::new();
    if let Some(label) = with_placeholder {
        options.push((String::new(), label.to_string()));
    }
    if let Ok(value) = api::get(Portal::Logistics, "/vehicles?limit=200").await {
        for row in rows_of(&value) {
            let id = text_of(&row, "id");
            if id.is_empty() {
                continue;
            }
            let plate = text_of(&row, "plateNumber");
            let status = text_of(&row, "status");
            let label = match (plate.is_empty(), status.is_empty()) {
                (false, false) => format!("{plate} · {status}"),
                (false, true) => plate,
                (true, false) => format!("{id} · {status}"),
                (true, true) => id.clone(),
            };
            options.push((id, label));
        }
    }
    options
}

/// Danh sách lựa chọn chuyến từ `GET /logistics/trips?limit=100`.
pub(crate) async fn load_trip_options(with_placeholder: Option<&str>) -> Vec<(String, String)> {
    let mut options = Vec::new();
    if let Some(label) = with_placeholder {
        options.push((String::new(), label.to_string()));
    }
    if let Ok(value) = api::get(Portal::Logistics, "/logistics/trips?limit=100").await {
        for row in rows_of(&value) {
            let id = text_of(&row, "id");
            if id.is_empty() {
                continue;
            }
            let code = text_of(&row, "tripCode");
            let status = text_of(&row, "status");
            let code_label = if code.is_empty() { id.clone() } else { code };
            options.push((id, format!("{code_label} · {status}")));
        }
    }
    options
}

/// Đánh dấu `selected` nằm trong danh sách lựa chọn; nếu không (giá trị lưu
/// cũ/đã xoá) thì chèn lên đầu để ô chọn không hiện số rỗng.
pub(crate) fn with_selected_option(
    mut options: Vec<(String, String)>,
    selected: &str,
) -> Vec<(String, String)> {
    if !selected.is_empty() && !options.iter().any(|(value, _)| value == selected) {
        options.insert(0, (selected.to_string(), selected.to_string()));
    }
    options
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_datetime_is_converted_to_rfc3339() {
        assert_eq!(
            local_input_to_rfc3339("2026-12-20T09:30"),
            Some("2026-12-20T09:30:00Z".to_string())
        );
        assert_eq!(
            local_input_to_rfc3339(" 2026-12-20 09:30:15 "),
            Some("2026-12-20T09:30:15Z".to_string())
        );
        assert_eq!(local_input_to_rfc3339(""), None);
        assert_eq!(local_input_to_rfc3339("20/12/2026 09:30"), None);
        assert_eq!(local_input_to_rfc3339("2026-12-20"), None);
        assert_eq!(local_input_to_rfc3339("2026-13-20T09:30"), None);
        assert_eq!(local_input_to_rfc3339("2026-12-20T24:00"), None);
    }

    #[test]
    fn text_of_handles_strings_numbers_and_missing() {
        let row = serde_json::json!({ "name": "A", "count": 12, "weight": 1200.0, "flag": true });
        assert_eq!(text_of(&row, "name"), "A");
        assert_eq!(text_of(&row, "count"), "12");
        assert_eq!(text_of(&row, "weight"), "1200.0");
        assert_eq!(text_of(&row, "flag"), "true");
        assert_eq!(text_of(&row, "missing"), "");
        assert_eq!(nested_text(&row, "a.b"), "");
    }

    #[test]
    fn rows_of_accepts_envelope_and_bare_array() {
        let envelope = serde_json::json!({ "data": [ { "id": "a" } ] });
        assert_eq!(rows_of(&envelope).len(), 1);
        let bare = serde_json::json!([ { "id": "a" }, { "id": "b" } ]);
        assert_eq!(rows_of(&bare).len(), 2);
    }
}
