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

//! Tổng quan Customer Portal — chế độ THỂ HIỆN.
//!
//! Nguồn dữ liệu: `GET /client/orders` (backend đã lọc theo `clientId` của
//! tài khoản). Không có route thống kê riêng cho khách nên mọi chỉ số tính
//! từ danh sách đơn thật; không gọi route nội bộ, không bịa số.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;

use shared::api;
use shared::auth::Portal;
use shared::format::{format_currency, format_datetime, format_number};
use shared::series::daily_sums;
use ui::{
    AreaChart, EmptyState, KeyValueStrip, LoadingRows, MetricCard, MetricTone, PageBar, Panel,
    PartialBanner, ProgressRail, Series, StatusLabel, StatusTone, TargetBar,
};

fn text(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn status_of(row: &Value) -> String {
    text(row, "status")
}

/// Một thẻ số của dashboard khách.
struct Card {
    label: &'static str,
    value: String,
    unit: &'static str,
    icon: &'static str,
    tone: MetricTone,
    rail: Option<AnyView>,
}

/// Một dòng đơn: mã mono trái, người nhận giữa, trạng thái + ngày phải.
/// Mã là link tới trang chi tiết đơn của chính portal khách (`/orders/:id`).
#[component]
fn OrderLine(row: Value) -> impl IntoView {
    let id = text(&row, "id");
    let code = text(&row, "trackingCode");
    let status = status_of(&row);
    let recipient = text(&row, "recipientName");
    let created = format_datetime(&text(&row, "createdAt"));

    view! {
        <div class="flex items-baseline justify-between gap-4 py-2.5">
            <a
                href=Portal::Customer.href(&format!("/orders/{id}"))
                class="min-w-0 flex-1 font-mono text-[12px] text-ink hover:text-accent hover:underline"
            >{code}</a>
            <span class="min-w-0 max-w-[220px] truncate text-[12px] text-ink-soft">{recipient}</span>
            <StatusLabel tone=ui::order_status_tone(&status)>{ui::order_status_label(&status)}</StatusLabel>
            <span class="text-[11px] tabular-nums text-ink-faint">{created}</span>
        </div>
    }
}

#[component]
pub fn Dashboard() -> impl IntoView {
    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);

    let reload = move || {
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Customer, "/client/orders?limit=100").await {
                Ok(payload) => {
                    let list = payload
                        .get("data")
                        .and_then(Value::as_array)
                        .cloned()
                        .or_else(|| payload.as_array().cloned())
                        .unwrap_or_default();
                    set_rows.set(list);
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_loading.set(false);
                }
            }
        });
    };
    reload();
    let retry = Callback::new(move |_| reload());

    let count = move |statuses: &[&str]| {
        rows.get()
            .iter()
            .filter(|row| {
                row.get("status")
                    .and_then(Value::as_str)
                    .map(|status| statuses.contains(&status))
                    .unwrap_or(false)
            })
            .count()
    };
    // Hàm, không phải giá trị: `rows.get()` ngoài closure reactive chỉ chạy
    // một lần lúc mount (danh sách còn rỗng) nên COD luôn ra 0 ₫ dù có đơn.
    let cod_open = move || {
        rows.get()
            .iter()
            .filter(|row| {
                !matches!(
                    row.get("status").and_then(Value::as_str),
                    Some("DELIVERED") | Some("CANCELLED") | Some("RETURNED")
                )
            })
            .filter_map(|row| row.get("codAmount").and_then(Value::as_f64))
            .sum::<f64>()
    };
    let cod_done = move || {
        rows.get()
            .iter()
            .filter(|row| row.get("status").and_then(Value::as_str) == Some("DELIVERED"))
            .filter_map(|row| row.get("codAmount").and_then(Value::as_f64))
            .sum::<f64>()
    };

    let cards = move || -> Vec<Card> {
        let total = rows.get().len();
        let denominator = total.max(1);
        let share = |part: usize| -> Option<AnyView> {
            (total > 0).then(|| {
                view! {
                    <ProgressRail value=part as f64 max=denominator as f64 />
                }
                .into_any()
            })
        };
        let in_transit = count(&["IN_TRANSIT", "OUT_FOR_DELIVERY"]);
        let delivered = count(&["DELIVERED"]);
        let pending = count(&["NEW", "UNASSIGNED", "PENDING_PICKUP", "PICKING", "PACKED"]);

        vec![
            Card {
                label: "TỔNG ĐƠN",
                value: format_number(total as f64),
                unit: "đơn",
                icon: "02",
                tone: MetricTone::Default,
                rail: share(delivered),
            },
            Card {
                label: "ĐANG GIAO",
                value: format_number(in_transit as f64),
                unit: "đơn",
                icon: "GH",
                tone: MetricTone::Default,
                rail: share(in_transit),
            },
            Card {
                label: "ĐÃ GIAO",
                value: format_number(delivered as f64),
                unit: "đơn",
                icon: "OK",
                tone: MetricTone::Success,
                rail: share(delivered),
            },
            Card {
                label: "CHỜ XỬ LÝ",
                value: format_number(pending as f64),
                unit: "đơn",
                icon: "CH",
                tone: if pending > 0 {
                    MetricTone::Warning
                } else {
                    MetricTone::Default
                },
                rail: share(pending),
            },
        ]
    };

    let incoming = move || {
        rows.get()
            .into_iter()
            .filter(|row| {
                matches!(
                    row.get("status").and_then(Value::as_str),
                    Some("IN_TRANSIT") | Some("OUT_FOR_DELIVERY")
                )
            })
            .collect::<Vec<_>>()
    };
    let recent = move || rows.get().into_iter().take(6).collect::<Vec<_>>();

    // Băng lỗi chung cho cả trang: PartialBanner + Thử lại. Các vùng dưới
    // ẩn khi lỗi để không vẽ số giả.
    let error_banner = move || {
        error.get().map(|message| {
            view! {
                <div class="mt-6">
                    <PartialBanner tone=StatusTone::Danger>
                        <span class="flex-1">{message}</span>
                        <button
                            type="button"
                            class="text-accent hover:text-ink"
                            on:click=move |_| retry.run(())
                        >"Thử lại"</button>
                    </PartialBanner>
                </div>
            }
            .into_any()
        })
    };

    let cod_strip = move || {
        view! {
            <div class="mt-6">
                <KeyValueStrip
                    items=vec![
                        ("COD PHẢI THU".to_string(), format_currency(cod_open())),
                        ("COD ĐÃ GIAO".to_string(), format_currency(cod_done())),
                    ]
                />
            </div>
        }
        .into_any()
    };

    view! {
        <PageBar
            eyebrow="01 · TỔNG QUAN"
            title="Tổng quan"
            description="Tình hình đơn hàng của doanh nghiệp, mới nhất trước."
        />

        {move || {
            if loading.get() {
                return view! { <div class="mt-6"><LoadingRows columns=4 rows=1 /></div> }.into_any();
            }
            if let Some(banner) = error_banner() {
                return banner;
            }
            if rows.get().is_empty() {
                return view! {
                    <div class="mt-6 max-w-md">
                        <EmptyState
                            title="Chưa có đơn"
                            description="Tạo đơn hoặc tải file CSV lên để gửi đơn đầu tiên."
                            action=view! {
                                <a
                                    href=Portal::Customer.href("/orders/upload")
                                    class="inline-flex h-10 items-center rounded-[9px] border border-line-strong bg-surface px-4 text-[13px] font-medium text-ink transition-colors hover:bg-surface-alt"
                                >"Tải đơn lên"</a>
                            }
                            .into_any()
                        />
                    </div>
                }
                .into_any();
            }
            view! {
                <div class="sl-stagger mt-4 grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
                    {cards().into_iter().enumerate().map(|(index, card)| view! {
                        <MetricCard
                            featured={index == 0}
                            label=card.label
                            value=card.value
                            unit=card.unit
                            icon=card.icon
                            tone=card.tone
                            rail=card
                                .rail
                                .unwrap_or_else(|| view! { <div class="hidden"></div> }.into_any())
                        />
                    }).collect_view()}
                </div>
            }
            .into_any()
        }}

        // Nhịp đặt đơn theo ngày, gom từ chính danh sách đơn của khách
        // (`/client/orders` đã lọc theo tài khoản). Không gọi route nội bộ.
        {move || {
            if loading.get() || error.get().is_some() || rows.get().is_empty() {
                return ().into_any();
            }
            let (labels, points) = daily_sums(&rows.get(), "createdAt", "", 14);
            let period_total: f64 = points.iter().sum();
            let per_day = if labels.is_empty() {
                0.0
            } else {
                period_total / labels.len() as f64
            };
            let total = rows.get().len();
            let delivered = count(&["DELIVERED"]);
            let delivered_pct = if total > 0 {
                delivered as f64 / total as f64 * 100.0
            } else {
                0.0
            };
            view! {
                <div class="sl-stagger mt-4 grid items-start gap-4 lg:grid-cols-[1.85fr_1fr]">
                    <Panel title="Đơn đặt theo ngày" label="14 NGÀY GẦN NHẤT">
                        <AreaChart
                            labels=labels
                            series=vec![Series::new("Đơn đặt", points)]
                            empty="Chưa có đơn nào trong 14 ngày gần nhất.".to_string()
                        />
                    </Panel>
                    <Panel title="Tỉ lệ giao xong" label="MỤC TIÊU">
                        <div class="flex flex-col gap-2 pt-1">
                            <TargetBar
                                label="Đơn đã giao trên tổng đơn"
                                value=format!("{delivered_pct:.0}%")
                                target=format!(
                                    "{} / {} đơn",
                                    format_number(delivered as f64),
                                    format_number(total as f64),
                                )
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
                            <p class="text-[11px] leading-5 text-ink-faint">
                                "Tỉ lệ tính trên toàn bộ đơn của doanh nghiệp, không riêng kỳ này."
                            </p>
                            // Hai ô số suy từ chính chuỗi đang vẽ: nói rõ biểu đồ
                            // bên trái bao nhiêu đơn, trung bình mỗi ngày bao nhiêu.
                            <div class="mt-2 grid grid-cols-2 gap-2">
                                <div class="rounded-md border border-line px-3 py-2">
                                    <p class="font-mono text-[9px] uppercase tracking-[0.1em] text-ink-faint">
                                        "Đơn trên biểu đồ"
                                    </p>
                                    <p class="mt-1 text-[15px] font-semibold tabular-nums text-ink">
                                        {format_number(period_total)}
                                    </p>
                                </div>
                                <div class="rounded-md border border-line px-3 py-2">
                                    <p class="font-mono text-[9px] uppercase tracking-[0.1em] text-ink-faint">
                                        "Trung bình mỗi ngày"
                                    </p>
                                    <p class="mt-1 text-[15px] font-semibold tabular-nums text-ink">
                                        {format!("{per_day:.1}")}
                                    </p>
                                </div>
                            </div>
                        </div>
                    </Panel>
                </div>
            }
            .into_any()
        }}

        {move || {
            if loading.get() || error.get().is_some() || rows.get().is_empty() {
                return ().into_any();
            }
            let list = incoming();
            let count = list.len();
            let action = view! {
                <a
                    href=Portal::Customer.href("/orders")
                    class="text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2"
                >"Xem tất cả"</a>
            }
            .into_any();
            if list.is_empty() {
                return view! {
                    <Panel index="02" label="ĐƠN ĐANG TỚI" title="Không có đơn đang di chuyển" action=action>
                        <EmptyState
                            title="Không có đơn đang di chuyển"
                            description="Đơn mới tạo sẽ hiển thị ở đây khi bắt đầu vận chuyển."
                        />
                    </Panel>
                }
                .into_any();
            }
            view! {
                <Panel index="02" label="ĐƠN ĐANG TỚI" title=format!("{count} đơn đang di chuyển") action=action>
                    <div class="divide-y divide-line">
                        {list.into_iter().map(|row| view! { <OrderLine row=row /> }).collect_view()}
                    </div>
                </Panel>
            }
            .into_any()
        }}

        {move || {
            if loading.get() || error.get().is_some() || rows.get().is_empty() {
                return ().into_any();
            }
            let list = recent();
            let action = view! {
                <a
                    href=Portal::Customer.href("/orders")
                    class="text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2"
                >"Xem tất cả"</a>
            }
            .into_any();
            view! {
                <Panel index="03" label="ĐƠN GẦN ĐÂY" title="6 đơn gần nhất" action=action>
                    <div class="divide-y divide-line">
                        {list.into_iter().map(|row| view! { <OrderLine row=row /> }).collect_view()}
                    </div>
                </Panel>
            }
            .into_any()
        }}

        {move || {
            if loading.get() || error.get().is_some() || rows.get().is_empty() {
                return ().into_any();
            }
            cod_strip()
        }}
    }
}
