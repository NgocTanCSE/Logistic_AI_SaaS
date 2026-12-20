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

//! Ghi nhiên liệu và bảo trì cho một xe (`/vehicles/:id/fuel`,
//! `/vehicles/:id/maintenance`) — app Điều phối.
//!
//! Backend (`tenant_fleet.rs`):
//! - `GET /vehicles/{id}` (`vehicles:read`) — hồ sơ xe (`plateNumber`,
//!   `type`, `status`) để hiển thị đang ghi cho xe nào.
//! - `POST /vehicles/fuel` (`vehicles:manage`, app `tms`) — body
//!   `ExpenseLogBody`: `vehicleId`, `tripId?`, `driverId?`, `cost?`, `liters?`,
//!   `km?`, `station?`, `note?`; trả phiếu chi `FUEL` vừa tạo (`PENDING`).
//! - `POST /vehicles/maintenance` (`vehicles:manage`, app `tms`) — cùng body,
//!   dùng `cost?`, `type?` (loại bảo trì), `provider?`, `note?`; trả phiếu chi
//!   `MAINTENANCE` vừa tạo.
//!
//! Cả hai handler đều đòi `driverId` hoặc chuyến đang chạy của xe để gán chi
//! phí cho tài xế (`resolve_driver_trip`); form có bộ chọn tài xế và chuyến
//! tuỳ chọn, để trống thì backend tự lấy tài xế của chuyến đang chạy.
//!
//! `Resource::Expense` thuộc app Kế toán, nhưng handler tạo phiếu nằm ở
//! `tenant_fleet.rs` và chỉ đòi `vehicles:manage` + app `tms` — nên màn ghi
//! nằm ở đây, kế toán vẫn duyệt phiếu ở `/payouts`.

use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::{use_location, use_navigate};
use serde_json::{json, Value};

use shared::api::{self, ApiError};
use shared::auth::{self, Portal};
use shared::format::{format_currency, format_datetime};
use ui::{
    Button, ButtonSize, ButtonVariant, DefinitionList, EmptyState, ErrorState, Input, LoadingRows,
    PageBar, Panel, PartialBanner, Select, StatusTone, Textarea,
};

use crate::pages::util::{
    load_driver_options, load_trip_options, load_vehicle_options, or_dash, rows_of, text_of,
    with_selected_option,
};

/// Đường dẫn mà form đang phục vụ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogKind {
    Fuel,
    Maintenance,
}

impl LogKind {
    #[cfg(test)]
    pub fn from_suffix(pathname: &str) -> Option<Self> {
        let trimmed = pathname.trim_end_matches('/');
        if trimmed.ends_with("/fuel") {
            Some(Self::Fuel)
        } else if trimmed.ends_with("/maintenance") {
            Some(Self::Maintenance)
        } else {
            None
        }
    }

    fn endpoint(self) -> &'static str {
        match self {
            Self::Fuel => "/vehicles/fuel",
            Self::Maintenance => "/vehicles/maintenance",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Fuel => "Ghi nhiên liệu",
            Self::Maintenance => "Ghi bảo trì",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Fuel => {
                "Ghi phiếu chi nhiên liệu cho xe. Phiếu vào hàng chờ duyệt ở app Kế toán."
            }
            Self::Maintenance => {
                "Ghi phiếu chi bảo trì cho xe. Phiếu vào hàng chờ duyệt ở app Kế toán."
            }
        }
    }

    fn submit_label(self) -> &'static str {
        match self {
            Self::Fuel => "Ghi nhiên liệu",
            Self::Maintenance => "Ghi bảo trì",
        }
    }
}

/// Segment `:id` trên `/vehicles/:id/fuel` hoặc `/vehicles/:id/maintenance`:
/// id nằm ngay trước segment cuối.
pub(crate) fn vehicle_id_from_path(pathname: &str) -> String {
    let mut segments = pathname
        .trim_end_matches('/')
        .rsplit('/')
        .filter(|segment| !segment.is_empty());
    segments.next();
    segments.next().unwrap_or_default().to_string()
}

/// Quyền thật của handler: `log_fuel`/`log_maintenance` đòi `vehicles:manage`
/// và app `tms` (`tenant_fleet.rs`).
fn can_manage() -> bool {
    auth::current(Portal::Logistics).is_some_and(|session| {
        session.allows("vehicles:manage") && (session.apps.is_empty() || session.can_enter("tms"))
    })
}

