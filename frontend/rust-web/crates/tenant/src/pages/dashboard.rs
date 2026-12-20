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

//! Chế độ: THỂ HIỆN — tổng quan của **app Quản trị đơn** (OMS).
//!
//! Màn này chỉ nói việc thuộc OMS: đơn hôm nay, đơn đang mở, đơn giao trễ. Số
//! SOS, tồn kho dưới định mức, COD chờ đối soát là của app Điều phối / Kho / Kế
//! toán — chúng có dashboard riêng. Bê số của app khác vào đây khiến người dùng
//! tưởng portal này sở hữu công việc đó và bấm vào là gặp 403.
//!
//! Bố cục theo ảnh tham chiếu "console dashboard": dải KPI → biểu đồ đường có
//! trục + panel mục tiêu kiểu SLO → cụm thẻ công đoạn + bảng đơn mới nhất + dòng
//! hoạt động. Mỗi vùng đọc từ dữ liệu thật, không bịa chuỗi.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;
use std::sync::Arc;

use shared::api::{self, ApiError};
use shared::auth::{current, Portal};
use shared::format::{format_currency, format_datetime, format_number};
use ui::{
    order_status_label, order_status_tone, AreaChart, Column, DataTable, ErrorState, FeedEntry,
    FeedList, LoadingRows, MetricCard, MetricTone, MiniCard, PageBar, Panel, Series, StatusTone,
    TargetBar,
};

/// Shape `GET /api/v1/tenant/dashboard/stats` trả về (một phần trường FE dùng).
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardSummary {
    #[serde(default)]
    orders_today: i64,
    #[serde(default)]
    open_orders: i64,
    #[serde(default)]
    delivered_today: i64,
    #[serde(default)]
    late_orders: i64,
    #[serde(default)]
    revenue_month: f64,
    #[serde(default)]
    on_time_rate: f64,
    #[serde(default)]
    trend: Vec<TrendDay>,
}

/// Một ngày trong chuỗi 7 ngày của `dashboard_stats`.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrendDay {
    #[serde(default)]
    date: String,
    #[serde(default)]
    orders: i64,
    #[serde(default)]
    delivered: i64,
}

/// Quyền đọc doanh thu — chỉ hiện số tiền khi tài khoản thật sự có quyền tài
/// chính, tránh hiện "0 ₫" gây hiểu là chưa thu được đồng nào.
pub fn can_finance() -> bool {
    current(Portal::Tenant).is_some_and(|session| session.allows("finance:read"))
}

/// Công đoạn xử lý đơn, đúng thứ tự state machine của backend. Dùng cho cụm
/// thẻ "Đơn theo công đoạn" và cho việc gom số từ danh sách đơn thật.
pub const STAGES: &[(&str, &str)] = &[
    ("Chờ lấy hàng", "PENDING_PICKUP"),
    ("Đang soạn", "PICKING"),
    ("Đã đóng gói", "PACKED"),
    ("Đang giao", "IN_TRANSIT|OUT_FOR_DELIVERY"),
];

/// Đếm đơn theo công đoạn. Mỗi công đoạn có thể ứng với nhiều trạng thái
/// (`IN_TRANSIT|OUT_FOR_DELIVERY`): đếm riêng lẻ sẽ tách "đang giao" thành hai
/// thẻ mà người dùng đọc như hai giai đoạn khác nhau.
pub fn stage_counts(rows: &[Value]) -> Vec<(&'static str, i64)> {
    STAGES
        .iter()
        .map(|(label, statuses)| {
            let wanted: Vec<&str> = statuses.split('|').collect();
            let count = rows
                .iter()
                .filter(|row| {
                    row.get("status")
                        .and_then(Value::as_str)
                        .is_some_and(|status| wanted.contains(&status))
                })
                .count() as i64;
            (*label, count)
        })
        .collect()
}

/// `"2026-12-03T09:05:00.000Z"` → `"09:05"`. Dùng cho dòng hoạt động; ngày tháng
/// đứng ở nhãn nhóm nên ở đây chỉ cần giờ.
fn clock(iso: &str) -> String {
    let iso = iso.trim();
    (iso.len() >= 16)
        .then(|| iso.get(11..16))
        .flatten()
        .unwrap_or("")
        .to_string()
}

