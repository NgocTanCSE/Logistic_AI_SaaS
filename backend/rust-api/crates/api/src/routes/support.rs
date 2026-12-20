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

//! Tiện ích dùng chung cho các module route đã port.
//!
//! Lý do có file này: mọi handler phải (1) lấy transaction tenant từ `TenantTx`,
//! (2) trả envelope `{data, meta}` giống Nest, (3) đọc timestamp ISO và
//! (4) bind tham số thay vì nối chuỗi. Viết lại ở từng module là mầm lệch.

use axum::Json;
use serde_json::{json, Value};
use sqlx::{Postgres, Transaction};

use crate::error::ApiError;

use infra::TenantTx;

/// Lấy transaction của request. Middleware luôn chèn trước handler, nên `None`
/// nghĩa là route bị mount sai nhánh — trả 500 chứ không panic.
pub async fn guard(
    tx: &TenantTx,
) -> Result<tokio::sync::MutexGuard<'_, Option<Transaction<'static, Postgres>>>, ApiError> {
    Ok(tx.0.lock().await)
}

pub fn tx_of<'a>(
    guard: &'a mut Option<Transaction<'static, Postgres>>,
) -> Result<&'a mut Transaction<'static, Postgres>, ApiError> {
    guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))
}

/// Tham số phân trang chung.
#[derive(Debug, Clone)]
pub struct PageQuery {
    pub page: i64,
    pub limit: i64,
}

impl Default for PageQuery {
    fn default() -> Self {
        Self { page: 1, limit: 20 }
    }
}

impl PageQuery {
    pub fn limit(&self) -> i64 {
        self.limit.clamp(1, 200)
    }

    pub fn offset(&self) -> i64 {
        (self.page.max(1) - 1) * self.limit()
    }

    pub fn meta(&self, total: i64) -> Value {
        meta(self.page.max(1), self.limit(), total)
    }
}

/// `meta` của envelope danh sách — giống Nest ở cả 4 field.
pub fn meta(page: i64, limit: i64, total: i64) -> Value {
    let limit = limit.max(1);
    json!({
        "total": total,
        "page": page.max(1),
        "limit": limit,
        // `div_ceil` cho số nguyên chưa ổn định trên toolchain của workspace này,
        // nên tính tay: (total + limit - 1) / limit.
        "totalPages": if total == 0 { 0 } else { (total + limit - 1) / limit },
    })
}

/// Danh sách + meta.
pub fn page(items: Vec<Value>, total: i64, query: &PageQuery) -> Json<Value> {
    Json(json!({ "data": items, "meta": query.meta(total) }))
}

/// Kiểu cột PostgreSQL đã quy về nhóm xử lý.
///
/// Tách khỏi phần decode để test được quyết định "cột này trả JSON kiểu gì" mà
/// không cần database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnKind {
    /// TIMESTAMP/TIMESTAMPTZ/DATE → chuỗi RFC 3339 (quy ước repo).
    Timestamp,
    Float,
    Integer,
    Boolean,
    Json,
    Text,
}

impl ColumnKind {
    /// Quyết định theo tên kiểu của `sqlx`.
    pub fn of(type_name: &str) -> Self {
        match type_name {
            "TIMESTAMPTZ" | "TIMESTAMP" | "DATE" => Self::Timestamp,
            "FLOAT8" | "FLOAT4" | "NUMERIC" | "MONEY" => Self::Float,
            "INT2" | "INT4" | "INT8" => Self::Integer,
            "BOOL" => Self::Boolean,
            "JSON" | "JSONB" => Self::Json,
            _ => Self::Text,
        }
    }
}

