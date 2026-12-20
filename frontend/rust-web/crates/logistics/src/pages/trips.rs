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

//! Danh sách chuyến (`/trips`) và chi tiết chuyến (`/trips/:id`).
//!
//! Danh sách đọc `GET /logistics/trips`, mở chi tiết bằng Drawer
//! (`GET /trips/{id}`) hoặc trang chi tiết `/trips/:id`. Người có
//! `trips:dispatch` sửa thông tin chuyến (`PATCH /trips/{id}`), thêm điểm dừng
//! (`POST /trips/{id}/stops`) và đổi trạng thái
//! (`PATCH /logistics/trips/{id}/status`) đúng theo luật `trip_status_allowed`
//! của backend. Trang chi tiết đọc đúng `GET /trips/{id}` (tài xế, xe, điểm
//! dừng) — không hiển thị lại danh sách mẹ.

use std::sync::Arc;

use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::{use_location, use_navigate};
use serde_json::{json, Value};

use shared::api;
use shared::auth::{self, Portal};
use shared::format::{format_datetime, format_number};
use ui::{
    Button, ButtonSize, ButtonVariant, Column, ConfirmDialog, DataTable, DefinitionList, Drawer,
    EmptyState, ErrorState, Input, KeyValueStrip, LoadingRows, PageBar, Panel, PartialBanner,
    SegmentedFilter, Select, StatusChip, StatusDot, StatusTone,
};

use crate::pages::util::{
    load_driver_options, load_vehicle_options, local_input_to_rfc3339, nested_text, number_input,
    or_dash, rows_of, text_of, with_selected_option,
};

pub(crate) const TRIP_STATUSES: &[&str] = &[
    "PLANNED",
    "DISPATCHED",
    "IN_PROGRESS",
    "COMPLETED",
    "CANCELLED",
];

/// Trạng thái chuyến hợp lệ có thể chuyển tới từ trạng thái hiện tại —
/// cùng luật `trip_status_allowed` ở `tenant_trips.rs`.
pub(crate) fn status_targets(current: &str) -> &'static [&'static str] {
    match current {
        "PLANNED" | "DRAFT" | "NEW" | "SCHEDULED" => &["DISPATCHED", "CANCELLED"],
        "ASSIGNED" => &["DISPATCHED", "IN_PROGRESS", "CANCELLED"],
        "DISPATCHED" => &["IN_PROGRESS", "CANCELLED"],
        "IN_PROGRESS" | "STARTED" | "IN_TRANSIT" => &["COMPLETED", "CANCELLED"],
        _ => &[],
    }
}

/// Bước đi tiếp theo của chuyến (nút chính trên dòng bảng).
pub(crate) fn next_status(current: &str) -> Option<(&'static str, &'static str)> {
    match current {
        "PLANNED" | "DRAFT" | "NEW" | "SCHEDULED" | "ASSIGNED" => Some(("DISPATCHED", "Điều phối")),
        "DISPATCHED" => Some(("IN_PROGRESS", "Bắt đầu")),
        "IN_PROGRESS" | "STARTED" | "IN_TRANSIT" => Some(("COMPLETED", "Kết thúc")),
        _ => None,
    }
}

pub(crate) fn status_label(status: &str) -> String {
    match status {
        "PLANNED" => "Lên kế hoạch".to_string(),
        "DRAFT" => "Nháp".to_string(),
        "NEW" => "Mới".to_string(),
        "SCHEDULED" => "Đã lên lịch".to_string(),
        "ASSIGNED" => "Đã gán".to_string(),
        "DISPATCHED" => "Đã điều phối".to_string(),
        "IN_PROGRESS" => "Đang chạy".to_string(),
        "STARTED" => "Đã xuất bến".to_string(),
        "IN_TRANSIT" => "Đang vận chuyển".to_string(),
        "COMPLETED" => "Hoàn tất".to_string(),
        "CANCELLED" => "Đã huỷ".to_string(),
        other => other.replace('_', " ").to_lowercase(),
    }
}

pub(crate) fn status_tone(status: &str) -> StatusTone {
    match status {
        "COMPLETED" => StatusTone::Success,
        "CANCELLED" => StatusTone::Danger,
        "IN_PROGRESS" | "IN_TRANSIT" | "STARTED" => StatusTone::Info,
        "DISPATCHED" | "ASSIGNED" => StatusTone::Warning,
        _ => StatusTone::Neutral,
    }
}

fn stop_type_label(kind: &str) -> String {
    match kind {
        "DELIVERY" => "Giao hàng".to_string(),
        "PICKUP" => "Lấy hàng".to_string(),
        "RETURN" => "Trả hàng".to_string(),
        "" => "—".to_string(),
        other => other.to_string(),
    }
}

fn can_dispatch() -> bool {
    auth::current(Portal::Logistics).is_some_and(|s| s.allows("trips:dispatch"))
}

/// Gọi `PATCH /logistics/trips/{id}/status`; `on_done` nhận thông điệp thành
/// công để trang cha hiển thị và tải lại.
fn change_status(
    trip_id: &str,
    status: &'static str,
    set_busy: WriteSignal<bool>,
    set_notice: WriteSignal<Option<String>>,
    set_error: WriteSignal<Option<String>>,
    on_done: Callback<String>,
) {
    if trip_id.is_empty() {
        set_error.set(Some("Thiếu mã chuyến.".to_string()));
        return;
    }
    set_notice.set(None);
    set_error.set(None);
    let trip_id = trip_id.to_string();
    spawn_local(async move {
        set_busy.set(true);
        let path = format!("/logistics/trips/{trip_id}/status");
        match api::patch(Portal::Logistics, &path, &json!({ "status": status })).await {
            Ok(_) => on_done.run(format!("Đã chuyển chuyến sang {}.", status_label(status))),
            Err(err) => set_error.set(Some(err.message())),
        }
        set_busy.set(false);
    });
}

// ---------------------------------------------------------------------------
// Drawer sửa chuyến: PATCH /trips/{id}
// ---------------------------------------------------------------------------