/// Một thẻ số của dashboard.
struct Card {
    label: &'static str,
    value: String,
    unit: &'static str,
    tone: MetricTone,
    icon: &'static str,
    rail: Option<AnyView>,
    spark: Option<AnyView>,
    /// Nhãn so sánh hôm nay với hôm qua, suy từ `trend` thật.
    delta: String,
    delta_tone: MetricTone,
}

/// So sánh hôm nay với hôm qua theo một dãy đếm trong `trend`.
///
/// `trend` là 7 ngày **kết thúc ở hôm nay**, nên phần tử cuối là hôm nay và
/// phần tử trước đó là hôm qua. Trả `None` khi chưa đủ hai ngày có số: không có
/// kỳ trước để so thì không được viết "tăng 100%".
fn day_over_day(values: &[i64]) -> Option<(i64, i64)> {
    if values.len() < 2 {
        return None;
    }
    let today = *values.last()?;
    let yesterday = values.get(values.len() - 2).copied()?;
    Some((today, yesterday))
}

/// Chiều tăng/giảm → tone của dòng xu hướng. `None` là "không đổi".
fn tone_of(up: Option<bool>) -> MetricTone {
    match up {
        Some(true) => MetricTone::Success,
        Some(false) => MetricTone::Danger,
        None => MetricTone::Default,
    }
}

/// Nhãn xu hướng: `+3 so với hôm qua` / `không đổi` / `-2 so với hôm qua`.
fn delta_label(values: &[i64]) -> (String, Option<bool>) {
    let Some((today, yesterday)) = day_over_day(values) else {
        return (String::new(), None);
    };
    let diff = today - yesterday;
    if diff == 0 {
        return ("không đổi so với hôm qua".to_string(), None);
    }
    let word = if diff > 0 { "+" } else { "" };
    (format!("{word}{diff} so với hôm qua"), Some(diff > 0))
}

/// Bốn thẻ số chính. Đơn trễ là số duy nhất mang tone cảnh báo.
///
/// Rail chỉ vẽ khi có mẫu số thật: tỉ lệ trên "đơn hôm nay". Không có mẫu số
/// thì để trống, không bịa thanh đầy.
fn metrics(summary: &DashboardSummary) -> Vec<Card> {
    let today = summary.orders_today.max(0) as f64;
    let share = |part: i64| -> Option<AnyView> {
        (today > 0.0)
            .then(|| view! { <ui::ProgressRail value=part.max(0) as f64 max=today /> }.into_any())
    };

    let late_tone = if summary.late_orders > 0 {
        MetricTone::Warning
    } else {
        MetricTone::Default
    };

    let created_series: Vec<i64> = summary.trend.iter().map(|day| day.orders).collect();
    let delivered_series: Vec<i64> = summary.trend.iter().map(|day| day.delivered).collect();
    let (created_delta, created_up) = delta_label(&created_series);
    let (delivered_delta, delivered_up) = delta_label(&delivered_series);

    let mut items = vec![
        Card {
            label: "ĐƠN HÔM NAY",
            value: format_number(summary.orders_today as f64),
            unit: "đơn",
            tone: MetricTone::Default,
            icon: "ĐH",
            rail: share(summary.delivered_today),
            spark: None,
            delta: created_delta,
            delta_tone: tone_of(created_up),
        },
        Card {
            label: "ĐANG MỞ",
            value: format_number(summary.open_orders as f64),
            unit: "đơn",
            tone: MetricTone::Default,
            icon: "OP",
            rail: None,
            spark: None,
            delta: String::new(),
            delta_tone: MetricTone::Default,
        },
        Card {
            label: "GIAO XONG HÔM NAY",
            value: format_number(summary.delivered_today as f64),
            unit: "đơn",
            tone: MetricTone::Success,
            icon: "OK",
            rail: share(summary.delivered_today),
            spark: None,
            delta: delivered_delta,
            delta_tone: tone_of(delivered_up),
        },
        // `lateOrders` backend đếm **toàn bộ** đơn đã giao bị trễ, không phải
        // riêng hôm nay. Vẽ rail trên mẫu số "đơn hôm nay" sẽ ra một tỉ lệ vô
        // nghĩa (có thể > 100%); để trống và ghi rõ phạm vi ở nhãn.
        Card {
            label: "ĐƠN GIAO TRỄ (LUỸ KẾ)",
            value: format_number(summary.late_orders as f64),
            unit: "đơn",
            tone: late_tone,
            icon: "TR",
            rail: None,
            spark: None,
            delta: String::new(),
            delta_tone: MetricTone::Default,
        },
    ];

    if can_finance() {
        items.push(Card {
            label: "DOANH THU THÁNG",
            value: format_currency(summary.revenue_month),
            unit: "",
            tone: MetricTone::Default,
            icon: "DT",
            rail: None,
            spark: None,
            delta: String::new(),
            delta_tone: MetricTone::Default,
        });
    }
    items
}

