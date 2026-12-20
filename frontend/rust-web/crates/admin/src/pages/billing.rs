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

//! Hoá đơn nền tảng (`/billing`, Super Admin) — chế độ ĐỌC + LÀM.
//!
//! Backend `tenant_admin.rs`:
//! - `GET /admin/billing` (`billing:read`, `require_admin_or`) trả object tổng
//!   hợp: `tenants`, `activeTenants`, `pendingTenants`, `invoices`,
//!   `unpaidInvoices`, `unpaidAmount`, `revenue` + `data` (bản tóm tắt hoá
//!   đơn) + `meta`.
//! - `GET /admin/billing/invoices` (`billing:read`) trả **mảng** hoá đơn nền
//!   tảng (không lọc/phân trang phía BE): mỗi phần tử là `to_jsonb(invoices)`
//!   đã camelize — `id`, `invoiceNumber`, `tenantId`, `totalAmount`, `status`,
//!   `issuedAt`, `dueDate`, `paidAt` — kèm `tenant: to_jsonb("Tenant")` (camel)
//!   và `client: null`.
//! - `POST /admin/billing/invoices` (`require_super_admin` + app `platform`)
//!   nhận `{ tenantId, totalAmount (> 0), status? }` (PENDING|PAID|VOID|OVERDUE,
//!   mặc định PENDING). Handler **không** nhận `dueDate`/`issuedAt` — `due_at`
//!   để NULL, `issued_at` lấy mặc định DB.
//! - `POST /admin/billing/payments` (`require_super_admin` + app `platform`)
//!   nhận `{ invoiceId, amount (> 0), method? }` (mặc định BANK_TRANSFER; không
//!   có `transactionId`). BE tự chuyển hoá đơn sang PAID khi `amount + 0.01 >=
//!   totalAmount`; trả `{ ok, id, amount, method, status, createdAt }`.
//!
//! Trang gồm: chỉ số tổng hợp, bảng hoá đơn (lọc trạng thái, 4 trạng thái), hai
//! Drawer tạo hoá đơn và ghi thanh toán. Ghi đòi Super Admin nên nút ẩn khi
//! thiếu quyền.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use std::sync::Arc;

use shared::api::{self, ApiError};
use shared::auth::{self, Portal};
use shared::format::{format_currency, format_date, format_datetime, format_number};
use shell::resource::status_label;
use ui::{
    Button, ButtonSize, ButtonVariant, Column, DataTable, Drawer, EmptyState, ErrorState, Input,
    LoadingRows, PageBar, Panel, PartialBanner, Select, Stat, StatRow, StatusChip, StatusTone,
};

const INVOICE_STATUSES: &[(&str, &str)] = &[
    ("PENDING", "Chờ thanh toán"),
    ("PAID", "Đã thanh toán"),
    ("OVERDUE", "Quá hạn"),
    ("VOID", "Đã huỷ"),
];

const PAYMENT_METHODS: &[(&str, &str)] = &[
    ("BANK_TRANSFER", "Chuyển khoản"),
    ("CASH", "Tiền mặt"),
    ("CARD", "Thẻ"),
];

fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| value.as_array().cloned())
        .unwrap_or_default()
}

