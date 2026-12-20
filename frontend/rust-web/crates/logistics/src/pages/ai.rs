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

//! AI của điều phối: mô hình (`/ai-models`) và phản hồi con người
//! (`/ai-insights`).
//!
//! Backend (`tenant_crm.rs`):
//! - `GET /logistics/ai/models` (`trips:read` hoặc `inventory:read`) — danh
//!   sách mô hình, lọc `type` tuỳ chọn.
//! - `GET /ai/models/{id}` (`trips:read`) — chi tiết mô hình (chỉ route ở
//!   tiền tố `/ai`, không có `/logistics/ai/models/{id}`).
//! - `POST /logistics/ai/models` (`trips:dispatch` hoặc `inventory:adjust`, app
//!   `tms`/`wms`) — tạo mới; `isCurrent=true` tự bỏ hiện hành của model cùng
//!   loại.
//! - `PATCH /logistics/ai/models/{id}` (cùng quyền) — cập nhật từng phần bằng
//!   COALESCE; chuỗi rỗng bị bỏ qua, `accuracy` phải trong 0..1.
//! - `GET /logistics/ai/feedbacks` (`inventory:read`) — danh sách phản hồi.
//! - `POST /logistics/ai/feedback` (`inventory:adjust`, app `tms`/`wms`) —
//!   ghi một phản hồi, trả `{ ok, localId }`.
//! - `PATCH /logistics/ai/feedback/{id}/used` (`inventory:adjust`, app
//!   `tms`/`wms`) — đánh dấu phản hồi đã dùng để huấn luyện.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use std::sync::Arc;

use shared::api::{self, ApiError};
use shared::auth::{self, Portal};
use shared::format::{format_datetime, format_number};
use ui::{
    Button, ButtonSize, ButtonVariant, Checkbox, Column, DataTable, DefinitionList, Drawer,
    EmptyState, ErrorState, Input, LoadingRows, PageBar, Panel, PartialBanner, Select, StatusChip,
    StatusTone, Textarea,
};

use crate::pages::util::{number_input, or_dash, rows_of, text_of, with_selected_option};

/// Loại mô hình thường dùng của điều phối. BE không giới hạn enum nên người
/// dùng vẫn nhập được loại khác ở ô "Loại khác".
const MODEL_TYPES: &[(&str, &str)] = &[
    ("DEMAND", "Dự báo nhu cầu"),
    ("ROUTING", "Tối ưu tuyến"),
    ("DELIVERY_TIME", "Thời gian giao dự kiến"),
    ("CHURN", "Nguy cơ rời bỏ"),
    ("ANOMALY", "Bất thường"),
    ("OTHER", "Loại khác"),
];

/// Loại đối tượng của phản hồi AI (BE không giới hạn danh mục, chỉ bắt buộc
/// khác rỗng).
const RESOURCE_TYPES: &[(&str, &str)] = &[
    ("ORDER", "Đơn hàng"),
    ("TRIP", "Chuyến"),
    ("DELIVERY", "Giao hàng"),
    ("PRODUCT", "Sản phẩm"),
    ("OTHER", "Loại khác"),
];

const DEFAULT_MODEL_ID: &str = "demand-v1";

fn can_dispatch() -> bool {
    auth::current(Portal::Logistics).is_some_and(|s| s.allows("trips:dispatch"))
}

/// Quyền thật của các handler ghi phản hồi AI: `inventory:adjust`
/// (`tenant_crm.rs::create_ai_feedback`/`mark_feedback_used`). Vai điều phối
/// thường không có quyền này nên nút ghi phải ẩn thay vì bấm rồi ăn 403.
fn can_adjust_feedback() -> bool {
    auth::current(Portal::Logistics).is_some_and(|s| s.allows("inventory:adjust"))
}

fn type_label(kind: &str) -> String {
    match kind {
        "DEMAND" => "Dự báo nhu cầu".to_string(),
        "ROUTING" => "Tối ưu tuyến".to_string(),
        "DELIVERY_TIME" => "Thời gian giao dự kiến".to_string(),
        "CHURN" => "Nguy cơ rời bỏ".to_string(),
        "ANOMALY" => "Bất thường".to_string(),
        "" => "—".to_string(),
        other => other.to_string(),
    }
}

fn resource_label(kind: &str) -> String {
    match kind {
        "ORDER" => "Đơn hàng".to_string(),
        "TRIP" => "Chuyến".to_string(),
        "DELIVERY" => "Giao hàng".to_string(),
        "PRODUCT" => "Sản phẩm".to_string(),
        "" => "—".to_string(),
        other => other.to_string(),
    }
}

fn model_tone(is_current: bool) -> StatusTone {
    if is_current {
        StatusTone::Success
    } else {
        StatusTone::Neutral
    }
}

/// Phân tích `accuracy`/`confidence` trong khoảng 0..1; lỗi kèm thông điệp
/// tiếng Việt để hiển thị ngay dưới ô nhập.
fn parse_ratio(raw: &str, label: &str, required: bool) -> Result<Option<f64>, String> {
    let trimmed = raw.trim().replace(',', ".");
    if trimmed.is_empty() {
        return if required {
            Err(format!("{label} là bắt buộc."))
        } else {
            Ok(None)
        };
    }
    let value = trimmed
        .parse::<f64>()
        .map_err(|_| format!("{label} phải là số từ 0 đến 1."))?;
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        return Err(format!("{label} phải nằm trong khoảng 0 đến 1."));
    }
    Ok(Some(value))
}

/// Chuỗi của field, rỗng nếu thiếu.
fn error_text(err: ApiError) -> String {
    err.message()
}

