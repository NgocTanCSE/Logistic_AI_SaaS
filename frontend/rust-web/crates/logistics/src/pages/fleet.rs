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

//! CRUD đội xe: tài xế và xe.
//!
//! Trang `/vehicles` (`Vehicles`) gồm:
//! - Panel "Hiệu suất sử dụng đội xe" đọc `GET /vehicles/fleet`
//!   (`vehicles:read`) — `{ totalVehicles, activeVehicles, utilization }`,
//!   `utilization` = số chuyến đang chạy / tổng xe (thập phân 0..1, không
//!   làm tròn), hiển thị thành % an toàn. Đủ 4 trạng thái; thiếu quyền hoặc
//!   lỗi thì báo đúng lý do, không giả số 0.
//! - Ba-đờm thao tác nhanh "Ghi nhiên liệu" / "Ghi bảo trì" (mở Drawer chọn xe,
//!   gác `vehicles:manage` — quyền thật của `POST /vehicles/fuel` và
//!   `POST /vehicles/maintenance` trong `tenant_fleet.rs`) và liên kết tới
//!   từng xe (`/vehicles/{id}/fuel`, `/vehicles/{id}/maintenance`).
//! - Bảng `ResourcePage` đọc `GET /vehicles?limit=200` kèm CRUD (`vehicles:manage`).

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use shared::api::{self, ApiError};
use shared::auth::{self, Portal};
use shared::format::{format_number, format_percent};
use shell::{Cell, ColumnDef, CrudConfig, FormField, ResourcePage};
use ui::{
    Button, ButtonSize, ButtonVariant, Drawer, ErrorState, Input, LoadingRows, Panel,
    PartialBanner, Select, StatusTone, Textarea,
};

use crate::pages::util::{load_vehicle_options, text_of};

const DRIVER_FIELDS: &[FormField] = &[
    FormField::text("Mã người dùng", "userId", false, "user-4"),
    FormField::select(
        "Hạng bằng",
        "licenseClass",
        true,
        &[("B2", "B2"), ("C", "C"), ("D", "D"), ("E", "E")],
    ),
    FormField::date("Hết hạn bằng lái", "licenseExpiry"),
    FormField::select(
        "Trạng thái",
        "status",
        false,
        &[
            ("AVAILABLE", "Sẵn sàng"),
            ("ON_TRIP", "Đang chuyến"),
            ("OFF_DUTY", "Nghỉ ca"),
            ("SUSPENDED", "Đình chỉ"),
            ("OFFLINE", "Ngoại tuyến"),
        ],
    ),
];

const VEHICLE_FIELDS: &[FormField] = &[
    FormField::text("Biển số", "plateNumber", true, "51C-123.45"),
    FormField::select(
        "Loại xe",
        "type",
        true,
        &[
            ("VAN_1T", "Van 1 tấn"),
            ("TRUCK_2T", "Tải 2 tấn"),
            ("TRUCK_5T", "Tải 5 tấn"),
            ("TRUCK_8T", "Tải 8 tấn"),
        ],
    ),
    FormField::number("Tải trọng (kg)", "capacityKg", true),
    FormField::number("Thể tích (m³)", "capacityCbm", true),
    FormField::select(
        "Trạng thái",
        "status",
        false,
        &[
            ("AVAILABLE", "Sẵn sàng"),
            ("IN_USE", "Đang dùng"),
            ("MAINTENANCE", "Bảo trì"),
        ],
    ),
];

/// Quyền đọc số liệu hiệu suất đội xe: handler `fleet_utilization` đòi
/// `vehicles:read` (`tenant_fleet.rs:446`).
fn can_read_fleet() -> bool {
    auth::current(Portal::Logistics).is_some_and(|session| session.allows("vehicles:read"))
}

/// Quyền ghi nhiên liệu/bảo trì: `log_fuel`/`log_maintenance` đòi
/// `vehicles:manage` và app `tms` (`tenant_fleet.rs:968-969, 1033-1034`).
fn can_manage_vehicle() -> bool {
    auth::current(Portal::Logistics).is_some_and(|session| {
        session.allows("vehicles:manage") && (session.apps.is_empty() || session.can_enter("tms"))
    })
}

