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
use shell::resource::status_label;
use ui::{
    BarSeries, ErrorState, LoadingRows, PageBar, Panel, Stat, StatRow, StatusLabel, StatusTone,
};

#[derive(Debug, Clone, Default)]
struct PlatformReport {
    mrr: f64,
    active_tenants: i64,
    total_tenants: i64,
    total_users: i64,
    total_orders: i64,
    in_transit: i64,
    delivered_today: i64,
    active_vehicles: i64,
    on_time_delivery: Option<String>,
    avg_optimization: Option<String>,
    growth: Vec<Value>,
    tenants: Vec<Value>,
}

fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| value.as_array())
        .cloned()
        .unwrap_or_default()
}

fn field_rows(value: &Value, key: &str) -> Vec<Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn field_int(row: &Value, key: &str) -> i64 {
    row.get(key).and_then(Value::as_i64).unwrap_or(0)
}

fn field_f64(row: &Value, key: &str) -> f64 {
    row.get(key).and_then(Value::as_f64).unwrap_or_default()
}

fn field_text(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn field_opt_text(row: &Value, key: &str) -> Option<String> {
    row.get(key).and_then(Value::as_str).map(str::to_string)
}

async fn load() -> Result<PlatformReport, String> {
    let stats = api::get(Portal::Admin, "/admin/dashboard/stats")
        .await
        .map_err(|error| error.message())?;
    let logistics = api::get(Portal::Admin, "/admin/dashboard/logistics")
        .await
        .map_err(|error| error.message())?;
    let tenants = api::get(Portal::Admin, "/admin/tenants?limit=100")
        .await
        .map_err(|error| error.message())?;

    Ok(PlatformReport {
        mrr: field_f64(&stats, "mrr"),
        active_tenants: field_int(&stats, "activeTenants"),
        total_tenants: field_int(&stats, "totalTenants"),
        total_users: field_int(&stats, "totalUsers"),
        total_orders: field_int(&logistics, "totalOrders"),
        in_transit: field_int(&logistics, "inTransit"),
        delivered_today: field_int(&logistics, "deliveredToday"),
        active_vehicles: field_int(&logistics, "activeVehicles"),
        on_time_delivery: field_opt_text(&logistics, "onTimeDelivery"),
        avg_optimization: field_opt_text(&logistics, "avgOptimization"),
        growth: field_rows(&stats, "growthData"),
        tenants: rows_of(&tenants),
    })
}

#[component]
pub fn PlatformReportPage() -> impl IntoView {
    let (report, set_report) = signal(None::<PlatformReport>);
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
            eyebrow="NỀN TẢNG · BÁO CÁO"
            title="Báo cáo nền tảng"
            description="Doanh thu, tenant và vận hành toàn hệ thống."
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
                Stat::new("MRR", format_currency(value.mrr)),
                Stat::new("Tenant hoạt động", format_number(value.active_tenants as f64)),
                Stat::new("Tổng tenant", format_number(value.total_tenants as f64)),
                Stat::new("Tổng người dùng", format_number(value.total_users as f64)),
            ];

            let operations = vec![
                Stat::new("Tổng đơn", format_number(value.total_orders as f64)),
                Stat::new("Đang giao", format_number(value.in_transit as f64)),
                Stat::new("Giao hôm nay", format_number(value.delivered_today as f64)),
                Stat::new("Xe hoạt động", format_number(value.active_vehicles as f64)),
            ];

            let on_time = value
                .on_time_delivery
                .clone()
                .unwrap_or_else(|| "—".to_string());
            let optimization = value
                .avg_optimization
                .clone()
                .unwrap_or_else(|| "—".to_string());

            let growth = value
                .growth
                .iter()
                .map(|item| (field_text(item, "month"), field_int(item, "tenants") as f64))
                .collect::<Vec<_>>();

            let growth_view = if growth.is_empty() {
                view! {
                    <p class="py-4 text-[13px] text-ink-soft">
                        "Chưa có dữ liệu tăng trưởng."
                    </p>
                }
                .into_any()
            } else {
                view! { <BarSeries points=growth /> }.into_any()
            };

            let tenants_view = if value.tenants.is_empty() {
                view! {
                    <p class="py-4 text-[13px] text-ink-soft">
                        "Chưa có tenant nào."
                    </p>
                }
                .into_any()
            } else {
                view! {
                    <table class="w-full text-[13px]">
                        <thead>
                            <tr>
                                <th class="sticky top-0 border-b border-line-strong bg-surface py-2.5 text-left text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                    "Tên"
                                </th>
                                <th class="sticky top-0 border-b border-line-strong bg-surface py-2.5 text-left text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                    "Slug"
                                </th>
                                <th class="sticky top-0 border-b border-line-strong bg-surface py-2.5 text-left text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                    "Gói"
                                </th>
                                <th class="sticky top-0 border-b border-line-strong bg-surface py-2.5 text-right text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                    "Người dùng tối đa"
                                </th>
                                <th class="sticky top-0 border-b border-line-strong bg-surface py-2.5 text-left text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                    "Trạng thái"
                                </th>
                            </tr>
                        </thead>
                        <tbody>
                            {value.tenants.iter().map(|row| {
                                let name = field_text(row, "name");
                                let slug = field_text(row, "slug");
                                let plan = field_opt_text(row, "planName")
                                    .unwrap_or_else(|| "—".to_string());
                                let max_users = field_int(row, "maxUsers");
                                let status = field_text(row, "status");
                                view! {
                                    <tr class="border-b border-line text-[13px] transition-colors hover:bg-surface-alt">
                                        <td class="py-2.5 text-ink">{name}</td>
                                        <td class="py-2.5">
                                            <span class="font-mono text-ink-soft">{slug}</span>
                                        </td>
                                        <td class="py-2.5 text-ink">{plan}</td>
                                        <td class="py-2.5 text-right tabular-nums">{format!("{max_users}")}</td>
                                        <td class="py-2.5">
                                    <StatusLabel tone={
                                        match status.as_str() {
                                            "ACTIVE" => StatusTone::Success,
                                            "PENDING" => StatusTone::Warning,
                                            _ => StatusTone::Danger,
                                        }
                                    }>{status_label(&status)}</StatusLabel>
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
                <Panel title="Doanh thu" label="NỀN TẢNG">
                    <StatRow stats=stats />
                </Panel>

                <Panel title="Vận hành toàn hệ thống" label="VẬN TẢI">
                    <StatRow stats=operations />
                    <div class="mt-4">
                        <div class="flex items-baseline justify-between gap-4 border-b border-line py-2">
                            <span class="text-[11px] text-ink-soft">
                                "Tỷ lệ đúng giờ"
                            </span>
                            <span class="text-[13px] tabular-nums text-ink">{on_time}</span>
                        </div>
                        <div class="flex items-baseline justify-between gap-4 border-b border-line py-2">
                            <span class="text-[11px] text-ink-soft">
                                "Mức tối ưu"
                            </span>
                            <span class="text-[13px] tabular-nums text-ink">{optimization}</span>
                        </div>
                    </div>
                </Panel>

                <Panel title="Tăng trưởng tenant" label="12 THÁNG">
                    {growth_view}
                </Panel>

                <Panel title="Tenant" label="DANH SÁCH">
                    {tenants_view}
                </Panel>
            }
            .into_any()
        }}
    }
}