/// `GET /ai/models/{id}` — chi tiết một mô hình (route `/ai`, không phải
/// `/logistics/ai/models/{id}`).
#[component]
fn AiModelDetailDrawer(
    model_id: String,
    open: Signal<bool>,
    on_close: Callback<()>,
    on_changed: Callback<String>,
) -> impl IntoView {
    let (detail, set_detail) = signal(None::<Value>);
    let (loading, set_loading) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (local_reload, set_local_reload) = signal(0_u32);
    let (edit_open, set_edit_open) = signal(false);

    Effect::new(move |_| {
        let _ = local_reload.get();
        if !open.get() {
            return;
        }
        let id = model_id.clone();
        if id.is_empty() {
            set_error.set(Some("Thiếu mã mô hình.".to_string()));
            set_loading.set(false);
            return;
        }
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Logistics, &format!("/ai/models/{id}")).await {
                Ok(value) if open.get_untracked() => {
                    set_detail.set(Some(value));
                    set_loading.set(false);
                }
                Ok(_) => set_loading.set(false),
                Err(err) if open.get_untracked() => {
                    set_error.set(Some(error_text(err)));
                    set_detail.set(None);
                    set_loading.set(false);
                }
                Err(_) => set_loading.set(false),
            }
        });
    });

    Effect::new(move |_| {
        if !open.get() {
            set_detail.set(None);
            set_error.set(None);
            set_edit_open.set(false);
        }
    });

    let retry = Callback::new(move |_: ()| set_local_reload.update(|value| *value += 1));
    let may_edit = can_dispatch();

    view! {
        <Drawer
            open=open
            title="Chi tiết mô hình AI"
            on_close=Callback::new(move |_: ()| {
                set_edit_open.set(false);
                on_close.run(());
            })
        >
            {move || {
                if loading.get() && detail.get().is_none() {
                    return view! { <LoadingRows columns=2 rows=6 /> }.into_any();
                }
                if let Some(message) = error.get() {
                    return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                }
                let Some(value) = detail.get() else {
                    return view! {
                        <EmptyState
                            title="Chưa có dữ liệu mô hình"
                            description="Chọn một mô hình trong danh sách rồi mở chi tiết."
                        />
                    }
                    .into_any();
                };
                let is_current = value
                    .get("isCurrent")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let accuracy = value
                    .get("accuracy")
                    .and_then(Value::as_f64)
                    .map(format_number)
                    .unwrap_or_else(|| "—".to_string());
                let trained_at = text_of(&value, "trainedAt");
                let created_at = text_of(&value, "createdAt");
                let updated_at = text_of(&value, "updatedAt");
                let fields = vec![
                    ("Mô hình".to_string(), or_dash(text_of(&value, "name"))),
                    ("Phiên bản".to_string(), or_dash(text_of(&value, "version"))),
                    (
                        "Loại".to_string(),
                        type_label(&text_of(&value, "type")),
                    ),
                    ("Đường dẫn".to_string(), or_dash(text_of(&value, "modelPath"))),
                    ("Độ chính xác".to_string(), accuracy),
                    (
                        "Hiện hành".to_string(),
                        if is_current { "Có" } else { "Không" }.to_string(),
                    ),
                    (
                        "Huấn luyện".to_string(),
                        if trained_at.is_empty() {
                            "—".to_string()
                        } else {
                            format_datetime(&trained_at)
                        },
                    ),
                    (
                        "Metadata".to_string(),
                        or_dash(text_of(&value, "metadata")),
                    ),
                    (
                        "Tạo lúc".to_string(),
                        if created_at.is_empty() {
                            "—".to_string()
                        } else {
                            format_datetime(&created_at)
                        },
                    ),
                    (
                        "Cập nhật".to_string(),
                        if updated_at.is_empty() {
                            "—".to_string()
                        } else {
                            format_datetime(&updated_at)
                        },
                    ),
                ];
                view! {
                    <div class="space-y-4">
                        <div class="flex items-center justify-between gap-2">
                            <span class="text-[11px] font-semibold uppercase tracking-[0.14em] text-ink-faint">
                                "Thông tin mô hình"
                            </span>
                            <StatusChip tone=model_tone(is_current)>
                                {if is_current { "Hiện hành" } else { "Lưu trữ" }}
                            </StatusChip>
                        </div>
                        <DefinitionList items=fields />
                        {may_edit.then(|| view! {
                            <div class="flex flex-wrap items-center justify-end gap-2">
                                <Button
                                    size=ButtonSize::Sm
                                    variant=ButtonVariant::Secondary
                                    on_click=Callback::new(move |_: ()| set_edit_open.set(true))
                                >
                                    "Sửa"
                                </Button>
                            </div>
                        })}
                    </div>
                }
                .into_any()
            }}

            {move || {
                if !edit_open.get() {
                    return ().into_any();
                }
                let current = detail.get().unwrap_or(Value::Null);
                view! {
                    <AiModelFormDrawer
                        model=Signal::derive(move || current.clone())
                        open=Signal::derive(move || edit_open.get())
                        on_close=Callback::new(move |_: ()| set_edit_open.set(false))
                        on_saved=Callback::new(move |message: String| {
                            set_edit_open.set(false);
                            set_local_reload.update(|value| *value += 1);
                            on_changed.run(message);
                        })
                    />
                }
                .into_any()
            }}
        </Drawer>
    }
}

