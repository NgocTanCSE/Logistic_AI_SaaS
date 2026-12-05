//! Danh sách đơn hàng — trang mẫu cho 93 trang còn lại.
//!
//! Khuôn này gồm đúng những gì `AGENTS.md` §7 đòi:
//! - đủ 4 trạng thái: loading, rỗng, lỗi (có nút thử lại), có dữ liệu;
//! - hành động ghi cập nhật dữ liệu và phản ánh lại UI;
//! - lọc và phân trang xử lý ở client trên dữ liệu đã tải.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::json;

use shared::api::{self, ApiError};
use shared::auth::Portal;
use shared::format::{format_currency, format_datetime};
use shared::model::{Order, Page};
use ui::{
    order_status_label, order_status_tone, paginate, EditorialMetric, EditorialPageHeader,
    EditorialSection, MetricBand, Pagination, Select, StatusLabel, Table, TableState,
};

const PER_PAGE: usize = 12;

/// Bước tiến hợp lệ. Phản chiếu state machine ở backend và
/// `NEXT_STATUS` trong `tenant-portal/src/app/orders/page.tsx`.
pub fn next_status(status: &str) -> Option<(&'static str, &'static str)> {
    match status {
        "NEW" => Some(("UNASSIGNED", "Gán chuyến")),
        "UNASSIGNED" => Some(("PENDING_PICKUP", "Chờ lấy hàng")),
        "PENDING_PICKUP" => Some(("PICKING", "Bắt đầu soạn")),
        "PICKING" => Some(("PACKED", "Đã đóng gói")),
        "PACKED" => Some(("IN_TRANSIT", "Bàn giao vận chuyển")),
        "IN_TRANSIT" => Some(("OUT_FOR_DELIVERY", "Bắt đầu phát")),
        "OUT_FOR_DELIVERY" => Some(("DELIVERED", "Giao thành công")),
        "FAILED" => Some(("RETURN_REQUESTED", "Tạo yêu cầu trả")),
        "RETURN_REQUESTED" => Some(("RETURNED", "Xác nhận đã trả hàng")),
        _ => None,
    }
}

/// Trạng thái được phép huỷ: chỉ khi chưa vào tay tài xế.
pub fn is_cancellable(status: &str) -> bool {
    matches!(status, "NEW" | "UNASSIGNED" | "PENDING_PICKUP")
}

/// Danh sách trạng thái cho bộ lọc, đúng thứ tự luồng nghiệp vụ.
pub const FILTER_STATUSES: &[&str] = &[
    "NEW",
    "UNASSIGNED",
    "PENDING_PICKUP",
    "PICKING",
    "PACKED",
    "IN_TRANSIT",
    "OUT_FOR_DELIVERY",
    "DELIVERED",
    "FAILED",
    "RETURN_REQUESTED",
    "RETURNED",
    "CANCELLED",
];

/// Đếm số đơn theo từng nhóm để dựng `MetricBand`.
pub fn summary_counts(orders: &[Order]) -> (usize, usize, usize, usize) {
    let in_transit = orders
        .iter()
        .filter(|order| matches!(order.status.as_str(), "IN_TRANSIT" | "OUT_FOR_DELIVERY"))
        .count();
    let delivered = orders
        .iter()
        .filter(|order| order.status == "DELIVERED")
        .count();
    let failed = orders
        .iter()
        .filter(|order| matches!(order.status.as_str(), "FAILED" | "RETURNED"))
        .count();

    (orders.len(), in_transit, delivered, failed)
}

/// Lọc theo trạng thái và từ khoá (mã vận đơn hoặc người nhận).
pub fn filter_orders(orders: &[Order], status: &str, query: &str) -> Vec<Order> {
    let needle = query.trim().to_lowercase();

    orders
        .iter()
        .filter(|order| status.is_empty() || order.status == status)
        .filter(|order| {
            needle.is_empty()
                || order.tracking_code.to_lowercase().contains(&needle)
                || order.recipient_name.to_lowercase().contains(&needle)
                || order.recipient_phone.contains(&needle)
        })
        .cloned()
        .collect()
}

