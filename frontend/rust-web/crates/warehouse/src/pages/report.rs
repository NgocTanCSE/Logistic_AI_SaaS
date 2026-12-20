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
use serde_json::Value;

use shared::api;
use shared::auth::Portal;
use shared::format::{format_datetime, format_number};
use ui::{ErrorState, LoadingRows, PageBar, Panel, Stat, StatRow};

#[derive(Debug, Clone, Default)]
struct Report {
    records: i64,
    total_skus: i64,
    out_of_stock: i64,
    warehouses: i64,
    ledger: Vec<Value>,
    alerts: Vec<Value>,
}

fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| value.as_array())
        .cloned()
        .unwrap_or_default()
}

fn field_int(row: &Value, key: &str) -> i64 {
    row.get(key).and_then(Value::as_i64).unwrap_or(0)
}

fn field_text(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn product_text(row: &Value, key: &str) -> String {
    row.get("inventory")
        .and_then(|item| item.get("product"))
        .and_then(|product| product.get(key))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

async fn load() -> Result<Report, String> {
    let summary = api::get(Portal::Warehouse, "/inventory/summary")
        .await
        .map_err(|error| error.message())?;
    let ledger = api::get(Portal::Warehouse, "/inventory/ledger?limit=50")
        .await
        .map_err(|error| error.message())?;
    let alerts = api::get(Portal::Warehouse, "/inventory/stock-alerts")
        .await
        .map_err(|error| error.message())?;

    Ok(Report {
        records: field_int(&summary, "inventoryRecords"),
        total_skus: field_int(&summary, "totalSkus"),
        out_of_stock: field_int(&summary, "outOfStockSkus"),
        warehouses: field_int(&summary, "warehouses"),
        ledger: rows_of(&ledger),
        alerts: rows_of(&alerts),
    })
}

#[component]
pub fn ReportPage() -> impl IntoView {
    let (report, set_report) = signal(None::<Report>);
    let (error, set_error) = signal(None::<String>);
    let (loading, set_loading) = signal(true);
    let (reload, set_reload) = signal(0_u32);

    Effect::new(move |_| {
        let _ = reload.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match load().await {
                Ok(value) => {
                    set_report.set(Some(value));
                    set_error.set(None);
                }
                Err(message) => {
                    set_error.set(Some(message));
                    set_report.set(None);
                }
            }
            set_loading.set(false);
        });
    });

    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));

    view! {
        <PageBar
            eyebrow="KHO · BÁO CÁO"
            title="Báo cáo kho"
            description="Tồn kho, biến động và SKU dưới định mức."
        />

        {move || {
            if loading.get() {
                return view! { <LoadingRows columns=4 rows=3 /> }.into_any();
            }
            if let Some(message) = error.get() {
                return view! {
                    <ErrorState message=message on_retry=retry />
                }
                .into_any();
            }
            let Some(value) = report.get() else {
                return view! { <LoadingRows columns=4 rows=3 /> }.into_any();
            };

            let stats = vec![
                Stat::new("Bản ghi tồn", format_number(value.records as f64)),
                Stat::new("SKU đang quản lý", format_number(value.total_skus as f64)),
                Stat::new("SKU đã hết", format_number(value.out_of_stock as f64)),
                Stat::new("Kho hoạt động", format_number(value.warehouses as f64)),
            ];

            let ledger_view = if value.ledger.is_empty() {
                view! {
                    <p class="py-3 text-[12px] text-ink-soft">
                        "Chưa có biến động nào."
                    </p>
                }
                .into_any()
            } else {
                view! {
                    <table class="w-full text-[13px]">
                        <thead>
                            <tr>
                                <th class="sticky top-0 border-b border-line-strong bg-surface py-2.5 text-left text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                    "SKU"
                                </th>
                                <th class="sticky top-0 border-b border-line-strong bg-surface py-2.5 text-left text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                    "Sản phẩm"
                                </th>
                                <th class="sticky top-0 border-b border-line-strong bg-surface py-2.5 text-right text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                    "Thay đổi"
                                </th>
                                <th class="sticky top-0 border-b border-line-strong bg-surface py-2.5 text-left text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                    "Loại"
                                </th>
                                <th class="sticky top-0 border-b border-line-strong bg-surface py-2.5 text-left text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                    "Lúc"
                                </th>
                            </tr>
                        </thead>
                        <tbody>
                            {value.ledger.iter().map(|row| {
                                let sku = product_text(row, "sku");
                                let name = product_text(row, "name");
                                let change = field_int(row, "quantityChange");
                                let kind = shared::format::code_label(&field_text(row, "transactionType"));
                                let at = field_text(row, "createdAt");
                                view! {
                                    <tr class="border-b border-line transition-colors hover:bg-surface-alt">
                                        <td class="py-2.5">
                                            <span class="font-mono text-ink">{sku}</span>
                                        </td>
                                        <td class="py-2.5 text-ink">{name}</td>
                                        <td class=move || if change < 0 {
                                            "py-1.5 text-right tabular-nums text-danger"
                                        } else {
                                            "py-1.5 text-right tabular-nums text-ink"
                                        }>
                                            {format!("{change:+}")}
                                        </td>
                                        <td class="py-2.5">
                                            <span class="text-ink-soft">{kind}</span>
                                        </td>
                                        <td class="py-2.5 text-ink-soft">
                                            {format_datetime(&at)}
                                        </td>
                                    </tr>
                                }
                            }).collect_view()}
                        </tbody>
                    </table>
                }
                .into_any()
            };

            let alerts_view = if value.alerts.is_empty() {
                view! {
                    <p class="py-3 text-[12px] text-ink-soft">
                        "Không có SKU nào dưới định mức."
                    </p>
                }
                .into_any()
            } else {
                view! {
                    <table class="w-full text-[13px]">
                        <thead>
                            <tr>
                                <th class="sticky top-0 border-b border-line-strong bg-surface py-2.5 text-left text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                    "SKU"
                                </th>
                                <th class="sticky top-0 border-b border-line-strong bg-surface py-2.5 text-left text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                    "Sản phẩm"
                                </th>
                                <th class="sticky top-0 border-b border-line-strong bg-surface py-2.5 text-left text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                    "Kho"
                                </th>
                                <th class="sticky top-0 border-b border-line-strong bg-surface py-2.5 text-right text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                    "Còn"
                                </th>
                                <th class="sticky top-0 border-b border-line-strong bg-surface py-2.5 text-right text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                    "Định mức"
                                </th>
                                <th class="sticky top-0 border-b border-line-strong bg-surface py-2.5 text-right text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                    "Thiếu"
                                </th>
                            </tr>
                        </thead>
                        <tbody>
                            {value.alerts.iter().map(|row| {
                                let sku = field_text(row, "sku");
                                let name = field_text(row, "name");
                                let warehouse = field_text(row, "warehouseCode");
                                let on_hand = field_int(row, "quantityOnHand");
                                let min_qty = field_int(row, "minQuantity");
                                let shortage = field_int(row, "shortage");
                                view! {
                                    <tr class="border-b border-line transition-colors hover:bg-surface-alt">
                                        <td class="py-2.5">
                                            <span class="font-mono text-ink">{sku}</span>
                                        </td>
                                        <td class="py-2.5 text-ink">{name}</td>
                                        <td class="py-2.5">
                                            <span class="font-mono text-ink-soft">{warehouse}</span>
                                        </td>
                                        <td class="py-2.5 text-right tabular-nums text-ink">
                                            {format!("{on_hand}")}
                                        </td>
                                        <td class="py-2.5 text-right tabular-nums text-ink">
                                            {format!("{min_qty}")}
                                        </td>
                                        <td class="py-2.5 text-right tabular-nums text-ink">
                                            {format!("{shortage}")}
                                        </td>
                                    </tr>
                                }
                            }).collect_view()}
                        </tbody>
                    </table>
                }
                .into_any()
            };

            view! {
                <div class="sl-stagger space-y-4">
                <Panel title="Tồn kho" label="HIỆN TẠI">
                    <StatRow stats=stats />
                </Panel>

                <Panel title="Biến động gần đây" label="SỔ KHO">
                    {ledger_view}
                </Panel>

                <Panel title="Dưới định mức" label="CẦN NHẬP">
                    {alerts_view}
                </Panel>
                </div>
            }
            .into_any()
        }}
    }
}