fn error_message(err: ApiError) -> String {
    if matches!(err, ApiError::Forbidden) {
        "Tài khoản không có quyền xem số liệu đội xe (cần vehicles:read).".to_string()
    } else {
        err.message()
    }
}

/// `utilization` từ backend là tỉ lệ thập phân 0..1 **không làm tròn**
/// (`activeTrips / totalVehicles`). Đổi an toàn sang phần trăm: thiếu, không
/// phải số hoặc âm → `None` để UI hiện "—" thay vì số giả.
fn utilization_percent(value: Option<f64>) -> Option<f64> {
    let ratio = value?;
    if !ratio.is_finite() || ratio < 0.0 {
        return None;
    }
    Some(ratio * 100.0)
}

fn count_of(value: &Value, key: &str) -> Option<f64> {
    value
        .get(key)
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
}

/// Thân envelope `{ data: {...} }`; nếu backend trả object trần thì dùng thẳng.
fn fleet_body(value: &Value) -> Option<&Value> {
    value
        .get("data")
        .filter(|inner| inner.is_object())
        .or(Some(value))
}

fn parse_optional_number(raw: &str, label: &str) -> Result<Option<f64>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let cleaned = trimmed.replace(' ', "");
    let normalized = match (cleaned.rfind('.'), cleaned.rfind(',')) {
        (Some(dot), Some(comma)) => {
            if dot > comma {
                // `1,234.5`: dấu chấm cuối là dấu thập phân, phẩy là phân cách nghìn.
                cleaned.replace(',', "")
            } else {
                // `1.234,5`: phẩy cuối là dấu thập phân, chấm là phân cách nghìn.
                cleaned.replace('.', "").replace(',', ".")
            }
        }
        (Some(dot), None) => {
            let after = &cleaned[dot + 1..];
            if after.len() == 3 && after.bytes().all(|b| b.is_ascii_digit()) && dot > 0 {
                // `1.500.000` / `1500000`… nhóm nghìn dạng chấm (đủ 3 chữ số).
                if cleaned.matches('.').count() >= 1
                    && cleaned
                        .split('.')
                        .skip(1)
                        .all(|group| group.len() == 3 && group.bytes().all(|b| b.is_ascii_digit()))
                {
                    cleaned.replace('.', "")
                } else {
                    cleaned
                }
            } else {
                cleaned
            }
        }
        (None, Some(_)) => cleaned.replace(',', "."),
        (None, None) => cleaned,
    };
    let value = normalized
        .parse::<f64>()
        .map_err(|_| format!("{label} phải là số."))?;
    if !value.is_finite() {
        return Err(format!("{label} phải là số."));
    }
    if value < 0.0 {
        return Err(format!("{label} không được âm."));
    }
    Ok(Some(value))
}

// ---------------------------------------------------------------------------
// Panel hiệu suất sử dụng đội xe: GET /vehicles/fleet
// ---------------------------------------------------------------------------

