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

//! Cấu hình vị trí lưu kho: khu vực, dãy kệ và bin.
//!
//! Backend chỉ có CRUD cho bin qua `/bins` (`POST` + `PATCH`, không có
//! `DELETE`), còn `/locations/*` là API cấu hình khu vực/kệ/bin theo sơ đồ.
//! Trang này gọi đúng tên route và tên trường của backend, không dựng route giả.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use shared::api;
use shared::auth::{self, Portal};
use shared::format::format_datetime;
use ui::{
    Button, ButtonSize, ButtonVariant, Column, DataTable, Drawer, EmptyState, ErrorState, Input,
    LoadingRows, PageBar, Panel, PartialBanner, Select, StatusTone,
};

use crate::pages::util::{cell_mono, cell_number, cell_text, dash, num_text_of, rows_of, text_of};

fn warehouse_options(rows: &[Value]) -> Vec<(String, String)> {
    let mut options = vec![("".to_string(), "Chọn kho".to_string())];
    for row in rows.iter() {
        let id = text_of(row, "id");
        if id.is_empty() {
            continue;
        }
        let code = text_of(row, "code");
        let name = text_of(row, "name");
        let label = if code.is_empty() {
            name
        } else if name.is_empty() {
            code
        } else {
            format!("{code} · {name}")
        };
        options.push((id, label));
    }
    options
}

fn zone_options(rows: &[Value]) -> Vec<(String, String)> {
    let mut options = vec![("".to_string(), "Chọn khu vực".to_string())];
    for row in rows.iter() {
        let id = text_of(row, "id");
        if id.is_empty() {
            continue;
        }
        let code = text_of(row, "code");
        let warehouse = {
            let name = row
                .get("warehouse")
                .and_then(|value| value.get("name"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            if name.is_empty() {
                text_of(row, "warehouseId")
            } else {
                name.to_string()
            }
        };
        options.push((
            id,
            if warehouse.is_empty() {
                code
            } else {
                format!("{code} · {warehouse}")
            },
        ));
    }
    options
}

fn rack_options(rows: &[Value]) -> Vec<(String, String)> {
    let mut options = vec![("".to_string(), "Chọn dãy kệ".to_string())];
    for row in rows.iter() {
        let id = text_of(row, "id");
        if id.is_empty() {
            continue;
        }
        options.push((id, text_of(row, "code")));
    }
    options
}

fn zone_type_label(value: &str) -> &'static str {
    match value {
        "PICKING" => "Soạn hàng",
        "RECEIVING" => "Nhận hàng",
        "STORAGE" => "Lưu trữ",
        _ => "Lưu trữ",
    }
}

fn parsed_count(raw: &str, label: &str) -> Result<Option<i64>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    match trimmed.parse::<i64>() {
        Ok(number) if number >= 1 => Ok(Some(number)),
        _ => Err(format!("{label} phải là số nguyên ≥ 1.")),
    }
}

fn parsed_number(raw: &str, label: &str) -> Result<Option<f64>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let normalized = trimmed.replace(',', ".");
    match normalized.parse::<f64>() {
        Ok(number) if number >= 0.0 => Ok(Some(number)),
        _ => Err(format!("{label} phải là số ≥ 0.")),
    }
}

