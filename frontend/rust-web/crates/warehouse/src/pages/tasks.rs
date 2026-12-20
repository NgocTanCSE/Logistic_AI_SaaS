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

//! Tác vụ soạn hàng: danh sách, tạo mới, chi tiết, gán và hoàn tất.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use shared::api;
use shared::auth::{self, Portal};
use shared::format::{code_label, format_datetime};
use ui::{
    Button, ButtonSize, ButtonVariant, DefinitionList, Drawer, EmptyState, ErrorState, Input,
    LoadingRows, PageBar, Panel, PartialBanner, Select, StatusDot, StatusTone,
};

use crate::pages::util::{dash, int_of, rows_of, text_of};

const STATUSES: &[(&str, &str)] = &[
    ("", "Tất cả"),
    ("PENDING", "Chờ gán"),
    ("ASSIGNED", "Đã gán"),
    ("IN_PROGRESS", "Đang làm"),
    ("COMPLETED", "Xong"),
];

const TASK_STATUSES: &[&str] = &["PENDING", "ASSIGNED", "IN_PROGRESS", "COMPLETED"];

fn task_type_label(value: &str) -> String {
    match value {
        "PICKING" => "Soạn hàng".to_string(),
        "PUTAWAY" => "Cất hàng".to_string(),
        "REPLENISHMENT" => "Bổ sung hàng".to_string(),
        other => code_label(other),
    }
}

fn status_tone(status: &str) -> StatusTone {
    match status {
        "COMPLETED" => StatusTone::Success,
        "ASSIGNED" | "IN_PROGRESS" => StatusTone::Info,
        _ => StatusTone::Warning,
    }
}

fn warehouse_label(row: &Value) -> String {
    let code = text_of(row, "code");
    let name = text_of(row, "name");
    if code.is_empty() {
        dash(&name)
    } else if name.is_empty() {
        code
    } else {
        format!("{code} · {name}")
    }
}

fn product_label(row: &Value) -> String {
    let sku = text_of(row, "sku");
    let name = text_of(row, "name");
    if sku.is_empty() {
        dash(&name)
    } else if name.is_empty() {
        sku
    } else {
        format!("{sku} · {name}")
    }
}

