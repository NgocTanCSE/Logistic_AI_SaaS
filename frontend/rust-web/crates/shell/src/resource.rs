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
use serde_json::{Map, Value};

use shared::api;
use shared::auth::Portal;
use shared::format::{format_currency, format_date, format_datetime, format_number};
use ui::{
    EditorialPageHeader, EditorialSection, Modal, Pagination, Select, StatusLabel, Table,
    TableState,
};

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
            | Self::Bool(key) => key,
        }
    }

    fn value(self, row: &Value) -> String {
        let raw = row.get(self.key());
        let text = raw
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| raw.and_then(Value::as_f64).map(|value| value.to_string()))
            .unwrap_or_default();

        match self {
            Self::Text(_) | Self::Mono(_) => text,
            Self::Currency(_) => format_currency(raw.and_then(Value::as_f64).unwrap_or(0.0)),
            Self::Number(_) => format_number(raw.and_then(Value::as_f64).unwrap_or(0.0)),
            Self::Date(_) => format_date(&text),
            Self::DateTime(_) => format_datetime(&text),
            Self::Bool(_) => {
                if raw.and_then(Value::as_bool) == Some(true) {
                    "Có".to_string()
                } else {
                    "Không".to_string()
                }
            }
        }
    }

    fn class(self) -> &'static str {
        match self {
            Self::Mono(_) => "font-mono text-[11px] text-ink",
            Self::Currency(_) | Self::Number(_) => "tabular-nums text-ink",
            Self::Date(_) | Self::DateTime(_) => "tabular-nums text-ink-faint",
            Self::Bool(_) => "text-ink-soft",
            Self::Text(_) => "text-ink-soft",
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

    /// Ẩn dưới `lg` — cột ít quan trọng nhất.
    pub const fn least(mut self) -> Self {
        self.class = "hidden lg:table-cell";
        self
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
    /// Cho phép xoá bằng `DELETE {delete_path}`; mặc định `{endpoint}/{id}`.
    pub delete: bool,
    /// Đường dẫn xoá riêng, dùng `{id}`. Ví dụ `/warehouses/{id}/soft-delete`.
    pub delete_path: &'static str,
    /// Nhãn nút tạo mới.
    pub create_label: &'static str,
}

impl CrudConfig {
    pub const fn new(fields: &'static [FormField]) -> Self {
        Self {
            fields,
            create: true,
            update: true,
            delete: true,
            delete_path: "",
            create_label: "Thêm mới",
        }
    }

    pub const fn read_only(fields: &'static [FormField]) -> Self {
        Self {
            fields,
            create: false,
            update: false,
            delete: false,
            delete_path: "",
            create_label: "",
        }
    }

    pub const fn create_only(fields: &'static [FormField], label: &'static str) -> Self {
        Self {
            fields,
            create: true,
            update: false,
            delete: false,
            delete_path: "",
            create_label: label,
        }
    }

    pub const fn create_delete(fields: &'static [FormField], label: &'static str) -> Self {
        Self {
            fields,
            create: true,
            update: false,
            delete: true,
            delete_path: "",
            create_label: label,
        }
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
        "PENDING" | "PLANNED" | "IN_PROGRESS" | "INSPECTED" | "SUBMITTED" | "PICKUP_SCHEDULED"
        | "PICKED_UP" | "LOW_STOCK" | "DRAFT" => ui::StatusTone::Warning,
        "FAILED" | "REJECTED" | "RETURNED" | "OUT_OF_STOCK" | "SUSPENDED" | "OVERDUE"
        | "INACTIVE" | "OFFLINE" | "MAINTENANCE" => ui::StatusTone::Danger,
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
        "PLANNED" => "Kế hoạch",
        "DISPATCHED" => "Đã điều",
        "IN_PROGRESS" => "Đang chạy",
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
        "ON_TRIP" => "Đang chạy",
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

fn matches_search(row: &Value, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    row.as_object()
        .map(|object| {
            object.values().any(|value| match value {
                Value::String(text) => text.to_lowercase().contains(needle),
                _ => false,
            })
        })
        .unwrap_or(false)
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
) -> impl IntoView {
    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (status_filter, set_status_filter) = signal(String::new());
    let (query, set_query) = signal(String::new());
    let (page, set_page) = signal(1usize);
    let (form_open, set_form_open) = signal(false);
    let (editing, set_editing) = signal(None::<Value>);
    let (form, set_form) = signal(Map::<String, Value>::new());
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);
    let (notice, set_notice) = signal(None::<String>);
    let (pending_delete, set_pending_delete) = signal(None::<Value>);
    let (deleting, set_deleting) = signal(false);

    let endpoint_stored = StoredValue::new(endpoint);
    let crud = StoredValue::new(crud);

    let reload = move || {
        let endpoint = endpoint_stored.get_value();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(portal, &endpoint).await {
                Ok(value) => {
                    set_rows.set(string_rows(&value));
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

    let total = Signal::derive(move || visible.get().len());
    let total_pages = Signal::derive(move || total.get().div_ceil(per_page.max(1)));
    let page_rows = Signal::derive(move || {
        let all = visible.get();
        let start = (page.get().saturating_sub(1)) * per_page;
        all.into_iter()
            .skip(start)
            .take(per_page)
            .collect::<Vec<_>>()
    });

    let has_actions = crud.get_value().is_some();
    let col_count = columns.len() + usize::from(has_actions);
    let mut table_columns = columns
        .iter()
        .map(|column| {
            if column.class.contains("lg") {
                ui::Column::from_lg(column.label)
            } else if column.class.contains("sm") {
                ui::Column::from_sm(column.label)
            } else {
                ui::Column::always(column.label)
            }
        })
        .collect::<Vec<_>>();
    if has_actions {
        table_columns.push(ui::Column::always("Thao tác"));
    }
    let columns = StoredValue::new(columns);
    let status_key = StoredValue::new(status_key);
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
        spawn_local(async move {
            match api::del(portal, &path).await {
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

    view! {
        <section class="py-2">
            <EditorialPageHeader
                eyebrow=eyebrow
                title=title
                description=description
            />

            <div class="mt-6">
                <EditorialSection title="Danh sách">
                    <div class="mb-3 flex flex-wrap items-end gap-3">
                        {move || {
                            let options = status_options.get_value();
                            if options.is_empty() {
                                return ().into_any();
                            }
                            let choices = std::iter::once(("".to_string(), "Tất cả trạng thái".to_string()))
                                .chain(options.iter().map(|status| {
                                    (status.clone(), status_label(status))
                                }))
                                .collect::<Vec<_>>();
                            view! {
                                <Select
                                    id="resource-status"
                                    label="Trạng thái"
                                    value=status_filter.get()
                                    options=choices
                                    on_change=Callback::new(move |value: String| {
                                        set_status_filter.set(value);
                                        set_page.set(1);
                                    })
                                />
                            }.into_any()
                        }}

                        <label class="flex min-w-[220px] flex-1 flex-col gap-1">
                            <span class="text-[11px] font-medium text-ink-soft">"Tìm kiếm"</span>
                            <input
                                type="search"
                                class="h-9 w-full rounded-md border border-line bg-surface px-2.5 text-[12px] text-ink outline-none placeholder:text-ink-faint focus:border-accent"
                                placeholder="Mã, tên, email…"
                                prop:value=move || query.get()
                                on:input=move |event| {
                                    set_query.set(event_target_value(&event));
                                    set_page.set(1);
                                }
                            />
                        </label>

                        {move || {
                            let Some(config) = crud.get_value() else {
                                return ().into_any();
                            };
                            if !config.create {
                                return ().into_any();
                            }
                            view! {
                                <button
                                    type="button"
                                    class="h-9 rounded-md bg-ink px-3 text-[12px] font-medium text-surface transition-colors hover:bg-ink/90"
                                    on:click=move |_| open_create(())
                                >
                                    {config.create_label}
                                </button>
                            }.into_any()
                        }}
                    </div>

                    {move || notice.get().map(|message| view! {
                        <div class="mb-3 flex items-center justify-between gap-3 border-l-2 border-accent bg-surface px-3 py-2 text-[11px] text-ink-soft">
                            <span>{message}</span>
                            <button
                                type="button"
                                class="text-ink-faint hover:text-ink"
                                aria-label="Đóng thông báo"
                                on:click=move |_| set_notice.set(None)
                            >"×"</button>
                        </div>
                    })}

                    <Table columns=table_columns>
                        <TableState
                            col_span=col_count
                            loading=Signal::derive(move || loading.get())
                            empty=Signal::derive(move || !loading.get() && visible.get().is_empty())
                            error=Signal::derive(move || error.get().unwrap_or_default())
                            empty_title=Signal::derive(move || empty_title.get_value())
                            empty_description=Signal::derive(move || empty_description.get_value())
                            on_retry=retry
                        >
                            {move || {
                                let columns_now = columns.get_value();
                                let status_key_now = status_key.get_value();
                                let config = crud.get_value();
                                page_rows.get().into_iter().map(|row| {
                                    let cells = columns_now.iter().map(|column| {
                                        let class =
                                            format!("px-3 {} {}", column.class, column.cell.class());
                                        let is_status =
                                            !status_key_now.is_empty() && status_key_now == column.cell.key();

                                        if is_status {
                                            let value = row
                                                .get(column.cell.key())
                                                .and_then(Value::as_str)
                                                .unwrap_or_default()
                                                .to_string();
                                            let label = status_label(&value);
                                            let tone = tone(&value);
                                            view! {
                                                <td class=class>
                                                    <StatusLabel tone=tone>{label}</StatusLabel>
                                                </td>
                                            }.into_any()
                                        } else {
                                            view! {
                                                <td class=class>{column.cell.value(&row)}</td>
                                            }.into_any()
                                        }
                                    }).collect_view();

                                    let action_cell = config.map(|config| {
                                        let row_edit = row.clone();
                                        let row_delete = row.clone();
                                        view! {
                                            <td class="whitespace-nowrap px-3 text-right">
                                                {config.update.then(|| view! {
                                                    <button
                                                        type="button"
                                                        class="mr-2 text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2 hover:decoration-accent"
                                                        on:click=move |_| open_edit.run(row_edit.clone())
                                                    >"Sửa"</button>
                                                })}
                                                {config.delete.then(|| view! {
                                                    <button
                                                        type="button"
                                                        class="text-[11px] font-medium text-danger underline decoration-danger/30 underline-offset-2 hover:decoration-danger"
                                                        on:click=move |_| ask_delete.run(row_delete.clone())
                                                    >"Xoá"</button>
                                                })}
                                            </td>
                                        }.into_any()
                                    });

                                    view! {
                                        <tr class="h-9 hover:bg-surface-alt/60">{cells}{action_cell}</tr>
                                    }
                                }).collect_view()
                            }}
                        </TableState>
                    </Table>

                    <Pagination
                        page=page.get()
                        total_pages=total_pages.get()
                        on_change=Callback::new(move |value: usize| set_page.set(value))
                    />
                </EditorialSection>
            </div>

            {move || {
                let Some(config) = crud.get_value() else {
                    return ().into_any();
                };
                // Modal form chỉ render khi mở; lúc đó `form` đã có giá trị khởi tạo
                // nên không cần đồng bộ hai chiều từ signal vào từng ô.
                if !form_open.get() {
                    return ().into_any();
                }
                let modal_title = if editing.get().is_some() { "Sửa bản ghi" } else { "Thêm mới" };
                let fields = config.fields.iter().map(|field| {
                    let field = *field;
                    let key = field.key;
                    let id = format!("crud-{key}");
                    let input_class = "h-9 w-full rounded-md border border-line bg-surface px-2.5 text-[12px] text-ink outline-none placeholder:text-ink-faint focus:border-accent focus:ring-2 focus:ring-accent/15";
                    match field.kind {
                        FieldKind::Select(options) => view! {
                            <div class="flex flex-col gap-1">
                                <label for=id.clone() class="text-[11px] font-medium text-ink-soft">{field.label}</label>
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
                            <label class="flex items-center gap-2 text-[12px] text-ink">
                                <input
                                    type="checkbox"
                                    class="h-4 w-4 rounded-sm border border-line text-accent focus:ring-accent/30"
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
                            <div class="flex flex-col gap-1">
                                <label for=id.clone() class="text-[11px] font-medium text-ink-soft">{field.label}</label>
                                <textarea
                                    id=id
                                    class="h-20 w-full rounded-md border border-line bg-surface p-2.5 text-[12px] text-ink outline-none placeholder:text-ink-faint focus:border-accent focus:ring-2 focus:ring-accent/15"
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
                                <div class="flex flex-col gap-1">
                                    <label for=id.clone() class="text-[11px] font-medium text-ink-soft">{field.label}</label>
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
                    <Modal open=true title=modal_title on_close=Callback::new(move |_| set_form_open.set(false))>
                        <form class="flex flex-col gap-3" on:submit=move |event| {
                            event.prevent_default();
                            submit.run(());
                        }>
                            {fields}
                            {move || form_error.get().map(|message| view! {
                                <p role="alert" class="border-l-2 border-danger py-1 pl-3 text-[11px] text-danger">{message}</p>
                            })}
                            <div class="mt-2 flex items-center justify-end gap-2">
                                <button
                                    type="button"
                                    class="h-9 rounded-md border border-line-strong px-3 text-[12px] font-medium text-ink hover:bg-surface-alt"
                                    on:click=move |_| set_form_open.set(false)
                                >"Huỷ"</button>
                                <button
                                    type="submit"
                                    class="h-9 rounded-md bg-ink px-3 text-[12px] font-medium text-surface hover:bg-ink/90 disabled:opacity-50"
                                    disabled=move || saving.get()
                                >
                                    {move || if saving.get() { "Đang lưu…" } else { "Lưu" }}
                                </button>
                            </div>
                        </form>
                    </Modal>
                }.into_any()
            }}

            {move || {
                let Some(row) = pending_delete.get() else {
                    return ().into_any();
                };
                let code = row.get("trackingCode").or_else(|| row.get("name")).or_else(|| row.get("email")).and_then(Value::as_str).unwrap_or("bản ghi này").to_string();
                view! {
                    <Modal open=true title="Xác nhận xoá" on_close=Callback::new(move |_| set_pending_delete.set(None))>
                        <p class="text-[12px] leading-5 text-ink-soft">
                            "Xoá " <strong class="text-ink">{code}</strong> "? Hành động này không hoàn tác được."
                        </p>
                        <div class="mt-4 flex items-center justify-end gap-2">
                            <button
                                type="button"
                                class="h-9 rounded-md border border-line-strong px-3 text-[12px] font-medium text-ink hover:bg-surface-alt"
                                on:click=move |_| set_pending_delete.set(None)
                            >"Huỷ"</button>
                            <button
                                type="button"
                                class="h-9 rounded-md bg-danger px-3 text-[12px] font-medium text-surface hover:bg-danger/90 disabled:opacity-50"
                                disabled=move || deleting.get()
                                on:click=move |_| confirm_delete.run(())
                            >
                                {move || if deleting.get() { "Đang xoá…" } else { "Xoá" }}
                            </button>
                        </div>
                    </Modal>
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
                <a href=back_href.clone() class="mb-3 inline-flex text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2">
                    {if back_text.is_empty() { "Quay lại".to_string() } else { back_text.clone() }}
                </a>
            })}

            {move || {
                if loading.get() {
                    return view! {
                        <div class="max-w-2xl space-y-3">
                            <div class="h-3 w-40 animate-pulse rounded-sm bg-surface-alt"></div>
                            <div class="h-8 w-72 animate-pulse rounded-sm bg-surface-alt"></div>
                            <div class="h-3 w-full animate-pulse rounded-sm bg-surface-alt"></div>
                        </div>
                    }.into_any();
                }
                if let Some(message) = error.get() {
                    return view! {
                        <EditorialPageHeader
                            eyebrow=eyebrow.clone()
                            title=title.clone()
                            description=description.clone()
                        />
                        <div class="mt-6 max-w-2xl space-y-4">
                            <ui::EmptyNote><span class="text-danger">{message}</span></ui::EmptyNote>
                            <ui::Button variant=ui::ButtonVariant::Secondary on_click=retry>"Thử lại"</ui::Button>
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

                view! {
                    <EditorialPageHeader
                        eyebrow=eyebrow.clone()
                        title=heading
                        description=description.clone()
                    />
                    <div class="mt-6 max-w-2xl">
                        <EditorialSection title="Thông tin">
                            <dl class="divide-y divide-line">
                                {fields.get_value().iter().map(|field| {
                                    let field = *field;
                                    let value = detail_value(&payload, field);
                                    let is_status = matches!(field.kind, DetailKind::Status);
                                    let tone = tone(&value);
                                    view! {
                                        <div class="flex items-baseline justify-between gap-4 py-2">
                                            <dt class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">
                                                {field.label}
                                            </dt>
                                            <dd class="max-w-[60%] text-right text-[12px] text-ink">
                                                {if is_status {
                                                    view! { <StatusLabel tone=tone>{status_label(&value)}</StatusLabel> }.into_any()
                                                } else {
                                                    let class = if matches!(field.kind, DetailKind::Mono) {
                                                        "font-mono text-[11px] text-ink"
                                                    } else if matches!(field.kind, DetailKind::Currency | DetailKind::Number) {
                                                        "tabular-nums text-ink"
                                                    } else {
                                                        "text-ink"
                                                    };
                                                    view! { <span class=class>{value}</span> }.into_any()
                                                }}
                                            </dd>
                                        </div>
                                    }
                                }).collect_view()}
                            </dl>
                        </EditorialSection>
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
}
