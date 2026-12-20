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
use shared::auth::Portal;
use shared::format::format_datetime;
use ui::{
    Button, ButtonSize, ButtonVariant, ErrorState, LoadingRows, PageBar, Panel, PartialBanner,
    Select, StatusDot, StatusTone,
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

fn opt_text_of(row: &Value, key: &str) -> Option<String> {
    row.get(key).and_then(Value::as_str).map(str::to_string)
}

fn nested_text_of<'a>(row: &'a Value, parent: &str, key: &str) -> Option<&'a str> {
    row.get(parent)
        .and_then(|value| value.get(key))
        .and_then(Value::as_str)
}

fn status_tone(status: &str) -> StatusTone {
    match status {
        "COMPLETED" => StatusTone::Success,
        "IN_PROGRESS" => StatusTone::Info,
        "PENDING" => StatusTone::Warning,
        _ => StatusTone::Neutral,
    }
}

fn status_label(status: &str) -> &'static str {
    match status {
        "PENDING" => "Chờ kiểm",
        "IN_PROGRESS" => "Đang kiểm",
        "COMPLETED" => "Hoàn tất",
        _ => "Phiên cũ",
    }
}

#[component]
fn CycleCountRow(row: Value, on_done: Callback<()>) -> impl IntoView {
    let id = text_of(&row, "id");
    let status = text_of(&row, "status");
    let (busy, set_busy) = signal(false);
    let (error, set_error) = signal(None::<String>);

    let start = {
        let id = id.clone();
        Callback::new(move |_: ()| {
            let id = id.clone();
            if busy.get_untracked() {
                return;
            }
            set_busy.set(true);
            set_error.set(None);
            spawn_local(async move {
                match api::patch(
                    Portal::Warehouse,
                    &format!("/inventory/cycle-counts/{id}/status"),
                    &json!({ "status": "IN_PROGRESS" }),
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

    let finish = {
        let id = id.clone();
        Callback::new(move |_: ()| {
            let id = id.clone();
            if busy.get_untracked() {
                return;
            }
            set_busy.set(true);
            set_error.set(None);
            spawn_local(async move {
                match api::patch(
                    Portal::Warehouse,
                    &format!("/inventory/cycle-counts/{id}/status"),
                    &json!({ "status": "COMPLETED" }),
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

    let warehouse = nested_text_of(&row, "warehouse", "code")
        .unwrap_or_default()
        .to_string();
    let creator = nested_text_of(&row, "creator", "fullName")
        .unwrap_or_default()
        .to_string();
    let scheduled = opt_text_of(&row, "scheduledAt")
        .map(|value| format_datetime(&value))
        .unwrap_or_else(|| "—".to_string());
    let created = format_datetime(&text_of(&row, "createdAt"));

    // Chuyển trạng thái phiên nhận một trong hai quyền (`tenant_wms_ops.rs:560`):
    // `inventory:receive` hoặc `inventory:adjust`. Thiếu quyền thì không vẽ nút.
    let can_write = shared::auth::current(Portal::Warehouse)
        .is_some_and(|s| s.allows("inventory:receive") || s.allows("inventory:adjust"));
    let action = if !can_write {
        view! { <span class="text-[12px] text-ink-faint">"Chỉ xem"</span> }.into_any()
    } else if status == "PENDING" {
        view! {
            <Button size=ButtonSize::Sm variant=ButtonVariant::Secondary
                disabled=busy.get_untracked()
                title="Chuyển phiên sang đang kiểm kê"
                on_click=start>
                {move || if busy.get() { "Đang chuyển…" } else { "Bắt đầu" }}
            </Button>
        }
        .into_any()
    } else if status == "IN_PROGRESS" {
        view! {
            <Button size=ButtonSize::Sm variant=ButtonVariant::Primary
                disabled=busy.get_untracked()
                title="Kết thúc phiên và ghi điều chỉnh"
                on_click=finish>
                {move || if busy.get() { "Đang chuyển…" } else { "Hoàn tất" }}
            </Button>
        }
        .into_any()
    } else if status == "COMPLETED" {
        view! {
            <span class="text-[12px] text-ink-soft">"Đã xong"</span>
        }
        .into_any()
    } else {
        view! {
            <span class="text-[12px] text-ink-faint">"Phiên cũ"</span>
        }
        .into_any()
    };

    view! {
        <div class="flex flex-wrap items-center justify-between gap-x-4 gap-y-1 border-b border-line last:border-b-0 px-4 py-2.5">
            <span class="min-w-0 flex-1 truncate text-[12px] font-medium text-ink">{warehouse}</span>
            <span class="flex shrink-0 items-center gap-1.5 text-[12px] text-ink">
                <StatusDot tone=status_tone(&status) />
                {status_label(&status)}
            </span>
            <span class="hidden min-w-0 flex-1 truncate text-[12px] text-ink sm:block">{creator}</span>
            <span class="hidden tabular-nums text-[12px] text-ink-soft lg:block">{scheduled}</span>
            <span class="tabular-nums text-[12px] text-ink-soft">{created}</span>
            <span class="flex flex-wrap items-center justify-end gap-2">
                {action}
                {move || error.get().map(|message| view! {
                    <span class="text-[11px] text-danger">{message}</span>
                })}
            </span>
        </div>
    }
}

#[component]
pub fn CycleCountPage() -> impl IntoView {
    let (items, set_items) = signal(None::<Vec<Value>>);
    let (warehouses, set_warehouses) = signal(Vec::<(String, String)>::new());
    let (error, set_error) = signal(None::<String>);
    let (loading, set_loading) = signal(true);
    let (reload, set_reload) = signal(0_u32);
    let (warehouse_id, set_warehouse_id) = signal(String::new());
    let (creating, set_creating) = signal(false);
    let (create_error, set_create_error) = signal(None::<String>);

    Effect::new(move |_| {
        let _ = reload.get();
        set_loading.set(true);
        spawn_local(async move {
            match api::get(Portal::Warehouse, "/inventory/cycle-counts?limit=50").await {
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

    // Nguồn chọn kho: suy từ `/inventory` (quyền `inventory:read`) chứ không
    // gọi `/warehouses` — route đó đòi `warehouses:read`, mà WAREHOUSE_STAFF
    // không có, nên trang kiểm kê của họ trước đây hiện băng 403 và ô chọn kho
    // rỗng. Mỗi dòng tồn kho đã kèm `warehouse{id, code, name}`.
    Effect::new(move |_| {
        let _ = reload.get();
        spawn_local(async move {
            if let Ok(value) = api::get(Portal::Warehouse, "/inventory?limit=200").await {
                let mut seen = std::collections::BTreeSet::new();
                let options = rows_of(&value)
                    .iter()
                    .filter_map(|row| {
                        let warehouse = row.get("warehouse")?;
                        let id = warehouse.get("id").and_then(Value::as_str)?;
                        if !seen.insert(id.to_string()) {
                            return None;
                        }
                        let code = warehouse
                            .get("code")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        let name = warehouse
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        Some((id.to_string(), format!("{code} · {name}")))
                    })
                    .collect::<Vec<(String, String)>>();
                set_warehouses.set(options);
            }
        });
    });

    let bump = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));
    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));
    let can_write = shared::auth::current(Portal::Warehouse)
        .is_some_and(|s| s.allows("inventory:receive") || s.allows("inventory:adjust"));

    let create = Callback::new(move |_: ()| {
        let id = warehouse_id.get_untracked();
        if id.trim().is_empty() {
            set_create_error.set(Some("Chọn kho trước khi tạo phiên kiểm kê.".to_string()));
            return;
        }
        if creating.get_untracked() {
            return;
        }
        set_creating.set(true);
        set_create_error.set(None);
        spawn_local(async move {
            match api::post(
                Portal::Warehouse,
                "/inventory/cycle-counts",
                &json!({ "warehouseId": id }),
            )
            .await
            {
                Ok(_) => {
                    set_warehouse_id.set(String::new());
                    set_reload.update(|value| *value += 1);
                }
                Err(err) => set_create_error.set(Some(err.message())),
            }
            set_creating.set(false);
        });
    });

    view! {
        <PageBar
            eyebrow="KHO · KIỂM KÊ"
            title="Kiểm kê định kỳ"
            description="Tạo phiên kiểm kê và chuyển trạng thái phiên."
        />

        <div class="grid gap-4 lg:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
            {can_write.then(|| view! {
                <Panel title="Tạo phiên" label="LÀM">
                    <div class="space-y-3">
                        <Select
                            id="cc-warehouse"
                            label="Kho"
                            value=warehouse_id.get()
                            options=warehouses.get_untracked()
                            disabled=creating.get_untracked()
                            on_change=Callback::new(move |value| {
                                set_warehouse_id.set(value);
                                set_create_error.set(None);
                            })
                        />
                        {move || create_error.get().map(|message| view! {
                            <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                        })}
                        <Button
                            variant=ButtonVariant::Primary
                            disabled=creating.get_untracked() || warehouse_id.get_untracked().is_empty()
                            title=if warehouse_id.get_untracked().is_empty() {
                                "Chọn kho trước khi tạo phiên kiểm kê"
                            } else {
                                "Tạo phiên kiểm kê cho kho đã chọn"
                            }
                            on_click=create
                        >
                            {move || if creating.get() { "Đang tạo…" } else { "Tạo phiên" }}
                        </Button>
                    </div>
                </Panel>
            })}

            <Panel title="Phiên kiểm kê" label="DANH SÁCH">
                {move || {
                    if loading.get() {
                        return view! { <LoadingRows columns=4 rows=3 /> }.into_any();
                    }
                    if let Some(message) = error.get() {
                        return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                    }
                    let rows = items.get().unwrap_or_default();
                    if rows.is_empty() {
                        return view! {
                            <p class="py-3 text-[12px] text-ink-soft">
                                "Chưa có phiên kiểm kê nào."
                            </p>
                        }
                        .into_any();
                    }
                    view! {
                        <div class="divide-y divide-line border-y border-line">
                            <div class="sticky top-0 flex items-center justify-between gap-x-4 border-b border-line bg-surface px-4 py-2.5 text-[10px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                <span class="min-w-0 flex-1">"Kho"</span>
                                <span class="shrink-0">"Trạng thái"</span>
                                <span class="hidden min-w-0 flex-1 sm:block">"Người tạo"</span>
                                <span class="hidden lg:block">"Lịch"</span>
                                <span>"Tạo lúc"</span>
                                <span class="shrink-0 text-right">"Hành động"</span>
                            </div>
                            {rows.into_iter().map(|row| view! {
                                <CycleCountRow row=row on_done=bump />
                            }).collect_view()}
                        </div>
                    }
                    .into_any()
                }}
            </Panel>
        </div>
    }
}
