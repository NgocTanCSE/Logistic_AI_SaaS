//! Dashboard — trang tổng quan đầu tiên sau đăng nhập.
//!
//! Cùng khuôn với `orders`: `MetricBand` một hàng, hai khối 2/3 + 1/3, đủ 4
//! trạng thái dữ liệu. Số liệu lấy từ `/tenant/dashboard`; nếu endpoint chưa
//! port thì hiện trạng thái lỗi có nút thử lại, không bịa số.

use leptos::prelude::*;
use leptos::task::spawn_local;

use shared::api::{self, ApiError};
use shared::auth::Portal;
use shared::format::{format_currency, format_number};
use ui::{
    EditorialMetric, EditorialPageHeader, EditorialSection, MetricBand, StatusLabel,
};

/// Shape `GET /api/v1/tenant/dashboard` trả về (một phần trường FE dùng).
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
    out_of_stock_skus: i64,
    #[serde(default)]
    cod_pending: f64,
    #[serde(default)]
    revenue_month: f64,
    #[serde(default)]
    sos_open: i64,
    #[serde(default)]
    returns_open: i64,
}

/// Ba dòng cảnh báo vận hành dựng từ summary. Trả rỗng khi mọi thứ bình thường
/// để khối cảnh báo không chiếm chỗ vô ích.
pub fn attention_rows(summary: &DashboardSummary) -> Vec<(&'static str, String, &'static str)> {
    let mut rows = Vec::new();

    if summary.sos_open > 0 {
        rows.push((
            "Cảnh báo SOS đang mở",
            summary.sos_open.to_string(),
            "danger",
        ));
    }
    if summary.late_orders > 0 {
        rows.push(("Đơn giao trễ", summary.late_orders.to_string(), "warning"));
    }
    if summary.out_of_stock_skus > 0 {
        rows.push((
            "SKU đã hết hàng",
            summary.out_of_stock_skus.to_string(),
            "warning",
        ));
    }

    rows
}