/// Đọc một cột bất kỳ thành JSON theo **kiểu thật của cột**.
///
/// Trước đây `order_json` đọc mọi cột bằng `try_get::<Option<String>>`, nên
/// `created_at` (TIMESTAMP) hay `lat` (FLOAT8) làm hỏng cả request: dữ liệu vẫn
/// tốt nhưng client nhận 500. Ở đây decode theo `type_info` của giá trị: mốc
/// thời gian → chuỗi RFC 3339 (đúng quy ước repo), số → number, bool → bool,
/// JSON → object, còn lại → chuỗi. Cột NULL trả `null`, không phải `""`.
pub fn cell(row: &sqlx::postgres::PgRow, column: &str) -> Result<Value, ApiError> {
    use sqlx::{Row, TypeInfo, ValueRef};

    let raw = row
        .try_get_raw(column)
        .map_err(|error| ApiError::Internal(format!("column {column}: {error}")))?;
    if raw.is_null() {
        return Ok(Value::Null);
    }

    let type_name = raw.type_info().name().to_string();
    let kind = ColumnKind::of(&type_name);
    let decode_error =
        |error: sqlx::Error| ApiError::Internal(format!("column {column} ({type_name}): {error}"));

    let value = match kind {
        ColumnKind::Timestamp => row
            .try_get::<infra::DbTime, _>(column)
            .map(iso)
            .map_err(decode_error)?,
        ColumnKind::Float => row
            .try_get::<f64, _>(column)
            .map(|value| json!(value))
            .map_err(decode_error)?,
        ColumnKind::Integer => row
            .try_get::<i64, _>(column)
            .map(|value| json!(value))
            .map_err(decode_error)?,
        ColumnKind::Boolean => row
            .try_get::<bool, _>(column)
            .map(|value| json!(value))
            .map_err(decode_error)?,
        ColumnKind::Json => row.try_get::<Value, _>(column).map_err(decode_error)?,
        ColumnKind::Text => row
            .try_get::<String, _>(column)
            .map(Value::String)
            .map_err(decode_error)?,
    };

    Ok(value)
}

/// `NUMERIC` khi bật feature `bigdecimal` sẽ khác; ở đây mọi câu SELECT của
/// route đều cast `::float8` nên `ColumnKind::Float` đã đủ.
#[allow(dead_code)]
const _NUMERIC_NOTE: &str = "SELECT luôn cast ::float8; xem ColumnKind";

/// Đổi khoá JSON snake_case sang camelCase, đệ quy (object và array).
///
/// Dùng cho giá trị trả bằng `to_jsonb(row)`: Nest/Prisma trả camelCase, còn
/// Postgres trả đúng tên cột (snake_case). Đổi ở đây giữ một nguồn duy nhất cho
/// class "trả full row", không phải liệt kê từng cột.
pub fn camelize(value: Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(key, item)| {
                    let mut chars = key.chars();
                    let camel = match chars.next() {
                        Some(first) => first.to_string() + chars.as_str(),
                        None => String::new(),
                    };
                    // `batch_number` → `batchNumber`: bỏ `_` và viết hoa chữ sau.
                    let mut output = String::with_capacity(camel.len());
                    let mut upper = false;
                    for ch in key.chars() {
                        if ch == '_' {
                            upper = true;
                        } else if upper {
                            output.extend(ch.to_uppercase());
                            upper = false;
                        } else {
                            output.push(ch);
                        }
                    }
                    (output, camelize(item))
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(camelize).collect()),
        // `to_jsonb(timestamp)` trả chuỗi không có múi giờ
        // (`2026-11-26T21:58:37.653`). Prisma/Nest trả `...Z`. Thêm `Z` để FE
        // và parity so cùng một dạng — chỉ khi chắc chắn là timestamp.
        Value::String(text) if is_iso_without_zone(&text) => Value::String(normalize_iso(&text)),
        other => other,
    }
}

/// Dựng danh sách literal SQL an toàn từ một mảng hằng: `'A','B'`.
///
/// Chỉ dùng cho hằng trong code (không bao giờ từ input); vẫn trích dấu nháy lại
/// để không vỡ SQL nếu một giá trị chứa `'`.
pub fn sql_list(values: &[&str]) -> String {
    values
        .iter()
        .map(|value| format!("'{}'", value.replace('\'', "''")))
        .collect::<Vec<_>>()
        .join(",")
}

/// `product_id` → `productId`. Dùng khi cần tra khoá camelCase trong JSON do
/// `camelize` sinh ra nhưng lại đang có tên cột snake_case của DB.
pub fn camel_key(key: &str) -> String {
    let mut output = String::with_capacity(key.len());
    let mut upper = false;
    for ch in key.chars() {
        if ch == '_' {
            upper = true;
        } else if upper {
            output.extend(ch.to_uppercase());
            upper = false;
        } else {
            output.push(ch);
        }
    }
    output
}