/// Thân request cho `POST /bins`, `POST /locations/bins` và `PATCH /bins/{id}`.
///
/// Luôn gửi `barcode`; trường nào bỏ trống thì không đưa vào body để `PATCH`
/// giữ nguyên giá trị cũ. `with_capacity` = tạo/sửa bin qua `/bins` (hoặc
/// `PATCH /bins/{id}`) mới có `maxWeightKg`/`maxVolumeCbm` — `POST
/// /locations/bins` chỉ nhận `barcode`, `rackId`, `warehouseId`, `rowIndex`,
/// `levelIndex` (`tenant_units.rs::CreateLocationBinBody`).
#[allow(clippy::too_many_arguments)]
fn bin_payload(
    barcode: &str,
    rack_id: &str,
    warehouse_id: &str,
    row_index: Option<i64>,
    level_index: Option<i64>,
    max_weight_kg: Option<f64>,
    max_volume_cbm: Option<f64>,
    with_capacity: bool,
) -> Value {
    let mut body = json!({ "barcode": barcode });
    if let Some(object) = body.as_object_mut() {
        if !rack_id.is_empty() {
            object.insert("rackId".to_string(), Value::String(rack_id.to_string()));
        }
        if !warehouse_id.is_empty() {
            object.insert(
                "warehouseId".to_string(),
                Value::String(warehouse_id.to_string()),
            );
        }
        if let Some(number) = row_index {
            object.insert("rowIndex".to_string(), Value::from(number));
        }
        if let Some(number) = level_index {
            object.insert("levelIndex".to_string(), Value::from(number));
        }
        if with_capacity {
            if let Some(number) = max_weight_kg {
                object.insert("maxWeightKg".to_string(), Value::from(number));
            }
            if let Some(number) = max_volume_cbm {
                object.insert("maxVolumeCbm".to_string(), Value::from(number));
            }
        }
    }
    body
}

// ---------------------------------------------------------------------------
// Khu vực (zones): GET/POST `/locations/zones`
// ---------------------------------------------------------------------------

