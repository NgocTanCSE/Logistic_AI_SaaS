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

//! Chế độ: ĐỌC — dashboard của **app Nền tảng** (Super Admin).
//!
//! Chỉ số thuộc phạm vi platform: tenant, người dùng, MRR và vận hành toàn hệ
//! thống. Số của từng tenant (tồn kho, COD, chuyến) không hiện ở đây — chúng
//! thuộc app Kho / Kế toán / Điều phối và sẽ là trang handoff.
//!
//! Hai endpoint được gọi song song vì chúng độc lập:
//! `GET /admin/dashboard/stats` (tenant, MRR, tăng trưởng) và
//! `GET /admin/dashboard/logistics` (đơn, xe, tài xế toàn nền tảng).

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;

use shared::api;
use shared::auth::Portal;
use shared::format::{format_currency, format_number};
use ui::{
    AreaChart, ErrorState, Gauge, LoadingRows, MetricCard, MetricTone, MiniCard, PageBar, Panel,
    ProgressRail, Series, StatusTone, TargetBar,
};

#[derive(Debug, Clone, Default)]
struct Platform {
    mrr: f64,
    active_tenants: i64,
    total_tenants: i64,
    pending_tenants: i64,
    total_users: i64,
    total_orders: i64,
    in_transit: i64,
    delivered_today: i64,
    active_vehicles: i64,
    active_drivers: i64,
    on_time_rate: Option<f64>,
    growth: Vec<(String, f64)>,
    revenue: Vec<(String, f64)>,
    /// `byTenant` của `/admin/dashboard/logistics`: số đơn theo từng tenant.
    /// Dùng để panel cột phải có nội dung thật thay vì khung trống.
    by_tenant: Vec<(String, f64)>,
}

fn int(row: &Value, key: &str) -> i64 {
    row.get(key).and_then(Value::as_i64).unwrap_or(0)
}

fn float(row: &Value, key: &str) -> f64 {
    row.get(key).and_then(Value::as_f64).unwrap_or_default()
}

