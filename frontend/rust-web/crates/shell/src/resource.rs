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

//! Trang danh sách dùng chung cho các module chưa có UI riêng.
//!
//! Mục tiêu: 92 trang còn lại không phải copy-paste 4 trạng thái, phân trang
//! và tìm kiếm mỗi trang một lần. Trang chỉ khai **cấu hình cột**; phần tải
//! dữ liệu, lỗi, rỗng, lọc và phân trang nằm ở đây.
//!
//! Không dùng cho trang có luồng đặc biệt (orders, dashboard, login) — các
//! trang đó giữ component riêng vì có state machine/chi tiết riêng.

use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::use_location;
use serde_json::{Map, Value};
use std::sync::Arc;

use shared::api;
use shared::auth::Portal;
use shared::format::{format_currency, format_date, format_datetime, format_number};
use ui::{
    Button, ButtonVariant, Column, ConfirmDialog, DataTable, DefinitionList, Drawer, EmptyState,
    ErrorState, LoadingRows, PageBar, PaginationInfo, Panel, PartialBanner, SearchInput,
    SegmentedFilter, StatusLabel, StatusTone,
};

/// Cách trình bày danh sách — chọn theo chế độ ĐỌC của trang.
///
/// - `Table`: bảng sổ (mặc định) cho trang nhiều cột.
/// - `Rows`: danh sách dòng hai tầng cho dữ liệu ít cột (thông báo, chuyến).
/// - `Board`: cột theo trạng thái cho luồng có bước (wave, control tower).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Presentation {
    #[default]
    Table,
    Rows,
    Board,
}

