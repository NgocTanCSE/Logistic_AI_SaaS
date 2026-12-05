//! Tổng quan Customer Portal.
//!
//! Hợp đồng `/api/v1` chưa có route thống kê riêng cho khách, nên trang tính
//! từ danh sách đơn của chính khách (`GET /client/orders`, backend đã lọc theo
//! `clientId`). Không gọi route nội bộ, không bịa số.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;

use shared::api;
use shared::auth::Portal;
use shared::format::{format_currency, format_datetime, format_number};
use ui::{
    EditorialMetric, EditorialPageHeader, EditorialSection, EmptyNote, MetricBand, StatusLabel,
};

fn text(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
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

    let metrics = move || {
        let list = rows.get();
        let count = |statuses: &[&str]| {
            list.iter()
                .filter(|row| {
                    row.get("status")
                        .and_then(Value::as_str)
                        .map(|status| statuses.contains(&status))
                        .unwrap_or(false)
                })
                .count()
        };
        let cod: f64 = list
            .iter()
            .filter(|row| {
                !matches!(
                    row.get("status").and_then(Value::as_str),
                    Some("DELIVERED") | Some("CANCELLED") | Some("RETURNED")
                )
            })
            .filter_map(|row| row.get("codAmount").and_then(Value::as_f64))
            .sum();
        vec![
            EditorialMetric::new("Tổng đơn", format_number(list.len() as f64)),
            EditorialMetric::new(
                "Đang giao",
                format_number(count(&["IN_TRANSIT", "OUT_FOR_DELIVERY"]) as f64),
            ),
            EditorialMetric::new("Đã giao", format_number(count(&["DELIVERED"]) as f64))
                .with_tone(ui::MetricTone::Success),
            EditorialMetric::new("COD đang thu", format_currency(cod)),
        ]
    };

    view! {
        <section class="py-2">
            <EditorialPageHeader
                eyebrow="KHÁCH HÀNG"
                title="Tổng quan"
                description="Tình hình đơn hàng của doanh nghiệp."
            />

            {move || view! { <div class="mt-5"><MetricBand metrics=metrics() /></div> }}

            <div class="mt-6">
                <EditorialSection title="Đơn gần đây">
                    {move || {
                        if loading.get() {
                            return view! {
                                <div class="space-y-2">
                                    {(0..4).map(|_| view! {
                                        <div class="h-9 animate-pulse rounded-sm bg-surface-alt"></div>
                                    }).collect_view()}
                                </div>
                            }.into_any();
                        }
                        if let Some(message) = error.get() {
                            return view! {
                                <div class="space-y-3">
                                    <EmptyNote><span class="text-danger">{message}</span></EmptyNote>
                                    <button
                                        type="button"
                                        class="rounded-md border border-line-strong px-2.5 py-1 text-[11px] font-medium text-ink hover:bg-surface-alt"
                                        on:click=move |_| retry.run(())
                                    >"Thử lại"</button>
                                </div>
                            }.into_any();
                        }
                        let list = rows.get();
                        if list.is_empty() {
                            return view! {
                                <EmptyNote>
                                    "Chưa có đơn. Vào "
                                    <a href="/client/orders/upload" class="text-accent underline decoration-accent/30 underline-offset-2">
                                        "Tải đơn lên"
                                    </a>
                                    " để gửi đơn đầu tiên."
                                </EmptyNote>
                            }.into_any();
                        }
                        view! {
                            <ul class="divide-y divide-line border-y border-line">
                                {list.iter().take(6).map(|row| {
                                    let code = text(row, "trackingCode");
                                    let status = text(row, "status");
                                    let recipient = text(row, "recipientName");
                                    let created = format_datetime(&text(row, "createdAt"));
                                    view! {
                                        <li class="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1 py-2">
                                            <a href="/client/orders" class="font-mono text-[11px] text-ink hover:text-accent">
                                                {code}
                                            </a>
                                            <span class="min-w-0 flex-1 truncate text-[12px] text-ink-soft">{recipient}</span>
                                            <StatusLabel tone=ui::order_status_tone(&status)>
                                                {ui::order_status_label(&status)}
                                            </StatusLabel>
                                            <span class="text-[10px] tabular-nums text-ink-faint">{created}</span>
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                        }.into_any()
                    }}
                </EditorialSection>
            </div>
        </section>
    }
}
