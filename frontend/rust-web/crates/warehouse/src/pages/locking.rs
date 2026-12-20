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

//! Khoá lạc quan khi ghi tồn kho — màn ĐỌC của app Kho.
//!
//! Chuyển từ tenant-web: phiên bản ghi `version` là chi tiết của app sở hữu
//! tồn kho, tenant-web không dựng bản sao.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;
use std::sync::Arc;

use shared::api;
use shared::auth::Portal;
use ui::{Column, DataTable, EmptyState, ErrorState, LoadingRows, PageBar, Panel};

#[component]
pub fn InventoryLocking() -> impl IntoView {
    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);

    let reload = move || {
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Warehouse, "/inventory?limit=200").await {
                Ok(value) => {
                    let list = value
                        .get("data")
                        .and_then(Value::as_array)
                        .cloned()
                        .or_else(|| value.as_array().cloned())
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

    view! {
        <section class="py-2">
            <PageBar
                eyebrow="KHO · TỒN KHO"
                title="Khoá lạc quan"
                description="Phiên bản ghi của từng dòng tồn kho — ghi lệch phiên bản sẽ bị từ chối."
            />
            <div class="mt-6">
                <Panel title="Phiên bản" label="PHIÊN BẢN" index="01">
                    {move || {
                        if loading.get() {
                            return view! { <LoadingRows columns=5 rows=5 /> }.into_any();
                        }
                        if let Some(message) = error.get() {
                            return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                        }
                        let list = rows.get();
                        if list.is_empty() {
                            return view! {
                                <EmptyState
                                    title="Chưa có dòng tồn kho"
                                    description="Dòng tồn kho xuất hiện sau khi nhận hàng."
                                />
                            }
                            .into_any();
                        }
                        let columns = vec![
                            Column::identity("Mã hàng"),
                            Column::from_sm("Kho"),
                            Column::from_sm("Lô"),
                            Column::always("Phiên bản"),
                            Column::num("Cập nhật"),
                        ];
                        let table_rows: Vec<Vec<ChildrenFn>> = list
                            .iter()
                            .map(|row| {
                                let sku = field(row, "productSku");
                                let warehouse = field(row, "warehouseId");
                                let batch = field(row, "batchNumber");
                                let version =
                                    row.get("version").and_then(Value::as_i64).unwrap_or(0);
                                let updated = row
                                    .get("updatedAt")
                                    .and_then(Value::as_str)
                                    .unwrap_or_default();
                                let updated = shared::format::format_datetime(updated);
                                vec![
                                    Arc::new(move || {
                                        view! {
                                            <span class="block font-mono text-[11px] text-ink">
                                                {sku.clone()}
                                            </span>
                                        }
                                        .into_any()
                                    }) as ChildrenFn,
                                    Arc::new(move || {
                                        view! {
                                            <span class="block text-[12px] text-ink-soft">
                                                {warehouse.clone()}
                                            </span>
                                        }
                                        .into_any()
                                    }) as ChildrenFn,
                                    Arc::new(move || {
                                        view! {
                                            <span class="block font-mono text-[11px] text-ink-soft">
                                                {batch.clone()}
                                            </span>
                                        }
                                        .into_any()
                                    }) as ChildrenFn,
                                    Arc::new(move || {
                                        view! {
                                            <span class="block tabular-nums text-[12px] text-ink">
                                                {format!("v{version}")}
                                            </span>
                                        }
                                        .into_any()
                                    }) as ChildrenFn,
                                    Arc::new(move || {
                                        view! {
                                            <span class="block text-right tabular-nums text-[12px] text-ink-soft">
                                                {updated.clone()}
                                            </span>
                                        }
                                        .into_any()
                                    }) as ChildrenFn,
                                ]
                            })
                            .collect();
                        view! { <DataTable columns=columns rows=table_rows /> }.into_any()
                    }}
                </Panel>
            </div>
            <p class="mt-4 max-w-[62ch] text-[11px] leading-5 text-ink-faint">
                "Phiên bản tăng mỗi lần điều chỉnh, nhận hàng hoặc chuyển kho. Gửi kèm phiên bản cũ sẽ bị từ chối "
                "để hai người cùng sửa một dòng không ghi đè nhau."
            </p>
        </section>
    }
}

fn field(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}