/// Cách đọc và định dạng một cột từ JSON backend.
#[derive(Debug, Clone, Copy)]
pub enum Cell {
    Text(&'static str),
    Mono(&'static str),
    Currency(&'static str),
    Number(&'static str),
    Date(&'static str),
    DateTime(&'static str),
    Bool(&'static str),
    /// Mã liệt kê của backend (transactionType, taskType, zoneType, channel…):
    /// dịch sang nhãn tiếng Việt bằng `shared::format::code_label`.
    Code(&'static str),
}

/// Đọc field theo đường dẫn `a.b.c`. Trả `None` nếu thiếu bất kỳ mắt nào.
///
/// API lồng quan hệ (Prisma `include`) trả `product.sku`, `assignee.fullName`
/// hay `inventory.product.sku`, nên cột đọc thẳng key phẳng sẽ luôn trống.
fn lookup<'a>(row: &'a Value, path: &str) -> Option<&'a Value> {
    let mut current = row;
    for segment in path.split('.') {
        current = current.get(segment)?;
    }
    Some(current)
}

impl Cell {
    pub fn key(self) -> &'static str {
        match self {
            Self::Text(key)
            | Self::Mono(key)
            | Self::Currency(key)
            | Self::Number(key)
            | Self::Date(key)
            | Self::DateTime(key)
            | Self::Bool(key)
            | Self::Code(key) => key,
        }
    }

    fn value(self, row: &Value) -> String {
        let raw = lookup(row, self.key());
        let text = raw
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| raw.and_then(Value::as_f64).map(|value| value.to_string()))
            .unwrap_or_default();

        match self {
            Self::Currency(_) => format_currency(raw.and_then(Value::as_f64).unwrap_or(0.0)),
            Self::Number(_) => format_number(raw.and_then(Value::as_f64).unwrap_or(0.0)),
            Self::Date(_) => format_date(&text),
            Self::DateTime(_) => format_datetime(&text),
            Self::Code(_) => shared::format::code_label(&text),
            Self::Text(_) | Self::Mono(_) => text,
            Self::Bool(_) => {
                if raw.and_then(Value::as_bool) == Some(true) {
                    "Có".to_string()
                } else {
                    "Không".to_string()
                }
            }
        }
    }
}

/// Một cột: nhãn + cách đọc, cột phụ có thể ẩn ở mobile.
#[derive(Debug, Clone, Copy)]
pub struct ColumnDef {
    pub label: &'static str,
    pub cell: Cell,
    pub class: &'static str,
}

impl ColumnDef {
    pub const fn new(label: &'static str, cell: Cell) -> Self {
        Self {
            label,
            cell,
            class: "",
        }
    }

    /// Ẩn dưới `sm` — dùng cho cột phụ để bảng vừa 420px.
    pub const fn compact(mut self) -> Self {
        self.class = "hidden sm:table-cell";
        self
    }

    /// Ẩn dưới `xl` (1280px) — cột ít quan trọng nhất. Giữ bảng vừa màn
    /// laptop hẹp (1024–1279px) mà không phải cuộn ngang.
    pub const fn least(mut self) -> Self {
        self.class = "hidden xl:table-cell";
        self
    }
}

/// Chuyển `ColumnDef` sang cột `DataTable`, gộp class ẩn responsive với căn
/// phải cho số/ngày. `DataTable` áp class này cho cả `<th>` và `<td>`.
fn table_column(column: &ColumnDef) -> Column {
    let align = matches!(
        column.cell,
        Cell::Currency(_) | Cell::Number(_) | Cell::Date(_) | Cell::DateTime(_)
    );
    let hide = if column.class.contains("xl") {
        "hidden xl:table-cell"
    } else if column.class.contains("lg") {
        "hidden lg:table-cell"
    } else if column.class.contains("sm") {
        "hidden sm:table-cell"
    } else {
        ""
    };
    let class = match (hide, align) {
        ("", false) => "",
        ("", true) => "text-right tabular-nums",
        ("hidden sm:table-cell", false) => "hidden sm:table-cell",
        ("hidden sm:table-cell", true) => "hidden sm:table-cell text-right tabular-nums",
        ("hidden lg:table-cell", false) => "hidden lg:table-cell",
        ("hidden xl:table-cell", false) => "hidden xl:table-cell",
        ("hidden xl:table-cell", true) => "hidden xl:table-cell text-right tabular-nums",
        _ => "hidden lg:table-cell text-right tabular-nums",
    };
    Column {
        label: column.label,
        class,
    }
}

/// Kiểu ô nhập trong form tạo/sửa.
#[derive(Debug, Clone, Copy)]
pub enum FieldKind {
    Text,
    Password,
    Number,
    Money,
    Date,
    Textarea,
    Bool,
    /// Chuỗi phân tách bằng dấu phẩy, gửi lên dạng mảng chuỗi.
    List,
    Select(&'static [(&'static str, &'static str)]),
}

/// Một trường của form CRUD. `required` chặn gửi khi để trống.
#[derive(Debug, Clone, Copy)]
pub struct FormField {
    pub label: &'static str,
    pub key: &'static str,
    pub kind: FieldKind,
    pub required: bool,
    pub placeholder: &'static str,
}

impl FormField {
    pub const fn text(
        label: &'static str,
        key: &'static str,
        required: bool,
        placeholder: &'static str,
    ) -> Self {
        Self {
            label,
            key,
            kind: FieldKind::Text,
            required,
            placeholder,
        }
    }

    pub const fn password(label: &'static str, key: &'static str) -> Self {
        Self {
            label,
            key,
            kind: FieldKind::Password,
            required: false,
            placeholder: "",
        }
    }

    pub const fn number(label: &'static str, key: &'static str, required: bool) -> Self {
        Self {
            label,
            key,
            kind: FieldKind::Number,
            required,
            placeholder: "",
        }
    }

    pub const fn money(label: &'static str, key: &'static str) -> Self {
        Self {
            label,
            key,
            kind: FieldKind::Money,
            required: false,
            placeholder: "",
        }
    }

    pub const fn date(label: &'static str, key: &'static str) -> Self {
        Self {
            label,
            key,
            kind: FieldKind::Date,
            required: false,
            placeholder: "",
        }
    }

    pub const fn textarea(label: &'static str, key: &'static str) -> Self {
        Self {
            label,
            key,
            kind: FieldKind::Textarea,
            required: false,
            placeholder: "",
        }
    }

    pub const fn boolean(label: &'static str, key: &'static str) -> Self {
        Self {
            label,
            key,
            kind: FieldKind::Bool,
            required: false,
            placeholder: "",
        }
    }

    pub const fn list(label: &'static str, key: &'static str, placeholder: &'static str) -> Self {
        Self {
            label,
            key,
            kind: FieldKind::List,
            required: false,
            placeholder,
        }
    }

    pub const fn select(
        label: &'static str,
        key: &'static str,
        required: bool,
        options: &'static [(&'static str, &'static str)],
    ) -> Self {
        Self {
            label,
            key,
            kind: FieldKind::Select(options),
            required,
            placeholder: "",
        }
    }
}

/// Hành vi ghi của một danh sách. Không khai `crud` thì trang chỉ đọc.
#[derive(Debug, Clone, Copy)]
pub struct CrudConfig {
    pub fields: &'static [FormField],
    /// Cho phép tạo mới bằng `POST {endpoint}`.
    pub create: bool,
    /// Cho phép sửa bằng `PATCH {endpoint}/{id}`.
    pub update: bool,
    /// Cho phép xoá bằng `{delete_method} {delete_path}`; mặc định `DELETE {endpoint}/{id}`.
    pub delete: bool,
    /// Đường dẫn xoá riêng, dùng `{id}`. Ví dụ `/warehouses/{id}/soft-delete`.
    pub delete_path: &'static str,
    /// Phương thức cho đường dẫn xoá riêng (`DELETE` mặc định, hoặc `PATCH` cho
    /// xoá mềm của backend).
    pub delete_method: &'static str,
    /// Nhãn nút tạo mới.
    pub create_label: &'static str,
    /// Quyền backend đòi cho thao tác ghi (`write: Permission::X` của
    /// `crud_routes!`). Rỗng = không lọc theo quyền (trang tự xử lý).
    ///
    /// Thiếu trường này thì vai trò chỉ có quyền đọc vẫn thấy nút Thêm/Sửa/Xoá
    /// rồi bấm vào nhận 403 — nút phải phản ánh quyền thật của phiên.
    pub write_permission: &'static str,
}

impl CrudConfig {
    pub const fn new(fields: &'static [FormField]) -> Self {
        Self {
            fields,
            create: true,
            update: true,
            delete: true,
            delete_path: "",
            delete_method: "DELETE",
            create_label: "Thêm mới",
            write_permission: "",
        }
    }

    pub const fn read_only(fields: &'static [FormField]) -> Self {
        Self {
            fields,
            create: false,
            update: false,
            delete: false,
            delete_path: "",
            delete_method: "DELETE",
            create_label: "",
            write_permission: "",
        }
    }

    pub const fn create_only(fields: &'static [FormField], label: &'static str) -> Self {
        Self {
            fields,
            create: true,
            update: false,
            delete: false,
            delete_path: "",
            delete_method: "DELETE",
            create_label: label,
            write_permission: "",
        }
    }

    pub const fn create_delete(fields: &'static [FormField], label: &'static str) -> Self {
        Self {
            fields,
            create: true,
            update: false,
            delete: true,
            delete_path: "",
            delete_method: "DELETE",
            create_label: label,
            write_permission: "",
        }
    }

    /// Khai quyền ghi để nút Thêm/Sửa/Xoá chỉ hiện khi phiên thật sự gọi được.
    pub const fn with_write_permission(mut self, permission: &'static str) -> Self {
        self.write_permission = permission;
        self
    }
}

fn form_default(field: FormField) -> Value {
    match field.kind {
        FieldKind::Bool => Value::Bool(false),
        FieldKind::Select(options) => Value::String(
            options
                .first()
                .map(|(value, _)| *value)
                .unwrap_or_default()
                .to_string(),
        ),
        _ => Value::String(String::new()),
    }
}

fn form_text(form: &Map<String, Value>, key: &str) -> String {
    match form.get(key) {
        Some(Value::String(value)) => value.clone(),
        Some(Value::Number(value)) => value.to_string(),
        Some(Value::Bool(value)) => value.to_string(),
        _ => String::new(),
    }
}

fn tone(value: &str) -> ui::StatusTone {
    // Trạng thái đơn phải cùng một màu ở mọi trang: trang Đơn hàng dùng
    // `order_status_tone`, trang danh sách chung không được định nghĩa lại.
    if matches!(
        value,
        "NEW"
            | "UNASSIGNED"
            | "PENDING_PICKUP"
            | "PICKING"
            | "PACKED"
            | "IN_TRANSIT"
            | "OUT_FOR_DELIVERY"
            | "DELIVERED"
            | "FAILED"
            | "RETURN_REQUESTED"
            | "RETURNED"
            | "CANCELLED"
    ) {
        return ui::order_status_tone(value);
    }

    match value {
        "ACTIVE" | "AVAILABLE" | "PAID" | "COMPLETED" | "APPROVED" | "OK" | "ENABLED"
        | "RECONCILED" => ui::StatusTone::Success,
        "PENDING" | "INSPECTED" | "SUBMITTED" | "PICKUP_SCHEDULED" | "PICKED_UP" | "LOW_STOCK"
        | "DRAFT" | "ALLOCATED" | "ACKNOWLEDGED" | "OPEN" | "SCHEDULED" | "PLANNED"
        | "ASSIGNED" | "STARTED" => ui::StatusTone::Warning,
        "IN_PROGRESS" | "DISPATCHED" | "PROCESSING" | "IN_USE" | "ON_TRIP" => ui::StatusTone::Info,
        "FAILED" | "REJECTED" | "RETURNED" | "OUT_OF_STOCK" | "SUSPENDED" | "OVERDUE"
        | "INACTIVE" | "OFFLINE" | "MAINTENANCE" | "VOID" | "ERROR" => ui::StatusTone::Danger,
        "RESOLVED" | "CHECKED_OUT" | "RECEIVED" | "REFUNDED" | "CLOSED" | "CONFIRMED"
        | "CONNECTED" | "ARRIVED" => ui::StatusTone::Success,
        _ => ui::StatusTone::Neutral,
    }
}

/// Nhãn tiếng Việt cho trạng thái; chưa khai thì viết lại từ mã.
pub fn status_label(status: &str) -> String {
    match status {
        "ACTIVE" => "Đang hoạt động",
        "INACTIVE" => "Ngừng hoạt động",
        "PENDING" => "Chờ xử lý",
        "APPROVED" => "Đã duyệt",
        "REJECTED" => "Từ chối",
        "COMPLETED" => "Hoàn thành",
        "CANCELLED" => "Đã huỷ",
        "PLANNED" => "Đã lên kế hoạch",
        "DISPATCHED" => "Đã điều phối",
        "IN_PROGRESS" => "Đang chạy",
        "STARTED" => "Đã bắt đầu",
        "ASSIGNED" => "Đã gán",
        "ARRIVED" => "Đã tới điểm",
        "PICKUP_SCHEDULED" => "Đã hẹn lấy",
        "PICKED_UP" => "Đã lấy hàng",
        "REFUNDED" => "Đã hoàn tiền",
        "CLOSED" => "Đã đóng",
        "CONFIRMED" => "Đã xác nhận",
        "PROCESSING" => "Đang xử lý",
        "CONNECTED" => "Đã kết nối",
        "ERROR" => "Lỗi",
        "NEW" => "Mới",
        "UNASSIGNED" => "Chưa gán",
        "PENDING_PICKUP" => "Chờ lấy",
        "PICKING" => "Đang soạn",
        "PACKED" => "Đã đóng gói",
        "IN_TRANSIT" => "Đang vận chuyển",
        "OUT_FOR_DELIVERY" => "Đang giao",
        "DELIVERED" => "Đã giao",
        "FAILED" => "Giao thất bại",
        "RETURNED" => "Đã trả hàng",
        "RETURN_REQUESTED" => "Yêu cầu trả",
        "AVAILABLE" => "Sẵn sàng",
        "ON_TRIP" => "Đang chạy chuyến",
        "OFF_DUTY" => "Nghỉ",
        "SUSPENDED" => "Tạm ngưng",
        "OFFLINE" => "Ngoại tuyến",
        "MAINTENANCE" => "Bảo trì",
        "IN_USE" => "Đang dùng",
        "PAID" => "Đã thanh toán",
        "VOID" => "Đã huỷ",
        "OVERDUE" => "Quá hạn",
        "SUBMITTED" => "Đã nộp",
        "RECONCILED" => "Đã đối soát",
        "LOW_STOCK" => "Sắp hết",
        "OUT_OF_STOCK" => "Hết hàng",
        "ENABLED" => "Bật",
        "DISABLED" => "Tắt",
        "ALLOCATED" => "Đã phân bổ",
        "CHECKED_OUT" => "Đã xuất kho",
        "ACKNOWLEDGED" => "Đã tiếp nhận",
        "RESOLVED" => "Đã xử lý",
        "OPEN" => "Đang mở",
        "DRAFT" => "Nháp",
        "SCHEDULED" => "Đã lên lịch",
        "RECEIVED" => "Đã nhận",
        "INSPECTED" => "Đã kiểm",
        other => return other.replace('_', " ").to_lowercase(),
    }
    .to_string()
}

fn string_rows(value: &Value) -> Vec<Value> {
    if let Some(items) = value.as_array() {
        return items.clone();
    }
    value
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// Tìm trong **mọi** chuỗi của bản ghi, kể cả đối tượng lồng.
///
/// Nhiều endpoint trả dữ liệu lồng (`product.sku`, `warehouse.name`,
/// `driver.user.fullName`). Bản cũ chỉ xét khoá ở tầng đầu nên gõ đúng SKU
/// hiển thị trên bảng vẫn ra "0 bản ghi" — người dùng tưởng dữ liệu mất.
fn matches_search(row: &Value, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    value_contains(row, needle)
}

fn value_contains(value: &Value, needle: &str) -> bool {
    match value {
        Value::String(text) => text.to_lowercase().contains(needle),
        Value::Number(number) => number.to_string().contains(needle),
        Value::Array(items) => items.iter().any(|item| value_contains(item, needle)),
        Value::Object(object) => object.values().any(|item| value_contains(item, needle)),
        _ => false,
    }
}

/// Metadata phân trang server trả trong envelope `{ data, meta }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ListMeta {
    total: usize,
    page: usize,
    limit: usize,
}

/// Đọc `meta.total/page/limit` từ response danh sách. `None` với endpoint trả
/// mảng trần (hoặc `{ data }` không kèm `meta`) — khi đó trang tự phân trang
/// phía client trên các dòng đã tải, giữ nguyên hành vi cũ.
fn parse_meta(value: &Value) -> Option<ListMeta> {
    let meta = value.get("meta")?;
    let total = meta.get("total").and_then(Value::as_u64)? as usize;
    let page = meta.get("page").and_then(Value::as_u64).unwrap_or(1).max(1) as usize;
    let limit = meta.get("limit").and_then(Value::as_u64).unwrap_or(0) as usize;
    if limit == 0 {
        return None;
    }
    Some(ListMeta { total, page, limit })
}

/// Đường dẫn endpoint bỏ query string và `/` cuối để so khớp chế độ phân trang.
fn endpoint_path(endpoint: &str) -> &str {
    endpoint
        .split('?')
        .next()
        .unwrap_or(endpoint)
        .trim_end_matches('/')
}

/// Endpoint có trả envelope `{ data, meta }` và nhận `page`/`limit` thật.
///
/// Không gửi `page`/`limit` cho endpoint trả mảng trần: nhiều handler có
/// `page`/`limit` nhưng chỉ trả mảng (không có tổng), gửi `page=2` sẽ khiến
/// trang hiển thị một cửa sổ dữ liệu mà không biết còn bao nhiêu dòng phía trước.
fn supports_server_paging(endpoint: &str) -> bool {
    matches!(
        endpoint_path(endpoint),
        "/inventory"
            | "/inventory/adjustments"
            | "/inventory/ledger"
            | "/inventory/cycle-counts"
            | "/client/orders"
            | "/logistics/trips"
            | "/logistics/sos"
            | "/logistics/returns"
            | "/logistics/routing/jobs"
            | "/vehicles"
            | "/admin/tenants"
            | "/admin/audit-logs"
            | "/tenant/audit-logs"
    )
}

/// Endpoint server có dùng `q` (hoặc `search`) để tìm thật ở backend không.
/// Các danh sách kho/ledger/adjustments chỉ lọc theo trạng thái/kho nên giữ
/// tìm kiếm client-side trên trang hiện tại; gửi `q` cho chúng sẽ bị bỏ qua.
fn supports_server_search(endpoint: &str) -> bool {
    matches!(
        endpoint_path(endpoint),
        "/inventory" | "/client/orders" | "/logistics/trips" | "/vehicles" | "/admin/tenants"
    )
}

/// Mã hoá một thành phần query giữ chữ/số và `-_.~`, còn lại `%XX` (UTF-8).
fn encode_query_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push_str(&format!("{byte:02X}"));
        }
    }
    out
}

/// Ghép query phân trang server vào endpoint, giữ các tham số có sẵn khác
/// (vd. `warehouseId`). `page`/`limit` cũ bị thay để không lệch cỡ trang; `q`
/// chỉ gửi khi endpoint thật sự tìm server-side.
fn build_page_url(
    endpoint: &str,
    page: usize,
    limit: usize,
    query: &str,
    status: &str,
    server_search: bool,
) -> String {
    let (base, existing) = match endpoint.split_once('?') {
        Some((base, existing)) => (base, existing),
        None => (endpoint, ""),
    };
    let mut parts: Vec<String> = existing
        .split('&')
        .filter(|part| !part.is_empty())
        .filter(|part| {
            let key = part.split('=').next().unwrap_or_default();
            !matches!(key, "page" | "limit" | "q" | "search" | "status")
        })
        .map(str::to_string)
        .collect();

    parts.push(format!("page={}", page.max(1)));
    parts.push(format!("limit={}", limit.max(1)));

    if server_search {
        let term = query.trim();
        if !term.is_empty() {
            let encoded = encode_query_value(term);
            // `trips` đọc `search`, các crud khác đọc `q`; gửi cả hai cùng giá trị.
            parts.push(format!("q={encoded}"));
            parts.push(format!("search={encoded}"));
        }
    }
    let status = status.trim();
    if !status.is_empty() {
        parts.push(format!("status={}", encode_query_value(status)));
    }

    format!("{base}?{}", parts.join("&"))
}

/// Một trang dữ liệu client-side cho endpoint trả mảng trần.
fn client_page(rows: Vec<Value>, page: usize, per_page: usize) -> Vec<Value> {
    let per_page = per_page.max(1);
    let start = page.saturating_sub(1).saturating_mul(per_page);
    rows.into_iter().skip(start).take(per_page).collect()
}

/// Trang danh sách đầy đủ 4 trạng thái. `Portal` quyết định token và endpoint
/// gốc, nên cùng một component dùng được cho cả 4 portal.
#[component]
pub fn ResourcePage(
    #[prop(into)] eyebrow: String,
    #[prop(into)] title: String,
    #[prop(into)] description: String,
    #[prop(into)] endpoint: String,
    portal: Portal,
    columns: Vec<ColumnDef>,
    #[prop(optional, into, default = String::new())] status_key: String,
    #[prop(optional)] status_options: Vec<String>,
    #[prop(optional, into, default = String::new())] empty_title: String,
    #[prop(optional, into, default = String::new())] empty_description: String,
    #[prop(optional)] crud: Option<CrudConfig>,
    #[prop(default = 20)] per_page: usize,
    /// Cách trình bày; mặc định bảng sổ để 50 trang generic không phải sửa.
    #[prop(default = Presentation::Table)]
    presentation: Presentation,
    /// Số lần yêu cầu nạp lại từ bên ngoài.
    ///
    /// Dùng khi một form **cạnh** bảng ghi dữ liệu mới (ví dụ tạo wave): form
    /// không tự gọi lại `GET` của bảng, nên bảng phải được báo để hiện dòng mới.
    /// Không truyền thì giữ nguyên hành vi cũ (chỉ nạp một lần + sau khi ghi).
    #[prop(optional)]
    reload_token: Option<Signal<u32>>,
    /// Khối nội dung đặt **dưới** tiêu đề trang và **trên** bảng.
    ///
    /// Dùng cho form tạo mới gắn với danh sách (ví dụ tạo wave): đặt ngoài
    /// `ResourcePage` thì form nằm trên tiêu đề trang, đọc như một trang khác.
    #[prop(optional)]
    extra: Option<AnyView>,
) -> impl IntoView {
    // `?q=` từ masthead: nạp vào bộ lọc ngay lần render đầu. Sau đó gõ lại
    // thì lọc tại chỗ, không điều hướng lại (tránh reload mất state).
    let initial_q = use_location()
        .query
        .get_untracked()
        .get("q")
        .unwrap_or_default();

    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (status_filter, set_status_filter) = signal(String::new());
    let (query, set_query) = signal(initial_q.clone());
    let (page, set_page) = signal(1usize);
    let (meta, set_meta) = signal(None::<ListMeta>);
    let (request_seq, set_request_seq) = signal(0_u64);
    let (form_open, set_form_open) = signal(false);
    let (editing, set_editing) = signal(None::<Value>);
    let (form, set_form) = signal(Map::<String, Value>::new());
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);
    let (notice, set_notice) = signal(None::<String>);
    let (pending_delete, set_pending_delete) = signal(None::<Value>);
    let (deleting, set_deleting) = signal(false);

    let is_server_endpoint = supports_server_paging(&endpoint);
    let server_search = is_server_endpoint && supports_server_search(&endpoint);
    let server_mode = Signal::derive(move || is_server_endpoint || meta.get().is_some());
    let endpoint_stored = StoredValue::new(endpoint);
    let crud = StoredValue::new(crud);

    let reload = move || {
        let endpoint = endpoint_stored.get_value();
        let path = if server_mode.get_untracked() {
            build_page_url(
                &endpoint,
                page.get_untracked(),
                per_page,
                &query.get_untracked(),
                &status_filter.get_untracked(),
                server_search,
            )
        } else {
            endpoint
        };
        let seq = request_seq.get_untracked() + 1;
        set_request_seq.set(seq);
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            let result = api::get(portal, &path).await;
            // Bỏ qua response đến muộn của request cũ (vd. gõ tìm kiếm liên tục).
            if request_seq.get_untracked() != seq {
                return;
            }
            match result {
                Ok(value) => {
                    set_rows.set(string_rows(&value));
                    set_meta.set(parse_meta(&value));
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_loading.set(false);
                }
            }
        });
    };

    reload();

    // Nạp lại khi bên ngoài báo có dữ liệu mới. Bỏ qua lần render đầu để không
    // gọi trùng ngay sau `reload()` ở trên.
    if let Some(token) = reload_token {
        Effect::new(move |previous: Option<u32>| {
            let current = token.get();
            if previous.is_some_and(|value| value != current) {
                reload();
            }
            current
        });
    }

    let visible = Signal::derive(move || {
        let needle = query.get().trim().to_lowercase();
        let status = status_filter.get();
        rows.get()
            .into_iter()
            .filter(|row| {
                status.is_empty()
                    || row.get("status").and_then(Value::as_str) == Some(status.as_str())
            })
            .filter(|row| matches_search(row, &needle))
            .collect::<Vec<_>>()
    });

    // Tổng số: ưu tiên `meta.total` của server; endpoint trả mảng trần mới
    // đếm theo tập đã tải/lọc (client-side).
    let total = Signal::derive(move || {
        meta.get()
            .map(|info| info.total)
            .unwrap_or_else(|| visible.get().len())
    });
    let effective_per_page =
        Signal::derive(move || meta.get().map(|info| info.limit.max(1)).unwrap_or(per_page));
    let page_rows = Signal::derive(move || {
        let all = visible.get();
        if meta.get().is_some() {
            // Server đã cắt đúng trang hiện tại — không cắt lại lần nữa.
            all
        } else {
            client_page(all, page.get(), per_page)
        }
    });

    // Quyền ghi của phiên: `crud.write_permission` rỗng thì giữ nguyên hành vi
    // cũ (trang tự chịu trách nhiệm), còn có khai thì nút ghi chỉ hiện khi
    // `Session::allows` đồng ý — nếu không, vai trò chỉ đọc sẽ bấm vào và ăn 403.
    let may_write = Signal::derive(move || {
        let Some(config) = crud.get_value() else {
            return false;
        };
        if config.write_permission.is_empty() {
            return true;
        }
        shared::auth::current(portal).is_some_and(|session| session.allows(config.write_permission))
    });

    let has_actions = crud.get_value().is_some();
    let col_count = columns.len() + usize::from(has_actions);
    let mut table_columns = columns.iter().map(table_column).collect::<Vec<_>>();
    if has_actions {
        table_columns.push(Column::right("Thao tác"));
    }
    let status_choices = std::iter::once(("".to_string(), "Tất cả".to_string()))
        .chain(
            status_options
                .iter()
                .map(|status| (status.clone(), status_label(status))),
        )
        .collect::<Vec<_>>();
    let has_status_filter = !status_options.is_empty();
    // Bảng nào có cột `status` (hoặc `*.status`) thì luôn render trạng thái
    // bằng chấm + nhãn tiếng Việt, kể cả khi trang không khai `status_key`:
    // trước đây trang Hoá đơn / Phương tiện hiện mã thô "PAID"/"AVAILABLE".
    let resolved_status_key = if status_key.is_empty() {
        columns
            .iter()
            .find(|column| {
                let key = column.cell.key();
                key == "status" || key.ends_with(".status")
            })
            .map(|column| column.cell.key().to_string())
            .unwrap_or_default()
    } else {
        status_key
    };
    let columns = StoredValue::new(columns);
    let status_key = StoredValue::new(resolved_status_key);
    let status_options = StoredValue::new(status_options);

    let empty_title = StoredValue::new(if empty_title.is_empty() {
        "Chưa có dữ liệu".to_string()
    } else {
        empty_title
    });
    let empty_description = StoredValue::new(empty_description);

    let retry = Callback::new(move |_| reload());

    let open_create = move |_| {
        let Some(config) = crud.get_value() else {
            return;
        };
        let mut initial = Map::new();
        for field in config.fields {
            initial.insert(field.key.to_string(), form_default(*field));
        }
        set_editing.set(None);
        set_form.set(initial);
        set_form_error.set(None);
        set_notice.set(None);
        set_form_open.set(true);
    };

    let open_edit = Callback::new(move |row: Value| {
        let Some(config) = crud.get_value() else {
            return;
        };
        let mut initial = Map::new();
        for field in config.fields {
            let value = row
                .get(field.key)
                .cloned()
                .unwrap_or_else(|| form_default(*field));
            initial.insert(field.key.to_string(), value);
        }
        set_editing.set(Some(row));
        set_form.set(initial);
        set_form_error.set(None);
        set_notice.set(None);
        set_form_open.set(true);
    });

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let Some(config) = crud.get_value() else {
            return;
        };
        let current = form.get_untracked();
        let mut body = Map::new();

        for field in config.fields {
            let key = field.key;
            let raw = regex_text(&current, key);
            if field.required && raw.trim().is_empty() {
                set_form_error.set(Some(format!("Vui lòng nhập {}.", field.label)));
                return;
            }
            if matches!(field.kind, FieldKind::Password) && raw.trim().is_empty() {
                // Mật khẩu chỉ gửi khi người dùng thực sự nhập; bỏ trống là giữ nguyên.
                continue;
            }
            let value = match field.kind {
                FieldKind::Number | FieldKind::Money => {
                    let cleaned = raw.trim().replace(['.', ','], "");
                    match cleaned.parse::<f64>() {
                        Ok(number) => Value::from(number),
                        Err(_) => {
                            set_form_error.set(Some(format!("{} phải là số.", field.label)));
                            return;
                        }
                    }
                }
                FieldKind::Bool => {
                    Value::Bool(current.get(key).and_then(Value::as_bool).unwrap_or(false))
                }
                FieldKind::List => Value::Array(
                    raw.split(',')
                        .map(str::trim)
                        .filter(|item| !item.is_empty())
                        .map(|item| Value::String(item.to_string()))
                        .collect(),
                ),
                _ => Value::String(raw),
            };
            body.insert(key.to_string(), value);
        }

        let path = base_endpoint(&endpoint_stored.get_value());
        let editing_row = editing.get_untracked();
        let payload = Value::Object(body);
        set_saving.set(true);
        set_form_error.set(None);
        spawn_local(async move {
            let result = match editing_row {
                Some(row) => match row.get("id").and_then(Value::as_str) {
                    Some(id) => api::patch(portal, &format!("{path}/{id}"), &payload).await,
                    None => Err(api::ApiError::BadRequest("Bản ghi thiếu id.".to_string())),
                },
                None => api::post(portal, &path, &payload).await,
            };

            match result {
                Ok(_) => {
                    set_form_open.set(false);
                    set_notice.set(Some("Đã lưu thay đổi.".to_string()));
                    reload();
                }
                Err(err) => set_form_error.set(Some(err.message())),
            }
            set_saving.set(false);
        });
    });

    let ask_delete = Callback::new(move |row: Value| {
        set_pending_delete.set(Some(row));
        set_notice.set(None);
    });

    let confirm_delete = Callback::new(move |_: ()| {
        if deleting.get_untracked() {
            return;
        }
        let Some(config) = crud.get_value() else {
            return;
        };
        let Some(row) = pending_delete.get_untracked() else {
            return;
        };
        let Some(id) = row.get("id").and_then(Value::as_str).map(str::to_string) else {
            set_notice.set(Some("Bản ghi thiếu id, không thể xoá.".to_string()));
            return;
        };

        let path = if config.delete_path.is_empty() {
            format!("{}/{}", base_endpoint(&endpoint_stored.get_value()), id)
        } else {
            config.delete_path.replace("{id}", &id)
        };

        set_deleting.set(true);
        let method = config.delete_method;
        spawn_local(async move {
            let result = if method.eq_ignore_ascii_case("PATCH") {
                api::patch(portal, &path, &serde_json::json!({})).await
            } else {
                api::del(portal, &path).await
            };
            match result {
                Ok(_) => {
                    set_pending_delete.set(None);
                    set_notice.set(Some("Đã xoá bản ghi.".to_string()));
                    reload();
                }
                Err(err) => set_notice.set(Some(format!("Không xoá được: {}", err.message()))),
            }
            set_deleting.set(false);
        });
    });

    let create_action = move || {
        let Some(config) = crud.get_value().filter(|config| config.create) else {
            return ().into_any();
        };
        if !may_write.get() {
            return ().into_any();
        }
        view! {
            <Button
                variant=ButtonVariant::Primary
                on_click=Callback::new(move |_| open_create(()))
            >
                {config.create_label}
            </Button>
        }
        .into_any()
    };

    let status_change = Callback::new(move |value: String| {
        set_status_filter.set(value);
        set_page.set(1);
        if server_mode.get_untracked() {
            reload();
        }
    });

    let change_page = Callback::new(move |value: usize| {
        set_page.set(value.max(1));
        if server_mode.get_untracked() {
            reload();
        }
    });

    // Chế độ ĐỌC: bảng sổ. Mỗi cell là `ChildrenFn` vì `AnyView` không clone
    // được mà `DataTable` render cả bản desktop lẫn bản xếp mobile.
    let build_table = move || {
        let columns_now = columns.get_value();
        let status_key_now = status_key.get_value();
        let config = crud.get_value();
        let table_rows: Vec<Vec<ChildrenFn>> = page_rows
            .get()
            .into_iter()
            .map(|row| {
                let mut cells: Vec<ChildrenFn> = columns_now
                    .iter()
                    .map(|column| {
                        let row_cell = row.clone();
                        let cell = column.cell;
                        let is_status =
                            !status_key_now.is_empty() && status_key_now == cell.key();
                        Arc::new(move || {
                            if is_status {
                                let value = row_cell
                                    .get(cell.key())
                                    .and_then(Value::as_str)
                                    .unwrap_or_default()
                                    .to_string();
                                let label = status_label(&value);
                                let tone = tone(&value);
                                view! { <StatusLabel tone=tone>{label}</StatusLabel> }.into_any()
                            } else {
                                let class = match cell {
                                    Cell::Mono(_) => {
                                        "block max-w-[240px] truncate font-mono text-[12px] text-ink"
                                    }
                                    Cell::Currency(_) | Cell::Number(_) => {
                                        "block text-right tabular-nums text-ink"
                                    }
                                    Cell::Date(_) | Cell::DateTime(_) => {
                                        "block text-right tabular-nums text-ink-soft"
                                    }
                                    Cell::Bool(_) | Cell::Text(_) | Cell::Code(_) => {
                                        "block max-w-[280px] truncate text-ink-soft"
                                    }
                                };
                                let text = cell.value(&row_cell);
                                view! { <span class=class>{text}</span> }.into_any()
                            }
                        }) as ChildrenFn
                    })
                    .collect();

                if let Some(config) = config.filter(|_| may_write.get_untracked()) {
                    let row_edit = row.clone();
                    let row_delete = row;
                    cells.push(Arc::new(move || {
                        let row_edit = row_edit.clone();
                        let row_delete = row_delete.clone();
                        view! {
                            <span class="flex items-center justify-end gap-1.5 whitespace-nowrap">
                                {config.update.then(|| view! {
                                    <button
                                        type="button"
                                        class="h-8 rounded-[7px] border border-line bg-surface px-2.5 text-[12px] font-medium text-ink-soft transition-colors hover:bg-surface-alt hover:text-ink"
                                        aria-label="Sửa bản ghi"
                                        on:click=move |_| open_edit.run(row_edit.clone())
                                    >"Sửa"</button>
                                })}
                                {config.delete.then(|| view! {
                                    <button
                                        type="button"
                                        class="h-8 rounded-[7px] border border-line bg-surface px-2.5 text-[12px] font-medium text-danger transition-colors hover:bg-rose-50"
                                        aria-label="Xoá bản ghi"
                                        on:click=move |_| ask_delete.run(row_delete.clone())
                                    >"Xoá"</button>
                                })}
                            </span>
                        }
                        .into_any()
                    }) as ChildrenFn);
                }

                cells
            })
            .collect();

        view! { <DataTable columns=table_columns.clone() rows=table_rows /> }.into_any()
    };

    // Chế độ ĐỌC dạng dòng: dữ liệu ít cột, mỗi bản ghi hai tầng.
    let build_rows = move || {
        let columns_now = columns.get_value();
        let status_key_now = status_key.get_value();
        let list = page_rows
            .get()
            .into_iter()
            .map(|row| {
                let cells = columns_now
                    .iter()
                    .enumerate()
                    .map(|(index, column)| {
                        let cell = column.cell;
                        let is_status = !status_key_now.is_empty() && status_key_now == cell.key();
                        let raw = cell.value(&row);
                        let label = column.label;
                        if is_status {
                            let tone = tone(&raw);
                            let text = status_label(&raw);
                            view! {
                                <span class="inline-flex items-baseline gap-1.5">
                                    <span class="font-mono text-[11px] text-ink-faint">{label}:</span>
                                    <StatusLabel tone=tone>{text}</StatusLabel>
                                </span>
                            }
                            .into_any()
                        } else if index == 0 {
                            let class = match cell {
                                Cell::Mono(_) => "font-mono text-[13px] text-ink",
                                _ => "text-[13px] font-medium text-ink",
                            };
                            view! { <span class=class>{raw}</span> }.into_any()
                        } else {
                            view! {
                                <span class="inline-flex items-baseline gap-1 text-[11px]">
                                    <span class="font-mono text-[11px] text-ink-faint">{label}:</span>
                                    <span class="text-ink-soft">{raw}</span>
                                </span>
                            }
                            .into_any()
                        }
                    })
                    .collect_view();
                view! { <div class="sl-row border-b border-line py-3 last:border-b-0">{cells}</div> }
            })
            .collect_view();

        view! { <div class="sl-row-list flex flex-col">{list}</div> }.into_any()
    };

    // Chế độ ĐỌC dạng board: một cột mỗi trạng thái, cuộn ngang có kiểm soát.
    let build_board = move || {
        let columns_now = columns.get_value();
        let data = page_rows.get();
        let options = status_options.get_value();
        let lanes = options
            .into_iter()
            .map(|status| {
                let matching = data
                    .iter()
                    .filter(|row| {
                        row.get("status").and_then(Value::as_str) == Some(status.as_str())
                    })
                    .collect::<Vec<_>>();
                let count = matching.len();
                let cards = matching
                    .into_iter()
                    .map(|row| {
                        let title = columns_now
                            .first()
                            .map(|column| column.cell.value(row))
                            .unwrap_or_default();
                        let detail = columns_now
                            .get(1)
                            .map(|column| column.cell.value(row))
                            .unwrap_or_default();
                        view! {
                            <div class="sl-row border-b border-line py-3 last:border-b-0">
                                <span class="block font-mono text-[12px] text-ink">{title}</span>
                                <span class="mt-1 block text-[12px] text-ink-soft">{detail}</span>
                            </div>
                        }
                    })
                    .collect_view();
                view! {
                    <div class="min-w-[260px] flex-1 border-r border-line last:border-r-0">
                        <div class="flex items-center justify-between border-b border-line px-4 py-3">
                            <StatusLabel tone=tone(&status)>{status_label(&status)}</StatusLabel>
                            <span class="tabular-nums text-[10px] text-ink-faint">{count}</span>
                        </div>
                        <div class="px-4">{cards}</div>
                    </div>
                }
            })
            .collect_view();

        view! { <div class="sl-stagger flex overflow-x-auto border-t border-line">{lanes}</div> }
            .into_any()
    };

    view! {
        <section class="py-2">
            <PageBar
                eyebrow=eyebrow
                title=title
                description=description
                actions=view! { {create_action()} }.into_any()
            />

            // Không tự thêm lề: khối `extra` rỗng (khi trang không có quyền ghi)
            // vẫn là một `div` cao 0, thêm `mt-4` sẽ để lại khoảng trống dưới
            // tiêu đề. Trang tự khai khoảng cách bên trong khối của mình.
            {extra}

            <div class="mt-4 flex flex-wrap items-center gap-2 border-b border-line pb-3">
                <div class="w-full min-w-[240px] max-w-[440px] flex-1">
                    <SearchInput
                        id="resource-search"
                        value=initial_q.clone()
                        placeholder="Mã, tên, email…"
                        on_input=Callback::new(move |value: String| {
                            set_query.set(value);
                            if server_mode.get_untracked() {
                                // Endpoint không hỗ trợ `q` thì lọc client-side trên
                                // dữ liệu trang hiện tại, không gửi lại request.
                                if server_search {
                                    set_page.set(1);
                                    reload();
                                }
                            } else {
                                set_page.set(1);
                            }
                        })
                        aria_label="Tìm kiếm bản ghi"
                    />
                </div>
                {has_status_filter.then(|| view! {
                    <SegmentedFilter
                        options=status_choices.clone()
                        value=Signal::derive(move || status_filter.get())
                        on_change=status_change
                    />
                })}
                <span class="ml-auto tabular-nums text-[12px] text-ink-faint">
                    {move || format!("{} bản ghi", total.get())}
                </span>
            </div>

            {move || notice.get().map(|message| view! {
                <div class="mt-3">
                    <PartialBanner tone=StatusTone::Success>
                        <span class="flex-1">{message}</span>
                        <button
                            type="button"
                            class="text-ink-faint hover:text-ink"
                            aria-label="Đóng thông báo"
                            on:click=move |_| set_notice.set(None)
                        >"×"</button>
                    </PartialBanner>
                </div>
            })}

            <div class="sl-page-enter mt-2">
                {move || {
                    if loading.get() {
                        return view! { <LoadingRows columns=col_count rows=5 /> }.into_any();
                    }
                    if let Some(message) = error.get() {
                        return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                    }
                    if visible.get().is_empty() {
                        // Phân biệt "chưa có gì" với "lọc không ra": dữ liệu có
                        // thật nhưng bộ lọc đang che hết, nên đừng mời tạo mới.
                        let filtered = !query.get().trim().is_empty() || !status_filter.get().is_empty();
                        if filtered && !rows.get().is_empty() {
                            return view! {
                                <EmptyState
                                    title="Không có bản ghi khớp bộ lọc"
                                    description="Xoá từ khoá hoặc chọn lại trạng thái để xem toàn bộ."
                                />
                            }
                            .into_any();
                        }
                        let action = crud
                            .get_value()
                            .filter(|config| config.create)
                            .filter(|_| may_write.get())
                            .map(|config| {
                                view! {
                                    <Button
                                        variant=ButtonVariant::Secondary
                                        on_click=Callback::new(move |_| open_create(()))
                                    >
                                        {config.create_label}
                                    </Button>
                                }
                                .into_any()
                            });
                        let description = empty_description.get_value();
                        let description = if description.is_empty() {
                            "Thêm bản ghi đầu tiên hoặc xoá bộ lọc đang chọn.".to_string()
                        } else {
                            description
                        };
                        return view! {
                            <EmptyState
                                title=empty_title.get_value()
                                description=description
                                action=view! { {action} }.into_any()
                            />
                        }
                        .into_any();
                    }

                    match presentation {
                        Presentation::Table => build_table(),
                        Presentation::Rows => build_rows(),
                        Presentation::Board if has_status_filter => build_board(),
                        Presentation::Board => build_table(),
                    }
                }}
            </div>

            {move || view! {
                <PaginationInfo
                    page=page.get()
                    per_page=effective_per_page.get()
                    total=total.get()
                    on_change=change_page
                />
            }}

            {move || {
                let Some(config) = crud.get_value() else {
                    return ().into_any();
                };
                // Drawer form chỉ render khi mở; `form` đã có giá trị khởi tạo
                // nên không cần đồng bộ hai chiều từ signal vào từng ô.
                if !form_open.get() {
                    return ().into_any();
                }
                let drawer_title = if editing.get().is_some() { "Sửa bản ghi" } else { "Thêm mới" };
                let fields = config.fields.iter().map(|field| {
                    let field = *field;
                    let key = field.key;
                    let id = format!("crud-{key}");
                    let input_class = "h-11 w-full rounded-[9px] border border-line bg-surface px-3.5 text-[14px] text-ink outline-none placeholder:text-ink-faint focus:border-accent focus:ring-2 focus:ring-accent/15";
                    match field.kind {
                        FieldKind::Select(options) => view! {
                            <div class="flex flex-col gap-1.5">
                                <label for=id.clone() class="text-[12px] font-medium text-ink-soft">{field.label}</label>
                                <select
                                    id=id
                                    class=input_class
                                    prop:value=move || form_text(&form.get(), key)
                                    on:change=move |event| {
                                        let value = event_target_value(&event);
                                        set_form.update(|map| { map.insert(key.to_string(), Value::String(value)); });
                                    }
                                >
                                    {options.iter().map(|(value, label)| view! {
                                        <option value=*value>{*label}</option>
                                    }).collect_view()}
                                </select>
                            </div>
                        }.into_any(),
                        FieldKind::Bool => view! {
                            <label class="flex items-center gap-2.5 text-[13px] text-ink">
                                <input
                                    type="checkbox"
                                    class="h-5 w-5 rounded-[6px] border border-line-strong text-accent focus:ring-accent/30"
                                    prop:checked=move || form.get().get(key).and_then(Value::as_bool).unwrap_or(false)
                                    on:change=move |event| {
                                        let checked = event_target_checked(&event);
                                        set_form.update(|map| { map.insert(key.to_string(), Value::Bool(checked)); });
                                    }
                                />
                                {field.label}
                            </label>
                        }.into_any(),
                        FieldKind::Textarea => view! {
                            <div class="flex flex-col gap-1.5">
                                <label for=id.clone() class="text-[12px] font-medium text-ink-soft">{field.label}</label>
                                <textarea
                                    id=id
                                    class="min-h-[110px] w-full rounded-[9px] border border-line bg-surface p-3.5 text-[14px] leading-6 text-ink outline-none placeholder:text-ink-faint focus:border-accent focus:ring-2 focus:ring-accent/15"
                                    placeholder=field.placeholder
                                    prop:value=move || form_text(&form.get(), key)
                                    on:input=move |event| {
                                        let value = event_target_value(&event);
                                        set_form.update(|map| { map.insert(key.to_string(), Value::String(value)); });
                                    }
                                ></textarea>
                            </div>
                        }.into_any(),
                        kind => {
                            let type_ = match kind {
                                FieldKind::Number | FieldKind::Money => "number",
                                FieldKind::Date => "date",
                                FieldKind::Password => "password",
                                _ => "text",
                            };
                            view! {
                                <div class="flex flex-col gap-1.5">
                                    <label for=id.clone() class="text-[12px] font-medium text-ink-soft">{field.label}</label>
                                    <input
                                        id=id
                                        type=type_
                                        class=input_class
                                        placeholder=field.placeholder
                                        prop:value=move || form_text(&form.get(), key)
                                        on:input=move |event| {
                                            let value = event_target_value(&event);
                                            set_form.update(|map| { map.insert(key.to_string(), Value::String(value)); });
                                        }
                                    />
                                </div>
                            }.into_any()
                        }
                    }
                }).collect_view();

                view! {
                    <Drawer
                        open=true
                        title=drawer_title
                        on_close=Callback::new(move |_| set_form_open.set(false))
                    >
                        <form class="flex flex-col gap-3" on:submit=move |event| {
                            event.prevent_default();
                            submit.run(());
                        }>
                            {fields}
                            {move || form_error.get().map(|message| view! {
                                <p role="alert" class="border-l-2 border-danger py-1.5 pl-3 text-[12px] text-danger">{message}</p>
                            })}
                            <div class="mt-2 flex items-center justify-end gap-2">
                                <Button
                                    variant=ButtonVariant::Secondary
                                    on_click=Callback::new(move |_| set_form_open.set(false))
                                >
                                    "Huỷ"
                                </Button>
                                <Button
                                    variant=ButtonVariant::Primary
                                    disabled=saving.get()
                                    on_click=Callback::new(move |_| submit.run(()))
                                >
                                    {move || if saving.get() { "Đang lưu…" } else { "Lưu" }}
                                </Button>
                            </div>
                        </form>
                    </Drawer>
                }.into_any()
            }}

            {move || {
                let Some(row) = pending_delete.get() else {
                    return ().into_any();
                };
                let code = row.get("trackingCode").or_else(|| row.get("name")).or_else(|| row.get("email")).and_then(Value::as_str).unwrap_or("bản ghi này").to_string();
                view! {
                    <ConfirmDialog
                        open=true
                        title="Xác nhận xoá"
                        message=format!("Xoá {code}? Hành động này không hoàn tác được.")
                        confirm_label="Xoá"
                        on_confirm=confirm_delete
                        on_cancel=Callback::new(move |_| set_pending_delete.set(None))
                    />
                }.into_any()
            }}
        </section>
    }
}