#[component]
fn ZoneSection() -> impl IntoView {
    let (items, set_items) = signal(None::<Vec<Value>>);
    let (warehouses, set_warehouses) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (open, set_open) = signal(false);
    let (code, set_code) = signal(String::new());
    let (zone_type, set_zone_type) = signal("STORAGE".to_string());
    let (warehouse_id, set_warehouse_id) = signal(String::new());
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    Effect::new(move |_| {
        let _ = reload.get();
        set_loading.set(true);
        spawn_local(async move {
            match api::get(Portal::Warehouse, "/locations/zones").await {
                Ok(value) => {
                    set_items.set(Some(rows_of(&value)));
                    set_error.set(None);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_items.set(None);
                }
            }
            set_loading.set(false);
        });
    });

    Effect::new(move |_| {
        spawn_local(async move {
            if let Ok(value) = api::get(Portal::Warehouse, "/warehouses?limit=200").await {
                set_warehouses.set(rows_of(&value));
            }
        });
    });

    let open_create = Callback::new(move |_: ()| {
        set_code.set(String::new());
        set_zone_type.set("STORAGE".to_string());
        set_warehouse_id.set(String::new());
        set_form_error.set(None);
        set_open.set(true);
    });

    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let code_value = code.get_untracked().trim().to_string();
        let warehouse_id = warehouse_id.get_untracked().trim().to_string();
        if code_value.is_empty() {
            set_form_error.set(Some("Nhập mã khu vực.".to_string()));
            return;
        }
        if warehouse_id.is_empty() {
            set_form_error.set(Some("Chọn kho cho khu vực.".to_string()));
            return;
        }
        let type_value = zone_type.get_untracked();
        set_saving.set(true);
        set_form_error.set(None);
        spawn_local(async move {
            let body = json!({
                "code": code_value,
                "type": type_value,
                "warehouseId": warehouse_id,
            });
            match api::post(Portal::Warehouse, "/locations/zones", &body).await {
                Ok(_) => {
                    set_open.set(false);
                    set_notice.set(Some("Đã thêm khu vực.".to_string()));
                    set_reload.update(|value| *value += 1);
                }
                Err(err) => set_form_error.set(Some(err.message())),
            }
            set_saving.set(false);
        });
    });

    view! {
        <Panel
            title="Khu vực"
            label="ZONE"
            action=view! {
                <Button size=ButtonSize::Sm variant=ButtonVariant::Secondary on_click=open_create>
                    "Thêm khu vực"
                </Button>
            }
            .into_any()
        >
            {move || notice.get().map(|message| view! {
                <div class="mb-3">
                    <PartialBanner tone=StatusTone::Success>{message}</PartialBanner>
                </div>
            })}
            {move || {
                if loading.get() {
                    return view! { <LoadingRows columns=4 rows=3 /> }.into_any();
                }
                if let Some(message) = error.get() {
                    return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                }
                let Some(rows) = items.get() else {
                    return view! {
                        <PartialBanner tone=StatusTone::Info>"Chưa tải được khu vực."</PartialBanner>
                    }
                    .into_any();
                };
                if rows.is_empty() {
                    return view! {
                        <EmptyState
                            title="Chưa có khu vực"
                            description="Thêm khu vực đầu tiên để xếp dãy kệ và bin."
                        />
                    }
                    .into_any();
                }
                let table_rows: Vec<Vec<ChildrenFn>> = rows
                    .iter()
                    .map(|row| {
                        let warehouse = {
                            let name = row
                                .get("warehouse")
                                .and_then(|value| value.get("name"))
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string();
                            if name.is_empty() {
                                dash(&text_of(row, "warehouseId"))
                            } else {
                                name
                            }
                        };
                        vec![
                            cell_mono(text_of(row, "code")),
                            cell_text(zone_type_label(&text_of(row, "type")).to_string()),
                            cell_text(warehouse),
                            cell_text(format_datetime(&text_of(row, "createdAt"))),
                        ]
                    })
                    .collect();
                view! {
                    <DataTable
                        columns=vec![
                            Column::identity("Mã"),
                            Column::always("Loại"),
                            Column::from_sm("Kho"),
                            Column::from_lg("Tạo lúc"),
                        ]
                        rows=table_rows
                    />
                }
                .into_any()
            }}
        </Panel>

        <Drawer
            open=Signal::derive(move || open.get())
            title="Thêm khu vực"
            on_close=Callback::new(move |_: ()| set_open.set(false))
        >
            <form
                class="flex flex-col gap-3"
                on:submit=move |event| {
                    event.prevent_default();
                    submit.run(());
                }
            >
                <Input
                    id="zone-code"
                    label="Mã khu vực"
                    value=code.get()
                    placeholder="ZONE-A"
                    disabled=saving.get()
                    on_input=Callback::new(move |value: String| set_code.set(value))
                />
                <Select
                    id="zone-type"
                    label="Loại khu vực"
                    value=zone_type.get()
                    options=vec![
                        ("STORAGE".to_string(), "Lưu trữ".to_string()),
                        ("PICKING".to_string(), "Soạn hàng".to_string()),
                        ("RECEIVING".to_string(), "Nhận hàng".to_string()),
                    ]
                    disabled=saving.get()
                    on_change=Callback::new(move |value: String| set_zone_type.set(value))
                />
                <Select
                    id="zone-warehouse"
                    label="Kho"
                    value=warehouse_id.get()
                    options=warehouse_options(&warehouses.get())
                    disabled=saving.get()
                    on_change=Callback::new(move |value: String| set_warehouse_id.set(value))
                />
                {move || form_error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}
                <div class="mt-2 flex items-center justify-end gap-2">
                    <Button
                        variant=ButtonVariant::Secondary
                        on_click=Callback::new(move |_: ()| set_open.set(false))
                    >
                        "Huỷ"
                    </Button>
                    <Button
                        variant=ButtonVariant::Primary
                        disabled=saving.get()
                        on_click=submit
                    >
                        {move || if saving.get() { "Đang lưu…" } else { "Lưu" }}
                    </Button>
                </div>
            </form>
        </Drawer>
    }
}

// ---------------------------------------------------------------------------
// Dãy kệ (racks): GET/POST `/locations/racks`
// ---------------------------------------------------------------------------

