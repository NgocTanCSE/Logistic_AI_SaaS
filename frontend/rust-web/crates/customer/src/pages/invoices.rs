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

//! Hoá đơn và thanh toán của khách hàng — chế độ ĐỌC + LÀM.
//!
//! `GET /client/invoices` trả hoá đơn kèm mảng `payments` (đúng chính tả
//! backend: kềm cả lần thanh toán đã khởi tạo). Nút "Thanh toán" mở Drawer
//! gửi `POST /client/invoices/{id}/pay` với `{ method?, amount? }`; backend
//! mặc định `BANK_TRANSFER` và số tiền còn lại của hoá đơn.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use std::sync::Arc;

use shared::api;
use shared::auth::{self, Portal};
use shared::format::{format_currency, format_datetime};
use shell::status_label;
use ui::{
    Button, ButtonSize, ButtonVariant, Column, DataTable, Drawer, EmptyState, ErrorState, Input,
    LoadingRows, PageBar, Panel, PartialBanner, Select, StatusLabel, StatusTone,
};

fn text_of(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn number_of(row: &Value, key: &str) -> f64 {
    row.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| value.as_array().cloned())
        .unwrap_or_default()
}

fn allows(permission: &str) -> bool {
    auth::current(Portal::Customer).is_some_and(|session| session.allows(permission))
}

fn invoice_tone(status: &str) -> StatusTone {
    match status {
        "PAID" => StatusTone::Success,
        "OVERDUE" | "VOID" => StatusTone::Danger,
        "PENDING" => StatusTone::Warning,
        _ => StatusTone::Neutral,
    }
}

/// Số tiền từ ô nhập: bỏ dấu phân cách nghìn người dùng hay gõ.
/// Chuỗi rỗng → `None` (backend lấy tổng hoá đơn), chuỗi hỏng → `Err`.
fn parse_amount(raw: &str) -> Result<Option<f64>, String> {
    let cleaned = raw.trim().replace(['.', ',', ' '], "");
    if cleaned.is_empty() {
        return Ok(None);
    }
    match cleaned.parse::<f64>() {
        Ok(value) if value.is_finite() && value > 0.0 => Ok(Some(value)),
        _ => Err("Số tiền phải là số dương.".to_string()),
    }
}

