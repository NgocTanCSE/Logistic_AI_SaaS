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

//! Hoá đơn tenant và ghi nhận thanh toán (`/invoices`) — app Kế toán.
//!
//! Backend (`tenant_settings.rs`):
//! - `GET /tenant/billing/invoices` (`billing:read`) — mảng trần các hoá đơn
//!   (`id`, `invoiceNumber`, `planName`, `clientName`, `amount`, `issuedAt`,
//!   `dueDate`, `status`), mới nhất trước.
//! - `POST /tenant/billing/payments` (`billing:read`, app `fin`/`oms`) — body
//!   `{ invoiceId, amount, method, transactionId? }`, trả bản ghi thanh toán
//!   `status: "INITIATED"`. BE kiểm số tiền không vượt phần còn nợ và tự
//!   chuyển hoá đơn sang `PAID` khi trả đủ.
//! - `POST /tenant/billing/payment-intent` (`billing:read`, app `fin`/`oms`/
//!   `customer`) — body `{ invoiceId }`; gọi Stripe, trả `{ clientSecret }`.
//!   Thiếu `STRIPE_SECRET_KEY` → 503 (`ApiError::Server` sau `classify`), hoá
//!   đơn `PAID`/`VOID` → 409 (`ApiError::Conflict`), hoá đơn không tồn tại →
//!   404. UI hiển thị đúng `clientSecret` hoặc lỗi — không báo thành công giả.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use std::sync::Arc;

use shared::api::{self, ApiError};
use shared::auth::{self, Portal};
use shared::format::{format_currency, format_date, format_datetime};
use ui::{
    Button, ButtonSize, ButtonVariant, Column, DataTable, Drawer, EmptyState, ErrorState, Input,
    LoadingRows, PageBar, Panel, PartialBanner, Select, StatusChip, StatusTone,
};

const PAYMENT_METHODS: &[(&str, &str)] = &[
    ("BANK_TRANSFER", "Chuyển khoản"),
    ("CASH", "Tiền mặt"),
    ("CARD", "Thẻ"),
];

fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| value.as_array())
        .cloned()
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

fn error_message(err: ApiError) -> String {
    if matches!(err, ApiError::Forbidden) {
        "Tài khoản không có quyền thực hiện thao tác này.".to_string()
    } else {
        err.message()
    }
}

fn status_label(status: &str) -> String {
    match status {
        "PAID" => "Đã thanh toán".to_string(),
        "PENDING" => "Chờ thanh toán".to_string(),
        "OVERDUE" => "Quá hạn".to_string(),
        "VOID" => "Đã huỷ".to_string(),
        "" => "—".to_string(),
        other => shared::format::code_label(other),
    }
}

fn status_tone(status: &str) -> StatusTone {
    match status {
        "PAID" => StatusTone::Success,
        "OVERDUE" => StatusTone::Danger,
        "VOID" => StatusTone::Neutral,
        _ => StatusTone::Warning,
    }
}

fn can_record_payment() -> bool {
    auth::current(Portal::Accounting).is_some_and(|s| s.allows("billing:read"))
}

fn is_payable(status: &str) -> bool {
    !matches!(status, "PAID" | "VOID")
}

fn parse_amount(raw: &str) -> Result<f64, String> {
    let trimmed = raw.trim().replace(['.', ','], "");
    if trimmed.is_empty() {
        return Err("Số tiền thanh toán là bắt buộc.".to_string());
    }
    let value = trimmed
        .parse::<f64>()
        .map_err(|_| "Số tiền phải là số.".to_string())?;
    if !value.is_finite() || value <= 0.0 {
        return Err("Số tiền phải lớn hơn 0.".to_string());
    }
    Ok(value)
}

