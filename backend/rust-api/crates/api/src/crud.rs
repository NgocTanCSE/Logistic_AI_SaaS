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

//! CRUD dùng chung cho các bảng tenant.
//!
//! Mỗi bảng khai một `Table` tĩnh: tên bảng, danh sách biểu thức `select` (DB →
//! JSON), cột sắp xếp, cột tìm kiếm, whitelist cột ghi, và cách xoá. Từ đó sinh
//! list/detail/create/update/delete mà **không nối chuỗi SQL từ input**: tên cột
//! lấy từ whitelist hằng, giá trị luôn bind tham số.
//!
//! Envelope giữ nguyên Nest: list trả `{ data, meta }`, detail/create/update trả
//! object trần, delete trả bản ghi sau khi xoá mềm.

use serde_json::{Map, Value};
use sqlx::{postgres::PgRow, Postgres, Row, Transaction};

use crate::error::ApiError;

use infra::{DbInt, DbTime};

/// Kiểu của một cột khi đọc từ Postgres sang JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    OptText,
    Int,
    OptInt,
    Float,
    OptFloat,
    Timestamp,
    OptTimestamp,
}

impl Kind {
    pub fn is_optional(self) -> bool {
        matches!(
            self,
            Self::OptText | Self::OptInt | Self::OptFloat | Self::OptTimestamp
        )
    }
}

/// Một cột: tên trong DB và tên trong JSON.
#[derive(Debug, Clone, Copy)]
pub struct Field {
    pub db: &'static str,
    pub json: &'static str,
    pub kind: Kind,
}

impl Field {
    pub const fn text(db: &'static str, json: &'static str) -> Self {
        Self {
            db,
            json,
            kind: Kind::Text,
        }
    }

    pub const fn opt_text(db: &'static str, json: &'static str) -> Self {
        Self {
            db,
            json,
            kind: Kind::OptText,
        }
    }

    pub const fn int(db: &'static str, json: &'static str) -> Self {
        Self {
            db,
            json,
            kind: Kind::Int,
        }
    }

    pub const fn opt_int(db: &'static str, json: &'static str) -> Self {
        Self {
            db,
            json,
            kind: Kind::OptInt,
        }
    }

    pub const fn float(db: &'static str, json: &'static str) -> Self {
        Self {
            db,
            json,
            kind: Kind::Float,
        }
    }

    pub const fn opt_float(db: &'static str, json: &'static str) -> Self {
        Self {
            db,
            json,
            kind: Kind::OptFloat,
        }
    }

    pub const fn timestamp(db: &'static str, json: &'static str) -> Self {
        Self {
            db,
            json,
            kind: Kind::Timestamp,
        }
    }

    pub const fn opt_timestamp(db: &'static str, json: &'static str) -> Self {
        Self {
            db,
            json,
            kind: Kind::OptTimestamp,
        }
    }
}

/// Cách xoá một bản ghi.
#[derive(Debug, Clone, Copy)]
pub enum Deletion {
    /// Bảng không có cột nào để đánh dấu — xoá thật.
    Hard,
    /// Đặt `deleted_at = now()`.
    Timestamp,
    /// Đặt cột `status = 'INACTIVE'`.
    Status,
}

/// Định nghĩa một bảng có thể CRUD.
///
/// `select` là danh sách biểu thức SQL **viết tay**, phải sinh đúng thứ tự cột
/// trong `fields`. `deleted_at` cho biết bảng có cột `deleted_at` hay không; mọi
/// truy vấn lọc `deleted_at IS NULL` chỉ khi cờ này bật.
pub struct Table {
    pub name: &'static str,
    pub select: &'static str,
    pub order: &'static str,
    pub fields: &'static [Field],
    /// Cột được phép ghi. `id`, `created_at`, `tenant_id` không bao giờ ở đây.
    pub writable: &'static [&'static str],
    /// Cột dùng cho `?q=` (ILIKE). Rỗng = không hỗ trợ tìm.
    pub search: &'static [&'static str],
    pub deleted_at: bool,
    pub deletion: Deletion,
    /// Có `updated_at` để tự cập nhật khi ghi hay không.
    pub updated_at: bool,
}

impl Table {
    pub fn field(&self, db: &str) -> Option<&Field> {
        self.fields.iter().find(|field| field.db == db)
    }

    fn active_clause(&self) -> &'static str {
        if self.deleted_at {
            "deleted_at IS NULL"
        } else {
            "TRUE"
        }
    }

    /// SELECT ... FROM ... (không WHERE), dùng cho detail/create RETURNING.
    pub fn select_sql(&self) -> String {
        format!("SELECT {} FROM {}", self.select, self.name)
    }
}

