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
    Button, ButtonVariant, Input, LoadingRows, PageBar, Panel, PartialBanner, StatusDot, StatusTone,
};

#[derive(Debug, Clone, PartialEq, Eq)]
enum Mode {
    Transfer,
    Adjust,
}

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

fn number_of(row: &Value, key: &str) -> i64 {
    row.get(key).and_then(Value::as_i64).unwrap_or(0)
}

#[component]
fn TransferForm(on_done: Callback<()>) -> impl IntoView {
    let (sku, set_sku) = signal(String::new());
    let (source, set_source) = signal(String::new());
    let (dest, set_dest) = signal(String::new());
    let (quantity, set_quantity) = signal(String::from("1"));
    let (reason, set_reason) = signal(String::new());
    let (busy, set_busy) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (done, set_done) = signal(None::<String>);

    let submit = Callback::new(move |_: ()| {
        if busy.get_untracked() {
            return;
        }
        let code = sku.get_untracked();
        let from = source.get_untracked();
        let to = dest.get_untracked();
        let Some(amount) = quantity
            .get_untracked()
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|value| *value >= 1)
        else {
            set_error.set(Some("Số lượng phải là số nguyên >= 1.".to_string()));
            return;
        };
        if code.trim().is_empty() || from.trim().is_empty() || to.trim().is_empty() {
            set_error.set(Some("Cần SKU, bin nguồn và bin đích.".to_string()));
            return;
        }
        if from.trim() == to.trim() {
            set_error.set(Some("Bin nguồn và bin đích phải khác nhau.".to_string()));
            return;
        }

        set_busy.set(true);
        set_error.set(None);
        set_done.set(None);
        spawn_local(async move {
            let body = json!({
                "barcode": code.trim(),
                "sourceBin": from.trim(),
                "destBin": to.trim(),
                "quantity": amount,
                "reason": reason.get_untracked().trim(),
            });
            match api::post(Portal::Warehouse, "/inventory/transfer", &body).await {
                Ok(value) => {
                    let moved = number_of(&value, "moved");
                    set_done.set(Some(if moved > 0 {
                        format!(
                            "Đã chuyển {moved} × {} từ {} sang {}.",
                            code.trim(),
                            from.trim(),
                            to.trim()
                        )
                    } else {
                        "Đã ghi yêu cầu chuyển kho.".to_string()
                    }));
                    set_sku.set(String::new());
                    set_source.set(String::new());
                    set_dest.set(String::new());
                    set_quantity.set(String::from("1"));
                    set_reason.set(String::new());
                    on_done.run(());
                }
                Err(err) => set_error.set(Some(err.message())),
            }
            set_busy.set(false);
        });
    });

    view! {
        <div class="space-y-3">
            <Input id="tr-sku" label="SKU hoặc barcode" value=sku.get() placeholder="978-0-87370-045-0"
                disabled=busy.get_untracked()
                on_input=Callback::new(move |value| set_sku.set(value)) />
            <Input id="tr-source" label="Bin nguồn" value=source.get() placeholder="BIN-WH-01-Z3-R1-1-1"
                disabled=busy.get_untracked()
                on_input=Callback::new(move |value| set_source.set(value)) />
            <Input id="tr-dest" label="Bin đích" value=dest.get() placeholder="BIN-WH-01-Z3-R1-1-2"
                disabled=busy.get_untracked()
                on_input=Callback::new(move |value| set_dest.set(value)) />
            <Input id="tr-qty" label="Số lượng" type_="number" value=quantity.get()
                disabled=busy.get_untracked()
                on_input=Callback::new(move |value| set_quantity.set(value)) />
            <Input id="tr-reason" label="Lý do" value=reason.get() placeholder="Dồn bin, sắp xếp lại"
                disabled=busy.get_untracked()
                on_input=Callback::new(move |value| set_reason.set(value)) />

            {move || error.get().map(|message| view! {
                <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
            })}
            {move || done.get().map(|message| view! {
                <PartialBanner tone=StatusTone::Success>{message}</PartialBanner>
            })}

            <Button variant=ButtonVariant::Primary disabled=busy.get_untracked() on_click=submit>
                {move || if busy.get() { "Đang chuyển…" } else { "Chuyển kho" }}
            </Button>
        </div>
    }
}

