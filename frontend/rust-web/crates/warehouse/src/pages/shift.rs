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
    Button, ButtonVariant, ErrorState, Input, LoadingRows, PageBar, Panel, PartialBanner,
    StatusDot, StatusTone,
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

#[component]
fn ShiftPanel(reload: ReadSignal<u32>, set_reload: WriteSignal<u32>) -> impl IntoView {
    let (open_id, set_open_id) = signal(None::<String>);
    let (open_since, set_open_since) = signal(String::new());
    let (warehouse, set_warehouse) = signal(String::new());
    let (error, set_error) = signal(None::<String>);
    let (busy, set_busy) = signal(false);
    let (checking, set_checking) = signal(true);

    // Đọc ca đang mở từ backend: nếu chỉ dựa vào state sau khi bấm "Mở ca" thì
    // tải lại trang sẽ mất ca đang mở và người dùng mở trùng ca.
    Effect::new(move |_| {
        let _ = reload.get();
        set_checking.set(true);
        spawn_local(async move {
            match api::get(Portal::Warehouse, "/inventory/ops/shift/current").await {
                Ok(value) if value.is_object() => {
                    set_open_id.set(Some(text_of(&value, "id")));
                    set_open_since.set(text_of(&value, "shiftStart"));
                }
                Ok(_) => {
                    set_open_id.set(None);
                    set_open_since.set(String::new());
                }
                // 403/404 ở đây không phải lỗi của người dùng: chỉ là chưa đọc
                // được trạng thái ca, vẫn cho mở ca mới.
                Err(_) => {
                    set_open_id.set(None);
                    set_open_since.set(String::new());
                }
            }
            set_checking.set(false);
        });
    });

    let start = Callback::new(move |_: ()| {
        if busy.get_untracked() {
            return;
        }
        set_busy.set(true);
        set_error.set(None);
        let code = warehouse.get_untracked();
        spawn_local(async move {
            let body = json!({ "warehouseId": code.trim() });
            match api::post(Portal::Warehouse, "/inventory/ops/shift/start", &body).await {
                Ok(value) => {
                    set_open_id.set(Some(text_of(&value, "id")));
                    set_open_since.set(text_of(&value, "shiftStart"));
                    set_reload.update(|value| *value += 1);
                }
                Err(err) => set_error.set(Some(err.message())),
            }
            set_busy.set(false);
        });
    });

    let end = Callback::new(move |_: ()| {
        let Some(id) = open_id.get_untracked() else {
            set_error.set(Some("Chưa có ca đang mở để đóng.".to_string()));
            return;
        };
        if busy.get_untracked() {
            return;
        }
        set_busy.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::patch(
                Portal::Warehouse,
                &format!("/inventory/ops/shift/{id}/end"),
                &json!({}),
            )
            .await
            {
                Ok(_) => {
                    set_open_id.set(None);
                    set_open_since.set(String::new());
                    set_reload.update(|value| *value += 1);
                }
                Err(err) => set_error.set(Some(err.message())),
            }
            set_busy.set(false);
        });
    });

    // `POST /inventory/ops/shift/start` và `PATCH …/{id}/end` đòi `ops:shift`
    // (`tenant_wms_ops.rs:1841,1879`). Thiếu quyền thì không vẽ nút mở/đóng ca.
    let can_shift = auth::current(Portal::Warehouse).is_some_and(|s| s.allows("ops:shift"));

    view! {
        <div class="mt-5 max-w-2xl">
        <Panel title="Mở hoặc đóng ca" label="LÀM">
            <div class="sl-stagger space-y-4">
                <Input
                    id="shift-warehouse"
                    label="Mã kho"
                    value=warehouse.get()
                    placeholder="WH-HCM"
                    disabled=busy.get_untracked()
                    on_input=Callback::new(move |value| set_warehouse.set(value))
                />

                {move || error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}

                <div class="flex flex-wrap gap-2">
                    // `Button` nhận `disabled: bool` thường, nên phải đặt trong
                    // closure reactive: đọc `get_untracked()` ngay trong `view!`
                    // tĩnh chỉ chạy một lần lúc mount (lúc `checking` còn `true`)
                    // và khoá nút vĩnh viễn.
                    {move || {
                        let has_open = open_id.get().is_some();
                        let pending = checking.get();
                        let locked = busy.get();
                        can_shift.then(|| view! {
                            <Button
                                variant=ButtonVariant::Primary
                                disabled=locked || pending || has_open
                                title=if pending {
                                    "Đang kiểm tra ca đang mở".to_string()
                                } else if has_open {
                                    "Đang có ca mở — đóng ca này trước".to_string()
                                } else {
                                    "Mở một ca mới cho kho".to_string()
                                }
                                on_click=start
                            >
                                "Mở ca"
                            </Button>
                            <Button
                                variant=ButtonVariant::Secondary
                                disabled=locked || pending || !has_open
                                title=if pending {
                                    "Đang kiểm tra ca đang mở".to_string()
                                } else if !has_open {
                                    "Chưa có ca nào đang mở để đóng".to_string()
                                } else {
                                    "Đóng ca đang mở".to_string()
                                }
                                on_click=end
                            >
                                "Đóng ca"
                            </Button>
                        })
                    }}
                </div>

                <p class="text-[11px] text-ink-faint">
                    {move || {
                        if checking.get() {
                            return "Đang kiểm tra ca đang mở…".to_string();
                        }
                        match open_id.get() {
                            Some(_) if !open_since.get().is_empty() => format!(
                                "Ca đang mở từ {}.",
                                format_datetime(&open_since.get())
                            ),
                            Some(_) => "Bạn đang có ca mở.".to_string(),
                            None => "Chưa có ca nào đang mở.".to_string(),
                        }
                    }}
                </p>
                <span class="sr-only">{move || reload.get()}</span>
            </div>
        </Panel>
        </div>
    }
}

