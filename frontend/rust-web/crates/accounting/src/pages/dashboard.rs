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
use shared::format::{format_currency, format_number};
use shared::series::daily_sums;
use ui::{
    AreaChart, ErrorState, Gauge, LoadingRows, MetricCard, MetricTone, PageBar, Panel, Series,
    StatusTone, TargetBar,
};

fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| value.as_array())
        .cloned()
        .unwrap_or_default()
}

fn text_of(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn number_of(value: &Value, key: &str) -> f64 {
    value.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

fn has_status(row: &Value, statuses: &[&str]) -> bool {
    row.get("status")
        .and_then(Value::as_str)
        .map(|status| statuses.contains(&status))
        .unwrap_or(false)
}

fn open_count(rows: &[Value], statuses: &[&str]) -> i64 {
    rows.iter().filter(|row| has_status(row, statuses)).count() as i64
}

#[derive(Debug, Clone, Default)]
struct Overview {
    cod_open: i64,
    cod_open_collected: f64,
    expenses_open: i64,
    invoices_open: i64,
    period: String,
    revenue: f64,
    cost: f64,
    profit: f64,
    on_time_rate: f64,
    /// Nhãn ngày `DD/MM` + COD thu được theo ngày, từ danh sách phiếu COD thật.
    cod_labels: Vec<String>,
    cod_points: Vec<f64>,
    cod_rows_total: usize,
}

async fn load() -> Result<Overview, String> {
    let cod = api::get(Portal::Accounting, "/finance/cod?limit=100")
        .await
        .map_err(|error| error.message())?;
    let expenses = api::get(Portal::Accounting, "/logistics/finance/expenses")
        .await
        .map_err(|error| error.message())?;
    let invoices = api::get(Portal::Accounting, "/tenant/billing/invoices")
        .await
        .map_err(|error| error.message())?;
    let summary = api::get(Portal::Accounting, "/tenant/reports/summary")
        .await
        .map_err(|error| error.message())?;

    let cod_rows = rows_of(&cod);
    // COD thu theo ngày: cộng `totalCodCollected` của phiếu trong 100 phiếu gần
    // nhất. Đây là dòng tiền thật đã ghi nhận, không phải số dự phóng.
    let (cod_labels, cod_points) = daily_sums(&cod_rows, "createdAt", "totalCodCollected", 7);
    let cod_rows_total = cod_rows.len();
    let expense_rows = rows_of(&expenses);
    let invoice_rows = rows_of(&invoices);
    let cod_open_statuses: &[&str] = &["PENDING", "SUBMITTED"];

    Ok(Overview {
        cod_open: open_count(&cod_rows, cod_open_statuses),
        cod_open_collected: cod_rows
            .iter()
            .filter(|row| has_status(row, cod_open_statuses))
            .filter_map(|row| row.get("totalCodCollected").and_then(Value::as_f64))
            .sum(),
        expenses_open: open_count(&expense_rows, &["PENDING", "SUBMITTED"]),
        invoices_open: open_count(&invoice_rows, &["PENDING", "OVERDUE"]),
        period: text_of(&summary, "period"),
        revenue: number_of(&summary, "revenue"),
        cost: number_of(&summary, "cost"),
        profit: number_of(&summary, "profit"),
        on_time_rate: number_of(&summary, "onTimeRate"),
        cod_labels,
        cod_points,
        cod_rows_total,
    })
}

#[component]
pub fn DashboardPage() -> impl IntoView {
    let (overview, set_overview) = signal(None::<Overview>);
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
                    set_overview.set(Some(value));
                    set_error.set(None);
                }
                Err(message) => {
                    set_error.set(Some(message));
                    set_overview.set(None);
                }
            }
            set_loading.set(false);
        });
    });

    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));

    view! {

        {move || {
            if loading.get() {
                return view! { <LoadingRows columns=3 rows=3 /> }.into_any();
            }
            if let Some(message) = error.get() {
                return view! {
                    <ErrorState message=message on_retry=retry />
                }
                .into_any();
            }
            let value = overview.get().unwrap_or_default();

            let cod_tone = if value.cod_open > 0 {
                MetricTone::Warning
            } else {
                MetricTone::Default
            };
            let expense_tone = if value.expenses_open > 0 {
                MetricTone::Warning
            } else {
                MetricTone::Default
            };
            let profit_margin = if value.revenue > 0.0 {
                value.profit / value.revenue * 100.0
            } else {
                0.0
            };
            let on_time_pct = value.on_time_rate.clamp(0.0, 100.0);

            let actions = vec![
                (
                    "Duyệt phiếu COD",
                    format_number(value.cod_open as f64),
                    "tabular-nums text-[15px] font-semibold text-danger",
                    "/cod",
                    "phiếu đang chờ duyệt",
                ),
                (
                    "Quyết định chi phí",
                    format_number(value.expenses_open as f64),
                    "tabular-nums text-[15px] font-semibold text-danger",
                    "/payouts",
                    "phiếu chi của tài xế",
                ),
                (
                    "Thu hoá đơn",
                    format_number(value.invoices_open as f64),
                    "tabular-nums text-[15px] font-semibold text-ink",
                    "/invoices",
                    "hoá đơn chưa thanh toán",
                ),
            ];

            view! {
                <PageBar
                    eyebrow="01 · KẾ TOÁN KỲ NÀY"
                    title="Bảng điều khiển đối soát"
                    description="COD chờ duyệt, biên lợi nhuận và tỉ lệ giao đúng hạn."
                />

                <div class="sl-stagger mt-5 grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
                    <MetricCard
                        label="COD chờ duyệt"
                        icon="COD"
                        featured=true
                        value=format_number(value.cod_open as f64)
                        unit="phiếu"
                        tone=cod_tone
                    />
                    <MetricCard
                        label="COD chờ đối soát"
                        icon="ĐS"
                        value=format_currency(value.cod_open_collected)
                        unit=""
                        tone=MetricTone::Default
                    />
                    <MetricCard
                        label="Chi phí chờ quyết"
                        icon="CP"
                        value=format_number(value.expenses_open as f64)
                        unit="phiếu"
                        tone=expense_tone
                    />
                    <MetricCard
                        label="Hoá đơn chưa thu"
                        icon="HĐ"
                        value=format_number(value.invoices_open as f64)
                        unit="hoá đơn"
                        tone=MetricTone::Default
                    />
                </div>

                <div class="sl-stagger mt-4 grid items-start gap-4 lg:grid-cols-[1.85fr_1fr]">
                    <Panel
                        title="COD thu theo ngày"
                        label="DÒNG TIỀN"
                        action=view! {
                            <span class="font-mono text-[10px] tabular-nums text-ink-faint">
                                {format!("{} phiếu gần nhất", format_number(value.cod_rows_total as f64))}
                            </span>
                        }.into_any()
                    >
                        <AreaChart
                            labels=value.cod_labels.clone()
                            series=vec![Series::new("COD thu", value.cod_points.clone())]
                            empty="Chưa có phiếu COD nào để vẽ dòng tiền.".to_string()
                        />
                        <div class="mt-3 grid grid-cols-3 gap-2 border-t border-line pt-3">
                            <div class="rounded-md border border-line px-3 py-2">
                                <p class="font-mono text-[9px] uppercase tracking-[0.1em] text-ink-faint">
                                    "Doanh thu"
                                </p>
                                <p class="mt-1 text-[13px] font-semibold tabular-nums text-ink">
                                    {format_currency(value.revenue)}
                                </p>
                            </div>
                            <div class="rounded-md border border-line px-3 py-2">
                                <p class="font-mono text-[9px] uppercase tracking-[0.1em] text-ink-faint">
                                    "Chi phí"
                                </p>
                                <p class="mt-1 text-[13px] font-semibold tabular-nums text-ink">
                                    {format_currency(value.cost)}
                                </p>
                            </div>
                            <div class="rounded-md border border-line px-3 py-2">
                                <p class="font-mono text-[9px] uppercase tracking-[0.1em] text-ink-faint">
                                    "Lợi nhuận"
                                </p>
                                <p class="mt-1 text-[13px] font-semibold tabular-nums text-ink">
                                    {format_currency(value.profit)}
                                </p>
                            </div>
                        </div>
                    </Panel>

                    <Panel title="Chuẩn kỳ này" label="MỤC TIÊU">
                        <div class="flex flex-col items-center gap-1 pt-1">
                            <p class="text-[32px] font-semibold leading-none tabular-nums text-ink">
                                {format!("{profit_margin:.1}%")}
                            </p>
                            <Gauge pct=profit_margin caption="Lợi nhuận trên doanh thu" />
                        </div>
                        <div class="mt-3 flex flex-col gap-2">
                            <TargetBar
                                label="Biên lợi nhuận"
                                value=format!("{profit_margin:.1}%")
                                target=format!("kỳ {}", value.period)
                                pct=profit_margin
                                target_pct=100.0
                                tone={
                                    if profit_margin >= 20.0 {
                                        StatusTone::Success
                                    } else if value.profit > 0.0 {
                                        StatusTone::Info
                                    } else {
                                        StatusTone::Warning
                                    }
                                }
                            />
                            <TargetBar
                                label="Giao đúng hạn"
                                value=format!("{on_time_pct:.1}%")
                                target="chuẩn 95%"
                                pct=on_time_pct
                                target_pct=95.0
                                tone={
                                    if on_time_pct >= 95.0 {
                                        StatusTone::Success
                                    } else {
                                        StatusTone::Warning
                                    }
                                }
                            />
                        </div>
                        <dl class="mt-3 border-t border-line pt-2">
                            <div class="flex items-center justify-between gap-4 py-1.5">
                                <span class="text-[11px] text-ink-soft">"Kỳ"</span>
                                <span class="tabular-nums text-[12px] text-ink">{value.period.clone()}</span>
                            </div>
                            <div class="flex items-center justify-between gap-4 py-1.5">
                                <span class="text-[11px] text-ink-soft">"Hoá đơn chưa thu"</span>
                                <span class="tabular-nums text-[12px] text-ink">
                                    {format_number(value.invoices_open as f64)}
                                </span>
                            </div>
                            <div class="flex items-center justify-between gap-4 py-1.5">
                                <span class="text-[11px] text-ink-soft">"COD chờ đối soát"</span>
                                <span class="tabular-nums text-[12px] text-ink">
                                    {format_currency(value.cod_open_collected)}
                                </span>
                            </div>
                        </dl>
                    </Panel>
                </div>

                <div class="sl-stagger mt-4 grid items-start gap-4 lg:grid-cols-[1.85fr_1fr]">
                    <Panel title="Việc cần làm" label="ƯU TIÊN">
                        <ul>
                            {actions.into_iter().map(|(label, count, class, href, hint)| view! {
                                <li>
                                    <a
                                        href=Portal::Accounting.href(href)
                                        class="flex items-baseline justify-between gap-4 border-b border-line py-2.5 hover:bg-surface-alt last:border-b-0"
                                    >
                                        <span class="min-w-0">
                                            <span class="block text-[12px] text-ink">{label}</span>
                                            <span class="block text-[10px] text-ink-faint">{hint}</span>
                                        </span>
                                        <span class=class>{count}</span>
                                    </a>
                                </li>
                            }).collect_view()}
                        </ul>
                    </Panel>

                    <Panel title="Đi tiếp" label="THAO TÁC">
                        <ul class="space-y-2 text-[12px]">
                            <li>
                                <a href=Portal::Accounting.href("/cod") class="text-accent hover:underline">
                                    "Đối soát phiếu COD"
                                </a>
                            </li>
                            <li>
                                <a href=Portal::Accounting.href("/payouts") class="text-accent hover:underline">
                                    "Quyết định chi phí tài xế"
                                </a>
                            </li>
                            <li>
                                <a href=Portal::Accounting.href("/invoices") class="text-accent hover:underline">
                                    "Theo dõi hoá đơn"
                                </a>
                            </li>
                            <li>
                                <a href=Portal::Accounting.href("/reports") class="text-accent hover:underline">
                                    "Báo cáo kỳ"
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
