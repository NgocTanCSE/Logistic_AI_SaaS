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

//! Yêu cầu trả hàng — app OMS sở hữu `Resource::ReturnRequest`.
//!
//! Trang này đọc `GET /logistics/returns` (danh sách trả hàng toàn tenant) và
//! ghi qua các route của chủ sở hữu:
//! - `PATCH /return-requests/{id}/approve` — duyệt (`returns:approve`), kèm
//!   `quantityApproved` và `unitRefundAmount` cho từng dòng hàng
//! - `PATCH /return-requests/{id}/reject`  — từ chối, kèm lý do (`returns:approve`)
//! - `POST  /return-requests/{id}/inspect` — kiểm hàng sau khi lấy về, tình
//!   trạng bắt buộc (`returns:inspect`), đưa phiếu sang `INSPECTED`
//! - `POST  /return-requests/{id}/refund`  — hoàn tiền (`returns:refund`)
//!
//! Backend tạo phiếu trả với `unit_refund_amount = NULL`, nên người duyệt phải
//! nhập giá hoàn ngay lúc duyệt. Nếu duyệt với mọi dòng 0 ₫ thì phiếu không
//! bao giờ hoàn tiền được: `process_refund` chặn `amount <= 0` và hạn mức là
//! tổng `unit_refund_amount × quantity_approved` (rỗng = 0). Vì vậy nút duyệt
//! mở khung nhập số lượng/giá hoàn thay vì gửi mù giá 0.
//!
//! `process_refund` nhận cả `APPROVED` và `INSPECTED`, nên nút hoàn tiền hiện
//! ở cả hai trạng thái khi tổng hoàn > 0. Trạng thái `INSPECTED` hiện không có
//! màn nào chuyển tới được (backend chỉ có `/return-requests/{id}/inspect` mà
//! OMS không dùng), nên duyệt kèm giá là đường duy nhất tới hoàn tiền trên dữ
//! liệu thật.
//!
//! Nút chỉ hiện khi phiên thật sự có quyền: thiếu quyền mà vẫn hiện thì bấm vào
//! nhận 403, đúng lỗi mà nav đang cố tránh.

use std::collections::BTreeMap;

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use crate::pages::orders::local_input_to_rfc3339;
use shared::api;
use shared::auth::{self, Portal};
use shared::format::{format_currency, format_datetime};
use ui::{
    Button, ButtonSize, ButtonVariant, DefinitionList, Drawer, EmptyState, ErrorState, LoadingRows,
    PageBar, Panel, PartialBanner, Select, StatusChip, StatusTone,
};

/// Giá trị đang sửa của một dòng hàng trả: `(quantityApproved, unitRefundAmount)`
/// dạng chuỗi người dùng gõ (đơn vị VND, không có dấu phân cách).
type DraftMap = BTreeMap<String, (String, String)>;

fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| value.as_array().cloned())
        .unwrap_or_default()
}

fn text_of(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn number_of(row: &Value, key: &str) -> f64 {
    row.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

/// Số tiền hoàn của một yêu cầu: cộng `unitRefundAmount × quantityApproved`
/// (hoặc `quantityRequested` khi chưa duyệt). Không tự suy giá từ sản phẩm.
pub(crate) fn refund_total(row: &Value) -> f64 {
    row.get("items")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    let quantity = item
                        .get("quantityApproved")
                        .and_then(Value::as_f64)
                        .or_else(|| item.get("quantityRequested").and_then(Value::as_f64))
                        .unwrap_or(0.0);
                    number_of(item, "unitRefundAmount") * quantity
                })
                .sum()
        })
        .unwrap_or(0.0)
}

/// Trạng thái mà `POST /return-requests/{id}/refund` chấp nhận
/// (`orders.rs::process_refund`: `INSPECTED | APPROVED`).
fn refundable_status(status: &str) -> bool {
    matches!(status, "INSPECTED" | "APPROVED")
}

/// Trạng thái mà `POST /return-requests/{id}/inspect` chấp nhận
/// (`orders.rs::inspect_return`).
fn inspectable_status(status: &str) -> bool {
    matches!(
        status,
        "PICKED_UP" | "RECEIVED" | "IN_TRANSIT" | "PICKUP_SCHEDULED"
    )
}

/// Đọc số tiền người dùng gõ: bỏ khoảng trắng và dấu `.`/`,` (người Việt gõ
/// `120.000`), phần còn lại phải là số hữu hạn không âm.
fn parse_money(raw: &str) -> Option<f64> {
    let cleaned: String = raw
        .chars()
        .filter(|ch| !matches!(ch, '.' | ',' | ' ' | '_'))
        .collect();
    if cleaned.is_empty() {
        return Some(0.0);
    }
    let value: f64 = cleaned.parse().ok()?;
    (value.is_finite() && value >= 0.0).then_some(value)
}

/// Đọc một toạ độ tuỳ chọn: rỗng = `Some(None)`, số hữu hạn = `Some(Some(v))`,
/// sai định dạng = `None`.
fn parse_coord(raw: &str) -> Option<Option<f64>> {
    if raw.trim().is_empty() {
        return Some(None);
    }
    match raw.trim().parse::<f64>() {
        Ok(value) if value.is_finite() => Some(Some(value)),
        _ => None,
    }
}

/// Khung duyệt chỉ chấp nhận phiếu `REFUND` có tiền hoàn > 0; phiếu `EXCHANGE`
/// được duyệt với 0 ₫ vì không có hoàn tiền.
fn approval_total_allowed(return_type: &str, total: f64) -> bool {
    total > 0.0 || !return_type.eq_ignore_ascii_case("REFUND")
}

/// Nhãn hàng trả: tên sản phẩm nếu tra được từ `/products`, không thì rút gọn
/// `productId` (UI không bịa tên).
fn product_label(products: &Value, product_id: &str) -> String {
    let items = rows_of(products);
    if let Some(product) = items.iter().find(|item| text_of(item, "id") == product_id) {
        let name = text_of(product, "name");
        let sku = text_of(product, "sku");
        if !name.is_empty() {
            return if sku.is_empty() {
                name
            } else {
                format!("{name} · {sku}")
            };
        }
    }
    let short: String = product_id.chars().take(8).collect();
    if short.is_empty() {
        "Sản phẩm".to_string()
    } else {
        format!("SP {short}")
    }
}

/// Nhãn loại trả: `REFUND` hoàn tiền, `EXCHANGE` đổi hàng.
pub(crate) fn return_type_label(return_type: &str) -> String {
    match return_type {
        "REFUND" | "" => "Hoàn tiền".to_string(),
        "EXCHANGE" => "Đổi hàng".to_string(),
        other => other.to_string(),
    }
}

pub(crate) fn status_label(status: &str) -> String {
    match status {
        "PENDING" => "Chờ duyệt".to_string(),
        "APPROVED" => "Đã duyệt".to_string(),
        "REJECTED" => "Bị từ chối".to_string(),
        "PICKUP_SCHEDULED" => "Đã hẹn lấy".to_string(),
        "PICKED_UP" => "Đã lấy hàng".to_string(),
        "INSPECTED" => "Đã kiểm".to_string(),
        "REFUNDED" => "Đã hoàn tiền".to_string(),
        "CLOSED" => "Đã đóng".to_string(),
        other => other.to_string(),
    }
}

pub(crate) fn status_tone(status: &str) -> StatusTone {
    match status {
        "APPROVED" | "REFUNDED" | "CLOSED" => StatusTone::Success,
        "REJECTED" => StatusTone::Danger,
        "PENDING" | "PICKUP_SCHEDULED" | "PICKED_UP" | "INSPECTED" => StatusTone::Warning,
        _ => StatusTone::Neutral,
    }
}

