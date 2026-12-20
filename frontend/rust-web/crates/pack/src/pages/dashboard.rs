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

//! Bảng điều khiển trạm đóng gói — ĐỌC số liệu của **chính trạm này**.
//!
//! Trước đây app Trạm đóng gói chỉ có hai màn: hàng chờ và nhật ký. Người làm
//! trạm không có chỗ nào thấy "hôm nay đóng được bao nhiêu kiện, còn bao nhiêu
//! đơn chờ, nhịp đóng theo ngày ra sao" — trong khi mọi app khác đều có
//! dashboard. Trang này bù đúng phần đó, và chỉ đọc dữ liệu trạm đóng gói thật:
//!
//! - `GET /orders?status=PICKING` — đơn đã soạn xong, đang chờ đóng kiện.
//! - `GET /inventory/ops/pack-log` — từng lần cân/đóng kiện (mốc thời gian thật).
//!
//! Không bịa số: hàng chờ rỗng thì nói rỗng, nhật ký rỗng thì nói rỗng.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;

use shared::api;
use shared::auth::Portal;
use shared::format::{format_datetime, format_number};
use shared::series::daily_sums;
use ui::{
    AreaChart, ErrorState, FeedEntry, FeedList, LoadingRows, MetricCard, MetricTone, PageBar,
    Panel, Series, StatusTone, TargetBar,
};

fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| value.as_array().cloned())
        .unwrap_or_default()
}

