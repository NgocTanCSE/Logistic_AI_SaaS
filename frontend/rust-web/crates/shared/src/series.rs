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

//! Gom danh sách bản ghi thành chuỗi theo ngày cho biểu đồ.
//!
//! Dashboard cần *số theo ngày* nhưng backend chỉ trả danh sách bản ghi (đơn,
//! chuyến, lần ghi sổ, phiếu COD). Tự gom ở FE từ dữ liệu thật, không bịa chuỗi:
//! ngày không có bản ghi sẽ không xuất hiện, và nhãn là ngày thật của bản ghi.

use serde_json::Value;

/// `"2026-12-03T09:05:00.000Z"` → `"03/12"`. Chuỗi không đúng dạng → `""`.
pub fn short_day(iso: &str) -> String {
    let iso = iso.trim();
    let bytes = iso.as_bytes();
    if bytes.len() < 10 {
        return String::new();
    }
    let date = &iso[0..10];
    let mut parts = date.split('-');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(year), Some(month), Some(day), None)
            if year.len() == 4
                && month.len() == 2
                && day.len() == 2
                && date.chars().all(|ch| ch.is_ascii_digit() || ch == '-') =>
        {
            format!("{day}/{month}")
        }
        _ => String::new(),
    }
}

/// Ngày (theo lịch Gregorius) → số ngày kể từ 1970-01-01.
///
/// Tự tính thay vì kéo `chrono` vào wasm chỉ để đếm ngày: thuật toán
/// `days_from_civil` của Howard Hinnant, đúng cho mọi năm dương lịch.
fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year } as i64;
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month = month as i64;
    let day = day as i64;
    let day_of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// Nghịch đảo của [`days_from_civil`]: số ngày kể từ 1970-01-01 → (năm, tháng,
/// ngày). Cùng nguồn thuật toán.
fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let days = days + 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_prime + 2) / 5 + 1) as u32;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    } as u32;
    (
        (if month <= 2 { year + 1 } else { year }) as i32,
        month,
        day,
    )
}

/// `"2026-12-03"` → số ngày kể từ 1970-01-01. Chuỗi hỏng → `None`.
fn day_number(key: &str) -> Option<i64> {
    let mut parts = key.split('-');
    let year: i32 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(days_from_civil(year, month, day))
}