/// Chuẩn hoá mốc thời gian về đúng dạng `toISOString()` của JS:
/// `YYYY-MM-DDTHH:MM:SS.sssZ` (luôn đủ 3 chữ số mili giây).
///
/// `to_jsonb(timestamptz/timestamp)` của Postgres bỏ các số 0 cuối
/// (`...22.81`), còn Nest trả `...22.810Z`; để nguyên sẽ lệch chuỗi dù cùng thời
/// điểm.
fn normalize_iso(text: &str) -> String {
    let (head, fraction) = match text.find('.') {
        Some(dot) => (&text[..dot], Some(&text[dot + 1..])),
        None => (text, None),
    };
    let millis = fraction
        .map(|digits| {
            digits
                .chars()
                .filter(char::is_ascii_digit)
                .take(3)
                .collect::<String>()
        })
        .unwrap_or_default();
    let millis = format!("{millis:0<3}");
    format!("{head}.{millis}Z")
}

/// `YYYY-MM-DDTHH:MM:SS(.sss)` không có `Z`/offset.
fn is_iso_without_zone(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() < 19 {
        return false;
    }
    if !(bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[10] == b'T'
        && bytes[13] == b':'
        && bytes[16] == b':')
    {
        return false;
    }
    if text.ends_with('Z') {
        return false;
    }
    // `+07:00` hoặc `-07:00` cũng đã có múi giờ.
    let tail = &text[19..];
    !(tail.starts_with('+') || (tail.len() > 1 && tail.starts_with('-') && tail[1..].contains(':')))
}

/// Mốc thời gian → chuỗi ISO 8601 (UTC, có `Z`).
///
/// Nhận `impl Into<DbTime>` để cả `DateTime<Utc>` (tính trong code) lẫn `DbTime`
/// (đọc từ DB) dùng chung một hàm.
pub fn iso(value: impl Into<infra::DbTime>) -> Value {
    Value::String(value.into().to_iso())
}

pub fn opt_iso(value: Option<infra::DbTime>) -> Value {
    value.map_or(Value::Null, iso)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meta_pages_round_up() {
        assert_eq!(meta(1, 20, 0)["totalPages"], 0);
        assert_eq!(meta(1, 20, 1)["totalPages"], 1);
        assert_eq!(meta(1, 20, 21)["totalPages"], 2);
        assert_eq!(meta(2, 20, 21)["page"], 2);
    }

    /// `cell` là bản sửa cho lỗi làm `/orders` trả 500 trên DB thật (cột
    /// TIMESTAMP/FLOAT8 bị decode cứng sang TEXT). Test quyết định kiểu — phần
    /// decode được kiểm bằng smoke test trên stack thật.
    #[test]
    fn column_kind_maps_postgres_types() {
        assert_eq!(ColumnKind::of("TIMESTAMPTZ"), ColumnKind::Timestamp);
        assert_eq!(ColumnKind::of("TIMESTAMP"), ColumnKind::Timestamp);
        assert_eq!(ColumnKind::of("DATE"), ColumnKind::Timestamp);
        assert_eq!(ColumnKind::of("FLOAT8"), ColumnKind::Float);
        assert_eq!(ColumnKind::of("NUMERIC"), ColumnKind::Float);
        assert_eq!(ColumnKind::of("INT4"), ColumnKind::Integer);
        assert_eq!(ColumnKind::of("BOOL"), ColumnKind::Boolean);
        assert_eq!(ColumnKind::of("JSONB"), ColumnKind::Json);
        assert_eq!(ColumnKind::of("TEXT"), ColumnKind::Text);
        assert_eq!(ColumnKind::of("VARCHAR"), ColumnKind::Text);
        assert_eq!(ColumnKind::of("UUID"), ColumnKind::Text);
        assert_eq!(ColumnKind::of("UNKNOWN"), ColumnKind::Text);
    }

    #[test]
    fn limit_is_clamped() {
        let query = PageQuery {
            page: 3,
            limit: 999,
        };
        assert_eq!(query.limit(), 200);
        assert_eq!(query.offset(), 400);
    }
}