fn text_of(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn number_of(row: &Value, key: &str) -> f64 {
    row.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

/// Tên kho của một lần đóng kiện: backend lồng `warehouse` (có `name`), bản ghi
/// cũ chỉ có `warehouseId`. `None` khi không đọc được tên nào.
fn warehouse_name(row: &Value) -> Option<String> {
    row.get("warehouse")
        .and_then(|value| value.get("name"))
        .and_then(Value::as_str)
        .or_else(|| row.get("warehouseName").and_then(Value::as_str))
        .map(str::to_string)
        .filter(|value| !value.trim().is_empty())
}

/// Tiền tố ngày ISO `YYYY-MM-DD` của một mốc thời gian; rỗng khi không đủ
/// dạng ngày.
///
/// Không trả phần đầu của chuỗi ngắn: "2026" mà nhận là ngày thì mọi bản ghi
/// cùng năm bị gộp vào một "ngày", và con số "hôm nay" thành số của cả năm.
fn day_key(value: &str) -> &str {
    let candidate = value.get(0..10).unwrap_or_default();
    let shaped = candidate.len() == 10
        && candidate.as_bytes()[4] == b'-'
        && candidate.as_bytes()[7] == b'-'
        && candidate
            .bytes()
            .enumerate()
            .all(|(index, byte)| matches!(index, 4 | 7) || byte.is_ascii_digit());
    if shaped {
        candidate
    } else {
        ""
    }
}

#[component]
pub fn PackDashboard() -> impl IntoView {
    let (queue, set_queue) = signal(Vec::<Value>::new());
    let (logs, set_logs) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);

    let load = move || {
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            // Hai lời gọi độc lập: hàng chờ lỗi không được làm mất nhật ký.
            let queue_result = api::get(Portal::Pack, "/orders?status=PICKING&limit=200").await;
            let log_result = api::get(Portal::Pack, "/inventory/ops/pack-log").await;
            match (queue_result, log_result) {
                (Ok(queue), Ok(logs)) => {
                    set_queue.set(rows_of(&queue));
                    set_logs.set(rows_of(&logs));
                    set_loading.set(false);
                }
                (Err(err), _) | (_, Err(err)) => {
                    set_error.set(Some(err.message()));
                    set_loading.set(false);
                }
            }
        });
    };
    load();
    let retry = Callback::new(move |_: ()| load());

    view! {
        <PageBar
            eyebrow="01 · TRẠM HÔM NAY"
            title="Bảng điều khiển trạm"
            description="Hàng chờ, nhịp đóng kiện và lần cân gần nhất."
        />

        {move || {
            if loading.get() {
                return view! {
                    <div class="mt-6">
                        <LoadingRows columns=4 rows=3 />
                    </div>
                }
                .into_any();
            }
            if let Some(message) = error.get() {
                return view! {
                    <div class="mt-6 max-w-2xl">
                        <ErrorState message=message on_retry=retry />
                    </div>
                }
                .into_any();
            }

            let queue = queue.get();
            let logs = logs.get();
            let queue_count = queue.len();
            let log_count = logs.len();
            let total_grams: f64 = logs.iter().map(|row| number_of(row, "weightGrams")).sum();
            // Trung bình chỉ tính trên lần **có** cân nặng: chia cho cả số lần
            // không cân sẽ kéo con số trung bình xuống một cách giả tạo.
            let weighed = logs
                .iter()
                .filter(|row| number_of(row, "weightGrams") > 0.0)
                .count();
            let avg_grams = if weighed > 0 {
                total_grams / weighed as f64
            } else {
                0.0
            };

            // Mốc "hôm nay" lấy từ bản ghi mới nhất, không từ đồng hồ máy: nhật
            // ký là dữ liệu thật, còn đồng hồ trình duyệt có thể lệch múi giờ.
            let latest_day = logs
                .iter()
                .map(|row| text_of(row, "createdAt"))
                .map(|value| day_key(&value).to_string())
                .filter(|value| !value.is_empty())
                .max()
                .unwrap_or_default();
            let packed_latest = logs
                .iter()
                .filter(|row| day_key(&text_of(row, "createdAt")) == latest_day)
                .count();

            // Nhịp đóng kiện theo ngày, từ chính nhật ký.
            let (labels, points) = daily_sums(&logs, "createdAt", "", 14);
            let chart_total: f64 = points.iter().sum();
            let days = labels.len();
            let per_day = if days > 0 {
                chart_total / days as f64
            } else {
                0.0
            };

            let mut warehouses: Vec<String> = logs.iter().filter_map(warehouse_name).collect();
            warehouses.sort();
            warehouses.dedup();

            let queue_tone = if queue_count > 0 {
                MetricTone::Warning
            } else {
                MetricTone::Default
            };
            let avg_text = if weighed > 0 {
                format!("{avg_grams:.0} g")
            } else {
                "—".to_string()
            };

            let feed: Vec<FeedEntry> = logs
                .iter()
                .take(8)
                .map(|row| {
                    let grams = number_of(row, "weightGrams");
                    let device = text_of(row, "deviceId");
                    let text = match (grams > 0.0, device.is_empty()) {
                        (true, false) => {
                            format!("Đóng kiện {} g · thiết bị {device}", format_number(grams))
                        }
                        (true, true) => format!("Đóng kiện {} g", format_number(grams)),
                        (false, false) => format!("Ghi nhận đóng kiện · thiết bị {device}"),
                        (false, true) => "Ghi nhận đóng kiện".to_string(),
                    };
                    FeedEntry::new(
                        "KIỆN",
                        text,
                        format_datetime(&text_of(row, "createdAt")),
                        if grams > 0.0 {
                            StatusTone::Success
                        } else {
                            StatusTone::Neutral
                        },
                    )
                })
                .collect();

            view! {
                <div class="mt-5 space-y-4">
                    <div class="sl-stagger grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
                        <MetricCard
                            label="Đơn chờ đóng"
                            icon="CH"
                            featured=true
                            value=format_number(queue_count as f64)
                            unit="đơn"
                            tone=queue_tone
                        />
                        <MetricCard
                            label="Lần đóng kiện"
                            icon="KIỆN"
                            value=format_number(log_count as f64)
                            unit="lần"
                        />
                        <MetricCard
                            label="Ngày gần nhất"
                            icon="NG"
                            value=format_number(packed_latest as f64)
                            unit="kiện"
                        />
                        <MetricCard
                            label="Cân nặng ghi nhận"
                            icon="KG"
                            value=format!("{:.1}", total_grams / 1000.0)
                            unit="kg"
                        />
                    </div>

                    <div class="sl-stagger grid items-start gap-4 lg:grid-cols-[1.85fr_1fr]">
                        <Panel
                            title="Nhịp đóng kiện theo ngày"
                            label="14 NGÀY GẦN NHẤT"
                            action=view! {
                                <span class="font-mono text-[10px] tabular-nums text-ink-faint">
                                    {format!(
                                        "{} lần · {} ngày",
                                        format_number(log_count as f64),
                                        format_number(days as f64),
                                    )}
                                </span>
                            }.into_any()
                        >
                            <AreaChart
                                labels=labels
                                series=vec![Series::new("Kiện", points)]
                                empty="Nhật ký đóng kiện chưa có bản ghi.".to_string()
                            />
                        </Panel>

                        <Panel title="Hàng chờ" label="CẦN LÀM">
                            <div class="flex flex-col gap-2 pt-1">
                                {if queue_count == 0 {
                                    view! {
                                        <p class="text-[11px] text-ink-soft">
                                            "Không còn đơn nào chờ đóng kiện."
                                        </p>
                                    }
                                    .into_any()
                                } else {
                                    view! {
                                        <TargetBar
                                            label="Đơn đang chờ đóng kiện"
                                            value=format!("{} đơn", format_number(queue_count as f64))
                                            pct=100.0
                                            tone=StatusTone::Warning
                                        />
                                    }
                                    .into_any()
                                }}
                                <div class="mt-1 grid grid-cols-2 gap-2">
                                    <MetricCard
                                        label="Kho có phát sinh"
                                        value=format_number(warehouses.len() as f64)
                                        unit="kho"
                                    />
                                    <MetricCard label="Trung bình mỗi kiện" value=avg_text />
                                </div>
                                <p class="mt-1 text-[11px] leading-5 text-ink-faint">
                                    {if days > 0 {
                                        format!("Trung bình {per_day:.1} kiện mỗi ngày có phát sinh.")
                                    } else {
                                        "Chưa đủ dữ liệu để tính nhịp đóng kiện.".to_string()
                                    }}
                                </p>
                            </div>
                        </Panel>
                    </div>

                    <div class="sl-stagger grid items-start gap-4 lg:grid-cols-[1.85fr_1fr]">
                        <Panel title="Lần đóng kiện gần đây" label="NHẬT KÝ">
                            <FeedList
                                entries=feed
                                empty="Chưa có lần đóng kiện nào.".to_string()
                            />
                        </Panel>

                        <Panel title="Đi tiếp" label="THAO TÁC">
                            <ul class="flex flex-col gap-2 pt-1 text-[11px]">
                                <li>
                                    <a
                                        class="font-medium text-accent underline decoration-accent/30 underline-offset-2"
                                        href=Portal::Pack.href("/station")
                                    >
                                        "Mở trạm đóng gói"
                                    </a>
                                    <span class="ml-2 text-ink-faint">"quét SKU và chốt kiện"</span>
                                </li>
                                <li>
                                    <a
                                        class="font-medium text-accent underline decoration-accent/30 underline-offset-2"
                                        href=Portal::Pack.href("/logs")
                                    >
                                        "Toàn bộ nhật ký"
                                    </a>
                                    <span class="ml-2 text-ink-faint">
                                        {format!("{} lần đóng kiện", format_number(log_count as f64))}
                                    </span>
                                </li>
                            </ul>
                        </Panel>
                    </div>
                </div>
            }
            .into_any()
        }}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn warehouse_name_reads_nested_object_then_flat_field() {
        let nested = json!({ "warehouse": { "name": "Main Warehouse 05" } });
        assert_eq!(
            warehouse_name(&nested).as_deref(),
            Some("Main Warehouse 05")
        );

        let flat = json!({ "warehouseName": "Kho Hà Nội" });
        assert_eq!(warehouse_name(&flat).as_deref(), Some("Kho Hà Nội"));

        // Bản ghi chỉ có id: không được bịa tên kho.
        let missing = json!({ "warehouseId": "abc" });
        assert_eq!(warehouse_name(&missing), None);

        let blank = json!({ "warehouse": { "name": "  " } });
        assert_eq!(warehouse_name(&blank), None);
    }

    #[test]
    fn rows_of_accepts_enveloped_and_bare_arrays() {
        assert_eq!(rows_of(&json!({ "data": [{ "id": "a" }] })).len(), 1);
        assert_eq!(rows_of(&json!([{ "id": "a" }, { "id": "b" }])).len(), 2);
        assert_eq!(rows_of(&Value::Null).len(), 0);
    }

    #[test]
    fn day_key_reads_iso_prefix_and_tolerates_short_strings() {
        assert_eq!(day_key("2026-12-12T21:06:17.059Z"), "2026-12-12");
        assert_eq!(day_key("2026-12-12"), "2026-12-12");
        // Chuỗi không đủ dạng ngày không được nhận: "2026" gộp cả năm thành
        // một ngày và làm con số "ngày gần nhất" sai.
        assert_eq!(day_key(""), "");
        assert_eq!(day_key("2026"), "");
        assert_eq!(day_key("12/12/2026"), "");
    }
}