fn row_to_json(row: &PgRow, table: &Table) -> Result<Value, ApiError> {
    let mut map = Map::new();

    for field in table.fields {
        let value = match field.kind {
            Kind::Text => Value::String(decode::<String>(row, field.db)?),
            Kind::OptText => match decode::<Option<String>>(row, field.db)? {
                Some(value) => Value::String(value),
                None => Value::Null,
            },
            Kind::Int => Value::from(i64::from(decode::<DbInt>(row, field.db)?)),
            Kind::OptInt => match decode::<Option<DbInt>>(row, field.db)? {
                Some(value) => Value::from(i64::from(value)),
                None => Value::Null,
            },
            Kind::Float => Value::from(decode::<f64>(row, field.db)?),
            Kind::OptFloat => match decode::<Option<f64>>(row, field.db)? {
                Some(value) => Value::from(value),
                None => Value::Null,
            },
            Kind::Timestamp => Value::String(decode::<DbTime>(row, field.db)?.to_rfc3339()),
            Kind::OptTimestamp => match decode::<Option<DbTime>>(row, field.db)? {
                Some(value) => Value::String(value.to_rfc3339()),
                None => Value::Null,
            },
        };

        map.insert(field.json.to_string(), value);
    }

    Ok(Value::Object(map))
}

fn decode<T>(row: &PgRow, column: &str) -> Result<T, ApiError>
where
    T: for<'r> sqlx::Decode<'r, Postgres> + sqlx::Type<Postgres>,
{
    row.try_get(column)
        .map_err(|error| ApiError::Internal(format!("column {column}: {error}")))
}

/// Dữ liệu đầu vào đã lọc theo whitelist.
pub struct Payload {
    pub columns: Vec<&'static str>,
    pub values: Vec<Value>,
}

impl Payload {
    /// Lọc body theo `table.writable`. Bỏ qua field ngoài whitelist để client
    /// không ghi được `tenant_id`, `id` hay cột hệ thống.
    pub fn from_body(table: &Table, body: &Map<String, Value>) -> Result<Self, ApiError> {
        let mut columns = Vec::new();
        let mut values = Vec::new();

        for (key, value) in body {
            let Some(field) = table
                .fields
                .iter()
                .find(|field| field.json == key || field.db == key)
            else {
                continue;
            };
            if !table.writable.contains(&field.db) {
                continue;
            }
            if value.is_null() && !field.kind.is_optional() {
                continue;
            }

            columns.push(field.db);
            values.push(value.clone());
        }

        if columns.is_empty() {
            return Err(ApiError::BadRequest(
                "Không có field hợp lệ để cập nhật.".to_string(),
            ));
        }

        Ok(Self { columns, values })
    }
}

fn bind<'q>(
    query: sqlx::query::Query<'q, Postgres, sqlx::postgres::PgArguments>,
    value: &'q Value,
) -> sqlx::query::Query<'q, Postgres, sqlx::postgres::PgArguments> {
    match value {
        Value::Null => query.bind(None::<String>),
        Value::Bool(flag) => query.bind(*flag),
        Value::Number(number) => {
            if let Some(int) = number.as_i64() {
                query.bind(int)
            } else {
                query.bind(number.as_f64().unwrap_or_default())
            }
        }
        Value::String(text) => query.bind(text.clone()),
        other => query.bind(other.to_string()),
    }
}

fn bind_scalar<'q>(
    query: sqlx::query::QueryScalar<'q, Postgres, i64, sqlx::postgres::PgArguments>,
    value: &'q Value,
) -> sqlx::query::QueryScalar<'q, Postgres, i64, sqlx::postgres::PgArguments> {
    match value {
        Value::Null => query.bind(None::<String>),
        Value::Bool(flag) => query.bind(*flag),
        Value::Number(number) => {
            if let Some(int) = number.as_i64() {
                query.bind(int)
            } else {
                query.bind(number.as_f64().unwrap_or_default())
            }
        }
        Value::String(text) => query.bind(text.clone()),
        other => query.bind(other.to_string()),
    }
}