fn text_of(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn number_of(row: &Value, key: &str) -> f64 {
    row.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

/// Tổng tiền hoá đơn: backend trả `totalAmount`; chấp nhận thêm `amount` của
/// bản ghi cũ để không hiện 0 khi thiếu `totalAmount`.
fn invoice_total(row: &Value) -> f64 {
    let total = number_of(row, "totalAmount");
    if total > 0.0 {
        total
    } else {
        number_of(row, "amount")
    }
}

/// Tên tenant trong bản ghi hoá đơn: `tenant.name` (object lồng từ
/// `list_platform_invoices`) hoặc `tenantName`/`tenant` dạng chuỗi (bản tóm
/// tắt của `/admin/billing`). Nếu không có trường tenant thì rơi về
/// `clientName` để bảng vẫn đọc được.
fn tenant_label(row: &Value) -> String {
    if let Some(name) = row
        .get("tenant")
        .and_then(|tenant| tenant.get("name"))
        .and_then(Value::as_str)
    {
        if !name.trim().is_empty() {
            return name.to_string();
        }
    }
    for key in ["tenantName", "tenant", "clientName"] {
        if let Some(text) = row.get(key).and_then(Value::as_str) {
            if !text.trim().is_empty() {
                return text.to_string();
            }
        }
    }
    "—".to_string()
}

fn invoice_status_label(status: &str) -> String {
    match status {
        "PENDING" => "Chờ thanh toán".to_string(),
        "PAID" => "Đã thanh toán".to_string(),
        "OVERDUE" => "Quá hạn".to_string(),
        "VOID" => "Đã huỷ".to_string(),
        "" => "—".to_string(),
        other => status_label(other),
    }
}

fn invoice_status_tone(status: &str) -> StatusTone {
    match status {
        "PAID" => StatusTone::Success,
        "OVERDUE" => StatusTone::Danger,
        "VOID" => StatusTone::Neutral,
        _ => StatusTone::Warning,
    }
}

fn is_payable(status: &str) -> bool {
    !matches!(status, "PAID" | "VOID")
}

fn can_write() -> bool {
    auth::current(Portal::Admin).is_some_and(|session| session.role == "SUPER_ADMIN")
}

fn error_message(err: ApiError) -> String {
    if matches!(err, ApiError::Forbidden) {
        "Tài khoản không có quyền thực hiện thao tác này.".to_string()
    } else {
        err.message()
    }
}

fn parse_amount(raw: &str, label: &str) -> Result<f64, String> {
    let trimmed = raw.trim().replace(['.', ',', ' '], "");
    if trimmed.is_empty() {
        return Err(format!("{label} là bắt buộc."));
    }
    let value = trimmed
        .parse::<f64>()
        .map_err(|_| format!("{label} phải là số."))?;
    if !value.is_finite() || value <= 0.0 {
        return Err(format!("{label} phải lớn hơn 0."));
    }
    Ok(value)
}

// ---------------------------------------------------------------------------
// Drawer tạo hoá đơn: POST /admin/billing/invoices
// ---------------------------------------------------------------------------

#[component]
fn CreateInvoiceDrawer(
    open: Signal<bool>,
    on_close: Callback<()>,
    on_created: Callback<String>,
) -> impl IntoView {
    let (tenants, set_tenants) = signal(Vec::<Value>::new());
    let (tenants_error, set_tenants_error) = signal(None::<String>);
    let (tenant_id, set_tenant_id) = signal(String::new());
    let (amount, set_amount) = signal(String::new());
    let (status, set_status) = signal("PENDING".to_string());
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    // Tải danh sách tenant mỗi lần mở drawer (tạo tenant mới ở tab khác vẫn thấy).
    Effect::new(move |_| {
        if !open.get() {
            return;
        }
        set_tenant_id.set(String::new());
        set_amount.set(String::new());
        set_status.set("PENDING".to_string());
        set_form_error.set(None);
        set_saving.set(false);
        set_tenants_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Admin, "/admin/tenants?limit=100").await {
                Ok(value) => {
                    let rows = rows_of(&value);
                    set_tenant_id.set(
                        rows.first()
                            .map(|row| text_of(row, "id"))
                            .unwrap_or_default(),
                    );
                    set_tenants.set(rows);
                    set_tenants_error.set(None);
                }
                Err(err) => {
                    set_tenants.set(Vec::new());
                    set_tenants_error.set(Some(format!(
                        "Không tải được danh sách tenant: {}",
                        err.message()
                    )));
                }
            }
        });
    });

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let tenant = tenant_id.get_untracked();
        if tenant.is_empty() {
            set_form_error.set(Some("Chọn tenant nhận hoá đơn.".to_string()));
            return;
        }
        let total = match parse_amount(&amount.get_untracked(), "Tổng tiền") {
            Ok(value) => value,
            Err(message) => {
                set_form_error.set(Some(message));
                return;
            }
        };
        let status_value = status.get_untracked();
        let body = json!({
            "tenantId": tenant,
            "totalAmount": total,
            "status": status_value,
        });
        set_saving.set(true);
        set_form_error.set(None);
        spawn_local(async move {
            match api::post(Portal::Admin, "/admin/billing/invoices", &body).await {
                Ok(value) => {
                    let number = text_of(&value, "invoiceNumber");
                    on_created.run(if number.is_empty() {
                        format!("Đã tạo hoá đơn {}.", format_currency(total))
                    } else {
                        format!("Đã tạo hoá đơn {number} ({})", format_currency(total))
                    });
                }
                Err(err) => set_form_error.set(Some(error_message(err))),
            }
            set_saving.set(false);
        });
    });

    let tenant_options = move || {
        tenants
            .get()
            .iter()
            .map(|row| {
                let name = text_of(row, "name");
                let slug = text_of(row, "slug");
                let label = if slug.is_empty() {
                    name
                } else {
                    format!("{name} · {slug}")
                };
                (text_of(row, "id"), label)
            })
            .collect::<Vec<_>>()
    };
    let status_options = INVOICE_STATUSES
        .iter()
        .map(|(value, label)| ((*value).to_string(), (*label).to_string()))
        .collect::<Vec<_>>();

    view! {
        <Drawer open=open title="Tạo hoá đơn nền tảng" on_close=on_close>
            <form class="flex flex-col gap-3" on:submit=move |event| {
                event.prevent_default();
                submit.run(());
            }>
                {move || tenants_error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}
                <Select
                    id="invoice-tenant"
                    label="Tenant"
                    value=tenant_id.get()
                    options=tenant_options()
                    disabled=saving.get() || tenants.get().is_empty()
                    on_change=Callback::new(move |value: String| {
                        set_tenant_id.set(value);
                        set_form_error.set(None);
                    })
                />
                <Input
                    id="invoice-amount"
                    label="Tổng tiền (₫)"
                    value=amount.get()
                    placeholder="0"
                    disabled=saving.get()
                    on_input=Callback::new(move |value: String| {
                        set_amount.set(value);
                        set_form_error.set(None);
                    })
                />
                <Select
                    id="invoice-status"
                    label="Trạng thái"
                    value=status.get()
                    options=status_options.clone()
                    disabled=saving.get()
                    on_change=Callback::new(move |value: String| {
                        set_status.set(value);
                        set_form_error.set(None);
                    })
                />
                <p class="text-[11px] text-ink-faint">
                    "Số hoá đơn do máy chủ sinh (INV-xxxxxx). Ngày phát hành lấy thời điểm tạo."
                </p>
                {move || form_error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}
                <div class="mt-2 flex items-center justify-end gap-2">
                    <Button variant=ButtonVariant::Secondary on_click=on_close>
                        "Huỷ"
                    </Button>
                    <Button
                        variant=ButtonVariant::Primary
                        button_type="submit"
                        disabled=saving.get() || tenants.get().is_empty()
                    >
                        {move || if saving.get() { "Đang tạo…" } else { "Tạo hoá đơn" }}
                    </Button>
                </div>
            </form>
        </Drawer>
    }
}

