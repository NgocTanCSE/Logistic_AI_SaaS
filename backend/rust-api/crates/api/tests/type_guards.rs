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

//! Chặn các lớp lỗi kiểu đã gây 500 ở 12 endpoint.
//!
//! `sqlx` chỉ kiểm kiểu lúc biên dịch khi dùng `query!` (đòi DB sống lúc
//! build); `query_as`/`query_scalar` chỉ báo sai kiểu lúc **runtime và có dữ
//! liệu**. Vì vậy endpoint trả `[]` trông như chạy được nhưng có thể chưa từng
//! được kiểm. Test này đọc mã nguồn, bắt ba lớp lỗi đã gặp thật:
//!
//! 1. `query_scalar` khai `Option<(T,)>` — hàm này trả kiểu cột, không phải tuple.
//! 2. `INSERT ... RETURNING {CONST}` không có `AS alias` trong khi hằng SELECT
//!    dùng alias bảng (`r.`/`o.`) — Postgres báo `undefined_table` (42P01).
//! 3. Cột `integer` khai `i64` trong `query_as` — sqlx từ chối decode.

use std::path::{Path, PathBuf};

fn routes_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src/routes")
}

fn sources() -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut stack = vec![routes_dir()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().and_then(|value| value.to_str()) != Some("rs") {
                continue;
            }
            if let Ok(text) = std::fs::read_to_string(&path) {
                let name = path
                    .file_name()
                    .and_then(|value| value.to_str())
                    .unwrap_or("unknown")
                    .to_string();
                out.push((name, text));
            }
        }
    }
    out.sort_by(|left, right| left.0.cmp(&right.0));
    out
}

/// Lấy thân khai báo hằng chuỗi SQL, gộp các dòng nối tiếp.
fn const_body(text: &str, name: &str) -> Option<String> {
    let marker = format!("const {name}: &str =");
    let start = text.find(&marker)?;
    let tail = &text[start..];
    let end = tail.find(';')?;
    Some(tail[..end].to_string())
}

