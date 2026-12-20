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
use shared::series::daily_sums;
use ui::{
    order_status_label, AreaChart, ErrorState, LoadingRows, MetricCard, MetricTone, MiniCard,
    PageBar, Panel, Series, StatusTone, TargetBar,
};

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

fn count_status(rows: &[Value], status: &str) -> usize {
    rows.iter()
        .filter(|row| text_of(row, "status") == status)
        .count()
}

#[derive(Debug, Clone, Default)]
struct Board {
    unassigned: Vec<Value>,
    trips: Vec<Value>,
    sos: Vec<Value>,
    drivers: Vec<Value>,
    vehicles: Vec<Value>,
    /// Nhãn ngày + số chuyến tạo trong ngày (7 ngày gần nhất).
    trip_labels: Vec<String>,
    trip_points: Vec<f64>,
}

async fn load() -> Result<Board, String> {
    let unassigned = api::get(Portal::Logistics, "/logistics/dispatch/unassigned-orders")
        .await
        .map_err(|error| error.message())?;
    let trips = api::get(Portal::Logistics, "/logistics/trips?limit=100")
        .await
        .map_err(|error| error.message())?;
    let sos = api::get(Portal::Logistics, "/logistics/sos?limit=100")
        .await
        .map_err(|error| error.message())?;
    let drivers = api::get(Portal::Logistics, "/drivers")
        .await
        .map_err(|error| error.message())?;
    let vehicles = api::get(Portal::Logistics, "/vehicles?limit=200")
        .await
        .map_err(|error| error.message())?;

    let trip_rows = rows_of(&trips);
    // Chuyến theo ngày tạo — lấy từ chính danh sách chuyến, không gọi thêm route
    // thống kê (backend không có). Danh sách giới hạn 100 nên nhãn chỉ nói
    // "100 chuyến gần nhất", không nói "toàn bộ".
    let (trip_labels, trip_points) = daily_sums(&trip_rows, "createdAt", "", 7);

    Ok(Board {
        unassigned: rows_of(&unassigned),
        trips: trip_rows,
        sos: rows_of(&sos),
        drivers: rows_of(&drivers),
        vehicles: rows_of(&vehicles),
        trip_labels,
        trip_points,
    })
}