#[component]
fn AdjustForm(on_done: Callback<()>) -> impl IntoView {
    let (sku, set_sku) = signal(String::new());
    let (delta, set_delta) = signal(String::new());
    let (reason, set_reason) = signal(String::new());
    let (busy, set_busy) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (done, set_done) = signal(None::<String>);

    let submit = Callback::new(move |_: ()| {
        if busy.get_untracked() {
            return;
        }
        let code = sku.get_untracked();
        let raw = delta.get_untracked();
        let Some(change) = raw.trim().parse::<i64>().ok() else {
            set_error.set(Some(
                "Mức thay đổi phải là số nguyên (âm để giảm).".to_string(),
            ));
            return;
        };
        if change == 0 {
            set_error.set(Some("Mức thay đổi không được bằng 0.".to_string()));
            return;
        }
        if code.trim().is_empty() {
            set_error.set(Some("Nhập SKU.".to_string()));
            return;
        }
        let note = reason.get_untracked();
        if note.trim().is_empty() {
            set_error.set(Some("Điều chỉnh tồn bắt buộc có lý do.".to_string()));
            return;
        }

        set_busy.set(true);
        set_error.set(None);
        set_done.set(None);
        spawn_local(async move {
            let body = json!({
                "sku": code.trim(),
                "qtyChange": change,
                "reason": note.trim(),
            });
            match api::post(Portal::Warehouse, "/inventory/adjust", &body).await {
                Ok(value) => {
                    let balance = number_of(&value, "newBalance");
                    set_done.set(Some(format!(
                        "Đã điều chỉnh {change:+} × {} · tồn mới {balance}.",
                        code.trim()
                    )));
                    set_sku.set(String::new());
                    set_delta.set(String::new());
                    set_reason.set(String::new());
                    on_done.run(());
                }
                Err(err) => set_error.set(Some(err.message())),
            }
            set_busy.set(false);
        });
    });

    view! {
        <div class="space-y-3">
            <Input id="adj-sku" label="SKU" value=sku.get() placeholder="978-0-87370-045-0"
                disabled=busy.get_untracked()
                on_input=Callback::new(move |value| set_sku.set(value)) />
            <Input id="adj-delta" label="Mức thay đổi" type_="number" value=delta.get()
                placeholder="-3 hoặc 10" disabled=busy.get_untracked()
                on_input=Callback::new(move |value| set_delta.set(value)) />
            <Input id="adj-reason" label="Lý do (bắt buộc)" value=reason.get()
                placeholder="Hàng hỏng, sai số kiểm kê" disabled=busy.get_untracked()
                on_input=Callback::new(move |value| set_reason.set(value)) />

            {move || error.get().map(|message| view! {
                <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
            })}
            {move || done.get().map(|message| view! {
                <PartialBanner tone=StatusTone::Success>{message}</PartialBanner>
            })}

            <Button variant=ButtonVariant::Primary disabled=busy.get_untracked() on_click=submit>
                {move || if busy.get() { "Đang ghi…" } else { "Ghi điều chỉnh" }}
            </Button>
        </div>
    }
}