#[component]
fn FleetUtilization() -> impl IntoView {
    let (payload, set_payload) = signal(None::<Value>);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);

    let may_read = can_read_fleet();

    Effect::new(move |_| {
        let _ = reload.get();
        if !may_read {
            set_loading.set(false);
            return;
        }
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Logistics, "/vehicles/fleet").await {
                Ok(value) => {
                    set_payload.set(Some(value));
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(error_message(err)));
                    set_payload.set(None);
                    set_loading.set(false);
                }
            }
        });
    });

    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));

    view! {
        <Panel
            index="00"
            label="HIỆU SUẤT"
            title="Hiệu suất sử dụng đội xe"
            action=view! {
                <Button
                    size=ButtonSize::Sm
                    variant=ButtonVariant::Ghost
                    on_click=retry
                >
                    "Làm mới"
                </Button>
            }.into_any()
        >
            {move || {
                if !may_read {
                    return view! {
                        <PartialBanner tone=StatusTone::Warning>
                            "Tài khoản không có quyền xem hiệu suất đội xe (cần quyền vehicles:read)."
                        </PartialBanner>
                    }.into_any();
                }
                if loading.get() {
                    return view! { <LoadingRows columns=3 rows=1 /> }.into_any();
                }
                if let Some(message) = error.get() {
                    return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                }
                let Some(raw) = payload.get() else {
                    return view! {
                        <PartialBanner tone=StatusTone::Info>
                            "Chưa có số liệu hiệu suất đội xe."
                        </PartialBanner>
                    }.into_any();
                };
                let Some(body) = fleet_body(&raw) else {
                    return view! {
                        <EmptyStateFleet />
                    }.into_any();
                };
                let total = count_of(body, "totalVehicles").unwrap_or(0.0);
                let active = count_of(body, "activeVehicles").unwrap_or(0.0);
                if total <= 0.0 {
                    return view! {
                        <p class="py-3 text-[12px] text-ink-soft">
                            "Chưa có xe nào trong đội để tính hiệu suất. Thêm xe ở bảng bên dưới."
                        </p>
                    }.into_any();
                }
                let ratio = count_of(body, "utilization");
                let percent = utilization_percent(ratio);
                let percent_label = percent
                    .map(format_percent)
                    .unwrap_or_else(|| "—".to_string());
                view! {
                    <div class="flex flex-wrap items-baseline gap-3">
                        <span class="text-[32px] font-semibold leading-none tabular-nums text-ink">
                            {percent_label}
                        </span>
                        <span class="text-[12px] text-ink-soft">
                            {format!(
                                "{} / {} xe hoạt động · tỉ lệ chuyến đang chạy trên tổng xe",
                                format_number(active),
                                format_number(total),
                            )}
                        </span>
                    </div>
                }.into_any()
            }}
        </Panel>
    }
}

#[component]
fn EmptyStateFleet() -> impl IntoView {
    view! {
        <p class="py-3 text-[12px] text-ink-soft">
            "Chưa có số liệu hiệu suất đội xe."
        </p>
    }
}

// ---------------------------------------------------------------------------
// Drawer ghi nhanh nhiên liệu / bảo trì từ trang danh sách xe
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QuickLog {
    Fuel,
    Maintenance,
}

impl QuickLog {
    fn endpoint(self) -> &'static str {
        match self {
            Self::Fuel => "/vehicles/fuel",
            Self::Maintenance => "/vehicles/maintenance",
        }
    }

    fn path_suffix(self) -> &'static str {
        match self {
            Self::Fuel => "fuel",
            Self::Maintenance => "maintenance",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Fuel => "Ghi nhiên liệu",
            Self::Maintenance => "Ghi bảo trì",
        }
    }

    fn submit_label(self) -> &'static str {
        match self {
            Self::Fuel => "Ghi nhiên liệu",
            Self::Maintenance => "Ghi bảo trì",
        }
    }
}