/// Bỏ query string trước khi ghép `PATCH/DELETE {endpoint}/{id}`.
fn base_endpoint(endpoint: &str) -> String {
    endpoint
        .split('?')
        .next()
        .unwrap_or(endpoint)
        .trim_end_matches('/')
        .to_string()
}

/// Đọc giá trị form dạng chuỗi; số/bool cũng đổi được để hiển thị lại khi sửa.
fn regex_text(form: &Map<String, Value>, key: &str) -> String {
    match form.get(key) {
        Some(Value::String(value)) => value.clone(),
        Some(Value::Number(value)) => value.to_string(),
        Some(Value::Bool(value)) => value.to_string(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", "),
        _ => String::new(),
    }
}

/// Cách hiển thị một trường trong trang chi tiết.
#[derive(Debug, Clone, Copy)]
pub enum DetailKind {
    Text,
    Mono,
    Currency,
    Number,
    Date,
    DateTime,
    Bool,
    Status,
}

/// Một dòng nhãn–giá trị. `key` đọc theo đường dẫn `a.b.c`.
#[derive(Debug, Clone, Copy)]
pub struct DetailField {
    pub label: &'static str,
    pub key: &'static str,
    pub kind: DetailKind,
}

impl DetailField {
    pub const fn new(label: &'static str, key: &'static str, kind: DetailKind) -> Self {
        Self { label, key, kind }
    }
}