#[component]
fn RackSection() -> impl IntoView {
    let (items, set_items) = signal(None::<Vec<Value>>);
    let (zones, set_zones) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (open, set_open) = signal(false);
    let (zone_id, set_zone_id) = signal(String::new());
    let (code, set_code) = signal(String::new());
    let (aisle, set_aisle) = signal(String::new());
    let (row_count, set_row_count) = signal(String::new());
    let (level_count, set_level_count) = signal(String::new());
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    Effect::new(move |_| {
        let _ = reload.get();
        set_loading.set(true);
        spawn_local(async move {
            match api::get(Portal::Warehouse, "/locations/racks").await {
                Ok(value) => {
                    set_items.set(Some(rows_of(&value)));
                    set_error.set(None);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_items.set(None);
                }
            }
            set_loading.set(false);
        });
    });

    Effect::new(move |_| {
        spawn_local(async move {
            if let Ok(value) = api::get(Portal::Warehouse, "/locations/zones").await {
                set_zones.set(rows_of(&value));
            }
        });
    });

    let open_create = Callback::new(move |_: ()| {
        set_zone_id.set(String::new());
        set_code.set(String::new());
        set_aisle.set(String::new());
        set_row_count.set(String::new());
        set_level_count.set(String::new());
        set_form_error.set(None);
        set_open.set(true);
    });

    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let code_value = code.get_untracked().trim().to_string();
        if code_value.is_empty() {
            set_form_error.set(Some("Nhập mã dãy kệ.".to_string()));
            return;
        }
        let zone_id_value = zone_id.get_untracked().trim().to_string();
        let aisle_value = aisle.get_untracked();
        let rows_number = match parsed_count(&row_count.get_untracked(), "Số hàng") {
            Ok(value) => value,
            Err(message) => {
                set_form_error.set(Some(message));
                return;
            }
        };
        let levels_number = match parsed_count(&level_count.get_untracked(), "Số tầng") {
            Ok(value) => value,
            Err(message) => {
                set_form_error.set(Some(message));
                return;
            }
        };
        let aisle_value = aisle_value.trim().to_string();
        set_saving.set(true);
        set_form_error.set(None);
        spawn_local(async move {
            let mut body = json!({ "code": code_value });
            if let Some(object) = body.as_object_mut() {
                if !zone_id_value.is_empty() {
                    object.insert("zoneId".to_string(), Value::String(zone_id_value));
                }
                if !aisle_value.is_empty() {
                    object.insert("aisle".to_string(), Value::String(aisle_value));
                }
                if let Some(number) = rows_number {
                    object.insert("rows".to_string(), Value::from(number));
                }
                if let Some(number) = levels_number {
                    object.insert("levels".to_string(), Value::from(number));
                }
            }
            match api::post(Portal::Warehouse, "/locations/racks", &body).await {
                Ok(_) => {
                    set_open.set(false);
                    set_notice.set(Some("Đã thêm dãy kệ.".to_string()));
                    set_reload.update(|value| *value += 1);
                }
                Err(err) => set_form_error.set(Some(err.message())),
            }
            set_saving.set(false);
        });
    });

    view! {
        <Panel
            title="Dãy kệ"
            label="RACK"
            action=view! {
                <Button size=ButtonSize::Sm variant=ButtonVariant::Secondary on_click=open_create>
                    "Thêm dãy kệ"
                </Button>
            }
            .into_any()
        >
            {move || notice.get().map(|message| view! {
                <div class="mb-3">
                    <PartialBanner tone=StatusTone::Success>{message}</PartialBanner>
                </div>
            })}
            {move || {
                if loading.get() {
                    return view! { <LoadingRows columns=5 rows=3 /> }.into_any();
                }
                if let Some(message) = error.get() {
                    return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                }
                let Some(rows) = items.get() else {
                    return view! {
                        <PartialBanner tone=StatusTone::Info>"Chưa tải được dãy kệ."</PartialBanner>
                    }
                    .into_any();
                };
                if rows.is_empty() {
                    return view! {
                        <EmptyState
                            title="Chưa có dãy kệ"
                            description="Thêm dãy kệ đầu tiên để tạo bin trong kho."
                        />
                    }
                    .into_any();
                }
                let table_rows: Vec<Vec<ChildrenFn>> = rows
                    .iter()
                    .map(|row| {
                        let zone = {
                            let code = row
                                .get("zone")
                                .and_then(|value| value.get("code"))
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string();
                            if code.is_empty() {
                                dash(&text_of(row, "zoneId"))
                            } else {
                                code
                            }
                        };
                        vec![
                            cell_mono(text_of(row, "code")),
                            cell_text(zone),
                            cell_mono(dash(&text_of(row, "aisle"))),
                            cell_number(num_text_of(row, "rows")),
                            cell_number(num_text_of(row, "levels")),
                        ]
                    })
                    .collect();
                view! {
                    <DataTable
                        columns=vec![
                            Column::identity("Mã"),
                            Column::always("Khu vực"),
                            Column::from_sm("Lối"),
                            Column::num("Hàng"),
                            Column::num("Tầng"),
                        ]
                        rows=table_rows
                    />
                }
                .into_any()
            }}
        </Panel>

        <Drawer
            open=Signal::derive(move || open.get())
            title="Thêm dãy kệ"
            on_close=Callback::new(move |_: ()| set_open.set(false))
        >
            <form
                class="flex flex-col gap-3"
                on:submit=move |event| {
                    event.prevent_default();
                    submit.run(());
                }
            >
                <Select
                    id="rack-zone"
                    label="Khu vực"
                    value=zone_id.get()
                    options=zone_options(&zones.get())
                    disabled=saving.get()
                    on_change=Callback::new(move |value: String| set_zone_id.set(value))
                />
                <Input
                    id="rack-code"
                    label="Mã dãy kệ"
                    value=code.get()
                    placeholder="RACK-A1"
                    disabled=saving.get()
                    on_input=Callback::new(move |value: String| set_code.set(value))
                />
                <Input
                    id="rack-aisle"
                    label="Lối đi"
                    value=aisle.get()
                    placeholder="A"
                    disabled=saving.get()
                    on_input=Callback::new(move |value: String| set_aisle.set(value))
                />
                <div class="grid grid-cols-2 gap-3">
                    <Input
                        id="rack-rows"
                        label="Số hàng"
                        type_="number"
                        value=row_count.get()
                        disabled=saving.get()
                        on_input=Callback::new(move |value: String| set_row_count.set(value))
                    />
                    <Input
                        id="rack-levels"
                        label="Số tầng"
                        type_="number"
                        value=level_count.get()
                        disabled=saving.get()
                        on_input=Callback::new(move |value: String| set_level_count.set(value))
                    />
                </div>
                {move || form_error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}
                <div class="mt-2 flex items-center justify-end gap-2">
                    <Button
                        variant=ButtonVariant::Secondary
                        on_click=Callback::new(move |_: ()| set_open.set(false))
                    >
                        "Huỷ"
                    </Button>
                    <Button
                        variant=ButtonVariant::Primary
                        disabled=saving.get()
                        on_click=submit
                    >
                        {move || if saving.get() { "Đang lưu…" } else { "Lưu" }}
                    </Button>
                </div>
            </form>
        </Drawer>
    }
}