fn error_message(err: ApiError) -> String {
    if matches!(err, ApiError::Forbidden) {
        "Tài khoản không có quyền ghi chi phí đội xe (cần vehicles:manage và app Điều phối)."
            .to_string()
    } else {
        err.message()
    }
}

/// Số thập phân không bắt buộc: rỗng → `None`, sai → thông điệp lỗi. Nhận
/// dấu phân cách nghìn/thập phân kiểu Việt (`1.234,5` hoặc `1234.5`).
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

fn type_display(kind: &str, status: &str) -> String {
    let kind_text = if kind.is_empty() {
        "—".to_string()
    } else {
        shared::format::code_label(kind)
    };
    let status_text = if status.is_empty() {
        "—".to_string()
    } else {
        shared::format::code_label(status)
    };
    format!("{kind_text} · {status_text}")
}

#[cfg(test)]
fn vehicle_label(vehicle: &Value) -> String {
    let plate = text_of(vehicle, "plateNumber");
    let kind = text_of(vehicle, "type");
    let status = text_of(vehicle, "status");
    let name = if plate.is_empty() {
        text_of(vehicle, "id")
    } else {
        plate
    };
    match (kind.is_empty(), status.is_empty()) {
        (false, false) => format!("{name} · {kind} · {status}"),
        (false, true) => format!("{name} · {kind}"),
        (true, false) => format!("{name} · {status}"),
        (true, true) => name,
    }
}

/// Hồ sơ xe nhẹ để hiển thị biển số: lấy theo id trong `GET /vehicles?limit=200`;
/// không có thì gọi `GET /vehicles/{id}`; lỗi/không thấy thì `None`.
async fn load_vehicle(id: &str) -> Option<Value> {
    if let Ok(value) = api::get(Portal::Logistics, "/vehicles?limit=200").await {
        if let Some(found) = rows_of(&value)
            .into_iter()
            .find(|row| text_of(row, "id") == id)
        {
            return Some(found);
        }
    }
    api::get(Portal::Logistics, &format!("/vehicles/{id}"))
        .await
        .ok()
}

/// Kết quả một phiếu vừa ghi (shape `insert_expense` của backend).
fn result_items(record: &Value) -> Vec<(String, String)> {
    let amount = record.get("amount").and_then(Value::as_f64).unwrap_or(0.0);
    let category = text_of(record, "category");
    let note = text_of(record, "note");
    let status = text_of(record, "status");
    let created = text_of(record, "createdAt");
    vec![
        ("Mã phiếu".to_string(), short_id(&text_of(record, "id"))),
        (
            "Loại chi phí".to_string(),
            match category.as_str() {
                "FUEL" => "Nhiên liệu".to_string(),
                "MAINTENANCE" => "Bảo trì".to_string(),
                "" => "—".to_string(),
                other => shared::format::code_label(other),
            },
        ),
        ("Số tiền".to_string(), format_currency(amount)),
        (
            "Trạng thái".to_string(),
            match status.as_str() {
                "PENDING" => "Chờ duyệt".to_string(),
                "SUBMITTED" => "Đã trình duyệt".to_string(),
                "APPROVED" => "Đã duyệt".to_string(),
                "REJECTED" => "Từ chối".to_string(),
                "" => "—".to_string(),
                other => shared::format::code_label(other),
            },
        ),
        ("Ghi chú".to_string(), or_dash(note)),
        (
            "Tạo lúc".to_string(),
            if created.is_empty() {
                "—".to_string()
            } else {
                format_datetime(&created)
            },
        ),
    ]
}

fn short_id(id: &str) -> String {
    if id.len() > 8 {
        format!("#{}", &id[..8])
    } else if id.is_empty() {
        "—".to_string()
    } else {
        id.to_string()
    }
}