#[component]
pub fn Orders() -> impl IntoView {
    let (orders, set_orders) = signal(Vec::<Order>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (status_filter, set_status_filter) = signal(String::new());
    let (query, set_query) = signal(String::new());
    let (page, set_page) = signal(1usize);
    let (action_error, set_action_error) = signal(None::<String>);

    // `reload` là nguồn duy nhất ghi `orders`; nút thử lại và refetch sau khi
    // đổi trạng thái đều gọi nó, nên không có hai đường tải lệch nhau.
    let reload = move || {
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Tenant, "/orders?page=1&limit=200").await {
                Ok(value) => match serde_json::from_value::<Page<Order>>(value) {
                    Ok(page_data) => {
                        set_orders.set(page_data.data);
                        set_loading.set(false);
                    }
                    Err(err) => {
                        set_error.set(Some(format!("Dữ liệu đơn không đúng định dạng: {err}")));
                        set_loading.set(false);
                    }
                },
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_loading.set(false);
                }
            }
        });
    };
    reload();

    let advance = move |order: Order| {
        let Some((target, _)) = next_status(&order.status) else {
            return;
        };
        let id = order.id.clone();
        set_action_error.set(None);
        spawn_local(async move {
            let body = json!({ "status": target });
            match api::post(Portal::Tenant, &format!("/orders/{id}/status"), &body).await {
                Ok(_) => reload(),
                Err(ApiError::NotFound(_)) => {
                    set_action_error.set(Some("Không tìm thấy đơn để cập nhật.".to_string()))
                }
                Err(err) => set_action_error.set(Some(err.message())),
            }
        });
    };

    let filtered = move || filter_orders(&orders.get(), &status_filter.get(), &query.get());
    let visible = move || paginate(&filtered(), page.get(), PER_PAGE);

    let metrics = move || {
        let (total, in_transit, delivered, failed) = summary_counts(&orders.get());
        vec![
            EditorialMetric::new("Tổng đơn", total.to_string()),
            EditorialMetric::new("Đang giao", in_transit.to_string()),
            EditorialMetric::new("Đã giao", delivered.to_string())
                .with_tone(ui::MetricTone::Success),
            EditorialMetric::new("Thất bại", failed.to_string()).with_tone(if failed > 0 {
                ui::MetricTone::Danger
            } else {
                ui::MetricTone::Default
            }),
        ]
    };

    let status_options = move || {
        let mut options = vec![("".to_string(), "Tất cả trạng thái".to_string())];
        options.extend(
            FILTER_STATUSES
                .iter()
                .map(|status| (status.to_string(), order_status_label(status).to_string())),
        );
        options
    };

    view! {
        <div class="space-y-5">
            <EditorialPageHeader
                eyebrow="Vận hành · Đơn hàng"
                title="Đơn hàng"
                description="Theo dõi và chuyển trạng thái đơn. Bộ lọc và phân trang xử lý trên dữ liệu đã tải."
            />

            {move || view! { <MetricBand metrics=metrics() /> }}

            <EditorialSection title="Danh sách đơn" eyebrow="Tất cả">
                <div class="mb-3 flex flex-wrap items-end gap-3">
                    <Select
                        id="orders-status"
                        label="Trạng thái"
                        value=status_filter.get()
                        options=status_options()
                        on_change=Callback::new(move |value| {
                            set_status_filter.set(value);
                            set_page.set(1);
                        })
                    />
                    <div class="flex flex-col gap-1">
                        <label for="orders-search" class="text-[11px] font-medium text-ink-soft">
                            "Tìm kiếm"
                        </label>
                        <input
                            id="orders-search"
                            type="search"
                            class="h-9 w-[240px] rounded-md border border-line bg-surface px-2.5 text-[12px] text-ink outline-none placeholder:text-ink-faint focus:border-accent focus:ring-2 focus:ring-accent/15"
                            placeholder="Mã vận đơn, người nhận, SĐT"
                            on:input=move |event| {
                                set_query.set(event_target_value(&event));
                                set_page.set(1);
                            }
                        />
                    </div>
                </div>

                {move || action_error.get().map(|message| view! {
                    <div class="mb-3 border-l-2 border-danger bg-surface px-3 py-2 text-[11px] text-danger">
                        {message}
                    </div>
                })}

                // Cột phụ ẩn dưới `sm`: 7 cột không vừa 420px, và cắt mất cột
                // "Trạng thái"/"Thao tác" là mất thông tin quan trọng nhất.
                // `<th>` và `<td>` phải ẩn cùng nhau, nếu không header lệch cột.
                <Table columns=vec![
                    ui::Column::always("Mã vận đơn"),
                    ui::Column::from_sm("Người nhận"),
                    ui::Column::from_sm("SĐT"),
                    ui::Column::from_sm("COD"),
                    ui::Column::always("Trạng thái"),
                    ui::Column::from_lg("Ngày tạo"),
                    ui::Column::always("Thao tác"),
                ]>
                    <TableState
                        col_span=7
                        loading=Signal::derive(move || loading.get())
                        empty=Signal::derive(move || {
                            !loading.get() && error.get().is_none() && filtered().is_empty()
                        })
                        error=Signal::derive(move || error.get().unwrap_or_default())
                        empty_title="Chưa có đơn nào"
                        empty_description="Đơn mới sẽ xuất hiện ở đây sau khi tạo."
                        retry_label="Thử lại"
                        on_retry=Callback::new(move |_| reload())
                    >
                        {move || {
                            let (rows, _) = visible();
                            rows.into_iter()
                                .map(|order| {
                                    let tone = order_status_tone(&order.status);
                                    let label = order_status_label(&order.status);
                                    let advance_target = next_status(&order.status);
                                    let can_cancel = is_cancellable(&order.status);
                                    let row_for_action = order.clone();
                                    let row_for_cancel = order.clone();

                                    view! {
                                        <tr class="h-9 hover:bg-surface-alt/60">
                                            <td class="pl-0 pr-3">
                                                <div class="whitespace-nowrap font-mono text-[11px] font-medium text-ink">
                                                    {order.tracking_code.clone()}
                                                </div>
                                                // Mobile không đủ chỗ cho 7 cột: gộp người nhận
                                                // vào đây thay vì ẩn hẳn thông tin.
                                                <div class="truncate text-[11px] text-ink-soft sm:hidden">
                                                    {order.recipient_name.clone()}
                                                </div>
                                            </td>
                                            <td class="hidden px-3 text-ink-soft sm:table-cell">
                                                {order.recipient_name.clone()}
                                            </td>
                                            <td class="hidden px-3 tabular-nums text-ink-soft sm:table-cell">
                                                {order.recipient_phone.clone()}
                                            </td>
                                            <td class="hidden px-3 tabular-nums text-ink sm:table-cell">
                                                {format_currency(order.cod_amount)}
                                            </td>
                                            <td class="px-3">
                                                <StatusLabel tone=tone>{label}</StatusLabel>
                                            </td>
                                            <td class="hidden px-3 tabular-nums text-ink-faint lg:table-cell">
                                                {format_datetime(&order.created_at)}
                                            </td>
                                            <td class="pl-3 pr-0">
                                                <div class="flex items-center gap-1.5">
                                                    {advance_target.map(|(_, action_label)| view! {
                                                        <button
                                                            type="button"
                                                            class="whitespace-nowrap rounded-md border border-line px-1.5 py-0.5 text-[10px] font-medium text-ink-soft hover:border-line-strong hover:text-ink sm:px-2"
                                                            on:click={
                                                                let row = row_for_action.clone();
                                                                move |_| advance(row.clone())
                                                            }
                                                        >
                                                            {action_label}
                                                        </button>
                                                    })}
                                                    {can_cancel.then(|| view! {
                                                        <button
                                                            type="button"
                                                            class="whitespace-nowrap rounded-md px-1.5 py-0.5 text-[10px] font-medium text-danger hover:bg-rose-50 sm:px-2"
                                                            on:click={
                                                                let row = row_for_cancel.clone();
                                                                move |_| cancel_order(row.clone(), reload, set_action_error)
                                                            }
                                                        >
                                                            "Huỷ"
                                                        </button>
                                                    })}
                                                </div>
                                            </td>
                                        </tr>
                                    }
                                })
                                .collect_view()
                        }}
                    </TableState>
                </Table>

                {move || {
                    let (_, total_pages) = visible();
                    view! {
                        <Pagination
                            page=page.get()
                            total_pages=total_pages
                            on_change=Callback::new(move |value| set_page.set(value))
                        />
                    }
                }}
            </EditorialSection>
        </div>
    }
}