#[component]
fn QuickLogDrawer(
    kind: QuickLog,
    open: Signal<bool>,
    on_close: Callback<()>,
    on_done: Callback<String>,
) -> impl IntoView {
    let (vehicles, set_vehicles) = signal(vec![("".to_string(), "Chọn xe".to_string())]);
    let (vehicles_error, set_vehicles_error) = signal(false);
    let (vehicle_id, set_vehicle_id) = signal(String::new());
    let (driver_id, set_driver_id) = signal(String::new());
    let (cost, set_cost) = signal(String::new());
    let (liters, set_liters) = signal(String::new());
    let (km, set_km) = signal(String::new());
    let (station, set_station) = signal(String::new());
    let (maintenance_type, set_maintenance_type) = signal(String::new());
    let (provider, set_provider) = signal(String::new());
    let (note, set_note) = signal(String::new());
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    // Nạp lại danh sách xe mỗi lần mở để không dùng dữ liệu cũ sau khi thêm xe.
    Effect::new(move |_| {
        if !open.get() {
            return;
        }
        set_vehicle_id.set(String::new());
        set_driver_id.set(String::new());
        set_cost.set(String::new());
        set_liters.set(String::new());
        set_km.set(String::new());
        set_station.set(String::new());
        set_maintenance_type.set(String::new());
        set_provider.set(String::new());
        set_note.set(String::new());
        set_form_error.set(None);
        set_saving.set(false);
        spawn_local(async move {
            let options = load_vehicle_options(Some("Chọn xe")).await;
            set_vehicles_error.set(options.len() <= 1);
            set_vehicles.set(options);
        });
    });

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let selected = vehicle_id.get_untracked().trim().to_string();
        if selected.is_empty() {
            set_form_error.set(Some("Chọn xe.".to_string()));
            return;
        }
        let mut body = serde_json::Map::new();
        body.insert("vehicleId".to_string(), Value::String(selected));
        let driver_value = driver_id.get_untracked().trim().to_string();
        if !driver_value.is_empty() {
            body.insert("driverId".to_string(), Value::String(driver_value));
        }
        let cost_value = match parse_optional_number(&cost.get_untracked(), "Chi phí") {
            Ok(value) => value,
            Err(message) => {
                set_form_error.set(Some(message));
                return;
            }
        };
        if let Some(value) = cost_value {
            body.insert("cost".to_string(), json!(value));
        }
        let note_value = note.get_untracked().trim().to_string();
        match kind {
            QuickLog::Fuel => {
                let liters_value = match parse_optional_number(&liters.get_untracked(), "Số lít")
                {
                    Ok(value) => value,
                    Err(message) => {
                        set_form_error.set(Some(message));
                        return;
                    }
                };
                if let Some(value) = liters_value {
                    body.insert("liters".to_string(), json!(value));
                }
                let km_value = match parse_optional_number(&km.get_untracked(), "Số km") {
                    Ok(value) => value,
                    Err(message) => {
                        set_form_error.set(Some(message));
                        return;
                    }
                };
                if let Some(value) = km_value {
                    body.insert("km".to_string(), json!(value));
                }
                let station_value = station.get_untracked().trim().to_string();
                if !station_value.is_empty() {
                    body.insert("station".to_string(), Value::String(station_value));
                }
            }
            QuickLog::Maintenance => {
                let type_value = maintenance_type.get_untracked().trim().to_string();
                if !type_value.is_empty() {
                    body.insert("type".to_string(), Value::String(type_value));
                }
                let provider_value = provider.get_untracked().trim().to_string();
                if !provider_value.is_empty() {
                    body.insert("provider".to_string(), Value::String(provider_value));
                }
            }
        }
        if !note_value.is_empty() {
            body.insert("note".to_string(), Value::String(note_value.clone()));
        }
        let has_amount = cost_value.is_some_and(|value| value > 0.0);
        let has_detail = match kind {
            QuickLog::Fuel => {
                !liters.get_untracked().trim().is_empty()
                    || !km.get_untracked().trim().is_empty()
                    || !station.get_untracked().trim().is_empty()
                    || !note_value.is_empty()
            }
            QuickLog::Maintenance => {
                !maintenance_type.get_untracked().trim().is_empty()
                    || !provider.get_untracked().trim().is_empty()
                    || !note_value.is_empty()
            }
        };
        if !has_amount && !has_detail {
            set_form_error.set(Some(
                "Nhập số tiền hoặc ít nhất một thông tin chi tiết của phiếu.".to_string(),
            ));
            return;
        }
        let endpoint = kind.endpoint();
        let payload = Value::Object(body);
        set_saving.set(true);
        set_form_error.set(None);
        spawn_local(async move {
            match api::post(Portal::Logistics, endpoint, &payload).await {
                Ok(_) => {
                    set_saving.set(false);
                    on_done.run(format!("Đã ghi phiếu {}.", kind.title().to_lowercase()));
                }
                Err(err) => {
                    set_saving.set(false);
                    set_form_error.set(Some(err.message()));
                }
            }
        });
    });

    view! {
        <Drawer open=open title=kind.title() on_close=on_close>
            <form class="flex flex-col gap-3" on:submit=move |event| {
                event.prevent_default();
                submit.run(());
            }>
                <Select
                    id=format!("quick-log-vehicle-{}", kind.path_suffix())
                    label="Xe"
                    value=vehicle_id.get()
                    options=vehicles.get()
                    disabled=saving.get()
                    on_change=Callback::new(move |value| {
                        set_vehicle_id.set(value);
                        set_form_error.set(None);
                    })
                />
                {move || vehicles_error.get().then(|| view! {
                    <p class="text-[11px] text-ink-faint">
                        "Không tải được danh sách xe — thêm xe hoặc thử lại sau."
                    </p>
                })}
                <Input
                    id=format!("quick-log-driver-{}", kind.path_suffix())
                    label="Mã tài xế (tuỳ chọn — để trống sẽ lấy theo chuyến đang chạy)"
                    value=driver_id.get()
                    placeholder="Mã tài xế"
                    disabled=saving.get()
                    on_input=Callback::new(move |value| set_driver_id.set(value))
                />
                <Input
                    id=format!("quick-log-cost-{}", kind.path_suffix())
                    label="Chi phí (₫, tuỳ chọn)"
                    value=cost.get()
                    placeholder="0"
                    disabled=saving.get()
                    on_input=Callback::new(move |value| {
                        set_cost.set(value);
                        set_form_error.set(None);
                    })
                />
                {match kind {
                    QuickLog::Fuel => view! {
                        <>
                            <div class="grid gap-3 sm:grid-cols-2">
                                <Input
                                    id="quick-log-liters"
                                    label="Số lít (tuỳ chọn)"
                                    value=liters.get()
                                    placeholder="0"
                                    disabled=saving.get()
                                    on_input=Callback::new(move |value| set_liters.set(value))
                                />
                                <Input
                                    id="quick-log-km"
                                    label="Số km (tuỳ chọn)"
                                    value=km.get()
                                    placeholder="0"
                                    disabled=saving.get()
                                    on_input=Callback::new(move |value| set_km.set(value))
                                />
                            </div>
                            <Input
                                id="quick-log-station"
                                label="Trạm nhiên liệu (tuỳ chọn)"
                                value=station.get()
                                placeholder="Tên trạm"
                                disabled=saving.get()
                                on_input=Callback::new(move |value| set_station.set(value))
                            />
                        </>
                    }.into_any(),
                    QuickLog::Maintenance => view! {
                        <>
                            <Input
                                id="quick-log-type"
                                label="Loại bảo trì (tuỳ chọn)"
                                value=maintenance_type.get()
                                placeholder="Thay dầu, kiểm tra phanh…"
                                disabled=saving.get()
                                on_input=Callback::new(move |value| set_maintenance_type.set(value))
                            />
                            <Input
                                id="quick-log-provider"
                                label="Nhà cung cấp / xưởng (tuỳ chọn)"
                                value=provider.get()
                                placeholder="Tên xưởng dịch vụ"
                                disabled=saving.get()
                                on_input=Callback::new(move |value| set_provider.set(value))
                            />
                        </>
                    }.into_any(),
                }}
                <Textarea
                    id=format!("quick-log-note-{}", kind.path_suffix())
                    label="Ghi chú (tuỳ chọn)"
                    value=note.get()
                    disabled=saving.get()
                    on_input=Callback::new(move |value| set_note.set(value))
                />
                {move || form_error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}
                <div class="mt-2 flex items-center justify-end gap-2">
                    <Button variant=ButtonVariant::Secondary on_click=on_close>
                        "Huỷ"
                    </Button>
                    <Button variant=ButtonVariant::Primary button_type="submit" disabled=saving.get()>
                        {move || if saving.get() { "Đang ghi…".to_string() } else { kind.submit_label().to_string() }}
                    </Button>
                </div>
            </form>
        </Drawer>
    }
}