// ---------------------------------------------------------------------------
// Drawer ghi thanh toán: POST /admin/billing/payments
// ---------------------------------------------------------------------------

#[component]
fn PaymentDrawer(
    invoice: Signal<Value>,
    open: Signal<bool>,
    on_close: Callback<()>,
    on_recorded: Callback<String>,
) -> impl IntoView {
    let (amount, set_amount) = signal(String::new());
    let (method, set_method) = signal("BANK_TRANSFER".to_string());
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    Effect::new(move |_| {
        if !open.get() {
            return;
        }
        let current = invoice.get_untracked();
        let total = invoice_total(&current);
        set_amount.set(if total > 0.0 {
            format!("{}", total.round() as i64)
        } else {
            String::new()
        });
        set_method.set("BANK_TRANSFER".to_string());
        set_form_error.set(None);
        set_saving.set(false);
    });

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let current = invoice.get_untracked();
        let invoice_id = text_of(&current, "id");
        if invoice_id.is_empty() {
            set_form_error.set(Some("Thiếu mã hoá đơn.".to_string()));
            return;
        }
        let amount_value = match parse_amount(&amount.get_untracked(), "Số tiền thanh toán") {
            Ok(value) => value,
            Err(message) => {
                set_form_error.set(Some(message));
                return;
            }
        };
        let method_value = method.get_untracked();
        let body = json!({
            "invoiceId": invoice_id,
            "amount": amount_value,
            "method": method_value,
        });
        let invoice_number = text_of(&current, "invoiceNumber");
        set_saving.set(true);
        set_form_error.set(None);
        spawn_local(async move {
            match api::post(Portal::Admin, "/admin/billing/payments", &body).await {
                Ok(value) => {
                    let paid = number_of(&value, "amount");
                    let reference = if invoice_number.is_empty() {
                        "hoá đơn".to_string()
                    } else {
                        format!("hoá đơn {invoice_number}")
                    };
                    on_recorded.run(format!(
                        "Đã ghi thanh toán {} cho {}.",
                        format_currency(if paid > 0.0 { paid } else { amount_value }),
                        reference,
                    ));
                }
                Err(err) => set_form_error.set(Some(error_message(err))),
            }
            set_saving.set(false);
        });
    });

    let method_options = PAYMENT_METHODS
        .iter()
        .map(|(value, label)| ((*value).to_string(), (*label).to_string()))
        .collect::<Vec<_>>();

    view! {
        <Drawer open=open title="Ghi thanh toán nền tảng" on_close=on_close>
            {move || {
                let current = invoice.get();
                let invoice_number = text_of(&current, "invoiceNumber");
                let total = invoice_total(&current);
                let tenant = tenant_label(&current);
                view! {
                    <form class="flex flex-col gap-3" on:submit=move |event| {
                        event.prevent_default();
                        submit.run(());
                    }>
                        <div class="rounded-[10px] border border-line bg-surface-alt/40 px-4 py-3 text-[12px] text-ink-soft">
                            <p class="text-[13px] font-medium text-ink">
                                {if invoice_number.is_empty() { "Hoá đơn".to_string() } else { invoice_number.clone() }}
                            </p>
                            <p class="mt-1">
                                {format!("{tenant} · {}", format_currency(total))}
                            </p>
                        </div>
                        <Input
                            id="platform-payment-amount"
                            label="Số tiền thanh toán (₫)"
                            value=amount.get()
                            placeholder="0"
                            disabled=saving.get()
                            on_input=Callback::new(move |value: String| set_amount.set(value))
                        />
                        <Select
                            id="platform-payment-method"
                            label="Phương thức"
                            value=method.get()
                            options=method_options.clone()
                            disabled=saving.get()
                            on_change=Callback::new(move |value: String| set_method.set(value))
                        />
                        <p class="text-[11px] text-ink-faint">
                            "Trả đủ tổng tiền sẽ chuyển hoá đơn sang Đã thanh toán. Hoá đơn đã thanh toán hoặc đã huỷ không ghi được."
                        </p>
                        {move || form_error.get().map(|message| view! {
                            <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                        })}
                        <div class="mt-2 flex items-center justify-end gap-2">
                            <Button variant=ButtonVariant::Secondary on_click=on_close>
                                "Huỷ"
                            </Button>
                            <Button variant=ButtonVariant::Primary button_type="submit" disabled=saving.get()>
                                {move || if saving.get() { "Đang ghi…" } else { "Ghi thanh toán" }}
                            </Button>
                        </div>
                    </form>
                }
            }}
        </Drawer>
    }
}