/// Drawer tạo/sửa mô hình: `POST /logistics/ai/models` hoặc
/// `PATCH /logistics/ai/models/{id}`. `model` rỗng(`id` trống) là tạo mới.
#[component]
fn AiModelFormDrawer(
    model: Signal<Value>,
    open: Signal<bool>,
    on_close: Callback<()>,
    on_saved: Callback<String>,
) -> impl IntoView {
    let (name, set_name) = signal(String::new());
    let (version, set_version) = signal(String::new());
    let (type_select, set_type_select) = signal("DEMAND".to_string());
    let (type_other, set_type_other) = signal(String::new());
    let (model_path, set_model_path) = signal(String::new());
    let (accuracy, set_accuracy) = signal(String::new());
    let (metadata, set_metadata) = signal(String::new());
    let (is_current, set_is_current) = signal(false);
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    // Mỗi lần mở Drawer: nạp giá trị từ bản ghi (nếu sửa) hoặc xoá trắng (tạo).
    Effect::new(move |_| {
        if !open.get() {
            return;
        }
        let current = model.get_untracked();
        let id = text_of(&current, "id");
        let editing = !id.is_empty();
        set_name.set(text_of(&current, "name"));
        set_version.set(text_of(&current, "version"));
        let kind = text_of(&current, "type");
        if editing {
            if MODEL_TYPES
                .iter()
                .any(|(value, _)| *value == kind && *value != "OTHER")
            {
                set_type_select.set(if kind.is_empty() {
                    "DEMAND".to_string()
                } else {
                    kind
                });
                set_type_other.set(String::new());
            } else {
                set_type_select.set("OTHER".to_string());
                set_type_other.set(kind);
            }
            set_accuracy.set(
                if current.get("accuracy").and_then(Value::as_f64).is_some() {
                    number_input(&current, "accuracy")
                } else {
                    String::new()
                },
            );
        } else {
            set_type_select.set("DEMAND".to_string());
            set_type_other.set(String::new());
            set_accuracy.set(String::new());
        }
        set_model_path.set(text_of(&current, "modelPath"));
        set_metadata.set(text_of(&current, "metadata"));
        set_is_current.set(
            current
                .get("isCurrent")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        );
        set_form_error.set(None);
        set_saving.set(false);
    });

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let current = model.get_untracked();
        let id = text_of(&current, "id");
        let editing = !id.is_empty();

        let kind = if type_select.get_untracked() == "OTHER" {
            type_other.get_untracked().trim().to_string()
        } else {
            type_select.get_untracked()
        };
        if kind.is_empty() {
            set_form_error.set(Some("Nhập loại mô hình.".to_string()));
            return;
        }
        let path_value = model_path.get_untracked().trim().to_string();
        let accuracy_value = match parse_ratio(&accuracy.get_untracked(), "Độ chính xác", false)
        {
            Ok(value) => value,
            Err(message) => {
                set_form_error.set(Some(message));
                return;
            }
        };

        if !editing {
            let name_value = name.get_untracked().trim().to_string();
            let version_value = version.get_untracked().trim().to_string();
            if name_value.is_empty()
                || version_value.is_empty()
                || kind.is_empty()
                || path_value.is_empty()
            {
                set_form_error.set(Some(
                    "Tên, phiên bản, loại và đường dẫn là bắt buộc.".to_string(),
                ));
                return;
            }
            let mut body = json!({
                "name": name_value,
                "version": version_value,
                "type": kind,
                "modelPath": path_value,
                "isCurrent": is_current.get_untracked(),
            });
            if let Some(number_value) = accuracy_value {
                body["accuracy"] = json!(number_value);
            }
            let metadata_value = metadata.get_untracked().trim().to_string();
            if !metadata_value.is_empty() {
                body["metadata"] = Value::String(metadata_value);
            }
            set_saving.set(true);
            set_form_error.set(None);
            spawn_local(async move {
                match api::post(Portal::Logistics, "/logistics/ai/models", &body).await {
                    Ok(_) => {
                        set_saving.set(false);
                        on_saved.run("Đã tạo mô hình AI.".to_string());
                    }
                    Err(err) => {
                        set_saving.set(false);
                        set_form_error.set(Some(error_text(err)));
                    }
                }
            });
            return;
        }

        // Sửa: BE dùng COALESCE nên chuỗi rỗng bị bỏ qua; chỉ gửi trường đã đổi.
        let mut body = serde_json::Map::new();
        let name_value = name.get_untracked().trim().to_string();
        if !name_value.is_empty() && name_value != text_of(&current, "name") {
            body.insert("name".to_string(), Value::String(name_value));
        }
        let version_value = version.get_untracked().trim().to_string();
        if !version_value.is_empty() && version_value != text_of(&current, "version") {
            body.insert("version".to_string(), Value::String(version_value));
        }
        let current_type = text_of(&current, "type");
        if !kind.is_empty() && kind != current_type {
            // BE không đổi `type` qua PATCH; nếu người dùng sửa sang loại khác
            // phải báo rõ thay vì gửi và bị bỏ im lặng.
            set_form_error.set(Some(
                "Không đổi được loại mô hình sau khi tạo. Tạo mô hình mới nếu cần loại khác."
                    .to_string(),
            ));
            return;
        }
        if !path_value.is_empty() && path_value != text_of(&current, "modelPath") {
            body.insert("modelPath".to_string(), Value::String(path_value));
        }
        let accuracy_raw = accuracy.get_untracked().trim().to_string();
        if !accuracy_raw.is_empty() {
            let current_accuracy = current.get("accuracy").and_then(Value::as_f64);
            if current_accuracy != accuracy_value {
                if let Some(number_value) = accuracy_value {
                    body.insert("accuracy".to_string(), json!(number_value));
                }
            }
        }
        let metadata_value = metadata.get_untracked().trim().to_string();
        if metadata_value != text_of(&current, "metadata") && !metadata_value.is_empty() {
            body.insert("metadata".to_string(), Value::String(metadata_value));
        }
        let current_flag = current
            .get("isCurrent")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let flag = is_current.get_untracked();
        if flag != current_flag {
            body.insert("isCurrent".to_string(), Value::Bool(flag));
        }
        if body.is_empty() {
            set_form_error.set(Some("Chưa có thay đổi nào để lưu.".to_string()));
            return;
        }
        set_saving.set(true);
        set_form_error.set(None);
        let body = Value::Object(body);
        spawn_local(async move {
            match api::patch(
                Portal::Logistics,
                &format!("/logistics/ai/models/{id}"),
                &body,
            )
            .await
            {
                Ok(_) => {
                    set_saving.set(false);
                    on_saved.run("Đã cập nhật mô hình AI.".to_string());
                }
                Err(err) => {
                    set_saving.set(false);
                    set_form_error.set(Some(error_text(err)));
                }
            }
        });
    });

    let is_edit = move || !text_of(&model.get(), "id").is_empty();
    let drawer_title = if !text_of(&model.get_untracked(), "id").is_empty() {
        "Sửa mô hình AI".to_string()
    } else {
        "Thêm mô hình AI".to_string()
    };
    let type_options = MODEL_TYPES
        .iter()
        .map(|(value, label)| ((*value).to_string(), (*label).to_string()))
        .collect::<Vec<_>>();

    view! {
        <Drawer open=open title=drawer_title on_close=on_close>
            <form class="flex flex-col gap-3" on:submit=move |event| {
                event.prevent_default();
                submit.run(());
            }>
                <Input
                    id="ai-model-name"
                    label="Tên mô hình"
                    value=name.get()
                    placeholder="Dự báo nhu cầu"
                    disabled=saving.get()
                    on_input=Callback::new(move |value| set_name.set(value))
                />
                <div class="grid gap-3 sm:grid-cols-2">
                    <Input
                        id="ai-model-version"
                        label="Phiên bản"
                        value=version.get()
                        placeholder="demand-v2"
                        disabled=saving.get()
                        on_input=Callback::new(move |value| set_version.set(value))
                    />
                    <Input
                        id="ai-model-accuracy"
                        label="Độ chính xác (0–1)"
                        value=accuracy.get()
                        placeholder="0.85"
                        disabled=saving.get()
                        on_input=Callback::new(move |value| set_accuracy.set(value))
                    />
                </div>
                <Select
                    id="ai-model-type"
                    label="Loại mô hình"
                    value=type_select.get()
                    options=type_options
                    disabled=saving.get() || is_edit()
                    on_change=Callback::new(move |value| {
                        set_type_select.set(value);
                        set_form_error.set(None);
                    })
                />
                {move || (type_select.get() == "OTHER" && !is_edit()).then(|| view! {
                    <Input
                        id="ai-model-type-other"
                        label="Loại mô hình khác"
                        value=type_other.get()
                        placeholder="VD: STOCK_FORECAST"
                        disabled=saving.get()
                        on_input=Callback::new(move |value| set_type_other.set(value))
                    />
                })}
                <Input
                    id="ai-model-path"
                    label="Đường dẫn mô hình"
                    value=model_path.get()
                    placeholder="models/demand-v2.bin"
                    disabled=saving.get()
                    on_input=Callback::new(move |value| set_model_path.set(value))
                />
                <Textarea
                    id="ai-model-metadata"
                    label="Metadata (tuỳ chọn)"
                    value=metadata.get()
                    disabled=saving.get()
                    on_input=Callback::new(move |value| set_metadata.set(value))
                />
                <Checkbox
                    id="ai-model-current"
                    label="Đặt làm mô hình hiện hành của loại này"
                    checked=is_current.get()
                    on_change=Callback::new(move |checked| set_is_current.set(checked))
                />
                <p class="text-[11px] text-ink-faint">
                    "Độ chính xác nằm trong khoảng 0 đến 1. Bật hiện hành sẽ bỏ hiện hành của mô hình cùng loại."
                </p>
                {move || form_error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}
                <div class="mt-2 flex items-center justify-end gap-2">
                    <Button variant=ButtonVariant::Secondary on_click=on_close>
                        "Huỷ"
                    </Button>
                    <Button variant=ButtonVariant::Primary button_type="submit" disabled=saving.get()>
                        {move || if saving.get() {
                            "Đang lưu…"
                        } else if is_edit() {
                            "Lưu"
                        } else {
                            "Thêm mô hình"
                        }}
                    </Button>
                </div>
            </form>
        </Drawer>
    }
}

