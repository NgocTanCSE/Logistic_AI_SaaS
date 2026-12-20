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

//! Sổ tồn kho: danh sách theo SKU/kho/bin và Drawer chi tiết `GET /inventory/{id}`.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;

use shared::api;
use shared::auth::Portal;
use shared::format::format_datetime;
use ui::{
    Column, DataTable, DefinitionList, Drawer, EmptyState, ErrorState, LoadingRows, PageBar,
    PaginationInfo, Panel, PartialBanner, StatusDot, StatusTone,
};

use crate::pages::util::{
    cell_mono, cell_number, cell_text, dash, int_of, nested_text_of, rows_of, status_tone, text_of,
};

const INVENTORY_PER_PAGE: usize = 20;

fn inventory_page_path(page: usize, limit: usize) -> String {
    format!("/inventory?page={}&limit={}", page.max(1), limit.max(1))
}

/// `(total, limit)` từ envelope `{data, meta}`; endpoint không kèm meta thì
/// lấy độ dài trang hiện tại làm tổng (không vỡ khi backend đổi shape).
fn page_meta(value: &Value, fallback_limit: usize) -> (usize, usize) {
    let meta = value.get("meta");
    let total = meta
        .and_then(|m| m.get("total"))
        .and_then(Value::as_u64)
        .map(|value| value as usize)
        .unwrap_or_else(|| rows_of(value).len());
    let limit = meta
        .and_then(|m| m.get("limit"))
        .and_then(Value::as_u64)
        .map(|value| value as usize)
        .filter(|value| *value > 0)
        .unwrap_or(fallback_limit);
    (total, limit)
}

