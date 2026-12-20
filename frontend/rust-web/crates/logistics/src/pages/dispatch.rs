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

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use shared::api;
use shared::auth;
use shared::auth::Portal;
use shared::format::{format_currency, format_datetime};
use shell::resource::status_label;
use ui::{
    Button, ButtonSize, ButtonVariant, ErrorState, Input, LoadingRows, PageBar, Panel,
    PartialBanner, Select, StatusDot, StatusTone,
};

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

#[derive(Debug, Clone, Default)]
struct Board {
    unassigned: Vec<Value>,
    trips: Vec<Value>,
}

async fn load() -> Result<Board, String> {
    let unassigned = api::get(Portal::Logistics, "/logistics/dispatch/unassigned-orders")
        .await
        .map_err(|error| error.message())?;
    let trips = api::get(Portal::Logistics, "/logistics/trips?limit=100")
        .await
        .map_err(|error| error.message())?;

    Ok(Board {
        unassigned: rows_of(&unassigned),
        trips: rows_of(&trips),
    })
}

fn trip_status_tone(status: &str) -> StatusTone {
    match status {
        "COMPLETED" => StatusTone::Success,
        "CANCELLED" => StatusTone::Danger,
        "IN_PROGRESS" | "IN_TRANSIT" | "STARTED" => StatusTone::Info,
        _ => StatusTone::Warning,
    }
}

fn trip_action_path(trip_id: &str, action: &str) -> String {
    if action == "cancel" {
        format!("/trips/{trip_id}/cancel")
    } else {
        format!("/logistics/trips/{trip_id}/{action}")
    }
}

#[component]
fn TripActions(trip: Value, on_done: Callback<()>) -> impl IntoView {
    let trip_id = text_of(&trip, "id");
    let status = text_of(&trip, "status");
    let (error, set_error) = signal(None::<String>);
    let (busy, set_busy) = signal(false);

    let fire = {
        let trip_id = trip_id.clone();
        Callback::new(move |action: &'static str| {
            let trip_id = trip_id.clone();
            if busy.get_untracked() {
                return;
            }
            set_busy.set(true);
            set_error.set(None);
            spawn_local(async move {
                let path = trip_action_path(&trip_id, action);
                match api::post(Portal::Logistics, &path, &json!({})).await {
                    Ok(_) => on_done.run(()),
                    Err(err) => set_error.set(Some(err.message())),
                }
                set_busy.set(false);
            });
        })
    };

    // Điều phối/bắt đầu/kết thúc/huỷ chuyến đều đòi `trips:dispatch`
    // (`tenant_trips.rs:432,603,633,664`).
    let may_operate =
        auth::current(Portal::Logistics).is_some_and(|session| session.allows("trips:dispatch"));
    let can_dispatch = may_operate
        && matches!(
            status.as_str(),
            "PLANNED" | "DRAFT" | "NEW" | "SCHEDULED" | "ASSIGNED"
        );
    let can_start = may_operate && status == "DISPATCHED";
    let can_complete =
        may_operate && matches!(status.as_str(), "IN_PROGRESS" | "STARTED" | "IN_TRANSIT");
    let can_cancel = can_dispatch || can_start || can_complete;

    view! {
        <div class="flex flex-wrap items-center gap-1.5">
            {can_dispatch.then(|| {
                view! {
                    <Button
                        size=ButtonSize::Sm
                        variant=ButtonVariant::Primary
                        disabled=busy.get_untracked()
                        on_click=Callback::new(move |_| fire.run("dispatch"))
                    >
                        "Điều phối"
                    </Button>
                }
            })}
            {can_start.then(|| {
                view! {
                    <Button
                        size=ButtonSize::Sm
                        variant=ButtonVariant::Primary
                        disabled=busy.get_untracked()
                        on_click=Callback::new(move |_| fire.run("start"))
                    >
                        "Bắt đầu"
                    </Button>
                }
            })}
            {can_complete.then(|| {
                view! {
                    <Button
                        size=ButtonSize::Sm
                        variant=ButtonVariant::Secondary
                        disabled=busy.get_untracked()
                        on_click=Callback::new(move |_| fire.run("complete"))
                    >
                        "Kết thúc"
                    </Button>
                }
            })}
            {can_cancel.then(|| {
                view! {
                    <Button
                        size=ButtonSize::Sm
                        variant=ButtonVariant::Danger
                        disabled=busy.get_untracked()
                        on_click=Callback::new(move |_| fire.run("cancel"))
                    >
                        "Huỷ"
                    </Button>
                }
            })}
            {move || error.get().map(|message| view! {
                <span class="text-[11px] text-danger">{message}</span>
            })}
        </div>
    }
}

