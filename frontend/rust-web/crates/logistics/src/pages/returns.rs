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

//! Lấy hàng trả về kho — chặng của app Điều phối trên cùng thực thể trả hàng.
//!
//! Một phiếu trả hàng đi qua hai app, mỗi app một chặng:
//! 1. **OMS (`tenant`)** duyệt phiếu: `PATCH /return-requests/{id}/approve` và
//!    `…/reject` — việc của người quản trị đơn, xem `tenant/src/pages/returns.rs`.
//! 2. **TMS (`logistics`)** lấy hàng về: `POST /logistics/returns/{id}/confirm-pickup`,
//!    `…/complete-return` (đòi `returns:approve`) và
//!    `POST /logistics/returns/{id}/create-pickup-trip` (đòi `trips:dispatch`,
//!    tạo chuyến `PLANNED` cho tài xế và chuyển phiếu sang `PICKUP_SCHEDULED`).
//!
//! Chi tiết phiếu đọc đúng `GET /logistics/returns/{id}` trong Drawer; danh
//! sách đọc `GET /logistics/returns?limit=100`. Phiếu `APPROVED` hoặc
//! `PICKUP_SCHEDULED` có nút "Tạo chuyến lấy hàng" khi phiên đủ `trips:dispatch`
//! (chọn tài xế, xe — danh sách tải từ `/drivers?limit=200`, `/vehicles?limit=200`).

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use shared::api;
use shared::auth::{self, Portal};
use shared::format::format_datetime;
use ui::{
    Button, ButtonSize, ButtonVariant, DefinitionList, Drawer, EmptyState, ErrorState, Input,
    LoadingRows, PageBar, Panel, PartialBanner, Select, StatusChip, StatusTone,
};

use crate::pages::util::{
    load_driver_options, load_vehicle_options, local_input_to_rfc3339, or_dash, rows_of, text_of,
    with_selected_option,
};

fn status_label(status: &str) -> String {
    match status {
        "PENDING" => "Chờ duyệt".to_string(),
        "APPROVED" => "Đã duyệt".to_string(),
        "REJECTED" => "Bị từ chối".to_string(),
        "PICKUP_SCHEDULED" => "Đã hẹn lấy".to_string(),
        "PICKED_UP" => "Đã lấy hàng".to_string(),
        "INSPECTED" => "Đã kiểm".to_string(),
        "REFUNDED" => "Đã hoàn tiền".to_string(),
        "CLOSED" => "Đã đóng".to_string(),
        other => other.to_string(),
    }
}

fn status_tone(status: &str) -> StatusTone {
    match status {
        "APPROVED" | "REFUNDED" | "CLOSED" => StatusTone::Success,
        "REJECTED" => StatusTone::Danger,
        "PENDING" | "PICKUP_SCHEDULED" | "PICKED_UP" | "INSPECTED" => StatusTone::Warning,
        _ => StatusTone::Neutral,
    }
}

fn return_type_label(kind: &str) -> String {
    match kind {
        "REFUND" => "Hoàn tiền".to_string(),
        "EXCHANGE" => "Đổi hàng".to_string(),
        "" => "—".to_string(),
        other => other.to_string(),
    }
}

/// Hành động của chặng lấy hàng theo trạng thái.
///
/// Chỉ hai bước thuộc điều phối; `PENDING`/`REJECTED`/`REFUNDED` không có nút
/// vì đó là việc của OMS hoặc đã xong.
fn pickup_action(status: &str) -> Option<(&'static str, &'static str, &'static str)> {
    match status {
        "PICKUP_SCHEDULED" | "APPROVED" => {
            Some(("confirm-pickup", "Xác nhận đã lấy", "Đã xác nhận lấy hàng."))
        }
        // Backend `complete_return` nhận cả `PICKED_UP` và `INSPECTED`
        // (`RETURN_COMPLETE_STATUSES`). Sau khi OMS kiểm hàng, phiếu ở
        // `INSPECTED`; thiếu nhánh này thì phiếu không bao giờ đóng được.
        "PICKED_UP" | "INSPECTED" => Some((
            "complete-return",
            "Hoàn tất trả hàng",
            "Đã hoàn tất trả hàng.",
        )),
        _ => None,
    }
}