fn initial_drafts(row: &Value) -> DraftMap {
    let mut drafts = DraftMap::new();
    if let Some(items) = row.get("items").and_then(Value::as_array) {
        for item in items {
            let id = text_of(item, "id");
            let quantity = item
                .get("quantityRequested")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .to_string();
            let unit = number_of(item, "unitRefundAmount");
            let unit_text = if unit > 0.0 {
                format!("{}", unit.round() as i64)
            } else {
                String::new()
            };
            drafts.insert(id, (quantity, unit_text));
        }
    }
    drafts
}

/// Dựng `approvedItems` từ bản nháp; trả lỗi tiếng Việt nếu một dòng sai.
fn build_approved_items(row: &Value, drafts: &DraftMap) -> Result<(Vec<Value>, f64), String> {
    let items = row
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if items.is_empty() {
        return Err("Phiếu không có dòng hàng nào để duyệt.".to_string());
    }
    let mut payload = Vec::with_capacity(items.len());
    let mut total = 0.0;
    for item in &items {
        let item_id = text_of(item, "id");
        let requested = item
            .get("quantityRequested")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let (qty_text, unit_text) = drafts
            .get(&item_id)
            .cloned()
            .unwrap_or_else(|| (requested.to_string(), String::new()));
        let quantity: i64 = qty_text.trim().parse().map_err(|_| {
            format!(
                "Số lượng duyệt của {} không phải số nguyên.",
                short_id(&item_id)
            )
        })?;
        if quantity < 0 || quantity > requested {
            return Err(format!(
                "Số lượng duyệt của {} phải từ 0 đến {requested}.",
                short_id(&item_id)
            ));
        }
        let unit = parse_money(&unit_text)
            .ok_or_else(|| format!("Giá hoàn của {} không hợp lệ.", short_id(&item_id)))?;
        total += unit * quantity as f64;
        payload.push(json!({
            "itemId": item_id,
            "quantityApproved": quantity,
            "unitRefundAmount": unit,
        }));
    }
    Ok((payload, total))
}

/// Lựa chọn tài xế lấy hàng từ `GET /drivers?limit=200` (bare array).
fn driver_options(drivers: &Value) -> Vec<(String, String)> {
    let mut options = Vec::new();
    if let Some(items) = driver_array(drivers) {
        for driver in items {
            let id = text_of(driver, "id");
            if id.is_empty() {
                continue;
            }
            let name = text_of(driver, "name");
            let plate = text_of(driver, "vehicleAssigned");
            let phone = text_of(driver, "phone");
            let mut label = if name.is_empty() { short_id(&id) } else { name };
            if !plate.is_empty() {
                label = format!("{label} · {plate}");
            } else if !phone.is_empty() {
                label = format!("{label} · {phone}");
            }
            options.push((id, label));
        }
    }
    options
}

fn driver_array(drivers: &Value) -> Option<&Vec<Value>> {
    drivers
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| drivers.as_array())
}

fn short_id(id: &str) -> String {
    id.chars().take(8).collect()
}

