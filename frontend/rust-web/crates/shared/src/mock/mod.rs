//! Kho dữ liệu mock cho bản Leptos.
//!
//! AGENTS §3: `mock` là mặc định, không gọi mạng. Kho này là **backend mini
//! trong trình duyệt**: cùng route `/api/v1/*`, cùng envelope `{data, meta}`,
//! lưu `localStorage`, có `reset()` và bật được trạng thái lỗi/rỗng để kiểm UI.
//!
//! Không dùng `HashMap` cho collection vì cần thứ tự ổn định khi seed và khi
//! so snapshot trong test.

pub mod router;
pub mod seed;

pub use router::dispatch;

use std::collections::BTreeMap;

use gloo_storage::{LocalStorage, Storage};
use serde_json::{json, Map, Value};

use crate::auth::Portal;

/// Chế độ mô phỏng. Đổi bằng `localStorage["smartlogi_mock_mode"]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Dữ liệu bình thường.
    Data,
    /// Mọi danh sách rỗng — kiểm trạng thái "Chưa có dữ liệu".
    Empty,
    /// Mọi request trả 500 — kiểm trạng thái lỗi và nút thử lại.
    Error,
}

impl Mode {
    pub fn read() -> Self {
        match LocalStorage::get::<String>(MODE_KEY).as_deref() {
            Ok("empty") => Self::Empty,
            Ok("error") => Self::Error,
            _ => Self::Data,
        }
    }

    pub fn write(self) {
        let value = match self {
            Self::Data => "data",
            Self::Empty => "empty",
            Self::Error => "error",
        };
        let _ = LocalStorage::set(MODE_KEY, value);
    }
}

const MODE_KEY: &str = "smartlogi_mock_mode";

/// Thời điểm hiện tại dạng ISO 8601.
///
/// Trên wasm lấy từ `Date`; trên host (test) trả mốc cố định để test tất định.
pub fn now_iso() -> String {
    // `js_sys`/`Date` không có trong dependency; dùng `wasm_bindgen` với
    // `js_sys` sẽ phải thêm crate. Thay vào đó lấy từ `Date.now()` qua
    // `web_sys::window().performance()` không đủ, nên dùng mốc do backend
    // trả về: mock chỉ cần thời gian tăng dần, không cần đúng tuyệt đối.
    thread_local! {
        static TICK: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }

    let tick = TICK.with(|cell| {
        let value = cell.get() + 1;
        cell.set(value);
        value
    });

    format!(
        "2026-12-05T09:{:02}:{:02}.000Z",
        (tick / 60) % 60,
        tick % 60
    )
}

/// Toàn bộ dữ liệu mock: tên collection → mảng bản ghi.
#[derive(Debug, Clone, Default)]
pub struct Store {
    collections: BTreeMap<String, Vec<Value>>,
}

impl Store {
    pub fn seeded() -> Self {
        let mut collections: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        seed::populate(&mut collections);
        Self { collections }
    }