/// Phiếu cho phép tạo chuyến lấy hàng (`create_pickup_trip`: `APPROVED` |
/// `PICKUP_SCHEDULED`).
fn can_create_pickup_trip(status: &str) -> bool {
    matches!(status, "APPROVED" | "PICKUP_SCHEDULED")
}

fn return_items(row: &Value) -> Vec<Value> {
    row.get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn item_number(item: &Value, key: &str) -> Option<i64> {
    item.get(key).and_then(Value::as_i64)
}

fn item_amount(item: &Value, key: &str) -> Option<f64> {
    item.get(key).and_then(Value::as_f64)
}

// ---------------------------------------------------------------------------
// Drawer chi tiết phiếu: GET /logistics/returns/{id}
// ---------------------------------------------------------------------------

#[component]
fn ReturnDetailDrawer(
    return_id: String,
    open: Signal<bool>,
    reload_token: Signal<u32>,
    on_close: Callback<()>,
) -> impl IntoView {
    let (detail, set_detail) = signal(None::<Value>);
    let (loading, set_loading) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (local_reload, set_local_reload) = signal(0_u32);

    Effect::new(move |_| {
        let _ = reload_token.get();
        let _ = local_reload.get();
        if !open.get() || return_id.is_empty() {
            return;
        }
        let id = return_id.clone();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Logistics, &format!("/logistics/returns/{id}")).await {
                Ok(value) if open.get_untracked() => {
                    set_detail.set(Some(value));
                    set_loading.set(false);
                }
                Ok(_) => set_loading.set(false),
                Err(err) if open.get_untracked() => {
                    set_error.set(Some(err.message()));
                    set_loading.set(false);
                }
                Err(_) => set_loading.set(false),
            }
        });
    });

    Effect::new(move |_| {
        if !open.get() {
            set_detail.set(None);
            set_error.set(None);
        }
    });

    let retry = Callback::new(move |_: ()| set_local_reload.update(|value| *value += 1));

    view! {
        <Drawer open=open title="Chi tiết phiếu trả" on_close=on_close>
            {move || {
                if loading.get() && detail.get().is_none() {
                    return view! { <LoadingRows columns=3 rows=5 /> }.into_any();
                }
                if let Some(message) = error.get() {
                    return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                }
                let Some(value) = detail.get() else {
                    return view! {
                        <EmptyState
                            title="Chưa có dữ liệu phiếu"
                            description="Chọn một phiếu trả hàng rồi bấm Chi tiết."
                        />
                    }
                    .into_any();
                };

                let code = {
                    let raw = text_of(&value, "returnCode");
                    if raw.is_empty() {
                        text_of(&value, "id")
                    } else {
                        raw
                    }
                };
                let status = text_of(&value, "status");
                let order_tracking = value
                    .get("order")
                    .map(|order| text_of(order, "trackingCode"))
                    .unwrap_or_default();
                let recipient = value
                    .get("order")
                    .map(|order| text_of(order, "recipientName"))
                    .unwrap_or_default();
                let reason_name = value
                    .get("reason")
                    .map(|reason| text_of(reason, "name"))
                    .unwrap_or_default();
                let reason_note = text_of(&value, "reasonNote");
                let reason_text = if !reason_name.is_empty() {
                    reason_name
                } else if !reason_note.is_empty() {
                    reason_note
                } else {
                    "—".to_string()
                };
                let pickup_address = text_of(&value, "pickupAddress");
                let pickup_driver = {
                    let from_driver = value
                        .get("pickupDriver")
                        .map(|driver| {
                            let name = driver
                                .get("user")
                                .map(|user| text_of(user, "fullName"))
                                .unwrap_or_default();
                            if name.is_empty() {
                                text_of(driver, "name")
                            } else {
                                name
                            }
                        })
                        .unwrap_or_default();
                    if from_driver.is_empty() {
                        text_of(&value, "pickupDriverId")
                    } else {
                        from_driver
                    }
                };
                let pickup_trip = text_of(&value, "pickupTripId");
                let pickup_at = text_of(&value, "pickupScheduledAt");
                let picked_up = text_of(&value, "pickedUpAt");
                let notes = text_of(&value, "notes");
                let rejection = text_of(&value, "rejectionReason");
                let created = format_datetime(&text_of(&value, "createdAt"));
                let items = return_items(&value);
                let datetime_or_dash = |raw: String| {
                    if raw.is_empty() {
                        "—".to_string()
                    } else {
                        format_datetime(&raw)
                    }
                };
                let fields = vec![
                    ("Mã phiếu".to_string(), code),
                    ("Trạng thái".to_string(), status_label(&status)),
                    (
                        "Loại trả".to_string(),
                        return_type_label(&text_of(&value, "returnType")),
                    ),
                    (
                        "Đơn".to_string(),
                        or_dash(match (order_tracking.is_empty(), recipient.is_empty()) {
                            (false, false) => format!("{order_tracking} · {recipient}"),
                            (false, true) => order_tracking,
                            (true, false) => recipient,
                            (true, true) => String::new(),
                        }),
                    ),
                    ("Lý do".to_string(), reason_text),
                    ("Địa chỉ lấy".to_string(), or_dash(pickup_address)),
                    ("Tài xế lấy".to_string(), or_dash(pickup_driver)),
                    ("Chuyến lấy".to_string(), or_dash(pickup_trip)),
                    ("Hẹn lấy".to_string(), datetime_or_dash(pickup_at)),
                    ("Đã lấy".to_string(), datetime_or_dash(picked_up)),
                    ("Ghi chú".to_string(), or_dash(notes)),
                    ("Lý do từ chối".to_string(), or_dash(rejection)),
                    ("Tạo lúc".to_string(), created),
                ];

                view! {
                    <div class="space-y-5">
                        <div class="flex items-center justify-between gap-2">
                            <span class="text-[11px] font-semibold uppercase tracking-[0.14em] text-ink-faint">
                                "Thông tin phiếu"
                            </span>
                            <StatusChip tone=status_tone(&status)>
                                {status_label(&status)}
                            </StatusChip>
                        </div>
                        <DefinitionList items=fields />

                        <section class="space-y-2">
                            <h3 class="text-[11px] font-semibold uppercase tracking-[0.14em] text-ink-faint">
                                "Dòng hàng trả"
                            </h3>
                            {if items.is_empty() {
                                view! {
                                    <p class="text-[12px] text-ink-soft">
                                        "Phiếu chưa có dòng hàng."
                                    </p>
                                }
                                .into_any()
                            } else {
                                view! {
                                    <ul class="divide-y divide-line">
                                        {items.into_iter().map(|item| {
                                            let product_id = text_of(&item, "productId");
                                            let requested = item_number(&item, "quantityRequested").unwrap_or(0);
                                            let approved = item_number(&item, "quantityApproved");
                                            let unit = item_amount(&item, "unitRefundAmount");
                                            let condition = text_of(&item, "condition");
                                            let item_notes = text_of(&item, "notes");
                                            view! {
                                                <li class="flex flex-col gap-1 py-2.5">
                                                    <span class="flex flex-wrap items-baseline justify-between gap-2">
                                                        <span class="min-w-0 truncate font-mono text-[11px] text-ink">
                                                            {or_dash(product_id)}
                                                        </span>
                                                        <span class="tabular-nums text-[11px] text-ink-soft">
                                                            {format!(
                                                                "Yêu cầu {requested}{}",
                                                                approved
                                                                    .map(|qty| format!(" · duyệt {qty}"))
                                                                    .unwrap_or_default()
                                                            )}
                                                        </span>
                                                    </span>
                                                    <span class="flex flex-wrap items-baseline justify-between gap-2 text-[11px] text-ink-faint">
                                                        <span class="min-w-0 truncate">
                                                            {format!("Tình trạng: {}", or_dash(condition))}
                                                        </span>
                                                        <span class="tabular-nums">
                                                            {match unit {
                                                                Some(value) => shared::format::format_currency(value) + "/đơn vị",
                                                                None => "chưa có giá hoàn".to_string(),
                                                            }}
                                                        </span>
                                                    </span>
                                                    {(!item_notes.is_empty()).then(|| view! {
                                                        <span class="text-[11px] text-ink-soft">
                                                            {format!("Ghi chú: {item_notes}")}
                                                        </span>
                                                    })}
                                                </li>
                                            }
                                        }).collect_view()}
                                    </ul>
                                }
                                .into_any()
                            }}
                        </section>
                    </div>
                }
                .into_any()
            }}
        </Drawer>
    }
}

