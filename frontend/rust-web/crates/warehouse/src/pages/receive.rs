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
use shared::format::format_number;
use ui::{
    Button, ButtonVariant, Input, LoadingRows, PageBar, Panel, PartialBanner, StatusDot, StatusTone,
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

/// Gợi ý một bin để cất hàng. Backend trả `binCode`, `availableWeightKg`,
/// `remainingVolume`, `sufficient`.
#[derive(Debug, Clone, Default)]
struct Suggestion {
    bin_code: String,
    bin_id: String,
    warehouse_id: String,
    warehouse_code: String,
    zone: String,
    available_weight_kg: f64,
    remaining_volume: f64,
    sufficient: bool,
    reason: String,
}

fn suggestion_of(value: &Value) -> Suggestion {
    Suggestion {
        bin_code: text_of(value, "binCode"),
        bin_id: value
            .get("bin")
            .and_then(|bin| bin.get("id"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        warehouse_id: value
            .get("warehouse")
            .and_then(|warehouse| warehouse.get("id"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        warehouse_code: text_of(value, "warehouseCode"),
        zone: text_of(value, "zone"),
        available_weight_kg: value
            .get("availableWeightKg")
            .and_then(Value::as_f64)
            .unwrap_or(0.0),
        remaining_volume: value
            .get("remainingVolume")
            .and_then(Value::as_f64)
            .unwrap_or(0.0),
        sufficient: value
            .get("sufficient")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        reason: text_of(value, "reason"),
    }
}

#[component]
pub fn Receive() -> impl IntoView {
    let (sku, set_sku) = signal(String::new());
    let (quantity, set_quantity) = signal(String::from("1"));
    let (reason, set_reason) = signal(String::new());
    let (suggestion, set_suggestion) = signal(None::<Suggestion>);
    let (searching, set_searching) = signal(false);
    let (saving, set_saving) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (done, set_done) = signal(None::<String>);
    let (recent, set_recent) = signal(None::<Vec<Value>>);

    let load_recent = move || {
        spawn_local(async move {
            if let Ok(value) = api::get(Portal::Warehouse, "/inventory/ledger?limit=10").await {
                set_recent.set(Some(rows_of(&value)));
            }
        });
    };
    load_recent();

    let qty = move || {
        quantity
            .get_untracked()
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|value| *value >= 1)
    };

    let suggest = Callback::new(move |_: ()| {
        if searching.get_untracked() {
            return;
        }
        let code = sku.get_untracked();
        if code.trim().is_empty() {
            set_error.set(Some("Nhập SKU trước khi xin gợi ý vị trí.".to_string()));
            return;
        }
        let Some(amount) = qty() else {
            set_error.set(Some("Số lượng phải là số nguyên >= 1.".to_string()));
            return;
        };

        set_searching.set(true);
        set_error.set(None);
        set_done.set(None);
        set_suggestion.set(None);
        spawn_local(async move {
            let body = json!({ "sku": code.trim(), "quantity": amount });
            match api::post(Portal::Warehouse, "/inventory/putaway-suggestion", &body).await {
                Ok(value) => {
                    let parsed = suggestion_of(&value);
                    if parsed.bin_code.is_empty() {
                        set_error.set(Some(if parsed.reason.is_empty() {
                            "Không tìm được vị trí cất phù hợp.".to_string()
                        } else {
                            parsed.reason.clone()
                        }));
                    } else {
                        set_suggestion.set(Some(parsed));
                    }
                }
                Err(err) => set_error.set(Some(err.message())),
            }
            set_searching.set(false);
        });
    });

    let receive = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let code = sku.get_untracked();
        let Some(amount) = qty() else {
            set_error.set(Some("Số lượng phải là số nguyên >= 1.".to_string()));
            return;
        };
        if code.trim().is_empty() {
            set_error.set(Some("Nhập SKU.".to_string()));
            return;
        }
        let Some(target) = suggestion.get_untracked() else {
            set_error.set(Some("Bấm Gợi ý vị trí trước để chọn bin.".to_string()));
            return;
        };

        set_saving.set(true);
        set_error.set(None);
        spawn_local(async move {
            let body = json!({
                "sku": code.trim(),
                "quantity": amount,
                "binBarcode": target.bin_code,
                "binId": target.bin_id,
                "warehouseId": target.warehouse_id,
                "reason": reason.get_untracked().trim(),
            });
            match api::post(Portal::Warehouse, "/inventory/receive", &body).await {
                Ok(_) => {
                    set_done.set(Some(format!(
                        "Đã nhận {amount} × {} vào bin {}.",
                        code.trim(),
                        target.bin_code
                    )));
                    set_suggestion.set(None);
                    set_sku.set(String::new());
                    set_quantity.set(String::from("1"));
                    set_reason.set(String::new());
                    if let Ok(value) =
                        api::get(Portal::Warehouse, "/inventory/ledger?limit=10").await
                    {
                        set_recent.set(Some(rows_of(&value)));
                    }
                }
                Err(err) => set_error.set(Some(err.message())),
            }
            set_saving.set(false);
        });
    });

    // `POST /inventory/receive` nhận một trong hai quyền `inventory:receive`
    // hoặc `inventory:adjust` (`tenant_wms_ops.rs:1035`). Thiếu quyền thì chỉ
    // hiện nhật ký nhập gần đây, không vẽ form ghi.
    let can_receive = auth::current(Portal::Warehouse)
        .is_some_and(|s| s.allows("inventory:receive") || s.allows("inventory:adjust"));

    view! {
        <PageBar
            eyebrow="KHO · NHẬN HÀNG"
            title="Nhận hàng vào bin"
            description="Nhập SKU và số lượng, xin gợi ý vị trí, rồi xác nhận nhận hàng."
        />

        <div class="grid gap-4 lg:grid-cols-[1fr_1fr]">
            {can_receive.then(|| view! {
            <Panel title="Lô hàng nhận" label="LÀM">
                <div class="space-y-3">
                    <Input
                        id="receive-sku"
                        label="SKU"
                        value=sku.get()
                        placeholder="978-0-87370-045-0"
                        disabled=saving.get_untracked()
                        on_input=Callback::new(move |value| {
                            set_sku.set(value);
                            set_suggestion.set(None);
                        })
                    />
                    <Input
                        id="receive-quantity"
                        label="Số lượng"
                        type_="number"
                        value=quantity.get()
                        placeholder="1"
                        disabled=saving.get_untracked()
                        on_input=Callback::new(move |value| set_quantity.set(value))
                    />
                    <Input
                        id="receive-reason"
                        label="Ghi chú (tuỳ chọn)"
                        value=reason.get()
                        placeholder="Lô nhập từ nhà cung cấp"
                        disabled=saving.get_untracked()
                        on_input=Callback::new(move |value| set_reason.set(value))
                    />

                    {move || error.get().map(|message| view! {
                        <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                    })}
                    {move || done.get().map(|message| view! {
                        <PartialBanner tone=StatusTone::Success>{message}</PartialBanner>
                    })}

                    <div class="flex flex-wrap gap-2">
                        <Button
                            variant=ButtonVariant::Secondary
                            disabled=searching.get_untracked()
                            on_click=suggest
                        >
                            {move || if searching.get() { "Đang tìm…" } else { "Gợi ý vị trí" }}
                        </Button>
                        <Button
                            variant=ButtonVariant::Primary
                            disabled=saving.get_untracked() || suggestion.get_untracked().is_none()
                            on_click=receive
                        >
                            {move || if saving.get() { "Đang ghi…" } else { "Xác nhận nhận hàng" }}
                        </Button>
                    </div>
                </div>
            </Panel>

            <Panel title="Vị trí đề xuất" label="GỢI Ý">
                {move || match suggestion.get() {
                    None => view! {
                        <p class="py-3 text-[12px] text-ink-soft">
                            "Chưa có gợi ý. Nhập SKU và số lượng rồi bấm Gợi ý vị trí."
                        </p>
                    }
                    .into_any(),
                    Some(target) => view! {
                        <div class="space-y-2 border-y border-line py-3 text-[12px]">
                            <p class="flex items-center gap-2">
                                <StatusDot tone=if target.sufficient { StatusTone::Success } else { StatusTone::Warning } />
                                <span class="font-mono text-[13px] font-semibold text-ink">
                                    {target.bin_code.clone()}
                                </span>
                            </p>
                            <p class="text-ink-soft">
                                {format!(
                                    "Kho {} · khu {}",
                                    target.warehouse_code,
                                    if target.zone.is_empty() { "—" } else { &target.zone },
                                )}
                            </p>
                            <p class="tabular-nums text-ink-soft">
                                {format!(
                                    "Còn {} kg · {} cbm",
                                    format_number(target.available_weight_kg),
                                    format_number(target.remaining_volume),
                                )}
                            </p>
                            {(!target.sufficient).then(|| view! {
                                <PartialBanner tone=StatusTone::Warning>
                                    "Bin này có thể không đủ chỗ cho số lượng đã nhập."
                                </PartialBanner>
                            })}
                        </div>
                    }
                    .into_any(),
                }}
            </Panel>
            })}
        </div>

        <div class="mt-4">
            <Panel title="Nhập gần đây" label="NHẬT KÝ">
                {move || match recent.get() {
                    None => view! { <LoadingRows columns=4 rows=3 /> }.into_any(),
                    Some(items) if items.is_empty() => view! {
                        <p class="py-3 text-[12px] text-ink-soft">
                            "Chưa có lần nhập kho nào. Lần nhận đầu tiên sẽ hiện ở đây."
                        </p>
                    }
                    .into_any(),
                    Some(items) => view! {
                        <ul class="divide-y divide-line border-y border-line">
                            {items.into_iter().map(|row| view! {
                                <li class="flex items-center justify-between gap-3 py-2 text-[12px]">
                                    <span class="font-mono text-ink">
                                        {text_of(&row, "inventory.product.sku")}
                                    </span>
                                    <span class="tabular-nums text-ink-soft">
                                        {format!("{:+}", row.get("quantityChange").and_then(Value::as_i64).unwrap_or(0))}
                                    </span>
                                </li>
                            }).collect_view()}
                        </ul>
                    }
                    .into_any(),
                }}
            </Panel>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestion_reads_nested_bin_and_warehouse() {
        let value = json!({
            "binCode": "BIN-01",
            "bin": { "id": "b1" },
            "warehouse": { "id": "w1" },
            "warehouseCode": "WH-01",
            "zone": "Z1",
            "availableWeightKg": 900.0,
            "remainingVolume": 1.2,
            "sufficient": true
        });
        let target = suggestion_of(&value);
        assert_eq!(target.bin_code, "BIN-01");
        assert_eq!(target.bin_id, "b1");
        assert_eq!(target.warehouse_id, "w1");
        assert!(target.sufficient);
    }

    #[test]
    fn rows_accepts_envelope_and_array() {
        assert_eq!(rows_of(&json!({"data": [{"id": "a"}]})).len(), 1);
        assert_eq!(rows_of(&json!([{"id": "a"}, {"id": "b"}])).len(), 2);
    }
}
