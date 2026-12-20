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
use shared::format::format_number;
use ui::{ErrorState, LoadingRows, PageBar, Panel, Stat, StatRow};

#[derive(Debug, Clone, Default)]
struct Report {
    total: i64,
    completed: i64,
    in_transit: i64,
    cancelled: i64,
    drivers: i64,
    vehicles: i64,
    distance_km: f64,
    cargo_kg: f64,
    ranking: Vec<Value>,
}

fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| value.as_array())
        .cloned()
        .unwrap_or_default()
}

fn field_int(value: &Value, key: &str) -> i64 {
    value.get(key).and_then(Value::as_i64).unwrap_or_default()
}

/// Một con số có thể nằm ở dạng phẳng `"drivers": 5` hoặc lồng `"drivers": {"total": 5}`.
fn field_count(value: &Value, key: &str) -> i64 {
    match value.get(key) {
        Some(item @ Value::Number(_)) => item.as_i64().unwrap_or_default(),
        Some(item) => item
            .get("total")
            .and_then(Value::as_i64)
            .unwrap_or_default(),
        None => 0,
    }
}

fn field_f64(value: &Value, key: &str) -> f64 {
    value.get(key).and_then(Value::as_f64).unwrap_or_default()
}

async fn load() -> Result<Report, String> {
    let trips = api::get(Portal::Logistics, "/logistics/reports/trips?range=30d")
        .await
        .map_err(|error| error.message())?;
    let fleet = api::get(Portal::Logistics, "/logistics/reports/fleet?range=30d")
        .await
        .map_err(|error| error.message())?;
    let ranking = api::get(
        Portal::Logistics,
        "/logistics/drivers/ranking?period=2026-12",
    )
    .await
    .map_err(|error| error.message())?;

    Ok(Report {
        total: field_int(&trips, "total"),
        completed: field_int(&trips, "completed"),
        in_transit: field_int(&trips, "inTransit"),
        cancelled: field_int(&trips, "cancelled"),
        drivers: field_count(&fleet, "drivers"),
        vehicles: field_count(&fleet, "vehicles"),
        distance_km: field_f64(&fleet, "totalDistanceKm") + field_f64(&fleet, "distanceKm"),
        cargo_kg: field_f64(&fleet, "totalCargoWeightKg") + field_f64(&fleet, "cargoKg"),
        ranking: rows_of(&ranking),
    })
}

#[component]
pub fn ReportsPage() -> impl IntoView {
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
            eyebrow="ĐIỀU PHỐI · BÁO CÁO"
            title="Báo cáo vận tải"
            description="Chuyến, đội xe và hiệu suất tài xế."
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

            let trip_stats = vec![
                Stat::new("Tổng chuyến", format_number(value.total as f64)).with_unit("chuyến"),
                Stat::new("Hoàn tất", format_number(value.completed as f64)).with_unit("chuyến"),
                Stat::new("Đang chạy", format_number(value.in_transit as f64)).with_unit("chuyến"),
                Stat::new("Đã huỷ", format_number(value.cancelled as f64)).with_unit("chuyến"),
            ];

            let fleet_stats = vec![
                Stat::new("Tài xế", format_number(value.drivers as f64)).with_unit("người"),
                Stat::new("Xe", format_number(value.vehicles as f64)).with_unit("xe"),
                Stat::new("Km đã chạy", format_number(value.distance_km)).with_unit("km"),
                Stat::new("Tổng tải", format_number(value.cargo_kg)).with_unit("kg"),
            ];

            let ranking_view = if value.ranking.is_empty() {
                view! {
                    <p class="py-4 text-[13px] text-ink-soft">
                        "Chưa có dữ liệu xếp hạng."
                    </p>
                }
                .into_any()
            } else {
                view! {
                    <table class="w-full text-[13px]">
                        <thead>
                            <tr>
                                <th class="sticky top-0 border-b border-line-strong bg-surface py-2.5 text-left text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                    "Tài xế"
                                </th>
                                <th class="sticky top-0 border-b border-line-strong bg-surface py-2.5 text-right text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                    "Chuyến"
                                </th>
                                <th class="sticky top-0 border-b border-line-strong bg-surface py-2.5 text-right text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                    "Hoàn tất"
                                </th>
                                <th class="sticky top-0 border-b border-line-strong bg-surface py-2.5 text-right text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                    "Km"
                                </th>
                                <th class="sticky top-0 border-b border-line-strong bg-surface py-2.5 text-right text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                    "Đúng giờ"
                                </th>
                                <th class="sticky top-0 border-b border-line-strong bg-surface py-2.5 text-right text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                    "Sự cố"
                                </th>
                            </tr>
                        </thead>
                        <tbody>
                            {value.ranking.iter().map(|row| {
                                let name = row
                                    .get("driverName")
                                    .and_then(Value::as_str)
                                    .unwrap_or_default()
                                    .to_string();
                                let trips = field_int(row, "trips");
                                let completed = field_int(row, "completed");
                                let km = row
                                    .get("distanceKm")
                                    .and_then(Value::as_f64)
                                    .or_else(|| row.get("distanceKm").and_then(Value::as_i64).map(|v| v as f64))
                                    .unwrap_or_default();
                                let on_time = row
                                    .get("onTimeRate")
                                    .and_then(Value::as_f64)
                                    .or_else(|| row.get("onTimeRate").and_then(Value::as_i64).map(|v| v as f64))
                                    .unwrap_or_default();
                                let incidents = field_int(row, "incidents");
                                view! {
                                    <tr class="border-b border-line transition-colors hover:bg-surface-alt">
                                        <td class="py-2.5">
                                            <span class="text-ink">{name}</span>
                                        </td>
                                        <td class="py-2.5 text-right tabular-nums text-ink">
                                            {format!("{trips}")}
                                        </td>
                                        <td class="py-2.5 text-right tabular-nums text-ink">
                                            {format!("{completed}")}
                                        </td>
                                        <td class="py-2.5 text-right tabular-nums text-ink">
                                            {format!("{km:.1}")}
                                        </td>
                                        <td class="py-2.5 text-right tabular-nums text-ink">
                                            {format!("{on_time:.0}%")}
                                        </td>
                                        <td class="py-2.5 text-right tabular-nums text-ink">
                                            {format!("{incidents}")}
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
                <Panel title="Chuyến" label="30 NGÀY">
                    <StatRow stats=trip_stats />
                </Panel>

                <Panel title="Đội xe" label="30 NGÀY">
                    <StatRow stats=fleet_stats />
                </Panel>

                <Panel title="Xếp hạng tài xế" label="THÁNG">
                    {ranking_view}
                </Panel>
                </div>
            }
            .into_any()
        }}
    }
}