    pub fn collection(&self, name: &str) -> &[Value] {
        self.collections.get(name).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn collection_mut(&mut self, name: &str) -> &mut Vec<Value> {
        self.collections.entry(name.to_string()).or_default()
    }

    pub fn replace(&mut self, name: &str, rows: Vec<Value>) {
        self.collections.insert(name.to_string(), rows);
    }

    pub fn find(&self, name: &str, id: &str) -> Option<Value> {
        self.collection(name)
            .iter()
            .find(|row| row.get("id").and_then(Value::as_str) == Some(id))
            .cloned()
    }

    pub fn insert(&mut self, name: &str, row: Value) {
        self.collection_mut(name).insert(0, row);
    }

    /// Cập nhật các field có trong `patch`, trả bản ghi sau khi sửa.
    pub fn update(&mut self, name: &str, id: &str, patch: &Map<String, Value>) -> Option<Value> {
        let rows = self.collection_mut(name);
        let row = rows
            .iter_mut()
            .find(|row| row.get("id").and_then(Value::as_str) == Some(id))?;
        let object = row.as_object_mut()?;
        for (key, value) in patch {
            object.insert(key.clone(), value.clone());
        }
        object.insert("updatedAt".to_string(), Value::String(now_iso()));
        Some(row.clone())
    }

    pub fn remove(&mut self, name: &str, id: &str) -> Option<Value> {
        let rows = self.collection_mut(name);
        let index = rows
            .iter()
            .position(|row| row.get("id").and_then(Value::as_str) == Some(id))?;
        Some(rows.remove(index))
    }

    /// Xoá mềm: đặt `status = INACTIVE` (hoặc `deletedAt`).
    pub fn soft_remove(&mut self, name: &str, id: &str, field: &str) -> Option<Value> {
        let value = if field == "status" {
            Value::String("INACTIVE".to_string())
        } else {
            Value::String(now_iso())
        };
        let mut patch = Map::new();
        patch.insert(field.to_string(), value);
        self.update(name, id, &patch)
    }
}

// ---------------------------------------------------------------------------
// Lọc, tìm, sắp xếp, phân trang — thuần hàm để test được không cần DOM.
// ---------------------------------------------------------------------------

/// Tham số danh sách đọc từ query string.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListQuery {
    pub page: usize,
    pub limit: usize,
    pub status: String,
    pub search: String,
    pub category: String,
}

impl ListQuery {
    pub fn parse(query: &str) -> Self {
        let mut list = Self {
            page: 1,
            limit: 20,
            ..Default::default()
        };

        for pair in query.split('&').filter(|pair| !pair.is_empty()) {
            let mut parts = pair.splitn(2, '=');
            let key = parts.next().unwrap_or_default();
            let raw = parts.next().unwrap_or_default();
            let value = percent_decode(raw);

            match key {
                "page" => list.page = value.parse().unwrap_or(1).max(1),
                "limit" => list.limit = value.parse().unwrap_or(20).clamp(1, 200),
                "status" => list.status = value,
                "category" => list.category = value,
                "search" | "q" => list.search = value,
                _ => {}
            }
        }

        list
    }
}

/// Giải mã `%xx` và `+`. Không kéo crate mới; query string chỉ có ASCII và
/// chữ tiếng Việt đã được encode.
fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;

    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                output.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or_default();
                match u8::from_str_radix(hex, 16) {
                    Ok(byte) => {
                        output.push(byte);
                        index += 3;
                    }
                    Err(_) => {
                        output.push(bytes[index]);
                        index += 1;
                    }
                }
            }
            byte => {
                output.push(byte);
                index += 1;
            }
        }
    }

    String::from_utf8_lossy(&output).to_string()
}

/// Áp `status`, `search`, sắp xếp mới nhất trước, rồi cắt trang.
///
/// Trả `(items, total)` với `total` là số dòng **sau lọc** — đúng như Nest đếm
/// trên `where`, không phải tổng bảng.
pub fn query(rows: &[Value], params: &ListQuery) -> (Vec<Value>, usize) {
    let term = params.search.trim().to_lowercase();
    let status = params.status.trim();

    let mut filtered: Vec<Value> = rows
        .iter()
        // Bản ghi đã xoá mềm (`deletedAt` có giá trị) không còn trong danh sách,
        // đúng như `WHERE deleted_at IS NULL` của backend.
        .filter(|row| {
            row.get("deletedAt")
                .and_then(Value::as_str)
                .map(str::is_empty)
                .unwrap_or(true)
        })
        .filter(|row| {
            status.is_empty() || row.get("status").and_then(Value::as_str) == Some(status)
        })
        .filter(|row| {
            if term.is_empty() {
                return true;
            }
            // Tìm trên mọi field chuỗi cấp 1 — đủ cho các cột FE hiển thị.
            row.as_object()
                .map(|object| {
                    object.values().any(|value| match value {
                        Value::String(text) => text.to_lowercase().contains(&term),
                        _ => false,
                    })
                })
                .unwrap_or(false)
        })
        .cloned()
        .collect();

    // `createdAt` mới nhất trước; bản ghi không có thì giữ nguyên thứ tự seed.
    filtered.sort_by(|left, right| {
        let left_at = left.get("createdAt").and_then(Value::as_str).unwrap_or("");
        let right_at = right.get("createdAt").and_then(Value::as_str).unwrap_or("");
        right_at.cmp(left_at)
    });

    let total = filtered.len();
    let start = (params.page - 1) * params.limit;
    let items = filtered
        .into_iter()
        .skip(start)
        .take(params.limit)
        .collect();

    (items, total)
}