/// Số ngày kể từ 1970-01-01 → khoá ISO `YYYY-MM-DD`.
fn key_of_day(days: i64) -> String {
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Số ngày kể từ 1970-01-01 → nhãn hiển thị `DD/MM`.
fn label_of_day(days: i64) -> String {
    let (_, month, day) = civil_from_days(days);
    format!("{day:02}/{month:02}")
}

/// Dải ngày liên tục cho trục hoành: từ ngày sớm nhất trong cửa sổ đến ngày
/// muộn nhất, **không bỏ ngày trống**, kèm nhãn `DD/MM`.
///
/// Vì sao phải điền: biểu đồ vẽ các điểm cách đều nhau, nên ba ngày 07, 10, 11
/// không có ngày 08–09 sẽ hiện như ba ngày liên tiếp. Điền ngày trống bằng 0 là
/// kết luận đúng ("ngày đó không phát sinh").
///
/// Cửa sổ là `max_days` ngày kết thúc ở ngày muộn nhất trong `iso_days` — không
/// tính đến hôm nay: danh sách đọc từ API có `limit`, nên ngày sau bản ghi cuối
/// là "không đọc được", không phải "bằng 0".
pub fn dense_day_axis(iso_days: &[String], max_days: usize) -> Vec<(String, String)> {
    let mut numbers: Vec<i64> = iso_days.iter().filter_map(|key| day_number(key)).collect();
    numbers.sort_unstable();
    numbers.dedup();
    let (Some(&first_seen), Some(&last)) = (numbers.first(), numbers.last()) else {
        return Vec::new();
    };
    let first = if max_days > 0 {
        (last - max_days as i64 + 1).max(first_seen)
    } else {
        first_seen
    };
    (first..=last)
        .map(|offset| (key_of_day(offset), label_of_day(offset)))
        .collect()
}

/// Gom theo ngày: trả nhãn `DD/MM` tăng dần và tổng giá trị mỗi ngày, chỉ giữ
/// `max_days` ngày **gần nhất**.
///
/// `value_key` rỗng nghĩa là đếm số bản ghi thay vì cộng một trường. Bản ghi
/// thiếu ngày hoặc thiếu số bị bỏ qua thay vì tính là 0 — 0 là một kết luận
/// ("ngày đó không phát sinh"), khác với "không đọc được".
///
/// Ngày **nằm giữa** ngày sớm nhất và muộn nhất đã đọc mà không có bản ghi thì
/// điền 0: đó là kết luận đúng ("ngày đó không phát sinh"), và bỏ trống sẽ làm
/// trục hoành sai — ba ngày 07, 10, 11 được vẽ cách đều nhau, đọc thành "ngày
/// nào cũng liên tiếp". Ngày **ngoài** khoảng đã đọc thì không thêm, vì danh
/// sách có `limit` nên phần đuôi bị cắt, không phải bằng 0.
pub fn daily_sums(
    rows: &[Value],
    time_key: &str,
    value_key: &str,
    max_days: usize,
) -> (Vec<String>, Vec<f64>) {
    // Khoá theo chuỗi ngày ISO để sắp xếp đúng; nhãn hiển thị lấy từ chính ngày.
    let mut buckets: Vec<(String, String, f64)> = Vec::new();

    for row in rows {
        let Some(raw) = row.get(time_key).and_then(Value::as_str) else {
            continue;
        };
        let label = short_day(raw);
        if label.is_empty() {
            continue;
        }
        let key = raw[0..10].to_string();
        let amount = if value_key.is_empty() {
            1.0
        } else {
            match row.get(value_key).and_then(Value::as_f64) {
                Some(number) if number.is_finite() => number,
                _ => continue,
            }
        };

        match buckets.iter_mut().find(|(existing, _, _)| *existing == key) {
            Some((_, _, total)) => *total += amount,
            None => buckets.push((key.clone(), label, amount)),
        }
    }

    buckets.sort_by(|left, right| left.0.cmp(&right.0));

    // Trục hoành là dải ngày liên tục, không phải danh sách ngày có bản ghi.
    let keys: Vec<String> = buckets.iter().map(|(key, _, _)| key.clone()).collect();
    let dense: Vec<(String, f64)> = dense_day_axis(&keys, max_days)
        .into_iter()
        .map(|(key, label)| {
            let total = buckets
                .iter()
                .find(|(existing, _, _)| *existing == key)
                .map(|(_, _, total)| *total)
                .unwrap_or(0.0);
            (label, total)
        })
        .collect();

    let labels = dense.iter().map(|(label, _)| label.clone()).collect();
    let values = dense.iter().map(|(_, total)| *total).collect();
    (labels, values)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn short_day_reads_iso_prefix() {
        assert_eq!(short_day("2026-12-03T09:05:00.000Z"), "03/12");
        assert_eq!(short_day("2026-01-31"), "31/01");
        assert_eq!(short_day("hôm qua"), "");
        assert_eq!(short_day(""), "");
    }

    #[test]
    fn daily_sums_counts_rows_when_no_value_key() {
        let rows = vec![
            json!({"createdAt": "2026-12-02T10:00:00Z"}),
            json!({"createdAt": "2026-12-02T11:00:00Z"}),
            json!({"createdAt": "2026-12-03T09:00:00Z"}),
        ];
        let (labels, values) = daily_sums(&rows, "createdAt", "", 7);
        assert_eq!(labels, vec!["02/12", "03/12"]);
        assert_eq!(values, vec![2.0, 1.0]);
    }

    #[test]
    fn daily_sums_adds_amount_and_skips_missing() {
        let rows = vec![
            json!({"createdAt": "2026-12-02T10:00:00Z", "amount": 10.0}),
            json!({"createdAt": "2026-12-02T12:00:00Z", "amount": 5.5}),
            // Thiếu số tiền: bỏ qua thay vì tính 0 (0 là kết luận khác).
            json!({"createdAt": "2026-12-03T09:00:00Z"}),
        ];
        let (labels, values) = daily_sums(&rows, "createdAt", "amount", 7);
        assert_eq!(labels, vec!["02/12"]);
        assert_eq!(values, vec![15.5]);
    }

    #[test]
    fn daily_sums_keeps_only_the_latest_days() {
        let rows = (1..=10)
            .map(|day| json!({"createdAt": format!("2026-12-{day:02}T10:00:00Z")}))
            .collect::<Vec<_>>();
        let (labels, values) = daily_sums(&rows, "createdAt", "", 3);
        assert_eq!(labels, vec!["08/12", "09/12", "10/12"]);
        assert_eq!(values, vec![1.0, 1.0, 1.0]);
    }

    #[test]
    fn civil_day_arithmetic_round_trips() {
        // Mốc lịch: 1970-01-01 = 0, năm nhuận 2024-02-29 tồn tại.
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(key_of_day(0), "1970-01-01");
        for (year, month, day) in [
            (2000, 2, 29),
            (2024, 12, 31),
            (2026, 12, 13),
            (1999, 1, 1),
            (2028, 3, 1),
        ] {
            let number = days_from_civil(year, month, day);
            assert_eq!(civil_from_days(number), (year, month, day));
        }
    }

    #[test]
    fn daily_sums_fills_gap_days_so_the_axis_stays_linear() {
        // 07/12 có việc, 08–09/12 trống, 10/12 có việc. Trước đây ba nhãn
        // được vẽ cách đều nhau, đọc thành ba ngày liên tiếp.
        let rows = vec![
            json!({"createdAt": "2026-12-10T09:00:00Z"}),
            json!({"createdAt": "2026-12-07T09:00:00Z"}),
        ];
        let (labels, values) = daily_sums(&rows, "createdAt", "", 14);
        assert_eq!(labels, vec!["07/12", "08/12", "09/12", "10/12"]);
        assert_eq!(values, vec![1.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn daily_sums_fills_gaps_across_a_month_boundary() {
        let rows = vec![
            json!({"createdAt": "2026-11-29T09:00:00Z"}),
            json!({"createdAt": "2026-12-01T09:00:00Z"}),
        ];
        let (labels, _) = daily_sums(&rows, "createdAt", "", 14);
        assert_eq!(labels, vec!["29/11", "30/11", "01/12"]);
    }

    #[test]
    fn daily_sums_ignores_rows_without_a_time() {
        let rows = vec![json!({"amount": 5.0})];
        let (labels, values) = daily_sums(&rows, "createdAt", "amount", 7);
        assert!(labels.is_empty());
        assert!(values.is_empty());
    }
}
