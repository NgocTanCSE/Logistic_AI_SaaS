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
use ui::{
    AreaChart, ErrorState, Gauge, LoadingRows, MetricCard, MetricTone, PageBar, Panel,
    PartialBanner, ProgressRail, Series, Sparkline, StatusDot, StatusTone, TargetBar,
};
#[derive(Debug, Clone, Default)]
struct Snapshot {
    tasks_pending: i64,
    tasks_assigned: i64,
    waves_active: i64,
    cycle_counts_open: i64,
    out_of_stock: i64,
    total_skus: f64,
    inventory_records: f64,
    warehouses: f64,
    shortage_rows: Vec<Shortage>,
    /// Nhãn ngày `DD/MM` tăng dần, khớp với `received`/`picked`.
    day_labels: Vec<String>,
    received: Vec<f64>,
    picked: Vec<f64>,
    by_type: Vec<(String, f64)>,
    /// Số lần ghi sổ đã đọc (tối đa 200). Không suy từ số ngày: một ngày có
    /// thể có 191 lần ghi, "6 lượt" là con số sai.
    ledger_count: usize,
    /// Số ngày **có** ghi sổ (khác số cột trên trục: trục điền cả ngày trống).
    ledger_days: usize,
    updated_at: String,
}

#[derive(Debug, Clone, Default)]
struct Shortage {
    sku: String,
    name: String,
    on_hand: f64,
    min_quantity: f64,
    shortage: f64,
}

