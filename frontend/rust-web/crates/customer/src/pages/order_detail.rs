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

//! Chi tiết một đơn hàng khách — chế độ ĐỌC | THỂ HIỆN.
//!
//! `/orders/:id` đọc `GET /client/orders/{id}` rồi bố trí ba vùng: thông tin
//! người nhận, bảng dòng hàng (có thể rỗng — đơn cũ chưa có dòng nào) và
//! lịch trình sự kiện (backend sắp xếp mới nhất trước).

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use shared::api;
use shared::auth::{self, Portal};
use shared::format::{format_currency, format_datetime};
use ui::{
    Button, ButtonSize, ButtonVariant, DefinitionList, Drawer, EmptyState, ErrorState, Input,
    LoadingRows, PageBar, Panel, PartialBanner, StatusDot, StatusTone, Textarea,
};

/// Đọc chuỗi con của một đối tượng JSON. Dùng `.get` + `as_str` thay cho
/// `row["x"]` để không panic khi backend thay đổi hình dạng.
fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Đọc số con của một đối tượng JSON; sai dạng thì 0.
fn number(value: &Value, key: &str) -> f64 {
    value.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

#[component]
pub fn OrderDetail() -> impl IntoView {
    let params = leptos_router::hooks::use_params_map();
    let (order, set_order) = signal(None::<Value>);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);

    // Sửa đơn nháp: `PATCH /client/orders/{id}` chỉ nhận bốn trường người
    // nhận + ghi chú (`recipient*` đúng chính tả backend) và chỉ cho đơn NEW.
    let can_edit =
        auth::current(Portal::Customer).is_some_and(|session| session.allows("orders:create"));
    let (editing, set_editing) = signal(false);
    let (e_name, set_e_name) = signal(String::new());
    let (e_phone, set_e_phone) = signal(String::new());
    let (e_address, set_e_address) = signal(String::new());
    let (e_notes, set_e_notes) = signal(String::new());
    let (saving, set_saving) = signal(false);
    let (save_error, set_save_error) = signal(None::<String>);
    let (notice, set_notice) = signal(None::<String>);

    // `Callback` là `Copy`, nên view re-render lại được sau khi bấm "Thử lại".
    let reload_cb = Callback::new(move |_: ()| {
        let id = params
            .read()
            .get("id")
            .map(|value| value.to_string())
            .unwrap_or_default();
        if id.is_empty() {
            set_loading.set(false);
            set_error.set(Some("Thiếu mã đơn trong đường dẫn.".to_string()));
            return;
        }
        set_loading.set(true);
        set_error.set(None);
        set_order.set(None);
        spawn_local(async move {
            match api::get(Portal::Customer, &format!("/client/orders/{id}")).await {
                Ok(value) => {
                    set_order.set(Some(value));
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

    let open_edit = Callback::new(move |_: ()| {
        let Some(current) = order.get_untracked() else {
            return;
        };
        set_e_name.set(text(&current, "recipientName"));
        set_e_phone.set(text(&current, "recipientPhone"));
        set_e_address.set(text(&current, "recipientAddress"));
        set_e_notes.set(text(&current, "notes"));
        set_save_error.set(None);
        set_notice.set(None);
        set_editing.set(true);
    });

    let save_edit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let id = params
            .read()
            .get("id")
            .map(|value| value.to_string())
            .unwrap_or_default();
        if id.is_empty() {
            set_save_error.set(Some("Thiếu mã đơn trong đường dẫn.".to_string()));
            return;
        }
        let recipient_name = e_name.get_untracked().trim().to_string();
        let recipient_phone = e_phone.get_untracked().trim().to_string();
        let recipient_address = e_address.get_untracked().trim().to_string();
        if recipient_name.is_empty() || recipient_phone.is_empty() || recipient_address.is_empty() {
            set_save_error.set(Some(
                "Tên, số điện thoại và địa chỉ người nhận là bắt buộc.".to_string(),
            ));
            return;
        }
        let notes = e_notes.get_untracked();
        let body = json!({
            "recipientName": recipient_name,
            "recipientPhone": recipient_phone,
            "recipientAddress": recipient_address,
            "notes": notes,
        });
        set_saving.set(true);
        set_save_error.set(None);
        set_notice.set(None);
        spawn_local(async move {
            match api::patch(Portal::Customer, &format!("/client/orders/{id}"), &body).await {
                Ok(_) => {
                    set_editing.set(false);
                    set_notice.set(Some("Đã cập nhật đơn hàng.".to_string()));
                    reload_cb.run(());
                }
                Err(err) => set_save_error.set(Some(err.message())),
            }
            set_saving.set(false);
        });
    });

    view! {
        <PageBar
            eyebrow="03 · ĐƠN HÀNG"
            title="Chi tiết đơn hàng"
            description="Thông tin người nhận, dòng hàng và lịch trình theo dõi."
        />

        <p class="mt-2">
            <a
                href=Portal::Customer.href("/orders")
                class="text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2"
            >
                "← Danh sách đơn"
            </a>
        </p>

        {move || match (loading.get(), order.get(), error.get()) {
            (true, _, _) => view! {
                <div class="mt-6">
                    <LoadingRows columns=1 rows=6 />
                </div>
            }
            .into_any(),
            (false, Some(order), _) => {
                let tracking = text(&order, "trackingCode");
                let status = text(&order, "status");
                let tone = ui::order_status_tone(&status);
                let status_label = ui::order_status_label(&status);
                let title = if tracking.is_empty() {
                    "Đơn hàng".to_string()
                } else {
                    format!("Đơn hàng · {tracking}")
                };

                let fields = vec![
                    (
                        "Họ và tên người nhận".to_string(),
                        text(&order, "recipientName"),
                    ),
                    (
                        "Số điện thoại".to_string(),
                        text(&order, "recipientPhone"),
                    ),
                    (
                        "Địa chỉ giao hàng".to_string(),
                        text(&order, "recipientAddress"),
                    ),
                    (
                        "Phí vận chuyển".to_string(),
                        format_currency(number(&order, "shippingFee")),
                    ),
                    (
                        "Thu COD".to_string(),
                        format_currency(number(&order, "codAmount")),
                    ),
                    (
                        "Ghi chú".to_string(),
                        text(&order, "notes"),
                    ),
                    (
                        "Ngày tạo".to_string(),
                        format_datetime(&text(&order, "createdAt")),
                    ),
                ];

                let items = order
                    .get("items")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let item_count = items.len();
                let item_rows = items
                    .into_iter()
                    .map(|item| {
                        let sku = item
                            .get("product")
                            .and_then(|product| product.get("sku"))
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        let name = item
                            .get("product")
                            .and_then(|product| product.get("name"))
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        let quantity = number(&item, "quantity");
                        view! {
                            <div class="grid grid-cols-[140px_1fr_auto] gap-x-4 border-b border-line py-2.5 last:border-b-0">
                                <span class="truncate font-mono text-[12px] text-ink">{sku}</span>
                                <span class="truncate text-[12px] text-ink-soft">{name}</span>
                                <span class="tabular-nums text-[12px] text-ink">
                                    {format!("{quantity:.0}")}
                                </span>
                            </div>
                        }
                    })
                    .collect_view();

                let events = order
                    .get("events")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let event_count = events.len();
                let event_rows = events
                    .into_iter()
                    .map(|event| {
                        let event_status = text(&event, "status");
                        let headline = {
                            let label = ui::order_status_label(&event_status);
                            let description = text(&event, "description");
                            if description.is_empty() {
                                label.to_string()
                            } else {
                                format!("{label}: {description}")
                            }
                        };
                        let location = text(&event, "location");
                        let at = text(&event, "timestamp");
                        view! {
                            <div class="flex items-start gap-2.5 border-b border-line py-2.5 last:border-b-0">
                                <StatusDot tone=ui::order_status_tone(&event_status) />
                                <div class="min-w-0 flex-1">
                                    <p class="text-[12px] font-medium text-ink">{headline}</p>
                                    <p class="mt-0.5 text-[11px] text-ink-faint">
                                        {location} " · " {format_datetime(&at)}
                                    </p>
                                </div>
                            </div>
                        }
                    })
                    .collect_view();

                view! {
                    <div class="mt-6 max-w-3xl space-y-5">
                        <Panel index="01" label="THÔNG TIN ĐƠN" title=title>
                            <div class="mb-3 flex items-center gap-2.5 border-b border-line pb-3">
                                <span class="font-mono text-[15px] font-semibold tabular-nums text-ink">
                                    {tracking}
                                </span>
                                <div class="ml-auto flex items-center gap-2">
                                    <StatusDot tone=tone />
                                    <span class="text-[12px] text-ink-soft">{status_label}</span>
                                </div>
                            </div>
                            {move || notice.get().map(|message| view! {
                                <div class="mb-3">
                                    <PartialBanner tone=StatusTone::Success>
                                        <span class="flex-1">{message}</span>
                                        <button
                                            type="button"
                                            class="ml-auto text-ink-faint hover:text-ink"
                                            aria-label="Đóng thông báo"
                                            on:click=move |_| set_notice.set(None)
                                        >"×"</button>
                                    </PartialBanner>
                                </div>
                            })}
                            {(can_edit && status == "NEW").then(|| view! {
                                <div class="mb-3 flex items-center justify-end">
                                    <Button
                                        size=ButtonSize::Sm
                                        variant=ButtonVariant::Secondary
                                        on_click=open_edit
                                    >
                                        "Sửa đơn"
                                    </Button>
                                </div>
                            })}
                            <DefinitionList items=fields />
                        </Panel>

                        <Panel
                            index="02"
                            label="DÒNG HÀNG"
                            title=format!("Dòng hàng · {item_count}")
                        >
                            {if item_count == 0 {
                                view! {
                                    <p class="text-[12px] text-ink-soft">"Đơn chưa có dòng hàng."</p>
                                }
                                .into_any()
                            } else {
                                view! {
                                    <div class="divide-y divide-line border-y border-line">
                                        <div class="grid grid-cols-[140px_1fr_auto] gap-x-4 border-b border-line bg-surface-alt px-4 py-2 text-[10px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                            <span>"Mã hàng"</span>
                                            <span>"Tên hàng"</span>
                                            <span class="text-right">"Số lượng"</span>
                                        </div>
                                        {item_rows}
                                    </div>
                                }
                                .into_any()
                            }}
                        </Panel>

                        <Panel
                            index="03"
                            label="LỊCH TRÌNH"
                            title=format!("Lịch trình theo dõi · {event_count}")
                        >
                            {if event_count == 0 {
                                view! {
                                    <p class="text-[12px] text-ink-soft">"Chưa có sự kiện theo dõi."</p>
                                }
                                .into_any()
                            } else {
                                view! { <div class="divide-y divide-line border-y border-line">{event_rows}</div> }
                                    .into_any()
                            }}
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
                        title="Không tìm thấy đơn"
                        description="Đơn hàng không tồn tại hoặc đã bị xoá khỏi hệ thống."
                        action=view! {
                            <a
                                href=Portal::Customer.href("/orders")
                                class="text-[12px] font-medium text-accent underline decoration-accent/30 underline-offset-2"
                            >
                                "← Danh sách đơn"
                            </a>
                        }
                        .into_any()
                    />
                </div>
            }
            .into_any(),
        }}

        {move || {
            if !editing.get() {
                return ().into_any();
            }
            let editing_order = order.get();
            let is_new = editing_order
                .map(|value| text(&value, "status") == "NEW")
                .unwrap_or(false);
            if !is_new {
                return ().into_any();
            }
            let busy = saving.get();
            view! {
                <Drawer
                    open=Signal::derive(move || editing.get())
                    title="Sửa đơn nháp"
                    on_close=Callback::new(move |_: ()| {
                        if !saving.get_untracked() {
                            set_editing.set(false);
                        }
                    })
                >
                    <form class="flex flex-col gap-3" on:submit=move |event| {
                        event.prevent_default();
                        save_edit.run(());
                    }>
                        <p class="text-[12px] text-ink-soft">
                            "Chỉ sửa được đơn đang ở trạng thái mới. Số tiền COD và phí vận chuyển không thay đổi trong bước này."
                        </p>
                        <Input
                            id="edit-order-name"
                            label="Tên người nhận"
                            value=e_name.get()
                            placeholder="Nguyễn Văn A"
                            disabled=busy
                            on_input=Callback::new(move |value| set_e_name.set(value))
                        />
                        <Input
                            id="edit-order-phone"
                            label="Số điện thoại"
                            value=e_phone.get()
                            placeholder="09xx xxx xxx"
                            disabled=busy
                            on_input=Callback::new(move |value| set_e_phone.set(value))
                        />
                        <Input
                            id="edit-order-address"
                            label="Địa chỉ giao"
                            value=e_address.get()
                            placeholder="Số nhà, đường, phường, quận, tỉnh"
                            disabled=busy
                            on_input=Callback::new(move |value| set_e_address.set(value))
                        />
                        <Textarea
                            id="edit-order-notes"
                            label="Ghi chú"
                            value=e_notes.get()
                            disabled=busy
                            on_input=Callback::new(move |value| set_e_notes.set(value))
                        />
                        {move || save_error.get().map(|message| view! {
                            <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                        })}
                        <div class="mt-2 flex items-center justify-end gap-2">
                            <Button
                                variant=ButtonVariant::Secondary
                                on_click=Callback::new(move |_: ()| {
                                    if !saving.get_untracked() {
                                        set_editing.set(false);
                                    }
                                })
                            >
                                "Huỷ"
                            </Button>
                            <Button
                                variant=ButtonVariant::Primary
                                disabled=saving.get_untracked()
                                on_click=Callback::new(move |_: ()| save_edit.run(()))
                            >
                                {move || if saving.get() { "Đang lưu…" } else { "Lưu thay đổi" }}
                            </Button>
                        </div>
                    </form>
                </Drawer>
            }
            .into_any()
        }}
    }
}