// ---------------------------------------------------------------------------
// Drawer tạo chuyến lấy hàng: POST /logistics/returns/{id}/create-pickup-trip
// ---------------------------------------------------------------------------

#[component]
fn PickupTripDrawer(
    return_id: String,
    return_label: String,
    open: Signal<bool>,
    on_close: Callback<()>,
    on_created: Callback<String>,
) -> impl IntoView {
    let (drivers, set_drivers) = signal(vec![("".to_string(), "Chọn tài xế".to_string())]);
    let (vehicles, set_vehicles) = signal(vec![("".to_string(), "Chưa gán xe".to_string())]);
    let (driver, set_driver) = signal(String::new());
    let (vehicle, set_vehicle) = signal(String::new());
    let (scheduled_at, set_scheduled_at) = signal(String::new());
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    Effect::new(move |_| {
        if open.get() {
            let driver_selected = driver.get_untracked();
            let vehicle_selected = vehicle.get_untracked();
            spawn_local(async move {
                let driver_options = with_selected_option(
                    load_driver_options(Some("Chọn tài xế")).await,
                    &driver_selected,
                );
                set_drivers.set(driver_options);
                let vehicle_options = with_selected_option(
                    load_vehicle_options(Some("Chưa gán xe")).await,
                    &vehicle_selected,
                );
                set_vehicles.set(vehicle_options);
            });
        }
    });

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        if return_id.is_empty() {
            set_form_error.set(Some("Thiếu mã phiếu trả.".to_string()));
            return;
        }
        let driver_value = driver.get_untracked().trim().to_string();
        if driver_value.is_empty() {
            set_form_error.set(Some(
                "Chọn tài xế sẵn sàng (bằng lái còn hạn) trước khi tạo chuyến.".to_string(),
            ));
            return;
        }
        let mut body = json!({ "driverId": driver_value });
        let vehicle_value = vehicle.get_untracked().trim().to_string();
        if !vehicle_value.is_empty() {
            body["vehicleId"] = Value::String(vehicle_value);
        }
        let at_raw = scheduled_at.get_untracked();
        if !at_raw.trim().is_empty() {
            match local_input_to_rfc3339(&at_raw) {
                Some(value) => body["scheduledAt"] = Value::String(value),
                None => {
                    set_form_error.set(Some("Giờ hẹn lấy không hợp lệ.".to_string()));
                    return;
                }
            }
        }
        let id = return_id.clone();
        set_saving.set(true);
        set_form_error.set(None);
        spawn_local(async move {
            match api::post(
                Portal::Logistics,
                &format!("/logistics/returns/{id}/create-pickup-trip"),
                &body,
            )
            .await
            {
                Ok(value) => {
                    let trip_code = text_of(&value, "tripCode");
                    let trip_id = text_of(&value, "tripId");
                    let message = if !trip_code.is_empty() {
                        format!("Đã tạo chuyến lấy hàng {trip_code}.")
                    } else if !trip_id.is_empty() {
                        format!("Đã tạo chuyến lấy hàng {trip_id}.")
                    } else {
                        "Đã tạo chuyến lấy hàng.".to_string()
                    };
                    set_driver.set(String::new());
                    set_vehicle.set(String::new());
                    set_scheduled_at.set(String::new());
                    set_saving.set(false);
                    on_created.run(message);
                }
                Err(err) => {
                    set_form_error.set(Some(err.message()));
                    set_saving.set(false);
                }
            }
        });
    });

    view! {
        <Drawer open=open title=format!("Tạo chuyến lấy hàng · {return_label}") on_close=on_close>
            <form class="flex flex-col gap-3" on:submit=move |event| {
                event.prevent_default();
                submit.run(());
            }>
                <p class="text-[12px] text-ink-soft">
                    "Chuyến lấy hàng được tạo ở trạng thái Lên kế hoạch; phiếu trả chuyển sang Đã hẹn lấy. Tài xế phải đang sẵn sàng và bằng lái còn hạn."
                </p>
                <Select
                    id="return-pickup-driver"
                    label="Tài xế"
                    value=driver.get()
                    options=drivers.get()
                    disabled=saving.get()
                    on_change=Callback::new(move |value| set_driver.set(value))
                />
                <Select
                    id="return-pickup-vehicle"
                    label="Xe (tuỳ chọn)"
                    value=vehicle.get()
                    options=vehicles.get()
                    disabled=saving.get()
                    on_change=Callback::new(move |value| set_vehicle.set(value))
                />
                <Input
                    id="return-pickup-scheduled-at"
                    label="Giờ hẹn lấy (tuỳ chọn)"
                    type_="datetime-local"
                    value=scheduled_at.get()
                    disabled=saving.get()
                    on_input=Callback::new(move |value| set_scheduled_at.set(value))
                />
                {move || form_error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}
                <div class="mt-2 flex items-center justify-end gap-2">
                    <Button variant=ButtonVariant::Secondary on_click=on_close>
                        "Huỷ"
                    </Button>
                    <Button variant=ButtonVariant::Primary button_type="submit" disabled=saving.get()>
                        {move || if saving.get() { "Đang tạo…" } else { "Tạo chuyến lấy hàng" }}
                    </Button>
                </div>
            </form>
        </Drawer>
    }
}