/// Envelope danh sách giống Nest.
pub fn page_envelope(items: Vec<Value>, total: usize, params: &ListQuery) -> Value {
    let limit = params.limit.max(1);
    let total_pages = total.div_ceil(limit);
    json!({
        "data": items,
        "meta": {
            "total": total,
            "page": params.page,
            "limit": limit,
            "totalPages": total_pages,
        },
    })
}

// ---------------------------------------------------------------------------
// Lưu trữ
// ---------------------------------------------------------------------------

/// Kho của app tài xế dùng **chung** seed với tenant: dữ liệu chuyến, điểm dừng,
/// chi phí, SOS là cùng một hệ thống. Dùng key riêng của driver thì tài xế đăng
/// nhập vào sẽ thấy kho rỗng khác với portal vận hành — sai với thực tế.
fn storage_key(portal: Portal) -> String {
    let portal = if portal == Portal::Driver {
        Portal::Tenant
    } else {
        portal
    };
    format!("smartlogi_mock_db_{}", portal.token_key())
}

/// Đọc kho của portal; chưa có hoặc hỏng ⇒ seed mới.
pub fn load(portal: Portal) -> Store {
    let raw: Option<String> = LocalStorage::get(storage_key(portal)).ok();
    let Some(raw) = raw else {
        return Store::seeded();
    };

    let Ok(parsed) = serde_json::from_str::<Value>(&raw) else {
        return Store::seeded();
    };
    let Some(object) = parsed.as_object() else {
        return Store::seeded();
    };

    let mut collections = BTreeMap::new();
    for (name, value) in object {
        if let Some(rows) = value.as_array() {
            collections.insert(name.clone(), rows.clone());
        }
    }

    let mut store = Store { collections };
    seed::ensure_missing(&mut store);
    store
}

pub fn save(portal: Portal, store: &Store) {
    let mut object = Map::new();
    for (name, rows) in &store.collections {
        object.insert(name.clone(), Value::Array(rows.clone()));
    }
    // Lỗi storage (chế độ riêng tư, hết quota) bị bỏ qua có chủ đích: dữ liệu
    // mất khi tải lại nhưng trang vẫn dùng được trong phiên hiện tại.
    let _ = LocalStorage::set(storage_key(portal), Value::Object(object).to_string());
}