// ---------------------------------------------------------------------------
// Trang /vehicles
// ---------------------------------------------------------------------------

#[component]
pub fn Vehicles() -> impl IntoView {
    let (reload_token, set_reload_token) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (fuel_open, set_fuel_open) = signal(false);
    let (maintenance_open, set_maintenance_open) = signal(false);
    let may_manage = can_manage_vehicle();

    let extra = view! {
        <div class="space-y-4">
            <FleetUtilization />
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
            {may_manage.then(|| view! {
                <Panel index="00" label="GHI CHI PHÍ" title="Ghi nhiên liệu và bảo trì">
                    <div class="flex flex-wrap items-center gap-2">
                        <Button
                            variant=ButtonVariant::Secondary
                            size=ButtonSize::Sm
                            on_click=Callback::new(move |_: ()| {
                                set_notice.set(None);
                                set_fuel_open.set(true);
                            })
                        >
                            "Ghi nhiên liệu"
                        </Button>
                        <Button
                            variant=ButtonVariant::Secondary
                            size=ButtonSize::Sm
                            on_click=Callback::new(move |_: ()| {
                                set_notice.set(None);
                                set_maintenance_open.set(true);
                            })
                        >
                            "Ghi bảo trì"
                        </Button>
                        <span class="text-[11px] text-ink-faint">
                            "Phiếu vào hàng chờ duyệt ở app Kế toán. Chọn xe trong hộp thoại để ghi; với xe có sẵn, trang theo xe là "
                            <span class="font-mono">/vehicles/&#123;id&#125;/fuel</span>
                            " và "
                            <span class="font-mono">/vehicles/&#123;id&#125;/maintenance</span>
                            "."
                        </span>
                    </div>
                </Panel>
            })}
        </div>
    }
    .into_any();

    view! {
        <ResourcePage
            reload_token=Signal::derive(move || reload_token.get())
            extra=extra
            eyebrow="VẬN TẢI · ĐỘI XE"
            title="Xe"
            description="Danh sách xe và trạng thái sử dụng."
            endpoint="/vehicles?limit=200"
            portal=Portal::Logistics
            columns=vec![
                ColumnDef::new("Biển số", Cell::Mono("plateNumber")),
                ColumnDef::new("Loại", Cell::Text("type")),
                ColumnDef::new("Tải trọng (kg)", Cell::Number("capacityKg")).compact(),
                ColumnDef::new("Thể tích (m³)", Cell::Number("capacityCbm")).compact(),
                ColumnDef::new("Trạng thái", Cell::Text("status")),
                ColumnDef::new("Tạo lúc", Cell::DateTime("createdAt")).least(),
            ]
            status_key="status"
            status_options=vec![
                "AVAILABLE".to_string(),
                "IN_USE".to_string(),
                "MAINTENANCE".to_string(),
            ]
            empty_title="Chưa có xe"
            empty_description="Thêm xe để điều phối chuyến."
            crud=CrudConfig::new(VEHICLE_FIELDS).with_write_permission("vehicles:manage")
        />

        <QuickLogDrawer
            kind=QuickLog::Fuel
            open=Signal::derive(move || fuel_open.get())
            on_close=Callback::new(move |_: ()| set_fuel_open.set(false))
            on_done=Callback::new(move |message: String| {
                set_fuel_open.set(false);
                set_notice.set(Some(message));
                set_reload_token.update(|value| *value += 1);
            })
        />
        <QuickLogDrawer
            kind=QuickLog::Maintenance
            open=Signal::derive(move || maintenance_open.get())
            on_close=Callback::new(move |_: ()| set_maintenance_open.set(false))
            on_done=Callback::new(move |message: String| {
                set_maintenance_open.set(false);
                set_notice.set(Some(message));
                set_reload_token.update(|value| *value += 1);
            })
        />
    }
}

