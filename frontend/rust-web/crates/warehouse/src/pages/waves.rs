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

//! Wave picking: danh sách, tạo wave và Drawer chi tiết `GET /waves/{id}`.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;

use shared::api;
use shared::auth::{self, Portal};
use shared::format::format_datetime;
use ui::{
    Column, DataTable, DefinitionList, Drawer, EmptyState, ErrorState, LoadingRows, PageBar, Panel,
    PartialBanner, StatusDot, StatusTone,
};

use crate::pages::util::{
    cell_mono, cell_number, cell_status, cell_text, dash, int_of, rows_of, status_tone, text_of,
};
use crate::pages::wms::GenerateWave;

const WAVE_STATUSES: &[(&str, &str)] = &[
    ("", "Tất cả"),
    ("ALLOCATING", "Đang cấp phát"),
    ("READY", "Sẵn sàng"),
];

fn wave_status_tone(status: &str) -> StatusTone {
    status_tone(status)
}

#[component]
pub fn WavesPage() -> impl IntoView {
    let (items, set_items) = signal(None::<Vec<Value>>);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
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
                "/waves?limit=200".to_string()
            } else {
                format!("/waves?status={filter}&limit=200")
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

    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));

    let load_detail = Callback::new(move |id: String| {
        set_detail_id.set(id.clone());
        set_detail_open.set(true);
        set_detail_loading.set(true);
        set_detail_error.set(None);
        set_detail.set(None);
        spawn_local(async move {
            match api::get(Portal::Warehouse, &format!("/waves/{id}")).await {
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
            match api::get(Portal::Warehouse, &format!("/waves/{id}")).await {
                Ok(value) => set_detail.set(Some(value)),
                Err(err) => set_detail_error.set(Some(err.message())),
            }
            set_detail_loading.set(false);
        });
    });

    let can_generate_wave =
        auth::current(Portal::Warehouse).is_some_and(|s| s.allows("tasks:create"));

    view! {
        <PageBar
            eyebrow="KHO · SOẠN HÀNG"
            title="Wave picking"
            description="Wave theo trạng thái soạn hàng; bấm một dòng để xem tác vụ."
        />

        // Thông báo tạo wave hiện cả ở nhánh không có `tasks:create` (mặc dù
        // nhánh đó không có form để phát sinh thông báo mới).
        {move || notice.get().map(|message| view! {
            <div class="mb-3">
                <PartialBanner tone=StatusTone::Success>{message}</PartialBanner>
            </div>
        })}

        {can_generate_wave.then(|| view! {
            <div class="mb-4 space-y-3 border-b border-line pb-4">
                <GenerateWave on_created=Callback::new(move |message: String| {
                    set_notice.set(Some(message));
                    set_reload.update(|value| *value += 1);
                }) />
            </div>
        })}

        <div class="mb-3 flex flex-wrap gap-1.5">
            {WAVE_STATUSES.iter().map(|(value, label)| {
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
                    return view! { <LoadingRows columns=5 rows=4 /> }.into_any();
                }
                if let Some(message) = error.get() {
                    return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                }
                let Some(rows) = items.get() else {
                    return view! {
                        <PartialBanner tone=StatusTone::Info>"Chưa tải được wave."</PartialBanner>
                    }
                    .into_any();
                };
                if rows.is_empty() {
                    return view! {
                        <EmptyState
                            title="Chưa có wave"
                            description="Sinh wave từ đơn đang chờ để bắt đầu soạn hàng."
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
                            cell_mono(text_of(row, "waveNumber")),
                            cell_text(warehouse),
                            cell_status(text_of(row, "status")),
                            cell_number(int_of(row, "totalOrders").to_string()),
                            cell_number(int_of(row, "totalItems").to_string()),
                            cell_text(format_datetime(&text_of(row, "createdAt"))),
                        ]
                    })
                    .collect();
                view! {
                    <DataTable
                        columns=vec![
                            Column::identity("Wave"),
                            Column::always("Kho"),
                            Column::always("Trạng thái"),
                            Column::num("Đơn"),
                            Column::num("Món"),
                            Column::from_lg("Lúc"),
                        ]
                        rows=table_rows
                        on_row_click=Callback::new(move |index: usize| {
                            let Some(rows) = items.get_untracked() else {
                                return;
                            };
                            let Some(row) = rows.get(index).cloned() else {
                                return;
                            };
                            load_detail.run(text_of(&row, "id"));
                        })
                    />
                    <p class="mt-3 text-[11px] text-ink-faint">
                        "Bấm một dòng để xem chi tiết wave và tác vụ trong wave."
                    </p>
                }
                .into_any()
            }}
        </Panel>

        <Drawer
            open=Signal::derive(move || detail_open.get())
            title="Chi tiết wave"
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
                            title="Chưa có dữ liệu wave"
                            description="Chọn một wave trong danh sách để xem chi tiết."
                        />
                    }
                    .into_any();
                };
                let status_value = text_of(&row, "status");
                let warehouse_name = row
                    .get("warehouse")
                    .and_then(|value| value.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let warehouse_label = if warehouse_name.is_empty() {
                    dash(&text_of(&row, "warehouseId"))
                } else {
                    warehouse_name
                };
                let info = vec![
                    (
                        "Mã wave".to_string(),
                        dash(&text_of(&row, "waveNumber")),
                    ),
                    ("Kho".to_string(), warehouse_label),
                    (
                        "Trạng thái".to_string(),
                        shell::resource::status_label(&status_value),
                    ),
                    (
                        "Tổng đơn".to_string(),
                        int_of(&row, "totalOrders").to_string(),
                    ),
                    (
                        "Tổng món".to_string(),
                        int_of(&row, "totalItems").to_string(),
                    ),
                    (
                        "Người tạo".to_string(),
                        dash(&text_of(&row, "createdBy")),
                    ),
                    (
                        "Tạo lúc".to_string(),
                        format_datetime(&text_of(&row, "createdAt")),
                    ),
                    (
                        "Cập nhật".to_string(),
                        format_datetime(&text_of(&row, "updatedAt")),
                    ),
                ];
                let tasks = row
                    .get("tasks")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let task_rows: Vec<Vec<ChildrenFn>> = tasks
                    .iter()
                    .map(|task| {
                        vec![
                            cell_mono(text_of(task, "id")),
                            cell_text(text_of(task, "taskType")),
                            cell_status(text_of(task, "status")),
                            cell_mono(dash(&text_of(task, "sourceBinId"))),
                            cell_mono(dash(&text_of(task, "targetBinId"))),
                            cell_mono(dash(&text_of(task, "productId"))),
                            cell_number(int_of(task, "quantityRequested").to_string()),
                            cell_text(format_datetime(&text_of(task, "createdAt"))),
                        ]
                    })
                    .collect();
                view! {
                    <div class="space-y-5">
                        <div class="flex items-center gap-2">
                            <StatusDot tone=wave_status_tone(&status_value) />
                            <span class="font-mono text-[12px] text-ink">
                                {text_of(&row, "waveNumber")}
                            </span>
                        </div>
                        <DefinitionList items=info />
                        <div>
                            <h3 class="mb-2 text-[13px] font-semibold text-ink">
                                "Tác vụ trong wave"
                            </h3>
                            {if tasks.is_empty() {
                                view! {
                                    <p class="py-3 text-[12px] text-ink-soft">
                                        "Wave chưa có tác vụ nào."
                                    </p>
                                }
                                .into_any()
                            } else {
                                view! {
                                    <DataTable
                                        columns=vec![
                                            Column::identity("Mã"),
                                            Column::always("Loại"),
                                            Column::always("Trạng thái"),
                                            Column::from_sm("Bin nguồn"),
                                            Column::from_sm("Bin đích"),
                                            Column::from_lg("Sản phẩm"),
                                            Column::num("Yêu cầu"),
                                            Column::from_xl("Lúc"),
                                        ]
                                        rows=task_rows
                                    />
                                }
                                .into_any()
                            }}
                        </div>
                    </div>
                }
                .into_any()
            }}
        </Drawer>
    }
}