// ---------------------------------------------------------------------------
// Bin lưu kho: GET `/bins` hoặc `/locations/bins`, POST `/bins` hoặc
// `/locations/bins`, PATCH `/bins/{id}`.
// ---------------------------------------------------------------------------

#[component]
fn BinSection() -> impl IntoView {
    let (source, set_source) = signal("bins".to_string());
    let (items, set_items) = signal(None::<Vec<Value>>);
    let (racks, set_racks) = signal(Vec::<Value>::new());
    let (warehouses, set_warehouses) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (open, set_open) = signal(false);
    let (edit_id, set_edit_id) = signal(String::new());
    let (barcode, set_barcode) = signal(String::new());
    let (rack_id, set_rack_id) = signal(String::new());
    let (warehouse_id, set_warehouse_id) = signal(String::new());
    let (row_index, set_row_index) = signal(String::new());
    let (level_index, set_level_index) = signal(String::new());
    let (max_weight, set_max_weight) = signal(String::new());
    let (max_volume, set_max_volume) = signal(String::new());
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    Effect::new(move |_| {
        let _ = reload.get();
        let chosen = source.get();
        set_loading.set(true);
        spawn_local(async move {
            let endpoint = if chosen == "locations" {
                "/locations/bins"
            } else {
                "/bins?limit=200"
            };
            match api::get(Portal::Warehouse, endpoint).await {
                Ok(value) => {
                    set_items.set(Some(rows_of(&value)));
                    set_error.set(None);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_items.set(None);
                }
            }
            set_loading.set(false);
        });
    });

    Effect::new(move |_| {
        spawn_local(async move {
            if let Ok(value) = api::get(Portal::Warehouse, "/locations/racks").await {
                set_racks.set(rows_of(&value));
            }
        });
    });

    Effect::new(move |_| {
        spawn_local(async move {
            if let Ok(value) = api::get(Portal::Warehouse, "/warehouses?limit=200").await {
                set_warehouses.set(rows_of(&value));
            }
        });
    });

    let open_create = Callback::new(move |_: ()| {
        set_edit_id.set(String::new());
        set_barcode.set(String::new());
        set_rack_id.set(String::new());
        set_warehouse_id.set(String::new());
        set_row_index.set(String::new());
        set_level_index.set(String::new());
        set_max_weight.set(String::new());
        set_max_volume.set(String::new());
        set_form_error.set(None);
        set_open.set(true);
    });

    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let barcode_value = barcode.get_untracked().trim().to_string();
        if barcode_value.is_empty() {
            set_form_error.set(Some("Nhập mã vạch bin.".to_string()));
            return;
        }
        let edit_value = edit_id.get_untracked();
        let source_now = source.get_untracked();
        let rack_value = rack_id.get_untracked().trim().to_string();
        let warehouse_value = warehouse_id.get_untracked().trim().to_string();
        if edit_value.is_empty() && source_now != "locations" {
            if rack_value.is_empty() {
                set_form_error.set(Some("Chọn dãy kệ cho bin.".to_string()));
                return;
            }
            if warehouse_value.is_empty() {
                set_form_error.set(Some("Chọn kho cho bin.".to_string()));
                return;
            }
        }
        let row_number = match parsed_count(&row_index.get_untracked(), "Số hàng") {
            Ok(value) => value,
            Err(message) => {
                set_form_error.set(Some(message));
                return;
            }
        };
        let level_number = match parsed_count(&level_index.get_untracked(), "Số tầng") {
            Ok(value) => value,
            Err(message) => {
                set_form_error.set(Some(message));
                return;
            }
        };
        let weight_number = match parsed_number(&max_weight.get_untracked(), "Tải tối đa") {
            Ok(value) => value,
            Err(message) => {
                set_form_error.set(Some(message));
                return;
            }
        };
        let volume_number = match parsed_number(&max_volume.get_untracked(), "Thể tích tối đa")
        {
            Ok(value) => value,
            Err(message) => {
                set_form_error.set(Some(message));
                return;
            }
        };

        set_saving.set(true);
        set_form_error.set(None);
        spawn_local(async move {
            let body = bin_payload(
                &barcode_value,
                &rack_value,
                &warehouse_value,
                row_number,
                level_number,
                weight_number,
                volume_number,
                // `POST /locations/bins` (tạo ở nhánh "Theo vị trí") không có cột
                // sức chứa; `POST /bins` và mọi `PATCH /bins/{id}` thì có.
                source_now != "locations" || !edit_value.is_empty(),
            );
            let result = if edit_value.is_empty() {
                let endpoint = if source_now == "locations" {
                    "/locations/bins"
                } else {
                    "/bins"
                };
                api::post(Portal::Warehouse, endpoint, &body).await
            } else {
                api::patch(Portal::Warehouse, &format!("/bins/{edit_value}"), &body).await
            };
            match result {
                Ok(_) => {
                    set_open.set(false);
                    set_notice.set(Some(if edit_value.is_empty() {
                        "Đã thêm bin.".to_string()
                    } else {
                        "Đã cập nhật bin.".to_string()
                    }));
                    set_reload.update(|value| *value += 1);
                }
                Err(err) => set_form_error.set(Some(err.message())),
            }
            set_saving.set(false);
        });
    });

    let open_edit = Callback::new(move |index: usize| {
        let Some(rows) = items.get_untracked() else {
            return;
        };
        let Some(row) = rows.get(index).cloned() else {
            return;
        };
        set_edit_id.set(text_of(&row, "id"));
        set_barcode.set(text_of(&row, "barcode"));
        set_rack_id.set(text_of(&row, "rackId"));
        set_warehouse_id.set(text_of(&row, "warehouseId"));
        set_row_index.set(num_text_of(&row, "rowIndex"));
        set_level_index.set(num_text_of(&row, "levelIndex"));
        set_max_weight.set(num_text_of(&row, "maxWeightKg"));
        set_max_volume.set(num_text_of(&row, "maxVolumeCbm"));
        set_form_error.set(None);
        set_open.set(true);
    });

    view! {
        <Panel
            title="Bin lưu kho"
            label="BIN"
            action=view! {
                <Button size=ButtonSize::Sm variant=ButtonVariant::Secondary on_click=open_create>
                    "Thêm bin"
                </Button>
            }
            .into_any()
        >
            <div class="mb-3 flex flex-wrap gap-2">
                {vec![("bins", "Sổ bin"), ("locations", "Theo vị trí")]
                    .into_iter()
                    .map(|(value, label)| {
                        let value = value.to_string();
                        let current = value.clone();
                        let class = Signal::derive(move || {
                            if source.get() == current {
                                "h-9 rounded-r-[8px] bg-ink px-3.5 text-[13px] font-medium text-surface".to_string()
                            } else {
                                "h-9 rounded-r-[8px] border border-line px-3.5 text-[13px] text-ink-soft".to_string()
                            }
                        });
                        let target = value;
                        view! {
                            <button
                                type="button"
                                class=class
                                on:click=move |_| {
                                    set_source.set(target.clone());
                                    set_reload.update(|number| *number += 1);
                                }
                            >
                                {label}
                            </button>
                        }
                    })
                    .collect_view()}
            </div>
            {move || notice.get().map(|message| view! {
                <div class="mb-3">
                    <PartialBanner tone=StatusTone::Success>{message}</PartialBanner>
                </div>
            })}
            {move || {
                if loading.get() {
                    return view! { <LoadingRows columns=5 rows=3 /> }.into_any();
                }
                if let Some(message) = error.get() {
                    return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                }
                let Some(rows) = items.get() else {
                    return view! {
                        <PartialBanner tone=StatusTone::Info>"Chưa tải được bin."</PartialBanner>
                    }
                    .into_any();
                };
                if rows.is_empty() {
                    return view! {
                        <EmptyState
                            title="Chưa có bin"
                            description="Thêm bin đầu tiên để bắt đầu cất hàng theo vị trí."
                        />
                    }
                    .into_any();
                }
                let table_rows: Vec<Vec<ChildrenFn>> = rows
                    .iter()
                    .map(|row| {
                        let rack = {
                            let code = row
                                .get("rack")
                                .and_then(|value| value.get("code"))
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string();
                            if code.is_empty() {
                                dash(&text_of(row, "rackId"))
                            } else {
                                code
                            }
                        };
                        let warehouse = {
                            let name = row
                                .get("warehouse")
                                .and_then(|value| value.get("name"))
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string();
                            if name.is_empty() {
                                dash(&text_of(row, "warehouseId"))
                            } else {
                                name
                            }
                        };
                        vec![
                            cell_mono(text_of(row, "barcode")),
                            cell_text(rack),
                            cell_text(warehouse),
                            cell_number(num_text_of(row, "rowIndex")),
                            cell_number(num_text_of(row, "levelIndex")),
                        ]
                    })
                    .collect();
                view! {
                    <DataTable
                        columns=vec![
                            Column::identity("Mã vạch"),
                            Column::always("Dãy kệ"),
                            Column::from_sm("Kho"),
                            Column::num("Hàng"),
                            Column::num("Tầng"),
                        ]
                        rows=table_rows
                        on_row_click=Callback::new(move |index: usize| open_edit.run(index))
                    />
                    <p class="mt-3 text-[11px] text-ink-faint">
                        "Bấm một dòng để sửa thông tin bin."
                    </p>
                }
                .into_any()
            }}
        </Panel>

        <Drawer
            open=Signal::derive(move || open.get())
            title="Bin lưu kho"
            on_close=Callback::new(move |_: ()| set_open.set(false))
        >
            <form
                class="flex flex-col gap-3"
                on:submit=move |event| {
                    event.prevent_default();
                    submit.run(());
                }
            >
                <Input
                    id="bin-barcode"
                    label="Mã vạch bin"
                    value=barcode.get()
                    placeholder="BIN-A1-01"
                    disabled=saving.get()
                    on_input=Callback::new(move |value: String| set_barcode.set(value))
                />
                <Select
                    id="bin-rack"
                    label="Dãy kệ"
                    value=rack_id.get()
                    options=rack_options(&racks.get())
                    disabled=saving.get()
                    on_change=Callback::new(move |value: String| set_rack_id.set(value))
                />
                <Select
                    id="bin-warehouse"
                    label="Kho"
                    value=warehouse_id.get()
                    options=warehouse_options(&warehouses.get())
                    disabled=saving.get()
                    on_change=Callback::new(move |value: String| set_warehouse_id.set(value))
                />
                <div class="grid grid-cols-2 gap-3">
                    <Input
                        id="bin-row"
                        label="Số hàng"
                        type_="number"
                        value=row_index.get()
                        disabled=saving.get()
                        on_input=Callback::new(move |value: String| set_row_index.set(value))
                    />
                    <Input
                        id="bin-level"
                        label="Số tầng"
                        type_="number"
                        value=level_index.get()
                        disabled=saving.get()
                        on_input=Callback::new(move |value: String| set_level_index.set(value))
                    />
                </div>
                <div class="grid grid-cols-2 gap-3">
                    <Input
                        id="bin-max-weight"
                        label="Tải tối đa (kg)"
                        type_="number"
                        value=max_weight.get()
                        disabled=saving.get()
                        on_input=Callback::new(move |value: String| set_max_weight.set(value))
                    />
                    <Input
                        id="bin-max-volume"
                        label="Thể tích tối đa (m³)"
                        type_="number"
                        value=max_volume.get()
                        disabled=saving.get()
                        on_input=Callback::new(move |value: String| set_max_volume.set(value))
                    />
                </div>
                {move || form_error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}
                <div class="mt-2 flex items-center justify-end gap-2">
                    <Button
                        variant=ButtonVariant::Secondary
                        on_click=Callback::new(move |_: ()| set_open.set(false))
                    >
                        "Huỷ"
                    </Button>
                    <Button
                        variant=ButtonVariant::Primary
                        disabled=saving.get()
                        on_click=submit
                    >
                        {move || if saving.get() { "Đang lưu…" } else { "Lưu" }}
                    </Button>
                </div>
            </form>
        </Drawer>
    }
}