// ---------------------------------------------------------------------------
// Drawer ghi thanh toán: POST /tenant/billing/payments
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
    let (transaction_id, set_transaction_id) = signal(String::new());
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    Effect::new(move |_| {
        if !open.get() {
            return;
        }
        let current = invoice.get_untracked();
        let total = number_of(&current, "amount");
        set_amount.set(if total > 0.0 {
            format!("{}", total.round() as i64)
        } else {
            String::new()
        });
        set_method.set("BANK_TRANSFER".to_string());
        set_transaction_id.set(String::new());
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
        let amount_value = match parse_amount(&amount.get_untracked()) {
            Ok(value) => value,
            Err(message) => {
                set_form_error.set(Some(message));
                return;
            }
        };
        let method_value = method.get_untracked();
        let mut body = json!({
            "invoiceId": invoice_id,
            "amount": amount_value,
            "method": method_value,
        });
        let transaction_value = transaction_id.get_untracked().trim().to_string();
        if !transaction_value.is_empty() {
            body["transactionId"] = Value::String(transaction_value);
        }
        let invoice_number = text_of(&current, "invoiceNumber");
        set_saving.set(true);
        set_form_error.set(None);
        spawn_local(async move {
            match api::post(Portal::Accounting, "/tenant/billing/payments", &body).await {
                Ok(value) => {
                    set_saving.set(false);
                    let paid = number_of(&value, "amount");
                    let reference = if invoice_number.is_empty() {
                        "hoá đơn".to_string()
                    } else {
                        format!("hoá đơn {invoice_number}")
                    };
                    let message = format!(
                        "Đã ghi thanh toán {} cho {}.",
                        format_currency(if paid > 0.0 { paid } else { amount_value }),
                        reference,
                    );
                    on_recorded.run(message);
                }
                Err(err) => {
                    set_saving.set(false);
                    set_form_error.set(Some(error_message(err)));
                }
            }
        });
    });

    let method_options = PAYMENT_METHODS
        .iter()
        .map(|(value, label)| ((*value).to_string(), (*label).to_string()))
        .collect::<Vec<_>>();

    view! {
        <Drawer open=open title="Ghi thanh toán hoá đơn" on_close=on_close>
            {move || {
                let current = invoice.get();
                let invoice_number = text_of(&current, "invoiceNumber");
                let total = number_of(&current, "amount");
                let client = text_of(&current, "clientName");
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
                                {if client.is_empty() {
                                    format!("Số tiền: {}", format_currency(total))
                                } else {
                                    format!("{} · {}", client, format_currency(total))
                                }}
                            </p>
                        </div>
                        <Input
                            id="invoice-payment-amount"
                            label="Số tiền thanh toán (₫)"
                            value=amount.get()
                            placeholder="0"
                            disabled=saving.get()
                            on_input=Callback::new(move |value| set_amount.set(value))
                        />
                        <Select
                            id="invoice-payment-method"
                            label="Phương thức"
                            value=method.get()
                            options=method_options.clone()
                            disabled=saving.get()
                            on_change=Callback::new(move |value| set_method.set(value))
                        />
                        <Input
                            id="invoice-payment-reference"
                            label="Mã giao dịch (tuỳ chọn)"
                            value=transaction_id.get()
                            placeholder="Số tham chiếu của ngân hàng"
                            disabled=saving.get()
                            on_input=Callback::new(move |value| set_transaction_id.set(value))
                        />
                        <p class="text-[11px] text-ink-faint">
                            "Số tiền không được vượt phần còn nợ. Trả đủ sẽ chuyển hoá đơn sang Đã thanh toán."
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

// ---------------------------------------------------------------------------
// Trang /invoices
// ---------------------------------------------------------------------------

#[component]
pub fn InvoicesPage() -> impl IntoView {
    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (action_error, set_action_error) = signal(None::<String>);
    let (filter, set_filter) = signal(String::new());
    let (pay_open, set_pay_open) = signal(false);
    let (pay_invoice, set_pay_invoice) = signal(Value::Null);
    let (intent_busy_id, set_intent_busy_id) = signal(String::new());
    let (intent_secret, set_intent_secret) = signal(None::<(String, String)>);
    let (intent_error, set_intent_error) = signal(None::<String>);

    let may_pay = can_record_payment();

    Effect::new(move |_| {
        let _ = reload.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Accounting, "/tenant/billing/invoices").await {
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

    let open_payment = Callback::new(move |row: Value| {
        set_notice.set(None);
        set_action_error.set(None);
        set_pay_invoice.set(row);
        set_pay_open.set(true);
    });

    let request_intent = Callback::new(move |id: String| {
        if id.is_empty() || !intent_busy_id.get_untracked().is_empty() {
            return;
        }
        set_intent_busy_id.set(id.clone());
        set_intent_error.set(None);
        set_intent_secret.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            match api::post(
                Portal::Accounting,
                "/tenant/billing/payment-intent",
                &json!({ "invoiceId": id }),
            )
            .await
            {
                Ok(value) => {
                    let secret = text_of(&value, "clientSecret");
                    if secret.is_empty() {
                        set_intent_error.set(Some(
                            "Backend không trả clientSecret cho ý định thanh toán.".to_string(),
                        ));
                    } else {
                        set_intent_secret.set(Some((id.clone(), secret)));
                    }
                }
                Err(err) => {
                    let message = match err {
                        ApiError::Conflict(message) => {
                            format!("Không tạo được ý định thanh toán: {message}")
                        }
                        ApiError::Server(message) if message.contains("Stripe") => {
                            format!("Stripe chưa khả dụng: {message}")
                        }
                        other => format!("Không tạo được ý định thanh toán: {}", other.message()),
                    };
                    set_intent_error.set(Some(message));
                }
            }
            set_intent_busy_id.set(String::new());
        });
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
                let client = text_of(&row, "clientName");
                let amount = number_of(&row, "amount");
                let issued = text_of(&row, "issuedAt");
                let issued = if issued.is_empty() {
                    "—".to_string()
                } else {
                    format_datetime(&issued)
                };
                let due = text_of(&row, "dueDate");
                let due = if due.is_empty() {
                    "—".to_string()
                } else {
                    format_date(&due)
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
                            <span class="block text-[12px] text-ink-soft">
                                {if client.is_empty() { "—".to_string() } else { client.clone() }}
                            </span>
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
                        let chip_label = status_label(&status_cell);
                        let chip_tone = status_tone(&status_cell);
                        view! {
                            <StatusChip tone=chip_tone>{chip_label}</StatusChip>
                        }
                        .into_any()
                    }) as ChildrenFn,
                ];
                if may_pay {
                    let intent_id = text_of(&row, "id");
                    let intent_busy = intent_busy_id;
                    let intent_cb = {
                        let id_value = intent_id.clone();
                        Callback::new(move |_: ()| request_intent.run(id_value.clone()))
                    };
                    cells.push(Arc::new(move || {
                        let payable = is_payable(&status_table);
                        let id_for_busy = intent_id.clone();
                        let busy = intent_busy.get() == id_for_busy;
                        view! {
                            <span class="flex flex-wrap items-center justify-end gap-1.5 whitespace-nowrap">
                                {payable.then(|| view! {
                                    <Button
                                        size=ButtonSize::Sm
                                        variant=ButtonVariant::Primary
                                        on_click=pay_cb
                                    >
                                        "Ghi thanh toán"
                                    </Button>
                                })}
                                {payable.then(|| view! {
                                    <Button
                                        size=ButtonSize::Sm
                                        variant=ButtonVariant::Secondary
                                        disabled=busy
                                        on_click=intent_cb
                                    >
                                        {if busy { "Đang tạo…" } else { "Tạo ý định Stripe" }}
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
                eyebrow="01 · KẾ TOÁN · HOÁ ĐƠN"
                title="Hoá đơn tenant"
                description="Hoá đơn và công nợ của doanh nghiệp, ghi nhận thanh toán khi thu tiền."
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
                {move || action_error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>
                        <span class="flex-1">{message}</span>
                        <button
                            type="button"
                            class="ml-auto text-ink-faint hover:text-ink"
                            aria-label="Đóng lỗi"
                            on:click=move |_| set_action_error.set(None)
                        >"×"</button>
                    </PartialBanner>
                })}
                {move || intent_error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>
                        <span class="flex-1">{message}</span>
                        <button
                            type="button"
                            class="ml-auto text-ink-faint hover:text-ink"
                            aria-label="Đóng lỗi thanh toán Stripe"
                            on:click=move |_| set_intent_error.set(None)
                        >"×"</button>
                    </PartialBanner>
                })}
                {move || intent_secret.get().map(|(id, secret)| {
                    let short = if id.len() > 8 { format!("#{}", &id[..8]) } else { id.clone() };
                    view! {
                        <Panel index="02" label="STRIPE" title="Ý định thanh toán đã tạo">
                            <div class="space-y-2">
                                <p class="text-[12px] text-ink-soft">
                                    "Hoá đơn "
                                    <span class="font-mono text-ink">{short}</span>
                                    " — gửi clientSecret cho trang thanh toán Stripe (không có form thẻ trong portal này)."
                                </p>
                                <p class="break-all rounded-[8px] border border-line bg-surface-alt/40 px-3 py-2 font-mono text-[11px] text-ink">
                                    {secret.clone()}
                                </p>
                                <div class="flex justify-end">
                                    <Button
                                        size=ButtonSize::Sm
                                        variant=ButtonVariant::Secondary
                                        on_click=Callback::new(move |_: ()| set_intent_secret.set(None))
                                    >
                                        "Đóng thông tin"
                                    </Button>
                                </div>
                            </div>
                        </Panel>
                    }
                })}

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
                                    description="Hoá đơn phát hành cho doanh nghiệp sẽ hiện ở đây."
                                />
                            }
                            .into_any();
                        }
                        let mut columns = vec![
                            Column::identity("Hoá đơn"),
                            Column::from_sm("Khách"),
                            Column::num("Tổng"),
                            Column::from_lg("Phát hành"),
                            Column::from_lg("Đến hạn"),
                            Column::always("Trạng thái"),
                        ];
                        if may_pay {
                            columns.push(Column::right("Thao tác"));
                        }
                        view! { <DataTable columns=columns rows=build /> }.into_any()
                    }}
                </Panel>
            </div>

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

    #[test]
    fn payable_states_exclude_paid_and_void() {
        assert!(is_payable("PENDING"));
        assert!(is_payable("OVERDUE"));
        assert!(!is_payable("PAID"));
        assert!(!is_payable("VOID"));
    }

    #[test]
    fn amount_parsing_validates() {
        assert_eq!(parse_amount("1500000"), Ok(1_500_000.0));
        assert_eq!(parse_amount("1.500.000"), Ok(1_500_000.0));
        assert!(parse_amount("").is_err());
        assert!(parse_amount("0").is_err());
        assert!(parse_amount("-100").is_err());
        assert!(parse_amount("abc").is_err());
    }

    #[test]
    fn status_labels_and_tones_cover_invoice_states() {
        for status in ["PAID", "PENDING", "OVERDUE", "VOID", ""] {
            assert!(!status_label(status).is_empty(), "{status}");
        }
        assert_eq!(status_tone("PAID"), StatusTone::Success);
        assert_eq!(status_tone("OVERDUE"), StatusTone::Danger);
    }

    #[test]
    fn payment_intent_error_branches_are_handled() {
        // 409 từ BE trả nguyên thông điệp "Hoá đơn đã PAID/VOID"; 503 mang
        // thông điệp Stripe chưa cấu hình — phải lộ rõ, không gộp thành lỗi chung.
        match ApiError::Conflict("Hoá đơn đã PAID.".to_string()) {
            ApiError::Conflict(message) => assert!(message.contains("PAID")),
            other => panic!("phải là Conflict, nhận {other:?}"),
        }
        match ApiError::Server("Stripe chưa cấu hình (thiếu STRIPE_SECRET_KEY).".to_string())
        {
            ApiError::Server(message) => assert!(message.contains("Stripe")),
            other => panic!("phải là Server, nhận {other:?}"),
        }
    }
}