fn bin_label(row: &Value) -> String {
    let barcode = text_of(row, "barcode");
    let warehouse = row
        .get("warehouse")
        .and_then(|value| value.get("code"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if warehouse.is_empty() {
        dash(&barcode)
    } else {
        format!("{barcode} · {warehouse}")
    }
}

fn wave_label(row: &Value) -> String {
    let number = text_of(row, "waveNumber");
    let status = text_of(row, "status");
    if number.is_empty() {
        dash(&text_of(row, "id"))
    } else if status.is_empty() {
        number
    } else {
        format!("{number} · {}", shell::resource::status_label(&status))
    }
}

fn select_options(
    rows: Vec<Value>,
    blank: &str,
    label: fn(&Value) -> String,
) -> Vec<(String, String)> {
    let mut options = vec![("".to_string(), blank.to_string())];
    for row in rows.iter() {
        let id = text_of(row, "id");
        if id.is_empty() {
            continue;
        }
        options.push((id, label(row)));
    }
    options
}

#[component]
fn TaskRow(row: Value, on_done: Callback<()>, on_detail: Callback<String>) -> impl IntoView {
    let id = text_of(&row, "id");
    let status = text_of(&row, "status");
    let (assignee, set_assignee) = signal(String::new());
    let (busy, set_busy) = signal(false);
    let (error, set_error) = signal(None::<String>);

    let assign = {
        let id = id.clone();
        Callback::new(move |_: ()| {
            let id = id.clone();
            let who = assignee.get_untracked();
            if who.trim().is_empty() {
                set_error.set(Some("Nhập mã người làm (userId).".to_string()));
                return;
            }
            if busy.get_untracked() {
                return;
            }
            set_busy.set(true);
            set_error.set(None);
            spawn_local(async move {
                let path = format!("/tasks/{id}/assign");
                match api::post(
                    Portal::Warehouse,
                    &path,
                    &json!({ "assigneeId": who.trim() }),
                )
                .await
                {
                    Ok(_) => on_done.run(()),
                    Err(err) => set_error.set(Some(err.message())),
                }
                set_busy.set(false);
            });
        })
    };

    let complete = {
        let id = id.clone();
        let requested = int_of(&row, "quantityRequested");
        Callback::new(move |_: ()| {
            let id = id.clone();
            if busy.get_untracked() {
                return;
            }
            set_busy.set(true);
            set_error.set(None);
            spawn_local(async move {
                let path = format!("/tasks/{id}/complete");
                match api::post(Portal::Warehouse, &path, &json!({ "actualQty": requested })).await
                {
                    Ok(_) => on_done.run(()),
                    Err(err) => set_error.set(Some(err.message())),
                }
                set_busy.set(false);
            });
        })
    };

    // Gán và hoàn tất tác vụ đòi `tasks:update` (`tenant_wms_ops.rs:2210,2262`).
    // Đã gán / đang làm thì không còn envelope gán lại.
    let can_update = auth::current(Portal::Warehouse).is_some_and(|s| s.allows("tasks:update"));
    let can_assign = can_update && matches!(status.as_str(), "PENDING" | "ASSIGNED");
    let can_complete = can_update && !matches!(status.as_str(), "COMPLETED");
    let detail_id = id.clone();

    view! {
        <li class="space-y-2 py-3">
            <div class="flex items-center justify-between gap-3">
                <span class="flex items-center gap-2">
                    <StatusDot tone=status_tone(&status) />
                    <span class="font-mono text-[11px] text-ink">{id.clone()}</span>
                    <span class="text-[12px] text-ink-soft">{task_type_label(&text_of(&row, "taskType"))}</span>
                </span>
                <span class="flex items-center gap-3">
                    <span class="tabular-nums text-[12px] text-ink-faint">
                        {format!("{} · {}", shell::resource::status_label(&status), int_of(&row, "quantityRequested"))}
                    </span>
                    <Button
                        size=ButtonSize::Sm
                        variant=ButtonVariant::Secondary
                        on_click=Callback::new(move |_: ()| on_detail.run(detail_id.clone()))
                    >
                        "Chi tiết"
                    </Button>
                </span>
            </div>
            <div class="flex flex-wrap items-end gap-2">
                {can_assign.then(|| view! {
                    <>
                        <div class="min-w-[150px] flex-1">
                            <Input
                                id=format!("assignee-{id}")
                                label="Người làm (userId)"
                                value=assignee.get()
                                placeholder="uuid người dùng"
                                disabled=busy.get()
                                on_input=Callback::new(move |value| set_assignee.set(value))
                            />
                        </div>
                        <Button size=ButtonSize::Sm variant=ButtonVariant::Secondary
                            disabled=busy.get()
                            on_click=assign>
                            "Gán"
                        </Button>
                    </>
                })}
                {can_complete.then(|| view! {
                    <Button size=ButtonSize::Sm variant=ButtonVariant::Primary
                        disabled=busy.get()
                        on_click=complete>
                        "Hoàn tất"
                    </Button>
                })}
                <span class="text-[11px] text-ink-faint">
                    {format_datetime(&text_of(&row, "createdAt"))}
                </span>
            </div>
            {move || error.get().map(|message| view! {
                <span class="text-[11px] text-danger">{message}</span>
            })}
        </li>
    }
}

/// Tạo tác vụ qua `POST /tasks`.
///
/// Backend kiểm `warehouseId`, `taskType`, `productId` và `quantityRequested`;
/// các trường còn lại tùy chọn. Route đòi `tasks:create`.
#[component]
fn TaskCreate(on_done: Callback<()>) -> impl IntoView {
    let (open, set_open) = signal(false);
    let (warehouses, set_warehouses) = signal(Vec::<Value>::new());
    let (products, set_products) = signal(Vec::<Value>::new());
    let (bins, set_bins) = signal(Vec::<Value>::new());
    let (waves, set_waves) = signal(Vec::<Value>::new());

    let (warehouse_id, set_warehouse_id) = signal(String::new());
    let (task_type, set_task_type) = signal("PICKING".to_string());
    let (status, set_status) = signal("PENDING".to_string());
    let (priority, set_priority) = signal(String::new());
    let (assignee_id, set_assignee_id) = signal(String::new());
    let (source_bin_id, set_source_bin_id) = signal(String::new());
    let (target_bin_id, set_target_bin_id) = signal(String::new());
    let (product_id, set_product_id) = signal(String::new());
    let (quantity_requested, set_quantity_requested) = signal(String::new());
    let (wave_id, set_wave_id) = signal(String::new());
    let (saving, set_saving) = signal(false);
    let (error, set_error) = signal(None::<String>);

    Effect::new(move |_| {
        spawn_local(async move {
            if let Ok(value) = api::get(Portal::Warehouse, "/warehouses?limit=200").await {
                set_warehouses.set(rows_of(&value));
            }
        });
    });
    Effect::new(move |_| {
        spawn_local(async move {
            if let Ok(value) = api::get(Portal::Warehouse, "/products?limit=200").await {
                set_products.set(rows_of(&value));
            }
        });
    });
    Effect::new(move |_| {
        spawn_local(async move {
            if let Ok(value) = api::get(Portal::Warehouse, "/bins?limit=200").await {
                set_bins.set(rows_of(&value));
            }
        });
    });
    Effect::new(move |_| {
        spawn_local(async move {
            if let Ok(value) = api::get(Portal::Warehouse, "/waves?limit=200").await {
                set_waves.set(rows_of(&value));
            }
        });
    });

    let open_form = Callback::new(move |_: ()| {
        set_warehouse_id.set(String::new());
        set_task_type.set("PICKING".to_string());
        set_status.set("PENDING".to_string());
        set_priority.set(String::new());
        set_assignee_id.set(String::new());
        set_source_bin_id.set(String::new());
        set_target_bin_id.set(String::new());
        set_product_id.set(String::new());
        set_quantity_requested.set(String::new());
        set_wave_id.set(String::new());
        set_error.set(None);
        set_open.set(true);
    });

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let warehouse_value = warehouse_id.get_untracked().trim().to_string();
        let task_type_value = task_type.get_untracked().trim().to_string();
        let product_value = product_id.get_untracked().trim().to_string();
        let quantity_raw = quantity_requested.get_untracked();
        if warehouse_value.is_empty() {
            set_error.set(Some("Chọn kho cho tác vụ.".to_string()));
            return;
        }
        if task_type_value.is_empty() {
            set_error.set(Some("Chọn loại tác vụ.".to_string()));
            return;
        }
        if product_value.is_empty() {
            set_error.set(Some("Chọn sản phẩm cho tác vụ.".to_string()));
            return;
        }
        let quantity = match quantity_raw.trim().parse::<i64>() {
            Ok(number) if number >= 1 => number,
            _ => {
                set_error.set(Some("Số lượng yêu cầu phải là số nguyên ≥ 1.".to_string()));
                return;
            }
        };
        let priority_value = priority.get_untracked();
        let mut priority_number: Option<i64> = None;
        if !priority_value.trim().is_empty() {
            match priority_value.trim().parse::<i64>() {
                Ok(number) => priority_number = Some(number),
                Err(_) => {
                    set_error.set(Some("Ưu tiên phải là số nguyên.".to_string()));
                    return;
                }
            }
        }
        let status_value = status.get_untracked();
        let assignee_value = assignee_id.get_untracked().trim().to_string();
        let source_value = source_bin_id.get_untracked().trim().to_string();
        let target_value = target_bin_id.get_untracked().trim().to_string();
        let wave_value = wave_id.get_untracked().trim().to_string();

        set_saving.set(true);
        set_error.set(None);
        spawn_local(async move {
            let mut body = json!({
                "warehouseId": warehouse_value,
                "taskType": task_type_value,
                "productId": product_value,
                "quantityRequested": quantity,
            });
            if let Some(object) = body.as_object_mut() {
                if !status_value.trim().is_empty() {
                    object.insert("status".to_string(), Value::String(status_value.clone()));
                }
                if let Some(number) = priority_number {
                    object.insert("priority".to_string(), Value::from(number));
                }
                if !assignee_value.is_empty() {
                    object.insert("assigneeId".to_string(), Value::String(assignee_value));
                }
                if !source_value.is_empty() {
                    object.insert("sourceBinId".to_string(), Value::String(source_value));
                }
                if !target_value.is_empty() {
                    object.insert("targetBinId".to_string(), Value::String(target_value));
                }
                if !wave_value.is_empty() {
                    object.insert("waveId".to_string(), Value::String(wave_value));
                }
            }
            match api::post(Portal::Warehouse, "/tasks", &body).await {
                Ok(_) => {
                    set_open.set(false);
                    on_done.run(());
                }
                Err(err) => set_error.set(Some(err.message())),
            }
            set_saving.set(false);
        });
    });

    view! {
        <Button variant=ButtonVariant::Primary on_click=open_form>
            "Tạo tác vụ"
        </Button>
        <Drawer
            open=Signal::derive(move || open.get())
            title="Tạo tác vụ"
            on_close=Callback::new(move |_: ()| {
                if !saving.get_untracked() {
                    set_open.set(false);
                }
            })
        >
            <form
                class="flex flex-col gap-3"
                on:submit=move |event| {
                    event.prevent_default();
                    submit.run(());
                }
            >
                <Select
                    id="task-warehouse"
                    label="Kho"
                    value=warehouse_id.get()
                    options=select_options(warehouses.get(), "Chọn kho", warehouse_label)
                    disabled=saving.get()
                    on_change=Callback::new(move |value: String| set_warehouse_id.set(value))
                />
                <Select
                    id="task-type"
                    label="Loại tác vụ"
                    value=task_type.get()
                    options=vec![
                        ("PICKING".to_string(), "Soạn hàng".to_string()),
                        ("PUTAWAY".to_string(), "Cất hàng".to_string()),
                        ("REPLENISHMENT".to_string(), "Bổ sung hàng".to_string()),
                    ]
                    disabled=saving.get()
                    on_change=Callback::new(move |value: String| set_task_type.set(value))
                />
                <Select
                    id="task-product"
                    label="Sản phẩm"
                    value=product_id.get()
                    options=select_options(products.get(), "Chọn sản phẩm", product_label)
                    disabled=saving.get()
                    on_change=Callback::new(move |value: String| set_product_id.set(value))
                />
                <Input
                    id="task-quantity"
                    label="Số lượng yêu cầu"
                    type_="number"
                    value=quantity_requested.get()
                    placeholder="10"
                    disabled=saving.get()
                    on_input=Callback::new(move |value: String| set_quantity_requested.set(value))
                />
                <Select
                    id="task-status"
                    label="Trạng thái"
                    value=status.get()
                    options=TASK_STATUSES.iter().map(|value| {
                        (value.to_string(), shell::resource::status_label(value))
                    }).collect()
                    disabled=saving.get()
                    on_change=Callback::new(move |value: String| set_status.set(value))
                />
                <Input
                    id="task-priority"
                    label="Ưu tiên"
                    type_="number"
                    value=priority.get()
                    placeholder="0"
                    disabled=saving.get()
                    on_input=Callback::new(move |value: String| set_priority.set(value))
                />
                <Input
                    id="task-assignee"
                    label="Người làm (userId)"
                    value=assignee_id.get()
                    placeholder="Tùy chọn"
                    disabled=saving.get()
                    on_input=Callback::new(move |value: String| set_assignee_id.set(value))
                />
                <Select
                    id="task-source-bin"
                    label="Bin nguồn"
                    value=source_bin_id.get()
                    options=select_options(bins.get(), "Không chọn bin", bin_label)
                    disabled=saving.get()
                    on_change=Callback::new(move |value: String| set_source_bin_id.set(value))
                />
                <Select
                    id="task-target-bin"
                    label="Bin đích"
                    value=target_bin_id.get()
                    options=select_options(bins.get(), "Không chọn bin", bin_label)
                    disabled=saving.get()
                    on_change=Callback::new(move |value: String| set_target_bin_id.set(value))
                />
                <Select
                    id="task-wave"
                    label="Wave"
                    value=wave_id.get()
                    options=select_options(waves.get(), "Không gắn wave", wave_label)
                    disabled=saving.get()
                    on_change=Callback::new(move |value: String| set_wave_id.set(value))
                />
                {move || error.get().map(|message| view! {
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
pub fn Tasks() -> impl IntoView {
    let (items, set_items) = signal(None::<Vec<Value>>);
    let (error, set_error) = signal(None::<String>);
    let (loading, set_loading) = signal(true);
    let (reload, set_reload) = signal(0_u32);
    let (status, set_status) = signal(String::new());
    let (notice, set_notice) = signal(None::<String>);

    let (detail_open, set_detail_open) = signal(false);
    let (detail_loading, set_detail_loading) = signal(false);
    let (detail_error, set_detail_error) = signal(None::<String>);
    let (detail, set_detail) = signal(None::<Value>);
    let (detail_id, set_detail_id) = signal(String::new());

    Effect::new(move |_| {
        let _ = reload.get();
        let filter = status.get();
        set_loading.set(true);
        spawn_local(async move {
            let endpoint = if filter.is_empty() {
                "/tasks?limit=200".to_string()
            } else {
                format!("/tasks?status={filter}&limit=200")
            };
            match api::get(Portal::Warehouse, &endpoint).await {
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

    let bump = Callback::new(move |_: ()| {
        set_reload.update(|value| *value += 1);
        set_notice.set(Some("Đã cập nhật tác vụ.".to_string()));
    });
    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));

    let load_detail = Callback::new(move |id: String| {
        set_detail_id.set(id.clone());
        set_detail_open.set(true);
        set_detail_loading.set(true);
        set_detail_error.set(None);
        set_detail.set(None);
        spawn_local(async move {
            match api::get(Portal::Warehouse, &format!("/tasks/{id}")).await {
                Ok(value) => set_detail.set(Some(value)),
                Err(err) => set_detail_error.set(Some(err.message())),
            }
            set_detail_loading.set(false);
        });
    });

    let retry_detail = Callback::new(move |_: ()| {
        let id = detail_id.get_untracked();
        if id.is_empty() {
            return;
        }
        set_detail_loading.set(true);
        set_detail_error.set(None);
        set_detail.set(None);
        spawn_local(async move {
            match api::get(Portal::Warehouse, &format!("/tasks/{id}")).await {
                Ok(value) => set_detail.set(Some(value)),
                Err(err) => set_detail_error.set(Some(err.message())),
            }
            set_detail_loading.set(false);
        });
    });

    let can_create = auth::current(Portal::Warehouse).is_some_and(|s| s.allows("tasks:create"));

    view! {
        <PageBar
            eyebrow="KHO · SOẠN HÀNG"
            title="Tác vụ soạn hàng"
            description="Gán người làm và hoàn tất tác vụ; hoàn tất sẽ trừ tồn."
            actions=view! {
                {can_create.then(|| view! {
                    <TaskCreate on_done=Callback::new(move |_: ()| {
                        set_notice.set(Some("Đã tạo tác vụ.".to_string()));
                        set_reload.update(|value| *value += 1);
                    }) />
                })}
            }
            .into_any()
        />

        {move || notice.get().map(|message| view! {
            <div class="mb-3">
                <PartialBanner tone=StatusTone::Success>{message}</PartialBanner>
            </div>
        })}

        <div class="mb-3 flex flex-wrap gap-1.5">
            {STATUSES.iter().map(|(value, label)| {
                let value = (*value).to_string();
                let target = value.clone();
                view! {
                    <button
                        type="button"
                        class=move || if status.get() == value {
                            "h-9 rounded-[8px] bg-ink px-3.5 text-[13px] font-medium text-surface"
                        } else {
                            "h-9 rounded-[8px] border border-line px-3.5 text-[13px] text-ink-soft transition-colors hover:bg-surface-alt hover:text-ink"
                        }
                        on:click=move |_| set_status.set(target.clone())
                    >
                        {*label}
                    </button>
                }
            }).collect_view()}
        </div>

        <Panel title="Danh sách" label="TRONG CA">
            {move || {
                if loading.get() {
                    return view! { <LoadingRows columns=4 rows=4 /> }.into_any();
                }
                if let Some(message) = error.get() {
                    return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                }
                let Some(rows) = items.get() else {
                    return view! {
                        <PartialBanner tone=StatusTone::Info>"Chưa tải được tác vụ."</PartialBanner>
                    }
                    .into_any();
                };
                if rows.is_empty() {
                    return view! {
                        <EmptyState
                            title="Chưa có tác vụ"
                            description="Tạo tác vụ hoặc sinh wave để bắt đầu soạn hàng."
                        />
                    }
                    .into_any();
                }
                view! {
                    <ul class="divide-y divide-line border-y border-line">
                        {rows.into_iter().map(|row| view! {
                            <TaskRow row=row on_done=bump on_detail=load_detail />
                        }).collect_view()}
                    </ul>
                }
                .into_any()
            }}
        </Panel>

        <Drawer
            open=Signal::derive(move || detail_open.get())
            title="Chi tiết tác vụ"
            on_close=Callback::new(move |_: ()| set_detail_open.set(false))
        >
            {move || {
                if detail_loading.get() {
                    return view! { <LoadingRows columns=4 rows=6 /> }.into_any();
                }
                if let Some(message) = detail_error.get() {
                    return view! {
                        <ErrorState message=message on_retry=retry_detail />
                    }
                    .into_any();
                }
                let Some(row) = detail.get() else {
                    return view! {
                        <EmptyState
                            title="Chưa có dữ liệu tác vụ"
                            description="Chọn một tác vụ trong danh sách để xem chi tiết."
                        />
                    }
                    .into_any();
                };
                let id = text_of(&row, "id");
                let status_value = text_of(&row, "status");
                let task_type_value = text_of(&row, "taskType");
                let product = row.get("product");
                let product_label = product.map(|value| {
                    let sku = text_of(value, "sku");
                    let name = text_of(value, "name");
                    if !sku.is_empty() && !name.is_empty() {
                        format!("{sku} · {name}")
                    } else if !sku.is_empty() {
                        sku
                    } else if !name.is_empty() {
                        name
                    } else {
                        dash(&text_of(&row, "productId"))
                    }
                }).unwrap_or_else(|| dash(&text_of(&row, "productId")));
                let assignee = row.get("assignee").map(|value| {
                    let name = text_of(value, "fullName");
                    if name.is_empty() {
                        dash(&text_of(&row, "assigneeId"))
                    } else {
                        name
                    }
                }).unwrap_or_else(|| dash(&text_of(&row, "assigneeId")));
                let items = vec![
                    ("Mã tác vụ".to_string(), dash(&id)),
                    ("Loại tác vụ".to_string(), task_type_label(&task_type_value)),
                    (
                        "Trạng thái".to_string(),
                        shell::resource::status_label(&status_value),
                    ),
                    (
                        "Ưu tiên".to_string(),
                        int_of(&row, "priority").to_string(),
                    ),
                    ("Kho".to_string(), dash(&text_of(&row, "warehouseId"))),
                    ("Sản phẩm".to_string(), product_label),
                    ("Người làm".to_string(), assignee),
                    (
                        "Bin nguồn".to_string(),
                        dash(&text_of(&row, "sourceBinId")),
                    ),
                    (
                        "Bin đích".to_string(),
                        dash(&text_of(&row, "targetBinId")),
                    ),
                    (
                        "Số lượng yêu cầu".to_string(),
                        int_of(&row, "quantityRequested").to_string(),
                    ),
                    (
                        "Số lượng thực tế".to_string(),
                        row.get("quantityActual")
                            .and_then(Value::as_i64)
                            .map(|value| value.to_string())
                            .unwrap_or_else(|| "—".to_string()),
                    ),
                    ("Wave".to_string(), dash(&text_of(&row, "waveId"))),
                    (
                        "Tạo lúc".to_string(),
                        format_datetime(&text_of(&row, "createdAt")),
                    ),
                    (
                        "Cập nhật".to_string(),
                        format_datetime(&text_of(&row, "updatedAt")),
                    ),
                ];
                view! {
                    <div class="space-y-4">
                        <div class="flex items-center gap-2">
                            <StatusDot tone=status_tone(&status_value) />
                            <span class="font-mono text-[12px] text-ink">{id}</span>
                        </div>
                        <DefinitionList items=items />
                    </div>
                }
                .into_any()
            }}
        </Drawer>
    }
}
