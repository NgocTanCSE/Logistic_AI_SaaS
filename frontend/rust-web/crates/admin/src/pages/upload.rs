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


//! Tải đơn lên cho một tenant (Super Admin) — chế độ LÀM.
//!
//! `POST /orders/bulk/upload` là route tenant-scoped: token super admin không
//! mang tenant, nên phải chọn tenant và gửi `x-tenant-slug`. Chọn xong mới bật
//! ô chọn file để không thể tải nhầm vào tenant khác.
//!
//! Luồng 3 bước: chọn tệp → ghép cột → kết quả. Tên file .csv được đọc dòng
//! tiêu đề ở client để người dùng đối chiếu cột; .xlsx chỉ backend đọc được.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;
use wasm_bindgen::JsCast;

use shared::api;
use shared::auth::Portal;
use ui::{
    Button, ButtonVariant, DefinitionList, LoadingRows, PageBar, Panel, PartialBanner, Select,
    StatusDot, StatusTone,
};

fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| value.as_array().cloned())
        .unwrap_or_default()
}

fn text(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Các bước của luồng tải: tệp → ghép cột → kết quả.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    File,
    Map,
    Result,
}

/// Thanh stepper dạng sổ: chỉ mục mono, mục hiện tại gạch chân ink,
/// mục đã qua dấu chấm teal (một điểm teal duy nhất trên trang).
#[component]
fn Stepper(step: Step) -> impl IntoView {
    let items = [
        (Step::File, "01", "Tệp"),
        (Step::Map, "02", "Ghép cột"),
        (Step::Result, "03", "Kết quả"),
    ];
    let nodes = items
        .into_iter()
        .map(|(value, number, label)| {
            let done = (value as u8) < (step as u8);
            let current = value == step;
            view! {
                <span
                    class=move || {
                        let class = if current {
                            "border-b-2 border-ink font-semibold text-ink"
                        } else if done {
                            "text-accent"
                        } else {
                            "text-ink-faint"
                        };
                        format!("flex items-baseline gap-1.5 py-1 text-[11px] {class}")
                    }
                >
                    {done.then(|| view! { <StatusDot tone=StatusTone::Info /> })}
                    <span class="font-mono">{number}</span>
                    {label}
                </span>
            }
        })
        .collect_view();

    view! {
        <nav class="flex items-center gap-6" aria-label="Các bước tải đơn">{nodes}</nav>
    }
}

#[derive(Debug, Clone, Default)]
struct Outcome {
    total: usize,
    success: usize,
    failed: usize,
    failures: Vec<String>,
}

/// Cột bắt buộc của file đơn, ghép theo normalize_header giống trang customer:
/// tên cột thật trong file → tên trường hệ thống.
const UPLOAD_COLUMNS: &[(&str, &[&str])] = &[
    ("recipientName", &["recipientname", "nguoinhan", "ten"]),
    (
        "recipientPhone",
        &["recipientphone", "sodienthoai", "phone", "sdt"],
    ),
    (
        "recipientAddress",
        &["recipientaddress", "diachi", "address"],
    ),
    (
        "clientOrderRef",
        &["clientorderref", "madonkhach", "reference"],
    ),
    ("codAmount", &["codamount", "cod", "tiencod"]),
    ("shippingFee", &["shippingfee", "phivanchuyen", "fee"]),
];

fn normalize_header(value: &str) -> String {
    value
        .trim()
        .trim_matches('"')
        .to_lowercase()
        .replace(['_', ' '], "")
}

/// Tìm tên cột trong file cho mỗi trường hệ thống. `headers` là các cột thật
/// của file (đã normalize); trường chưa tìm thấy trả "—".
fn header_map(headers: &[String]) -> Vec<(String, String)> {
    UPLOAD_COLUMNS
        .iter()
        .map(|(field, aliases)| {
            let found = headers
                .iter()
                .find(|header| aliases.contains(&header.as_str()));
            (
                field.to_string(),
                found.cloned().unwrap_or_else(|| "—".to_string()),
            )
        })
        .collect()
}