#[component]
fn EditTripDrawer(
    trip: Signal<Value>,
    open: Signal<bool>,
    on_close: Callback<()>,
    on_saved: Callback<()>,
) -> impl IntoView {
    let (vehicles, set_vehicles) = signal(vec![("".to_string(), "Chưa gán xe".to_string())]);
    let (drivers, set_drivers) = signal(vec![("".to_string(), "Chưa gán tài xế".to_string())]);
    let (vehicle, set_vehicle) = signal(String::new());
    let (driver, set_driver) = signal(String::new());
    let (weight, set_weight) = signal(String::new());
    let (volume, set_volume) = signal(String::new());
    let (optimized, set_optimized) = signal(false);
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    // Mỗi lần mở Drawer: nạp lại giá trị từ bản ghi chuyến hiện tại.
    Effect::new(move |_| {
        if !open.get() {
            return;
        }
        let current = trip.get_untracked();
        let vehicle_selected = text_of(&current, "vehicleId");
        let driver_selected = text_of(&current, "driverId");
        set_vehicle.set(vehicle_selected.clone());
        set_driver.set(driver_selected.clone());
        set_weight.set(number_input(&current, "totalWeightKg"));
        set_volume.set(number_input(&current, "totalVolumeCbm"));
        set_optimized.set(
            current
                .get("aiOptimized")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        );
        set_form_error.set(None);
        spawn_local(async move {
            let vehicle_options = with_selected_option(
                load_vehicle_options(Some("Chưa gán xe")).await,
                &vehicle_selected,
            );
            set_vehicles.set(vehicle_options);
            let driver_options = with_selected_option(
                load_driver_options(Some("Chưa gán tài xế")).await,
                &driver_selected,
            );
            set_drivers.set(driver_options);
        });
    });

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let current = trip.get_untracked();
        let trip_id = text_of(&current, "id");
        if trip_id.is_empty() {
            set_form_error.set(Some("Thiếu mã chuyến.".to_string()));
            return;
        }
        if vehicle.get_untracked().trim().is_empty() || driver.get_untracked().trim().is_empty() {
            set_form_error.set(Some(
                "Chọn đủ tài xế và xe trước khi lưu chuyến.".to_string(),
            ));
            return;
        }
        let current_vehicle = text_of(&current, "vehicleId");
        let current_driver = text_of(&current, "driverId");
        let current_optimized = current
            .get("aiOptimized")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let weight_raw = weight.get_untracked().trim().replace(',', ".");
        let volume_raw = volume.get_untracked().trim().replace(',', ".");
        let mut body = json!({});
        let vehicle_value = vehicle.get_untracked();
        if !vehicle_value.trim().is_empty() && vehicle_value != current_vehicle {
            body["vehicleId"] = Value::String(vehicle_value.trim().to_string());
        }
        let driver_value = driver.get_untracked();
        if !driver_value.trim().is_empty() && driver_value != current_driver {
            body["driverId"] = Value::String(driver_value.trim().to_string());
        }
        if !weight_raw.is_empty() {
            match weight_raw.parse::<f64>() {
                Ok(value) if value >= 0.0 => body["totalWeightKg"] = json!(value),
                _ => {
                    set_form_error.set(Some("Tải trọng phải là số không âm.".to_string()));
                    return;
                }
            }
        }
        if !volume_raw.is_empty() {
            match volume_raw.parse::<f64>() {
                Ok(value) if value >= 0.0 => body["totalVolumeCbm"] = json!(value),
                _ => {
                    set_form_error.set(Some("Thể tích phải là số không âm.".to_string()));
                    return;
                }
            }
        }
        let optimized_now = optimized.get_untracked();
        if optimized_now != current_optimized {
            body["aiOptimized"] = Value::Bool(optimized_now);
        }
        if body.as_object().is_some_and(|object| object.is_empty()) {
            set_form_error.set(Some("Chưa có thay đổi nào để lưu.".to_string()));
            return;
        }
        set_saving.set(true);
        set_form_error.set(None);
        spawn_local(async move {
            match api::patch(Portal::Logistics, &format!("/trips/{trip_id}"), &body).await {
                Ok(_) => {
                    set_saving.set(false);
                    on_saved.run(());
                }
                Err(err) => {
                    set_form_error.set(Some(err.message()));
                    set_saving.set(false);
                }
            }
        });
    });

    view! {
        <Drawer open=open title="Sửa chuyến" on_close=on_close>
            <form class="flex flex-col gap-3" on:submit=move |event| {
                event.prevent_default();
                submit.run(());
            }>
                <Select
                    id="trip-edit-vehicle"
                    label="Xe"
                    value=vehicle.get()
                    options=vehicles.get()
                    disabled=saving.get()
                    on_change=Callback::new(move |value| set_vehicle.set(value))
                />
                <Select
                    id="trip-edit-driver"
                    label="Tài xế"
                    value=driver.get()
                    options=drivers.get()
                    disabled=saving.get()
                    on_change=Callback::new(move |value| set_driver.set(value))
                />
                <div class="grid gap-3 sm:grid-cols-2">
                    <Input
                        id="trip-edit-weight"
                        label="Tải trọng (kg)"
                        value=weight.get()
                        placeholder="0"
                        disabled=saving.get()
                        on_input=Callback::new(move |value| set_weight.set(value))
                    />
                    <Input
                        id="trip-edit-volume"
                        label="Thể tích (m³)"
                        value=volume.get()
                        placeholder="0"
                        disabled=saving.get()
                        on_input=Callback::new(move |value| set_volume.set(value))
                    />
                </div>
                <label class="flex items-center gap-2 text-[12px] text-ink-soft">
                    <input
                        type="checkbox"
                        class="h-4 w-4 rounded-[4px] border border-line-strong accent-accent"
                        prop:checked=move || optimized.get()
                        on:change=move |event| set_optimized.set(event_target_checked(&event))
                    />
                    "Tuyến đã tối ưu bằng AI"
                </label>
                <p class="text-[11px] text-ink-faint">
                    "Để trống tải trọng hoặc thể tích nếu không muốn đổi giá trị hiện tại."
                </p>
                {move || form_error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}
                <div class="mt-2 flex items-center justify-end gap-2">
                    <Button variant=ButtonVariant::Secondary on_click=on_close>
                        "Huỷ"
                    </Button>
                    <Button variant=ButtonVariant::Primary button_type="submit" disabled=saving.get()>
                        {move || if saving.get() { "Đang lưu…" } else { "Lưu" }}
                    </Button>
                </div>
            </form>
        </Drawer>
    }
}

// ---------------------------------------------------------------------------
// Drawer thêm điểm dừng: POST /trips/{id}/stops
// ---------------------------------------------------------------------------