#[component]
pub fn Dashboard() -> impl IntoView {
    let (summary, set_summary) = signal(DashboardSummary::default());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);

    let reload = move || {
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Tenant, "/tenant/dashboard/stats").await {
                Ok(value) => {
                    // Backend có thể bọc trong `{ data: {...} }` hoặc trả phẳng.
                    let payload = value.get("data").cloned().unwrap_or(value);
                    match serde_json::from_value::<DashboardSummary>(payload) {
                        Ok(parsed) => {
                            set_summary.set(parsed);
                            set_loading.set(false);
                        }
                        Err(err) => {
                            set_error.set(Some(format!("Số liệu không đúng định dạng: {err}")));
                            set_loading.set(false);
                        }
                    }
                }
                Err(ApiError::NotFound(_)) | Err(ApiError::Server(_)) => {
                    set_error.set(Some(
                        "Máy chủ chưa trả số liệu tổng quan. Thử lại sau khi backend port xong."
                            .to_string(),
                    ));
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

    let metrics = move || {
        let data = summary.get();
        vec![
            EditorialMetric::new("Đơn hôm nay", format_number(data.orders_today as f64)),
            EditorialMetric::new("Đơn đang mở", format_number(data.open_orders as f64)),
            EditorialMetric::new(
                "Giao xong hôm nay",
                format_number(data.delivered_today as f64),
            )
            .with_tone(ui::MetricTone::Success),
            EditorialMetric::new("Doanh thu tháng", format_currency(data.revenue_month)),
        ]
    };

    view! {
        <div class="space-y-5">
            <EditorialPageHeader
                eyebrow="Vận hành"
                title="Tổng quan"
                description="Tình hình trong ngày và các điểm cần xử lý trước khi hết ca."
            />

            {move || view! { <MetricBand metrics=metrics() /> }}

            <div class="grid gap-5 lg:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
                <EditorialSection title="Cần chú ý" eyebrow="Ưu tiên trong ca">
                    {move || {
                        if loading.get() {
                            return view! {
                                <p class="text-[12px] text-ink-soft">"Đang tải…"</p>
                            }
                            .into_any();
                        }

                        if let Some(message) = error.get() {
                            return view! {
                                <div class="flex flex-col items-start gap-2 border-l-2 border-danger bg-surface px-3 py-3">
                                    <strong class="text-[12px] font-semibold text-danger">
                                        "Không tải được dữ liệu"
                                    </strong>
                                    <span class="text-[11px] text-ink-soft">{message}</span>
                                    <button
                                        type="button"
                                        class="rounded-md border border-line-strong px-2.5 py-1 text-[11px] font-medium text-ink hover:bg-surface-alt"
                                        on:click=move |_| reload()
                                    >
                                        "Thử lại"
                                    </button>
                                </div>
                            }
                            .into_any();
                        }

                        let rows = attention_rows(&summary.get());
                        if rows.is_empty() {
                            return view! {
                                <div class="border-l-2 border-accent bg-surface px-3 py-3">
                                    <StatusLabel tone=ui::StatusTone::Success>
                                        "Không có cảnh báo nào đang mở."
                                    </StatusLabel>
                                </div>
                            }
                            .into_any();
                        }

                        view! {
                            <ul class="divide-y divide-line border-y border-line">
                                {rows.into_iter().map(|(label, value, tone)| {
                                    let tone = match tone {
                                        "danger" => ui::StatusTone::Danger,
                                        "warning" => ui::StatusTone::Warning,
                                        _ => ui::StatusTone::Info,
                                    };
                                    view! {
                                        <li class="flex items-center justify-between py-2">
                                            <StatusLabel tone=tone>{label}</StatusLabel>
                                            <span class="text-[13px] font-semibold tabular-nums text-ink">
                                                {value}
                                            </span>
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                        }
                        .into_any()
                    }}
                </EditorialSection>

                <EditorialSection title="Đi tiếp" eyebrow="Trong ca">
                    // Không hiển thị bảng "đơn gần đây" rỗng: dashboard không tải
                    // danh sách đơn, nên nói "chưa có đơn" sẽ là thông tin sai.
                    // Chỉ nêu đường dẫn tới nơi có dữ liệu thật.
                    <ul class="divide-y divide-line border-y border-line text-[12px]">
                        <li class="flex items-center justify-between py-2">
                            <a href="/orders" class="text-accent hover:underline">"Danh sách đơn hàng"</a>
                            <span class="text-[11px] text-ink-faint">"lọc và chuyển trạng thái"</span>
                        </li>
                        <li class="flex items-center justify-between py-2">
                            <a href="/inventory/stock-alerts" class="text-accent hover:underline">"Cảnh báo tồn kho"</a>
                            <span class="text-[11px] tabular-nums text-ink-faint">
                                {move || format!("{} SKU đã hết hàng", summary.get().out_of_stock_skus)}
                            </span>
                        </li>
                        <li class="flex items-center justify-between py-2">
                            <a href="/finance/cod" class="text-accent hover:underline">"COD chờ đối soát"</a>
                            <span class="text-[11px] tabular-nums text-ink-faint">
                                {move || format_currency(summary.get().cod_pending)}
                            </span>
                        </li>
                        <li class="flex items-center justify-between py-2">
                            <a href="/logistics/sos" class="text-accent hover:underline">"Cảnh báo SOS"</a>
                            <span class="text-[11px] tabular-nums text-ink-faint">
                                {move || format!("{} đang mở", summary.get().sos_open)}
                            </span>
                        </li>
                        <li class="flex items-center justify-between py-2">
                            <a href="/logistics/returns" class="text-accent hover:underline">"Trả hàng đang mở"</a>
                            <span class="text-[11px] tabular-nums text-ink-faint">
                                {move || format!("{} yêu cầu", summary.get().returns_open)}
                            </span>
                        </li>
                    </ul>
                </EditorialSection>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(sos: i64, late: i64, out_of_stock: i64) -> DashboardSummary {
        DashboardSummary {
            sos_open: sos,
            late_orders: late,
            out_of_stock_skus: out_of_stock,
            ..Default::default()
        }
    }

    #[test]
    fn no_alerts_produces_empty_list() {
        assert!(attention_rows(&summary(0, 0, 0)).is_empty());
    }

    #[test]
    fn sos_is_reported_as_danger() {
        let rows = attention_rows(&summary(2, 0, 0));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, "Cảnh báo SOS đang mở");
        assert_eq!(rows[0].2, "danger");
    }

    #[test]
    fn alerts_keep_priority_order() {
        let rows = attention_rows(&summary(1, 3, 5));
        let labels: Vec<&str> = rows.iter().map(|row| row.0).collect();
        assert_eq!(
            labels,
            vec![
                "Cảnh báo SOS đang mở",
                "Đơn giao trễ",
                "SKU đã hết hàng",
            ]
        );
    }

    #[test]
    fn warning_severity_is_used_for_non_sos() {
        let rows = attention_rows(&summary(0, 1, 1));
        assert!(rows.iter().all(|row| row.2 == "warning"));
    }
}
