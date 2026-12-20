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

//! Định dạng số/tiền/ngày theo quy ước repo (AGENTS.md §4).
//!
//! Tiền: `1.234.567 ₫` · số: `1.234` · ngày: `dd/MM/yyyy` ·
//! ngày giờ: `dd/MM/yyyy HH:mm` · phần trăm: `34,2%`.
//!
//! Không dùng `chrono` (crate này còn phải biên dịch cho wasm32), không dùng
//! `web_sys` (hàm phải test được trên host). ISO 8601 được cắt chuỗi trực tiếp.

/// Tách phần nguyên và phần thập phân của một số không âm.
fn split_abs(value: f64) -> (u128, Option<u64>) {
    let abs = if value.is_finite() { value.abs() } else { 0.0 };
    let whole = abs.trunc() as u128;
    let fraction = abs - abs.trunc();
    if fraction < 0.000_001 {
        (whole, None)
    } else {
        // Làm tròn 1 chữ số thập phân, đủ cho tiền và phần trăm trong UI này.
        (whole, Some((fraction * 10.0).round() as u64))
    }
}

/// Chèn dấu chấm phân cách nghìn: 1234567 -> "1.234.567".
fn group_thousands(whole: u128) -> String {
    let digits = whole.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push('.');
        }
        out.push(ch);
    }
    out
}

/// `-1234.5` -> `"-1.234,5"`. Dấu âm đứng trước, dấu phẩy thập phân theo VI.
fn format_decimal(value: f64, with_fraction: bool) -> String {
    if !value.is_finite() {
        return "—".to_string();
    }
    let (whole, fraction) = split_abs(value);
    let mut out = String::new();
    if value < 0.0 {
        out.push('-');
    }
    out.push_str(&group_thousands(whole));
    if with_fraction {
        if let Some(digit) = fraction {
            out.push(',');
            out.push_str(&digit.to_string());
        }
    }
    out
}

/// `1234567` -> `"1.234.567 ₫"`. Không phần thập phân: tiền VND không dùng xu.
pub fn format_currency(value: f64) -> String {
    if !value.is_finite() {
        return "—".to_string();
    }
    format!("{} ₫", format_decimal(value, false))
}

/// `1234` -> `"1.234"`, `1234.5` -> `"1.234,5"`.
pub fn format_number(value: f64) -> String {
    format_decimal(value, true)
}

/// `34.2` -> `"34,2%"`.
pub fn format_percent(value: f64) -> String {
    if !value.is_finite() {
        return "—".to_string();
    }
    format!("{}%", format_decimal(value, true))
}

/// Cắt `YYYY-MM-DD` khỏi ISO 8601. Trả `None` nếu chuỗi không đúng dạng.
fn iso_parts(iso: &str) -> Option<(&str, &str, &str, &str)> {
    let iso = iso.trim();
    if iso.len() < 16 {
        return None;
    }
    let date = iso.get(0..10)?;
    let time = iso.get(11..16)?;

    let mut date_parts = date.split('-');
    let (year, month, day) = (date_parts.next()?, date_parts.next()?, date_parts.next()?);
    if date_parts.next().is_some() {
        return None;
    }

    let mut time_parts = time.split(':');
    let (hour, minute) = (time_parts.next()?, time_parts.next()?);
    if time_parts.next().is_some() {
        return None;
    }

    // Mọi thành phần phải là chữ số đúng độ dài; nếu không thì không phải ISO.
    if year.len() != 4 || month.len() != 2 || day.len() != 2 {
        return None;
    }
    if hour.len() != 2 || minute.len() != 2 {
        return None;
    }
    if !year
        .bytes()
        .chain(month.bytes())
        .chain(day.bytes())
        .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    if !hour
        .bytes()
        .chain(minute.bytes())
        .all(|b| b.is_ascii_digit())
    {
        return None;
    }

    Some((year, month, day, iso.get(11..16)?))
}

/// `"2026-12-03T09:05:00.000Z"` -> `"03/12/2026"`.
pub fn format_date(iso: &str) -> String {
    match iso_parts(iso) {
        Some((year, month, day, _)) => format!("{day}/{month}/{year}"),
        None => "—".to_string(),
    }
}