#[component]
fn AddStopDrawer(
    trip_id: String,
    open: Signal<bool>,
    on_close: Callback<()>,
    on_added: Callback<()>,
) -> impl IntoView {
    let (stop_type, set_stop_type) = signal("DELIVERY".to_string());
    let (sequence, set_sequence) = signal(String::new());
    let (address, set_address) = signal(String::new());
    let (eta, set_eta) = signal(String::new());
    let (order_id, set_order_id) = signal(String::new());
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        if trip_id.is_empty() {
            set_form_error.set(Some("Thiếu mã chuyến.".to_string()));
            return;
        }
        let eta_raw = eta.get_untracked();
        let mut planned_eta = None;
        if !eta_raw.trim().is_empty() {
            match local_input_to_rfc3339(&eta_raw) {
                Some(value) => planned_eta = Some(value),
                None => {
                    set_form_error.set(Some("Giờ dự kiến không hợp lệ.".to_string()));
                    return;
                }
            }
        }
        let sequence_raw = sequence.get_untracked().trim().to_string();
        let mut sequence_value = None;
        if !sequence_raw.is_empty() {
            match sequence_raw.parse::<i32>() {
                Ok(value) if value >= 1 => sequence_value = Some(value),
                _ => {
                    set_form_error.set(Some("Thứ tự phải là số nguyên ≥ 1.".to_string()));
                    return;
                }
            }
        }
        let mut body = json!({
            "stopType": stop_type.get_untracked(),
        });
        if let Some(sequence_value) = sequence_value {
            body["sequence"] = json!(sequence_value);
        }
        if let Some(object) = body.as_object_mut() {
            let address_value = address.get_untracked().trim().to_string();
            if !address_value.is_empty() {
                object.insert("address".to_string(), Value::String(address_value));
            }
            if let Some(value) = planned_eta {
                object.insert("plannedEta".to_string(), Value::String(value));
            }
            let order_value = order_id.get_untracked().trim().to_string();
            if !order_value.is_empty() {
                object.insert("orderId".to_string(), Value::String(order_value));
            }
        }
        let id = trip_id.clone();
        set_saving.set(true);
        set_form_error.set(None);
        spawn_local(async move {
            match api::post(Portal::Logistics, &format!("/trips/{id}/stops"), &body).await {
                Ok(_) => {
                    set_saving.set(false);
                    set_sequence.set(String::new());
                    set_address.set(String::new());
                    set_eta.set(String::new());
                    set_order_id.set(String::new());
                    on_added.run(());
                }
                Err(err) => {
                    set_form_error.set(Some(err.message()));
                    set_saving.set(false);
                }
            }
        });
    });

    let stop_type_options = vec![
        ("DELIVERY".to_string(), "Giao hàng".to_string()),
        ("PICKUP".to_string(), "Lấy hàng".to_string()),
        ("RETURN".to_string(), "Trả hàng".to_string()),
    ];

    view! {
        <Drawer open=open title="Thêm điểm dừng" on_close=on_close>
            <form class="flex flex-col gap-3" on:submit=move |event| {
                event.prevent_default();
                submit.run(());
            }>
                <Select
                    id="trip-stop-type"
                    label="Loại điểm dừng"
                    value=stop_type.get()
                    options=stop_type_options
                    disabled=saving.get()
                    on_change=Callback::new(move |value| set_stop_type.set(value))
                />
                <Input
                    id="trip-stop-address"
                    label="Địa chỉ"
                    value=address.get()
                    placeholder="Số nhà, đường, quận, tỉnh"
                    disabled=saving.get()
                    on_input=Callback::new(move |value| set_address.set(value))
                />
                <div class="grid gap-3 sm:grid-cols-2">
                    <Input
                        id="trip-stop-sequence"
                        label="Thứ tự"
                        value=sequence.get()
                        placeholder="Tự tăng"
                        disabled=saving.get()
                        on_input=Callback::new(move |value| set_sequence.set(value))
                    />
                    <Input
                        id="trip-stop-eta"
                        label="Giờ dự kiến"
                        type_="datetime-local"
                        value=eta.get()
                        disabled=saving.get()
                        on_input=Callback::new(move |value| set_eta.set(value))
                    />
                </div>
                <Input
                    id="trip-stop-order"
                    label="Mã đơn trong chuyến (tuỳ chọn)"
                    value=order_id.get()
                    placeholder="ID đơn cần gắn điểm dừng"
                    disabled=saving.get()
                    on_input=Callback::new(move |value| set_order_id.set(value))
                />
                {move || form_error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}
                <div class="mt-2 flex items-center justify-end gap-2">
                    <Button variant=ButtonVariant::Secondary on_click=on_close>
                        "Huỷ"
                    </Button>
                    <Button variant=ButtonVariant::Primary button_type="submit" disabled=saving.get()>
                        {move || if saving.get() { "Đang lưu…" } else { "Thêm điểm dừng" }}
                    </Button>
                </div>
            </form>
        </Drawer>
    }
}

// ---------------------------------------------------------------------------
// Khối hiển thị điểm dừng + thông tin chuyến (dùng chung Drawer và trang chi tiết)
// ---------------------------------------------------------------------------

fn trip_fields(trip: &Value) -> Vec<(String, String)> {
    let driver_name = {
        let name = nested_text(trip, "driver.user.fullName");
        if name.is_empty() {
            nested_text(trip, "driver.name")
        } else {
            name
        }
    };
    let driver_phone = nested_text(trip, "driver.phone");
    let driver_license = text_of(trip, "driver.licenseNumber");
    let vehicle_plate = nested_text(trip, "vehicle.plateNumber");
    let vehicle_type = nested_text(trip, "vehicle.type");
    let weight = trip
        .get("totalWeightKg")
        .and_then(Value::as_f64)
        .map(|v| format!("{} kg", format_number(v)))
        .unwrap_or_else(|| "—".to_string());
    let volume = trip
        .get("totalVolumeCbm")
        .and_then(Value::as_f64)
        .map(|v| format!("{} m³", format_number(v)))
        .unwrap_or_else(|| "—".to_string());
    let optimized = trip
        .get("aiOptimized")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let departure = text_of(trip, "departureTime");
    let returned = text_of(trip, "returnTime");
    let datetime_or_dash = |raw: String| {
        if raw.is_empty() {
            "—".to_string()
        } else {
            format_datetime(&raw)
        }
    };
    vec![
        (
            "Tài xế".to_string(),
            or_dash(match (driver_name.is_empty(), driver_phone.is_empty()) {
                (false, false) => format!("{driver_name} · {driver_phone}"),
                (false, true) => driver_name,
                (true, false) => driver_phone,
                (true, true) => String::new(),
            }),
        ),
        ("Bằng lái".to_string(), or_dash(driver_license)),
        (
            "Xe".to_string(),
            or_dash(match (vehicle_plate.is_empty(), vehicle_type.is_empty()) {
                (false, false) => format!("{vehicle_plate} · {vehicle_type}"),
                (false, true) => vehicle_plate,
                (true, false) => vehicle_type,
                (true, true) => String::new(),
            }),
        ),
        ("Tải trọng".to_string(), weight),
        ("Thể tích".to_string(), volume),
        (
            "Tối ưu AI".to_string(),
            if optimized { "Có" } else { "Không" }.to_string(),
        ),
        ("Xuất bến".to_string(), datetime_or_dash(departure)),
        ("Về bến".to_string(), datetime_or_dash(returned)),
        (
            "Tạo lúc".to_string(),
            format_datetime(&text_of(trip, "createdAt")),
        ),
    ]
}

