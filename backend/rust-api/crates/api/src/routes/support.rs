//! Tiện ích dùng chung cho các module route đã port.
//!
//! Lý do có file này: mọi handler phải (1) lấy transaction tenant từ `TenantTx`,
//! (2) trả envelope `{data, meta}` giống Nest, (3) đọc timestamp ISO và
//! (4) bind tham số thay vì nối chuỗi. Viết lại ở từng module là mầm lệch.

use axum::Json;
use chrono::{DateTime, Utc};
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

pub fn iso(value: DateTime<Utc>) -> Value {
    Value::String(value.to_rfc3339())
}

pub fn opt_iso(value: Option<DateTime<Utc>>) -> Value {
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