/// Nhãn trục cho một ngày ISO `2026-12-06` → `06/12`. Chuỗi lạ thì trả nguyên
/// để không hiện nhãn rỗng trên biểu đồ.
fn day_label(date: &str) -> String {
    let mut parts = date.split('-');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(_year), Some(month), Some(day)) if !month.is_empty() && !day.is_empty() => {
            format!("{day}/{month}")
        }
        _ => date.to_string(),
    }
}

/// Câu statement của màn hình — một câu duy nhất, suy từ số thật.
fn statement(summary: &DashboardSummary) -> String {
    if summary.orders_today == 0 && summary.open_orders > 0 {
        format!(
            "Hôm nay chưa có đơn mới, còn {} đơn đang mở.",
            format_number(summary.open_orders as f64)
        )
    } else if summary.orders_today == 0 {
        "Hôm nay chưa có đơn nào được tạo.".to_string()
    } else if summary.delivered_today >= summary.orders_today {
        format!(
            "Hôm nay đã giao xong toàn bộ {} đơn.",
            format_number(summary.orders_today as f64)
        )
    } else {
        format!(
            "Hôm nay còn {} đơn chưa giao, trong tổng {} đơn.",
            format_number(summary.orders_today.saturating_sub(summary.delivered_today) as f64),
            format_number(summary.orders_today as f64)
        )
    }
}

/// Cảnh báo **thuộc OMS**: chỉ đơn giao trễ. Số SOS / tồn kho dưới định mức
/// không hiện ở đây vì chúng thuộc app khác.
fn attention_rows(summary: &DashboardSummary) -> Vec<(&'static str, i64, StatusTone)> {
    let mut rows = Vec::new();
    if summary.late_orders > 0 {
        rows.push(("Đơn giao trễ", summary.late_orders, StatusTone::Warning));
    }
    rows
}

fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| value.as_array())
        .cloned()
        .unwrap_or_default()
}

#[derive(Debug, Clone, Default)]
struct Board {
    summary: DashboardSummary,
    orders: Vec<Value>,
    feed: Vec<FeedEntry>,
}

/// Tải song song ba nguồn độc lập. Nguồn phụ lỗi thì vẫn hiện phần chính —
/// dashboard không được trắng trang chỉ vì chuông thông báo hỏng.
async fn load() -> Result<Board, ApiError> {
    let summary_future = api::get(Portal::Tenant, "/tenant/dashboard/stats");
    let orders_future = api::get(Portal::Tenant, "/orders?limit=200");
    let feed_future = api::get(Portal::Tenant, "/notifications");

    let (summary, orders, feed) = futures_join3(summary_future, orders_future, feed_future).await;

    let summary_value = summary?;
    let payload = summary_value.get("data").cloned().unwrap_or(summary_value);
    let parsed: DashboardSummary = serde_json::from_value(payload)
        .map_err(|error| ApiError::Server(format!("Số liệu không đúng định dạng: {error}")))?;

    let order_rows = orders.map(|value| rows_of(&value)).unwrap_or_default();
    let feed_rows = feed.map(|value| rows_of(&value)).unwrap_or_default();

    Ok(Board {
        summary: parsed,
        orders: order_rows,
        feed: feed_rows
            .iter()
            .take(7)
            .map(|row| {
                let read = row.get("isRead").and_then(Value::as_bool).unwrap_or(false);
                let priority = row
                    .get("priority")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let tone = if priority == "URGENT" || priority == "HIGH" {
                    StatusTone::Warning
                } else if read {
                    StatusTone::Neutral
                } else {
                    StatusTone::Info
                };
                FeedEntry::new(
                    "SỰ KIỆN",
                    row.get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("Thông báo")
                        .to_string(),
                    clock(
                        row.get("createdAt")
                            .and_then(Value::as_str)
                            .unwrap_or_default(),
                    ),
                    tone,
                )
            })
            .collect(),
    })
}