#[component]
fn EquipmentPanel() -> impl IntoView {
    let (logs, set_logs) = signal(None::<Vec<Value>>);
    let (error, set_error) = signal(None::<String>);
    let (loading, set_loading) = signal(true);
    let (reload, set_reload) = signal(0_u32);
    let (code, set_code) = signal(String::new());
    let (busy, set_busy) = signal(false);

    Effect::new(move |_| {
        let _ = reload.get();
        set_loading.set(true);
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
                    set_reload.update(|value| *value += 1);
                }
                Err(err) => set_error.set(Some(err.message())),
            }
            set_busy.set(false);
        });
    });

    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));

    view! {
        <div class="mt-5 max-w-2xl">
        <Panel title="Thiết bị quét" label="MƯỢN / TRẢ">
            <div class="sl-stagger space-y-4">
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
                    {auth::current(Portal::Warehouse)
                        .is_some_and(|s| s.allows("ops:equipment"))
                        .then(|| view! {
                            <Button
                                variant=ButtonVariant::Primary
                                disabled=busy.get_untracked()
                                on_click=checkout
                            >
                                "Mượn"
                            </Button>
                        })}
                </div>

                {move || error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}

                {move || {
                    if loading.get() {
                        return view! { <LoadingRows columns=3 rows=2 /> }.into_any();
                    }
                    let Some(items) = logs.get() else {
                        return view! {
                            <ErrorState message="Không tải được nhật ký thiết bị".to_string() on_retry=retry />
                        }
                        .into_any();
                    };
                    if items.is_empty() {
                        return view! {
                            <p class="text-[12px] text-ink-soft">
                                "Chưa có lần mượn thiết bị nào. Nhập mã và bấm Mượn."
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
                                view! {
                                    <li class="flex items-center justify-between gap-3 py-2">
                                        <span class="flex items-center gap-2">
                                            <StatusDot tone=tone />
                                            <span class="font-mono text-[12px] text-ink">
                                                {text_of(&row, "equipmentCode")}
                                            </span>
                                        </span>
                                        <span class="text-[11px] text-ink-faint">
                                            {format_datetime(&text_of(&row, "checkedOutAt"))}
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
        </div>
    }
}

#[component]
pub fn Ops(#[prop(into)] path: String) -> impl IntoView {
    let (reload, set_reload) = signal(0_u32);
    let shift = path != "/ops/equipment";

    view! {
        <PageBar
            eyebrow="KHO · CA"
            title=if shift { "Ca làm việc" } else { "Thiết bị kho" }
            description="Mở ca, đóng ca và mượn trả thiết bị quét."
        />

        {move || if shift {
            view! { <ShiftPanel reload=reload set_reload=set_reload /> }.into_any()
        } else {
            view! { <EquipmentPanel /> }.into_any()
        }}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_accepts_envelope_and_array() {
        let envelope = json!({ "data": [{ "id": "a" }] });
        assert_eq!(rows_of(&envelope).len(), 1);
        let array = json!([{ "id": "a" }, { "id": "b" }]);
        assert_eq!(rows_of(&array).len(), 2);
    }

    #[test]
    fn text_of_missing_key_is_empty() {
        let row = json!({ "equipmentCode": "SCAN-01" });
        assert_eq!(text_of(&row, "equipmentCode"), "SCAN-01");
        assert_eq!(text_of(&row, "missing"), "");
    }
}