#[component]
pub fn LocationsPage() -> impl IntoView {
    let can_manage =
        auth::current(Portal::Warehouse).is_some_and(|session| session.allows("warehouses:manage"));

    view! {
        <PageBar
            eyebrow="KHO · VỊ TRÍ"
            title="Cấu hình vị trí"
            description="Khu vực, dãy kệ và bin lưu kho theo sơ đồ của từng kho."
        />
        {can_manage.then(|| view! {
            <div class="space-y-5">
                <ZoneSection />
                <RackSection />
                <BinSection />
            </div>
        })}
        {(!can_manage).then(|| view! {
            <div class="mt-4">
                <PartialBanner tone=StatusTone::Info>
                    "Cần quyền quản lý kho (`warehouses:manage`) để xem và sửa cấu hình vị trí."
                </PartialBanner>
            </div>
        })}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn location_bin_payload_skips_capacity_fields() {
        let body = bin_payload(
            "BIN-1",
            "rack-1",
            "wh-1",
            Some(2),
            Some(3),
            Some(10.5),
            Some(0.4),
            false,
        );
        assert_eq!(body["barcode"], "BIN-1");
        assert_eq!(body["rackId"], "rack-1");
        assert_eq!(body["warehouseId"], "wh-1");
        assert_eq!(body["rowIndex"], 2);
        assert_eq!(body["levelIndex"], 3);
        assert!(body.get("maxWeightKg").is_none());
        assert!(body.get("maxVolumeCbm").is_none());
    }

    #[test]
    fn bin_patch_payload_omits_blank_fields() {
        let body = bin_payload("BIN-1", "", "", None, None, Some(12.0), None, true);
        let object = body.as_object().expect("object");
        assert_eq!(
            object.len(),
            2,
            "chỉ gửi barcode + trường có giá trị: {object:?}"
        );
        assert_eq!(body["maxWeightKg"], 12.0);
    }
}