#[derive(Debug, Clone, Default)]
struct Summary {
    tenants: f64,
    active_tenants: f64,
    pending_tenants: f64,
    invoices: f64,
    unpaid_invoices: f64,
    unpaid_amount: f64,
    revenue: f64,
}

fn summary_from(value: &Value) -> Summary {
    Summary {
        tenants: number_of(value, "tenants"),
        active_tenants: number_of(value, "activeTenants"),
        pending_tenants: number_of(value, "pendingTenants"),
        invoices: number_of(value, "invoices"),
        unpaid_invoices: number_of(value, "unpaidInvoices"),
        unpaid_amount: number_of(value, "unpaidAmount"),
        revenue: number_of(value, "revenue"),
    }
}

#[component]
pub fn BillingPage() -> impl IntoView {
    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (summary, set_summary) = signal(Summary::default());
    let (summary_error, set_summary_error) = signal(None::<String>);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (filter, set_filter) = signal(String::new());

    let (create_open, set_create_open) = signal(false);
    let (pay_open, set_pay_open) = signal(false);
    let (pay_invoice, set_pay_invoice) = signal(Value::Null);

    let may_write = can_write();

    Effect::new(move |_| {
        let _ = reload.get();
        set_loading.set(true);
        set_error.set(None);
        // Hai endpoint độc lập: bảng hoá đơn là chính, tổng hợp chỉ là băng
        // chỉ số — tổng hợp lỗi không được chặn bảng.
        spawn_local(async move {
            match api::get(Portal::Admin, "/admin/billing").await {
                Ok(value) => {
                    set_summary.set(summary_from(&value));
                    set_summary_error.set(None);
                }
                Err(err) => set_summary_error.set(Some(format!(
                    "Không tải được số tổng hợp: {}",
                    err.message()
                ))),
            }
        });
        spawn_local(async move {
            match api::get(Portal::Admin, "/admin/billing/invoices").await {
                Ok(value) => {
                    set_rows.set(rows_of(&value));
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(error_message(err)));
                    set_loading.set(false);
                }
            }
        });
    });

    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));

    let open_create = Callback::new(move |_: ()| {
        set_notice.set(None);
        set_create_open.set(true);
    });

    let open_payment = Callback::new(move |row: Value| {
        set_notice.set(None);
        set_pay_invoice.set(row);
        set_pay_open.set(true);
    });

    let filter_options: Vec<(&str, &str)> = vec![
        ("", "Tất cả"),
        ("PENDING", "Chờ thanh toán"),
        ("OVERDUE", "Quá hạn"),
        ("PAID", "Đã thanh toán"),
        ("VOID", "Đã huỷ"),
    ];

    let build_rows = move || {
        rows.get()
            .into_iter()
            .filter(|row| {
                let wanted = filter.get();
                wanted.is_empty() || text_of(row, "status") == wanted
            })
            .map(|row| {
                let number = text_of(&row, "invoiceNumber");
                let tenant = tenant_label(&row);
                let amount = invoice_total(&row);
                let issued = text_of(&row, "issuedAt");
                let issued = if issued.is_empty() {
                    "—".to_string()
                } else {
                    format_datetime(&issued)
                };
                // `GET /admin/billing/invoices` trả bản ghi `to_jsonb(invoices)`
                // đã camelize nên cột `due_at` thành `dueAt`; `POST` dùng
                // `platform_invoice_json` trả khoá `dueDate`. Đọc cả hai.
                let due_raw = if text_of(&row, "dueAt").is_empty() {
                    text_of(&row, "dueDate")
                } else {
                    text_of(&row, "dueAt")
                };
                let due = if due_raw.is_empty() {
                    "—".to_string()
                } else {
                    format_date(&due_raw)
                };
                let status = text_of(&row, "status");
                let status_cell = status.clone();
                let status_table = status.clone();
                let pay_cb = {
                    let row_value = row.clone();
                    Callback::new(move |_: ()| open_payment.run(row_value.clone()))
                };
                let mut cells: Vec<ChildrenFn> = vec![
                    Arc::new(move || {
                        view! {
                            <span class="block font-mono text-[12px] font-semibold text-ink">
                                {if number.is_empty() { "—".to_string() } else { number.clone() }}
                            </span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="block text-[12px] text-ink-soft">{tenant.clone()}</span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="block tabular-nums text-[12px] text-ink">
                                {format_currency(amount)}
                            </span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="block tabular-nums text-[12px] text-ink-soft">{issued.clone()}</span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="block tabular-nums text-[12px] text-ink-soft">{due.clone()}</span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        let chip_label = invoice_status_label(&status_cell);
                        let chip_tone = invoice_status_tone(&status_cell);
                        view! {
                            <StatusChip tone=chip_tone>{chip_label}</StatusChip>
                        }
                        .into_any()
                    }) as ChildrenFn,
                ];
                if may_write {
                    cells.push(Arc::new(move || {
                        let payable = is_payable(&status_table);
                        view! {
                            <span class="flex items-center justify-end whitespace-nowrap">
                                {payable.then(|| view! {
                                    <Button
                                        size=ButtonSize::Sm
                                        variant=ButtonVariant::Primary
                                        on_click=pay_cb
                                    >
                                        "Ghi thanh toán"
                                    </Button>
                                })}
                            </span>
                        }
                        .into_any()
                    }) as ChildrenFn);
                }
                cells
            })
            .collect::<Vec<_>>()
    };

    let stats = move || {
        let value = summary.get();
        vec![
            Stat::new("Tổng doanh thu", format_currency(value.revenue)).headline(true),
            Stat::new("Chưa thu", format_currency(value.unpaid_amount)),
            Stat::new("Hoá đơn", format_number(value.invoices)),
            Stat::new("Hoá đơn chưa thu", format_number(value.unpaid_invoices)),
            Stat::new("Tenant", format_number(value.tenants)),
            Stat::new("Tenant hoạt động", format_number(value.active_tenants)),
            Stat::new("Tenant chờ duyệt", format_number(value.pending_tenants)),
        ]
    };

    let empty_title = move || {
        if filter.get().is_empty() {
            "Chưa có hoá đơn".to_string()
        } else {
            "Không có hoá đơn ở trạng thái này".to_string()
        }
    };

    view! {
        <section class="py-2">
            <PageBar
                eyebrow="NỀN TẢNG · HOÁ ĐƠN"
                title="Hoá đơn nền tảng"
                description="Doanh thu, hoá đơn theo tenant và ghi nhận thanh toán nền tảng."
                actions=view! {
                    {may_write.then(|| view! {
                        <Button variant=ButtonVariant::Primary on_click=open_create>
                            "Tạo hoá đơn"
                        </Button>
                    })}
                }
                .into_any()
            />

            <div class="mt-4 space-y-4">
                {move || notice.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Success>
                        <span class="flex-1">{message}</span>
                        <button
                            type="button"
                            class="ml-auto text-ink-faint hover:text-ink"
                            aria-label="Đóng thông báo"
                            on:click=move |_| set_notice.set(None)
                        >"×"</button>
                    </PartialBanner>
                })}

                {move || summary_error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Warning>{message}</PartialBanner>
                })}

                {move || {
                    if loading.get() {
                        return view! { <LoadingRows columns=4 rows=2 /> }.into_any();
                    }
                    if error.get().is_some() {
                        return ().into_any();
                    }
                    view! { <StatRow stats=stats() /> }.into_any()
                }}

                <Panel index="01" label="HOÁ ĐƠN" title="Danh sách hoá đơn">
                    <div class="mb-3 flex flex-wrap gap-1.5" role="group" aria-label="Lọc hoá đơn">
                        {filter_options.iter().map(|(value, label)| {
                            let option_value = (*value).to_string();
                            let option_check = option_value.clone();
                            let option_aria = option_value.clone();
                            let option_label = (*label).to_string();
                            view! {
                                <button
                                    type="button"
                                    class=move || {
                                        let variant = if option_check == filter.get() {
                                            "bg-ink text-surface shadow-sm"
                                        } else {
                                            "text-ink-soft hover:bg-surface-alt hover:text-ink"
                                        };
                                        format!(
                                            "h-10 rounded-[8px] px-3.5 text-[13px] font-medium transition-colors {}",
                                            variant,
                                        )
                                    }
                                    aria-pressed=move || (option_aria == filter.get()).to_string()
                                    on:click=move |_| set_filter.set(option_value.clone())
                                >
                                    {option_label.clone()}
                                </button>
                            }
                        }).collect_view()}
                    </div>

                    {move || {
                        if loading.get() {
                            return view! { <LoadingRows columns=6 rows=4 /> }.into_any();
                        }
                        if let Some(message) = error.get() {
                            return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                        }
                        let build = build_rows();
                        if build.is_empty() {
                            return view! {
                                <EmptyState
                                    title=empty_title()
                                    description="Hoá đơn phát hành cho tenant sẽ hiện ở đây."
                                    action=view! {
                                        {may_write.then(|| view! {
                                            <Button variant=ButtonVariant::Secondary on_click=open_create>
                                                "Tạo hoá đơn"
                                            </Button>
                                        })}
                                    }
                                    .into_any()
                                />
                            }
                            .into_any();
                        }
                        let mut columns = vec![
                            Column::identity("Hoá đơn"),
                            Column::from_sm("Tenant"),
                            Column::num("Tổng"),
                            Column::from_lg("Phát hành"),
                            Column::from_lg("Đến hạn"),
                            Column::always("Trạng thái"),
                        ];
                        if may_write {
                            columns.push(Column::right("Thao tác"));
                        }
                        view! { <DataTable columns=columns rows=build /> }.into_any()
                    }}
                </Panel>
            </div>

            <CreateInvoiceDrawer
                open=Signal::derive(move || create_open.get())
                on_close=Callback::new(move |_: ()| set_create_open.set(false))
                on_created=Callback::new(move |message: String| {
                    set_create_open.set(false);
                    set_notice.set(Some(message));
                    set_reload.update(|value| *value += 1);
                })
            />

            <PaymentDrawer
                invoice=Signal::derive(move || pay_invoice.get())
                open=Signal::derive(move || pay_open.get())
                on_close=Callback::new(move |_: ()| set_pay_open.set(false))
                on_recorded=Callback::new(move |message: String| {
                    set_pay_open.set(false);
                    set_notice.set(Some(message));
                    set_reload.update(|value| *value += 1);
                })
            />
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tenant_label_reads_nested_and_flat_shapes() {
        let nested = json!({ "tenant": { "name": "An Phát" } });
        assert_eq!(tenant_label(&nested), "An Phát");
        let flat = json!({ "tenantName": "Demo Logistics" });
        assert_eq!(tenant_label(&flat), "Demo Logistics");
        let summary = json!({ "tenant": "Tenant A" });
        assert_eq!(tenant_label(&summary), "Tenant A");
        let client = json!({ "clientName": "Công ty TNHH An Phát" });
        assert_eq!(tenant_label(&client), "Công ty TNHH An Phát");
        assert_eq!(tenant_label(&json!({})), "—");
    }

    #[test]
    fn invoice_total_prefers_backend_total_amount() {
        assert_eq!(
            invoice_total(&json!({ "totalAmount": 250000.0 })),
            250_000.0
        );
        assert_eq!(invoice_total(&json!({ "amount": 100000.0 })), 100_000.0);
        assert_eq!(invoice_total(&json!({})), 0.0);
    }

    #[test]
    fn amount_parsing_validates() {
        assert_eq!(parse_amount("1500000", "x"), Ok(1_500_000.0));
        assert_eq!(parse_amount("1.500.000", "x"), Ok(1_500_000.0));
        assert!(parse_amount("", "x").is_err());
        assert!(parse_amount("0", "x").is_err());
        assert!(parse_amount("-100", "x").is_err());
        assert!(parse_amount("abc", "x").is_err());
    }

    #[test]
    fn payable_states_exclude_paid_and_void() {
        assert!(is_payable("PENDING"));
        assert!(is_payable("OVERDUE"));
        assert!(!is_payable("PAID"));
        assert!(!is_payable("VOID"));
    }

    #[test]
    fn summary_reads_overview_fields() {
        let value = json!({
            "tenants": 12,
            "activeTenants": 9,
            "pendingTenants": 2,
            "invoices": 30,
            "unpaidInvoices": 7,
            "unpaidAmount": 12500000.0,
            "revenue": 88000000.0,
        });
        let summary = summary_from(&value);
        assert_eq!(summary.tenants, 12.0);
        assert_eq!(summary.active_tenants, 9.0);
        assert_eq!(summary.pending_tenants, 2.0);
        assert_eq!(summary.invoices, 30.0);
        assert_eq!(summary.unpaid_invoices, 7.0);
        assert_eq!(summary.unpaid_amount, 12_500_000.0);
        assert_eq!(summary.revenue, 88_000_000.0);
    }
}