#[component]
fn StopList(stops: Vec<Value>) -> impl IntoView {
    if stops.is_empty() {
        return view! {
            <p class="text-[12px] text-ink-soft">"Chuyến chưa có điểm dừng."</p>
        }
        .into_any();
    }
    view! {
        <ul class="divide-y divide-line">
            {stops
                .into_iter()
                .map(|stop| {
                    let sequence = text_of(&stop, "sequence");
                    let stop_kind = text_of(&stop, "stopType");
                    let stop_status = text_of(&stop, "status");
                    let stop_address = text_of(&stop, "address");
                    let eta = text_of(&stop, "plannedEta");
                    let order_code = nested_text(&stop, "order.trackingCode");
                    let recipient = nested_text(&stop, "order.recipientName");
                    view! {
                        <li class="flex flex-col gap-1 py-2.5">
                            <span class="flex flex-wrap items-baseline justify-between gap-2">
                                <span class="flex min-w-0 items-baseline gap-2">
                                    <span class="font-mono text-[11px] text-ink-faint">
                                        {format!("#{sequence}")}
                                    </span>
                                    <span class="text-[12px] font-medium text-ink">
                                        {stop_type_label(&stop_kind)}
                                    </span>
                                    {(!order_code.is_empty()).then(|| view! {
                                        <span class="font-mono text-[10px] text-ink-faint">
                                            {order_code}
                                        </span>
                                    })}
                                </span>
                                <span class="flex items-center gap-1.5 text-[11px] text-ink-soft">
                                    <StatusDot tone=status_tone(&stop_status) />
                                    {if stop_status.is_empty() {
                                        "—".to_string()
                                    } else {
                                        stop_status
                                    }}
                                </span>
                            </span>
                            <span class="text-[11px] text-ink-soft">{or_dash(stop_address)}</span>
                            <span class="flex flex-wrap items-baseline justify-between gap-2 text-[11px] text-ink-faint">
                                <span class="min-w-0 truncate">{recipient}</span>
                                <span class="font-mono text-[10px]">
                                    {if eta.is_empty() {
                                        "Chưa hẹn giờ".to_string()
                                    } else {
                                        format_datetime(&eta)
                                    }}
                                </span>
                            </span>
                        </li>
                    }
                })
                .collect_view()}
        </ul>
    }
    .into_any()
}

fn trip_stops(trip: &Value) -> Vec<Value> {
    trip.get("stops")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Drawer chi tiết chuyến: GET /trips/{id}
// ---------------------------------------------------------------------------

#[component]
fn TripDetailDrawer(
    trip_id: String,
    open: Signal<bool>,
    reload_token: Signal<u32>,
    on_close: Callback<()>,
    on_changed: Callback<String>,
) -> impl IntoView {
    let (detail, set_detail) = signal(None::<Value>);
    let (loading, set_loading) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (busy, set_busy) = signal(false);
    let (action_error, set_action_error) = signal(None::<String>);
    let (edit_open, set_edit_open) = signal(false);
    let (stop_open, set_stop_open) = signal(false);
    let (cancel_open, set_cancel_open) = signal(false);
    let (local_reload, set_local_reload) = signal(0_u32);

    let current_trip_id = {
        let trip_id = trip_id.clone();
        move || {
            let from_detail = detail
                .get()
                .map(|value| text_of(&value, "id"))
                .unwrap_or_default();
            if from_detail.is_empty() {
                trip_id.clone()
            } else {
                from_detail
            }
        }
    };
    let fetch_trip_id = trip_id.clone();

    Effect::new(move |_| {
        let _ = reload_token.get();
        let _ = local_reload.get();
        if !open.get() {
            return;
        }
        let id = fetch_trip_id.clone();
        if id.is_empty() {
            return;
        }
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Logistics, &format!("/trips/{id}")).await {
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

    let retry = Callback::new(move |_: ()| set_local_reload.update(|value| *value += 1));
    let refresh = Callback::new(move |message: String| {
        set_action_error.set(None);
        set_local_reload.update(|value| *value += 1);
        if !message.is_empty() {
            on_changed.run(message);
        }
    });

    view! {
        <Drawer
            open=open
            title="Chi tiết chuyến"
            on_close=Callback::new(move |_: ()| {
                set_edit_open.set(false);
                set_stop_open.set(false);
                set_cancel_open.set(false);
                set_detail.set(None);
                set_error.set(None);
                on_close.run(());
            })
        >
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
                            title="Chưa có dữ liệu chuyến"
                            description="Chọn một chuyến rồi mở chi tiết."
                        />
                    }
                    .into_any();
                };

                let id = text_of(&value, "id");
                let status = text_of(&value, "status");
                let stops = trip_stops(&value);
                let targets = status_targets(&status).to_vec();
                let may_operate = can_dispatch();

                view! {
                    <div class="space-y-5">
                        {move || action_error.get().map(|message| view! {
                            <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                        })}
                        <DefinitionList items=trip_fields(&value) />

                        {may_operate.then(|| view! {
                            <div class="flex flex-wrap items-center gap-2">
                                <Button
                                    size=ButtonSize::Sm
                                    variant=ButtonVariant::Secondary
                                    on_click=Callback::new(move |_: ()| {
                                        set_action_error.set(None);
                                        set_edit_open.set(true);
                                    })
                                >
                                    "Sửa chuyến"
                                </Button>
                                <Button
                                    size=ButtonSize::Sm
                                    variant=ButtonVariant::Secondary
                                    on_click=Callback::new(move |_: ()| {
                                        set_action_error.set(None);
                                        set_stop_open.set(true);
                                    })
                                >
                                    "Thêm điểm dừng"
                                </Button>
                                {next_status(&status).map(|(target, label)| {
                                    let id_next = id.clone();
                                    view! {
                                        <Button
                                            size=ButtonSize::Sm
                                            variant=ButtonVariant::Primary
                                            disabled=busy.get()
                                            on_click=Callback::new(move |_: ()| {
                                                change_status(
                                                    &id_next,
                                                    target,
                                                    set_busy,
                                                    set_action_error,
                                                    set_action_error,
                                                    Callback::new(move |message: String| {
                                                        refresh.run(message);
                                                    }),
                                                );
                                            })
                                        >
                                            {label}
                                        </Button>
                                    }
                                })}
                                {targets.contains(&"CANCELLED").then(|| {
                                    view! {
                                        <Button
                                            size=ButtonSize::Sm
                                            variant=ButtonVariant::Danger
                                            disabled=busy.get()
                                            on_click=Callback::new(move |_: ()| {
                                                set_action_error.set(None);
                                                set_cancel_open.set(true);
                                            })
                                        >
                                            "Huỷ chuyến"
                                        </Button>
                                    }
                                })}
                            </div>
                        })}

                        <section class="space-y-2">
                            <h3 class="text-[11px] font-semibold uppercase tracking-[0.14em] text-ink-faint">
                                "Điểm dừng"
                            </h3>
                            <StopList stops=stops />
                        </section>
                    </div>
                }
                .into_any()
            }}

            {move || {
                let value = detail.get();
                match value {
                    Some(_) if edit_open.get() => view! {
                        <EditTripDrawer
                            trip=Signal::derive(move || detail.get().unwrap_or(Value::Null))
                            open=Signal::derive(move || edit_open.get())
                            on_close=Callback::new(move |_: ()| set_edit_open.set(false))
                            on_saved=Callback::new(move |_: ()| {
                                set_edit_open.set(false);
                                refresh.run("Đã cập nhật chuyến.".to_string());
                            })
                        />
                    }.into_any(),
                    _ => ().into_any(),
                }
            }}

            {move || stop_open.get().then(|| {
                let stop_id = current_trip_id();
                view! {
                    <AddStopDrawer
                        trip_id=stop_id
                        open=Signal::derive(move || stop_open.get())
                        on_close=Callback::new(move |_: ()| set_stop_open.set(false))
                        on_added=Callback::new(move |_: ()| {
                            set_stop_open.set(false);
                            refresh.run("Đã thêm điểm dừng.".to_string());
                        })
                    />
                }
            })}

            {move || {
                let code_cancel = detail
                    .get()
                    .map(|row| {
                        let raw = text_of(&row, "tripCode");
                        if raw.is_empty() { text_of(&row, "id") } else { raw }
                    })
                    .unwrap_or_default();
                cancel_open.get().then(|| view! {
                    <ConfirmDialog
                        open=true
                        title="Huỷ chuyến"
                        message=format!("Huỷ chuyến {code_cancel}? Tài xế và xe đang gán sẽ được giải phóng.")
                        confirm_label=if busy.get() { "Đang xử lý…".to_string() } else { "Huỷ chuyến".to_string() }
                        on_confirm=Callback::new(move |_: ()| {
                            let id = detail
                                .get_untracked()
                                .map(|row| text_of(&row, "id"))
                                .unwrap_or_default();
                            set_cancel_open.set(false);
                            change_status(
                                &id,
                                "CANCELLED",
                                set_busy,
                                set_action_error,
                                set_action_error,
                                Callback::new(move |message: String| {
                                    refresh.run(message);
                                }),
                            );
                        })
                        on_cancel=Callback::new(move |_: ()| {
                            if !busy.get_untracked() {
                                set_cancel_open.set(false);
                            }
                        })
                    />
                })
            }}
        </Drawer>
    }
}