/// Nhãn tiếng Việt cho mã liệt kê của backend (loại giao dịch kho, loại tác
/// vụ, loại vùng, kênh thông báo, danh mục chi phí…). Mã lạ giữ nguyên nghĩa
/// đọc được bằng cách đổi `_` thành khoảng trắng, không bịa nhãn.
pub fn code_label(code: &str) -> String {
    match code {
        // Loại giao dịch kho / tác vụ soạn hàng
        "RECEIPT" => "Nhận hàng".to_string(),
        "INBOUND" => "Nhập kho".to_string(),
        "OUTBOUND" => "Xuất kho".to_string(),
        "PICK" => "Soạn hàng".to_string(),
        "TRANSFER" => "Chuyển kho".to_string(),
        "TRANSFER_IN" => "Chuyển đến".to_string(),
        "TRANSFER_OUT" => "Chuyển đi".to_string(),
        "ADJUSTMENT" => "Điều chỉnh".to_string(),
        "CYCLE_COUNT" => "Kiểm kê".to_string(),
        "RETURN" => "Trả hàng".to_string(),
        "REPLENISHMENT" => "Bổ sung hàng".to_string(),
        "PUTAWAY" => "Cất hàng".to_string(),
        // Loại vùng địa lý
        "WAREHOUSE" => "Kho".to_string(),
        "DELIVERY_ZONE" => "Vùng giao".to_string(),
        "RESTRICTED" => "Hạn chế".to_string(),
        // Kênh thông báo
        "IN_APP" => "Trong ứng dụng".to_string(),
        "EMAIL" => "Email".to_string(),
        "SMS" => "SMS".to_string(),
        "PUSH" => "Đẩy".to_string(),
        // Danh mục chi phí
        "FUEL" => "Nhiên liệu".to_string(),
        "MAINTENANCE" => "Bảo trì".to_string(),
        "TOLL" => "Cầu đường".to_string(),
        "PARKING" => "Bãi đỗ".to_string(),
        "FINE" => "Phạt".to_string(),
        "WAITING" => "Chờ hàng".to_string(),
        "OTHER" => "Khác".to_string(),
        // Loại phương tiện
        "VAN_1T" => "Van 1 tấn".to_string(),
        "TRUCK_2T" => "Tải 2 tấn".to_string(),
        "TRUCK_5T" => "Tải 5 tấn".to_string(),
        "TRUCK_8T" => "Tải 8 tấn".to_string(),
        // Loại yêu cầu trả
        "PARTIAL" => "Trả một phần".to_string(),
        "FULL" => "Trả toàn bộ".to_string(),
        // Mức ưu tiên
        "LOW" => "Thấp".to_string(),
        "NORMAL" => "Bình thường".to_string(),
        "HIGH" => "Cao".to_string(),
        "URGENT" => "Khẩn".to_string(),
        // Vai trò
        "TENANT_ADMIN" => "Quản trị tenant".to_string(),
        "TENANT_USER" => "Nhân viên".to_string(),
        "WAREHOUSE_MANAGER" => "Quản lý kho".to_string(),
        "WAREHOUSE_STAFF" => "Nhân viên kho".to_string(),
        "LOGISTICS_MANAGER" => "Điều phối".to_string(),
        "ACCOUNTANT" => "Kế toán".to_string(),
        "DRIVER" => "Tài xế".to_string(),
        "CUSTOMER_CLIENT" => "Khách hàng".to_string(),
        "SUPER_ADMIN" => "Quản trị nền tảng".to_string(),
        "OWNER" => "Chủ doanh nghiệp".to_string(),
        other => other.replace('_', " ").to_lowercase(),
    }
}

/// Nhãn tiếng Việt cho loại giao dịch kho (`transactionType` của backend).
pub fn transaction_label(kind: &str) -> String {
    match kind {
        "RECEIPT" => "Nhận hàng".to_string(),
        "INBOUND" => "Nhập kho".to_string(),
        "OUTBOUND" => "Xuất kho".to_string(),
        "PICK" => "Soạn hàng".to_string(),
        "TRANSFER" => "Chuyển kho".to_string(),
        "TRANSFER_IN" => "Chuyển đến".to_string(),
        "TRANSFER_OUT" => "Chuyển đi".to_string(),
        "ADJUSTMENT" => "Điều chỉnh".to_string(),
        "CYCLE_COUNT" => "Kiểm kê".to_string(),
        "RETURN" => "Trả hàng".to_string(),
        other => other.replace('_', " ").to_lowercase(),
    }
}

/// `"2026-12-03T09:05:00.000Z"` -> `"03/12/2026 09:05"`.
pub fn format_datetime(iso: &str) -> String {
    match iso_parts(iso) {
        Some((year, month, day, time)) => format!("{day}/{month}/{year} {time}"),
        None => "—".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn currency_uses_dot_grouping_and_dong_suffix() {
        assert_eq!(format_currency(0.0), "0 ₫");
        assert_eq!(format_currency(1234567.0), "1.234.567 ₫");
        assert_eq!(format_currency(15_000.0), "15.000 ₫");
        // Tiền VND bỏ phần lẻ thay vì làm tròn thành số khác.
        assert_eq!(format_currency(1234567.9), "1.234.567 ₫");
        assert_eq!(format_currency(-2500.0), "-2.500 ₫");
        assert_eq!(format_currency(f64::NAN), "—");
    }

    #[test]
    fn number_groups_thousands() {
        assert_eq!(format_number(0.0), "0");
        assert_eq!(format_number(999.0), "999");
        assert_eq!(format_number(1000.0), "1.000");
        assert_eq!(format_number(1234.0), "1.234");
        assert_eq!(format_number(1234567.0), "1.234.567");
        assert_eq!(format_number(1234.5), "1.234,5");
    }

    #[test]
    fn percent_uses_comma_decimal() {
        assert_eq!(format_percent(34.2), "34,2%");
        assert_eq!(format_percent(100.0), "100%");
    }

    #[test]
    fn datetime_parses_iso_and_rejects_junk() {
        assert_eq!(
            format_datetime("2026-12-03T09:05:00.000Z"),
            "03/12/2026 09:05"
        );
        assert_eq!(format_datetime("2026-01-09T23:59:59Z"), "09/01/2026 23:59");
        assert_eq!(format_date("2026-12-03T09:05:00.000Z"), "03/12/2026");
    }

    #[test]
    fn empty_or_malformed_dates_render_dash() {
        assert_eq!(format_datetime(""), "—");
        assert_eq!(format_date(""), "—");
        assert_eq!(format_datetime("hôm qua"), "—");
        assert_eq!(format_date("2026-12"), "—");
        assert_eq!(format_date("2026-1-3T09:05"), "—");
    }
}