#[component]
pub fn Returns() -> impl IntoView {
    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (busy, set_busy) = signal(String::new());
    let (detail_open, set_detail_open) = signal(false);
    let (detail_id, set_detail_id) = signal(String::new());
    let (detail_token, set_detail_token) = signal(0_u32);
    let (pickup_open, set_pickup_open) = signal(false);
    let (pickup_id, set_pickup_id) = signal(String::new());
    let (pickup_label, set_pickup_label) = signal(String::new());

    let can_pickup = auth::current(Portal::Logistics).is_some_and(|s| s.allows("returns:approve"));
    let can_create_trip =
        auth::current(Portal::Logistics).is_some_and(|s| s.allows("trips:dispatch"));

    Effect::new(move |_| {
        let _ = reload.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Logistics, "/logistics/returns?limit=100").await {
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

    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));

    let open_detail = Callback::new(move |id: String| {
        if id.is_empty() {
            return;
        }
        set_detail_id.set(id);
        set_detail_open.set(true);
    });

    let open_pickup = Callback::new(move |(id, label): (String, String)| {
        if id.is_empty() {
            return;
        }
        set_pickup_id.set(id);
        set_pickup_label.set(label);
        set_pickup_open.set(true);
    });

    let fire = Callback::new(move |(id, action, ok_message): (String, String, String)| {
        if busy.get_untracked() == id {
            return;
        }
        set_busy.set(id.clone());
        set_notice.set(None);
        spawn_local(async move {
            match api::post(
                Portal::Logistics,
                &format!("/logistics/returns/{id}/{action}"),
                &json!({}),
            )
            .await
            {
                Ok(_) => {
                    set_notice.set(Some(ok_message));
                    set_detail_token.update(|value| *value += 1);
                    set_reload.update(|value| *value += 1);
                }
                Err(err) => {
                    set_notice.set(Some(format!("Không thực hiện được: {}", err.message())))
                }
            }
            set_busy.set(String::new());
        });
    });

    view! {
        <PageBar
            eyebrow="NGOẠI LỆ · TRẢ HÀNG"
            title="Lấy hàng trả"
            description="Tạo chuyến lấy hàng, xác nhận đã lấy và hoàn tất trả hàng về kho."
        />

        {move || {
            if loading.get() {
                return view! {
                    <div class="mt-5">
                        <LoadingRows columns=4 rows=6 />
                    </div>
                }
                .into_any();
            }
            if let Some(message) = error.get() {
                return view! {
                    <div class="mt-5">
                        <ErrorState message=message on_retry=retry />
                    </div>
                }
                .into_any();
            }

            let list = rows.get();
            let waiting = list
                .iter()
                .filter(|row| {
                    matches!(
                        text_of(row, "status").as_str(),
                        "APPROVED" | "PICKUP_SCHEDULED" | "PICKED_UP" | "INSPECTED"
                    )
                })
                .count();

            view! {
                <div class="sl-stagger mt-5 space-y-4">
                    {move || notice.get().map(|message| view! {
                        <PartialBanner tone=StatusTone::Info>{message}</PartialBanner>
                    })}

                    <div class="flex flex-wrap gap-4 border-y border-line py-2 text-[11px] text-ink-soft">
                        <span>
                            "Tổng phiếu · "
                            <span class="tabular-nums text-ink">{list.len()}</span>
                        </span>
                        <span>
                            "Cần lấy hàng · "
                            <span class="tabular-nums text-ink">{waiting}</span>
                        </span>
                    </div>

                    {if list.is_empty() {
                        view! {
                            <EmptyState
                                title="Chưa có phiếu trả hàng"
                                description="Phiếu khách tạo sẽ hiện ở đây sau khi OMS duyệt."
                            />
                        }.into_any()
                    } else {
                        view! {
                            <Panel title="Phiếu trả" label="MỚI NHẤT TRƯỚC">
                                <ul class="divide-y divide-line">
                                    {list.iter().map(|row| {
                                        let id = text_of(row, "id");
                                        let status = text_of(row, "status");
                                        let code = {
                                            let c = text_of(row, "returnCode");
                                            if c.is_empty() { id.clone() } else { c }
                                        };
                                        let tracking = row
                                            .get("order")
                                            .map(|o| text_of(o, "trackingCode"))
                                            .unwrap_or_default();
                                        let recipient = row
                                            .get("order")
                                            .map(|o| text_of(o, "recipientName"))
                                            .unwrap_or_default();
                                        let created = format_datetime(&text_of(row, "createdAt"));
                                        let action = can_pickup
                                            .then(|| pickup_action(&status))
                                            .flatten();
                                        let busy_here = busy.get() == id;
                                        let id_detail = id.clone();
                                        let show_create = can_create_trip && can_create_pickup_trip(&status);
                                        let id_pickup = id.clone();
                                        let code_pickup = code.clone();
                                        view! {
                                            <li class="flex flex-col gap-2 py-3">
                                                <div class="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
                                                    <span class="flex min-w-0 items-baseline gap-2">
                                                        <span class="font-mono text-[12px] font-semibold text-ink">{code}</span>
                                                        {(!tracking.is_empty()).then(|| view! {
                                                            <span class="font-mono text-[10px] text-ink-faint">{tracking}</span>
                                                        })}
                                                    </span>
                                                    <StatusChip tone=status_tone(&status)>
                                                        {status_label(&status)}
                                                    </StatusChip>
                                                </div>
                                                <div class="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1 text-[11px] text-ink-soft">
                                                    <span class="min-w-0 truncate">{recipient}</span>
                                                    <span class="font-mono text-[10px] text-ink-faint">{created}</span>
                                                </div>
                                                <div class="flex flex-wrap items-center gap-1.5">
                                                    <Button
                                                        size=ButtonSize::Sm
                                                        variant=ButtonVariant::Secondary
                                                        on_click=Callback::new(move |_: ()| open_detail.run(id_detail.clone()))
                                                    >
                                                        "Chi tiết"
                                                    </Button>
                                                    {show_create.then(|| view! {
                                                        <Button
                                                            size=ButtonSize::Sm
                                                            variant=ButtonVariant::Secondary
                                                            on_click=Callback::new(move |_: ()| {
                                                                open_pickup.run((id_pickup.clone(), code_pickup.clone()))
                                                            })
                                                        >
                                                            "Tạo chuyến lấy hàng"
                                                        </Button>
                                                    })}
                                                    {action.map(|(action, label, ok_message)| {
                                                        let target = id.clone();
                                                        view! {
                                                            <Button
                                                                size=ButtonSize::Sm
                                                                variant=ButtonVariant::Primary
                                                                disabled=busy_here
                                                                on_click=Callback::new(move |_| fire.run((
                                                                    target.clone(),
                                                                    action.to_string(),
                                                                    ok_message.to_string(),
                                                                )))
                                                            >
                                                                {label}
                                                            </Button>
                                                        }
                                                    })}
                                                </div>
                                            </li>
                                        }
                                    }).collect_view()}
                                </ul>
                            </Panel>
                        }.into_any()
                    }}
                </div>
            }
            .into_any()
        }}

        <ReturnDetailDrawer
            return_id=detail_id.get()
            open=Signal::derive(move || detail_open.get())
            reload_token=Signal::derive(move || detail_token.get())
            on_close=Callback::new(move |_: ()| set_detail_open.set(false))
        />

        <PickupTripDrawer
            return_id=pickup_id.get()
            return_label=pickup_label.get()
            open=Signal::derive(move || pickup_open.get())
            on_close=Callback::new(move |_: ()| set_pickup_open.set(false))
            on_created=Callback::new(move |message: String| {
                set_pickup_open.set(false);
                set_notice.set(Some(message));
                set_detail_token.update(|value| *value += 1);
                set_reload.update(|value| *value += 1);
            })
        />
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pickup_action_only_covers_the_logistics_leg() {
        // Hai bước của điều phối.
        assert_eq!(
            pickup_action("PICKUP_SCHEDULED").map(|(a, _, _)| a),
            Some("confirm-pickup")
        );
        assert_eq!(
            pickup_action("APPROVED").map(|(a, _, _)| a),
            Some("confirm-pickup")
        );
        assert_eq!(
            pickup_action("PICKED_UP").map(|(a, _, _)| a),
            Some("complete-return")
        );
        assert_eq!(
            pickup_action("INSPECTED").map(|(a, _, _)| a),
            Some("complete-return")
        );
        // Duyệt phiếu là việc của OMS: không có nút ở đây.
        assert_eq!(pickup_action("PENDING"), None);
        assert_eq!(pickup_action("REJECTED"), None);
        assert_eq!(pickup_action("REFUNDED"), None);
        assert_eq!(pickup_action("CLOSED"), None);
    }

    #[test]
    fn pickup_trip_only_for_approved_or_scheduled() {
        assert!(can_create_pickup_trip("APPROVED"));
        assert!(can_create_pickup_trip("PICKUP_SCHEDULED"));
        assert!(!can_create_pickup_trip("PENDING"));
        assert!(!can_create_pickup_trip("PICKED_UP"));
        assert!(!can_create_pickup_trip("CLOSED"));
    }

    #[test]
    fn status_labels_are_never_empty() {
        for status in [
            "PENDING",
            "APPROVED",
            "REJECTED",
            "PICKUP_SCHEDULED",
            "PICKED_UP",
            "INSPECTED",
            "REFUNDED",
            "CLOSED",
            "KHONG_BIET",
        ] {
            assert!(!status_label(status).is_empty(), "{status}");
        }
    }
}