/// Tạo chuyến mới.
///
/// Bảng điều phối có câu "Tạo chuyến trước khi gán đơn" nhưng trước đây không
/// có chỗ nào tạo: người điều phối phải gọi API tay. Đây là màn tạo tối thiểu —
/// backend chỉ nhận xe, tài xế và tải trọng, nên chỉ mở đúng ba trường đó.
#[component]
fn CreateTrip(
    /// Gọi sau khi tạo xong; tham số là thông điệp thành công.
    ///
    /// Thông điệp do **trang cha** giữ: tạo chuyến thành công sẽ tải lại bảng
    /// điều phối, và lần tải lại đó remount form — để thông điệp trong form thì
    /// nó bị xoá ngay, người dùng không biết đã tạo được hay chưa.
    on_created: Callback<String>,
) -> impl IntoView {
    let (vehicles, set_vehicles) = signal(Vec::<(String, String)>::new());
    let (drivers, set_drivers) = signal(Vec::<(String, String)>::new());
    let (vehicle, set_vehicle) = signal(String::new());
    let (driver, set_driver) = signal(String::new());
    let (weight, set_weight) = signal(String::new());
    let (busy, set_busy) = signal(false);
    let (error, set_error) = signal(None::<String>);

    let load_options = move || {
        spawn_local(async move {
            if let Ok(value) = api::get(Portal::Logistics, "/vehicles").await {
                // API trả `plateNumber` (không phải `plate`).
                let list = rows_of(&value)
                    .iter()
                    .map(|row| {
                        let plate = text_of(row, "plateNumber");
                        (text_of(row, "id"), plate)
                    })
                    .collect();
                set_vehicles.set(list);
            }
            if let Ok(value) = api::get(Portal::Logistics, "/drivers").await {
                // `/drivers` trả `name` (không phải `fullName`).
                let list = rows_of(&value)
                    .iter()
                    .map(|row| {
                        let name = text_of(row, "name");
                        (text_of(row, "id"), name)
                    })
                    .collect();
                set_drivers.set(list);
            }
        });
    };
    load_options();

    let submit = Callback::new(move |_: ()| {
        if busy.get_untracked() {
            return;
        }
        set_busy.set(true);
        set_error.set(None);

        let vehicle = vehicle.get_untracked();
        let driver = driver.get_untracked();
        let weight = weight.get_untracked().trim().replace(',', ".");
        spawn_local(async move {
            let mut body = json!({});
            if !vehicle.trim().is_empty() {
                body["vehicleId"] = Value::String(vehicle.trim().to_string());
            }
            if !driver.trim().is_empty() {
                body["driverId"] = Value::String(driver.trim().to_string());
            }
            if !weight.is_empty() {
                match weight.parse::<f64>() {
                    Ok(value) if value >= 0.0 => body["totalWeightKg"] = json!(value),
                    _ => {
                        set_error.set(Some("Tải trọng phải là số không âm.".to_string()));
                        set_busy.set(false);
                        return;
                    }
                }
            }
            match api::post(Portal::Logistics, "/trips", &body).await {
                Ok(value) => {
                    let code = text_of(&value, "tripCode");
                    set_weight.set(String::new());
                    on_created.run(if code.is_empty() {
                        "Đã tạo chuyến.".to_string()
                    } else {
                        format!("Đã tạo chuyến {code}.")
                    });
                }
                Err(err) => set_error.set(Some(err.message())),
            }
            set_busy.set(false);
        });
    });

    let vehicle_placeholder = ("".to_string(), "Chưa gán xe".to_string());
    let driver_placeholder = ("".to_string(), "Chưa gán tài xế".to_string());
    let mut vehicle_options = vec![vehicle_placeholder];
    vehicle_options.extend(vehicles.get_untracked());
    let mut driver_options = vec![driver_placeholder];
    driver_options.extend(drivers.get_untracked());

    view! {
        <Panel title="Tạo chuyến" label="LÀM">
            <div class="sl-stagger space-y-4">
                <div class="grid gap-4 sm:grid-cols-3">
                    <Select
                        id="trip-vehicle"
                        label="Xe"
                        value=vehicle.get()
                        options=vehicle_options
                        disabled=busy.get_untracked()
                        on_change=Callback::new(move |value| set_vehicle.set(value))
                    />
                    <Select
                        id="trip-driver"
                        label="Tài xế"
                        value=driver.get()
                        options=driver_options
                        disabled=busy.get_untracked()
                        on_change=Callback::new(move |value| set_driver.set(value))
                    />
                    <Input
                        id="trip-weight"
                        label="Tải trọng (kg)"
                        value=weight.get()
                        placeholder="0"
                        disabled=busy.get_untracked()
                        on_input=Callback::new(move |value| set_weight.set(value))
                    />
                </div>
                {move || error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}
                <Button
                    variant=ButtonVariant::Primary
                    disabled=busy.get_untracked()
                    on_click=submit
                >
                    "Tạo chuyến"
                </Button>
            </div>
        </Panel>
    }
}