#[component]
fn ReturnRow(
    row: Value,
    products: Value,
    drivers: Value,
    busy: ReadSignal<String>,
    can_approve: bool,
    can_inspect: bool,
    can_refund: bool,
    on_approve: Callback<(String, Vec<Value>)>,
    on_reject: Callback<(String, String)>,
    on_inspect: Callback<(String, String, String, Option<f64>)>,
    on_refund: Callback<Value>,
    on_pickup: Callback<(String, Value)>,
    on_detail: Callback<String>,
) -> impl IntoView {
    let id = text_of(&row, "id");
    let status = text_of(&row, "status");
    let return_type = text_of(&row, "returnType");
    let code = {
        let c = text_of(&row, "returnCode");
        if c.is_empty() {
            id.clone()
        } else {
            c
        }
    };
    let tracking = row
        .get("order")
        .and_then(|o| o.get("trackingCode"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let recipient = row
        .get("order")
        .and_then(|o| o.get("recipientName"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let total = refund_total(&row);
    let created = format_datetime(&text_of(&row, "createdAt"));
    let is_pending = status == "PENDING";
    let can_refund_here = can_refund && refundable_status(&status) && total > 0.0;
    let inspect_here = can_inspect && inspectable_status(&status);
    let pickup_here = can_approve && status == "APPROVED";
    let prefill_pickup_address = text_of(&row, "pickupAddress");
    let prefill_pickup_driver = text_of(&row, "pickupDriverId");
    let prefill_pickup_at = {
        let scheduled = text_of(&row, "pickupScheduledAt");
        if scheduled.len() >= 16 {
            scheduled
                .get(0..16)
                .map(|value| value.replace(' ', "T"))
                .unwrap_or_default()
        } else {
            String::new()
        }
    };
    let id_approve_btn = id.clone();
    let id_reject_btn = id.clone();
    let id_reject_confirm = id.clone();
    let id_editing_confirm = id.clone();
    let id_for_inspect = id.clone();
    let id_for_pickup = id.clone();
    let id_for_pickup_button = id.clone();
    let id_for_detail = id.clone();
    let missing_amount = can_refund && refundable_status(&status) && total <= 0.0;

    let (editing, set_editing) = signal(false);
    let (drafts, set_drafts) = signal(initial_drafts(&row));
    let (form_error, set_form_error) = signal(None::<String>);
    let (rejecting, set_rejecting) = signal(false);
    let (reason, set_reason) = signal(String::new());
    let (inspecting, set_inspecting) = signal(false);
    let (condition, set_condition) = signal(String::new());
    let (damage_notes, set_damage_notes) = signal(String::new());
    let (approved_refund, set_approved_refund) = signal(String::new());
    let (pickup_open, set_pickup_open) = signal(false);
    let (pickup_address, set_pickup_address) = signal(String::new());
    let (pickup_driver, set_pickup_driver) = signal(String::new());
    let (pickup_at, set_pickup_at) = signal(String::new());
    let (pickup_lat, set_pickup_lat) = signal(String::new());
    let (pickup_lng, set_pickup_lng) = signal(String::new());
    let driver_choices = driver_options(&drivers);

    let row_items = row
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let id_for_refund = id.clone();
    let id_for_busy_edit = id.clone();
    let row_for_refund = row.clone();
    let row_for_submit = row.clone();
    let return_type_for_submit = return_type.clone();
    let with_product_names = products.clone();

    view! {
        <li class="flex flex-col gap-2 py-3">
            <div class="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
                <span class="flex min-w-0 items-baseline gap-2">
                    <span class="font-mono text-[12px] font-semibold text-ink">{code}</span>
                    {(!tracking.is_empty()).then(|| view! {
                        <span class="font-mono text-[10px] text-ink-faint">{tracking}</span>
                    })}
                </span>
                <StatusChip tone=status_tone(&status)>
                    {status_label(&status)}
                </StatusChip>
            </div>
            <div class="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1 text-[11px] text-ink-soft">
                <span class="min-w-0 truncate">{recipient}</span>
                <span class="flex items-baseline gap-3">
                    <span class="tabular-nums text-ink">
                        {if total > 0.0 {
                            format_currency(total)
                        } else {
                            "—".to_string()
                        }}
                    </span>
                    <span class="font-mono text-[10px] text-ink-faint">{created}</span>
                </span>
            </div>

            {(!row_items.is_empty()).then(|| view! {
                <ul class="space-y-0.5 text-[11px] text-ink-soft">
                    {row_items.iter().map(|item| {
                        let product_id = text_of(item, "productId");
                        let label = product_label(&with_product_names, &product_id);
                        let qty = item
                            .get("quantityRequested")
                            .and_then(Value::as_i64)
                            .unwrap_or(0);
                        let unit = number_of(item, "unitRefundAmount");
                        view! {
                            <li class="flex flex-wrap items-baseline justify-between gap-x-3">
                                <span class="min-w-0 truncate">{label}</span>
                                <span class="tabular-nums text-ink-faint">
                                    {format!("SL {qty} · {}", if unit > 0.0 {
                                        format_currency(unit) + "/đơn vị"
                                    } else {
                                        "chưa có giá hoàn".to_string()
                                    })}
                                </span>
                            </li>
                        }
                    }).collect_view()}
                </ul>
            })}

            {(can_approve && is_pending).then(|| view! {
                <div class="flex flex-wrap items-center gap-2">
                    {move || {
                        if editing.get() {
                            return view! {
                                <Button
                                    size=ButtonSize::Sm
                                    variant=ButtonVariant::Secondary
                                    on_click=Callback::new(move |_| {
                                        set_editing.set(false);
                                        set_form_error.set(None);
                                    })
                                >
                                    "Thu gọn"
                                </Button>
                            }.into_any();
                        }
                        let id = id_approve_btn.clone();
                        view! {
                            <Button
                                size=ButtonSize::Sm
                                variant=ButtonVariant::Primary
                                disabled=busy.get() == id
                                on_click=Callback::new(move |_| {
                                    set_form_error.set(None);
                                    set_editing.set(true);
                                })
                            >
                                "Duyệt…"
                            </Button>
                        }.into_any()
                    }}
                    {move || {
                        if rejecting.get() {
                            return view! { <span /> }.into_any();
                        }
                        let id = id_reject_btn.clone();
                        view! {
                            <Button
                                size=ButtonSize::Sm
                                variant=ButtonVariant::Danger
                                disabled=busy.get() == id
                                on_click=Callback::new(move |_| {
                                    set_reason.set(String::new());
                                    set_rejecting.set(true);
                                })
                            >
                                "Từ chối"
                            </Button>
                        }.into_any()
                    }}
                </div>
            })}

            {move || {
                if !(can_approve && is_pending && editing.get()) {
                    return view! { <span /> }.into_any();
                }
                let row_for_total = row_for_submit.clone();
                let row_for_confirm = row_for_submit.clone();
                let items_for_render = row_for_submit
                    .get("items")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                view! {
                    <div class="space-y-2 rounded-[10px] border border-line bg-surface-alt/50 p-4">
                        <p class="text-[11px] text-ink-soft">
                            "Nhập số lượng duyệt và giá hoàn cho từng dòng. Tổng hoàn = Σ giá × số lượng."
                        </p>
                        {items_for_render.iter().map(|item| {
                            let item_id = text_of(item, "id");
                            let item_id_for_qty = item_id.clone();
                            let item_id_for_unit = item_id.clone();
                            let label = product_label(&with_product_names, &text_of(item, "productId"));
                            let requested = item
                                .get("quantityRequested")
                                .and_then(Value::as_i64)
                                .unwrap_or(0);
                            let qty_value = {
                                let item_id = item_id_for_qty.clone();
                                move || {
                                    drafts.with(|map| {
                                        map.get(&item_id)
                                            .map(|(qty, _)| qty.clone())
                                            .unwrap_or_else(|| requested.to_string())
                                    })
                                }
                            };
                            let unit_value = {
                                let item_id = item_id_for_unit.clone();
                                move || {
                                    drafts.with(|map| {
                                        map.get(&item_id)
                                            .map(|(_, unit)| unit.clone())
                                            .unwrap_or_default()
                                    })
                                }
                            };
                            view! {
                                <div class="grid gap-2 sm:grid-cols-[minmax(0,1fr)_88px_130px] sm:items-end">
                                    <span class="min-w-0 truncate text-[12px] text-ink">{label}</span>
                                    <label class="flex flex-col gap-1">
                                        <span class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">
                                            {format!("SL duyệt / {requested}")}
                                        </span>
                                        <input
                                            type="number"
                                            min="0"
                                            max=requested.to_string()
                                            class="h-10 w-full rounded-[8px] border border-line bg-surface px-3 text-[13px] tabular-nums text-ink outline-none focus:border-accent focus:ring-2 focus:ring-accent/15"
                                            prop:value=qty_value
                                            on:input=move |event| {
                                                let value = event_target_value(&event);
                                                set_drafts.update(|map| {
                                                    let entry = map.entry(item_id_for_qty.clone()).or_insert_with(|| (String::new(), String::new()));
                                                    entry.0 = value;
                                                });
                                            }
                                        />
                                    </label>
                                    <label class="flex flex-col gap-1">
                                        <span class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">
                                            "Giá hoàn / đơn vị (₫)"
                                        </span>
                                        <input
                                            type="text"
                                            inputmode="numeric"
                                            placeholder="Ví dụ: 120000"
                                            class="h-10 w-full rounded-[8px] border border-line bg-surface px-3 text-[13px] tabular-nums text-ink outline-none placeholder:text-ink-faint focus:border-accent focus:ring-2 focus:ring-accent/15"
                                            prop:value=unit_value
                                            on:input=move |event| {
                                                let value = event_target_value(&event);
                                                set_drafts.update(|map| {
                                                    let entry = map.entry(item_id_for_unit.clone()).or_insert_with(|| (String::new(), String::new()));
                                                    entry.1 = value;
                                                });
                                            }
                                        />
                                    </label>
                                </div>
                            }
                        }).collect_view()}
                        <div class="flex flex-wrap items-baseline justify-between gap-2 border-t border-line pt-2 text-[11px]">
                            <span class="text-ink-faint">"Tổng hoàn dự kiến"</span>
                            <span class="text-[15px] font-semibold tabular-nums text-ink">
                                {move || {
                                    let result = build_approved_items(&row_for_total, &drafts.get());
                                    match result {
                                        Ok((_, total)) => format_currency(total),
                                        Err(_) => "—".to_string(),
                                    }
                                }}
                            </span>
                        </div>
                        {move || form_error.get().map(|message| view! {
                            <p role="alert" class="text-[11px] text-danger">{message}</p>
                        })}
                        <div class="flex flex-wrap items-center gap-2">
                            <Button
                                size=ButtonSize::Sm
                                variant=ButtonVariant::Primary
                                disabled=busy.get() == id_for_busy_edit
                                on_click=Callback::new({
                                    let id = id_editing_confirm.clone();
                                    let row = row_for_confirm.clone();
                                    let return_type = return_type_for_submit.clone();
                                    move |_| {
                                        match build_approved_items(&row, &drafts.get_untracked()) {
                                            Err(message) => set_form_error.set(Some(message)),
                                            Ok((_, total)) if !approval_total_allowed(&return_type, total) => {
                                                set_form_error.set(Some(
                                                    "Phiếu hoàn tiền cần ít nhất một dòng có số lượng và giá hoàn lớn hơn 0.".to_string(),
                                                ));
                                            }
                                            Ok((items, _)) => {
                                                set_form_error.set(None);
                                                on_approve.run((id.clone(), items));
                                            }
                                        }
                                    }
                                })
                            >
                                "Xác nhận duyệt"
                            </Button>
                            <Button
                                size=ButtonSize::Sm
                                variant=ButtonVariant::Secondary
                                on_click=Callback::new(move |_| set_editing.set(false))
                            >
                                "Huỷ"
                            </Button>
                        </div>
                    </div>
                }
                .into_any()
            }}

            {move || {
                if !(can_approve && is_pending && rejecting.get()) {
                    return view! { <span /> }.into_any();
                }
                let id = id_reject_confirm.clone();
                view! {
                    <div class="flex flex-wrap items-end gap-2">
                        <label class="flex min-w-[240px] flex-1 flex-col gap-1">
                            <span class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">
                                "Lý do từ chối"
                            </span>
                            <input
                                type="text"
                                class="h-10 w-full rounded-[8px] border border-line bg-surface px-3 text-[13px] text-ink outline-none focus:border-accent focus:ring-2 focus:ring-accent/15"
                                placeholder="Ví dụ: hàng đã qua sử dụng"
                                prop:value=move || reason.get()
                                on:input=move |event| set_reason.set(event_target_value(&event))
                            />
                        </label>
                        <Button
                            size=ButtonSize::Sm
                            variant=ButtonVariant::Danger
                            disabled=busy.get() == id
                            on_click=Callback::new({
                                let id = id.clone();
                                move |_| {
                                    let note = reason.get_untracked().trim().to_string();
                                    if note.is_empty() {
                                        set_form_error.set(Some("Nhập lý do từ chối trước.".to_string()));
                                        return;
                                    }
                                    set_rejecting.set(false);
                                    set_form_error.set(None);
                                    on_reject.run((id.clone(), note));
                                }
                            })
                        >
                            "Xác nhận từ chối"
                        </Button>
                        <Button
                            size=ButtonSize::Sm
                            variant=ButtonVariant::Secondary
                            on_click=Callback::new(move |_| {
                                set_rejecting.set(false);
                                set_form_error.set(None);
                            })
                        >
                            "Huỷ"
                        </Button>
                    </div>
                }
                .into_any()
            }}

            {move || {
                let message = form_error.get();
                let show = message.is_some()
                    && !(can_approve && is_pending && (editing.get() || rejecting.get()))
                    && !(inspect_here && inspecting.get())
                    && !(pickup_here && pickup_open.get());
                show.then(|| view! {
                    <p role="alert" class="text-[11px] text-danger">{message.unwrap_or_default()}</p>
                })
            }}

            {inspect_here.then(|| view! {
                <div class="flex flex-wrap items-center gap-2">
                    {move || {
                        if inspecting.get() {
                            return view! {
                                <Button
                                    size=ButtonSize::Sm
                                    variant=ButtonVariant::Secondary
                                    on_click=Callback::new(move |_| {
                                        set_inspecting.set(false);
                                        set_form_error.set(None);
                                    })
                                >
                                    "Thu gọn"
                                </Button>
                            }.into_any();
                        }
                        view! {
                            <Button
                                size=ButtonSize::Sm
                                variant=ButtonVariant::Primary
                                disabled=busy.get() == id
                                on_click=Callback::new(move |_| {
                                    set_condition.set(String::new());
                                    set_damage_notes.set(String::new());
                                    set_approved_refund.set(String::new());
                                    set_form_error.set(None);
                                    set_inspecting.set(true);
                                })
                            >
                                "Kiểm hàng…"
                            </Button>
                        }.into_any()
                    }}
                </div>
            })}

            {move || {
                if !(inspect_here && inspecting.get()) {
                    return view! { <span /> }.into_any();
                }
                let id = id_for_inspect.clone();
                view! {
                    <div class="flex flex-col gap-2 rounded-[10px] border border-line bg-surface-alt/50 p-4">
                        <label class="flex flex-col gap-1">
                            <span class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">
                                "Tình trạng hàng khi kiểm (bắt buộc)"
                            </span>
                            <input
                                type="text"
                                class="h-10 w-full rounded-[8px] border border-line bg-surface px-3 text-[13px] text-ink outline-none focus:border-accent focus:ring-2 focus:ring-accent/15"
                                placeholder="Ví dụ: GOOD — nguyên vẹn"
                                prop:value=move || condition.get()
                                on:input=move |event| set_condition.set(event_target_value(&event))
                            />
                        </label>
                        <div class="grid gap-2 sm:grid-cols-2">
                            <label class="flex flex-col gap-1">
                                <span class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">
                                    "Ghi chú hư hàng (tuỳ chọn)"
                                </span>
                                <input
                                    type="text"
                                    class="h-10 w-full rounded-[8px] border border-line bg-surface px-3 text-[13px] text-ink outline-none focus:border-accent focus:ring-2 focus:ring-accent/15"
                                    placeholder="Ví dụ: mép hộp móp nhẹ"
                                    prop:value=move || damage_notes.get()
                                    on:input=move |event| set_damage_notes.set(event_target_value(&event))
                                />
                            </label>
                            <label class="flex flex-col gap-1">
                                <span class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">
                                    "Tiền đồng ý hoàn (₫, tuỳ chọn)"
                                </span>
                                <input
                                    type="text"
                                    inputmode="numeric"
                                    placeholder="Ví dụ: 120000"
                                    class="h-10 w-full rounded-[8px] border border-line bg-surface px-3 text-[13px] tabular-nums text-ink outline-none placeholder:text-ink-faint focus:border-accent focus:ring-2 focus:ring-accent/15"
                                    prop:value=move || approved_refund.get()
                                    on:input=move |event| set_approved_refund.set(event_target_value(&event))
                                />
                            </label>
                        </div>
                        <div class="flex flex-wrap items-center gap-2">
                            <Button
                                size=ButtonSize::Sm
                                variant=ButtonVariant::Primary
                                disabled=busy.get() == id
                                on_click=Callback::new({
                                    let id = id.clone();
                                    move |_| {
                                        let note = condition.get_untracked().trim().to_string();
                                        if note.is_empty() {
                                            set_form_error.set(Some(
                                                "Nhập tình trạng hàng khi kiểm trước.".to_string(),
                                            ));
                                            return;
                                        }
                                        let damage = damage_notes.get_untracked().trim().to_string();
                                        let refund_raw = approved_refund.get_untracked().trim().to_string();
                                        let approved = if refund_raw.is_empty() {
                                            None
                                        } else {
                                            match parse_money(&refund_raw) {
                                                Some(value) => Some(value),
                                                None => {
                                                    set_form_error.set(Some(
                                                        "Tiền đồng ý hoàn không phải số hợp lệ.".to_string(),
                                                    ));
                                                    return;
                                                }
                                            }
                                        };
                                        set_inspecting.set(false);
                                        set_form_error.set(None);
                                        on_inspect.run((id.clone(), note, damage, approved));
                                    }
                                })
                            >
                                "Xác nhận đã kiểm"
                            </Button>
                            <Button
                                size=ButtonSize::Sm
                                variant=ButtonVariant::Secondary
                                on_click=Callback::new(move |_| {
                                    set_inspecting.set(false);
                                    set_form_error.set(None);
                                })
                            >
                                "Huỷ"
                            </Button>
                        </div>
                    </div>
                }
                .into_any()
            }}

            {move || {
                if !pickup_here {
                    return view! { <span /> }.into_any();
                }
                let id = id_for_pickup_button.clone();
                let address = prefill_pickup_address.clone();
                let driver = prefill_pickup_driver.clone();
                let at = prefill_pickup_at.clone();
                if pickup_open.get() {
                    return view! {
                        <div class="flex flex-wrap items-center gap-2">
                            <Button
                                size=ButtonSize::Sm
                                variant=ButtonVariant::Secondary
                                on_click=Callback::new(move |_| {
                                    set_pickup_open.set(false);
                                    set_form_error.set(None);
                                })
                            >
                                "Thu gọn"
                            </Button>
                        </div>
                    }
                    .into_any();
                }
                view! {
                    <div class="flex flex-wrap items-center gap-2">
                        <Button
                            size=ButtonSize::Sm
                            variant=ButtonVariant::Primary
                            disabled=busy.get() == id
                            on_click=Callback::new(move |_| {
                                set_pickup_address.set(address.clone());
                                set_pickup_driver.set(driver.clone());
                                set_pickup_at.set(at.clone());
                                set_pickup_lat.set(String::new());
                                set_pickup_lng.set(String::new());
                                set_form_error.set(None);
                                set_pickup_open.set(true);
                            })
                        >
                            "Hẹn lấy hàng…"
                        </Button>
                    </div>
                }
                .into_any()
            }}

            {move || {
                if !(pickup_here && pickup_open.get()) {
                    return view! { <span /> }.into_any();
                }
                let id = id_for_pickup.clone();
                view! {
                    <div class="flex flex-col gap-2 rounded-[10px] border border-line bg-surface-alt/50 p-4">
                        <p class="text-[11px] text-ink-soft">
                            "Chọn địa chỉ, tài xế và giờ lấy hàng cho phiếu đã duyệt."
                        </p>
                        <label class="flex flex-col gap-1">
                            <span class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">
                                "Địa chỉ lấy hàng (bắt buộc)"
                            </span>
                            <input
                                type="text"
                                class="h-10 w-full rounded-[8px] border border-line bg-surface px-3 text-[13px] text-ink outline-none focus:border-accent focus:ring-2 focus:ring-accent/15"
                                placeholder="Số nhà, đường, phường, quận, tỉnh"
                                prop:value=move || pickup_address.get()
                                on:input=move |event| set_pickup_address.set(event_target_value(&event))
                            />
                        </label>
                        <div class="grid gap-2 sm:grid-cols-2">
                            {if driver_choices.is_empty() {
                                view! {
                                    <label class="flex flex-col gap-1">
                                        <span class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">
                                            "Mã tài xế (bắt buộc)"
                                        </span>
                                        <input
                                            type="text"
                                            class="h-10 w-full rounded-[8px] border border-line bg-surface px-3 text-[13px] text-ink outline-none focus:border-accent focus:ring-2 focus:ring-accent/15"
                                            placeholder="Nhập mã tài xế"
                                            prop:value=move || pickup_driver.get()
                                            on:input=move |event| set_pickup_driver.set(event_target_value(&event))
                                        />
                                    </label>
                                }.into_any()
                            } else {
                                let choices = driver_choices.clone();
                                view! {
                                    <Select
                                        id=format!("return-pickup-driver-{id}")
                                        label="Tài xế lấy hàng"
                                        value=pickup_driver.get()
                                        options=choices
                                        disabled=busy.get() == id
                                        on_change=Callback::new(move |value| set_pickup_driver.set(value))
                                    />
                                }.into_any()
                            }}
                            <label class="flex flex-col gap-1">
                                <span class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">
                                    "Giờ lấy hàng (bắt buộc)"
                                </span>
                                <input
                                    type="datetime-local"
                                    class="h-10 w-full rounded-[8px] border border-line bg-surface px-3 text-[13px] text-ink outline-none focus:border-accent focus:ring-2 focus:ring-accent/15"
                                    placeholder="2026-12-20T09:30"
                                    prop:value=move || pickup_at.get()
                                    on:input=move |event| set_pickup_at.set(event_target_value(&event))
                                />
                            </label>
                        </div>
                        <div class="grid gap-2 sm:grid-cols-2">
                            <label class="flex flex-col gap-1">
                                <span class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">
                                    "Vĩ độ (tuỳ chọn)"
                                </span>
                                <input
                                    type="text"
                                    inputmode="decimal"
                                    class="h-10 w-full rounded-[8px] border border-line bg-surface px-3 text-[13px] tabular-nums text-ink outline-none focus:border-accent focus:ring-2 focus:ring-accent/15"
                                    placeholder="10.7763"
                                    prop:value=move || pickup_lat.get()
                                    on:input=move |event| set_pickup_lat.set(event_target_value(&event))
                                />
                            </label>
                            <label class="flex flex-col gap-1">
                                <span class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">
                                    "Kinh độ (tuỳ chọn)"
                                </span>
                                <input
                                    type="text"
                                    inputmode="decimal"
                                    class="h-10 w-full rounded-[8px] border border-line bg-surface px-3 text-[13px] tabular-nums text-ink outline-none focus:border-accent focus:ring-2 focus:ring-accent/15"
                                    placeholder="106.6664"
                                    prop:value=move || pickup_lng.get()
                                    on:input=move |event| set_pickup_lng.set(event_target_value(&event))
                                />
                            </label>
                        </div>
                        <div class="flex flex-wrap items-center gap-2">
                            <Button
                                size=ButtonSize::Sm
                                variant=ButtonVariant::Primary
                                disabled=busy.get() == id
                                on_click=Callback::new({
                                    let id = id.clone();
                                    move |_| {
                                        let address = pickup_address.get_untracked().trim().to_string();
                                        if address.is_empty() {
                                            set_form_error.set(Some(
                                                "Nhập địa chỉ lấy hàng trước.".to_string(),
                                            ));
                                            return;
                                        }
                                        let driver = pickup_driver.get_untracked().trim().to_string();
                                        if driver.is_empty() {
                                            set_form_error.set(Some(
                                                "Chọn tài xế lấy hàng trước.".to_string(),
                                            ));
                                            return;
                                        }
                                        let Some(scheduled_at) = local_input_to_rfc3339(&pickup_at.get_untracked()) else {
                                            set_form_error.set(Some(
                                                "Chọn giờ lấy hàng hợp lệ.".to_string(),
                                            ));
                                            return;
                                        };
                                        let lat_raw = pickup_lat.get_untracked().trim().to_string();
                                        let lng_raw = pickup_lng.get_untracked().trim().to_string();
                                        let lat = match parse_coord(&lat_raw) {
                                            Some(value) => value,
                                            None => {
                                                set_form_error.set(Some(
                                                    "Vĩ độ không phải số hợp lệ.".to_string(),
                                                ));
                                                return;
                                            }
                                        };
                                        let lng = match parse_coord(&lng_raw) {
                                            Some(value) => value,
                                            None => {
                                                set_form_error.set(Some(
                                                    "Kinh độ không phải số hợp lệ.".to_string(),
                                                ));
                                                return;
                                            }
                                        };
                                        let mut body = json!({
                                            "pickupAddress": address,
                                            "pickupDriverId": driver,
                                            "pickupScheduledAt": scheduled_at,
                                        });
                                        if let Some(value) = lat {
                                            body["pickupLat"] = json!(value);
                                        }
                                        if let Some(value) = lng {
                                            body["pickupLng"] = json!(value);
                                        }
                                        set_pickup_open.set(false);
                                        set_form_error.set(None);
                                        on_pickup.run((id.clone(), body));
                                    }
                                })
                            >
                                "Xác nhận hẹn lấy"
                            </Button>
                            <Button
                                size=ButtonSize::Sm
                                variant=ButtonVariant::Secondary
                                on_click=Callback::new(move |_| {
                                    set_pickup_open.set(false);
                                    set_form_error.set(None);
                                })
                            >
                                "Huỷ"
                            </Button>
                        </div>
                    </div>
                }
                .into_any()
            }}

            <div class="flex flex-wrap items-center gap-2">
                <Button
                    size=ButtonSize::Sm
                    variant=ButtonVariant::Secondary
                    on_click=Callback::new(move |_| on_detail.run(id_for_detail.clone()))
                >
                    "Chi tiết"
                </Button>
            </div>

            {missing_amount.then(|| view! {
                <p class="text-[11px] text-ink-faint">
                    "Phiếu chưa có giá hoàn nên chưa hoàn tiền được. Giá hoàn chỉ nhập được lúc duyệt phiếu chờ duyệt."
                </p>
            })}
            {can_refund_here.then(|| view! {
                <div class="flex flex-wrap items-center gap-2">
                    <Button
                        size=ButtonSize::Sm
                        variant=ButtonVariant::Primary
                        disabled=busy.get() == id_for_refund
                        on_click=Callback::new(move |_| on_refund.run(row_for_refund.clone()))
                    >
                        {format!("Hoàn {}", format_currency(total))}
                    </Button>
                </div>
            })}
        </li>
    }
}

#[component]
pub fn Returns() -> impl IntoView {
    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (products, set_products) = signal(Value::Null);
    let (drivers, set_drivers) = signal(Value::Null);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (busy, set_busy) = signal(String::new());

    let (detail_open, set_detail_open) = signal(false);
    let (detail_id, set_detail_id) = signal(String::new());
    let (detail, set_detail) = signal(None::<Value>);
    let (detail_loading, set_detail_loading) = signal(false);
    let (detail_error, set_detail_error) = signal(None::<String>);

    let can_approve = auth::current(Portal::Tenant).is_some_and(|s| s.allows("returns:approve"));
    let can_inspect = auth::current(Portal::Tenant).is_some_and(|s| s.allows("returns:inspect"));
    let can_refund = auth::current(Portal::Tenant).is_some_and(|s| s.allows("returns:refund"));
    let can_read_drivers = auth::current(Portal::Tenant).is_some_and(|s| s.allows("trips:read"));

    Effect::new(move |_| {
        let _ = reload.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Tenant, "/logistics/returns?limit=100").await {
                Ok(value) => {
                    set_rows.set(rows_of(&value));
                    // Tra tên sản phẩm cho các dòng trả; lỗi tra cứu không chặn trang.
                    if let Ok(catalog) = api::get(Portal::Tenant, "/products?limit=200").await {
                        set_products.set(catalog);
                    }
                    if can_approve && can_read_drivers {
                        if let Ok(list) = api::get(Portal::Tenant, "/drivers?limit=200").await {
                            set_drivers.set(list);
                        }
                    }
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_loading.set(false);
                }
            }
        });
    });

    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));
    let refresh = Callback::new(move |message: String| {
        set_notice.set(Some(message));
        set_reload.update(|value| *value += 1);
    });

    let fetch_detail = Callback::new(move |id: String| {
        if id.is_empty() {
            return;
        }
        set_detail_id.set(id.clone());
        set_detail_loading.set(true);
        set_detail_error.set(None);
        set_detail.set(None);
        spawn_local(async move {
            match api::get(Portal::Tenant, &format!("/return-requests/{id}")).await {
                Ok(value) => {
                    set_detail.set(Some(value));
                    set_detail_loading.set(false);
                }
                Err(err) => {
                    set_detail_error.set(Some(err.message()));
                    set_detail_loading.set(false);
                }
            }
        });
    });
    let open_detail = Callback::new(move |id: String| {
        set_detail_open.set(true);
        fetch_detail.run(id);
    });
    let retry_detail = Callback::new(move |_: ()| {
        let id = detail_id.get_untracked();
        fetch_detail.run(id);
    });

    let approve = Callback::new(move |(id, items): (String, Vec<Value>)| {
        if id.is_empty() || busy.get_untracked() == id {
            return;
        }
        set_busy.set(id.clone());
        set_notice.set(None);
        spawn_local(async move {
            match api::patch(
                Portal::Tenant,
                &format!("/return-requests/{id}/approve"),
                &json!({ "approvedItems": items }),
            )
            .await
            {
                Ok(_) => refresh.run("Đã duyệt yêu cầu trả hàng.".to_string()),
                Err(err) => set_notice.set(Some(format!("Không duyệt được: {}", err.message()))),
            }
            set_busy.set(String::new());
        });
    });

    let refund = Callback::new(move |row: Value| {
        let id = text_of(&row, "id");
        let amount = refund_total(&row);
        if amount <= 0.0 {
            set_notice.set(Some(
                "Phiếu chưa có số tiền hoàn (chưa nhập giá hoàn khi duyệt).".to_string(),
            ));
            return;
        }
        if busy.get_untracked() == id {
            return;
        }
        set_busy.set(id.clone());
        set_notice.set(None);
        spawn_local(async move {
            match api::post(
                Portal::Tenant,
                &format!("/return-requests/{id}/refund"),
                &json!({ "amount": amount, "method": "CASH" }),
            )
            .await
            {
                Ok(_) => refresh.run("Đã ghi nhận hoàn tiền.".to_string()),
                Err(err) => {
                    set_notice.set(Some(format!("Không hoàn tiền được: {}", err.message())))
                }
            }
            set_busy.set(String::new());
        });
    });

    let inspect = Callback::new(
        move |(id, condition, damage, approved): (String, String, String, Option<f64>)| {
            if id.is_empty() || condition.trim().is_empty() || busy.get_untracked() == id {
                return;
            }
            set_busy.set(id.clone());
            set_notice.set(None);
            spawn_local(async move {
                let mut body = json!({ "condition": condition });
                if !damage.trim().is_empty() {
                    body["damageNotes"] = Value::String(damage);
                }
                if let Some(value) = approved {
                    body["approvedRefund"] = json!(value);
                }
                match api::post(
                    Portal::Tenant,
                    &format!("/return-requests/{id}/inspect"),
                    &body,
                )
                .await
                {
                    Ok(_) => refresh.run("Đã ghi nhận kết quả kiểm hàng.".to_string()),
                    Err(err) => set_notice.set(Some(format!("Không kiểm được: {}", err.message()))),
                }
                set_busy.set(String::new());
            });
        },
    );

    let pickup = Callback::new(move |(id, body): (String, Value)| {
        if id.is_empty() || busy.get_untracked() == id {
            return;
        }
        set_busy.set(id.clone());
        set_notice.set(None);
        spawn_local(async move {
            match api::post(
                Portal::Tenant,
                &format!("/return-requests/{id}/pickup"),
                &body,
            )
            .await
            {
                Ok(_) => refresh.run("Đã hẹn lấy hàng.".to_string()),
                Err(err) => {
                    set_notice.set(Some(format!("Không hẹn lấy hàng được: {}", err.message())))
                }
            }
            set_busy.set(String::new());
        });
    });

    let reject = Callback::new(move |(id, note): (String, String)| {
        if id.is_empty() || note.trim().is_empty() || busy.get_untracked() == id {
            return;
        }
        set_busy.set(id.clone());
        set_notice.set(None);
        spawn_local(async move {
            match api::patch(
                Portal::Tenant,
                &format!("/return-requests/{id}/reject"),
                &json!({ "rejectionReason": note }),
            )
            .await
            {
                Ok(_) => refresh.run("Đã từ chối yêu cầu trả hàng.".to_string()),
                Err(err) => set_notice.set(Some(format!("Không từ chối được: {}", err.message()))),
            }
            set_busy.set(String::new());
        });
    });

    view! {
        <PageBar
            eyebrow="02 · TRẢ HÀNG"
            title="Yêu cầu trả hàng"
            description="Phiếu trả hàng của khách, duyệt kèm giá hoàn và hoàn tiền."
        />

        {move || {
            if loading.get() {
                return view! {
                    <div class="mt-5">
                        <LoadingRows columns=5 rows=6 />
                    </div>
                }
                .into_any();
            }
            if let Some(message) = error.get() {
                return view! {
                    <div class="mt-5">
                        <ErrorState message=message on_retry=retry />
                    </div>
                }
                .into_any();
            }

            let list = rows.get();
            let pending = list
                .iter()
                .filter(|row| text_of(row, "status") == "PENDING")
                .count();
            let refundable = list
                .iter()
                .filter(|row| {
                    refundable_status(&text_of(row, "status")) && refund_total(row) > 0.0
                })
                .count();
            let catalog = products.get();
            let driver_list = drivers.get();

            view! {
                <div class="mt-5 space-y-4">
                    {move || notice.get().map(|message| view! {
                        <PartialBanner tone=StatusTone::Info>{message}</PartialBanner>
                    })}

                    <div class="flex flex-wrap gap-4 border-y border-line py-2 text-[11px] text-ink-soft">
                        <span>
                            "Tổng phiếu · "
                            <span class="tabular-nums text-ink">{list.len()}</span>
                        </span>
                        <span>
                            "Chờ duyệt · "
                            <span class="tabular-nums text-ink">{pending}</span>
                        </span>
                        <span>
                            "Có thể hoàn tiền · "
                            <span class="tabular-nums text-ink">{refundable}</span>
                        </span>
                    </div>

                    {if list.is_empty() {
                        view! {
                            <EmptyState
                                title="Chưa có yêu cầu trả hàng"
                                description="Yêu cầu của khách sẽ hiện ở đây khi được tạo."
                            />
                        }.into_any()
                    } else {
                        view! {
                            <Panel title="Danh sách" label="MỚI NHẤT TRƯỚC">
                                <ul class="divide-y divide-line">
                                    {list
                                        .iter()
                                        .map(|row| {
                                            view! {
                                                <ReturnRow
                                                    row=row.clone()
                                                    products=catalog.clone()
                                                    drivers=driver_list.clone()
                                                    busy=busy
                                                    can_approve=can_approve
                                                    can_inspect=can_inspect
                                                    can_refund=can_refund
                                                    on_approve=approve
                                                    on_reject=reject
                                                    on_inspect=inspect
                                                    on_refund=refund
                                                    on_pickup=pickup
                                                    on_detail=open_detail
                                                />
                                            }
                                        })
                                        .collect_view()}
                                </ul>
                            </Panel>
                        }.into_any()
                    }}
                </div>
            }
            .into_any()
        }}

        <Drawer
            open=Signal::derive(move || detail_open.get())
            title="Chi tiết yêu cầu trả hàng"
            on_close=Callback::new(move |_: ()| set_detail_open.set(false))
        >
            {move || {
                if detail_loading.get() {
                    return view! { <LoadingRows columns=3 rows=5 /> }.into_any();
                }
                if let Some(message) = detail_error.get() {
                    return view! { <ErrorState message=message on_retry=retry_detail /> }
                        .into_any();
                }
                let Some(value) = detail.get() else {
                    return view! {
                        <EmptyState
                            title="Chưa có dữ liệu phiếu"
                            description="Chọn một phiếu trả hàng rồi bấm Chi tiết."
                        />
                    }
                    .into_any();
                };
                let catalog = products.get();
                let code = {
                    let c = text_of(&value, "returnCode");
                    if c.is_empty() {
                        text_of(&value, "id")
                    } else {
                        c
                    }
                };
                let status = text_of(&value, "status");
                let return_type = text_of(&value, "returnType");
                let reason_name = value
                    .get("reason")
                    .and_then(|r| r.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let reason_note = text_of(&value, "reasonNote");
                let reason_text = if !reason_name.is_empty() {
                    reason_name
                } else if !reason_note.is_empty() {
                    reason_note
                } else {
                    "—".to_string()
                };
                let pickup_address = text_of(&value, "pickupAddress");
                let pickup_driver = text_of(&value, "pickupDriverId");
                let pickup_at = text_of(&value, "pickupScheduledAt");
                let picked_up = text_of(&value, "pickedUpAt");
                let notes = text_of(&value, "notes");
                let rejection = text_of(&value, "rejectionReason");
                let created = format_datetime(&text_of(&value, "createdAt"));
                let items = value
                    .get("items")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let inspects = value
                    .get("inspections")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let refunds = value
                    .get("refunds")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let or_dash = |raw: String| {
                    if raw.is_empty() {
                        "—".to_string()
                    } else {
                        raw
                    }
                };
                let fields = vec![
                    ("Mã phiếu".to_string(), code),
                    ("Trạng thái".to_string(), status_label(&status)),
                    ("Loại trả".to_string(), return_type_label(&return_type)),
                    ("Lý do".to_string(), reason_text),
                    ("Địa chỉ lấy".to_string(), or_dash(pickup_address)),
                    ("Tài xế lấy".to_string(), or_dash(pickup_driver)),
                    (
                        "Hẹn lấy".to_string(),
                        if pickup_at.is_empty() {
                            "—".to_string()
                        } else {
                            format_datetime(&pickup_at)
                        }
                    ),
                    (
                        "Đã lấy".to_string(),
                        if picked_up.is_empty() {
                            "—".to_string()
                        } else {
                            format_datetime(&picked_up)
                        }
                    ),
                    ("Ghi chú".to_string(), or_dash(notes)),
                    ("Lý do từ chối".to_string(), or_dash(rejection)),
                    ("Tạo lúc".to_string(), created),
                ];
                view! {
                    <div class="space-y-5">
                        <DefinitionList items=fields />

                        <section class="space-y-2">
                            <h3 class="text-[11px] font-semibold uppercase tracking-[0.14em] text-ink-faint">
                                "Dòng hàng trả"
                            </h3>
                            {if items.is_empty() {
                                view! {
                                    <p class="text-[12px] text-ink-soft">
                                        "Phiếu chưa có dòng hàng."
                                    </p>
                                }
                                .into_any()
                            } else {
                                let catalog = catalog.clone();
                                view! {
                                    <ul class="divide-y divide-line">
                                        {items.iter().map(|item| {
                                            let label = product_label(&catalog, &text_of(item, "productId"));
                                            let requested = item
                                                .get("quantityRequested")
                                                .and_then(Value::as_i64)
                                                .unwrap_or(0);
                                            let approved = item
                                                .get("quantityApproved")
                                                .and_then(Value::as_i64);
                                            let condition = text_of(item, "condition");
                                            let unit = number_of(item, "unitRefundAmount");
                                            let item_notes = text_of(item, "notes");
                                            view! {
                                                <li class="flex flex-col gap-1 py-2.5">
                                                    <span class="flex flex-wrap items-baseline justify-between gap-2">
                                                        <span class="min-w-0 truncate text-[12px] font-medium text-ink">
                                                            {label}
                                                        </span>
                                                        <span class="tabular-nums text-[11px] text-ink-soft">
                                                            {format!("Yêu cầu {requested}{}", approved
                                                                .map(|qty| format!(" · duyệt {qty}"))
                                                                .unwrap_or_default())}
                                                        </span>
                                                    </span>
                                                    <span class="flex flex-wrap items-baseline justify-between gap-2 text-[11px] text-ink-faint">
                                                        <span class="min-w-0 truncate">
                                                            {format!("Tình trạng: {}", if condition.is_empty() {
                                                                "—".to_string()
                                                            } else {
                                                                condition
                                                            })}
                                                        </span>
                                                        <span class="tabular-nums">
                                                            {if unit > 0.0 {
                                                                format_currency(unit) + "/đơn vị"
                                                            } else {
                                                                "chưa có giá hoàn".to_string()
                                                            }}
                                                        </span>
                                                    </span>
                                                    {(!item_notes.is_empty()).then(|| view! {
                                                        <span class="text-[11px] text-ink-soft">
                                                            {format!("Ghi chú: {item_notes}")}
                                                        </span>
                                                    })}
                                                </li>
                                            }
                                        }).collect_view()}
                                    </ul>
                                }
                                .into_any()
                            }}
                        </section>

                        <section class="space-y-2">
                            <h3 class="text-[11px] font-semibold uppercase tracking-[0.14em] text-ink-faint">
                                "Kết quả kiểm hàng"
                            </h3>
                            {if inspects.is_empty() {
                                view! {
                                    <p class="text-[12px] text-ink-soft">
                                        "Chưa có kết quả kiểm hàng."
                                    </p>
                                }
                                .into_any()
                            } else {
                                view! {
                                    <ul class="divide-y divide-line">
                                        {inspects.iter().map(|inspect| {
                                            let condition = text_of(inspect, "condition");
                                            let damage_notes = text_of(inspect, "damageNotes");
                                            let approved = number_of(inspect, "approvedRefund");
                                            let created = format_datetime(&text_of(inspect, "createdAt"));
                                            view! {
                                                <li class="flex flex-col gap-1 py-2.5">
                                                    <span class="flex flex-wrap items-baseline justify-between gap-2">
                                                        <span class="min-w-0 truncate text-[12px] font-medium text-ink">
                                                            {if condition.is_empty() {
                                                                "—".to_string()
                                                            } else {
                                                                condition
                                                            }}
                                                        </span>
                                                        <span class="tabular-nums text-[11px] text-ink-soft">
                                                            {if approved > 0.0 {
                                                                format_currency(approved)
                                                            } else {
                                                                "—".to_string()
                                                            }}
                                                        </span>
                                                    </span>
                                                    {(!damage_notes.is_empty()).then(|| view! {
                                                        <span class="text-[11px] text-ink-soft">
                                                            {format!("Hư hàng: {damage_notes}")}
                                                        </span>
                                                    })}
                                                    <span class="font-mono text-[10px] text-ink-faint">
                                                        {created}
                                                    </span>
                                                </li>
                                            }
                                        }).collect_view()}
                                    </ul>
                                }
                                .into_any()
                            }}
                        </section>

                        <section class="space-y-2">
                            <h3 class="text-[11px] font-semibold uppercase tracking-[0.14em] text-ink-faint">
                                "Hoàn tiền"
                            </h3>
                            {if refunds.is_empty() {
                                view! {
                                    <p class="text-[12px] text-ink-soft">
                                        "Chưa có giao dịch hoàn tiền."
                                    </p>
                                }
                                .into_any()
                            } else {
                                view! {
                                    <ul class="divide-y divide-line">
                                        {refunds.iter().map(|refund| {
                                            let amount = number_of(refund, "amount");
                                            let method = text_of(refund, "method");
                                            let refund_status = text_of(refund, "status");
                                            let created = format_datetime(&text_of(refund, "createdAt"));
                                            view! {
                                                <li class="flex flex-wrap items-baseline justify-between gap-2 py-2.5">
                                                    <span class="flex min-w-0 items-baseline gap-2">
                                                        <span class="tabular-nums text-[12px] font-medium text-ink">
                                                            {format_currency(amount)}
                                                        </span>
                                                        <span class="text-[11px] text-ink-soft">
                                                            {or_dash(method)}
                                                        </span>
                                                        <span class="text-[11px] text-ink-soft">
                                                            {or_dash(refund_status)}
                                                        </span>
                                                    </span>
                                                    <span class="font-mono text-[10px] text-ink-faint">
                                                        {created}
                                                    </span>
                                                </li>
                                            }
                                        }).collect_view()}
                                    </ul>
                                }
                                .into_any()
                            }}
                        </section>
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
    fn refund_total_uses_approved_quantity_when_present() {
        let row = json!({
            "items": [
                { "quantityRequested": 2, "quantityApproved": 1, "unitRefundAmount": 50_000 },
                { "quantityRequested": 3, "unitRefundAmount": 10_000 }
            ]
        });
        // Duyệt 1 × 50k + chưa duyệt 3 × 10k.
        assert_eq!(refund_total(&row), 80_000.0);
    }

    #[test]
    fn refund_total_is_zero_without_items() {
        assert_eq!(refund_total(&json!({})), 0.0);
        assert_eq!(refund_total(&json!({ "items": [] })), 0.0);
    }

    #[test]
    fn refundable_status_matches_backend_handler() {
        // process_refund: INSPECTED | APPROVED. PENDING/CLOSED không hoàn tiếp.
        assert!(refundable_status("APPROVED"));
        assert!(refundable_status("INSPECTED"));
        for blocked in ["PENDING", "REJECTED", "REFUNDED", "CLOSED", "PICKED_UP"] {
            assert!(!refundable_status(blocked), "{blocked}");
        }
    }

    #[test]
    fn inspectable_status_matches_backend_handler() {
        for allowed in ["PICKED_UP", "RECEIVED", "IN_TRANSIT", "PICKUP_SCHEDULED"] {
            assert!(inspectable_status(allowed), "{allowed}");
        }
        for blocked in [
            "PENDING",
            "APPROVED",
            "INSPECTED",
            "REFUNDED",
            "CLOSED",
            "REJECTED",
        ] {
            assert!(!inspectable_status(blocked), "{blocked}");
        }
    }

    #[test]
    fn parse_money_accepts_vietnamese_grouping_and_rejects_negative() {
        assert_eq!(parse_money(""), Some(0.0));
        assert_eq!(parse_money("120000"), Some(120_000.0));
        assert_eq!(parse_money("120.000"), Some(120_000.0));
        assert_eq!(parse_money(" 1 500 "), Some(1_500.0));
        assert_eq!(parse_money("-5"), None);
        assert_eq!(parse_money("abc"), None);
    }

    #[test]
    fn approval_requires_price_only_for_refund_type() {
        assert!(approval_total_allowed("REFUND", 120_000.0));
        assert!(!approval_total_allowed("REFUND", 0.0));
        assert!(approval_total_allowed("EXCHANGE", 0.0));
    }

    #[test]
    fn build_approved_items_reads_drafts_with_fallback_and_validates() {
        let row = json!({
            "items": [
                { "id": "item-a", "quantityRequested": 2, "unitRefundAmount": 0.0 },
                { "id": "item-b", "quantityRequested": 1, "unitRefundAmount": 0.0 }
            ]
        });
        let mut drafts = initial_drafts(&row);
        drafts.insert(
            "item-a".to_string(),
            ("1".to_string(), "120.000".to_string()),
        );
        drafts.insert(
            "item-b".to_string(),
            ("1".to_string(), "30.000".to_string()),
        );
        let (items, total) = build_approved_items(&row, &drafts).expect("hợp lệ");
        assert_eq!(items[0]["quantityApproved"], 1);
        assert_eq!(items[0]["unitRefundAmount"], 120_000.0);
        assert_eq!(total, 150_000.0);

        let mut too_many = drafts.clone();
        too_many.insert("item-a".to_string(), ("5".to_string(), "1000".to_string()));
        assert!(build_approved_items(&row, &too_many).is_err());

        let mut bad_price = drafts.clone();
        bad_price.insert("item-a".to_string(), ("1".to_string(), "xyz".to_string()));
        assert!(build_approved_items(&row, &bad_price).is_err());
    }

    #[test]
    fn status_labels_cover_every_return_state() {
        for status in [
            "PENDING",
            "APPROVED",
            "REJECTED",
            "PICKUP_SCHEDULED",
            "PICKED_UP",
            "INSPECTED",
            "REFUNDED",
            "CLOSED",
        ] {
            // Mã lạ hiện nguyên văn, nên nhãn không bao giờ rỗng.
            assert!(!status_label(status).is_empty(), "{status}");
        }
    }

    #[test]
    fn return_type_label_defaults_to_refund_and_names_exchange() {
        assert_eq!(return_type_label("REFUND"), "Hoàn tiền".to_string());
        assert_eq!(return_type_label(""), "Hoàn tiền".to_string());
        assert_eq!(return_type_label("EXCHANGE"), "Đổi hàng".to_string());
        assert_eq!(return_type_label("OTHER"), "OTHER".to_string());
    }

    #[test]
    fn driver_options_reads_bare_array_and_data_envelope() {
        let bare = json!([
            { "id": "d-1", "name": "Nguyễn A", "phone": "0901", "vehicleAssigned": "51C-123" },
            { "id": "", "name": "Thiếu mã" }
        ]);
        let options = driver_options(&bare);
        assert_eq!(options.len(), 1);
        assert_eq!(options[0].0, "d-1".to_string());
        assert!(options[0].1.contains("Nguyễn A"));
        assert!(options[0].1.contains("51C-123"));

        let enveloped = json!({ "data": [{ "id": "d-2", "name": "", "phone": "0902" }] });
        let options = driver_options(&enveloped);
        assert_eq!(options.len(), 1);
        assert!(options[0].1.contains("0902"));
    }

    #[test]
    fn parse_coord_accepts_optional_finite_numbers() {
        assert_eq!(parse_coord(""), Some(None));
        assert_eq!(parse_coord(" 10.7763 "), Some(Some(10.7763)));
        assert_eq!(parse_coord("106.6664"), Some(Some(106.6664)));
        assert_eq!(parse_coord("abc"), None);
    }
}