fn rows_of(value: &Value) -> Vec<Value> {
    match value {
        Value::Array(items) => items.clone(),
        Value::Object(map) => map
            .get("data")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn count_of(value: &Value, keys: &[&str]) -> i64 {
    if let Some(array) = value.as_array() {
        return array.len() as i64;
    }
    if let Some(total) = value.get("total").and_then(Value::as_i64) {
        return total;
    }
    if let Some(array) = value.get("data").and_then(Value::as_array) {
        return array.len() as i64;
    }
    keys.iter()
        .find_map(|key| value.get(*key).and_then(Value::as_i64))
        .unwrap_or(0)
}

fn number_of(value: &Value, key: &str) -> f64 {
    value.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

/// Nhãn tiếng Việt cho loại giao dịch kho của backend.
fn transaction_label(kind: &str) -> &'static str {
    match kind {
        "RECEIPT" => "Nhận hàng",
        "INBOUND" => "Nhập kho",
        "OUTBOUND" => "Xuất kho",
        "PICK" => "Soạn hàng",
        "TRANSFER" => "Chuyển kho",
        "TRANSFER_IN" => "Chuyển đến",
        "TRANSFER_OUT" => "Chuyển đi",
        "ADJUSTMENT" => "Điều chỉnh",
        "CYCLE_COUNT" => "Kiểm kê",
        "RETURN" => "Trả hàng",
        _ => "Khác",
    }
}

fn day_label(created_at: &str) -> Option<String> {
    let day = created_at.get(8..10)?;
    let month = created_at.get(5..7)?;
    Some(format!("{day}/{month}"))
}

fn text_of(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

async fn load() -> Result<Snapshot, String> {
    let tasks = api::get(Portal::Warehouse, "/tasks?status=PENDING&limit=200")
        .await
        .map_err(|error| error.message())?;
    let assigned = api::get(Portal::Warehouse, "/tasks?status=ASSIGNED&limit=200")
        .await
        .map_err(|error| error.message())?;
    let waves = api::get(Portal::Warehouse, "/waves?limit=200")
        .await
        .map_err(|error| error.message())?;
    let counts = api::get(Portal::Warehouse, "/inventory/cycle-counts?limit=200")
        .await
        .map_err(|error| error.message())?;
    let summary = api::get(Portal::Warehouse, "/inventory/summary")
        .await
        .map_err(|error| error.message())?;
    let alerts = api::get(Portal::Warehouse, "/inventory/stock-alerts")
        .await
        .map_err(|error| error.message())?;
    let ledger = api::get(Portal::Warehouse, "/inventory/ledger?limit=200")
        .await
        .map_err(|error| error.message())?;

    // Nhiều bin cùng một SKU: gộp lại, nếu không bảng hiện cùng tên 3 lần
    // và người đọc không biết đó là một SKU hay ba.
    let mut shortage_rows: Vec<Shortage> = Vec::new();
    for row in rows_of(&alerts) {
        let sku = text_of(&row, "sku");
        let on_hand = number_of(&row, "quantityOnHand");
        let min_quantity = number_of(&row, "minQuantity");
        let shortage = number_of(&row, "shortage");
        match shortage_rows.iter_mut().find(|item| item.sku == sku) {
            Some(item) => {
                item.on_hand += on_hand;
                item.min_quantity = item.min_quantity.max(min_quantity);
                item.shortage += shortage;
            }
            None => shortage_rows.push(Shortage {
                sku,
                name: text_of(&row, "name"),
                on_hand,
                min_quantity,
                shortage,
            }),
        }
    }

    let ledger_rows = rows_of(&ledger);

    // Nhập/xuất theo ngày, **cũ nhất trước** cho biểu đồ. Ba dãy phải cùng
    // thứ tự và cùng độ dài: bản cũ đảo `received`/`picked` mà không đảo nhãn
    // ngày, nên nhãn và số lệch nhau khi vẽ trục; lại còn `truncate` sau khi
    // đảo nên giữ 12 ngày **cũ nhất** và bỏ mất những ngày gần nhất.
    let mut buckets: Vec<(String, String, f64, f64)> = Vec::new();
    for row in &ledger_rows {
        let created = text_of(row, "createdAt");
        let Some(day) = day_label(&created) else {
            continue;
        };
        if created.len() < 10 {
            continue;
        }
        let key = created[0..10].to_string();
        let change = number_of(row, "quantityChange");
        match buckets
            .iter_mut()
            .find(|(existing, _, _, _)| *existing == key)
        {
            Some((_, _, received, picked)) => {
                if change > 0.0 {
                    *received += change;
                } else {
                    *picked += -change;
                }
            }
            None => {
                let (mut received, mut picked) = (0.0, 0.0);
                if change > 0.0 {
                    received = change;
                } else {
                    picked = -change;
                }
                buckets.push((key, day, received, picked));
            }
        }
    }
    buckets.sort_by(|left, right| left.0.cmp(&right.0));

    // Trục hoành phải là dải ngày liên tục: sổ kho có 07, 10, 11/12 mà không có
    // 08–09 thì vẽ ba điểm cách đều sẽ đọc thành "ba ngày liền nhau". Ngày
    // trống trong khoảng đã đọc điền 0 (đúng là ngày đó không phát sinh).
    let keys: Vec<String> = buckets.iter().map(|(key, _, _, _)| key.clone()).collect();
    let axis = shared::series::dense_day_axis(&keys, 14);
    let day_labels: Vec<String> = axis.iter().map(|(_, label)| label.clone()).collect();
    let received: Vec<f64> = axis
        .iter()
        .map(|(key, _)| {
            buckets
                .iter()
                .find(|(existing, _, _, _)| existing == key)
                .map(|(_, _, received, _)| *received)
                .unwrap_or(0.0)
        })
        .collect();
    let picked: Vec<f64> = axis
        .iter()
        .map(|(key, _)| {
            buckets
                .iter()
                .find(|(existing, _, _, _)| existing == key)
                .map(|(_, _, _, picked)| *picked)
                .unwrap_or(0.0)
        })
        .collect();

    // Gom theo loại giao dịch: có ý nghĩa hơn biểu đồ ngày khi dữ liệu dồn
    // vào một ngày (cột của ngày lẻ sẽ thành vạch 1px, vô nghĩa).
    let mut by_type: Vec<(String, f64)> = Vec::new();
    for row in &ledger_rows {
        let kind = text_of(row, "transactionType");
        if kind.is_empty() {
            continue;
        }
        match by_type.iter_mut().find(|(existing, _)| *existing == kind) {
            Some((_, count)) => *count += 1.0,
            None => by_type.push((kind, 1.0)),
        }
    }
    by_type.sort_by(|left, right| right.1.total_cmp(&left.1));

    Ok(Snapshot {
        tasks_pending: count_of(&tasks, &["total"]),
        tasks_assigned: count_of(&assigned, &["total"]),
        waves_active: count_of(&waves, &["total"]),
        cycle_counts_open: count_of(&counts, &["total"]),
        out_of_stock: summary
            .get("outOfStockSkus")
            .and_then(Value::as_i64)
            .unwrap_or(0),
        total_skus: number_of(&summary, "totalSkus"),
        inventory_records: number_of(&summary, "inventoryRecords"),
        warehouses: number_of(&summary, "warehouses"),
        shortage_rows,
        day_labels,
        received,
        picked,
        by_type,
        ledger_count: ledger_rows.len(),
        ledger_days: buckets.len(),
        updated_at: rows_of(&ledger)
            .first()
            .map(|row| text_of(row, "createdAt"))
            .unwrap_or_default(),
    })
}

#[component]
pub fn Today() -> impl IntoView {
    let (snapshot, set_snapshot) = signal(None::<Snapshot>);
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
                    set_snapshot.set(Some(value));
                    set_error.set(None);
                }
                Err(message) => {
                    set_error.set(Some(message));
                    set_snapshot.set(None);
                }
            }
            set_loading.set(false);
        });
    });

    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));

    view! {
        {move || {
            if loading.get() {
                return view! { <LoadingRows columns=3 rows=4 /> }.into_any();
            }
            if let Some(message) = error.get() {
                return view! { <ErrorState message=message on_retry=retry /> }.into_any();
            }
            let Some(value) = snapshot.get() else {
                return view! {
                    <PartialBanner tone=StatusTone::Info>
                        "Chưa có dữ liệu ca. Mở ca làm việc để bắt đầu ghi nhận."
                    </PartialBanner>
                }
                .into_any();
            };

            let fill_pct = if value.total_skus > 0.0 {
                (value.total_skus - value.out_of_stock as f64) / value.total_skus * 100.0
            } else {
                0.0
            };
            let in_stock = value.total_skus - value.out_of_stock as f64;
            let updated = if value.updated_at.is_empty() {
                String::new()
            } else {
                format_datetime(&value.updated_at)
            };

            view! {
                <PageBar
                    eyebrow="01 · KHO HÔM NAY"
                    title="Bảng điều khiển kho"
                    description="Việc trong ca, độ phủ tồn kho và nhịp ghi sổ của kho."
                    meta=view! {
                        <span class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">
                            {if updated.is_empty() {
                                "Chưa có lần ghi sổ".to_string()
                            } else {
                                format!("Cập nhật {updated}")
                            }}
                        </span>
                    }.into_any()
                />

                <div class="sl-stagger mt-5 grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
                    <MetricCard
                        label="SKU đã hết"
                        icon="SKU"
                        value=format_number(value.out_of_stock as f64)
                        unit=format!("/ {} SKU", format_number(value.total_skus))
                        tone=MetricTone::Danger
                        rail=view! {
                            <ProgressRail value=value.out_of_stock as f64 max=value.total_skus.max(1.0) />
                        }.into_any()
                    />
                    <MetricCard
                        label="Wave đang mở"
                        icon="WV"
                        value=format_number(value.waves_active as f64)
                        unit="chuyến soạn"
                        tone=MetricTone::Default
                    />
                    <MetricCard
                        label="Hàng nhập theo ngày"
                        icon="IN"
                        featured=true
                        value=format_number(value.received.iter().sum())
                        unit="đơn vị"
                        tone=MetricTone::Default
                        spark=view! { <Sparkline points=value.received.clone() /> }.into_any()
                    />
                    <MetricCard
                        label="Hàng xuất theo ngày"
                        icon="OUT"
                        value=format_number(value.picked.iter().sum())
                        unit="đơn vị"
                        tone=MetricTone::Default
                        spark=view! { <Sparkline points=value.picked.clone() /> }.into_any()
                    />
                </div>

                // Biểu đồ có trục cho nhịp nhập/xuất: bản cũ chỉ có hai sparkline
                // không trục trong thẻ KPI nên không đọc được ngày nào cao.
                <div class="sl-stagger mt-4 grid items-start gap-4 lg:grid-cols-[1.85fr_1fr]">
                    <Panel
                        title="Nhập và xuất theo ngày"
                        label="NHỊP GHI SỔ"
                        action=view! {
                            <span class="font-mono text-[10px] tabular-nums text-ink-faint">
                                {format!(
                                    "{} lần ghi sổ · {} ngày có phát sinh",
                                    format_number(value.ledger_count as f64),
                                    format_number(value.ledger_days as f64),
                                )}
                            </span>
                        }.into_any()
                    >
                        <AreaChart
                            labels=value.day_labels.clone()
                            series=vec![
                                Series::new("Nhập", value.received.clone()),
                                Series::new("Xuất", value.picked.clone()).with_tone(StatusTone::Warning),
                            ]
                            empty="Chưa có lần ghi sổ nào để vẽ nhịp nhập xuất.".to_string()
                        />
                        <div class="mt-3 grid grid-cols-2 gap-2 border-t border-line pt-3">
                            <div class="rounded-md border border-line px-3 py-2">
                                <p class="font-mono text-[9px] uppercase tracking-[0.1em] text-ink-faint">
                                    "Tổng nhập"
                                </p>
                                <p class="mt-1 text-[15px] font-semibold tabular-nums text-ink">
                                    {format_number(value.received.iter().sum())}
                                </p>
                            </div>
                            <div class="rounded-md border border-line px-3 py-2">
                                <p class="font-mono text-[9px] uppercase tracking-[0.1em] text-ink-faint">
                                    "Tổng xuất"
                                </p>
                                <p class="mt-1 text-[15px] font-semibold tabular-nums text-ink">
                                    {format_number(value.picked.iter().sum())}
                                </p>
                            </div>
                        </div>
                    </Panel>

                    <Panel title="Độ phủ tồn kho" label="MỤC TIÊU">
                        <div class="flex flex-col items-center gap-1 pt-1">
                            <p class="text-[32px] font-semibold leading-none tabular-nums text-ink">
                                {format!("{fill_pct:.1}%")}
                            </p>
                            <Gauge pct=fill_pct caption="Còn hàng trên tổng SKU" />
                            <p class="mt-1 text-[11px] text-ink-soft">
                                <span class="tabular-nums text-ink">{format_number(in_stock)}</span>
                                " SKU còn hàng · "
                                <span class="tabular-nums text-danger">{format_number(value.out_of_stock as f64)}</span>
                                " SKU đã hết"
                            </p>
                            <p class="text-[11px] text-ink-faint">
                                <span class="tabular-nums">{format_number(value.inventory_records)}</span>
                                " bản ghi · "
                                <span class="tabular-nums">{format_number(value.warehouses)}</span>
                                " kho"
                            </p>
                        </div>
                        <div class="mt-3">
                            <TargetBar
                                label="SKU còn hàng"
                                value=format!("{fill_pct:.1}%")
                                target=format!(
                                    "{} / {} SKU",
                                    format_number(in_stock),
                                    format_number(value.total_skus),
                                )
                                pct=fill_pct
                                target_pct=100.0
                                tone={
                                    if fill_pct >= 95.0 {
                                        StatusTone::Success
                                    } else if fill_pct >= 80.0 {
                                        StatusTone::Info
                                    } else {
                                        StatusTone::Warning
                                    }
                                }
                            />
                        </div>
                    </Panel>
                </div>

                <div class="sl-stagger mt-4 grid items-start gap-4 lg:grid-cols-[1.85fr_1fr]">
                    <Panel title="Dưới định mức" label="CẢNH BÁO TỒN KHO">
                        {if value.shortage_rows.is_empty() {
                            view! {
                                <p class="py-3 text-[11px] text-ink-soft">
                                    "Không có SKU nào dưới định mức."
                                </p>
                            }.into_any()
                        } else {
                            view! {
                                <ul class="divide-y divide-line">
                                    {value.shortage_rows.iter().take(6).map(|row| view! {
                                        <li class="flex items-baseline justify-between gap-3 py-2">
                                            <span class="min-w-0 truncate text-[12px] text-ink">
                                                {row.name.clone()}
                                                <span class="ml-1 font-mono text-[10px] text-ink-faint">{row.sku.clone()}</span>
                                            </span>
                                            <span class="shrink-0 tabular-nums text-[11px] text-danger">
                                                {format!("thiếu {} · {} / {}", format_number(row.shortage), format_number(row.on_hand), format_number(row.min_quantity))}
                                            </span>
                                        </li>
                                    }).collect_view()}
                                </ul>
                            }.into_any()
                        }}
                    </Panel>

                    <Panel title="Cơ cấu ghi sổ" label="BIẾN ĐỘNG">
                        {if value.by_type.is_empty() {
                            view! {
                                <p class="py-3 text-[11px] text-ink-soft">
                                    "Chưa có biến động nào được ghi."
                                </p>
                            }.into_any()
                        } else {
                            let total: f64 = value.by_type.iter().map(|(_, count)| count).sum();
                            let max = value.by_type.iter().map(|(_, c)| *c).fold(0.0_f64, f64::max);
                            view! {
                                <div class="flex flex-col gap-2 pt-1">
                                    <p class="text-[11px] text-ink-soft">
                                        "200 lần ghi sổ gần nhất · "
                                        <span class="tabular-nums text-ink">{format_number(total)}</span>
                                        " lượt"
                                    </p>
                                    <ul class="flex flex-col gap-2">
                                        {value.by_type.iter().map(|(kind, count)| {
                                            let pct = if max > 0.0 { count / max * 100.0 } else { 0.0 };
                                            view! {
                                                <li class="flex flex-col gap-1">
                                                    <div class="flex items-baseline justify-between gap-3">
                                                        <span class="text-[11px] text-ink">{transaction_label(kind)}</span>
                                                        <span class="tabular-nums text-[11px] text-ink-soft">
                                                            {format_number(*count)}
                                                        </span>
                                                    </div>
                                                    <div class="h-1 w-full overflow-hidden rounded-full bg-line">
                                                        <div class="h-1 rounded-full bg-accent" style=format!("width: {pct:.1}%")></div>
                                                    </div>
                                                </li>
                                            }
                                        }).collect_view()}
                                    </ul>
                                </div>
                            }.into_any()
                        }}
                    </Panel>
                </div>

                <div class="sl-stagger mt-4 grid items-start gap-4 lg:grid-cols-[1.85fr_1fr]">
                    <Panel title="Hàng chờ trong ca" label="TRONG CA">
                        <ul class="divide-y divide-line border-y border-line">
                            {vec![
                                ("Chờ nhận / soạn", value.tasks_pending, StatusTone::Warning, "/wms/tasks"),
                                ("Đang làm", value.tasks_assigned, StatusTone::Info, "/wms/tasks"),
                                ("Wave đang mở", value.waves_active, StatusTone::Info, "/wms/waves"),
                                ("Kiểm kê chưa xong", value.cycle_counts_open, StatusTone::Warning, "/inventory/cycle-count"),
                                ("SKU đã hết", value.out_of_stock, StatusTone::Danger, "/inventory/stock-alerts"),
                            ].into_iter().map(|(label, count, tone, href)| view! {
                                <li>
                                    <a
                                        href=Portal::Warehouse.href(href)
                                        class="flex items-center justify-between gap-4 py-2.5 hover:bg-surface-alt"
                                    >
                                        <span class="flex items-center gap-2">
                                            <StatusDot tone=tone />
                                            <span class="text-[12px] text-ink">{label}</span>
                                        </span>
                                        <span class="tabular-nums text-[15px] font-semibold text-ink">
                                            {format_number(count as f64)}
                                        </span>
                                    </a>
                                </li>
                            }).collect_view()}
                        </ul>
                    </Panel>

                    <Panel title="Đi tiếp" label="THAO TÁC">
                        <ul class="space-y-2 text-[12px]">
                            <li>
                                <a href=Portal::Warehouse.href("/inventory/putaway") class="text-accent hover:underline">
                                    "Nhận hàng và cất vào bin"
                                </a>
                            </li>
                            <li>
                                <a href=Portal::Warehouse.href("/inventory/adjustments") class="text-accent hover:underline">
                                    "Điều chỉnh tồn kho"
                                </a>
                            </li>
                            <li>
                                <a href=Portal::Warehouse.href("/inventory/cycle-count") class="text-accent hover:underline">
                                    "Mở phiên kiểm kê"
                                </a>
                            </li>
                            <li>
                                <a href=Portal::Warehouse.href("/ops/shift") class="text-accent hover:underline">
                                    "Mở ca làm việc"
                                </a>
                            </li>
                            <li>
                                <a href=Portal::Warehouse.href("/ops/equipment") class="text-accent hover:underline">
                                    "Mượn thiết bị quét"
                                </a>
                            </li>
                        </ul>
                    </Panel>
                </div>
            }
            .into_any()
        }}
    }
}