/// Dòng xe theo id dùng trong chọn xe của Drawer: `(id, "Biển số · Trạng thái")`.
#[allow(dead_code)]
fn vehicle_option_label(row: &Value) -> (String, String) {
    let id = text_of(row, "id");
    let plate = text_of(row, "plateNumber");
    let status = text_of(row, "status");
    let label = match (plate.is_empty(), status.is_empty()) {
        (false, false) => format!("{plate} · {status}"),
        (false, true) => plate,
        (true, false) => format!("{id} · {status}"),
        (true, true) => id.clone(),
    };
    (id, label)
}

#[component]
pub fn Drivers() -> impl IntoView {
    view! {
        <ResourcePage
            eyebrow="VẬN TẢI · ĐỘI XE"
            title="Tài xế"
            description="Hồ sơ tài xế và trạng thái."
            endpoint="/drivers"
            portal=Portal::Logistics
            columns=vec![
                ColumnDef::new("Tên", Cell::Text("name")),
                ColumnDef::new("SĐT", Cell::Mono("phone")).compact(),
                ColumnDef::new("Bằng lái", Cell::Mono("licenseNumber")).compact(),
                ColumnDef::new("Xe đang gán", Cell::Text("vehicleAssigned")).least(),
                ColumnDef::new("Trạng thái", Cell::Text("status")),
            ]
            status_key="status"
            status_options=vec![
                "AVAILABLE".to_string(),
                "ON_TRIP".to_string(),
                "OFF_DUTY".to_string(),
                "SUSPENDED".to_string(),
                "OFFLINE".to_string(),
            ]
            empty_title="Chưa có tài xế"
            empty_description="Thêm hồ sơ tài xế để điều phối chuyến."
            crud=CrudConfig {
                delete: false,
                ..CrudConfig::new(DRIVER_FIELDS)
            }
            .with_write_permission("drivers:manage")
        />
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utilization_percent_scales_and_guards_bad_values() {
        assert_eq!(utilization_percent(Some(0.5)), Some(50.0));
        assert_eq!(utilization_percent(Some(0.0)), Some(0.0));
        assert_eq!(utilization_percent(Some(1.0)), Some(100.0));
        assert_eq!(utilization_percent(None), None);
        assert_eq!(utilization_percent(Some(-0.1)), None);
        assert_eq!(utilization_percent(Some(f64::NAN)), None);
        assert_eq!(utilization_percent(Some(f64::INFINITY)), None);
    }

    #[test]
    fn fleet_body_unwraps_data_envelope() {
        let envelope =
            json!({ "data": { "totalVehicles": 4, "activeVehicles": 3, "utilization": 0.25 } });
        let body = fleet_body(&envelope).expect("có data");
        assert_eq!(count_of(body, "totalVehicles"), Some(4.0));
        assert_eq!(count_of(body, "activeVehicles"), Some(3.0));
        assert_eq!(count_of(body, "utilization"), Some(0.25));

        let bare = json!({ "totalVehicles": 2, "activeVehicles": 1, "utilization": 0.0 });
        assert_eq!(
            fleet_body(&bare).and_then(|b| count_of(b, "totalVehicles")),
            Some(2.0)
        );
    }

    #[test]
    fn optional_number_parses_quick_log_inputs() {
        assert_eq!(parse_optional_number("", "Chi phí"), Ok(None));
        assert_eq!(
            parse_optional_number("250000", "Chi phí"),
            Ok(Some(250_000.0))
        );
        assert_eq!(parse_optional_number("12,5", "Số lít"), Ok(Some(12.5)));
        assert_eq!(parse_optional_number("12.5", "Số lít"), Ok(Some(12.5)));
        assert!(parse_optional_number("-1", "Chi phí").is_err());
        assert!(parse_optional_number("x", "Chi phí").is_err());
    }

    #[test]
    fn vehicle_option_label_combines_plate_and_status() {
        let row = json!({ "id": "v1", "plateNumber": "51C-123.45", "status": "AVAILABLE" });
        assert_eq!(
            vehicle_option_label(&row),
            ("v1".to_string(), "51C-123.45 · AVAILABLE".to_string())
        );
        let bare = json!({ "id": "v2" });
        assert_eq!(
            vehicle_option_label(&bare),
            ("v2".to_string(), "v2".to_string())
        );
    }
}