/// Các callback hàng bảng chuyến. `Callback` không `Copy` nên gom một struct
/// để cell `ChildrenFn` (gọi nhiều lần cho bảng desktop và dòng xếp mobile)
/// lấy bản sao khi render.
#[derive(Clone, Copy)]
struct TripRowActions {
    next: Callback<()>,
    view: Callback<()>,
    edit: Callback<()>,
    stop: Callback<()>,
    cancel: Callback<()>,
}

fn render_trip_actions(
    next_label: Option<&'static str>,
    is_terminal: bool,
    may_operate: bool,
    actions: TripRowActions,
) -> AnyView {
    if !may_operate {
        return view! {
            <span class="flex items-center justify-end whitespace-nowrap">
                <Button
                    size=ButtonSize::Sm
                    variant=ButtonVariant::Secondary
                    on_click=actions.view
                >
                    "Chi tiết"
                </Button>
            </span>
        }
        .into_any();
    }
    view! {
        <span class="flex items-center justify-end gap-1.5 whitespace-nowrap">
            {next_label.map(|label| view! {
                <Button
                    size=ButtonSize::Sm
                    variant=ButtonVariant::Primary
                    on_click=actions.next
                >
                    {label}
                </Button>
            })}
            <Button
                size=ButtonSize::Sm
                variant=ButtonVariant::Secondary
                on_click=actions.view
            >
                "Chi tiết"
            </Button>
            <Button
                size=ButtonSize::Sm
                variant=ButtonVariant::Secondary
                on_click=actions.edit
            >
                "Sửa"
            </Button>
            <Button
                size=ButtonSize::Sm
                variant=ButtonVariant::Secondary
                on_click=actions.stop
            >
                "Điểm dừng"
            </Button>
            {(!is_terminal).then(|| view! {
                <Button
                    size=ButtonSize::Sm
                    variant=ButtonVariant::Danger
                    on_click=actions.cancel
                >
                    "Huỷ"
                </Button>
            })}
        </span>
    }
    .into_any()
}

// ---------------------------------------------------------------------------
// Trang danh sách /trips
// ---------------------------------------------------------------------------