#[component]
pub fn Invoices() -> impl IntoView {
    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload_token, set_reload_token) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (action_error, set_action_error) = signal(None::<String>);

    let may_pay = allows("billing:read");

    let (pay_open, set_pay_open) = signal(false);
    let (pay_invoice_id, set_pay_invoice_id) = signal(String::new());
    let (pay_number, set_pay_number) = signal(String::new());
    let (pay_total, set_pay_total) = signal(0.0_f64);
    let (pay_method, set_pay_method) = signal("BANK_TRANSFER".to_string());
    let (pay_amount, set_pay_amount) = signal(String::new());
    let (paying, set_paying) = signal(false);
    let (pay_error, set_pay_error) = signal(None::<String>);

    Effect::new(move |_| {
        let _ = reload_token.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Customer, "/client/invoices").await {
                Ok(value) => {
                    set_rows.set(rows_of(&value));
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_loading.set(false);
                }
            }
        });
    });

    let retry = Callback::new(move |_: ()| set_reload_token.update(|value| *value += 1));

    let open_pay = Callback::new(move |row: Value| {
        set_pay_invoice_id.set(text_of(&row, "id"));
        set_pay_number.set(text_of(&row, "invoiceNumber"));
        set_pay_total.set(number_of(&row, "totalAmount"));
        set_pay_method.set("BANK_TRANSFER".to_string());
        set_pay_amount.set(String::new());
        set_pay_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        set_pay_open.set(true);
    });

    let submit_pay = Callback::new(move |_: ()| {
        if paying.get_untracked() {
            return;
        }
        let id = pay_invoice_id.get_untracked();
        if id.is_empty() {
            set_pay_error.set(Some("Thiếu mã hoá đơn.".to_string()));
            return;
        }
        let amount_value = match parse_amount(&pay_amount.get_untracked()) {
            Ok(value) => value,
            Err(message) => {
                set_pay_error.set(Some(message));
                return;
            }
        };
        let method_value = pay_method.get_untracked();
        if method_value.is_empty() {
            set_pay_error.set(Some("Phương thực thanh toán là bắt buộc.".to_string()));
            return;
        }
        set_paying.set(true);
        set_pay_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            let mut body = json!({ "method": method_value });
            if let Some(value) = amount_value {
                body["amount"] = json!(value);
            }
            match api::post(
                Portal::Customer,
                &format!("/client/invoices/{id}/pay"),
                &body,
            )
            .await
            {
                Ok(value) => {
                    let invoice_status = text_of(&value, "invoiceStatus");
                    set_pay_open.set(false);
                    let status_text = status_label(&invoice_status);
                    set_notice.set(Some(format!(
                        "Đã ghi nhận thanh toán. Trạng thái hoá đơn: {status_text}."
                    )));
                    set_reload_token.update(|value| *value += 1);
                }
                Err(err) => set_pay_error.set(Some(err.message())),
            }
            set_paying.set(false);
        });
    });

    let build_rows = move || {
        rows.get()
            .into_iter()
            .map(|row| {
                let invoice_number = text_of(&row, "invoiceNumber");
                let amount = number_of(&row, "amount");
                let status_value = text_of(&row, "status");
                let status_for_cell = status_value.clone();
                let issued = format_datetime(&text_of(&row, "issuedAt"));
                let due_raw = text_of(&row, "dueDate");
                let due = if due_raw.is_empty() {
                    "—".to_string()
                } else {
                    format_datetime(&due_raw)
                };
                let payment_count = row
                    .get("payments")
                    .and_then(Value::as_array)
                    .map(|items| items.len())
                    .unwrap_or(0);
                let pay_allowed =
                    status_value != "PAID" && status_value != "VOID" && may_pay;

                let mut cells: Vec<ChildrenFn> = vec![
                    Arc::new(move || {
                        view! {
                            <span class="block font-mono text-[12px] text-ink">{invoice_number.clone()}</span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="block text-right tabular-nums text-[13px] text-ink">
                                {format_currency(amount)}
                            </span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        let label = status_label(&status_for_cell);
                        let tone = invoice_tone(&status_for_cell);
                        view! { <StatusLabel tone=tone>{label}</StatusLabel> }.into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="block text-[12px] tabular-nums text-ink-soft">{issued.clone()}</span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="block text-[12px] tabular-nums text-ink-soft">{due.clone()}</span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="block text-right tabular-nums text-[12px] text-ink-soft">
                                {format!("{payment_count}")}
                            </span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                ];

                if may_pay {
                    cells.push(Arc::new(move || {
                        if pay_allowed {
                            let row_for_pay = row.clone();
                            let pay_cb =
                                Callback::new(move |_: ()| open_pay.run(row_for_pay.clone()));
                            view! {
                                <span class="flex items-center justify-end whitespace-nowrap">
                                    <Button
                                        size=ButtonSize::Sm
                                        variant=ButtonVariant::Secondary
                                        on_click=pay_cb
                                    >
                                        "Thanh toán"
                                    </Button>
                                </span>
                            }
                            .into_any()
                        } else {
                            view! {
                                <span class="block text-right text-[11px] text-ink-faint">"—"</span>
                            }
                            .into_any()
                        }
                    }) as ChildrenFn);
                }
                cells
            })
            .collect()
    };

    view! {
        <section class="py-2">
            <PageBar
                eyebrow="KHÁCH HÀNG · HOÁ ĐƠN"
                title="Hoá đơn"
                description="Hoá đơn và thanh toán của doanh nghiệp."
            />

            <div class="mt-4 w-full space-y-4">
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

                <Panel index="01" label="DANH SÁCH" title="Hoá đơn của doanh nghiệp">
                    {move || {
                        if loading.get() {
                            return view! { <LoadingRows columns=6 rows=5 /> }.into_any();
                        }
                        if let Some(message) = error.get() {
                            return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                        }
                        if rows.get().is_empty() {
                            return view! {
                                <EmptyState
                                    title="Chưa có hoá đơn"
                                    description="Hoá đơn phát sinh theo chu kỳ dịch vụ."
                                />
                            }
                            .into_any();
                        }
                        let mut columns = vec![
                            Column::identity("Số hoá đơn"),
                            Column::always("Số tiền"),
                            Column::always("Trạng thái"),
                            Column::from_sm("Phát hành"),
                            Column::from_xl("Hạn"),
                            Column::from_sm("Lần trả"),
                        ];
                        if may_pay {
                            columns.push(Column::right("Thao tác"));
                        }
                        view! { <DataTable columns=columns rows=build_rows() /> }.into_any()
                    }}
                </Panel>
            </div>

            {move || {
                if !pay_open.get() {
                    return ().into_any();
                }
                let method_options = vec![
                    ("BANK_TRANSFER".to_string(), "Chuyển khoản ngân hàng".to_string()),
                    ("CASH".to_string(), "Tiền mặt".to_string()),
                    ("MOMO".to_string(), "Ví MoMo".to_string()),
                ];
                view! {
                    <Drawer
                        open=Signal::derive(move || pay_open.get())
                        title=format!("Thanh toán hoá đơn · {}", pay_number.get())
                        on_close=Callback::new(move |_: ()| {
                            if !paying.get_untracked() {
                                set_pay_open.set(false);
                            }
                        })
                    >
                        <form class="flex flex-col gap-3" on:submit=move |event| {
                            event.prevent_default();
                            submit_pay.run(());
                        }>
                            <div class="border-b border-line pb-3">
                                <p class="text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                    "Tổng cần thanh toán"
                                </p>
                                <p class="mt-1 text-[22px] font-semibold tabular-nums text-ink">
                                    {move || format_currency(pay_total.get())}
                                </p>
                            </div>
                            <Select
                                id="pay-method"
                                label="Phương thực thanh toán"
                                value=pay_method.get()
                                options=method_options.clone()
                                disabled=paying.get_untracked()
                                on_change=Callback::new(move |value| set_pay_method.set(value))
                            />
                            <Input
                                id="pay-amount"
                                label="Số tiền"
                                value=pay_amount.get()
                                placeholder="Để trống để trả toàn bộ hoá đơn"
                                disabled=paying.get_untracked()
                                on_input=Callback::new(move |value| set_pay_amount.set(value))
                            />
                            <p class="text-[11px] text-ink-faint">
                                "Gửi xong backend ghi nhận giao dịch ở trạng thái khởi tạo và cập nhật hoá đơn khi đủ tổng tiền."
                            </p>
                            {move || pay_error.get().map(|message| view! {
                                <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                            })}
                            <div class="mt-2 flex items-center justify-end gap-2">
                                <Button
                                    variant=ButtonVariant::Secondary
                                    on_click=Callback::new(move |_: ()| {
                                        if !paying.get_untracked() {
                                            set_pay_open.set(false);
                                        }
                                    })
                                >
                                    "Huỷ"
                                </Button>
                                <Button
                                    variant=ButtonVariant::Primary
                                    disabled=paying.get_untracked()
                                    on_click=Callback::new(move |_: ()| submit_pay.run(()))
                                >
                                    {move || if paying.get() { "Đang gửi…" } else { "Gửi thanh toán" }}
                                </Button>
                            </div>
                        </form>
                    </Drawer>
                }
                .into_any()
            }}
        </section>
    }
}