fn rows(row: &Value, key: &str) -> Vec<Value> {
    row.get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// `onTimeDelivery` trả chuỗi `"98.4%"`; đổi về số để vẽ gauge. Giá trị lạ
/// (rỗng, "—") trả `None` thay vì 0 — 0% là một kết luận sai.
fn parse_percent(text: &Option<String>) -> Option<f64> {
    let raw = text.as_ref()?;
    let digits: String = raw
        .chars()
        .take_while(|ch| ch.is_ascii_digit() || *ch == '.')
        .collect();
    let value: f64 = digits.parse().ok()?;
    value.is_finite().then_some(value)
}

async fn load() -> Result<Platform, String> {
    let stats = api::get(Portal::Admin, "/admin/dashboard/stats")
        .await
        .map_err(|error| error.message())?;
    let logistics = api::get(Portal::Admin, "/admin/dashboard/logistics")
        .await
        .map_err(|error| error.message())?;

    let series = |key: &str, amount: &str| -> Vec<(String, f64)> {
        rows(&stats, key)
            .iter()
            .map(|item| {
                let label = item
                    .get("month")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                (label, float(item, amount))
            })
            .collect()
    };

    Ok(Platform {
        mrr: float(&stats, "mrr"),
        active_tenants: int(&stats, "activeTenants"),
        total_tenants: int(&stats, "totalTenants"),
        pending_tenants: int(&stats, "alerts"),
        total_users: int(&stats, "totalUsers"),
        total_orders: int(&logistics, "totalOrders"),
        in_transit: int(&logistics, "inTransit"),
        delivered_today: int(&logistics, "deliveredToday"),
        active_vehicles: int(&logistics, "activeVehicles"),
        active_drivers: int(&logistics, "activeDrivers"),
        on_time_rate: parse_percent(
            &logistics
                .get("onTimeDelivery")
                .and_then(Value::as_str)
                .map(str::to_string),
        ),
        growth: series("growthData", "tenants"),
        revenue: series("revenueData", "amount"),
        by_tenant: rows(&logistics, "byTenant")
            .iter()
            .map(|item| {
                let name = item
                    .get("tenant")
                    .and_then(Value::as_str)
                    .unwrap_or("Không rõ tenant")
                    .to_string();
                (name, float(item, "orders"))
            })
            .collect(),
    })
}

#[component]
pub fn Dashboard() -> impl IntoView {
    let (platform, set_platform) = signal(None::<Platform>);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (attempt, set_attempt) = signal(0_u32);

    Effect::new(move |_| {
        let _ = attempt.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match load().await {
                Ok(value) => {
                    set_platform.set(Some(value));
                    set_error.set(None);
                }
                Err(message) => {
                    set_error.set(Some(message));
                    set_platform.set(None);
                }
            }
            set_loading.set(false);
        });
    });

    let retry = Callback::new(move |_: ()| set_attempt.update(|value| *value += 1));

    view! {
        <PageBar
            eyebrow="01 · NỀN TẢNG"
            title="Bảng điều khiển nền tảng"
            description="Tenant, doanh thu định kỳ và vận hành toàn hệ thống."
        />

        {move || {
            if loading.get() {
                return view! { <div class="mt-4"><LoadingRows columns=4 rows=2 /></div> }.into_any();
            }
            if let Some(message) = error.get() {
                return view! { <div class="mt-4"><ErrorState message=message on_retry=retry /></div> }.into_any();
            }
            let Some(value) = platform.get() else {
                return view! { <div class="mt-4"><LoadingRows columns=4 rows=2 /></div> }.into_any();
            };

            let active_share = if value.total_tenants > 0 {
                value.active_tenants as f64 / value.total_tenants as f64 * 100.0
            } else {
                0.0
            };

            view! {
                <div class="sl-stagger mt-4 grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
                    <MetricCard
                        label="MRR"
                        icon="MR"
                        featured=true
                        value=format_currency(value.mrr)
                        unit="/ tháng"
                        tone=MetricTone::Default
                    />
                    <MetricCard
                        label="Tenant hoạt động"
                        icon="TN"
                        value=format_number(value.active_tenants as f64)
                        unit=format!("/ {} tenant", format_number(value.total_tenants as f64))
                        tone=MetricTone::Default
                        rail=view! { <ProgressRail value=active_share max=100.0 /> }.into_any()
                    />
                    <MetricCard
                        label="Người dùng"
                        icon="US"
                        value=format_number(value.total_users as f64)
                        unit="tài khoản"
                        tone=MetricTone::Default
                    />
                    <MetricCard
                        label="Tenant chờ duyệt"
                        icon="PD"
                        value=format_number(value.pending_tenants as f64)
                        unit="hồ sơ"
                        tone={
                            if value.pending_tenants > 0 {
                                MetricTone::Warning
                            } else {
                                MetricTone::Default
                            }
                        }
                    />
                </div>

                // Nền tảng không có dữ liệu "đội xe vận hành" của từng tenant để
                // dựng bảng tăng trưởng có nghĩa: `growthData` đếm tenant ACTIVE
                // theo tháng nên 5/6 tháng ra 0, chỉ tháng hiện tại có số. Đó là
                // hình dạng thật của dữ liệu, không phải lỗi vẽ.
                <div class="sl-stagger mt-4 grid items-start gap-4 lg:grid-cols-[1.85fr_1fr]">
                    <Panel
                        title="Tenant hoạt động theo tháng"
                        label="TĂNG TRƯỞNG"
                        action=view! {
                            <span class="font-mono text-[10px] tabular-nums text-ink-faint">
                                {format!("6 tháng · {} tenant", format_number(value.total_tenants as f64))}
                            </span>
                        }.into_any()
                    >
                        {{
                            let labels: Vec<String> = value.growth.iter().map(|(month, _)| month.clone()).collect();
                            let points: Vec<f64> = value.growth.iter().map(|(_, count)| *count).collect();
                            view! {
                                <AreaChart
                                    labels=labels
                                    series=vec![Series::new("Tenant", points)]
                                    empty="Sáu tháng gần nhất chưa có tenant mới.".to_string()
                                />
                            }
                        }}
                    </Panel>

                    <Panel title="Vận hành nền tảng" label="TOÀN HỆ THỐNG">
                        <div class="flex flex-col items-center gap-1 pt-1">
                            {if let Some(pct) = value.on_time_rate {
                                view! {
                                    <p class="text-[32px] font-semibold leading-none tabular-nums text-ink">
                                        {format!("{pct:.1}%")}
                                    </p>
                                    <Gauge pct=pct caption="Đơn giao đúng hạn (luỹ kế)" />
                                }.into_any()
                            } else {
                                view! {
                                    <p class="py-6 text-[11px] text-ink-soft">
                                        "Chưa có đơn đã giao để tính tỉ lệ."
                                    </p>
                                }.into_any()
                            }}
                        </div>
                        <div class="mt-3">
                            <TargetBar
                                label="Tenant đang hoạt động"
                                value=format!("{active_share:.0}%")
                                target=format!(
                                    "{} / {}",
                                    format_number(value.active_tenants as f64),
                                    format_number(value.total_tenants as f64),
                                )
                                pct=active_share
                                target_pct=100.0
                                tone={
                                    if active_share >= 90.0 {
                                        StatusTone::Success
                                    } else {
                                        StatusTone::Info
                                    }
                                }
                            />
                        </div>
                        <div class="mt-2 grid grid-cols-2 gap-2">
                            <MiniCard
                                title="Tổng đơn"
                                subtitle="tất cả tenant"
                                tone=StatusTone::Neutral
                                meta=format_number(value.total_orders as f64)
                            />
                            <MiniCard
                                title="Đang trên đường"
                                subtitle="đơn chưa giao xong"
                                tone=StatusTone::Info
                                meta=format_number(value.in_transit as f64)
                            />
                            <MiniCard
                                title="Giao hôm nay"
                                subtitle="toàn nền tảng"
                                tone=StatusTone::Success
                                meta=format_number(value.delivered_today as f64)
                            />
                            <MiniCard
                                title="Xe · tài xế"
                                subtitle="sẵn sàng chạy"
                                tone=StatusTone::Neutral
                                meta=format!(
                                    "{} · {}",
                                    format_number(value.active_vehicles as f64),
                                    format_number(value.active_drivers as f64),
                                )
                            />
                        </div>
                    </Panel>
                </div>

                <div class="sl-stagger mt-4 grid items-start gap-4 lg:grid-cols-[1.85fr_1fr]">
                    <Panel title="Doanh thu định kỳ" label="6 THÁNG">
                        {{
                            let labels: Vec<String> = value.revenue.iter().map(|(month, _)| month.clone()).collect();
                            let points: Vec<f64> = value.revenue.iter().map(|(_, amount)| *amount).collect();
                            view! {
                                <AreaChart
                                    labels=labels
                                    series=vec![Series::new("Doanh thu", points).with_tone(StatusTone::Success)]
                                    empty="Sáu tháng gần nhất chưa ghi nhận doanh thu.".to_string()
                                />
                            }
                        }}
                    </Panel>

                    <Panel title="Đơn theo tenant" label="PHÂN BỔ">
                        {{
                            let total: f64 = value.by_tenant.iter().map(|(_, orders)| *orders).sum();
                            let max = value
                                .by_tenant
                                .iter()
                                .map(|(_, orders)| *orders)
                                .fold(0.0_f64, f64::max);
                            view! {
                                <p class="text-[11px] text-ink-soft">
                                    "Đơn đã ghi nhận trên toàn nền tảng · "
                                    <span class="tabular-nums text-ink">
                                        {format_number(total)}
                                    </span>
                                </p>
                                {if value.by_tenant.is_empty() {
                                    view! {
                                        <p class="py-3 text-[11px] text-ink-soft">
                                            "Chưa có tenant nào phát sinh đơn."
                                        </p>
                                    }.into_any()
                                } else {
                                    view! {
                                        <ul class="mt-2 flex flex-col gap-2">
                                            {value.by_tenant.iter().map(|(name, orders)| {
                                                let pct = if max > 0.0 { orders / max * 100.0 } else { 0.0 };
                                                let share = if total > 0.0 { orders / total * 100.0 } else { 0.0 };
                                                view! {
                                                    <li class="flex flex-col gap-1">
                                                        <div class="flex items-baseline justify-between gap-3">
                                                            <span class="min-w-0 truncate text-[11px] text-ink">{name.clone()}</span>
                                                            <span class="shrink-0 tabular-nums text-[11px] text-ink-soft">
                                                                {format!("{} · {share:.0}%", format_number(*orders))}
                                                            </span>
                                                        </div>
                                                        <div class="h-1 w-full overflow-hidden rounded-full bg-line">
                                                            <div class="h-1 rounded-full bg-accent" style=format!("width: {pct:.1}%")></div>
                                                        </div>
                                                    </li>
                                                }
                                            }).collect_view()}
                                        </ul>
                                    }.into_any()
                                }}
                            }
                        }}
                    </Panel>
                </div>
            }
            .into_any()
        }}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_parsing_reads_backend_string() {
        assert_eq!(parse_percent(&Some("98.4%".to_string())), Some(98.4));
    }

    /// Không có mẫu số thì phải là `None`, không phải 0 — 0% là kết luận sai.
    #[test]
    fn missing_percent_is_not_zero() {
        assert_eq!(parse_percent(&None), None);
        assert_eq!(parse_percent(&Some("—".to_string())), None);
        assert_eq!(parse_percent(&Some(String::new())), None);
    }

    #[test]
    fn percent_is_clamped_by_gauge_not_by_parser() {
        assert_eq!(parse_percent(&Some("120%".to_string())), Some(120.0));
    }
}
