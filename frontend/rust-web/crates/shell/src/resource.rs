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
use serde_json::Value;

use shared::api;
use shared::auth::Portal;
use shared::format::{format_currency, format_date, format_datetime, format_number};
use ui::{
    EditorialPageHeader, EditorialSection, Pagination, Select, StatusLabel, Table, TableState,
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
        "PENDING" | "PLANNED" | "IN_PROGRESS" | "INSPECTED" | "SUBMITTED"
        | "PICKUP_SCHEDULED" | "PICKED_UP" | "LOW_STOCK" | "DRAFT" => ui::StatusTone::Warning,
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
    #[prop(default = 20)] per_page: usize,
) -> impl IntoView {
    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (status_filter, set_status_filter) = signal(String::new());
    let (query, set_query) = signal(String::new());
    let (page, set_page) = signal(1usize);

    let endpoint_stored = StoredValue::new(endpoint);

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

    let col_count = columns.len();
    let table_columns = columns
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
                    </div>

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
                                // Clone trong thân closure: `page_rows` là `Fn`, nên
                                // không được move `columns`/`status_key` ra ngoài.
                                let columns_now = columns.get_value();
                                let status_key_now = status_key.get_value();
                                page_rows.get().into_iter().map(|row| {
                                let cells = columns_now.iter().map(|column| {
                                    // Phải gộp cả class responsive của cột: chỉ dùng
                                    // class định dạng thì `<td>` vẫn hiện dù `<th>` đã ẩn.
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

                                view! {
                                    <tr class="h-9 hover:bg-surface-alt/60">{cells}</tr>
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
        </section>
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
        DetailKind::Currency => {
            format_currency(raw.and_then(Value::as_f64).unwrap_or(0.0))
        }
        DetailKind::Number => format_number(raw.and_then(Value::as_f64).unwrap_or(0.0)),
        DetailKind::Date => format_date(raw.and_then(Value::as_str).unwrap_or_default()),
        DetailKind::DateTime => {
            format_datetime(raw.and_then(Value::as_str).unwrap_or_default())
        }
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
