//! Tải đơn lên cho một tenant (Super Admin).
//!
//! `POST /orders/bulk/upload` là route tenant-scoped: token super admin không
//! mang tenant, nên phải chọn tenant và gửi `x-tenant-slug`. Chọn xong mới bật
//! ô chọn file để không thể tải nhầm vào tenant khác.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;
use wasm_bindgen::JsCast;

use shared::api;
use shared::auth::Portal;
use ui::{EditorialPageHeader, EditorialSection, EmptyNote, Select};

fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| value.as_array().cloned())
        .unwrap_or_default()
}

#[component]
pub fn UploadOrders() -> impl IntoView {
    let (tenants, set_tenants) = signal(Vec::<Value>::new());
    let (slug, set_slug) = signal(String::new());
    let (loading, set_loading) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (summary, set_summary) = signal(None::<String>);
    let (failures, set_failures) = signal(Vec::<String>::new());

    spawn_local(async move {
        match api::get(Portal::Admin, "/admin/tenants?limit=200").await {
            Ok(value) => {
                let list = rows_of(&value);
                if let Some(first) = list
                    .first()
                    .and_then(|row| row.get("slug"))
                    .and_then(Value::as_str)
                {
                    set_slug.set(first.to_string());
                }
                set_tenants.set(list);
            }
            Err(err) => set_error.set(Some(format!(
                "Không tải được danh sách tenant: {}",
                err.message()
            ))),
        }
    });

    let on_file = Callback::new(move |event: web_sys::Event| {
        if loading.get_untracked() {
            return;
        }
        let Some(input) = event
            .target()
            .and_then(|target| target.dyn_into::<web_sys::HtmlInputElement>().ok())
        else {
            return;
        };
        let Some(file) = input.files().and_then(|files| files.get(0)) else {
            return;
        };

        let name = file.name();
        let lower = name.to_ascii_lowercase();
        if !(lower.ends_with(".csv") || lower.ends_with(".xlsx")) {
            set_error.set(Some("Chỉ nhận file .csv hoặc .xlsx.".to_string()));
            return;
        }

        let slug_value = slug.get_untracked();
        if slug_value.is_empty() {
            set_error.set(Some("Chọn tenant trước khi tải file.".to_string()));
            return;
        }

        let content_type = if lower.ends_with(".xlsx") {
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
        } else {
            "text/csv"
        }
        .to_string();

        set_loading.set(true);
        set_error.set(None);
        set_summary.set(None);
        set_failures.set(Vec::new());

        spawn_local(async move {
            let bytes = match file.array_buffer().await {
                Ok(buffer) => js_sys::Uint8Array::new(&buffer).to_vec(),
                Err(_) => {
                    set_error.set(Some("Không đọc được file đã chọn.".to_string()));
                    set_loading.set(false);
                    return;
                }
            };

            let result = api::post_file_with_slug(
                Portal::Admin,
                "/orders/bulk/upload",
                "file",
                &name,
                &content_type,
                &bytes,
                Some(&slug_value),
            )
            .await;

            match result {
                Ok(value) => {
                    let total = value.get("total").and_then(Value::as_i64).unwrap_or(0);
                    let success = value.get("success").and_then(Value::as_i64).unwrap_or(0);
                    let failed = value.get("failed").and_then(Value::as_i64).unwrap_or(0);
                    set_summary.set(Some(format!(
                        "Tenant {slug_value}: tạo {success} / {total} đơn, {failed} dòng lỗi."
                    )));
                    set_failures.set(
                        value
                            .get("errors")
                            .and_then(Value::as_array)
                            .map(|items| {
                                items
                                    .iter()
                                    .map(|item| {
                                        format!(
                                            "Dòng {}: {}",
                                            item.get("row").and_then(Value::as_i64).unwrap_or(0),
                                            item.get("message")
                                                .and_then(Value::as_str)
                                                .unwrap_or_default()
                                        )
                                    })
                                    .collect()
                            })
                            .unwrap_or_default(),
                    );
                }
                Err(err) => set_error.set(Some(err.message())),
            }
            set_loading.set(false);
        });
    });

    let options = move || {
        tenants
            .get()
            .into_iter()
            .map(|row| {
                let slug = row
                    .get("slug")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let name = row
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                (slug.clone(), format!("{name} · {slug}"))
            })
            .collect::<Vec<_>>()
    };

    view! {
        <section class="py-2">
            <EditorialPageHeader
                eyebrow="NỀN TẢNG · ĐƠN HÀNG"
                title="Tải đơn lên"
                description="Tải đơn vào một tenant. Nhận file .csv hoặc .xlsx, tối đa 1.000 đơn."
            />

            <div class="mt-6 max-w-2xl space-y-5">
                <EditorialSection title="Chọn tenant">
                    {move || {
                        let list = options();
                        if list.is_empty() {
                            return view! {
                                <EmptyNote>"Chưa có tenant nào để tải đơn vào."</EmptyNote>
                            }.into_any();
                        }
                        view! {
                            <Select
                                id="upload-tenant"
                                label="Tenant"
                                value=slug.get()
                                options=list
                                on_change=Callback::new(move |value: String| set_slug.set(value))
                            />
                        }.into_any()
                    }}
                </EditorialSection>

                <EditorialSection title="Tải file">
                    <label class="inline-flex cursor-pointer items-center gap-3 rounded-md border border-dashed border-line-strong px-4 py-2.5 text-[12px] font-medium text-ink-soft hover:bg-surface-alt">
                        <span>
                            {move || if loading.get() { "Đang tải lên…" } else { "Chọn file CSV/Excel" }}
                        </span>
                        <input
                            type="file"
                            accept=".csv,.xlsx,text/csv,application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
                            class="sr-only"
                            disabled=loading.get()
                            on:change=move |event| on_file.run(event)
                        />
                    </label>
                    <p class="mt-2 text-[11px] leading-5 text-ink-faint">
                        "Dòng tiêu đề cần có recipientName, recipientPhone, recipientAddress; "
                        "thêm được clientOrderRef, codAmount, shippingFee."
                    </p>

                    {move || summary.get().map(|message| view! {
                        <p class="mt-3 border-l-2 border-accent py-1 pl-3 text-[12px] text-ink">
                            {message}
                            " "
                            <a href="/admin/orders" class="text-accent underline decoration-accent/30 underline-offset-2">
                                "Xem đơn"
                            </a>
                        </p>
                    })}

                    {move || {
                        let list = failures.get();
                        if list.is_empty() {
                            return ().into_any();
                        }
                        view! {
                            <ul class="mt-3 divide-y divide-line border-y border-line">
                                {list.into_iter().map(|message| view! {
                                    <li class="py-2 text-[11px] text-danger">{message}</li>
                                }).collect_view()}
                            </ul>
                        }.into_any()
                    }}

                    {move || error.get().map(|message| view! {
                        <p role="alert" class="mt-3 border-l-2 border-danger py-1 pl-3 text-[12px] text-danger">
                            {message}
                        </p>
                    })}
                </EditorialSection>
            </div>
        </section>
    }
}