#[component]
pub fn InventoryPage() -> impl IntoView {
    let (items, set_items) = signal(None::<Vec<Value>>);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);
    let (page, set_page) = signal(1usize);
    let (total, set_total) = signal(0usize);
    let (per_page, set_per_page) = signal(INVENTORY_PER_PAGE);

    let (detail_open, set_detail_open) = signal(false);
    let (detail_loading, set_detail_loading) = signal(false);
    let (detail_error, set_detail_error) = signal(None::<String>);
    let (detail, set_detail) = signal(None::<Value>);
    let (detail_id, set_detail_id) = signal(String::new());

    Effect::new(move |_| {
        let _ = reload.get();
        let current_page = page.get();
        let path = inventory_page_path(current_page, INVENTORY_PER_PAGE);
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Warehouse, &path).await {
                Ok(value) => {
                    let rows = rows_of(&value);
                    let (total_rows, limit) = page_meta(&value, INVENTORY_PER_PAGE);
                    set_total.set(total_rows);
                    set_per_page.set(limit);
                    set_items.set(Some(rows));
                    set_error.set(None);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_items.set(None);
                }
            }
            set_loading.set(false);
        });
    });

    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));

    let load_detail = Callback::new(move |id: String| {
        set_detail_id.set(id.clone());
        set_detail_open.set(true);
        set_detail_loading.set(true);
        set_detail_error.set(None);
        set_detail.set(None);
        spawn_local(async move {
            match api::get(Portal::Warehouse, &format!("/inventory/{id}")).await {
                Ok(value) => set_detail.set(Some(value)),
                Err(err) => set_detail_error.set(Some(err.message())),
            }
            set_detail_loading.set(false);
        });
    });

    let retry_detail = Callback::new(move |_: ()| {
        let id = detail_id.get_untracked();
        if id.is_empty() {
            return;
        }
        set_detail_loading.set(true);
        set_detail_error.set(None);
        set_detail.set(None);
        spawn_local(async move {
            match api::get(Portal::Warehouse, &format!("/inventory/{id}")).await {
                Ok(value) => set_detail.set(Some(value)),
                Err(err) => set_detail_error.set(Some(err.message())),
            }
            set_detail_loading.set(false);
        });
    });

    view! {
        <PageBar
            eyebrow="KHO · TỒN"
            title="Sổ tồn kho"
            description="Số lượng khả dụng theo SKU và kho."
        />

        <Panel title="Danh sách" label="TRONG CA">
            {move || {
                if loading.get() {
                    return view! { <LoadingRows columns=6 rows=4 /> }.into_any();
                }
                if let Some(message) = error.get() {
                    return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                }
                let Some(rows) = items.get() else {
                    return view! {
                        <PartialBanner tone=StatusTone::Info>"Chưa tải được tồn kho."</PartialBanner>
                    }
                    .into_any();
                };
                if rows.is_empty() {
                    return view! {
                        <EmptyState
                            title="Chưa có tồn kho"
                            description="Nhận hàng vào bin để bắt đầu ghi tồn kho."
                        />
                    }
                    .into_any();
                }
                let table_rows: Vec<Vec<ChildrenFn>> = rows
                    .iter()
                    .map(|row| {
                        vec![
                            cell_mono(nested_text_of(row, "product", "sku")),
                            cell_text(nested_text_of(row, "product", "name")),
                            cell_text(nested_text_of(row, "warehouse", "name")),
                            cell_mono(nested_text_of(row, "bin", "barcode")),
                            cell_number(int_of(row, "quantityOnHand").to_string()),
                            cell_number(int_of(row, "quantityAllocated").to_string()),
                        ]
                    })
                    .collect();
                view! {
                    <DataTable
                        columns=vec![
                            Column::identity("SKU"),
                            Column::always("Sản phẩm"),
                            Column::from_sm("Kho"),
                            Column::from_sm("Bin"),
                            Column::num("Tồn thực"),
                            Column::num("Đã giữ"),
                        ]
                        rows=table_rows
                        on_row_click=Callback::new(move |index: usize| {
                            let Some(rows) = items.get_untracked() else {
                                return;
                            };
                            let Some(row) = rows.get(index).cloned() else {
                                return;
                            };
                            load_detail.run(text_of(&row, "id"));
                        })
                    />
                    <p class="mt-3 text-[11px] text-ink-faint">
                        "Bấm một dòng để xem chi tiết tồn kho."
                    </p>
                }
                .into_any()
            }}
        </Panel>

        {move || view! {
            <PaginationInfo
                page=page.get()
                per_page=per_page.get()
                total=total.get()
                on_change=Callback::new(move |value: usize| set_page.set(value.max(1)))
            />
        }}

        <Drawer
            open=Signal::derive(move || detail_open.get())
            title="Chi tiết tồn kho"
            on_close=Callback::new(move |_: ()| set_detail_open.set(false))
        >
            {move || {
                if detail_loading.get() {
                    return view! { <LoadingRows columns=4 rows=6 /> }.into_any();
                }
                if let Some(message) = detail_error.get() {
                    return view! {
                        <ErrorState message=message on_retry=retry_detail />
                    }
                    .into_any();
                }
                let Some(row) = detail.get() else {
                    return view! {
                        <EmptyState
                            title="Chưa có dữ liệu tồn kho"
                            description="Chọn một dòng trong sổ để xem chi tiết."
                        />
                    }
                    .into_any();
                };
                let product_sku = nested_text_of(&row, "product", "sku");
                let product_name = nested_text_of(&row, "product", "name");
                let product_label = if !product_sku.is_empty() && !product_name.is_empty() {
                    format!("{product_sku} · {product_name}")
                } else if !product_sku.is_empty() {
                    product_sku.clone()
                } else if !product_name.is_empty() {
                    product_name
                } else {
                    dash(&text_of(&row, "productId"))
                };
                let warehouse_name = nested_text_of(&row, "warehouse", "name");
                let warehouse_label = if warehouse_name.is_empty() {
                    dash(&text_of(&row, "warehouseId"))
                } else {
                    warehouse_name
                };
                let bin_barcode = nested_text_of(&row, "bin", "barcode");
                let bin_label = if bin_barcode.is_empty() {
                    dash(&text_of(&row, "binId"))
                } else {
                    bin_barcode
                };
                let on_hand = int_of(&row, "quantityOnHand");
                let allocated = int_of(&row, "quantityAllocated");
                let status_value = text_of(&row, "status");
                let items = vec![
                    ("Sản phẩm".to_string(), product_label),
                    ("Kho".to_string(), warehouse_label),
                    ("Bin".to_string(), bin_label),
                    ("Lô".to_string(), dash(&text_of(&row, "batchNumber"))),
                    ("LPN".to_string(), dash(&text_of(&row, "lpn"))),
                    (
                        "Hạn dùng".to_string(),
                        format_datetime(&text_of(&row, "expiryDate")),
                    ),
                    ("Tồn thực".to_string(), on_hand.to_string()),
                    ("Đã giữ".to_string(), allocated.to_string()),
                    (
                        "Khả dụng".to_string(),
                        (on_hand - allocated).max(0).to_string(),
                    ),
                    ("Phiên bản".to_string(), int_of(&row, "version").to_string()),
                    (
                        "Tạo lúc".to_string(),
                        format_datetime(&text_of(&row, "createdAt")),
                    ),
                    (
                        "Cập nhật".to_string(),
                        format_datetime(&text_of(&row, "updatedAt")),
                    ),
                ];
                view! {
                    <div class="space-y-4">
                        <div class="flex items-center gap-2">
                            <StatusDot tone=status_tone(&status_value) />
                            <span class="text-[12px] text-ink">
                                {shell::resource::status_label(&status_value)}
                            </span>
                            <span class="font-mono text-[11px] text-ink-faint">
                                {dash(&text_of(&row, "id"))}
                            </span>
                        </div>
                        <DefinitionList items=items />
                    </div>
                }
                .into_any()
            }}
        </Drawer>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn inventory_requests_server_pages() {
        assert_eq!(inventory_page_path(1, 20), "/inventory?page=1&limit=20");
        assert_eq!(inventory_page_path(3, 20), "/inventory?page=3&limit=20");
        assert_eq!(inventory_page_path(0, 0), "/inventory?page=1&limit=1");
    }

    #[test]
    fn page_meta_reads_envelope_total_and_falls_back_to_rows() {
        let envelope = json!({
            "data": [{ "id": "1" }],
            "meta": { "total": 137, "page": 3, "limit": 20 }
        });
        assert_eq!(page_meta(&envelope, 20), (137, 20));

        let array = json!([{ "id": "1" }, { "id": "2" }]);
        assert_eq!(page_meta(&array, 20), (2, 20));
    }
}