// ---------------------------------------------------------------------------
// Trang /ai-models
// ---------------------------------------------------------------------------

#[component]
pub fn AiModelsPage() -> impl IntoView {
    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (action_error, set_action_error) = signal(None::<String>);
    let (busy, set_busy) = signal(String::new());
    let (form_open, set_form_open) = signal(false);
    let (form_model, set_form_model) = signal(Value::Null);
    let (detail_id, set_detail_id) = signal(String::new());
    let (detail_open, set_detail_open) = signal(false);

    let may_dispatch = can_dispatch();

    Effect::new(move |_| {
        let _ = reload.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Logistics, "/logistics/ai/models").await {
                Ok(value) => {
                    set_rows.set(rows_of(&value));
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(error_text(err)));
                    set_loading.set(false);
                }
            }
        });
    });

    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));

    let make_current = Callback::new(move |id: String| {
        if id.is_empty() || busy.get_untracked() == id {
            return;
        }
        set_busy.set(id.clone());
        set_notice.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            match api::patch(
                Portal::Logistics,
                &format!("/logistics/ai/models/{id}"),
                &json!({ "isCurrent": true }),
            )
            .await
            {
                Ok(_) => {
                    set_notice.set(Some("Đã đặt mô hình làm hiện hành.".to_string()));
                    set_reload.update(|value| *value += 1);
                }
                Err(err) => set_action_error.set(Some(error_text(err))),
            }
            set_busy.set(String::new());
        });
    });

    let build_rows = move || {
        rows.get()
            .into_iter()
            .map(|row| {
                let id = text_of(&row, "id");
                let name = text_of(&row, "name");
                let version = text_of(&row, "version");
                let kind = text_of(&row, "type");
                let accuracy = match row.get("accuracy").and_then(Value::as_f64) {
                    Some(value) => format_number(value),
                    None => "—".to_string(),
                };
                let is_current = row
                    .get("isCurrent")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let trained = text_of(&row, "trainedAt");
                let trained = if trained.is_empty() {
                    "—".to_string()
                } else {
                    format_datetime(&trained)
                };

                let detail_cb = {
                    let id_value = id.clone();
                    Callback::new(move |_: ()| {
                        set_notice.set(None);
                        set_action_error.set(None);
                        set_detail_id.set(id_value.clone());
                        set_detail_open.set(true);
                    })
                };
                let edit_cb = {
                    let row_value = row.clone();
                    Callback::new(move |_: ()| {
                        set_notice.set(None);
                        set_action_error.set(None);
                        set_form_model.set(row_value.clone());
                        set_form_open.set(true);
                    })
                };
                let current_cb = {
                    let id_value = id.clone();
                    Callback::new(move |_: ()| make_current.run(id_value.clone()))
                };
                let busy_here = busy.get() == id;

                let name_cell = name.clone();
                let version_cell = version.clone();
                let kind_cell = kind.clone();
                let current_flag = is_current;
                let mut cells: Vec<ChildrenFn> = vec![
                    Arc::new(move || {
                        view! {
                            <button
                                type="button"
                                class="text-left text-[13px] font-medium text-ink underline decoration-line-strong underline-offset-2 hover:text-accent"
                                on:click=move |_| detail_cb.run(())
                            >
                                {name_cell.clone()}
                            </button>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="block font-mono text-[12px] text-ink-soft">{version_cell.clone()}</span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="block text-[12px] text-ink-soft">{type_label(&kind_cell)}</span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="block tabular-nums text-[12px] text-ink-soft">{accuracy.clone()}</span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <StatusChip tone=model_tone(current_flag)>
                                {if current_flag { "Hiện hành" } else { "Lưu trữ" }}
                            </StatusChip>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="block tabular-nums text-[12px] text-ink-soft">{trained.clone()}</span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                ];

                if may_dispatch {
                    cells.push(Arc::new(move || {
                        view! {
                            <span class="flex items-center justify-end gap-1.5 whitespace-nowrap">
                                {(!current_flag).then(|| view! {
                                    <Button
                                        size=ButtonSize::Sm
                                        variant=ButtonVariant::Primary
                                        disabled=busy_here
                                        on_click=current_cb
                                    >
                                        "Đặt hiện hành"
                                    </Button>
                                })}
                                <Button
                                    size=ButtonSize::Sm
                                    variant=ButtonVariant::Secondary
                                    on_click=edit_cb
                                >
                                    "Sửa"
                                </Button>
                            </span>
                        }
                        .into_any()
                    }) as ChildrenFn);
                }
                cells
            })
            .collect()
    };

    view! {
        <section class="py-2">
            <PageBar
                eyebrow="01 · VẬN TẢI · AI"
                title="Mô hình AI"
                description="Mô hình, phiên bản và mô hình đang dùng cho điều phối."
                actions=view! {
                    {may_dispatch.then(|| view! {
                        <Button
                            variant=ButtonVariant::Primary
                            on_click=Callback::new(move |_: ()| {
                                set_notice.set(None);
                                set_action_error.set(None);
                                set_form_model.set(Value::Null);
                                set_form_open.set(true);
                            })
                        >
                            "Thêm mô hình"
                        </Button>
                    })}
                }.into_any()
            />

            <div class="mt-4 space-y-4">
                {move || notice.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Success>
                        <span class="flex-1">{message}</span>
                        <button
                            type="button"
                            class="ml-auto text-ink-faint hover:text-ink"
                            aria-label="Đóng thông báo"
                            on:click=move |_| set_notice.set(None)
                        >"×"</button>
                    </PartialBanner>
                })}
                {move || action_error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>
                        <span class="flex-1">{message}</span>
                        <button
                            type="button"
                            class="ml-auto text-ink-faint hover:text-ink"
                            aria-label="Đóng lỗi"
                            on:click=move |_| set_action_error.set(None)
                        >"×"</button>
                    </PartialBanner>
                })}

                <Panel index="01" label="MÔ HÌNH" title="Danh sách mô hình AI">
                    {move || {
                        if loading.get() {
                            return view! { <LoadingRows columns=6 rows=4 /> }.into_any();
                        }
                        if let Some(message) = error.get() {
                            return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                        }
                        if rows.get().is_empty() {
                            return view! {
                                <EmptyState
                                    title="Chưa có mô hình AI"
                                    description="Mô hình thêm mới hoặc đồng bộ từ quá trình huấn luyện sẽ hiện ở đây."
                                />
                            }
                            .into_any();
                        }
                        let mut columns = vec![
                            Column::identity("Tên"),
                            Column::from_sm("Phiên bản"),
                            Column::from_sm("Loại"),
                            Column::num("Độ chính xác"),
                            Column::always("Hiện hành"),
                            Column::from_xl("Huấn luyện"),
                        ];
                        if may_dispatch {
                            columns.push(Column::right("Thao tác"));
                        }
                        view! { <DataTable columns=columns rows=build_rows() /> }.into_any()
                    }}
                </Panel>
            </div>

            <AiModelFormDrawer
                model=Signal::derive(move || form_model.get())
                open=Signal::derive(move || form_open.get())
                on_close=Callback::new(move |_: ()| set_form_open.set(false))
                on_saved=Callback::new(move |message: String| {
                    set_form_open.set(false);
                    set_notice.set(Some(message));
                    set_reload.update(|value| *value += 1);
                })
            />

            <AiModelDetailDrawer
                model_id=detail_id.get()
                open=Signal::derive(move || detail_open.get())
                on_close=Callback::new(move |_: ()| set_detail_open.set(false))
                on_changed=Callback::new(move |message: String| {
                    set_notice.set(Some(message));
                    set_reload.update(|value| *value += 1);
                })
            />
        </section>
    }
}