/// Huỷ đơn. Chỉ hiện với trạng thái cho phép; backend vẫn kiểm lại.
fn cancel_order(
    order: Order,
    reload: impl Fn() + Copy + Send + 'static,
    set_action_error: WriteSignal<Option<String>>,
) {
    let id = order.id;
    spawn_local(async move {
        let body = json!({ "status": "CANCELLED" });
        match api::post(Portal::Tenant, &format!("/orders/{id}/status"), &body).await {
            Ok(_) => reload(),
            Err(err) => set_action_error.set(Some(err.message())),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(status: &str) -> Order {
        Order {
            id: "o-1".to_string(),
            tracking_code: "SLG-20261203-000001".to_string(),
            status: status.to_string(),
            recipient_name: "Nguyễn Thị Lan".to_string(),
            recipient_phone: "0901234567".to_string(),
            recipient_address: "12 Lê Lợi".to_string(),
            cod_amount: 250_000.0,
            shipping_fee: 15_000.0,
            created_at: "2026-12-03T09:05:00.000Z".to_string(),
        }
    }

    #[test]
    fn next_status_follows_the_backend_state_machine() {
        assert_eq!(next_status("NEW").map(|s| s.0), Some("UNASSIGNED"));
        assert_eq!(next_status("PICKING").map(|s| s.0), Some("PACKED"));
        assert_eq!(
            next_status("OUT_FOR_DELIVERY").map(|s| s.0),
            Some("DELIVERED")
        );
        assert_eq!(
            next_status("RETURN_REQUESTED").map(|s| s.0),
            Some("RETURNED")
        );
    }

    #[test]
    fn terminal_states_have_no_next_step() {
        for status in ["DELIVERED", "RETURNED", "CANCELLED"] {
            assert!(
                next_status(status).is_none(),
                "{status} phải là trạng thái cuối"
            );
        }
    }

    #[test]
    fn only_early_states_are_cancellable() {
        assert!(is_cancellable("NEW"));
        assert!(is_cancellable("PENDING_PICKUP"));
        assert!(!is_cancellable("IN_TRANSIT"));
        assert!(!is_cancellable("DELIVERED"));
    }

    #[test]
    fn summary_counts_bucket_states_correctly() {
        let rows = vec![
            order("IN_TRANSIT"),
            order("OUT_FOR_DELIVERY"),
            order("DELIVERED"),
            order("FAILED"),
            order("RETURNED"),
            order("NEW"),
        ];

        let (total, in_transit, delivered, failed) = summary_counts(&rows);
        assert_eq!(total, 6);
        assert_eq!(in_transit, 2);
        assert_eq!(delivered, 1);
        assert_eq!(failed, 2);
    }

    #[test]
    fn filter_by_status_and_query() {
        let rows = vec![order("NEW"), order("DELIVERED")];

        assert_eq!(filter_orders(&rows, "NEW", "").len(), 1);
        assert_eq!(filter_orders(&rows, "", "").len(), 2);
        assert_eq!(filter_orders(&rows, "", "lan").len(), 2);
        assert_eq!(filter_orders(&rows, "", "0901").len(), 2);
        assert_eq!(filter_orders(&rows, "", "không có").len(), 0);
        assert_eq!(filter_orders(&rows, "CANCELLED", "").len(), 0);
    }

    #[test]
    fn every_filter_status_has_a_label() {
        for status in FILTER_STATUSES {
            assert_ne!(order_status_label(status), "Không xác định", "{status}");
        }
    }
}
