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

//! Trả hàng của khách hàng — chế độ ĐỌC + LÀM.
//!
//! `GET /client/returns` đọc danh sách; `POST /client/returns` tạo yêu cầu
//! `{ orderId, returnType?, reasonNote? }` (chỉ đơn `DELIVERED`, backend
//! kiểm lại); `GET /client/returns/{id}` mở chi tiết ở `/returns/:id`.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use std::sync::Arc;

use shared::api;
use shared::auth::{self, Portal};
use shared::format::format_datetime;
use shell::status_label;
use ui::{
    Button, ButtonVariant, Column, DataTable, DefinitionList, Drawer, EmptyState, ErrorState,
    LoadingRows, PageBar, Panel, PartialBanner, Select, StatusDot, StatusLabel, StatusTone,
    Textarea,
};

fn text_of(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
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

fn return_type_label(value: &str) -> String {
    match value {
        "REFUND" => "Hoàn tiền".to_string(),
        "EXCHANGE" => "Đổi hàng".to_string(),
        "" => "—".to_string(),
        other => other.to_string(),
    }
}

fn return_tone(status: &str) -> StatusTone {
    match status {
        "REFUNDED" | "CLOSED" | "APPROVED" | "INSPECTED" | "PICKED_UP" => StatusTone::Success,
        "REJECTED" | "FAILED" => StatusTone::Danger,
        "PENDING" | "PICKUP_SCHEDULED" => StatusTone::Warning,
        _ => StatusTone::Info,
    }
}

#[component]
pub fn Returns() -> impl IntoView {
    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload_token, set_reload_token) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (action_error, set_action_error) = signal(None::<String>);

    let may_create = allows("returns:create");

    let (create_open, set_create_open) = signal(false);
    let (order_options, set_order_options) = signal(Vec::<(String, String)>::new());
    let (orders_loading, set_orders_loading) = signal(false);
    let (orders_error, set_orders_error) = signal(None::<String>);
    let (order_id, set_order_id) = signal(String::new());
    let (return_type, set_return_type) = signal("REFUND".to_string());
    let (reason_note, set_reason_note) = signal(String::new());
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    let load_delivered_orders = move || {
        set_orders_loading.set(true);
        set_orders_error.set(None);
        set_order_options.set(Vec::new());
        spawn_local(async move {
            match api::get(Portal::Customer, "/client/orders?limit=100").await {
                Ok(value) => {
                    let options = rows_of(&value)
                        .into_iter()
                        .filter_map(|order| {
                            let status = order.get("status").and_then(Value::as_str)?;
                            if status != "DELIVERED" {
                                return None;
                            }
                            let id = order.get("id").and_then(Value::as_str)?.to_string();
                            let tracking = order
                                .get("trackingCode")
                                .and_then(Value::as_str)
                                .unwrap_or_default();
                            let recipient = order
                                .get("recipientName")
                                .and_then(Value::as_str)
                                .unwrap_or_default();
                            Some((id, format!("{tracking} · {recipient}")))
                        })
                        .collect::<Vec<_>>();
                    set_order_options.set(options);
                    set_orders_loading.set(false);
                }
                Err(err) => {
                    set_orders_error.set(Some(format!(
                        "Không tải được danh sách đơn: {}",
                        err.message()
                    )));
                    set_orders_loading.set(false);
                }
            }
        });
    };

    Effect::new(move |_| {
        let _ = reload_token.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Customer, "/client/returns").await {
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

    let open_create = Callback::new(move |_: ()| {
        set_order_id.set(String::new());
        set_return_type.set("REFUND".to_string());
        set_reason_note.set(String::new());
        set_form_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        set_create_open.set(true);
        load_delivered_orders();
    });

    let submit_create = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let selected_order = order_id.get_untracked();
        if selected_order.is_empty() {
            set_form_error.set(Some("Chọn một đơn đã giao để tạo yêu cầu trả.".to_string()));
            return;
        }
        let type_value = return_type.get_untracked();
        let note = reason_note.get_untracked().trim().to_string();
        set_saving.set(true);
        set_form_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            let mut body = json!({
                "orderId": selected_order,
                "returnType": type_value,
            });
            if !note.is_empty() {
                body["reasonNote"] = Value::String(note);
            }
            match api::post(Portal::Customer, "/client/returns", &body).await {
                Ok(value) => {
                    let code = text_of(&value, "returnCode");
                    set_create_open.set(false);
                    if code.is_empty() {
                        set_notice.set(Some("Đã tạo yêu cầu trả hàng.".to_string()));
                    } else {
                        set_notice.set(Some(format!("Đã tạo yêu cầu trả hàng {code}.")));
                    }
                    set_reload_token.update(|value| *value += 1);
                }
                Err(err) => set_form_error.set(Some(err.message())),
            }
            set_saving.set(false);
        });
    });

    let build_rows = move || {
        rows.get()
            .into_iter()
            .map(|row| {
                let id = text_of(&row, "id");
                let code = text_of(&row, "returnCode");
                let tracking = text_of(&row, "trackingCode");
                let type_raw = text_of(&row, "returnType");
                let type_label = return_type_label(&type_raw);
                let status_value = text_of(&row, "status");
                let status_for_cell = status_value.clone();
                let created = format_datetime(&text_of(&row, "createdAt"));
                let href = Portal::Customer.href(&format!("/returns/{id}"));

                let cells: Vec<ChildrenFn> = vec![
                    Arc::new(move || {
                        view! {
                            <span class="block font-mono text-[12px] text-ink">{code.clone()}</span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="block font-mono text-[12px] text-ink-soft">
                                {tracking.clone()}
                            </span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="block text-[12px] text-ink-soft">{type_label.clone()}</span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        let label = status_label(&status_for_cell);
                        let tone = return_tone(&status_for_cell);
                        view! { <StatusLabel tone=tone>{label}</StatusLabel> }.into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="block text-[12px] tabular-nums text-ink-soft">{created.clone()}</span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="flex items-center justify-end whitespace-nowrap">
                                <a
                                    href=href.clone()
                                    class="text-[12px] font-medium text-accent underline decoration-accent/30 underline-offset-2"
                                >
                                    "Chi tiết"
                                </a>
                            </span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                ];
                cells
            })
            .collect()
    };

    view! {
        <section class="py-2">
            <PageBar
                eyebrow="KHÁCH HÀNG · TRẢ HÀNG"
                title="Trả hàng"
                description="Yêu cầu trả hàng cho đơn đã giao."
                actions=view! {
                    {may_create.then(|| view! {
                        <Button
                            variant=ButtonVariant::Primary
                            on_click=Callback::new(move |_: ()| open_create.run(()))
                        >
                            "Tạo yêu cầu trả"
                        </Button>
                    })}
                }.into_any()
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

                <Panel index="01" label="DANH SÁCH" title="Yêu cầu trả hàng của doanh nghiệp">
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
                                    title="Chưa có yêu cầu trả"
                                    description="Tạo yêu cầu trả cho đơn đã giao xong."
                                />
                            }
                            .into_any();
                        }
                        let columns = vec![
                            Column::identity("Mã trả"),
                            Column::from_sm("Mã vận đơn"),
                            Column::from_sm("Loại"),
                            Column::always("Trạng thái"),
                            Column::from_sm("Tạo lúc"),
                            Column::right("Thao tác"),
                        ];
                        view! { <DataTable columns=columns rows=build_rows() /> }.into_any()
                    }}
                </Panel>
            </div>

            {move || {
                if !create_open.get() {
                    return ().into_any();
                }
                let type_options = vec![
                    ("REFUND".to_string(), "Hoàn tiền".to_string()),
                    ("EXCHANGE".to_string(), "Đổi hàng".to_string()),
                ];
                let options = order_options.get();
                let busy = saving.get();
                view! {
                    <Drawer
                        open=Signal::derive(move || create_open.get())
                        title="Tạo yêu cầu trả"
                        on_close=Callback::new(move |_: ()| {
                            if !saving.get_untracked() {
                                set_create_open.set(false);
                            }
                        })
                    >
                        <form class="flex flex-col gap-3" on:submit=move |event| {
                            event.prevent_default();
                            submit_create.run(());
                        }>
                            {move || {
                                if orders_loading.get() {
                                    return view! {
                                        <LoadingRows columns=1 rows=3 />
                                    }
                                    .into_any();
                                }
                                if let Some(message) = orders_error.get() {
                                    return view! {
                                        <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                                    }
                                    .into_any();
                                }
                                ().into_any()
                            }}
                            <Select
                                id="return-order"
                                label="Đơn đã giao"
                                value=order_id.get()
                                options=options.clone()
                                disabled=busy || options.is_empty()
                                on_change=Callback::new(move |value| {
                                    set_order_id.set(value);
                                    set_form_error.set(None);
                                })
                            />
                            {move || {
                                if !orders_loading.get()
                                    && orders_error.get().is_none()
                                    && order_options.get().is_empty()
                                {
                                    return view! {
                                        <p class="text-[12px] text-ink-soft">
                                            "Chưa có đơn nào ở trạng thái đã giao. Chỉ tạo được yêu cầu trả cho đơn đã giao xong."
                                        </p>
                                    }
                                    .into_any();
                                }
                                ().into_any()
                            }}
                            <Select
                                id="return-type"
                                label="Loại yêu cầu"
                                value=return_type.get()
                                options=type_options.clone()
                                disabled=busy
                                on_change=Callback::new(move |value| set_return_type.set(value))
                            />
                            <Textarea
                                id="return-reason"
                                label="Ghi chú lý do"
                                value=reason_note.get()
                                disabled=busy
                                on_input=Callback::new(move |value| {
                                    set_reason_note.set(value);
                                    set_form_error.set(None);
                                })
                            />
                            {move || form_error.get().map(|message| view! {
                                <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                            })}
                            <div class="mt-2 flex items-center justify-end gap-2">
                                <Button
                                    variant=ButtonVariant::Secondary
                                    on_click=Callback::new(move |_: ()| {
                                        if !saving.get_untracked() {
                                            set_create_open.set(false);
                                        }
                                    })
                                >
                                    "Huỷ"
                                </Button>
                                <Button
                                    variant=ButtonVariant::Primary
                                    disabled=saving.get_untracked()
                                    on_click=Callback::new(move |_: ()| submit_create.run(()))
                                >
                                    {move || if saving.get() { "Đang lưu…" } else { "Tạo yêu cầu" }}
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

#[component]
pub fn ReturnDetail() -> impl IntoView {
    let params = leptos_router::hooks::use_params_map();
    let (row, set_row) = signal(None::<Value>);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);

    let reload_cb = Callback::new(move |_: ()| {
        let id = params
            .read()
            .get("id")
            .map(|value| value.to_string())
            .unwrap_or_default();
        if id.is_empty() {
            set_loading.set(false);
            set_error.set(Some("Thiếu mã yêu cầu trả trong đường dẫn.".to_string()));
            return;
        }
        set_loading.set(true);
        set_error.set(None);
        set_row.set(None);
        spawn_local(async move {
            match api::get(Portal::Customer, &format!("/client/returns/{id}")).await {
                Ok(value) => {
                    set_row.set(Some(value));
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_loading.set(false);
                }
            }
        });
    });
    reload_cb.run(());

    view! {
        <PageBar
            eyebrow="KHÁCH HÀNG · TRẢ HÀNG"
            title="Chi tiết yêu cầu trả"
            description="Thông tin yêu cầu trả hàng và đơn gốc."
        />

        <p class="mt-2">
            <a
                href=Portal::Customer.href("/returns")
                class="text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2"
            >
                "← Danh sách trả hàng"
            </a>
        </p>

        {move || match (loading.get(), row.get(), error.get()) {
            (true, _, _) => view! {
                <div class="mt-6">
                    <LoadingRows columns=1 rows=6 />
                </div>
            }
            .into_any(),
            (false, Some(return_row), _) => {
                let code = text_of(&return_row, "returnCode");
                let order_id = text_of(&return_row, "orderId");
                let status_value = text_of(&return_row, "status");
                let tone = return_tone(&status_value);
                let label = status_label(&status_value);
                let type_raw = text_of(&return_row, "returnType");
                let note = text_of(&return_row, "reasonNote");
                let created = format_datetime(&text_of(&return_row, "createdAt"));
                let fields = vec![
                    (
                        "Mã vận đơn".to_string(),
                        text_of(&return_row, "trackingCode"),
                    ),
                    ("Loại yêu cầu".to_string(), return_type_label(&type_raw)),
                    ("Trạng thái".to_string(), label.clone()),
                    (
                        "Ghi chú lý do".to_string(),
                        if note.is_empty() {
                            "—".to_string()
                        } else {
                            note
                        },
                    ),
                    ("Ngày tạo".to_string(), created),
                ];
                let title = if code.is_empty() {
                    "Yêu cầu trả".to_string()
                } else {
                    format!("Yêu cầu trả · {code}")
                };
                let order_href = Portal::Customer.href(&format!("/orders/{order_id}"));
                view! {
                    <div class="mt-6 max-w-3xl space-y-5">
                        <Panel index="01" label="THÔNG TIN TRẢ HÀNG" title=title>
                            <div class="mb-3 flex items-center gap-2.5 border-b border-line pb-3">
                                <span class="font-mono text-[15px] font-semibold tabular-nums text-ink">
                                    {code}
                                </span>
                                <div class="ml-auto flex items-center gap-2">
                                    <StatusDot tone=tone />
                                    <span class="text-[12px] text-ink-soft">{label}</span>
                                </div>
                            </div>
                            <DefinitionList items=fields />
                            {(!order_id.is_empty()).then(|| view! {
                                <p class="mt-4">
                                    <a
                                        href=order_href
                                        class="text-[12px] font-medium text-accent underline decoration-accent/30 underline-offset-2"
                                    >
                                        "Mở đơn gốc"
                                    </a>
                                </p>
                            })}
                        </Panel>
                    </div>
                }
                .into_any()
            }
            (false, None, Some(message)) => view! {
                <div class="mt-6">
                    <ErrorState message=message on_retry=reload_cb />
                </div>
            }
            .into_any(),
            (false, None, None) => view! {
                <div class="mt-6">
                    <EmptyState
                        title="Không tìm thấy yêu cầu trả"
                        description="Yêu cầu trả không tồn tại hoặc đã bị xoá khỏi hệ thống."
                        action=view! {
                            <a
                                href=Portal::Customer.href("/returns")
                                class="text-[12px] font-medium text-accent underline decoration-accent/30 underline-offset-2"
                            >
                                "← Danh sách trả hàng"
                            </a>
                        }
                        .into_any()
                    />
                </div>
            }
            .into_any(),
        }}
    }
}