/// `query_scalar` trả một cột; khai `Option<(T,)>` luôn sai và route trả 500
/// ngay khi có dòng.
#[test]
fn query_scalar_never_declares_a_one_tuple() {
    let mut offenders = Vec::new();
    for (name, text) in sources() {
        let lines: Vec<&str> = text.lines().collect();
        for (index, line) in lines.iter().enumerate() {
            if !line.contains("Option<(") {
                continue;
            }
            let window: String = lines[index..(index + 3).min(lines.len())].join("\n");
            if window.contains("query_scalar") {
                offenders.push(format!("{name}:{}", index + 1));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "query_scalar khai tuple (sqlx trả kiểu cột, không phải tuple): {offenders:?}"
    );
}

/// `INSERT ... RETURNING` chỉ thấy alias nếu câu INSERT khai `AS <alias>`.
/// `UPDATE ... FROM/JOIN` thì alias có sẵn từ mệnh đề FROM, nên chỉ xét INSERT.
#[test]
fn insert_returning_requires_an_alias() {
    let mut offenders = Vec::new();
    for (name, text) in sources() {
        let lines: Vec<&str> = text.lines().collect();
        for (index, line) in lines.iter().enumerate() {
            let Some(rest) = line.split("RETURNING {").nth(1) else {
                continue;
            };
            let Some(const_name) = rest.split('}').next() else {
                continue;
            };
            let const_name = const_name.trim();
            let Some(body) = const_body(&text, const_name) else {
                continue;
            };
            let uses_alias = body
                .split('"')
                .any(|chunk| chunk.starts_with("r.") || chunk.starts_with("o."));
            if !uses_alias {
                continue;
            }
            // Lấy câu lệnh SQL đầy đủ chứa RETURNING này.
            let start = index.saturating_sub(14);
            let window: String = lines[start..=index].join(" ");
            let is_insert = window.contains("INSERT INTO");
            if !is_insert {
                continue;
            }
            let declares_alias = window.contains(") AS ")
                || window.contains(" AS o ")
                || window.contains(" AS r ")
                || window.contains(" AS o(")
                || window.contains(" AS r(");
            if !declares_alias {
                offenders.push(format!("{name}:{} {const_name}", index + 1));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "INSERT ... RETURNING dùng hằng SELECT có alias nhưng INSERT không khai `AS alias`: {offenders:?}"
    );
}

/// Cột `integer` khai `i64` làm sqlx từ chối decode. Bỏ qua các biểu thức
/// `count(*)`/`sum(...)` vì chúng trả `bigint`.
#[test]
fn integer_columns_are_not_declared_as_i64() {
    const INTEGER_COLUMNS: &[&str] = &[
        "quantity_on_hand",
        "quantity_allocated",
        "quantity_requested",
        "quantity_approved",
        "quantity_actual",
        "version",
        "priority",
        "weight_grams",
        "sync_version",
        "max_users",
        "max_warehouses",
        "max_vehicles",
        "total_orders",
        "total_items",
        "level_index",
        "row_index",
    ];

    let mut offenders = Vec::new();
    for (name, text) in sources() {
        for (index, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            if !trimmed.starts_with("let ") || !trimmed.contains("sqlx::query_as") {
                continue;
            }
            let window: String = text
                .lines()
                .skip(index)
                .take(4)
                .collect::<Vec<_>>()
                .join(" ");
            if !window.contains("i64") {
                continue;
            }
            for column in INTEGER_COLUMNS {
                if !window.contains(column) {
                    continue;
                }
                // `count(*)`, `sum(...)` và `::int8` đều trả bigint.
                let aggregated = window.contains("count(") || window.contains("sum(");
                let cast = window.contains(&format!("{column}::int8"));
                if !aggregated && !cast {
                    offenders.push(format!("{name}:{} {column}", index + 1));
                    break;
                }
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "cột integer khai i64 (sqlx từ chối decode): {offenders:?}"
    );
}

/// Upload POD phải đồng bộ cả đơn hàng lẫn nhật ký theo dõi, không chỉ cập
/// nhật `deliveries`: thiếu bước đó thì tài xế giao xong mà đơn kẹt trạng thái
/// cũ và không có tracking event.
#[test]
fn pod_upload_syncs_order_and_tracking() {
    let Some((_, text)) = sources()
        .into_iter()
        .find(|(name, _)| name == "tenant_finance.rs")
    else {
        panic!("không đọc được tenant_finance.rs");
    };
    let Some(start) = text.find("async fn upload_pod") else {
        panic!("không thấy upload_pod");
    };
    let tail = &text[start..];
    let Some(end) = tail.find("async fn delivery_check_in") else {
        panic!("không thấy cuối upload_pod");
    };
    let body = &tail[..end];

    assert!(
        body.contains("UPDATE deliveries SET"),
        "upload_pod phải cập nhật deliveries"
    );
    assert!(
        body.contains("UPDATE orders SET status = 'DELIVERED'"),
        "upload_pod phải cập nhật orders sang DELIVERED"
    );
    assert!(
        body.contains("INSERT INTO order_tracking_events"),
        "upload_pod phải ghi nhật ký theo dõi DELIVERED"
    );
    assert!(
        body.contains("validate_pod_cod"),
        "upload_pod phải kiểm COD vượt số phải thu"
    );
}

/// Mỗi row type phải được dùng ít nhất hai lần (khai báo + sử dụng).
#[test]
fn row_types_are_actually_used() {
    let mut offenders = Vec::new();
    for (name, text) in sources() {
        for line in text.lines() {
            let trimmed = line.trim();
            if !trimmed.starts_with("type ") || !trimmed.contains("= (") {
                continue;
            }
            let type_name = trimmed
                .trim_start_matches("type ")
                .split_whitespace()
                .next()
                .unwrap_or_default();
            if type_name.is_empty() {
                continue;
            }
            if text.matches(type_name).count() < 2 {
                offenders.push(format!("{name} {type_name}"));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "row type không được dùng ở đâu: {offenders:?}"
    );
}
