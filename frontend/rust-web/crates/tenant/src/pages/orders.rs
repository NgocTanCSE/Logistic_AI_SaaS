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

//! Chế độ: ĐỌC + LÀM — bảng đơn (ĐỌC) kèm ô xem trước (LÀM).
//!
//! Bảng chỉ ĐỌC: không `MetricBand` trên trang danh sách, hành động chuyển
//! trạng thái nằm ở ô xem trước bên phải — bấm dòng chọn đơn, rồi xử lý.
//! Đủ 4 trạng thái: `LoadingRows` / `EmptyState` / `ErrorState` / dữ liệu.
//! Lọc và phân trang xử lý ở client trên dữ liệu đã tải.
//!
//! Khuôn này là mẫu cho 93 trang còn lại.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use std::sync::Arc;

use shared::api::{self, ApiError};
use shared::auth::Portal;
use shared::format::{format_currency, format_datetime};
use shared::model::{Order, Page};
use ui::{
    order_status_label, order_status_tone, paginate, Button, ButtonSize, ButtonVariant, Column,
    DataTable, Drawer, EmptyState, ErrorState, KeyValueStrip, LoadingRows, PageBar, Panel,
    PartialBanner, SearchInput, SegmentedFilter, StatusLabel, StatusTone, TableToolbar,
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

/// Chuyển giá trị ô `<input type="datetime-local">` (`YYYY-MM-DDTHH:MM`
/// hoặc kèm giây) sang chuỗi RFC3339 mà `chrono::DateTime::parse_from_rfc3339`
/// của backend parsable. Ô HTML không có múi giờ nên gửi giờ địa phương như
/// giờ UTC (`Z`) — đúng cách backend `.with_timezone(&Utc)` xử lý.
pub(crate) fn local_input_to_rfc3339(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.len() < 16 {
        return None;
    }
    let date = trimmed.get(0..10)?;
    let hour = trimmed.get(11..13)?;
    let mnt = trimmed.get(14..16)?;
    let bytes = trimmed.bytes().collect::<Vec<u8>>();
    if bytes.len() < 16 {
        return None;
    }
    if bytes[4] != b'-'
        || bytes[7] != b'-'
        || !(bytes[10] == b'T' || bytes[10] == b' ')
        || bytes[13] != b':'
    {
        return None;
    }
    if !bytes
        .iter()
        .take(16)
        .enumerate()
        .all(|(index, byte)| matches!(index, 4 | 7 | 10 | 13) || byte.is_ascii_digit())
    {
        return None;
    }
    let tail = trimmed.get(16..).unwrap_or_default().trim();
    let seconds = if tail.is_empty() {
        "00".to_string()
    } else if tail.starts_with(':') {
        let value = tail.get(1..3).unwrap_or_default();
        if value.len() != 2 || !value.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        if !tail.get(3..).unwrap_or_default().trim().is_empty() {
            return None;
        }
        value.to_string()
    } else {
        return None;
    };
    Some(format!("{date}T{hour}:{mnt}:{seconds}Z"))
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

fn text(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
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
    let (selected, set_selected) = signal(None::<Order>);
    let (items, set_items) = signal(None::<Vec<Value>>);
    let (drawer_open, set_drawer_open) = signal(false);
    // `POST /orders/{id}/status` đòi `orders:create` (`orders.rs::advance_status`).
    // Nhân viên chỉ đọc không được thấy nút chuyển/huỷ rồi bấm vào ăn 403.
    let can_write =
        shared::auth::current(Portal::Tenant).is_some_and(|s| s.allows("orders:create"));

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
                Ok(_) => {
                    // Cập nhật ngay bản xem trước đang mở: reload() chỉ thay
                    // danh sách, không đụng `selected`, nên trước đây panel
                    // vẫn hiện trạng thái cũ sau khi chuyển (ví dụ vừa bấm
                    // "Tạo yêu cầu trả" nhưng vẫn ghi Giao thất bại).
                    set_selected.update(|current| {
                        if let Some(order) = current.as_mut() {
                            if order.id == id {
                                order.status = target.to_string();
                            }
                        }
                    });
                    reload();
                }
                Err(ApiError::NotFound(_)) => {
                    set_action_error.set(Some("Không tìm thấy đơn để cập nhật.".to_string()))
                }
                Err(err) => set_action_error.set(Some(err.message())),
            }
        });
    };

    let filtered = move || filter_orders(&orders.get(), &status_filter.get(), &query.get());
    let visible = move || paginate(&filtered(), page.get(), PER_PAGE);

    let status_options = move || {
        let mut options = vec![("".to_string(), "Tất cả trạng thái".to_string())];
        options.extend(
            FILTER_STATUSES
                .iter()
                .map(|status| (status.to_string(), order_status_label(status).to_string())),
        );
        options
    };

    // Bấm dòng: chọn đơn hiển thị ở ô xem trước. Viewport nhỏ (<sm) thì mở
    // Drawer chứa cùng nội dung xem trước; điểm dữ liệu dòng hàng lấy thêm
    // từ chi tiết để không ép `Order` tự sinh dữ liệu.
    let on_row_click = Callback::new(move |index: usize| {
        let Some(order) = paginate(&filtered(), page.get(), PER_PAGE)
            .0
            .into_iter()
            .nth(index)
        else {
            return;
        };
        set_selected.set(Some(order.clone()));
        set_items.set(None);
        let code = order.tracking_code.clone();
        // Panel xem trước chỉ hiện từ `xl` (≥1280px); dưới ngưỡng đó mở
        // Drawer, nên ngưỡng ở đây phải khớp class `hidden xl:block` của panel.
        // Ở 1024–1279 hai cột bảng + xem trước chồng lên nhau và cắt cột.
        let narrow = web_sys::window()
            .and_then(|window| window.inner_width().ok())
            .and_then(|value| value.as_f64())
            .unwrap_or(1280.0)
            < 1280.0;
        if narrow {
            set_drawer_open.set(true);
        }
        spawn_local(async move {
            // Không có dòng hàng vẫn xem trước được từ dữ liệu danh sách.
            if let Ok(value) = api::get(Portal::Tenant, &format!("/orders/track/{code}")).await {
                let list = value
                    .get("items")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                set_items.set(Some(list));
            }
        });
    });

    // Nội dung xem trước dùng chung cho panel bên phải và Drawer mobile.
    let preview = move |order: Order, detail_items: Option<Vec<Value>>| -> AnyView {
        let code = order.tracking_code.clone();
        let recipient = order.recipient_name.clone();
        let phone = order.recipient_phone.clone();
        let cod = format_currency(order.cod_amount);
        let fee = format_currency(order.shipping_fee);
        let created = format_datetime(&order.created_at);
        let tone = order_status_tone(&order.status);
        let label = order_status_label(&order.status);
        let advance_target = next_status(&order.status);
        let can_cancel = is_cancellable(&order.status);
        let for_advance = order.clone();
        let for_cancel = order.clone();
        let first_items = detail_items
            .unwrap_or_default()
            .into_iter()
            .take(2)
            .map(|item| {
                let product = item.get("product").cloned().unwrap_or(Value::Null);
                let name = text(&product, "name");
                let sku = text(&product, "sku");
                let quantity = item.get("quantity").and_then(Value::as_i64).unwrap_or(0);
                (name, sku, quantity)
            })
            .collect::<Vec<_>>();

        view! {
            <div class="space-y-4">
                <div class="font-mono text-[15px] font-semibold text-ink">{code.clone()}</div>
                <StatusLabel tone=tone>{label}</StatusLabel>

                <KeyValueStrip
                    items=vec![
                        ("Người nhận".to_string(), recipient),
                        ("SĐT".to_string(), phone),
                        ("COD".to_string(), cod),
                        ("Phí vận chuyển".to_string(), fee),
                        ("Tạo lúc".to_string(), created),
                    ]
                />

                {move || {
                    if first_items.is_empty() {
                        return ().into_any();
                    }
                    view! {
                        <div class="border-t border-line pt-3">
                            <h3 class="text-[10px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                "Dòng hàng đầu"
                            </h3>
                            <ul class="divide-y divide-line">
                                {first_items.iter().map(|(name, sku, quantity)| {
                                    let name = name.clone();
                                    let sku = sku.clone();
                                    view! {
                                        <li class="flex items-baseline justify-between gap-3 py-1.5">
                                            <span class="min-w-0 truncate text-[12px] text-ink">
                                                {name}
                                                {(!sku.is_empty()).then(|| view! {
                                                    <span class="ml-1 font-mono text-[10px] text-ink-faint">
                                                        {sku}
                                                    </span>
                                                })}
                                            </span>
                                            <span class="shrink-0 tabular-nums text-[12px] text-ink">
                                                "×" {*quantity}
                                            </span>
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                        </div>
                    }
                    .into_any()
                }}

                <div class="flex flex-col gap-2 border-t border-line pt-3">
                    {can_write.then(|| advance_target.map(|(_, action_label)| view! {
                        <Button
                            size=ButtonSize::Sm
                            on_click=Callback::new(move |_| advance(for_advance.clone()))
                        >
                            {action_label}
                        </Button>
                    }))}
                    {(can_write && can_cancel).then(|| view! {
                        <Button
                            size=ButtonSize::Sm
                            variant=ButtonVariant::Danger
                            on_click=Callback::new(move |_| cancel_order(for_cancel.clone(), reload, set_selected, set_action_error))
                        >
                            "Huỷ"
                        </Button>
                    })}
                    <a
                        href=Portal::Tenant.href(&format!("/orders/{code}"))
                        class="text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2"
                    >
                        "Mở chi tiết"
                    </a>
                </div>
            </div>
        }
        .into_any()
    };

    let columns = vec![
        Column::identity("Mã vận đơn"),
        Column::from_sm("Người nhận"),
        Column::from_sm("SĐT"),
        Column::num("COD"),
        Column::always("Trạng thái"),
        Column::from_xl("Ngày tạo"),
    ];

    view! {
        <div class="space-y-5">
            <PageBar
                eyebrow="02 · VẬN HÀNH"
                title="Đơn hàng"
                description="Theo dõi và chuyển trạng thái đơn. Bộ lọc và phân trang xử lý trên dữ liệu đã tải."
            />

            <TableToolbar>
                <SearchInput
                    id="orders-search"
                    value=query.get()
                    placeholder="Mã vận đơn, người nhận, SĐT"
                    on_input=Callback::new(move |value| {
                        set_query.set(value);
                        set_page.set(1);
                        set_selected.set(None);
                    })
                    aria_label="Tìm kiếm đơn"
                />
                <SegmentedFilter
                    options=status_options()
                    value=status_filter
                    on_change=Callback::new(move |value| {
                        set_status_filter.set(value);
                        set_page.set(1);
                        set_selected.set(None);
                    })
                />
            </TableToolbar>

            {move || action_error.get().map(|message| view! {
                <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
            })}

            <div class="grid gap-6 xl:grid-cols-[minmax(0,1fr)_360px]">
                <div class="min-w-0">
                    {move || {
                        if loading.get() {
                            return view! { <LoadingRows columns=6 rows=8 /> }.into_any();
                        }
                        if let Some(message) = error.get() {
                            return view! {
                                <ErrorState
                                    message=message
                                    on_retry=Callback::new(move |_| reload())
                                />
                            }
                            .into_any();
                        }
                        let list = visible().0;
                        if list.is_empty() {
                            return view! {
                                <EmptyState
                                    title="Chưa có đơn nào"
                                    description="Đơn mới sẽ xuất hiện ở đây sau khi tạo."
                                />
                            }
                            .into_any();
                        }

                        let rows: Vec<Vec<ChildrenFn>> = list
                            .into_iter()
                            .map(|order| {
                                let code = order.tracking_code.clone();
                                let recipient = order.recipient_name.clone();
                                let phone = order.recipient_phone.clone();
                                let cod = order.cod_amount;
                                let created = order.created_at.clone();
                                let tone = order_status_tone(&order.status);
                                let label = order_status_label(&order.status);
                                vec![
                                    Arc::new(move || {
                                        view! {
                                            <span class="font-mono text-[11px] font-medium text-ink">
                                                {code.clone()}
                                            </span>
                                        }
                                        .into_any()
                                    }) as ChildrenFn,
                                    Arc::new(move || {
                                        view! {
                                            <span class="truncate text-[12px] text-ink-soft">
                                                {recipient.clone()}
                                            </span>
                                        }
                                        .into_any()
                                    }) as ChildrenFn,
                                    Arc::new(move || {
                                        view! {
                                            <span class="tabular-nums text-[12px] text-ink-soft">
                                                {phone.clone()}
                                            </span>
                                        }
                                        .into_any()
                                    }) as ChildrenFn,
                                    Arc::new(move || {
                                        view! {
                                            <span class="tabular-nums text-[12px] text-ink">
                                                {format_currency(cod)}
                                            </span>
                                        }
                                        .into_any()
                                    }) as ChildrenFn,
                                    Arc::new(move || {
                                        view! { <StatusLabel tone=tone>{label}</StatusLabel> }
                                            .into_any()
                                    }) as ChildrenFn,
                                    Arc::new(move || {
                                        view! {
                                            <span class="tabular-nums text-[12px] text-ink-faint">
                                                {format_datetime(&created)}
                                            </span>
                                        }
                                        .into_any()
                                    }) as ChildrenFn,
                                ]
                            })
                            .collect();

                        view! {
                            <DataTable
                                columns=columns.clone()
                                rows=rows
                                on_row_click=on_row_click
                            />
                        }
                        .into_any()
                    }}
                </div>

                // Panel xem trước chỉ có nghĩa khi đủ chỗ hai cột; dưới `lg`
                // việc xem trước nằm trong Drawer (mở khi bấm dòng).
                <div class="sticky top-[100px] hidden xl:block">
                    {move || {
                        let Some(order) = selected.get() else {
                            return view! {
                                <Panel title="Xem trước" label="CHỌN MỘT DÒNG">
                                    <EmptyState
                                        title="Chưa chọn đơn"
                                        description="Bấm vào một dòng để xem trước và xử lý."
                                    />
                                </Panel>
                            }
                            .into_any();
                        };
                        let detail = items.get();
                        view! {
                            <Panel title="Xem trước" label="CHỌN MỘT DÒNG">
                                {preview(order, detail)}
                            </Panel>
                        }
                        .into_any()
                    }}
                </div>
            </div>

            {move || {
                let total = filtered().len();
                view! {
                    <div class="mt-3">
                        <ui::PaginationInfo
                            page=page.get()
                            per_page=PER_PAGE
                            total=total
                            on_change=Callback::new(move |value| {
                                set_page.set(value);
                                set_selected.set(None);
                            })
                        />
                    </div>
                }
            }}

            <Drawer
                open=Signal::derive(move || drawer_open.get())
                title="Xem trước đơn hàng"
                on_close=Callback::new(move |_| set_drawer_open.set(false))
            >
                {move || {
                    let Some(order) = selected.get() else {
                        return ().into_any();
                    };
                    preview(order, items.get())
                }}
            </Drawer>
        </div>
    }
}

/// Huỷ đơn. Chỉ hiện với trạng thái cho phép; backend vẫn kiểm lại.
fn cancel_order(
    order: Order,
    reload: impl Fn() + Copy + Send + 'static,
    set_selected: WriteSignal<Option<Order>>,
    set_action_error: WriteSignal<Option<String>>,
) {
    let id = order.id;
    spawn_local(async move {
        // `POST /orders/{id}/cancel` lo ghi trạng thái `CANCELLED` kèm outbox
        // `order.cancelled`; không đi qua `/status` để không lệch nghiệp vụ BE.
        let body = json!({});
        match api::post(Portal::Tenant, &format!("/orders/{id}/cancel"), &body).await {
            Ok(_) => {
                set_selected.update(|current| {
                    if let Some(order) = current.as_mut() {
                        if order.id == id {
                            order.status = "CANCELLED".to_string();
                        }
                    }
                });
                reload();
            }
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
    fn local_datetime_input_converts_to_rfc3339_for_backend_parsing() {
        assert_eq!(
            local_input_to_rfc3339("2026-12-20T09:30"),
            Some("2026-12-20T09:30:00Z".to_string())
        );
        assert_eq!(
            local_input_to_rfc3339(" 2026-12-20 09:30:15 "),
            Some("2026-12-20T09:30:15Z".to_string())
        );
        assert_eq!(local_input_to_rfc3339(""), None);
        assert_eq!(local_input_to_rfc3339("20/12/2026 09:30"), None);
        assert_eq!(local_input_to_rfc3339("2026-12-20"), None);
    }

    #[test]
    fn every_filter_status_has_a_label() {
        for status in FILTER_STATUSES {
            assert_ne!(order_status_label(status), "Không xác định", "{status}");
        }
    }
}