#[component]
pub fn DashboardPage() -> impl IntoView {
    let (board, set_board) = signal(None::<Board>);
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
                    set_board.set(Some(value));
                    set_error.set(None);
                }
                Err(message) => {
                    set_error.set(Some(message));
                    set_board.set(None);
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
                return view! { <ErrorState message=message on_retry=retry /> }.into_any();
            }
            let Some(value) = board.get() else {
                return view! {
                    <Panel title="Việc cần làm" label="ƯU TIÊN">
                        <ul class="divide-y divide-line border-y border-line">
                            <li>
                                <a
                                    href=Portal::Logistics.href("/dispatch")
                                    class="flex items-center justify-between gap-4 py-2.5 hover:bg-surface-alt"
                                >
                                    <span class="text-[12px] text-ink">"Gán đơn vào chuyến"</span>
                                    <span class="tabular-nums text-[15px] font-semibold text-ink-soft">"0"</span>
                                </a>
                            </li>
                            <li>
                                <a
                                    href=Portal::Logistics.href("/sos")
                                    class="flex items-center justify-between gap-4 py-2.5 hover:bg-surface-alt"
                                >
                                    <span class="text-[12px] text-ink">"Xử lý cảnh báo SOS"</span>
                                    <span class="tabular-nums text-[15px] font-semibold text-ink-soft">"0"</span>
                                </a>
                            </li>
                            <li>
                                <a
                                    href=Portal::Logistics.href("/map")
                                    class="flex items-center justify-between gap-4 py-2.5 hover:bg-surface-alt"
                                >
                                    <span class="text-[12px] text-ink">"Xem vị trí xe"</span>
                                    <span class="tabular-nums text-[15px] font-semibold text-ink-soft">"0"</span>
                                </a>
                            </li>
                        </ul>
                    </Panel>
                }
                .into_any();
            };

            let unassigned = value.unassigned.len();
            let active_trips = count_status(&value.trips, "DISPATCHED")
                + count_status(&value.trips, "IN_PROGRESS");
            let open_sos = count_status(&value.sos, "OPEN") + count_status(&value.sos, "ACKNOWLEDGED");
            let available_drivers = count_status(&value.drivers, "AVAILABLE");
            let vehicles_running = count_status(&value.vehicles, "IN_USE");

            let priority = vec![
                (
                    Portal::Logistics.href("/dispatch"),
                    "Gán đơn vào chuyến".to_string(),
                    unassigned,
                    !value.unassigned.is_empty(),
                ),
                (
                    Portal::Logistics.href("/sos"),
                    "Xử lý cảnh báo SOS".to_string(),
                    open_sos,
                    open_sos > 0,
                ),
                (
                    Portal::Logistics.href("/map"),
                    "Xem vị trí xe".to_string(),
                    vehicles_running,
                    vehicles_running > 0,
                ),
            ];

            let statuses: [(&str, StatusTone); 5] = [
                ("PLANNED", StatusTone::Warning),
                ("DISPATCHED", StatusTone::Info),
                ("IN_PROGRESS", StatusTone::Info),
                ("COMPLETED", StatusTone::Success),
                ("CANCELLED", StatusTone::Danger),
            ];

            let vehicle_total = value.vehicles.len().max(1);
            let running_pct = vehicles_running as f64 / vehicle_total as f64 * 100.0;
            let on_time_pct = if value.trips.is_empty() {
                0.0
            } else {
                count_status(&value.trips, "COMPLETED") as f64 / value.trips.len() as f64 * 100.0
            };
            let backlog_tone = if unassigned > 0 {
                MetricTone::Warning
            } else {
                MetricTone::Default
            };
            let sos_tone = if open_sos > 0 {
                MetricTone::Danger
            } else {
                MetricTone::Default
            };
            let trips_empty = value.trips.is_empty();
            let trip_total = value.trips.len() as f64;
            let trip_series: Vec<(String, f64)> = statuses
                .into_iter()
                .map(|(status, _)| {
                    (
                        order_status_label(status).to_string(),
                        count_status(&value.trips, status) as f64,
                    )
                })
                .collect();

            let trip_labels = value.trip_labels.clone();
            let trip_points = value.trip_points.clone();
            let trip_chart = vec![Series::new("Chuyến tạo", trip_points.clone())];
            let vehicle_tone = if vehicles_running == 0 {
                StatusTone::Neutral
            } else {
                StatusTone::Info
            };
            let vehicle_count = value.vehicles.len() as f64;
            let driver_count = value.drivers.len() as f64;
            let completed_trips = count_status(&value.trips, "COMPLETED") as f64;

            view! {
                <PageBar
                    eyebrow="01 · ĐIỀU PHỐI HÔM NAY"
                    title="Bảng điều khiển đội xe"
                    description="Việc cần làm, tỉ lệ xe đang chạy và chuyến theo trạng thái."
                />

                <div class="sl-stagger mt-5 grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
                    <MetricCard
                        label="Đơn chưa gán"
                        icon="ĐƠN"
                        value=format_number(unassigned as f64)
                        unit="đơn"
                        tone=backlog_tone
                    />
                    <MetricCard
                        label="Chuyến đang chạy"
                        icon="CX"
                        featured=true
                        value=format_number(active_trips as f64)
                        unit="chuyến"
                        tone=MetricTone::Default
                    />
                    <MetricCard
                        label="SOS đang mở"
                        icon="SOS"
                        value=format_number(open_sos as f64)
                        unit="cảnh báo"
                        tone=sos_tone
                    />
                    <MetricCard
                        label="Tài xế rảnh"
                        icon="TX"
                        value=format_number(available_drivers as f64)
                        unit=format!("/ {} tài xế", format_number(driver_count))
                        tone=MetricTone::Default
                    />
                </div>

                <div class="sl-stagger mt-4 grid items-start gap-4 lg:grid-cols-[1.85fr_1fr]">
                    <Panel
                        title="Chuyến tạo trong 7 ngày"
                        label="NHỊP ĐIỀU PHỐI"
                        action=view! {
                            <span class="font-mono text-[10px] tabular-nums text-ink-faint">
                                {format!("{} chuyến gần nhất", format_number(trip_total))}
                            </span>
                        }.into_any()
                    >
                        <AreaChart
                            labels=trip_labels
                            series=trip_chart
                            empty="Chưa có chuyến nào trong 100 chuyến gần nhất.".to_string()
                        />
                    </Panel>

                    <Panel title="Chuẩn điều phối" label="MỤC TIÊU">
                        <div class="flex flex-col gap-2">
                            <TargetBar
                                label="Xe đang chạy trên tổng đội"
                                value=format!("{running_pct:.0}%")
                                target=format!(
                                    "{} / {} xe",
                                    format_number(vehicles_running as f64),
                                    format_number(vehicle_count),
                                )
                                pct=running_pct
                                tone=vehicle_tone
                            />
                            <TargetBar
                                label="Chuyến hoàn tất"
                                value=format!("{on_time_pct:.0}%")
                                target=format!(
                                    "{} / {} chuyến",
                                    format_number(completed_trips),
                                    format_number(trip_total),
                                )
                                pct=on_time_pct
                                target_pct=100.0
                                tone={
                                    if on_time_pct >= 90.0 {
                                        StatusTone::Success
                                    } else {
                                        StatusTone::Info
                                    }
                                }
                            />
                        </div>

                        <div class="mt-3 border-t border-line pt-2.5">
                            <p class="font-mono text-[9px] uppercase tracking-[0.1em] text-ink-faint">
                                "CHUYẾN THEO TRẠNG THÁI"
                            </p>
                            {if trips_empty {
                                view! {
                                    <p class="py-2 text-[11px] text-ink-soft">"Chưa có chuyến nào."</p>
                                }
                                .into_any()
                            } else {
                                let max = trip_series.iter().map(|(_, c)| *c).fold(0.0_f64, f64::max);
                                view! {
                                    <ul class="mt-1 flex flex-col gap-1.5">
                                        {trip_series.iter().map(|(label, count)| {
                                            let pct = if max > 0.0 { count / max * 100.0 } else { 0.0 };
                                            view! {
                                                <li class="flex flex-col gap-1">
                                                    <div class="flex items-baseline justify-between gap-3">
                                                        <span class="text-[11px] text-ink">{label.clone()}</span>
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
                                }
                                .into_any()
                            }}
                        </div>
                    </Panel>
                </div>

                <div class="sl-stagger mt-4 grid items-start gap-4 lg:grid-cols-[1.85fr_1fr]">
                    <Panel title="Việc cần làm" label="ƯU TIÊN">
                        <ul class="divide-y divide-line border-y border-line">
                            {priority.into_iter().map(|(href, label, count, hot)| view! {
                                <li>
                                    <a href=href class="flex items-center justify-between gap-4 py-2.5 hover:bg-surface-alt">
                                        <span class="text-[12px] text-ink">{label}</span>
                                        <span class=if hot {
                                            "tabular-nums text-[15px] font-semibold text-danger"
                                        } else {
                                            "tabular-nums text-[15px] font-semibold text-ink-soft"
                                        }>
                                            {count}
                                        </span>
                                    </a>
                                </li>
                            }).collect_view()}
                        </ul>
                    </Panel>

                    <Panel title="Đội xe" label="SẴN SÀNG">
                        <div class="sl-stagger grid gap-2">
                            <MiniCard
                                title="Tài xế rảnh"
                                subtitle=format!("{} tài xế trong đội", format_number(driver_count))
                                tone={
                                    if available_drivers > 0 {
                                        StatusTone::Success
                                    } else {
                                        StatusTone::Neutral
                                    }
                                }
                                meta=format_number(available_drivers as f64)
                            />
                            <MiniCard
                                title="Xe đang chạy"
                                subtitle=format!("{} xe trong đội", format_number(vehicle_count))
                                tone=vehicle_tone
                                meta=format_number(vehicles_running as f64)
                            />
                            <MiniCard
                                title="Đơn chờ gán chuyến"
                                subtitle="hàng đợi điều phối"
                                tone={
                                    if unassigned > 0 {
                                        StatusTone::Warning
                                    } else {
                                        StatusTone::Neutral
                                    }
                                }
                                meta=format_number(unassigned as f64)
                            />
                        </div>
                    </Panel>
                </div>
            }
            .into_any()
        }}
    }
}