#[component]
pub fn Trips() -> impl IntoView {
    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (action_error, set_action_error) = signal(None::<String>);
    let (filter, set_filter) = signal(String::new());
    let (search, set_search) = signal(String::new());
    let (busy, set_busy) = signal(false);
    let (pending_cancel, set_pending_cancel) = signal(None::<Value>);
    let (detail_open, set_detail_open) = signal(false);
    let (detail_id, set_detail_id) = signal(String::new());
    let (detail_token, set_detail_token) = signal(0_u32);
    let (edit_open, set_edit_open) = signal(false);
    let (edit_trip, set_edit_trip) = signal(None::<Value>);
    let (stop_open, set_stop_open) = signal(false);
    let (stop_trip_id, set_stop_trip_id) = signal(String::new());

    let may_operate = can_dispatch();

    Effect::new(move |_| {
        let _ = reload.get();
        let status = filter.get();
        let term = search.get().trim().to_string();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            let mut path = String::from("/logistics/trips?limit=100");
            if !status.is_empty() {
                path.push_str(&format!("&status={status}"));
            }
            if !term.is_empty() {
                path.push_str(&format!("&search={}", encode_query(&term)));
            }
            match api::get(Portal::Logistics, &path).await {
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
        set_notice.set(None);
        set_action_error.set(None);
        set_detail_open.set(true);
    });

    let changed = Callback::new(move |message: String| {
        if !message.is_empty() {
            set_notice.set(Some(message));
        }
        set_detail_token.update(|value| *value += 1);
        set_reload.update(|value| *value += 1);
    });

    let reload_after_action = Callback::new(move |message: String| {
        if !message.is_empty() {
            set_notice.set(Some(message));
        }
        set_detail_token.update(|value| *value += 1);
        set_reload.update(|value| *value += 1);
    });

    let confirm_cancel = Callback::new(move |_: ()| {
        let Some(trip) = pending_cancel.get_untracked() else {
            return;
        };
        let id = text_of(&trip, "id");
        set_pending_cancel.set(None);
        change_status(
            &id,
            "CANCELLED",
            set_busy,
            set_notice,
            set_action_error,
            reload_after_action,
        );
    });

    let build_rows = move || {
        rows.get()
            .into_iter()
            .map(|row| {
                let id = text_of(&row, "id");
                let code = {
                    let raw = text_of(&row, "tripCode");
                    if raw.is_empty() { id.clone() } else { raw }
                };
                let status = text_of(&row, "status");
                let driver = {
                    let name = nested_text(&row, "driver.user.fullName");
                    if name.is_empty() {
                        nested_text(&row, "driver.name")
                    } else {
                        name
                    }
                };
                let plate = nested_text(&row, "vehicle.plateNumber");
                let created = format_datetime(&text_of(&row, "createdAt"));

                let id_detail = id.clone();
                let detail_cb = Callback::new(move |_: ()| open_detail.run(id_detail.clone()));
                let code_cell = code.clone();
                let status_for_chip = status.clone();
                let status_for_table = status.clone();
                let driver_cell = driver.clone();
                let plate_cell = plate.clone();
                let mut cells: Vec<ChildrenFn> = vec![
                    Arc::new(move || {
                        view! {
                            <button
                                type="button"
                                class="text-left font-mono text-[12px] font-semibold text-ink underline decoration-line-strong underline-offset-2 hover:text-accent"
                                on:click=move |_| detail_cb.run(())
                            >
                                {code_cell.clone()}
                            </button>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        let status = status_for_chip.clone();
                        view! {
                            <StatusChip tone=status_tone(&status)>
                                {status_label(&status)}
                            </StatusChip>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! { <span class="block text-[12px] text-ink-soft">{or_dash(driver_cell.clone())}</span> }.into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! { <span class="block font-mono text-[12px] text-ink-soft">{or_dash(plate_cell.clone())}</span> }.into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! { <span class="block text-[12px] tabular-nums text-ink-soft">{created.clone()}</span> }.into_any()
                    }) as ChildrenFn,
                ];

                if may_operate {
                    let is_terminal = matches!(status_for_table.as_str(), "COMPLETED" | "CANCELLED");
                    let next_info = next_status(&status_for_table);
                    let next_cb = {
                        let id_value = id.clone();
                        Callback::new(move |_: ()| {
                            if let Some((target, _)) = next_info {
                                change_status(
                                    &id_value,
                                    target,
                                    set_busy,
                                    set_notice,
                                    set_action_error,
                                    reload_after_action,
                                );
                            }
                        })
                    };
                    let edit_cb = {
                        let row_edit = row.clone();
                        Callback::new(move |_: ()| {
                            set_notice.set(None);
                            set_action_error.set(None);
                            set_edit_trip.set(Some(row_edit.clone()));
                            set_edit_open.set(true);
                        })
                    };
                    let stop_cb = {
                        let id_value = id.clone();
                        Callback::new(move |_: ()| {
                            set_notice.set(None);
                            set_action_error.set(None);
                            set_stop_trip_id.set(id_value.clone());
                            set_stop_open.set(true);
                        })
                    };
                    let cancel_cb = {
                        let row_cancel = row.clone();
                        Callback::new(move |_: ()| {
                            set_notice.set(None);
                            set_action_error.set(None);
                            set_pending_cancel.set(Some(row_cancel.clone()));
                        })
                    };
                    let view_cb = {
                        let id_value = id.clone();
                        Callback::new(move |_: ()| open_detail.run(id_value.clone()))
                    };
                    let next_label = next_info.map(|(_, label)| label);
                    let actions = TripRowActions {
                        next: next_cb,
                        view: view_cb,
                        edit: edit_cb,
                        stop: stop_cb,
                        cancel: cancel_cb,
                    };
                    let may_operate_here = true;
                    let is_terminal_state = is_terminal;
                    cells.push(Arc::new(move || {
                        let actions = actions;
                        render_trip_actions(
                            next_label,
                            is_terminal_state,
                            may_operate_here,
                            actions,
                        )
                    }) as ChildrenFn);
                } else {
                    let view_cb = {
                        let id_value = id.clone();
                        Callback::new(move |_: ()| open_detail.run(id_value.clone()))
                    };
                    cells.push(Arc::new(move || {
                        render_trip_actions(None, true, false, TripRowActions {
                            next: view_cb,
                            view: view_cb,
                            edit: view_cb,
                            stop: view_cb,
                            cancel: view_cb,
                        })
                    }) as ChildrenFn);
                }
                cells
            })
            .collect()
    };

    let filter_options: Vec<(String, String)> =
        std::iter::once(("".to_string(), "Tất cả".to_string()))
            .chain(
                TRIP_STATUSES
                    .iter()
                    .map(|status| ((*status).to_string(), status_label(status))),
            )
            .collect();

    view! {
        <section class="py-2">
            <PageBar
                eyebrow="01 · VẬN TẢI · CHUYẾN"
                title="Danh sách chuyến"
                description="Chuyến theo trạng thái, tài xế và xe; mở chi tiết để xem điểm dừng."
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

                <Panel index="01" label="DANH SÁCH" title="Chuyến vận tải">
                    <div class="mb-3 flex flex-wrap items-end justify-between gap-3">
                        <SegmentedFilter
                            options=filter_options
                            value=Signal::derive(move || filter.get())
                            on_change=Callback::new(move |value| set_filter.set(value))
                        />
                        <div class="flex min-w-[220px] flex-1 items-end justify-end">
                            <Input
                                id="trip-search"
                                label="Tìm mã chuyến"
                                value=search.get()
                                placeholder="TRP-…"
                                on_input=Callback::new(move |value| set_search.set(value))
                            />
                        </div>
                    </div>

                    {move || {
                        if loading.get() {
                            return view! { <LoadingRows columns=5 rows=5 /> }.into_any();
                        }
                        if let Some(message) = error.get() {
                            return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                        }
                        if rows.get().is_empty() {
                            return view! {
                                <EmptyState
                                    title="Chưa có chuyến nào"
                                    description="Chuyến tạo ở bảng điều phối sẽ hiện ở đây."
                                />
                            }
                            .into_any();
                        }
                        let columns = vec![
                            Column::identity("Chuyến"),
                            Column::always("Trạng thái"),
                            Column::from_sm("Tài xế"),
                            Column::from_sm("Xe"),
                            Column::from_xl("Tạo lúc"),
                            Column::right("Thao tác"),
                        ];
                        view! { <DataTable columns=columns rows=build_rows() /> }.into_any()
                    }}
                </Panel>
            </div>

            <EditTripDrawer
                trip=Signal::derive(move || edit_trip.get().unwrap_or(Value::Null))
                open=Signal::derive(move || edit_open.get())
                on_close=Callback::new(move |_: ()| set_edit_open.set(false))
                on_saved=Callback::new(move |_: ()| {
                    set_edit_open.set(false);
                    set_notice.set(Some("Đã cập nhật chuyến.".to_string()));
                    set_detail_token.update(|value| *value += 1);
                    set_reload.update(|value| *value += 1);
                })
            />

            <AddStopDrawer
                trip_id=stop_trip_id.get()
                open=Signal::derive(move || stop_open.get())
                on_close=Callback::new(move |_: ()| set_stop_open.set(false))
                on_added=Callback::new(move |_: ()| {
                    set_stop_open.set(false);
                    set_notice.set(Some("Đã thêm điểm dừng.".to_string()));
                    set_reload.update(|value| *value += 1);
                })
            />

            <TripDetailDrawer
                trip_id=detail_id.get()
                open=Signal::derive(move || detail_open.get())
                reload_token=Signal::derive(move || detail_token.get())
                on_close=Callback::new(move |_: ()| set_detail_open.set(false))
                on_changed=changed
            />

            {move || pending_cancel.get().map(|row| {
                let code = {
                    let raw = text_of(&row, "tripCode");
                    if raw.is_empty() { text_of(&row, "id") } else { raw }
                };
                view! {
                    <ConfirmDialog
                        open=true
                        title="Huỷ chuyến"
                        message=format!("Huỷ chuyến {code}? Tài xế và xe đang gán sẽ được giải phóng.")
                        confirm_label=if busy.get() { "Đang xử lý…".to_string() } else { "Huỷ chuyến".to_string() }
                        on_confirm=confirm_cancel
                        on_cancel=Callback::new(move |_: ()| {
                            if !busy.get_untracked() {
                                set_pending_cancel.set(None);
                            }
                        })
                    />
                }
            })}
        </section>
    }
}

fn encode_query(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Trang chi tiết /trips/:id
// ---------------------------------------------------------------------------

#[component]
pub fn TripDetail() -> impl IntoView {
    let location = use_location();
    let navigate = use_navigate();
    let trip_id = {
        let pathname = location.pathname.get();
        pathname
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_string()
    };

    let (trip, set_trip) = signal(None::<Value>);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (action_error, set_action_error) = signal(None::<String>);
    let (busy, set_busy) = signal(false);
    let (edit_open, set_edit_open) = signal(false);
    let (stop_open, set_stop_open) = signal(false);
    let (cancel_open, set_cancel_open) = signal(false);

    let may_operate = can_dispatch();
    let fetch_id = trip_id.clone();

    Effect::new(move |_| {
        let _ = reload.get();
        let current_id = fetch_id.clone();
        if current_id.is_empty() {
            set_error.set(Some("Thiếu mã chuyến trên đường dẫn.".to_string()));
            set_loading.set(false);
            return;
        }
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Logistics, &format!("/trips/{current_id}")).await {
                Ok(value) => {
                    set_trip.set(Some(value));
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_trip.set(None);
                    set_loading.set(false);
                }
            }
        });
    });

    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));
    let refresh = Callback::new(move |message: String| {
        if !message.is_empty() {
            set_notice.set(Some(message));
        }
        set_reload.update(|value| *value += 1);
    });

    let go_back = Callback::new(move |_: ()| {
        navigate("/trips", Default::default());
    });

    view! {
        <section class="py-2">
            {move || {
                if loading.get() && trip.get().is_none() {
                    return view! { <LoadingRows columns=4 rows=6 /> }.into_any();
                }
                if let Some(message) = error.get() {
                    return view! {
                        <>
                            <PageBar
                                eyebrow="02 · VẬN TẢI · CHUYẾN"
                                title="Không tải được chuyến"
                                description="Kiểm tra mã chuyến hoặc thử lại."
                            />
                            <div class="mt-6 max-w-2xl">
                                <ErrorState message=message on_retry=retry />
                            </div>
                        </>
                    }
                    .into_any();
                }
                let Some(value) = trip.get() else {
                    return view! {
                        <EmptyState
                            title="Chưa có dữ liệu chuyến"
                            description="Chọn một chuyến trong danh sách để xem chi tiết."
                        />
                    }
                    .into_any();
                };

                let id = text_of(&value, "id");
                let code = {
                    let raw = text_of(&value, "tripCode");
                    if raw.is_empty() { id.clone() } else { raw }
                };
                let status = text_of(&value, "status");
                let stops = trip_stops(&value);
                let targets = status_targets(&status).to_vec();
                let next_info = next_status(&status);
                let pod_link = Portal::Logistics.href(&format!("/trips/{id}/pod"));
                let id_next = id.clone();

                let actions = view! {
                    <div class="flex flex-wrap items-center gap-2">
                        <Button
                            size=ButtonSize::Sm
                            variant=ButtonVariant::Secondary
                            on_click=go_back
                        >
                            "Danh sách chuyến"
                        </Button>
                        {may_operate.then(|| view! {
                            <Button
                                size=ButtonSize::Sm
                                variant=ButtonVariant::Secondary
                                on_click=Callback::new(move |_: ()| {
                                    set_action_error.set(None);
                                    set_edit_open.set(true);
                                })
                            >
                                "Sửa chuyến"
                            </Button>
                        })}
                        {may_operate.then(|| view! {
                            <Button
                                size=ButtonSize::Sm
                                variant=ButtonVariant::Secondary
                                on_click=Callback::new(move |_: ()| {
                                    set_action_error.set(None);
                                    set_stop_open.set(true);
                                })
                            >
                                "Thêm điểm dừng"
                            </Button>
                        })}
                        {(may_operate && next_info.is_some()).then(|| {
                            let (target, label) = next_info.unwrap_or_default();
                            let target_id = id_next.clone();
                            view! {
                                <Button
                                    size=ButtonSize::Sm
                                    variant=ButtonVariant::Primary
                                    disabled=busy.get()
                                    on_click=Callback::new(move |_: ()| {
                                        change_status(
                                            &target_id,
                                            target,
                                            set_busy,
                                            set_notice,
                                            set_action_error,
                                            refresh,
                                        );
                                    })
                                >
                                    {label}
                                </Button>
                            }
                        })}
                        {(may_operate && targets.contains(&"CANCELLED")).then(|| {
                            view! {
                                <Button
                                    size=ButtonSize::Sm
                                    variant=ButtonVariant::Danger
                                    disabled=busy.get()
                                    on_click=Callback::new(move |_: ()| {
                                        set_action_error.set(None);
                                        set_cancel_open.set(true);
                                    })
                                >
                                    "Huỷ chuyến"
                                </Button>
                            }
                        })}
                    </div>
                }
                .into_any();

                view! {
                    <>
                        <PageBar
                            eyebrow="02 · VẬN TẢI · CHUYẾN"
                            title=code.clone()
                            description="Thông tin chuyến, tài xế, xe và thứ tự điểm dừng."
                            actions=actions
                        />
                        {move || notice.get().map(|message| view! {
                            <div class="mt-3">
                                <PartialBanner tone=StatusTone::Info>{message}</PartialBanner>
                            </div>
                        })}
                        {move || action_error.get().map(|message| view! {
                            <div class="mt-3">
                                <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                            </div>
                        })}
                        <KeyValueStrip
                            items=vec![
                                ("Mã chuyến".to_string(), code.clone()),
                                ("Trạng thái".to_string(), status_label(&status)),
                                ("Điểm dừng".to_string(), stops.len().to_string()),
                                ("Mã chuyến".to_string(), id.clone()),
                            ]
                        />
                        <div class="mt-6 grid gap-6 lg:grid-cols-[minmax(0,1.2fr)_minmax(0,1fr)]">
                            <Panel title="Điểm dừng" label="LỘ TRÌNH">
                                <StopList stops=stops />
                            </Panel>

                            <Panel title="Thông tin chuyến" label="HỒ SƠ">
                                <DefinitionList items=trip_fields(&value) />
                                <div class="mt-4 border-t border-line pt-3">
                                    <a
                                        href=pod_link
                                        class="text-[12px] font-medium text-accent underline-offset-2 hover:underline"
                                    >
                                        "Xem biên bản giao hàng (POD)"
                                    </a>
                                </div>
                            </Panel>
                        </div>

                        {move || {
                            let value = trip.get();
                            match value {
                                Some(_) if edit_open.get() => view! {
                                    <EditTripDrawer
                                        trip=Signal::derive(move || trip.get().unwrap_or(Value::Null))
                                        open=Signal::derive(move || edit_open.get())
                                        on_close=Callback::new(move |_: ()| set_edit_open.set(false))
                                        on_saved=Callback::new(move |_: ()| {
                                            set_edit_open.set(false);
                                            refresh.run("Đã cập nhật chuyến.".to_string());
                                        })
                                    />
                                }.into_any(),
                                _ => ().into_any(),
                            }
                        }}

                        {move || stop_open.get().then(|| {
                            let stop_id = trip
                                .get_untracked()
                                .map(|row| text_of(&row, "id"))
                                .filter(|value| !value.is_empty())
                                .unwrap_or_else(|| {
                                    let path = location.pathname.get_untracked();
                                    path.trim_end_matches('/')
                                        .rsplit('/')
                                        .next()
                                        .unwrap_or_default()
                                        .to_string()
                                });
                            view! {
                                <AddStopDrawer
                                    trip_id=stop_id
                                    open=Signal::derive(move || stop_open.get())
                                    on_close=Callback::new(move |_: ()| set_stop_open.set(false))
                                    on_added=Callback::new(move |_: ()| {
                                        set_stop_open.set(false);
                                        refresh.run("Đã thêm điểm dừng.".to_string());
                                    })
                                />
                            }
                        })}

                        {move || {
                            let code_cancel = trip
                                .get()
                                .map(|row| {
                                    let raw = text_of(&row, "tripCode");
                                    if raw.is_empty() { text_of(&row, "id") } else { raw }
                                })
                                .unwrap_or_default();
                            cancel_open.get().then(|| view! {
                                <ConfirmDialog
                                    open=true
                                    title="Huỷ chuyến"
                                    message=format!("Huỷ chuyến {code_cancel}? Tài xế và xe đang gán sẽ được giải phóng.")
                                    confirm_label=if busy.get() { "Đang xử lý…".to_string() } else { "Huỷ chuyến".to_string() }
                                    on_confirm=Callback::new(move |_: ()| {
                                        let id = trip
                                            .get_untracked()
                                            .map(|row| text_of(&row, "id"))
                                            .unwrap_or_default();
                                        set_cancel_open.set(false);
                                        change_status(
                                            &id,
                                            "CANCELLED",
                                            set_busy,
                                            set_notice,
                                            set_action_error,
                                            refresh,
                                        );
                                    })
                                    on_cancel=Callback::new(move |_: ()| {
                                        if !busy.get_untracked() {
                                            set_cancel_open.set(false);
                                        }
                                    })
                                />
                            })
                        }}
                    </>
                }
                .into_any()
            }}
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_targets_follow_backend_rules() {
        assert_eq!(status_targets("PLANNED"), &["DISPATCHED", "CANCELLED"]);
        assert_eq!(status_targets("DISPATCHED"), &["IN_PROGRESS", "CANCELLED"]);
        assert_eq!(status_targets("IN_PROGRESS"), &["COMPLETED", "CANCELLED"]);
        assert!(status_targets("COMPLETED").is_empty());
        assert!(status_targets("CANCELLED").is_empty());
    }

    #[test]
    fn next_status_matches_targets() {
        assert_eq!(next_status("PLANNED"), Some(("DISPATCHED", "Điều phối")));
        assert_eq!(next_status("DISPATCHED"), Some(("IN_PROGRESS", "Bắt đầu")));
        assert_eq!(next_status("IN_PROGRESS"), Some(("COMPLETED", "Kết thúc")));
        assert_eq!(next_status("COMPLETED"), None);
        assert_eq!(next_status("CANCELLED"), None);
    }

    #[test]
    fn status_labels_are_never_empty() {
        for status in TRIP_STATUSES {
            assert!(!status_label(status).is_empty(), "{status}");
        }
        assert!(!status_label("KHONG_BIET").is_empty());
    }
}
