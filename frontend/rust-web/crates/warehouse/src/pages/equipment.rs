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
use shared::auth::{self, Portal};
use shared::format::format_datetime;
use ui::{
    Button, ButtonSize, ButtonVariant, ErrorState, Input, LoadingRows, PageBar, Panel,
    PartialBanner, StatusDot, StatusTone,
};

fn text_of(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| value.as_array())
        .cloned()
        .unwrap_or_default()
}

/// `POST /inventory/ops/equipment/checkout` và `PATCH …/{id}/return` đòi
/// `ops:equipment` (`tenant_wms_ops.rs:1466,1498`). Thiếu quyền thì không vẽ
/// nút mượn/trả để vai trò chỉ đọc không bấm vào rồi nhận 403.
fn allows_equipment() -> bool {
    auth::current(Portal::Warehouse).is_some_and(|s| s.allows("ops:equipment"))
}

#[component]
fn CheckoutPanel(set_reload: WriteSignal<u32>) -> impl IntoView {
    let (code, set_code) = signal(String::new());
    let (busy, set_busy) = signal(false);
    let (notice, set_notice) = signal(None::<String>);
    let (error, set_error) = signal(None::<String>);

    let checkout = Callback::new(move |_: ()| {
        if busy.get_untracked() {
            return;
        }
        let value = code.get_untracked();
        if value.trim().is_empty() {
            set_error.set(Some("Nhập mã thiết bị.".to_string()));
            return;
        }
        set_busy.set(true);
        set_error.set(None);
        set_notice.set(None);
        spawn_local(async move {
            let body = json!({ "equipmentCode": value.trim() });
            match api::post(
                Portal::Warehouse,
                "/inventory/ops/equipment/checkout",
                &body,
            )
            .await
            {
                Ok(_) => {
                    set_code.set(String::new());
                    set_notice.set(Some(format!("Đã mượn {}", value.trim())));
                    set_reload.update(|value| *value += 1);
                }
                Err(err) => set_error.set(Some(err.message())),
            }
            set_busy.set(false);
        });
    });

    view! {
        <Panel title="Mượn thiết bị" label="LÀM">
            <div class="space-y-3">
                <div class="flex flex-wrap items-end gap-2">
                    <div class="min-w-[180px] flex-1">
                        <Input
                            id="equipment-code"
                            label="Mã thiết bị"
                            value=code.get()
                            placeholder="SCAN-01"
                            disabled=busy.get_untracked()
                            on_input=Callback::new(move |value| set_code.set(value))
                        />
                    </div>
                    {(allows_equipment()).then(|| view! {
                        <Button
                            variant=ButtonVariant::Primary
                            disabled=busy.get_untracked()
                            on_click=checkout
                        >
                            "Mượn"
                        </Button>
                    })}
                </div>

                {move || notice.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Success>{message}</PartialBanner>
                })}

                {move || error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}
            </div>
        </Panel>
    }
}

#[component]
fn BorrowedRow(
    row: Value,
    set_reload: WriteSignal<u32>,
    set_error: WriteSignal<Option<String>>,
) -> impl IntoView {
    let id = row
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let code = text_of(&row, "equipmentCode");
    let (busy, set_busy) = signal(false);

    let ret = Callback::new(move |_: ()| {
        if busy.get_untracked() {
            return;
        }
        set_busy.set(true);
        let id = id.clone();
        spawn_local(async move {
            match api::patch(
                Portal::Warehouse,
                &format!("/inventory/ops/equipment/{id}/return"),
                &json!({}),
            )
            .await
            {
                Ok(_) => set_reload.update(|value| *value += 1),
                Err(err) => set_error.set(Some(err.message())),
            }
            set_busy.set(false);
        });
    });

    let warehouse = row
        .get("warehouse")
        .and_then(|w| w.get("code"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    view! {
        <li class="flex items-center justify-between gap-3 py-2">
            <span class="flex items-center gap-2">
                <StatusDot tone=StatusTone::Warning />
                <span class="font-mono text-[12px] text-ink">{code}</span>
            </span>
            <span class="text-[11px] text-ink-faint">
                {warehouse}
            </span>
            <span class="text-[11px] text-ink-faint">
                {format_datetime(&text_of(&row, "checkedOutAt"))}
            </span>
            {(allows_equipment()).then(|| view! {
                <Button
                    size=ButtonSize::Sm
                    variant=ButtonVariant::Secondary
                    disabled=busy.get()
                    on_click=ret
                >
                    "Trả"
                </Button>
            })}
        </li>
    }
}

#[component]
fn BorrowedPanel(
    logs: ReadSignal<Option<Vec<Value>>>,
    loading: ReadSignal<bool>,
    error: ReadSignal<Option<String>>,
    set_reload: WriteSignal<u32>,
) -> impl IntoView {
    let (action_error, set_error) = signal(None::<String>);
    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));

    view! {
        <Panel title="Đang mượn" label="CHƯA TRẢ">
            <div class="space-y-3">
                {move || action_error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}

                {move || {
                    if loading.get() {
                        return view! { <LoadingRows columns=3 rows=3 /> }.into_any();
                    }
                    if let Some(message) = error.get() {
                        return view! {
                            <ErrorState
                                message=message
                                on_retry=retry
                            />
                        }
                        .into_any();
                    }
                    let items = logs
                        .get()
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|row| row.get("status").and_then(Value::as_str) == Some("OUT"))
                        .collect::<Vec<_>>();
                    if items.is_empty() {
                        return view! {
                            <p class="text-[12px] text-ink-soft">
                                "Không có thiết bị nào đang mượn."
                            </p>
                        }
                        .into_any();
                    }
                    view! {
                        <ul class="divide-y divide-line border-y border-line">
                            {items
                                .into_iter()
                                .map(|row| {
                                    view! { <BorrowedRow row=row set_reload=set_reload set_error=set_error /> }
                                })
                                .collect_view()}
                        </ul>
                    }
                    .into_any()
                }}
            </div>
        </Panel>
    }
}