/// `SELECT ... WHERE ... ORDER BY ... LIMIT/OFFSET` + tổng số dòng.
pub async fn list(
    tx: &mut Transaction<'static, Postgres>,
    table: &Table,
    search: Option<&str>,
    status: Option<&str>,
    limit: i64,
    offset: i64,
) -> Result<(Vec<Value>, i64), ApiError> {
    let mut clauses: Vec<String> = vec![table.active_clause().to_string()];
    let mut binds: Vec<Value> = Vec::new();

    if let Some(term) = search.map(str::trim).filter(|term| !term.is_empty()) {
        if !table.search.is_empty() {
            let parts: Vec<String> = table
                .search
                .iter()
                .map(|column| format!("{column} ILIKE ${}", binds.len() + 1))
                .collect();
            clauses.push(format!("({})", parts.join(" OR ")));
            binds.push(Value::String(format!("%{term}%")));
        }
    }

    if let Some(status) = status.map(str::trim).filter(|value| !value.is_empty()) {
        if table.field("status").is_some() {
            clauses.push(format!("status = ${}", binds.len() + 1));
            binds.push(Value::String(status.to_string()));
        }
    }

    let where_sql = format!(" WHERE {}", clauses.join(" AND "));

    let count_sql = format!("SELECT count(*) FROM {}{where_sql}", table.name);
    let mut count_query = sqlx::query_scalar::<_, i64>(&count_sql);
    for value in &binds {
        count_query = bind_scalar(count_query, value);
    }
    let total = count_query.fetch_one(&mut **tx).await?;

    let sql = format!(
        "{} {where_sql} ORDER BY {} LIMIT ${} OFFSET ${}",
        table.select_sql(),
        table.order,
        binds.len() + 1,
        binds.len() + 2,
    );
    let mut query = sqlx::query(&sql);
    for value in &binds {
        query = bind(query, value);
    }
    let rows = query
        .bind(limit.clamp(1, 500))
        .bind(offset.max(0))
        .fetch_all(&mut **tx)
        .await?;

    let items = rows
        .iter()
        .map(|row| row_to_json(row, table))
        .collect::<Result<Vec<_>, _>>()?;

    Ok((items, total))
}

pub async fn find(
    tx: &mut Transaction<'static, Postgres>,
    table: &Table,
    id: &str,
) -> Result<Option<Value>, ApiError> {
    let sql = format!(
        "{} WHERE id = $1 AND {}",
        table.select_sql(),
        table.active_clause()
    );
    let row = sqlx::query(&sql).bind(id).fetch_optional(&mut **tx).await?;

    match row {
        Some(row) => Ok(Some(row_to_json(&row, table)?)),
        None => Ok(None),
    }
}

pub async fn create(
    tx: &mut Transaction<'static, Postgres>,
    table: &Table,
    payload: &Payload,
) -> Result<Value, ApiError> {
    let mut columns = payload.columns.join(", ");
    let mut placeholders: Vec<String> = (1..=payload.columns.len())
        .map(|index| format!("${index}"))
        .collect();

    // Prisma sinh `id` (`@default(uuid())`) và `updatedAt` (`@updatedAt`) ở
    // **client**, nên DB không có DEFAULT cho chúng và cả hai là NOT NULL. Thiếu
    // một trong hai ⇒ `INSERT` trả 500 dù schema hợp lệ. Ở đây sinh `id` bằng
    // `gen_random_uuid()` (có sẵn từ PostgreSQL 13) và đặt `updated_at = now()`
    // cho bảng có cột đó.
    if !columns.split(',').any(|part| part.trim() == "id") {
        if columns.is_empty() {
            columns = "id".to_string();
        } else {
            columns.push_str(", id");
        }
        placeholders.push("gen_random_uuid()".to_string());
    }
    if table.updated_at {
        let has_updated = columns.split(',').any(|part| part.trim() == "updated_at");
        if !has_updated {
            columns.push_str(", updated_at");
            placeholders.push("now()".to_string());
        }
    }

    let sql = format!(
        "INSERT INTO {} ({columns}) VALUES ({}) RETURNING {}",
        table.name,
        placeholders.join(", "),
        table.select,
    );

    let mut query = sqlx::query(&sql);
    for value in &payload.values {
        query = bind(query, value);
    }

    let row = query
        .fetch_one(&mut **tx)
        .await
        .map_err(map_unique_violation)?;

    row_to_json(&row, table)
}

pub async fn update(
    tx: &mut Transaction<'static, Postgres>,
    table: &Table,
    id: &str,
    payload: &Payload,
) -> Result<Option<Value>, ApiError> {
    let mut assignments: Vec<String> = payload
        .columns
        .iter()
        .enumerate()
        .map(|(index, column)| format!("{column} = ${}", index + 1))
        .collect();
    if table.updated_at {
        assignments.push("updated_at = now()".to_string());
    }

    let sql = format!(
        "UPDATE {} SET {} WHERE id = ${} AND {} RETURNING {}",
        table.name,
        assignments.join(", "),
        payload.columns.len() + 1,
        table.active_clause(),
        table.select,
    );

    let mut query = sqlx::query(&sql);
    for value in &payload.values {
        query = bind(query, value);
    }

    let row = query
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(map_unique_violation)?;

    match row {
        Some(row) => Ok(Some(row_to_json(&row, table)?)),
        None => Ok(None),
    }
}