#[component]
pub fn StockOps() -> impl IntoView {
    let (mode, set_mode) = signal(Mode::Transfer);
    let (reload, set_reload) = signal(0_u32);
    let (history, set_history) = signal(None::<Vec<Value>>);
    let (loading, set_loading) = signal(true);

    Effect::new(move |_| {
        let _ = reload.get();
        set_loading.set(true);
        spawn_local(async move {
            if let Ok(value) = api::get(Portal::Warehouse, "/inventory/adjustments?limit=20").await
            {
                set_history.set(Some(rows_of(&value)));
            } else {
                set_history.set(Some(Vec::new()));
            }
            set_loading.set(false);
        });
    });

    let bump = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));
    // `POST /inventory/transfer` và `/inventory/adjust` đều đòi
    // `inventory:adjust` (`tenant_wms_ops.rs:182,1218`). Thiếu quyền thì chỉ
    // hiện sổ điều chỉnh, không vẽ form ghi.
    let can_adjust = auth::current(Portal::Warehouse).is_some_and(|s| s.allows("inventory:adjust"));

    view! {
        <PageBar
            eyebrow="KHO · THAO TÁC TỒN"
            title="Chuyển kho và điều chỉnh"
            description="Mỗi thao tác ghi vào sổ kho và cập nhật tồn ngay."
        />

        <div class="grid gap-4 lg:grid-cols-[1fr_1fr]">
            {can_adjust.then(|| view! {
            <Panel title="Thao tác" label="LÀM">
                <div class="mb-3 flex gap-1.5">
                    <button
                        type="button"
                        class=move || if mode.get() == Mode::Transfer {
                            "h-9 rounded-[8px] bg-ink px-3.5 text-[13px] font-medium text-surface"
                        } else {
                            "h-9 rounded-[8px] border border-line px-3.5 text-[13px] text-ink-soft transition-colors hover:bg-surface-alt hover:text-ink"
                        }
                        on:click=move |_| set_mode.set(Mode::Transfer)
                    >
                        "Chuyển kho"
                    </button>
                    <button
                        type="button"
                        class=move || if mode.get() == Mode::Adjust {
                            "h-9 rounded-[8px] bg-ink px-3.5 text-[13px] font-medium text-surface"
                        } else {
                            "h-9 rounded-[8px] border border-line px-3.5 text-[13px] text-ink-soft transition-colors hover:bg-surface-alt hover:text-ink"
                        }
                        on:click=move |_| set_mode.set(Mode::Adjust)
                    >
                        "Điều chỉnh"
                    </button>
                </div>

                {move || if mode.get() == Mode::Transfer {
                    view! { <TransferForm on_done=bump /> }.into_any()
                } else {
                    view! { <AdjustForm on_done=bump /> }.into_any()
                }}
            </Panel>
            })}

            <Panel title="Điều chỉnh gần đây" label="SỔ">
                {move || {
                    if loading.get() {
                        return view! { <LoadingRows columns=4 rows=3 /> }.into_any();
                    }
                    let Some(items) = history.get() else {
                        return view! {
                            <p class="py-4 text-[13px] text-ink-soft">"Không tải được sổ điều chỉnh."</p>
                        }
                        .into_any();
                    };
                    if items.is_empty() {
                        return view! {
                            <p class="py-4 text-[13px] text-ink-soft">
                                "Chưa có lần điều chỉnh nào."
                            </p>
                        }
                        .into_any();
                    }
                    view! {
                        <ul class="divide-y divide-line border-y border-line">
                            {items.into_iter().map(|row| {
                                let change = number_of(&row, "quantityChange");
                                let tone = if change < 0 { StatusTone::Danger } else { StatusTone::Success };
                                view! {
                                    <li class="flex items-center justify-between gap-3 py-3 text-[13px]">
                                        <span class="flex items-center gap-2">
                                            <StatusDot tone=tone />
                                            <span class="font-mono text-ink">{text_of(&row, "sku")}</span>
                                        </span>
                                        <span class="tabular-nums text-ink-soft">
                                            {format!("{change:+}")}
                                        </span>
                                        <span class="hidden font-mono text-[11px] text-ink-faint sm:block">
                                            {format_datetime(&text_of(&row, "createdAt"))}
                                        </span>
                                    </li>
                                }
                            }).collect_view()}
                        </ul>
                    }
                    .into_any()
                }}
            </Panel>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_accepts_envelope_and_array() {
        assert_eq!(rows_of(&json!({"data": [{"id": "a"}]})).len(), 1);
        assert_eq!(rows_of(&json!([{"id": "a"}])).len(), 1);
    }

    #[test]
    fn number_of_reads_int_and_defaults_zero() {
        assert_eq!(number_of(&json!({"newBalance": 12}), "newBalance"), 12);
        assert_eq!(number_of(&json!({}), "newBalance"), 0);
    }

    #[test]
    fn modes_are_distinct() {
        assert_ne!(Mode::Transfer, Mode::Adjust);
    }
}