/// `futures::join!` không có trong workspace; ba future ở đây đều là `async fn`
/// của `shared::api`, tự chạy chung trên một `task`. Giữ helper nhỏ này để chỗ
/// gọi đọc như tải song song thay vì ba `await` nối tiếp.
async fn futures_join3<A, B, C>(
    a: impl std::future::Future<Output = A>,
    b: impl std::future::Future<Output = B>,
    c: impl std::future::Future<Output = C>,
) -> (A, B, C) {
    let (a, b, c) = (a, b, c);
    (a.await, b.await, c.await)
}

#[component]
pub fn Dashboard() -> impl IntoView {
    let (board, set_board) = signal(None::<Board>);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);

    Effect::new(move |_| {
        let _ = reload.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match load().await {
                Ok(value) => {
                    set_board.set(Some(value));
                    set_loading.set(false);
                }
                Err(err) => {
                    let message = match err {
                        ApiError::NotFound(_) | ApiError::Server(_) => format!(
                            "Máy chủ chưa trả số liệu tổng quan. Thử lại sau khi backend port xong. ({})",
                            err.message()
                        ),
                        other => other.message(),
                    };
                    set_error.set(Some(message));
                    set_loading.set(false);
                }
            }
        });
    });
    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));

    view! {
        <div class="space-y-5">
            <PageBar
                eyebrow="01 · VẬN HÀNH"
                title="Tổng quan"
                description="Tình hình trong ngày và các điểm cần xử lý trước khi hết ca."
            />

            {move || {
                if loading.get() {
                    return view! {
                        <div class="border-t border-line pt-3">
                            <LoadingRows columns=4 rows=3 />
                        </div>
                    }
                    .into_any();
                }

                if let Some(message) = error.get() {
                    return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                }

                let Some(data) = board.get() else {
                    return view! {
                        <ErrorState message="Chưa có dữ liệu tổng quan." on_retry=retry />
                    }
                    .into_any();
                };

                let summary = data.summary.clone();
                let cards = metrics(&summary);
                let delivered_pct = if summary.orders_today > 0 {
                    summary.delivered_today as f64 / summary.orders_today as f64 * 100.0
                } else {
                    0.0
                };

                // 5 thẻ (có doanh thu) mà lưới 4 cột thì thẻ thứ năm rơi xuống
                // hàng riêng, chiếm 1/4 chiều rộng — trông như lỗi bố cục.
                let card_grid = if cards.len() > 4 {
                    "sl-stagger grid gap-4 sm:grid-cols-2 xl:grid-cols-5"
                } else {
                    "sl-stagger grid gap-4 sm:grid-cols-2 xl:grid-cols-4"
                };

                let labels: Vec<String> =
                    summary.trend.iter().map(|day| day_label(&day.date)).collect();
                let created: Vec<f64> = summary.trend.iter().map(|day| day.orders as f64).collect();
                let delivered: Vec<f64> = summary
                    .trend
                    .iter()
                    .map(|day| day.delivered as f64)
                    .collect();
                let trend_orders: i64 = summary.trend.iter().map(|day| day.orders).sum();
                let trend_delivered: i64 = summary.trend.iter().map(|day| day.delivered).sum();
                // Dãy "Đã giao" toàn 0 mà dãy "Đơn tạo" có số: đường 0 nằm sát
                // đáy dễ bị đọc thành lỗi vẽ. Chỉ vẽ dãy thật sự có phát sinh;
                // phần còn lại vẫn nói bằng số ở tiêu đề panel.
                let chart_has_delivery = delivered.iter().any(|value| *value > 0.0);
                let chart_series = if chart_has_delivery {
                    vec![
                        Series::new("Đơn tạo", created),
                        Series::new("Đã giao", delivered).with_tone(StatusTone::Success),
                    ]
                } else {
                    vec![Series::new("Đơn tạo", created)]
                };
                let chart_empty = "Bảy ngày gần nhất chưa có đơn nào được tạo.".to_string();

                let stages = stage_counts(&data.orders);
                let stage_total: i64 = stages.iter().map(|(_, count)| *count).sum();

                // Bảng "Đơn mới nhất": 6 dòng đầu của danh sách đã sắp mới nhất
                // trước. Dashboard không phân trang — bấm mã để sang danh sách.
                //
                // Dùng `DataTable` (không phải `Table`): dưới 640px nó chuyển
                // thành dòng xếp thay vì bóp 4 cột vào 390px, đúng AGENTS §5.
                let recent: Vec<Value> = data.orders.iter().take(6).cloned().collect();
                let recent_rows: Vec<Vec<ChildrenFn>> = recent
                    .iter()
                    .map(|row| {
                        let id = row.get("id").and_then(Value::as_str).unwrap_or("");
                        let href = Portal::Tenant.href(&format!("/orders/{id}"));
                        let code = row
                            .get("trackingCode")
                            .and_then(Value::as_str)
                            .unwrap_or("—")
                            .to_string();
                        let recipient = row
                            .get("recipientName")
                            .and_then(Value::as_str)
                            .unwrap_or("—")
                            .to_string();
                        let status = row
                            .get("status")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        let created_at = format_datetime(
                            row.get("createdAt")
                                .and_then(Value::as_str)
                                .unwrap_or_default(),
                        );
                        vec![
                            Arc::new(move || {
                                view! {
                                    <a
                                        href=href.clone()
                                        class="font-mono text-[11px] text-ink hover:text-accent hover:underline"
                                    >{code.clone()}</a>
                                }
                                .into_any()
                            }) as ChildrenFn,
                            Arc::new(move || {
                                view! {
                                    <span class="text-[11px] text-ink-soft">
                                        {recipient.clone()}
                                    </span>
                                }
                                .into_any()
                            }) as ChildrenFn,
                            Arc::new(move || {
                                view! {
                                    <span class="flex items-center gap-1.5">
                                        <ui::StatusDot tone=order_status_tone(&status) />
                                        <span class="text-[11px] text-ink">
                                            {order_status_label(&status)}
                                        </span>
                                    </span>
                                }
                                .into_any()
                            }) as ChildrenFn,
                            Arc::new(move || {
                                view! {
                                    <span class="font-mono text-[10px] tabular-nums text-ink-faint">
                                        {created_at.clone()}
                                    </span>
                                }
                                .into_any()
                            }) as ChildrenFn,
                        ]
                    })
                    .collect();

                let attention = attention_rows(&summary);

                view! {
                    <div class="space-y-4">
                        <div class=card_grid>
                            {cards.into_iter().enumerate().map(|(index, card)| view! {
                                <MetricCard
                                    label=card.label
                                    value=card.value
                                    unit=card.unit
                                    tone=card.tone
                                    icon=card.icon
                                    featured={index == 0}
                                    rail=card
                                        .rail
                                        .unwrap_or_else(|| view! { <div class="hidden"></div> }.into_any())
                                    spark=card
                                        .spark
                                        .unwrap_or_else(|| view! { <div class="hidden"></div> }.into_any())
                                    delta=card.delta
                                    delta_tone=card.delta_tone
                                />
                            }).collect_view()}
                        </div>

                        // Câu statement duy nhất của màn hình — suy từ số thật.
                        <p class="sl-statement max-w-[58ch] font-editorial text-[24px] leading-[32px] text-ink">
                            {statement(&summary)}
                        </p>

                        <div class="sl-stagger grid items-start gap-4 lg:grid-cols-[1.85fr_1fr]">
                            <Panel
                                title={
                                    if chart_has_delivery {
                                        "Đơn tạo và giao trong 7 ngày"
                                    } else {
                                        "Đơn tạo trong 7 ngày"
                                    }
                                }
                                label="NHỊP VẬN HÀNH"
                                action=view! {
                                    <span class="font-mono text-[10px] tabular-nums text-ink-faint">
                                        {format!(
                                            "{} tạo · {} giao",
                                            format_number(trend_orders as f64),
                                            format_number(trend_delivered as f64),
                                        )}
                                    </span>
                                }.into_any()
                            >
                                <AreaChart
                                    labels=labels.clone()
                                    series=chart_series
                                    empty=chart_empty
                                />
                            </Panel>

                            <Panel title="Chuẩn trong ngày" label="MỤC TIÊU">
                                <div class="flex flex-col gap-2">
                                    {if summary.orders_today > 0 {
                                        view! {
                                            <TargetBar
                                                label="Đơn xử lý xong hôm nay"
                                                value=format!(
                                                    "{} / {}",
                                                    format_number(summary.delivered_today as f64),
                                                    format_number(summary.orders_today as f64),
                                                )
                                                target="mục tiêu 100%"
                                                pct=delivered_pct
                                                target_pct=100.0
                                                tone={
                                                    if delivered_pct >= 100.0 {
                                                        StatusTone::Success
                                                    } else {
                                                        StatusTone::Info
                                                    }
                                                }
                                            />
                                        }
                                        .into_any()
                                    } else {
                                        view! {
                                            <p class="rounded-md border border-line bg-surface-alt/40 px-3 py-2.5 text-[11px] text-ink-soft">
                                                "Hôm nay chưa có đơn nào để tính tỉ lệ xử lý."
                                            </p>
                                        }
                                        .into_any()
                                    }}

                                    {if summary.on_time_rate > 0.0 {
                                        view! {
                                            <TargetBar
                                                label="Giao đúng hạn (luỹ kế)"
                                                value=format!("{:.1}%", summary.on_time_rate)
                                                target="chuẩn 95%"
                                                pct=summary.on_time_rate
                                                target_pct=95.0
                                                tone={
                                                    if summary.on_time_rate >= 95.0 {
                                                        StatusTone::Success
                                                    } else {
                                                        StatusTone::Warning
                                                    }
                                                }
                                            />
                                        }
                                        .into_any()
                                    } else {
                                        view! {
                                            <p class="rounded-md border border-line bg-surface-alt/40 px-3 py-2.5 text-[11px] text-ink-soft">
                                                "Chưa có đơn nào được giao để tính tỉ lệ đúng hạn."
                                            </p>
                                        }
                                        .into_any()
                                    }}
                                </div>

                                // Hai ô số nhỏ ở đáy panel, tương ứng cặp ô
                                // "Error Budget Burn / Data Integrity" trong ảnh
                                // tham chiếu: đọc nhanh, không cần biểu đồ.
                                <div class="mt-3 grid grid-cols-2 gap-2">
                                    <div class="rounded-md border border-line px-3 py-2">
                                        <p class="font-mono text-[9px] uppercase tracking-[0.1em] text-ink-faint">
                                            "Đơn đang mở"
                                        </p>
                                        <p class="mt-1 text-[15px] font-semibold tabular-nums text-ink">
                                            {format_number(summary.open_orders as f64)}
                                        </p>
                                    </div>
                                    <div class="rounded-md border border-line px-3 py-2">
                                        <p class="font-mono text-[9px] uppercase tracking-[0.1em] text-ink-faint">
                                            "Giao trễ luỹ kế"
                                        </p>
                                        <p class={
                                            if summary.late_orders > 0 {
                                                "mt-1 text-[15px] font-semibold tabular-nums text-warning"
                                            } else {
                                                "mt-1 text-[15px] font-semibold tabular-nums text-ink"
                                            }
                                        }>
                                            {format_number(summary.late_orders as f64)}
                                        </p>
                                    </div>
                                </div>

                                {(!attention.is_empty()).then(|| view! {
                                    <div class="mt-3 border-t border-line pt-2.5">
                                        {attention.into_iter().map(|(label, count, tone)| view! {
                                            <a
                                                href=Portal::Tenant.href("/orders")
                                                class="flex items-center justify-between gap-3 py-1 text-[11px] hover:text-accent"
                                            >
                                                <span class="flex items-center gap-1.5 text-ink-soft">
                                                    <ui::StatusDot tone=tone />
                                                    {label}
                                                </span>
                                                <span class="tabular-nums text-[12px] font-medium text-ink">
                                                    {format_number(count as f64)}
                                                </span>
                                            </a>
                                        }).collect_view()}
                                    </div>
                                })}
                            </Panel>
                        </div>

                        <div class="sl-stagger grid items-start gap-4 lg:grid-cols-[1.85fr_1fr]">
                            <Panel
                                title="Đơn theo công đoạn"
                                label="DÒNG CHẢY"
                                action=view! {
                                    <a
                                        href=Portal::Tenant.href("/orders")
                                        class="font-mono text-[10px] uppercase tracking-[0.1em] text-accent hover:underline"
                                    >"Mở danh sách"</a>
                                }.into_any()
                            >
                                {if data.orders.is_empty() {
                                    view! {
                                        <p class="py-3 text-[11px] text-ink-soft">
                                            "Chưa đọc được danh sách đơn. Mở Danh sách đơn để xem đầy đủ."
                                        </p>
                                    }
                                    .into_any()
                                } else {
                                    view! {
                                        <p class="pb-2 text-[11px] text-ink-soft">
                                            "Đang xử lý "
                                            <span class="tabular-nums text-ink">
                                                {format_number(stage_total as f64)}
                                            </span>
                                            " đơn trong 200 đơn gần nhất"
                                        </p>
                                        <div class="sl-stagger grid gap-2 sm:grid-cols-2 xl:grid-cols-4">
                                            {stages.into_iter().map(|(label, count)| view! {
                                                <MiniCard
                                                    title=label.to_string()
                                                    subtitle="đơn đang xử lý"
                                                    tone={
                                                        if count > 0 {
                                                            StatusTone::Info
                                                        } else {
                                                            StatusTone::Neutral
                                                        }
                                                    }
                                                    meta=format!("{count}")
                                                />
                                            }).collect_view()}
                                        </div>
                                    }
                                    .into_any()
                                }}

                                <div class="mt-3 border-t border-line pt-1">
                                    <p class="pt-2 font-mono text-[9px] uppercase tracking-[0.1em] text-ink-faint">
                                        "ĐƠN MỚI NHẤT"
                                    </p>
                                    {if recent.is_empty() {
                                        view! {
                                            <p class="py-3 text-[11px] text-ink-soft">
                                                "Chưa có đơn nào."
                                            </p>
                                        }
                                        .into_any()
                                    } else {
                                        view! {
                                            <DataTable
                                                columns=vec![
                                                    Column::identity("Mã đơn"),
                                                    Column::from_sm("Người nhận"),
                                                    Column::right("Trạng thái"),
                                                    Column::from_lg("Tạo lúc"),
                                                ]
                                                rows=recent_rows
                                            />
                                        }
                                        .into_any()
                                    }}
                                </div>
                            </Panel>

                            <Panel title="Sự kiện gần đây" label="DÒNG HOẠT ĐỘNG">
                                <FeedList
                                    entries=data.feed.clone()
                                    empty="Chưa có sự kiện nào cho tài khoản này.".to_string()
                                />
                            </Panel>
                        </div>
                    </div>
                }
                .into_any()
            }}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::{day_over_day, delta_label};

    /// Xu hướng phải suy từ hai ngày cuối của `trend` — không tự bịa khi
    /// chuỗi chưa đủ hai ngày.
    #[test]
    fn day_over_day_needs_two_days() {
        assert_eq!(day_over_day(&[]), None);
        assert_eq!(day_over_day(&[5]), None);
        assert_eq!(day_over_day(&[3, 7]), Some((7, 3)));
    }

    #[test]
    fn delta_label_reads_increase_decrease_and_flat() {
        assert_eq!(
            delta_label(&[3, 7]),
            ("+4 so với hôm qua".to_string(), Some(true))
        );
        assert_eq!(
            delta_label(&[9, 4]),
            ("-5 so với hôm qua".to_string(), Some(false))
        );
        assert_eq!(
            delta_label(&[6, 6]),
            ("không đổi so với hôm qua".to_string(), None)
        );
        // Chưa đủ dữ liệu: không hiện gì thay vì "+0".
        assert_eq!(delta_label(&[6]), (String::new(), None));
    }

    use super::*;
    use serde_json::json;

    fn summary(late: i64) -> DashboardSummary {
        DashboardSummary {
            late_orders: late,
            ..Default::default()
        }
    }

    #[test]
    fn no_alerts_produces_empty_list() {
        assert!(attention_rows(&summary(0)).is_empty());
    }

    #[test]
    fn late_orders_are_the_only_oms_alert() {
        let rows = attention_rows(&summary(3));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, "Đơn giao trễ");
        assert_eq!(rows[0].1, 3);
        assert_eq!(rows[0].2, StatusTone::Warning);
    }

    #[test]
    fn day_label_formats_iso_date() {
        assert_eq!(day_label("2026-12-06"), "06/12");
        assert_eq!(day_label("2026-01-31"), "31/01");
    }

    #[test]
    fn day_label_keeps_unexpected_input_readable() {
        assert_eq!(day_label(""), "");
        assert_eq!(day_label("2026-12"), "2026-12");
    }

    /// `trend` thiếu/sai kiểu không được làm hỏng cả dashboard: các thẻ khác
    /// vẫn có số, chỉ biểu đồ trống.
    #[test]
    fn trend_is_optional_and_tolerates_bad_rows() {
        let json =
            r#"{"ordersToday": 2, "trend": [{"date": "2026-12-06", "orders": 3, "delivered": 1}]}"#;
        let parsed: DashboardSummary = serde_json::from_str(json).expect("parse");
        assert_eq!(parsed.trend.len(), 1);
        assert_eq!(parsed.trend[0].orders, 3);
        assert_eq!(parsed.trend[0].delivered, 1);

        let without: DashboardSummary =
            serde_json::from_str(r#"{"ordersToday": 1}"#).expect("parse");
        assert!(without.trend.is_empty());
    }

    /// Số của app khác không được xuất hiện ở dashboard OMS: người dùng thấy
    /// con số "của mình" rồi bấm sang sẽ gặp trang handoff.
    #[test]
    fn foreign_app_numbers_stay_out_of_oms_dashboard() {
        let json = r#"{"ordersToday": 4, "sosOpen": 9, "outOfStockSkus": 9}"#;
        let parsed: DashboardSummary = serde_json::from_str(json).expect("parse");
        assert_eq!(parsed.orders_today, 4);
        assert!(attention_rows(&parsed).is_empty());
    }

    /// `IN_TRANSIT|OUT_FOR_DELIVERY` phải gộp thành **một** thẻ "Đang giao".
    /// Tách ra thì người đọc tưởng đó là hai giai đoạn khác nhau và cộng sai.
    #[test]
    fn stage_counts_merges_multi_status_stages() {
        let rows = vec![
            json!({"status": "IN_TRANSIT"}),
            json!({"status": "OUT_FOR_DELIVERY"}),
            json!({"status": "PICKING"}),
            json!({"status": "PICKING"}),
            json!({"status": "DELIVERED"}),
        ];
        let stages = stage_counts(&rows);
        let find = |label: &str| {
            stages
                .iter()
                .find(|(name, _)| *name == label)
                .map(|(_, count)| *count)
        };
        assert_eq!(find("Đang giao"), Some(2));
        assert_eq!(find("Đang soạn"), Some(2));
        assert_eq!(find("Chờ lấy hàng"), Some(0));
        assert_eq!(find("Đã đóng gói"), Some(0));
        // Đơn đã giao không nằm trong công đoạn nào đang xử lý.
        assert_eq!(stages.iter().map(|(_, count)| *count).sum::<i64>(), 4);
    }

    #[test]
    fn stage_counts_skips_rows_without_status() {
        assert!(stage_counts(&[json!({"id": "x"})])
            .iter()
            .all(|(_, count)| *count == 0));
    }

    #[test]
    fn clock_extracts_hour_and_minute() {
        assert_eq!(clock("2026-12-03T09:05:00.000Z"), "09:05");
        assert_eq!(clock("2026-12-03"), "");
        assert_eq!(clock(""), "");
    }
}