/// Xoá theo `table.deletion`, trả bản ghi sau khi ghi (hoặc `None` nếu không
/// tìm thấy). Với soft-delete, bản ghi vẫn đọc được qua `RETURNING` dù sau đó
/// bị lọc khỏi `find`.
pub async fn delete(
    tx: &mut Transaction<'static, Postgres>,
    table: &Table,
    id: &str,
) -> Result<Option<Value>, ApiError> {
    let sql = match table.deletion {
        Deletion::Hard => format!(
            "DELETE FROM {} WHERE id = $1 RETURNING {}",
            table.name, table.select
        ),
        Deletion::Timestamp => format!(
            "UPDATE {} SET deleted_at = now() WHERE id = $1 AND {} RETURNING {}",
            table.name,
            table.active_clause(),
            table.select,
        ),
        Deletion::Status => format!(
            "UPDATE {} SET status = 'INACTIVE' WHERE id = $1 AND {} RETURNING {}",
            table.name,
            table.active_clause(),
            table.select,
        ),
    };

    let row = sqlx::query(&sql).bind(id).fetch_optional(&mut **tx).await?;

    match row {
        Some(row) => Ok(Some(row_to_json(&row, table)?)),
        None => Ok(None),
    }
}

fn map_unique_violation(error: sqlx::Error) -> ApiError {
    match &error {
        sqlx::Error::Database(database) if database.code().as_deref() == Some("23505") => {
            ApiError::Conflict("Giá trị đã tồn tại, cần duy nhất.".to_string())
        }
        _ => ApiError::Database(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static STATUS_TABLE: Table = Table {
        name: "demo",
        select: "id, name",
        order: "name ASC",
        fields: &[Field::text("id", "id"), Field::text("name", "name")],
        writable: &["name"],
        search: &["name"],
        deleted_at: false,
        deletion: Deletion::Status,
        updated_at: true,
    };

    static TIMESTAMP_TABLE: Table = Table {
        name: "products",
        select: "id, name",
        order: "name ASC",
        fields: &[Field::text("id", "id"), Field::text("name", "name")],
        writable: &["name"],
        search: &["name"],
        deleted_at: true,
        deletion: Deletion::Timestamp,
        updated_at: true,
    };

    fn body(json: &str) -> Map<String, Value> {
        serde_json::from_str::<Value>(json)
            .expect("json")
            .as_object()
            .cloned()
            .expect("object")
    }

    #[test]
    fn payload_drops_columns_outside_whitelist() {
        let payload = Payload::from_body(
            &STATUS_TABLE,
            &body(r#"{"name":"Kho 1","id":"hack","tenantId":"other"}"#),
        )
        .expect("payload");

        assert_eq!(payload.columns, vec!["name"]);
        assert_eq!(payload.values, vec![Value::String("Kho 1".to_string())]);
    }

    #[test]
    fn payload_accepts_db_or_json_column_name() {
        let payload = Payload::from_body(&STATUS_TABLE, &body(r#"{"name":"Kho 2"}"#)).expect("ok");
        assert_eq!(payload.columns, vec!["name"]);
    }

    #[test]
    fn empty_payload_is_rejected() {
        assert!(Payload::from_body(&STATUS_TABLE, &body("{}")).is_err());
        assert!(Payload::from_body(&STATUS_TABLE, &body(r#"{"unknown":1}"#)).is_err());
    }

    /// Bảng không có `deleted_at` (bins, inventory) phải dùng `TRUE`, nếu không
    /// mọi câu SELECT sẽ lỗi `column deleted_at does not exist`.
    #[test]
    fn active_clause_depends_on_column_presence() {
        assert_eq!(STATUS_TABLE.active_clause(), "TRUE");
        assert_eq!(TIMESTAMP_TABLE.active_clause(), "deleted_at IS NULL");
    }

    #[test]
    fn select_sql_is_deterministic() {
        assert_eq!(STATUS_TABLE.select_sql(), "SELECT id, name FROM demo");
    }

    #[test]
    fn non_unique_database_errors_stay_database_errors() {
        let error = map_unique_violation(sqlx::Error::RowNotFound);
        assert!(matches!(error, ApiError::Database(_)));
    }
}