// ---------------------------------------------------------------------------
// Phản hồi AI (`/ai-insights`)
// ---------------------------------------------------------------------------

/// Drawer ghi phản hồi: `POST /logistics/ai/feedback`. Chỉ mở được khi phiên
/// có `inventory:adjust` (đúng quyền handler); `model_options` gồm id mô hình
/// để chọn, luôn có `demand-v1` làm mặc định.
#[component]
fn FeedbackFormDrawer(
    open: Signal<bool>,
    model_ids: Signal<Vec<String>>,
    on_close: Callback<()>,
    on_saved: Callback<String>,
) -> impl IntoView {
    let (model_id, set_model_id) = signal(DEFAULT_MODEL_ID.to_string());
    let (resource_select, set_resource_select) = signal("ORDER".to_string());
    let (resource_other, set_resource_other) = signal(String::new());
    let (resource_id, set_resource_id) = signal(String::new());
    let (ai_prediction, set_ai_prediction) = signal(String::new());
    let (human_corrected, set_human_corrected) = signal(String::new());
    let (confidence, set_confidence) = signal(String::new());
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    Effect::new(move |_| {
        if !open.get() {
            return;
        }
        set_model_id.set(DEFAULT_MODEL_ID.to_string());
        set_resource_select.set("ORDER".to_string());
        set_resource_other.set(String::new());
        set_resource_id.set(String::new());
        set_ai_prediction.set(String::new());
        set_human_corrected.set(String::new());
        set_confidence.set(String::new());
        set_form_error.set(None);
        set_saving.set(false);
    });

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let resource_type = if resource_select.get_untracked() == "OTHER" {
            resource_other.get_untracked().trim().to_string()
        } else {
            resource_select.get_untracked()
        };
        if resource_type.is_empty() {
            set_form_error.set(Some("Nhập loại đối tượng.".to_string()));
            return;
        }
        let resource_value = resource_id.get_untracked().trim().to_string();
        if resource_value.is_empty() {
            set_form_error.set(Some("Mã đối tượng là bắt buộc.".to_string()));
            return;
        }
        let prediction_value = ai_prediction.get_untracked().trim().to_string();
        if prediction_value.is_empty() {
            set_form_error.set(Some("Dự đoán AI là bắt buộc.".to_string()));
            return;
        }
        let corrected_value = human_corrected.get_untracked().trim().to_string();
        if corrected_value.is_empty() {
            set_form_error.set(Some("Giá trị người sửa là bắt buộc.".to_string()));
            return;
        }
        let confidence_value = match parse_ratio(&confidence.get_untracked(), "Độ tin cậy", false)
        {
            Ok(value) => value,
            Err(message) => {
                set_form_error.set(Some(message));
                return;
            }
        };
        let model_value = model_id.get_untracked().trim().to_string();
        let mut body = json!({
            "resourceType": resource_type,
            "resourceId": resource_value,
            "aiPrediction": prediction_value,
            "humanCorrected": corrected_value,
        });
        if !model_value.is_empty() {
            body["modelId"] = Value::String(model_value);
        }
        if let Some(number_value) = confidence_value {
            body["confidence"] = json!(number_value);
        }
        set_saving.set(true);
        set_form_error.set(None);
        spawn_local(async move {
            match api::post(Portal::Logistics, "/logistics/ai/feedback", &body).await {
                Ok(_) => {
                    set_saving.set(false);
                    on_saved.run("Đã ghi phản hồi AI.".to_string());
                }
                Err(err) => {
                    set_saving.set(false);
                    set_form_error.set(Some(error_text(err)));
                }
            }
        });
    });

    let model_choices = move || {
        let mut choices = vec![(DEFAULT_MODEL_ID.to_string(), DEFAULT_MODEL_ID.to_string())];
        for id in model_ids.get() {
            if !id.is_empty() && !choices.iter().any(|(value, _)| value == &id) {
                choices.push((id.clone(), id));
            }
        }
        with_selected_option(
            choices
                .iter()
                .map(|(v, l)| (v.clone(), l.clone()))
                .collect(),
            &model_id.get(),
        )
    };

    let resource_options = RESOURCE_TYPES
        .iter()
        .map(|(value, label)| ((*value).to_string(), (*label).to_string()))
        .collect::<Vec<_>>();

    view! {
        <Drawer open=open title="Ghi phản hồi AI" on_close=on_close>
            <form class="flex flex-col gap-3" on:submit=move |event| {
                event.prevent_default();
                submit.run(());
            }>
                <Select
                    id="ai-feedback-model"
                    label="Mô hình"
                    value=model_id.get()
                    options=model_choices()
                    disabled=saving.get()
                    on_change=Callback::new(move |value| set_model_id.set(value))
                />
                <Select
                    id="ai-feedback-resource-type"
                    label="Loại đối tượng"
                    value=resource_select.get()
                    options=resource_options
                    disabled=saving.get()
                    on_change=Callback::new(move |value| {
                        set_resource_select.set(value);
                        set_form_error.set(None);
                    })
                />
                {move || (resource_select.get() == "OTHER").then(|| view! {
                    <Input
                        id="ai-feedback-resource-type-other"
                        label="Loại đối tượng khác"
                        value=resource_other.get()
                        placeholder="VD: VEHICLE"
                        disabled=saving.get()
                        on_input=Callback::new(move |value| set_resource_other.set(value))
                    />
                })}
                <Input
                    id="ai-feedback-resource-id"
                    label="Mã đối tượng"
                    value=resource_id.get()
                    placeholder="ID đơn, chuyến hoặc giao hàng"
                    disabled=saving.get()
                    on_input=Callback::new(move |value| set_resource_id.set(value))
                />
                <Input
                    id="ai-feedback-prediction"
                    label="AI dự đoán"
                    value=ai_prediction.get()
                    placeholder="VD: 120"
                    disabled=saving.get()
                    on_input=Callback::new(move |value| set_ai_prediction.set(value))
                />
                <Input
                    id="ai-feedback-corrected"
                    label="Người sửa"
                    value=human_corrected.get()
                    placeholder="VD: 150"
                    disabled=saving.get()
                    on_input=Callback::new(move |value| set_human_corrected.set(value))
                />
                <Input
                    id="ai-feedback-confidence"
                    label="Độ tin cậy (0–1, tuỳ chọn)"
                    value=confidence.get()
                    placeholder="1.0"
                    disabled=saving.get()
                    on_input=Callback::new(move |value| set_confidence.set(value))
                />
                <p class="text-[11px] text-ink-faint">
                    "Bỏ trống mô hình sẽ dùng demand-v1. Độ tin cậy nằm trong khoảng 0 đến 1."
                </p>
                {move || form_error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}
                <div class="mt-2 flex items-center justify-end gap-2">
                    <Button variant=ButtonVariant::Secondary on_click=on_close>
                        "Huỷ"
                    </Button>
                    <Button variant=ButtonVariant::Primary button_type="submit" disabled=saving.get()>
                        {move || if saving.get() { "Đang gửi…" } else { "Ghi phản hồi" }}
                    </Button>
                </div>
            </form>
        </Drawer>
    }
}