#[component]
pub fn UploadOrders() -> impl IntoView {
    let (tenants, set_tenants) = signal(Vec::<Value>::new());
    let (slug, set_slug) = signal(String::new());
    let (step, set_step) = signal(Step::File);
    let (file_name, set_file_name) = signal(String::new());
    let (file_is_csv, set_file_is_csv) = signal(false);
    let (header, set_header) = signal(None::<Vec<String>>);
    let (file, set_file) = signal(None::<web_sys::File>);
    let (loading, set_loading) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (outcome, set_outcome) = signal(None::<Outcome>);
    let (slug_missing, set_slug_missing) = signal(false);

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
        let slug_value = slug.get_untracked();
        if slug_value.trim().is_empty() {
            set_slug_missing.set(true);
            return;
        }
        set_slug_missing.set(false);

        let Some(input) = event
            .target()
            .and_then(|target| target.dyn_into::<web_sys::HtmlInputElement>().ok())
        else {
            return;
        };
        let Some(picked) = input.files().and_then(|files| files.get(0)) else {
            return;
        };

        let name = picked.name();
        let lower = name.to_ascii_lowercase();
        if !(lower.ends_with(".csv") || lower.ends_with(".xlsx")) {
            set_error.set(Some("Chỉ nhận file .csv hoặc .xlsx.".to_string()));
            return;
        }

        set_loading.set(true);
        set_error.set(None);
        set_outcome.set(None);

        let is_csv = lower.ends_with(".csv");
        let picked = picked.clone();
        spawn_local(async move {
            let header = if is_csv {
                // Đọc dòng tiêu đề để bước 02 ghép cột cho đúng tệp đang chọn.
                let promise = picked.clone().text();
                match wasm_bindgen_futures::JsFuture::from(promise).await {
                    Ok(value) => {
                        let text = value.as_string().unwrap_or_default();
                        let header_line = text
                            .lines()
                            .find(|line| !line.trim().is_empty())
                            .unwrap_or_default();
                        Some(
                            header_line
                                .split(',')
                                .map(normalize_header)
                                .collect::<Vec<_>>(),
                        )
                    }
                    Err(_) => None,
                }
            } else {
                None
            };

            set_header.set(header);
            set_file_name.set(name);
            set_file_is_csv.set(is_csv);
            set_file.set(Some(picked));
            set_loading.set(false);
            set_step.set(Step::Map);
        });
    });

    // Bước 01 → 02 chỉ cần tenant + tệp hợp lệ.
    let next_step = Callback::new(move |_: ()| {
        if loading.get_untracked() || file_name.get_untracked().is_empty() {
            set_error.set(Some("Chọn file .csv hoặc .xlsx trước.".to_string()));
            return;
        }
        set_error.set(None);
        set_step.set(Step::Map);
    });

    let submit = Callback::new(move |_: ()| {
        if loading.get_untracked() {
            return;
        }
        let slug_value = slug.get_untracked();
        if slug_value.trim().is_empty() {
            set_slug_missing.set(true);
            return;
        }
        set_slug_missing.set(false);
        let Some(picked) = file.get_untracked() else {
            set_error.set(Some("Chưa có file để tải lên.".to_string()));
            return;
        };

        let name = file_name.get_untracked();
        let content_type = if file_is_csv.get_untracked() {
            "text/csv".to_string()
        } else {
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".to_string()
        };

        set_loading.set(true);
        set_error.set(None);
        set_outcome.set(None);
        let slug_value = slug_value.to_string();

        spawn_local(async move {
            let bytes = match picked.array_buffer().await {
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
                    let failures = value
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
                        .unwrap_or_default();
                    set_outcome.set(Some(Outcome {
                        total: total.max(0) as usize,
                        success: success.max(0) as usize,
                        failed: failed.max(0) as usize,
                        failures,
                    }));
                    set_step.set(Step::Result);
                }
                Err(err) => set_error.set(Some(err.message())),
            }
            set_loading.set(false);
        });
    });

    let error_banner = move || {
        error.get().map(|message| {
            view! {
                <PartialBanner tone=StatusTone::Danger>
                    <span class="flex-1">{message}</span>
                </PartialBanner>
            }
            .into_any()
        })
    };

    let tenant_options = move || {
        tenants
            .get()
            .iter()
            .map(|row| {
                let slug = text(row, "slug");
                let name = text(row, "name");
                (slug.clone(), format!("{name} · {slug}"))
            })
            .collect::<Vec<_>>()
    };

    view! {
        <PageBar
            eyebrow="NỀN TẢNG · ĐƠN HÀNG"
            title="Tải đơn lên"
            description="Tải đơn vào một tenant. Nhận file .csv hoặc .xlsx, tối đa 1.000 đơn."
        />

        <Stepper step=step.get() />

        // Vùng chính thay đổi theo bước; thanh hành động dính đáy ở cuối file.
        <div class="pb-20">
            {move || match step.get() {
                Step::File => view! {
                    <div class="mt-6 max-w-2xl space-y-5">
                        <Panel index="01" label="TẢI TẬP TIN" title="Chọn tenant và tệp">
                            {error_banner()}
                            <div class="flex flex-col gap-3 sm:flex-row sm:items-start sm:gap-4">
                                <Select
                                    id="upload-tenant"
                                    label="Tenant"
                                    value=slug.get()
                                    options=tenant_options()
                                    on_change=Callback::new(move |value: String| set_slug.set(value))
                                />
                                <div class="flex-1">
                                    <label class="inline-flex w-full cursor-pointer items-center gap-3 rounded-md border border-dashed border-line-strong px-4 py-2.5 text-[12px] font-medium text-ink-soft hover:bg-surface-alt">
                                        <span>
                                            {move || if loading.get() { "Đang đọc tệp…" } else { "Chọn file CSV/Excel" }}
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
                                        "Dòng tiêu đề cần có recipientName, recipientPhone, recipientAddress; thêm được clientOrderRef, codAmount, shippingFee."
                                    </p>
                                    {move || slug_missing.get().then(|| view! {
                                        <p role="alert" class="mt-2 border-l-2 border-danger py-1 pl-3 text-[11px] text-danger">
                                            "Chọn tenant trước khi tải file."
                                        </p>
                                    })}
                                </div>
                            </div>
                        </Panel>
                    </div>
                }
                .into_any(),
                Step::Map => {
                    let map = header_map(&header.get().clone().unwrap_or_default());
                    let is_csv = file_is_csv.get();
                    let required = ["recipientName", "recipientPhone", "recipientAddress"];
                    let missing_fields = required
                        .iter()
                        .filter(|field| map.iter().any(|(key, found)| key == *field && found == "—"))
                        .cloned()
                        .collect::<Vec<_>>();
                    let map_view = if is_csv {
                        view! { <DefinitionList items=map /> }.into_any()
                    } else {
                        view! {
                            <p class="text-[12px] leading-5 text-ink-soft">
                                "File .xlsx chỉ backend đọc được dòng tiêu đề; đối chiếu cột theo sheet đầu tiên."
                            </p>
                        }
                        .into_any()
                    };
                    let missing_view = if is_csv && !missing_fields.is_empty() {
                        view! {
                            <p role="alert" class="mt-3 border-l-2 border-danger py-1 pl-3 text-[11px] text-danger">
                                {format!("Thiếu {} cột bắt buộc: {}", missing_fields.len(), missing_fields.join(", "))}
                            </p>
                        }
                        .into_any()
                    } else {
                        ().into_any()
                    };
                    view! {
                        <div class="mt-6 max-w-2xl">
                            <Panel
                                index="02"
                                label="GHÉP CỘT"
                                title=format!("Ghép cột {} vào trường hệ thống", file_name.get())
                            >
                                {map_view}
                                {missing_view}
                                <p class="mt-3 text-[12px] text-ink-soft">
                                    "Tên, số điện thoại và địa chỉ là bắt buộc ở mọi dòng; codAmount và shippingFee để trống nếu không có."
                                </p>
                            </Panel>
                        </div>
                    }
                    .into_any()
                }
                Step::Result => {
                    let result = outcome.get_untracked();
                    match result {
                        None => view! {
                            <div class="mt-6 max-w-2xl">
                                <Panel index="03" label="KẾT QUẢ" title="Đang tải lên…">
                                    <LoadingRows columns=2 rows=3 />
                                </Panel>
                            </div>
                        }
                        .into_any(),
                        Some(result) => {
                            let summary = format!(
                                "Tenant {}: tạo {} / {} đơn, {} dòng lỗi.",
                                slug.get(),
                                result.success,
                                result.total,
                                result.failed
                            );
                            let failures = result.failures.clone();
                            view! {
                                <div class="mt-6 max-w-2xl">
                                    <Panel index="03" label="KẾT QUẢ" title="Kết quả tải lên">
                                        <p class="text-[13px] font-medium text-ink">{summary}</p>
                                        {if failures.is_empty() {
                                            view! {
                                                <p class="mt-2 text-[12px] text-ink-soft">
                                                    "Tất cả đơn đã vào hàng chờ xử lý. "
                                                    <a href=Portal::Admin.href("/orders") class="text-accent underline decoration-accent/30 underline-offset-2">
                                                        "Xem đơn"
                                                    </a>
                                                </p>
                                            }
                                            .into_any()
                                        } else {
                                            view! {
                                                <ul class="mt-3 divide-y divide-line border-y border-line">
                                                    {failures.into_iter().map(|message| view! {
                                                        <li class="py-2 text-[11px] text-danger">{message}</li>
                                                    }).collect_view()}
                                                </ul>
                                            }
                                            .into_any()
                                        }}
                                    </Panel>
                                </div>
                            }
                            .into_any()
                        }
                    }
                }
            }}
        </div>

        // Thanh hành động dính đáy: mỗi bước một hành động chính.
        <div class="sticky bottom-0 z-20 border-t border-line bg-surface px-4 py-2">
            {move || match step.get() {
                Step::File => view! {
                    <div class="flex items-center justify-between">
                        <p class="text-[12px] text-ink-soft">
                            "Bước 01 · Chọn tenant và tệp"
                        </p>
                        <Button
                            variant=ButtonVariant::Primary
                            disabled=loading.get()
                            on_click=next_step
                        >
                            "Tiếp theo"
                        </Button>
                    </div>
                }
                .into_any(),
                Step::Map => view! {
                    <div class="flex items-center justify-between">
                        <Button
                            variant=ButtonVariant::Secondary
                            disabled=loading.get()
                            on_click=Callback::new(move |_| set_step.set(Step::File))
                        >
                            "Quay lại"
                        </Button>
                        <Button
                            variant=ButtonVariant::Primary
                            disabled=loading.get()
                            on_click=submit
                        >
                            {move || if loading.get() { "Đang tải lên…" } else { "Tải lên" }}
                        </Button>
                    </div>
                }
                .into_any(),
                Step::Result => view! {
                    <div class="flex items-center justify-between">
                        <p class="text-[12px] text-ink-soft">
                            "Hoàn tất bước 03 · Kết quả"
                        </p>
                        <Button
                            variant=ButtonVariant::Secondary
                            on_click=Callback::new(move |_| {
                                set_step.set(Step::File);
                                set_outcome.set(None);
                                set_error.set(None);
                                set_file_name.set(String::new());
                                set_header.set(None);
                                set_file.set(None);
                            })
                        >
                            "Tải thêm"
                        </Button>
                    </div>
                }
                .into_any(),
            }}
        </div>
    }
}