fn path_value<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    let mut current = root;
    for part in path.split('.') {
        current = current.get(part)?;
    }
    Some(current)
}

fn detail_text(root: &Value, key: &str) -> String {
    path_value(root, key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn detail_value(root: &Value, field: DetailField) -> String {
    let raw = path_value(root, field.key);
    match field.kind {
        DetailKind::Text | DetailKind::Mono | DetailKind::Status => {
            let value = raw.and_then(Value::as_str).unwrap_or_default();
            if value.is_empty() {
                "—".to_string()
            } else {
                value.to_string()
            }
        }
        DetailKind::Currency => format_currency(raw.and_then(Value::as_f64).unwrap_or(0.0)),
        DetailKind::Number => format_number(raw.and_then(Value::as_f64).unwrap_or(0.0)),
        DetailKind::Date => format_date(raw.and_then(Value::as_str).unwrap_or_default()),
        DetailKind::DateTime => format_datetime(raw.and_then(Value::as_str).unwrap_or_default()),
        DetailKind::Bool => {
            if raw.and_then(Value::as_bool) == Some(true) {
                "Có".to_string()
            } else {
                "Không".to_string()
            }
        }
    }
}

/// Trang chi tiết một object. Bốn trạng thái: tải, lỗi, rỗng (object rỗng),
/// có dữ liệu. `title_key` cho phép lấy tiêu đề từ chính object (mã đơn, tên kho).
#[component]
pub fn DetailPage(
    #[prop(into)] eyebrow: String,
    #[prop(into)] title: String,
    #[prop(into)] description: String,
    #[prop(into)] endpoint: String,
    portal: Portal,
    fields: Vec<DetailField>,
    #[prop(optional, into, default = String::new())] title_key: String,
    #[prop(optional, into, default = String::new())] back_href: String,
    #[prop(optional, into, default = String::new())] back_text: String,
) -> impl IntoView {
    let (value, set_value) = signal(Value::Null);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let endpoint_stored = StoredValue::new(endpoint);

    let reload = move || {
        let endpoint = endpoint_stored.get_value();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(portal, &endpoint).await {
                Ok(payload) => {
                    set_value.set(payload);
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_loading.set(false);
                }
            }
        });
    };
    reload();

    let fields = StoredValue::new(fields);
    let retry = Callback::new(move |_| reload());

    view! {
        <section class="py-2">
            {(!back_href.is_empty()).then(|| view! {
                <a href=shared::auth::Portal::site_href(&back_href) class="mb-3 inline-flex text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2">
                    {if back_text.is_empty() { "Quay lại".to_string() } else { back_text.clone() }}
                </a>
            })}

            {move || {
                if loading.get() {
                    return view! {
                        <div class="mt-4 max-w-2xl">
                            <LoadingRows columns=2 rows=5 />
                        </div>
                    }.into_any();
                }
                if let Some(message) = error.get() {
                    return view! {
                        <PageBar
                            eyebrow=eyebrow.clone()
                            title=title.clone()
                            description=description.clone()
                        />
                        <div class="max-w-2xl">
                            <ErrorState message=message on_retry=retry />
                        </div>
                    }.into_any();
                }

                let payload = value.get();
                let heading = if title_key.is_empty() {
                    title.clone()
                } else {
                    let from_object = detail_text(&payload, &title_key);
                    if from_object.is_empty() || from_object == "—" {
                        title.clone()
                    } else {
                        from_object
                    }
                };

                let items = fields
                    .get_value()
                    .iter()
                    .map(|field| {
                        let field = *field;
                        let raw = detail_value(&payload, field);
                        let value = if matches!(field.kind, DetailKind::Status) {
                            status_label(&raw)
                        } else {
                            raw
                        };
                        (field.label.to_string(), value)
                    })
                    .collect::<Vec<_>>();

                view! {
                    <div class="sl-page-enter">
                        <PageBar
                            eyebrow=eyebrow.clone()
                            title=heading
                            description=description.clone()
                        />
                        <div class="sl-stagger mt-5 max-w-5xl">
                            <Panel label="THÔNG TIN" title="Bản ghi">
                                <DefinitionList items=items />
                            </Panel>
                        </div>
                    </div>
                }.into_any()
            }}
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cell_reads_camel_case_key() {
        let row = json!({ "recipientName": "Nguyễn Thị Lan" });
        assert_eq!(Cell::Text("recipientName").value(&row), "Nguyễn Thị Lan");
    }

    #[test]
    fn cell_formats_currency_and_dates() {
        let row = json!({ "codAmount": 1_250_000.0, "createdAt": "2026-12-05T08:12:00.000Z" });
        assert_eq!(Cell::Currency("codAmount").value(&row), "1.250.000 ₫");
        assert_eq!(Cell::DateTime("createdAt").value(&row), "05/12/2026 08:12");
    }

    #[test]
    fn missing_key_is_empty_not_panic() {
        let row = json!({});
        assert_eq!(Cell::Text("missing").value(&row), "");
        assert_eq!(Cell::Currency("missing").value(&row), "0 ₫");
    }

    #[test]
    fn status_labels_are_vietnamese() {
        assert_eq!(status_label("DELIVERED"), "Đã giao");
        assert_eq!(status_label("OUT_FOR_DELIVERY"), "Đang giao");
        // Mã lạ vẫn đọc được, không panic.
        assert_eq!(status_label("SOMETHING_NEW"), "something new");
    }

    /// Mọi mã trạng thái mà bảng trang dùng làm bộ lọc phải có nhãn tiếng
    /// Việt; thiếu nhãn thì chip lọc hiện mã thô ("ALLOCATED") giữa câu Việt.
    #[test]
    fn every_filter_status_has_a_vietnamese_label() {
        for code in [
            "ACKNOWLEDGED",
            "ACTIVE",
            "ALLOCATED",
            "APPROVED",
            "AVAILABLE",
            "CANCELLED",
            "CHECKED_OUT",
            "COMPLETED",
            "INACTIVE",
            "IN_PROGRESS",
            "IN_USE",
            "LOW_STOCK",
            "MAINTENANCE",
            "NEW",
            "OFF_DUTY",
            "OFFLINE",
            "ON_TRIP",
            "OPEN",
            "OUT_OF_STOCK",
            "PENDING",
            "PICKING",
            "PLANNED",
            "REJECTED",
            "RESOLVED",
            "RETURNED",
            "SUBMITTED",
            "SUSPENDED",
            "UNASSIGNED",
            "DRAFT",
            "SCHEDULED",
            "RECEIVED",
            "INSPECTED",
        ] {
            let label = status_label(code);
            assert_ne!(
                label,
                code.replace('_', " ").to_lowercase(),
                "thiếu nhãn: {code}"
            );
        }
    }

    #[test]
    fn row_list_accepts_array_and_envelope() {
        let array = json!([{ "id": "1" }]);
        assert_eq!(string_rows(&array).len(), 1);

        let envelope = json!({ "data": [{ "id": "2" }, { "id": "3" }] });
        assert_eq!(string_rows(&envelope).len(), 2);

        assert!(string_rows(&json!({})).is_empty());
    }

    #[test]
    fn search_matches_any_string_field() {
        let row = json!({ "recipientName": "Trần Văn Minh", "trackingCode": "SLG-1" });
        assert!(matches_search(&row, "minh"));
        assert!(matches_search(&row, "slg-1"));
        assert!(!matches_search(&row, "khong-co"));
        assert!(matches_search(&row, ""));
    }

    /// Dữ liệu thật thường lồng: SKU nằm ở `product.sku`, tên kho ở
    /// `warehouse.name`. Gõ đúng chuỗi đang thấy trên bảng phải khớp.
    #[test]
    fn search_reaches_into_nested_objects() {
        let row = json!({
            "id": "inv-1",
            "quantityOnHand": 42,
            "product": { "sku": "978-0-87370-045-0", "name": "Elegant Granite Car" },
            "bin": { "barcode": "BIN-WH-05-Z4-R5-1-1" }
        });
        assert!(matches_search(&row, "978-0-87370-045-0"));
        assert!(matches_search(&row, "granite"));
        assert!(matches_search(&row, "bin-wh-05"));
        assert!(matches_search(&row, "42"));
        assert!(!matches_search(&row, "khong-co"));
    }

    /// Nút ghi phải khai quyền mà handler thật đòi. Không khai thì
    /// `write_permission` rỗng và vai trò chỉ đọc vẫn thấy Thêm/Sửa/Xoá.
    #[test]
    fn crud_config_can_carry_the_backend_write_permission() {
        const FIELDS: &[FormField] = &[FormField::text("Tên", "name", true, "")];
        let config = CrudConfig::new(FIELDS).with_write_permission("warehouses:manage");
        assert_eq!(config.write_permission, "warehouses:manage");
        assert_eq!(config.delete_method, "DELETE");
        assert!(config.create && config.update && config.delete);

        // Mặc định rỗng nghĩa là trang tự chịu trách nhiệm (hành vi cũ).
        assert!(CrudConfig::new(FIELDS).write_permission.is_empty());
        assert!(CrudConfig::read_only(FIELDS).write_permission.is_empty());
    }

    #[test]
    fn parse_meta_reads_total_page_limit_from_envelope() {
        let envelope = json!({
            "data": [{ "id": "1" }],
            "meta": { "total": 137, "page": 3, "limit": 20, "totalPages": 7 }
        });
        assert_eq!(
            parse_meta(&envelope),
            Some(ListMeta {
                total: 137,
                page: 3,
                limit: 20
            })
        );
        // Mảng trần hoặc `{ data }` không meta → trang phân trang client-side.
        assert_eq!(parse_meta(&json!([{ "id": "1" }])), None);
        assert_eq!(parse_meta(&json!({ "data": [{ "id": "1" }] })), None);
        assert_eq!(parse_meta(&json!({ "meta": { "total": 5 } })), None);
    }

    /// `/inventory/ledger` và `/inventory/adjustments` trả meta, nhận
    /// `page`/`limit`; không được bỏ mất tham số lọc có sẵn như `warehouseId`.
    #[test]
    fn build_page_url_keeps_filters_and_sets_page_limit() {
        let url = build_page_url("/inventory/ledger?warehouseId=w1", 2, 20, "", "", false);
        assert_eq!(url, "/inventory/ledger?warehouseId=w1&page=2&limit=20");
        assert!(supports_server_paging("/inventory/ledger"));
        assert!(supports_server_paging("/inventory/adjustments"));
        assert!(supports_server_paging("/inventory"));
        assert!(!supports_server_search("/inventory/ledger"));
        assert!(!supports_server_search("/inventory/adjustments"));
    }

    /// Endpoint kho/phiếu không có `q` thì không gửi để tránh tưởng server lọc;
    /// endpoint có `q` (hoặc `search` như chuyến) gửi đúng chuỗi đã mã hoá.
    #[test]
    fn build_page_url_encodes_search_only_where_supported() {
        let url = build_page_url("/inventory", 1, 20, "SP 01", "ACTIVE", true);
        assert_eq!(
            url,
            "/inventory?page=1&limit=20&q=SP%2001&search=SP%2001&status=ACTIVE"
        );

        let trips = build_page_url("/logistics/trips", 1, 20, "TRP 12", "", true);
        assert!(trips.contains("q=TRP%2012"));
        assert!(trips.contains("search=TRP%2012"));

        let no_search = build_page_url(
            "/client/orders?limit=100&clientId=c1",
            1,
            20,
            "SLG",
            "",
            false,
        );
        assert_eq!(no_search, "/client/orders?clientId=c1&page=1&limit=20");
        assert!(!no_search.contains("q="));
    }

    /// Endpoint trả mảng trần (tasks/waves/branches…) phải giữ nguyên query
    /// gốc (`?limit=200`) và phân trang client-side, không gửi page/limit lạ.
    #[test]
    fn array_endpoints_stay_on_client_pagination() {
        assert!(!supports_server_paging("/warehouses?limit=200"));
        assert!(!supports_server_paging("/tasks"));
        assert!(!supports_server_paging("/client/webhooks"));
        assert!(supports_server_paging("/client/orders?limit=100"));
        assert!(supports_server_paging("/admin/tenants?limit=100"));
    }

    /// Dữ liệu > 50 dòng: với cỡ trang 20 phải tới được bản ghi cũ ở trang 3
    /// (không còn chỉ thấy trang đầu).
    #[test]
    fn client_pagination_reaches_old_records_beyond_fifty() {
        let rows: Vec<Value> = (1..=60)
            .map(|index| json!({ "id": index.to_string() }))
            .collect();
        let page_three = client_page(rows.clone(), 3, 20);
        assert_eq!(page_three.len(), 20);
        assert_eq!(
            page_three.first().and_then(|row| row["id"].as_str()),
            Some("41")
        );
        assert_eq!(
            page_three.last().and_then(|row| row["id"].as_str()),
            Some("60")
        );
        // Trang vượt quá dải → rỗng, không panic.
        assert!(client_page(rows, 4, 20).is_empty());
    }
}