#[component]
fn LogPanel(
    logs: ReadSignal<Option<Vec<Value>>>,
    loading: ReadSignal<bool>,
    error: ReadSignal<Option<String>>,
    set_reload: WriteSignal<u32>,
) -> impl IntoView {
    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));

    view! {
        <Panel title="Nhật ký" label="GẦN ĐÂY">
            <div class="space-y-3">
                {move || {
                    if loading.get() {
                        return view! { <LoadingRows columns=3 rows=3 /> }.into_any();
                    }
                    if let Some(message) = error.get() {
                        return view! {
                            <ErrorState
                                message=message
                                on_retry=retry
                            />
                        }
                        .into_any();
                    }
                    let items = logs.get().unwrap_or_default();
                    if items.is_empty() {
                        return view! {
                            <p class="text-[12px] text-ink-soft">
                                "Chưa có lần mượn thiết bị nào."
                            </p>
                        }
                        .into_any();
                    }
                    view! {
                        <ul class="divide-y divide-line border-y border-line">
                            {items.into_iter().map(|row| {
                                let tone = if text_of(&row, "status") == "RETURNED" {
                                    StatusTone::Neutral
                                } else {
                                    StatusTone::Warning
                                };
                                let returned = row
                                    .get("returnedAt")
                                    .and_then(Value::as_str)
                                    .map(format_datetime)
                                    .unwrap_or_else(|| "—".to_string());
                                view! {
                                    <li class="flex items-center justify-between gap-3 py-2">
                                        <span class="flex items-center gap-2">
                                            <StatusDot tone=tone />
                                            <span class="font-mono text-[12px] text-ink">
                                                {text_of(&row, "equipmentCode")}
                                            </span>
                                        </span>
                                        <span class={tone.text_class()}>
                                            {text_of(&row, "status")}
                                        </span>
                                        <span class="text-[11px] text-ink-faint">
                                            {format_datetime(&text_of(&row, "checkedOutAt"))}
                                        </span>
                                        <span class="text-[11px] text-ink-faint">
                                            {returned}
                                        </span>
                                    </li>
                                }
                            }).collect_view()}
                        </ul>
                    }
                    .into_any()
                }}
            </div>
        </Panel>
    }
}

#[component]
pub fn EquipmentPage() -> impl IntoView {
    let (logs, set_logs) = signal(None::<Vec<Value>>);
    let (error, set_error) = signal(None::<String>);
    let (loading, set_loading) = signal(true);
    let (reload, set_reload) = signal(0_u32);

    Effect::new(move |_| {
        let _ = reload.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Warehouse, "/inventory/ops/equipment/logs").await {
                Ok(value) => {
                    set_logs.set(Some(rows_of(&value)));
                    set_error.set(None);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_logs.set(None);
                }
            }
            set_loading.set(false);
        });
    });

    view! {
        <PageBar
            eyebrow="KHO · THIẾT BỊ"
            title="Thiết bị kho"
            description="Mượn và trả thiết bị quét theo mã."
        />
        <CheckoutPanel set_reload=set_reload />
        <BorrowedPanel logs=logs loading=loading error=error set_reload=set_reload />
        <LogPanel logs=logs loading=loading error=error set_reload=set_reload />
    }
}