#[component]
pub fn Dispatch() -> impl IntoView {
    let (board, set_board) = signal(None::<Board>);
    let (error, set_error) = signal(None::<String>);
    let (loading, set_loading) = signal(true);
    let (reload, set_reload) = signal(0_u32);
    let (selected, set_selected) = signal(Vec::<String>::new());
    let (trip_target, set_trip_target) = signal(String::new());
    let (assign_error, set_assign_error) = signal(None::<String>);
    let (busy, set_busy) = signal(false);
    let (trip_notice, set_trip_notice) = signal(None::<String>);
    // Chỉ vai trò có `trips:dispatch` mới thấy form tạo chuyến; thiếu quyền mà
    // vẫn hiện nút thì bấm vào nhận 403 — nút phải khớp quyền thật.
    let can_dispatch_trip =
        auth::current(Portal::Logistics).is_some_and(|session| session.allows("trips:dispatch"));

    Effect::new(move |_| {
        let _ = reload.get();
        set_loading.set(true);
        spawn_local(async move {
            match load().await {
                Ok(value) => {
                    set_board.set(Some(value));
                    set_error.set(None);
                }
                Err(message) => {
                    set_error.set(Some(message));
                    set_board.set(None);
                }
            }
            set_loading.set(false);
        });
    });

    let bump = Callback::new(move |_: ()| {
        set_selected.set(Vec::new());
        set_reload.update(|value| *value += 1);
    });

    let assign = Callback::new(move |_: ()| {
        if busy.get_untracked() {
            return;
        }
        let orders = selected.get_untracked();
        let trip = trip_target.get_untracked();
        if orders.is_empty() {
            set_assign_error.set(Some("Chọn ít nhất một đơn.".to_string()));
            return;
        }
        if trip.trim().is_empty() {
            set_assign_error.set(Some("Chọn chuyến đích.".to_string()));
            return;
        }
        set_busy.set(true);
        set_assign_error.set(None);
        spawn_local(async move {
            let body = json!({ "tripId": trip.trim(), "orderIds": orders });
            match api::post(Portal::Logistics, "/orders/assign-trip", &body).await {
                Ok(_) => bump.run(()),
                Err(err) => set_assign_error.set(Some(err.message())),
            }
            set_busy.set(false);
        });
    });

    view! {
        <PageBar
            eyebrow="ĐIỀU PHỐI · HÔM NAY"
            title="Bảng điều phối"
            description="Đơn chưa gán, chuyến đang mở và hành động trên từng chuyến."
        />

        {move || {
            if loading.get() {
                return view! { <LoadingRows columns=4 rows=4 /> }.into_any();
            }
            if let Some(message) = error.get() {
                let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));
                return view! { <ErrorState message=message on_retry=retry /> }.into_any();
            }
            let Some(value) = board.get() else {
                return view! {
                    <PartialBanner tone=StatusTone::Info>
                        "Chưa tải được bảng điều phối."
                    </PartialBanner>
                }
                .into_any();
            };

            let trip_options: Vec<(String, String)> = value
                .trips
                .iter()
                .map(|trip| {
                    let code = text_of(trip, "tripCode");
                    (text_of(trip, "id"), format!("{code} · {}", status_label(&text_of(trip, "status"))))
                })
                .collect();

            view! {
                {can_dispatch_trip.then(|| view! {
                    <div class="mb-4">
                        {move || trip_notice.get().map(|message| view! {
                            <div class="mb-3">
                                <PartialBanner tone=StatusTone::Success>{message}</PartialBanner>
                            </div>
                        })}
                        <CreateTrip on_created=Callback::new(move |message: String| {
                            set_trip_notice.set(Some(message));
                            bump.run(());
                        }) />
                    </div>
                })}
                <div class="sl-stagger grid gap-4 lg:grid-cols-2">
                    <Panel title="Đơn chưa gán" label="CHỜ ĐIỀU PHỐI">
                        {if value.unassigned.is_empty() {
                            view! {
                                <p class="py-3 text-[12px] text-ink-soft">
                                    "Không còn đơn chờ gán. Mọi đơn đã vào chuyến."
                                </p>
                            }.into_any()
                        } else {
                            view! {
                                <ul class="divide-y divide-line border-y border-line">
                                    {value.unassigned.iter().map(|order| {
                                        let id = text_of(order, "id");
                                        let checked = selected.get().contains(&id);
                                        let toggle = {
                                            let id = id.clone();
                                            Callback::new(move |checked: bool| {
                                                set_selected.update(|list| {
                                                    if checked {
                                                        if !list.contains(&id) {
                                                            list.push(id.clone());
                                                        }
                                                    } else {
                                                        list.retain(|item| item != &id);
                                                    }
                                                });
                                            })
                                        };
                                        view! {
                                            <li class="flex items-center gap-3 py-2">
                                                <input
                                                    type="checkbox"
                                                    class="h-4 w-4 rounded-[4px] border border-line-strong accent-accent"
                                                    prop:checked=checked
                                                    on:change=move |event| {
                                                        let checked = event_target_checked(&event);
                                                        toggle.run(checked);
                                                    }
                                                />
                                                <span class="font-mono text-[11px] text-ink">
                                                    {text_of(order, "trackingCode")}
                                                </span>
                                                <span class="truncate text-[12px] text-ink-soft">
                                                    {text_of(order, "recipientName")}
                                                </span>
                                                <span class="ml-auto tabular-nums text-[12px] text-ink">
                                                    {format_currency(number_of(order, "codAmount"))}
                                                </span>
                                            </li>
                                        }
                                    }).collect_view()}
                                </ul>
                            }.into_any()
                        }}

                        <div class="mt-3 space-y-2">
                            <label class="block text-[10px] uppercase tracking-[0.14em] text-ink-faint">
                                "Chuyến đích"
                            </label>
                            <div class="flex flex-wrap gap-2">
                                {trip_options.into_iter().map(|(id, label)| {
                                    let is_current = trip_target.get() == id;
                                    let target = id.clone();
                                    view! {
                                        <button
                                            type="button"
                                            class=if is_current {
                                                "h-8 rounded-[8px] border border-ink bg-ink px-2.5 font-mono text-[11px] text-surface"
                                            } else {
                                                "h-8 rounded-[8px] border border-line px-2.5 font-mono text-[11px] text-ink-soft transition-colors hover:bg-surface-alt"
                                            }
                                            on:click=move |_| set_trip_target.set(target.clone())
                                        >
                                            {label}
                                        </button>
                                    }
                                }).collect_view()}
                            </div>

                            {move || assign_error.get().map(|message| view! {
                                <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                            })}

                            // `POST /orders/assign-trip` đòi `trips:dispatch`
                            // (`orders.rs:922`). Thiếu quyền thì chỉ xem hàng chờ.
                            {can_dispatch_trip.then(|| view! {
                                <Button
                                    variant=ButtonVariant::Primary
                                    disabled=busy.get_untracked()
                                    on_click=assign
                                >
                                    "Gán vào chuyến"
                                </Button>
                            })}
                        </div>
                    </Panel>

                    <Panel title="Chuyến" label="ĐANG MỞ">
                        {if value.trips.is_empty() {
                            view! {
                                <p class="py-3 text-[12px] text-ink-soft">
                                    "Chưa có chuyến nào. Tạo chuyến trước khi gán đơn."
                                </p>
                            }.into_any()
                        } else {
                            view! {
                                <ul class="divide-y divide-line border-y border-line">
                                    {value.trips.into_iter().map(|trip| {
                                        let status = text_of(&trip, "status");
                                        view! {
                                            <li class="space-y-1.5 py-2.5">
                                                <div class="flex items-center justify-between gap-3">
                                                    <span class="flex items-center gap-2">
                                                        <StatusDot tone=trip_status_tone(&status) />
                                                        <span class="font-mono text-[12px] text-ink">
                                                            {text_of(&trip, "tripCode")}
                                                        </span>
                                                    </span>
                                                    <span class="text-[11px] text-ink-faint">
                                                        {format_datetime(&text_of(&trip, "createdAt"))}
                                                    </span>
                                                </div>
                                                <div class="flex items-center justify-between gap-3">
                                                    <span class="text-[11px] text-ink-soft">
                                                        {{
                                                            let driver = trip
                                                                .get("driver")
                                                                .and_then(|d| d.get("user"))
                                                                .and_then(|u| u.get("fullName"))
                                                                .and_then(Value::as_str)
                                                                .unwrap_or_default()
                                                                .to_string();
                                                            let plate = trip
                                                                .get("vehicle")
                                                                .and_then(|v| v.get("plateNumber"))
                                                                .and_then(Value::as_str)
                                                                .unwrap_or_default()
                                                                .to_string();
                                                            let parts: Vec<String> = [status_label(&status), driver, plate]
                                                                .into_iter()
                                                                .filter(|part| !part.is_empty())
                                                                .collect();
                                                            parts.join(" · ")
                                                        }}
                                                    </span>
                                                    <TripActions trip=trip.clone() on_done=bump />
                                                </div>
                                            </li>
                                        }
                                    }).collect_view()}
                                </ul>
                            }.into_any()
                        }}
                    </Panel>
                </div>
            }
            .into_any()
        }}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_uses_trips_endpoint() {
        assert_eq!(
            trip_action_path("trip-1", "cancel"),
            "/trips/trip-1/cancel".to_string()
        );
        assert_eq!(
            trip_action_path("trip-1", "dispatch"),
            format!("/logistics/trips/trip-1/{}", "dispatch")
        );
        assert_eq!(
            trip_action_path("trip-1", "start"),
            "/logistics/trips/trip-1/start".to_string()
        );
        assert_eq!(
            trip_action_path("trip-1", "complete"),
            "/logistics/trips/trip-1/complete".to_string()
        );
    }
}