/// Trả kho về dữ liệu seed và xoá chế độ mô phỏng.
pub fn reset(portal: Portal) {
    LocalStorage::delete(storage_key(portal));
    LocalStorage::delete(MODE_KEY);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, status: &str, name: &str, created: &str) -> Value {
        json!({ "id": id, "status": status, "name": name, "createdAt": created })
    }

    #[test]
    fn query_filters_status_and_paginates() {
        let rows = vec![
            row("1", "NEW", "Đơn A", "2026-12-01T00:00:00Z"),
            row("2", "DELIVERED", "Đơn B", "2026-12-03T00:00:00Z"),
            row("3", "NEW", "Đơn C", "2026-12-02T00:00:00Z"),
        ];
        let params = ListQuery {
            page: 1,
            limit: 1,
            status: "NEW".to_string(),
            search: String::new(),
            category: String::new(),
        };

        let (items, total) = query(&rows, &params);
        assert_eq!(total, 2);
        assert_eq!(items.len(), 1);
        // Sắp mới nhất trước: Đơn C (02/12) đứng trên Đơn A (01/12).
        assert_eq!(items[0].get("id").and_then(Value::as_str), Some("3"));
    }

    #[test]
    fn query_search_is_case_insensitive_and_accent_preserving() {
        let rows = vec![row("1", "NEW", "Nguyễn Thị Lan", "2026-12-01T00:00:00Z")];
        let params = ListQuery {
            page: 1,
            limit: 20,
            status: String::new(),
            search: "nguyễn".to_string(),
            category: String::new(),
        };

        let (items, total) = query(&rows, &params);
        assert_eq!(total, 1);
        assert_eq!(items.len(), 1);
    }

    #[test]
    fn query_reports_total_after_filter_not_whole_table() {
        let rows: Vec<Value> = (0..50)
            .map(|index| row(&index.to_string(), "NEW", "x", "2026-12-01T00:00:00Z"))
            .collect();
        let params = ListQuery {
            page: 1,
            limit: 20,
            status: "NEW".to_string(),
            search: String::new(),
            category: String::new(),
        };

        let (items, total) = query(&rows, &params);
        assert_eq!(total, 50);
        assert_eq!(items.len(), 20);
    }

    #[test]
    fn soft_deleted_rows_disappear_from_the_list() {
        let mut rows = vec![row("1", "ACTIVE", "A", "2026-12-01T00:00:00Z")];
        rows.push(json!({
            "id": "2",
            "status": "ACTIVE",
            "name": "B",
            "createdAt": "2026-12-02T00:00:00Z",
            "deletedAt": "2026-12-03T00:00:00Z",
        }));

        let params = ListQuery {
            page: 1,
            limit: 20,
            ..Default::default()
        };
        let (items, total) = query(&rows, &params);
        assert_eq!(total, 1);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["id"], "1");
    }

    #[test]
    fn empty_page_has_zero_total_pages() {
        let value = page_envelope(Vec::new(), 0, &ListQuery::default());
        assert_eq!(value["meta"]["totalPages"], 0);
        assert_eq!(value["meta"]["total"], 0);
    }

    #[test]
    fn list_query_parses_and_clamps() {
        let params = ListQuery::parse("page=3&limit=999&status=NEW&search=%C4%90%C6%A1n");
        assert_eq!(params.page, 3);
        assert_eq!(params.limit, 200);
        assert_eq!(params.status, "NEW");
        assert_eq!(params.search, "Đơn");
    }

    #[test]
    fn list_query_ignores_garbage() {
        // Giá trị rác rơi về mặc định (1, 20), không phải 0 — limit 0 sẽ chia
        // cho 0 khi tính số trang.
        let params = ListQuery::parse("page=abc&limit=-5&unknown=1");
        assert_eq!(params.page, 1);
        assert_eq!(params.limit, 20);
    }

    #[test]
    fn store_update_and_remove_keep_other_rows() {
        let mut store = Store::seeded();
        let first = store.collection("orders")[0].clone();
        let id = first
            .get("id")
            .and_then(Value::as_str)
            .expect("id")
            .to_string();

        let mut patch = Map::new();
        patch.insert("status".to_string(), Value::String("PACKED".to_string()));
        let updated = store.update("orders", &id, &patch).expect("updated");
        assert_eq!(
            updated.get("status").and_then(Value::as_str),
            Some("PACKED")
        );

        let before = store.collection("orders").len();
        assert!(store.remove("orders", &id).is_some());
        assert_eq!(store.collection("orders").len(), before - 1);
    }

    #[test]
    fn store_find_returns_none_for_unknown_id() {
        let store = Store::seeded();
        assert!(store.find("orders", "khong-ton-tai").is_none());
    }

    #[test]
    fn seeded_store_has_every_collection_the_portal_reads() {
        let store = Store::seeded();
        for name in [
            "orders",
            "users",
            "roles",
            "branches",
            "warehouses",
            "products",
            "inventory",
            "cycle_counts",
            "adjustments",
            "pack_logs",
            "equipment_logs",
            "api_keys",
            "trips",
            "vehicles",
            "drivers",
            "returns",
            "notifications",
            "invoices",
            "feature_flags",
            "audit_logs",
            "sos",
            "expenses",
            "tasks",
            "waves",
            "geofences",
            "clients",
            "plans",
        ] {
            assert!(
                !store.collection(name).is_empty(),
                "seed thiếu collection {name}"
            );
        }
    }
}