#[component]
pub fn VehicleLogPage(
    /// `fuel` hoặc `maintenance` — trường này chọn khi trang được dùng chung
    /// cho cả hai route.
    kind: &'static str,
) -> impl IntoView {
    let log_kind = if kind == "maintenance" {
        LogKind::Maintenance
    } else {
        LogKind::Fuel
    };
    let location = use_location();
    let navigate = use_navigate();
    let navigate_vehicle = navigate.clone();
    let navigate_manual = navigate.clone();
    let vehicle_id = move || vehicle_id_from_path(&location.pathname.get());

    let (vehicle, set_vehicle) = signal(None::<Value>);
    let (vehicle_known, set_vehicle_known) = signal(false);
    let (loading, set_loading) = signal(true);
    let (load_error, set_load_error) = signal(None::<String>);
    let (reload_token, set_reload_token) = signal(0_u32);

    let (drivers, set_drivers) =
        signal(vec![("".to_string(), "Theo chuyến đang chạy".to_string())]);
    let (trips, set_trips) = signal(vec![("".to_string(), "Chọn chuyến (tuỳ chọn)".to_string())]);
    let (vehicle_options, set_vehicle_options) =
        signal(vec![("".to_string(), "Chọn xe".to_string())]);
    let (driver_id, set_driver_id) = signal(String::new());
    let (trip_id, set_trip_id) = signal(String::new());

    let (cost, set_cost) = signal(String::new());
    let (liters, set_liters) = signal(String::new());
    let (km, set_km) = signal(String::new());
    let (station, set_station) = signal(String::new());
    let (maintenance_type, set_maintenance_type) = signal(String::new());
    let (provider, set_provider) = signal(String::new());
    let (note, set_note) = signal(String::new());

    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);
    let (result, set_result) = signal(None::<Value>);

    let may_manage = can_manage();

    // Nạp hồ sơ xe + danh sách chọn tài xế/chuyến khi đổi id trên đường dẫn.
    Effect::new(move |_| {
        let _ = reload_token.get();
        let id = vehicle_id();
        set_vehicle.set(None);
        set_vehicle_known.set(false);
        set_load_error.set(None);
        set_result.set(None);
        set_form_error.set(None);
        if id.is_empty() {
            set_loading.set(false);
            set_load_error.set(Some("Thiếu mã xe trên đường dẫn.".to_string()));
            return;
        }
        set_loading.set(true);
        let fetch_id = id.clone();
        spawn_local(async move {
            let loaded = load_vehicle(&fetch_id).await;
            set_vehicle.set(loaded.clone());
            set_vehicle_known.set(loaded.is_some());
            if loaded.is_none() {
                set_load_error.set(Some(format!("Không tìm thấy xe {fetch_id}.")));
            }
            set_loading.set(false);
        });
        spawn_local(async move {
            let driver_opts = load_driver_options(Some("Theo chuyến đang chạy (tự động)")).await;
            set_drivers.set(driver_opts);
            let trip_opts = load_trip_options(Some("Chọn chuyến (tuỳ chọn)")).await;
            set_trips.set(trip_opts);
        });
        spawn_local(async move {
            let options = load_vehicle_options(Some("Chọn xe")).await;
            set_vehicle_options.set(with_selected_option(options, &id));
        });
    });

    let go_back = {
        let navigate = navigate.clone();
        Callback::new(move |_: ()| {
            navigate("/vehicles", Default::default());
        })
    };
    // `use_navigate` trả `impl Fn` không `Copy`; form nằm trong closure render
    // có thể chạy lại nhiều lần nên phải bọc `StoredValue` và clone mỗi lần dùng.
    let nav_vehicle = StoredValue::new(navigate_vehicle);
    let nav_manual = StoredValue::new(navigate_manual);

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let id = vehicle_id();
        if id.is_empty() {
            set_form_error.set(Some("Thiếu mã xe trên đường dẫn.".to_string()));
            return;
        }
        let mut body = serde_json::Map::new();
        body.insert("vehicleId".to_string(), Value::String(id));
        let trip_value = trip_id.get_untracked().trim().to_string();
        if !trip_value.is_empty() {
            body.insert("tripId".to_string(), Value::String(trip_value));
        }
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
        match log_kind {
            LogKind::Fuel => {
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
            LogKind::Maintenance => {
                let kind_value = maintenance_type.get_untracked().trim().to_string();
                if !kind_value.is_empty() {
                    body.insert("type".to_string(), Value::String(kind_value));
                }
                let provider_value = provider.get_untracked().trim().to_string();
                if !provider_value.is_empty() {
                    body.insert("provider".to_string(), Value::String(provider_value));
                }
            }
        }
        let note_value = note.get_untracked().trim().to_string();
        if !note_value.is_empty() {
            body.insert("note".to_string(), Value::String(note_value.clone()));
        }
        let has_amount = cost_value.is_some_and(|value| value > 0.0);
        let has_detail = match log_kind {
            LogKind::Fuel => {
                !liters.get_untracked().trim().is_empty()
                    || !km.get_untracked().trim().is_empty()
                    || !station.get_untracked().trim().is_empty()
                    || !note_value.is_empty()
            }
            LogKind::Maintenance => {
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
        set_saving.set(true);
        set_form_error.set(None);
        set_result.set(None);
        let endpoint = log_kind.endpoint();
        let payload = Value::Object(body);
        spawn_local(async move {
            match api::post(Portal::Logistics, endpoint, &payload).await {
                Ok(value) => {
                    set_result.set(Some(value));
                    set_saving.set(false);
                }
                Err(err) => {
                    set_form_error.set(Some(error_message(err)));
                    set_saving.set(false);
                }
            }
        });
    });

    // Reset các ô chi tiết sau khi đã ghi thành công — giữ xe, tài xế, chuyến
    // để ghi tiếp phiếu khác cùng chuyến.
    let reset_fields = Callback::new(move |_: ()| {
        set_cost.set(String::new());
        set_liters.set(String::new());
        set_km.set(String::new());
        set_station.set(String::new());
        set_maintenance_type.set(String::new());
        set_provider.set(String::new());
        set_note.set(String::new());
        set_form_error.set(None);
    });

    let retry = Callback::new(move |_: ()| set_reload_token.update(|value| *value += 1));

    view! {
        <section class="py-2">
            <PageBar
                eyebrow=match log_kind {
                    LogKind::Fuel => "VẬN TẢI · ĐỘI XE · NHIÊN LIỆU",
                    LogKind::Maintenance => "VẬN TẢI · ĐỘI XE · BẢO TRÌ",
                }
                title=log_kind.title()
                description=log_kind.description()
                actions=view! {
                    <Button variant=ButtonVariant::Secondary on_click=go_back>
                        "Về danh sách xe"
                    </Button>
                }.into_any()
            />

            <div class="mt-4 space-y-4">
                {move || result.get().map(|record| view! {
                    <Panel index="02" label="ĐÃ GHI" title="Phiếu chi vừa tạo">
                        <div class="space-y-3">
                            <PartialBanner tone=StatusTone::Success>
                                "Đã ghi phiếu chi. Phiếu đang chờ duyệt ở app Kế toán (mục Quyết định chi phí)."
                            </PartialBanner>
                            <DefinitionList items=result_items(&record) />
                            <div class="flex flex-wrap items-center gap-2">
                                <Button
                                    size=ButtonSize::Sm
                                    variant=ButtonVariant::Secondary
                                    on_click=reset_fields
                                >
                                    "Ghi phiếu khác"
                                </Button>
                                <a
                                    href=Portal::Logistics.href("/vehicles")
                                    class="inline-flex h-9 items-center rounded-md px-3 text-[12px] font-medium text-accent hover:underline"
                                >
                                    "Xem danh sách xe"
                                </a>
                            </div>
                        </div>
                    </Panel>
                })}

                <Panel index="01" label="THÔNG TIN XE" title="Xe đang ghi">
                    {move || {
                        if loading.get() {
                            return view! { <LoadingRows columns=3 rows=2 /> }.into_any();
                        }
                        if let Some(message) = load_error.get() {
                            return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                        }
                        match vehicle.get() {
                            Some(row) => {
                                let plate = text_of(&row, "plateNumber");
                                let kind = text_of(&row, "type");
                                let status = text_of(&row, "status");
                                let id = text_of(&row, "id");
                                view! {
                                    <div class="space-y-1 text-[12px] text-ink">
                                        <p class="font-medium">{or_dash(plate)}</p>
                                        <p class="text-ink-soft">
                                            {or_dash(type_display(&kind, &status))}
                                        </p>
                                        <p class="font-mono text-[11px] text-ink-faint">{id}</p>
                                    </div>
                                }.into_any()
                            }
                            None => view! {
                                <EmptyState
                                    title="Chưa có thông tin xe"
                                    description="Không đọc được hồ sơ xe; vẫn có thể ghi phiếu nếu mã xe đúng."
                                />
                            }.into_any(),
                        }
                    }}
                </Panel>

                <Panel index="02" label="PHIẾU CHI" title=log_kind.submit_label()>
                    {move || {
                        if !may_manage {
                            return view! {
                                <PartialBanner tone=StatusTone::Warning>
                                    "Tài khoản không có quyền ghi nhiên liệu/bảo trì (cần quyền vehicles:manage và app Điều phối)."
                                </PartialBanner>
                            }.into_any();
                        }
                        view! {
                            <form class="flex max-w-xl flex-col gap-3" on:submit=move |event| {
                                event.prevent_default();
                                submit.run(());
                            }>
                                <Select
                                    id="vehicle-log-vehicle"
                                    label="Xe"
                                    value=vehicle_id()
                                    options=vehicle_options.get()
                                    disabled=saving.get() || loading.get()
                                    on_change=Callback::new(move |value: String| {
                                        if value.is_empty() || value == vehicle_id() {
                                            return;
                                        }
                                        let suffix = match log_kind {
                                            LogKind::Fuel => "fuel",
                                            LogKind::Maintenance => "maintenance",
                                        };
                                        let target = Portal::Logistics.href(&format!("/vehicles/{value}/{suffix}"));
                                        nav_vehicle.with_value(|go| go(&target, Default::default()));
                                    })
                                />
                                {move || (!loading.get() && load_error.get().is_none() && !vehicle_known.get()).then(|| view! {
                                    <Input
                                        id="vehicle-log-vehicle-id"
                                        label="Hoặc nhập mã xe thủ công"
                                        value=vehicle_id()
                                        placeholder="Mã xe"
                                        disabled=saving.get()
                                        on_input=Callback::new(move |value: String| {
                                            let suffix = match log_kind {
                                                LogKind::Fuel => "fuel",
                                                LogKind::Maintenance => "maintenance",
                                            };
                                            let value = value.trim().to_string();
                                            if value.is_empty() {
                                                return;
                                            }
                                            let target = Portal::Logistics.href(&format!("/vehicles/{value}/{suffix}"));
                                            nav_manual.with_value(|go| go(&target, Default::default()));
                                        })
                                    />
                                })}
                                <Select
                                    id="vehicle-log-driver"
                                    label="Tài xế (để trống sẽ lấy theo chuyến đang chạy)"
                                    value=driver_id.get()
                                    options=drivers.get()
                                    disabled=saving.get()
                                    on_change=Callback::new(move |value| {
                                        set_driver_id.set(value);
                                        set_form_error.set(None);
                                    })
                                />
                                <Select
                                    id="vehicle-log-trip"
                                    label="Chuyến (tuỳ chọn)"
                                    value=trip_id.get()
                                    options=trips.get()
                                    disabled=saving.get()
                                    on_change=Callback::new(move |value| set_trip_id.set(value))
                                />
                                <Input
                                    id="vehicle-log-cost"
                                    label="Chi phí (₫, tuỳ chọn)"
                                    value=cost.get()
                                    placeholder="0"
                                    disabled=saving.get()
                                    on_input=Callback::new(move |value| {
                                        set_cost.set(value);
                                        set_form_error.set(None);
                                    })
                                />
                                {match log_kind {
                                    LogKind::Fuel => view! {
                                        <>
                                            <div class="grid gap-3 sm:grid-cols-2">
                                                <Input
                                                    id="vehicle-log-liters"
                                                    label="Số lít (tuỳ chọn)"
                                                    value=liters.get()
                                                    placeholder="0"
                                                    disabled=saving.get()
                                                    on_input=Callback::new(move |value| set_liters.set(value))
                                                />
                                                <Input
                                                    id="vehicle-log-km"
                                                    label="Số km (tuỳ chọn)"
                                                    value=km.get()
                                                    placeholder="0"
                                                    disabled=saving.get()
                                                    on_input=Callback::new(move |value| set_km.set(value))
                                                />
                                            </div>
                                            <Input
                                                id="vehicle-log-station"
                                                label="Trạm nhiên liệu (tuỳ chọn)"
                                                value=station.get()
                                                placeholder="Tên trạm"
                                                disabled=saving.get()
                                                on_input=Callback::new(move |value| set_station.set(value))
                                            />
                                        </>
                                    }.into_any(),
                                    LogKind::Maintenance => view! {
                                        <>
                                            <Input
                                                id="vehicle-log-type"
                                                label="Loại bảo trì (tuỳ chọn)"
                                                value=maintenance_type.get()
                                                placeholder="Thay dầu, kiểm tra phanh…"
                                                disabled=saving.get()
                                                on_input=Callback::new(move |value| set_maintenance_type.set(value))
                                            />
                                            <Input
                                                id="vehicle-log-provider"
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
                                    id="vehicle-log-note"
                                    label="Ghi chú (tuỳ chọn)"
                                    value=note.get()
                                    disabled=saving.get()
                                    on_input=Callback::new(move |value| set_note.set(value))
                                />
                                <p class="text-[11px] text-ink-faint">
                                    "Backend không có ô ngày: phiếu lấy thời điểm ghi. Nếu để trống tài xế, chuyến đang chạy của xe phải có tài xế thì phiếu mới ghi được."
                                </p>
                                {move || form_error.get().map(|message| view! {
                                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                                })}
                                <div class="mt-2 flex items-center justify-end gap-2">
                                    <Button variant=ButtonVariant::Secondary on_click=go_back>
                                        "Về danh sách xe"
                                    </Button>
                                    <Button variant=ButtonVariant::Primary button_type="submit" disabled=saving.get()>
                                        {move || if saving.get() {
                                            "Đang ghi…".to_string()
                                        } else {
                                            log_kind.submit_label().to_string()
                                        }}
                                    </Button>
                                </div>
                            </form>
                        }.into_any()
                    }}
                </Panel>
            </div>

        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vehicle_id_is_taken_from_second_to_last_segment() {
        assert_eq!(
            vehicle_id_from_path("/vehicles/abc-123/fuel"),
            "abc-123".to_string()
        );
        assert_eq!(
            vehicle_id_from_path("/logistics/vehicles/xyz/maintenance/"),
            "xyz".to_string()
        );
        assert_eq!(
            vehicle_id_from_path("/vehicles/fuel"),
            "vehicles".to_string()
        );
        assert_eq!(vehicle_id_from_path(""), "".to_string());
    }

    #[test]
    fn log_kind_is_read_from_path_suffix() {
        assert_eq!(
            LogKind::from_suffix("/vehicles/1/fuel"),
            Some(LogKind::Fuel)
        );
        assert_eq!(
            LogKind::from_suffix("/vehicles/1/maintenance/"),
            Some(LogKind::Maintenance)
        );
        assert_eq!(LogKind::from_suffix("/vehicles/1"), None);
    }

    #[test]
    fn optional_number_accepts_empty_and_vietnamese_separators() {
        assert_eq!(parse_optional_number("", "Chi phí"), Ok(None));
        assert_eq!(parse_optional_number("  ", "Chi phí"), Ok(None));
        assert_eq!(
            parse_optional_number("1500000", "Chi phí"),
            Ok(Some(1_500_000.0))
        );
        assert_eq!(
            parse_optional_number("1.500.000", "Chi phí"),
            Ok(Some(1_500_000.0))
        );
        assert_eq!(parse_optional_number("12,5", "Số lít"), Ok(Some(12.5)));
        assert_eq!(parse_optional_number("1.234,5", "Số lít"), Ok(Some(1234.5)));
        assert_eq!(parse_optional_number("12.5", "Số lít"), Ok(Some(12.5)));
        assert!(parse_optional_number("-1", "Chi phí").is_err());
        assert!(parse_optional_number("abc", "Chi phí").is_err());
    }

    #[test]
    fn result_items_read_expense_shape() {
        let record = serde_json::json!({
            "id": "1234567890",
            "amount": 500000.0,
            "category": "FUEL",
            "note": "20 L · 120 km",
            "status": "PENDING",
            "createdAt": "2026-12-20T09:30:00Z",
        });
        let items = result_items(&record);
        let map: std::collections::BTreeMap<String, String> = items.into_iter().collect();
        assert_eq!(map.get("Mã phiếu").map(String::as_str), Some("#12345678"));
        assert_eq!(
            map.get("Loại chi phí").map(String::as_str),
            Some("Nhiên liệu")
        );
        assert!(map
            .get("Số tiền")
            .is_some_and(|value| value.contains("500.000")));
        assert_eq!(map.get("Trạng thái").map(String::as_str), Some("Chờ duyệt"));
        assert_eq!(
            map.get("Ghi chú").map(String::as_str),
            Some("20 L · 120 km")
        );
    }

    #[test]
    fn vehicle_label_falls_back_to_id() {
        let vehicle =
            serde_json::json!({ "id": "v-1", "plateNumber": "51C-123.45", "status": "AVAILABLE" });
        assert_eq!(vehicle_label(&vehicle), "51C-123.45 · AVAILABLE");
        let bare = serde_json::json!({ "id": "v-1" });
        assert_eq!(vehicle_label(&bare), "v-1");
    }
}