// ---------------------------------------------------------------------------
// Trang /ai-insights
// ---------------------------------------------------------------------------

#[component]
pub fn AiInsightsPage() -> impl IntoView {
    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (model_ids, set_model_ids) = signal(Vec::<String>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (action_error, set_action_error) = signal(None::<String>);
    let (busy, set_busy) = signal(String::new());
    let (filter, set_filter) = signal(String::new());
    let (form_open, set_form_open) = signal(false);

    let may_adjust = can_adjust_feedback();

    Effect::new(move |_| {
        let _ = reload.get();
        let used = filter.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            let mut path = String::from("/logistics/ai/feedbacks");
            if !used.is_empty() {
                path.push_str(&format!("?isUsed={used}"));
            }
            match api::get(Portal::Logistics, &path).await {
                Ok(value) => {
                    let mut list = rows_of(&value);
                    // Lọc lại phía client theo `isUsedForTrain` để bộ lọc
                    // "Chưa dùng"/"Đã dùng" vẫn đúng khi dữ liệu trả về đủ.
                    if !used.is_empty() {
                        let want = used == "true";
                        let all_have_flag =
                            list.iter().all(|row| row.get("isUsedForTrain").is_some());
                        if all_have_flag {
                            list.retain(|row| {
                                row.get("isUsedForTrain").and_then(Value::as_bool) == Some(want)
                            });
                        }
                    }
                    set_rows.set(list);
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(error_text(err)));
                    set_loading.set(false);
                }
            }
        });
    });

    // Danh sách mã mô hình để chọn khi ghi phản hồi; lỗi ở đây không chặn trang.
    Effect::new(move |_| {
        if !may_adjust {
            return;
        }
        spawn_local(async move {
            if let Ok(value) = api::get(Portal::Logistics, "/logistics/ai/models").await {
                let ids: Vec<String> = rows_of(&value)
                    .into_iter()
                    .map(|row| text_of(&row, "id"))
                    .filter(|id| !id.is_empty())
                    .collect();
                set_model_ids.set(ids);
            }
        });
    });

    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));

    let mark_used = Callback::new(move |id: String| {
        if id.is_empty() || busy.get_untracked() == id {
            return;
        }
        set_busy.set(id.clone());
        set_notice.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            match api::patch(
                Portal::Logistics,
                &format!("/logistics/ai/feedback/{id}/used"),
                &json!({}),
            )
            .await
            {
                Ok(_) => {
                    set_notice.set(Some("Đã đánh dấu phản hồi dùng để huấn luyện.".to_string()));
                    set_reload.update(|value| *value += 1);
                }
                Err(err) => set_action_error.set(Some(error_text(err))),
            }
            set_busy.set(String::new());
        });
    });

    let filter_options: Vec<(String, String)> = vec![
        ("".to_string(), "Tất cả".to_string()),
        ("false".to_string(), "Chưa dùng".to_string()),
        ("true".to_string(), "Đã dùng".to_string()),
    ];

    view! {
        <section class="py-2">
            <PageBar
                eyebrow="01 · VẬN TẢI · AI"
                title="Phản hồi AI"
                description="Phản hồi của con người với dự đoán AI, dùng để cải thiện mô hình."
                actions=view! {
                    {may_adjust.then(|| view! {
                        <Button
                            variant=ButtonVariant::Primary
                            on_click=Callback::new(move |_: ()| {
                                set_notice.set(None);
                                set_action_error.set(None);
                                set_form_open.set(true);
                            })
                        >
                            "Ghi phản hồi"
                        </Button>
                    })}
                }.into_any()
            />

            <div class="mt-4 space-y-4">
                {move || notice.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Success>
                        <span class="flex-1">{message}</span>
                        <button
                            type="button"
                            class="ml-auto text-ink-faint hover:text-ink"
                            aria-label="Đóng thông báo"
                            on:click=move |_| set_notice.set(None)
                        >"×"</button>
                    </PartialBanner>
                })}
                {move || action_error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>
                        <span class="flex-1">{message}</span>
                        <button
                            type="button"
                            class="ml-auto text-ink-faint hover:text-ink"
                            aria-label="Đóng lỗi"
                            on:click=move |_| set_action_error.set(None)
                        >"×"</button>
                    </PartialBanner>
                })}

                <Panel index="01" label="PHẢN HỒI" title="Phản hồi với dự đoán AI">
                    <div class="mb-3 flex flex-wrap items-end justify-between gap-3">
                        <div class="flex flex-wrap gap-1.5" role="group" aria-label="Lọc phản hồi">
                            {filter_options.iter().map(|(value, label)| {
                                let option_value = value.clone();
                                let option_class_check = value.clone();
                                let option_aria = option_value.clone();
                                let option_label = label.clone();
                                view! {
                                    <button
                                        type="button"
                                        class=move || {
                                            let variant = if option_class_check == filter.get() {
                                                "bg-ink text-surface shadow-sm"
                                            } else {
                                                "text-ink-soft hover:bg-surface-alt hover:text-ink"
                                            };
                                            format!(
                                                "h-10 rounded-[8px] px-3.5 text-[13px] font-medium transition-colors {}",
                                                variant,
                                            )
                                        }
                                        aria-pressed=move || (option_aria == filter.get()).to_string()
                                        on:click=move |_| set_filter.set(option_value.clone())
                                    >
                                        {option_label.clone()}
                                    </button>
                                }
                            }).collect_view()}
                        </div>
                    </div>

                    {move || {
                        if loading.get() {
                            return view! { <LoadingRows columns=6 rows=4 /> }.into_any();
                        }
                        if let Some(message) = error.get() {
                            return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                        }
                        let list = rows.get();
                        if list.is_empty() {
                            return view! {
                                <EmptyState
                                    title="Chưa có phản hồi nào"
                                    description="Phản hồi ghi từ app điều phối hoặc kho sẽ hiện ở đây."
                                />
                            }
                            .into_any();
                        }
                        view! {
                            <ul class="divide-y divide-line border-y border-line">
                                {list.into_iter().map(|row| {
                                    let id = text_of(&row, "id");
                                    let model_id_text = text_of(&row, "modelId");
                                    let resource_type = text_of(&row, "resourceType");
                                    let resource_id = text_of(&row, "resourceId");
                                    let prediction = text_of(&row, "aiPrediction");
                                    let corrected = text_of(&row, "humanCorrected");
                                    let confidence = row
                                        .get("confidence")
                                        .and_then(Value::as_f64)
                                        .map(format_number)
                                        .unwrap_or_else(|| "—".to_string());
                                    let used = row
                                        .get("isUsedForTrain")
                                        .and_then(Value::as_bool)
                                        .unwrap_or(false);
                                    let created = format_datetime(&text_of(&row, "createdAt"));
                                    let busy_here = busy.get() == id;
                                    let id_used = id.clone();
                                    let used_flag = used;
                                    let used_chip = used;
                                    view! {
                                        <li class="flex flex-col gap-2 py-3">
                                            <div class="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
                                                <span class="flex min-w-0 items-baseline gap-2">
                                                    <span class="font-mono text-[12px] font-semibold text-ink">
                                                        {or_dash(model_id_text)}
                                                    </span>
                                                    <span class="text-[12px] text-ink-soft">
                                                        {resource_label(&resource_type)}
                                                    </span>
                                                    <span class="font-mono text-[10px] text-ink-faint">
                                                        {or_dash(resource_id)}
                                                    </span>
                                                </span>
                                                <StatusChip tone=if used_chip { StatusTone::Success } else { StatusTone::Warning }>
                                                    {if used_chip { "Đã dùng huấn luyện" } else { "Chưa dùng" }}
                                                </StatusChip>
                                            </div>
                                            <div class="flex flex-wrap items-baseline gap-x-4 gap-y-1 text-[12px]">
                                                <span class="text-ink-soft">
                                                    "AI dự đoán: "
                                                    <span class="font-medium text-ink">{or_dash(prediction)}</span>
                                                </span>
                                                <span class="text-ink-soft">
                                                    "Người sửa: "
                                                    <span class="font-medium text-ink">{or_dash(corrected)}</span>
                                                </span>
                                                <span class="text-ink-faint">
                                                    "Độ tin cậy: "
                                                    <span class="tabular-nums">{confidence}</span>
                                                </span>
                                            </div>
                                            <div class="flex flex-wrap items-center justify-between gap-2">
                                                <span class="font-mono text-[10px] text-ink-faint">
                                                    {created}
                                                </span>
                                                {(may_adjust && !used_flag).then(|| view! {
                                                    <Button
                                                        size=ButtonSize::Sm
                                                        variant=ButtonVariant::Secondary
                                                        disabled=busy_here
                                                        on_click=Callback::new(move |_: ()| {
                                                            mark_used.run(id_used.clone())
                                                        })
                                                    >
                                                        "Đánh dấu đã dùng huấn luyện"
                                                    </Button>
                                                })}
                                            </div>
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                        }
                        .into_any()
                    }}
                </Panel>
            </div>

            <FeedbackFormDrawer
                open=Signal::derive(move || form_open.get())
                model_ids=Signal::derive(move || model_ids.get())
                on_close=Callback::new(move |_: ()| set_form_open.set(false))
                on_saved=Callback::new(move |message: String| {
                    set_form_open.set(false);
                    set_notice.set(Some(message));
                    set_reload.update(|value| *value += 1);
                })
            />
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ratio_rejects_out_of_range_and_accepts_comma() {
        assert_eq!(parse_ratio("0.85", "Độ chính xác", false), Ok(Some(0.85)));
        assert_eq!(parse_ratio("0,5", "Độ chính xác", false), Ok(Some(0.5)));
        assert_eq!(parse_ratio("", "Độ chính xác", false), Ok(None));
        assert!(parse_ratio("", "Độ chính xác", true).is_err());
        assert!(parse_ratio("1.2", "Độ chính xác", false).is_err());
        assert!(parse_ratio("-0.1", "Độ chính xác", false).is_err());
        assert!(parse_ratio("abc", "Độ chính xác", false).is_err());
    }

    #[test]
    fn labels_cover_known_types_and_unknown_fallback() {
        assert_eq!(type_label("DEMAND"), "Dự báo nhu cầu");
        assert_eq!(type_label(""), "—");
        assert_eq!(type_label("STOCK_FORECAST"), "STOCK_FORECAST");
        assert_eq!(resource_label("TRIP"), "Chuyến");
        assert_eq!(resource_label(""), "—");
        assert_eq!(resource_label("VEHICLE"), "VEHICLE");
    }

    #[test]
    fn model_tone_marks_current_as_success() {
        assert_eq!(model_tone(true), StatusTone::Success);
        assert_eq!(model_tone(false), StatusTone::Neutral);
    }
}
