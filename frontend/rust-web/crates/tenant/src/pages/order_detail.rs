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

//! Chế độ: ĐỌC + LÀM — chi tiết một đơn: dòng bản ghi (`KeyValueStrip`),
//! ba vùng ĐỌC (Dòng hàng / Hành trình / Thông tin), nút chuyển trạng thái
//! (LÀM) trên action rail của `PageBar`.
//!
//! Backend trả object đầy đủ (`GET /orders/track/{code}`) gồm dòng hàng và sự
//! kiện tracking. Trang này đọc đúng object đó, không dựng lại từ danh sách.
//! Thêm các năng lực sẵn của BE: sửa đơn (`PATCH /orders/{id}`), huỷ
//! (`POST /orders/{id}/cancel`), đổi lịch giao (`PATCH /orders/{id}/reschedule`),
//! giao một phần (`POST /orders/{id}/partial`), SLA, vị trí hiện tại, tracking
//! và phiếu trả hàng của đơn.

use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::use_location;
use serde_json::{json, Value};

use crate::pages::orders::{is_cancellable, local_input_to_rfc3339, next_status};
use crate::pages::returns::{
    refund_total as return_refund_total, return_type_label, status_label as return_status_label,
    status_tone as return_status_tone,
};
use shared::api::{self, ApiError};
use shared::auth::Portal;
use shared::format::{format_currency, format_datetime};
use ui::{
    order_status_label, order_status_tone, Button, ButtonSize, ButtonVariant, Column, DataTable,
    DefinitionList, Drawer, EmptyState, ErrorState, Input, KeyValueStrip, LoadingRows, PageBar,
    Panel, PartialBanner, Select, StatusChip, StatusTone, Textarea, Timeline, TimelineItem,
};

fn text(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn money(row: &Value, key: &str) -> String {
    format_currency(row.get(key).and_then(Value::as_f64).unwrap_or(0.0))
}

fn number(row: &Value, key: &str) -> f64 {
    row.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

fn number_input(row: &Value, key: &str) -> String {
    match row.get(key).and_then(Value::as_f64) {
        Some(value) if value.is_finite() => format!("{}", value.round() as i64),
        _ => String::new(),
    }
}

fn array_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| value.as_array().cloned())
        .unwrap_or_default()
}

fn parse_amount(raw: &str) -> Option<f64> {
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

fn item_options(row: &Value) -> Vec<(String, String)> {
    row.get("items")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let product_id = text(item, "productId");
                    if product_id.is_empty() {
                        return None;
                    }
                    let product = item.get("product").cloned().unwrap_or(Value::Null);
                    let name = text(&product, "name");
                    let sku = text(&product, "sku");
                    let quantity = item.get("quantity").and_then(Value::as_i64).unwrap_or(0);
                    let label = if sku.is_empty() {
                        format!("{name} · ×{quantity}")
                    } else {
                        format!("{name} · {sku} · ×{quantity}")
                    };
                    Some((product_id, label))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn item_quantity(row: &Value, product_id: &str) -> i64 {
    row.get("items")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .find(|item| text(item, "productId") == product_id)
                .and_then(|item| item.get("quantity"))
                .and_then(Value::as_i64)
                .unwrap_or(0)
        })
        .unwrap_or(0)
}

fn reason_options(reasons: &Vec<Value>) -> Vec<(String, String)> {
    let mut options = vec![("".to_string(), "— Không chọn lý do —".to_string())];
    for reason in reasons {
        let id = text(reason, "id");
        if id.is_empty() {
            continue;
        }
        let name = text(reason, "name");
        options.push((
            id,
            if name.is_empty() {
                "Lý do".to_string()
            } else {
                name
            },
        ));
    }
    options
}

#[component]
pub fn OrderDetail() -> impl IntoView {
    let location = use_location();
    let (order, set_order) = signal(Value::Null);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (notice, set_notice) = signal(None::<String>);
    let (action_error, set_action_error) = signal(None::<String>);

    let (sla, set_sla) = signal(None::<Value>);
    let (sla_loading, set_sla_loading) = signal(false);
    let (sla_error, set_sla_error) = signal(None::<String>);

    let (live, set_live) = signal(None::<Value>);
    let (live_loading, set_live_loading) = signal(false);
    let (live_error, set_live_error) = signal(None::<String>);

    let (events, set_events) = signal(Vec::<Value>::new());
    let (events_loading, set_events_loading) = signal(false);
    let (events_error, set_events_error) = signal(None::<String>);

    let (returns, set_returns) = signal(Vec::<Value>::new());
    let (returns_loading, set_returns_loading) = signal(false);
    let (returns_error, set_returns_error) = signal(None::<String>);

    let (reasons, set_reasons) = signal(Vec::<Value>::new());
    let (reasons_error, set_reasons_error) = signal(None::<String>);

    // Quyền ghi đơn (`orders:create`) và quyền trả hàng (`returns:*`).
    let can_write =
        shared::auth::current(Portal::Tenant).is_some_and(|s| s.allows("orders:create"));
    let can_read_returns =
        shared::auth::current(Portal::Tenant).is_some_and(|s| s.allows("returns:read"));
    let can_create_return =
        shared::auth::current(Portal::Tenant).is_some_and(|s| s.allows("returns:create"));

    // Form sửa đơn.
    let (edit_open, set_edit_open) = signal(false);
    let (e_name, set_e_name) = signal(String::new());
    let (e_phone, set_e_phone) = signal(String::new());
    let (e_address, set_e_address) = signal(String::new());
    let (e_cod, set_e_cod) = signal(String::new());
    let (e_fee, set_e_fee) = signal(String::new());
    let (e_notes, set_e_notes) = signal(String::new());

    // Form đổi lịch giao.
    let (reschedule_open, set_reschedule_open) = signal(false);
    let (rs_at, set_rs_at) = signal(String::new());
    let (rs_reason, set_rs_reason) = signal(String::new());

    // Form giao một phần.
    let (partial_open, set_partial_open) = signal(false);
    let (partial_note, set_partial_note) = signal(String::new());

    // Form tạo yêu cầu trả hàng.
    let (return_open, set_return_open) = signal(false);
    let (rr_product, set_rr_product) = signal(String::new());
    let (rr_quantity, set_rr_quantity) = signal("1".to_string());
    let (rr_reason, set_rr_reason) = signal(String::new());
    let (rr_reason_note, set_rr_reason_note) = signal(String::new());
    let (rr_type, set_rr_type) = signal("REFUND".to_string());

    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    let reload = move || {
        let code = location
            .pathname
            .get_untracked()
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_string();
        set_loading.set(true);
        set_error.set(None);
        set_sla_loading.set(true);
        set_sla_error.set(None);
        set_sla.set(None);
        set_live_loading.set(true);
        set_live_error.set(None);
        set_live.set(None);
        set_events_loading.set(true);
        set_events_error.set(None);
        set_events.set(Vec::new());
        set_returns_loading.set(can_read_returns);
        set_returns_error.set(None);
        set_returns.set(Vec::new());
        set_reasons_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Tenant, &format!("/orders/track/{code}")).await {
                Ok(value) => {
                    let id = text(&value, "id");
                    let fallback_events = value
                        .get("events")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    set_order.set(value);
                    set_loading.set(false);

                    match api::get(Portal::Tenant, &format!("/orders/{code}/sla")).await {
                        Ok(sla_value) => {
                            set_sla.set(Some(sla_value));
                            set_sla_loading.set(false);
                        }
                        Err(err) => {
                            set_sla_error.set(Some(err.message()));
                            set_sla_loading.set(false);
                        }
                    }

                    match api::get(Portal::Tenant, &format!("/orders/{code}/live")).await {
                        Ok(live_value) => {
                            set_live.set(Some(live_value));
                            set_live_loading.set(false);
                        }
                        Err(err) => {
                            set_live_error.set(Some(err.message()));
                            set_live_loading.set(false);
                        }
                    }

                    if id.is_empty() {
                        set_events.set(fallback_events);
                        set_events_loading.set(false);
                    } else {
                        match api::get(Portal::Tenant, &format!("/orders/{id}/tracking")).await {
                            Ok(value) => {
                                let list = array_of(&value);
                                if list.is_empty() && !fallback_events.is_empty() {
                                    set_events.set(fallback_events);
                                } else {
                                    set_events.set(list);
                                }
                                set_events_loading.set(false);
                            }
                            Err(err) => {
                                if !fallback_events.is_empty() {
                                    set_events.set(fallback_events);
                                    set_events_loading.set(false);
                                } else {
                                    set_events_error.set(Some(err.message()));
                                    set_events_loading.set(false);
                                }
                            }
                        }
                    }

                    if can_read_returns {
                        match api::get(Portal::Tenant, "/return-reasons").await {
                            Ok(value) => set_reasons.set(array_of(&value)),
                            Err(err) => set_reasons_error.set(Some(err.message())),
                        }
                        if id.is_empty() {
                            set_returns_loading.set(false);
                        } else {
                            match api::get(Portal::Tenant, &format!("/orders/{id}/return-requests"))
                                .await
                            {
                                Ok(value) => {
                                    set_returns.set(array_of(&value));
                                    set_returns_loading.set(false);
                                }
                                Err(err) => {
                                    set_returns_error.set(Some(err.message()));
                                    set_returns_loading.set(false);
                                }
                            }
                        }
                    }
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_loading.set(false);
                    set_sla_loading.set(false);
                    set_live_loading.set(false);
                    set_events_loading.set(false);
                    set_returns_loading.set(false);
                }
            }
        });
    };
    reload();
    let retry = Callback::new(move |_| reload());

    let advance = move |id: String, target: &'static str| {
        set_action_error.set(None);
        set_notice.set(None);
        spawn_local(async move {
            let body = json!({ "status": target });
            match api::post(Portal::Tenant, &format!("/orders/{id}/status"), &body).await {
                Ok(_) => {
                    set_notice.set(Some("Đã chuyển trạng thái đơn.".to_string()));
                    reload();
                }
                Err(ApiError::NotFound(_)) => {
                    set_action_error.set(Some("Không tìm thấy đơn để cập nhật.".to_string()))
                }
                Err(err) => set_action_error.set(Some(err.message())),
            }
        });
    };

    let cancel = move |id: String| {
        set_action_error.set(None);
        set_notice.set(None);
        spawn_local(async move {
            let body = json!({});
            match api::post(Portal::Tenant, &format!("/orders/{id}/cancel"), &body).await {
                Ok(_) => {
                    set_notice.set(Some("Đã huỷ đơn.".to_string()));
                    reload();
                }
                Err(ApiError::NotFound(_)) => {
                    set_action_error.set(Some("Không tìm thấy đơn để huỷ.".to_string()))
                }
                Err(err) => set_action_error.set(Some(err.message())),
            }
        });
    };

    let open_edit = Callback::new(move |_: ()| {
        let current = order.get_untracked();
        set_e_name.set(text(&current, "recipientName"));
        set_e_phone.set(text(&current, "recipientPhone"));
        set_e_address.set(text(&current, "recipientAddress"));
        set_e_cod.set(number_input(&current, "codAmount"));
        set_e_fee.set(number_input(&current, "shippingFee"));
        set_e_notes.set(text(&current, "notes"));
        set_form_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        set_edit_open.set(true);
    });

    let open_reschedule = Callback::new(move |_: ()| {
        let current = order.get_untracked();
        let promised = text(&current, "estimatedDeliveryDate");
        let prefill = if promised.len() >= 16 {
            promised
                .get(0..16)
                .map(|value| value.replace(' ', "T"))
                .unwrap_or_default()
        } else {
            String::new()
        };
        set_rs_at.set(prefill);
        set_rs_reason.set(String::new());
        set_form_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        set_reschedule_open.set(true);
    });

    let open_partial = Callback::new(move |_: ()| {
        set_partial_note.set(String::new());
        set_form_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        set_partial_open.set(true);
    });

    let open_return = Callback::new(move |_: ()| {
        let current = order.get_untracked();
        let first = item_options(&current)
            .into_iter()
            .next()
            .map(|(product_id, _)| product_id)
            .unwrap_or_default();
        set_rr_product.set(first);
        set_rr_quantity.set("1".to_string());
        set_rr_reason.set(String::new());
        set_rr_reason_note.set(String::new());
        set_rr_type.set("REFUND".to_string());
        set_form_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        set_return_open.set(true);
    });

    let save_edit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let current = order.get_untracked();
        let id = text(&current, "id");
        if id.is_empty() {
            set_form_error.set(Some("Thiếu mã đơn.".to_string()));
            return;
        }
        let recipient_name = e_name.get_untracked().trim().to_string();
        let recipient_phone = e_phone.get_untracked().trim().to_string();
        let recipient_address = e_address.get_untracked().trim().to_string();
        if recipient_name.is_empty() || recipient_phone.is_empty() || recipient_address.is_empty() {
            set_form_error.set(Some(
                "Tên, số điện thoại và địa chỉ người nhận là bắt buộc.".to_string(),
            ));
            return;
        }
        let Some(cod_amount) = parse_amount(&e_cod.get_untracked()) else {
            set_form_error.set(Some("COD không phải số hợp lệ.".to_string()));
            return;
        };
        let Some(shipping_fee) = parse_amount(&e_fee.get_untracked()) else {
            set_form_error.set(Some("Phí vận chuyển không phải số hợp lệ.".to_string()));
            return;
        };
        let notes = e_notes.get_untracked();
        let body = json!({
            "recipientName": recipient_name,
            "recipientPhone": recipient_phone,
            "recipientAddress": recipient_address,
            "codAmount": cod_amount,
            "shippingFee": shipping_fee,
            "notes": notes,
        });
        set_saving.set(true);
        set_form_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            match api::patch(Portal::Tenant, &format!("/orders/{id}"), &body).await {
                Ok(_) => {
                    set_edit_open.set(false);
                    set_notice.set(Some("Đã cập nhật đơn hàng.".to_string()));
                    reload();
                }
                Err(err) => set_form_error.set(Some(err.message())),
            }
            set_saving.set(false);
        });
    });

    let save_reschedule = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let current = order.get_untracked();
        let id = text(&current, "id");
        if id.is_empty() {
            set_form_error.set(Some("Thiếu mã đơn.".to_string()));
            return;
        }
        let Some(promised_at) = local_input_to_rfc3339(&rs_at.get_untracked()) else {
            set_form_error.set(Some("Chọn ngày giờ giao hợp lệ.".to_string()));
            return;
        };
        let reason = rs_reason.get_untracked().trim().to_string();
        let mut body = json!({ "promisedAt": promised_at });
        if !reason.is_empty() {
            body["reason"] = Value::String(reason);
        }
        set_saving.set(true);
        set_form_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            match api::patch(Portal::Tenant, &format!("/orders/{id}/reschedule"), &body).await {
                Ok(_) => {
                    set_reschedule_open.set(false);
                    set_notice.set(Some("Đã đổi lịch giao.".to_string()));
                    reload();
                }
                Err(err) => set_form_error.set(Some(err.message())),
            }
            set_saving.set(false);
        });
    });

    let save_partial = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let current = order.get_untracked();
        let id = text(&current, "id");
        if id.is_empty() {
            set_form_error.set(Some("Thiếu mã đơn.".to_string()));
            return;
        }
        let note = partial_note.get_untracked().trim().to_string();
        if note.is_empty() {
            set_form_error.set(Some("Nhập ghi chú giao một phần trước.".to_string()));
            return;
        }
        let body = json!({ "note": note });
        set_saving.set(true);
        set_form_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            match api::post(Portal::Tenant, &format!("/orders/{id}/partial"), &body).await {
                Ok(_) => {
                    set_partial_open.set(false);
                    set_notice.set(Some("Đã ghi nhận giao một phần.".to_string()));
                    reload();
                }
                Err(err) => set_form_error.set(Some(err.message())),
            }
            set_saving.set(false);
        });
    });

    let save_return = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let current = order.get_untracked();
        let id = text(&current, "id");
        if id.is_empty() {
            set_form_error.set(Some("Thiếu mã đơn.".to_string()));
            return;
        }
        let product_id = rr_product.get_untracked();
        if product_id.is_empty() {
            set_form_error.set(Some("Chọn một sản phẩm trong đơn để trả.".to_string()));
            return;
        }
        let max_quantity = item_quantity(&current, &product_id);
        let Ok(quantity) = rr_quantity.get_untracked().trim().parse::<i64>() else {
            set_form_error.set(Some("Số lượng trả phải là số nguyên.".to_string()));
            return;
        };
        if quantity < 1 || quantity > max_quantity {
            set_form_error.set(Some(format!("Số lượng trả phải từ 1 đến {max_quantity}.")));
            return;
        }
        let reason_id = rr_reason.get_untracked();
        let reason_note = rr_reason_note.get_untracked().trim().to_string();
        let return_type = rr_type.get_untracked();
        let mut body = json!({
            "returnType": return_type,
            "items": [{ "productId": product_id, "quantity": quantity }],
        });
        if !reason_id.is_empty() {
            body["reasonId"] = Value::String(reason_id);
        }
        if !reason_note.is_empty() {
            body["reasonNote"] = Value::String(reason_note);
        }
        set_saving.set(true);
        set_form_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            match api::post(
                Portal::Tenant,
                &format!("/orders/{id}/return-requests"),
                &body,
            )
            .await
            {
                Ok(value) => {
                    let code = text(&value, "returnCode");
                    set_return_open.set(false);
                    if code.is_empty() {
                        set_notice.set(Some("Đã tạo yêu cầu trả hàng.".to_string()));
                    } else {
                        set_notice.set(Some(format!("Đã tạo yêu cầu trả hàng {code}.")));
                    }
                    reload();
                }
                Err(err) => set_form_error.set(Some(err.message())),
            }
            set_saving.set(false);
        });
    });

    view! {
        <section class="py-2">
            {move || {
                if loading.get() {
                    return view! {
                        <div class="mt-4 space-y-3">
                            <div class="h-3 w-40 rounded-sm bg-surface-alt"></div>
                            <div class="h-8 w-72 rounded-sm bg-surface-alt"></div>
                            <div class="h-3 w-full rounded-sm bg-surface-alt"></div>
                        </div>
                    }
                    .into_any();
                }
                if let Some(message) = error.get() {
                    return view! {
                        <>
                            <PageBar
                                eyebrow="VẬN HÀNH · ĐƠN HÀNG"
                                title="Không tải được đơn"
                                description="Kiểm tra mã vận đơn hoặc thử lại."
                            />
                            <div class="mt-6 max-w-2xl">
                                <ErrorState message=message on_retry=retry />
                            </div>
                        </>
                    }
                    .into_any();
                }

                let row = order.get();
                let code = text(&row, "trackingCode");
                let status = text(&row, "status");
                let label = order_status_label(&status);
                let recipient = text(&row, "recipientName");
                let phone = text(&row, "recipientPhone");
                let address = text(&row, "recipientAddress");
                let created = format_datetime(&text(&row, "createdAt"));
                let cod = money(&row, "codAmount");
                let fee = money(&row, "shippingFee");
                let note = text(&row, "notes");
                let id = text(&row, "id");
                let items = row
                    .get("items")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();

                // State machine chuyển trạng thái — cùng luật với trang danh sách.
                let advance_target = next_status(&status);
                let can_cancel = is_cancellable(&status);
                let id_advance = id.clone();
                let id_cancel = id.clone();
                let actions = view! {
                    <div class="flex flex-wrap items-center gap-2">
                        {(can_write && advance_target.is_some()).then(|| {
                            let (target, action_label) = advance_target.unwrap();
                            view! {
                                <Button
                                    size=ButtonSize::Sm
                                    on_click=Callback::new(move |_| advance(id_advance.clone(), target))
                                >
                                    {action_label}
                                </Button>
                            }
                        })}
                        {(can_write && can_cancel).then(|| view! {
                            <Button
                                size=ButtonSize::Sm
                                variant=ButtonVariant::Danger
                                on_click=Callback::new(move |_| cancel(id_cancel.clone()))
                            >
                                "Huỷ đơn"
                            </Button>
                        })}
                        {can_write.then(|| view! {
                            <Button
                                size=ButtonSize::Sm
                                variant=ButtonVariant::Secondary
                                on_click=open_edit
                            >
                                "Sửa đơn"
                            </Button>
                        })}
                        {can_write.then(|| view! {
                            <Button
                                size=ButtonSize::Sm
                                variant=ButtonVariant::Secondary
                                on_click=open_reschedule
                            >
                                "Đổi lịch giao"
                            </Button>
                        })}
                        {can_write.then(|| view! {
                            <Button
                                size=ButtonSize::Sm
                                variant=ButtonVariant::Secondary
                                on_click=open_partial
                            >
                                "Giao một phần"
                            </Button>
                        })}
                    </div>
                }
                .into_any();

                view! {
                    <>
                        <PageBar
                            eyebrow="VẬN HÀNH · ĐƠN HÀNG"
                            title=code.clone()
                            description="Chi tiết đơn, dòng hàng và hành trình ghi nhận."
                            actions=actions
                        />
                        {move || notice.get().map(|message| view! {
                            <div class="mt-3">
                                <PartialBanner tone=StatusTone::Info>{message}</PartialBanner>
                            </div>
                        })}
                        {move || action_error.get().map(|message| view! {
                            <div class="mt-3">
                                <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                            </div>
                        })}
                        <KeyValueStrip
                            items=vec![
                                ("Mã vận đơn".to_string(), code),
                                ("Trạng thái".to_string(), label.to_string()),
                                ("Người nhận".to_string(), recipient.clone()),
                                ("COD".to_string(), cod.clone()),
                            ]
                        />

                        <div class="mt-6 grid gap-6 lg:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
                            <div class="space-y-6">
                                <Panel title="Dòng hàng" label="NỘI DUNG">
                                    {move || {
                                        if items.is_empty() {
                                            return view! {
                                                <EmptyState
                                                    title="Đơn chưa có dòng hàng"
                                                    description="Dòng hàng xuất hiện khi đơn có nội dung."
                                                />
                                            }
                                            .into_any();
                                        }
                                        let columns = vec![
                                            Column::identity("Tên sản phẩm"),
                                            Column::from_sm("SKU"),
                                            Column::num("Số lượng"),
                                        ];
                                        let rows: Vec<Vec<ChildrenFn>> = items
                                            .iter()
                                            .map(|item| {
                                                let product =
                                                    item.get("product").cloned().unwrap_or(Value::Null);
                                                let name = text(&product, "name");
                                                let sku = text(&product, "sku");
                                                let quantity = item
                                                    .get("quantity")
                                                    .and_then(Value::as_i64)
                                                    .unwrap_or(0);
                                                vec![
                                                    std::sync::Arc::new(move || {
                                                        view! {
                                                            <span class="block truncate font-medium text-[12px] text-ink">
                                                                {name.clone()}
                                                            </span>
                                                        }
                                                        .into_any()
                                                    }) as ChildrenFn,
                                                    std::sync::Arc::new(move || {
                                                        view! {
                                                            <span class="block font-mono text-[11px] text-ink-faint">
                                                                {sku.clone()}
                                                            </span>
                                                        }
                                                        .into_any()
                                                    }) as ChildrenFn,
                                                    std::sync::Arc::new(move || {
                                                        view! {
                                                            <span class="block text-right tabular-nums text-[12px] text-ink">
                                                                {quantity}
                                                            </span>
                                                        }
                                                        .into_any()
                                                    }) as ChildrenFn,
                                                ]
                                            })
                                            .collect();
                                        view! { <DataTable columns=columns rows=rows /> }.into_any()
                                    }}
                                </Panel>

                                {can_read_returns.then(|| view! {
                                    <Panel title="Phiếu trả hàng của đơn" label="TRỢ HÀNG">
                                        {move || {
                                            if returns_loading.get() {
                                                return view! {
                                                    <LoadingRows columns=4 rows=3 />
                                                }
                                                .into_any();
                                            }
                                            if let Some(message) = returns_error.get() {
                                                return view! {
                                                    <ErrorState
                                                        message=message
                                                        on_retry=Callback::new(move |_| reload())
                                                    />
                                                }
                                                .into_any();
                                            }
                                            let list = returns.get();
                                            if list.is_empty() {
                                                return view! {
                                                    <EmptyState
                                                        title="Đơn chưa có phiếu trả hàng"
                                                        description="Phiếu trả xuất hiện ở đây sau khi được tạo."
                                                    />
                                                }
                                                .into_any();
                                            }
                                            view! {
                                                <ul class="divide-y divide-line">
                                                    {list.iter().map(|entry| {
                                                        let return_code = {
                                                            let value = text(entry, "returnCode");
                                                            if value.is_empty() {
                                                                text(entry, "id")
                                                            } else {
                                                                value
                                                            }
                                                        };
                                                        let status = text(entry, "status");
                                                        let type_label = return_type_label(&text(entry, "returnType"));
                                                        let total = return_refund_total(entry);
                                                        let created = format_datetime(&text(entry, "createdAt"));
                                                        let reason_note = text(entry, "reasonNote");
                                                        view! {
                                                            <li class="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1 py-3">
                                                                <span class="flex min-w-0 items-baseline gap-2">
                                                                    <span class="font-mono text-[12px] font-semibold text-ink">
                                                                        {return_code}
                                                                    </span>
                                                                    <span class="text-[11px] text-ink-soft">
                                                                        {type_label}
                                                                    </span>
                                                                </span>
                                                                <span class="flex items-baseline gap-3">
                                                                    <span class="tabular-nums text-[12px] text-ink">
                                                                        {if total > 0.0 {
                                                                            format_currency(total)
                                                                        } else {
                                                                            "—".to_string()
                                                                        }}
                                                                    </span>
                                                                    <StatusChip tone=return_status_tone(&status)>
                                                                        {return_status_label(&status)}
                                                                    </StatusChip>
                                                                </span>
                                                                <span class="flex min-w-full items-baseline justify-between gap-3 text-[11px] text-ink-faint">
                                                                    <span class="min-w-0 truncate">{reason_note}</span>
                                                                    <span class="font-mono text-[10px]">{created}</span>
                                                                </span>
                                                            </li>
                                                        }
                                                    }).collect_view()}
                                                </ul>
                                            }
                                            .into_any()
                                        }}
                                        {can_create_return.then(|| view! {
                                            <div class="mt-4 flex items-center justify-end">
                                                <Button
                                                    size=ButtonSize::Sm
                                                    variant=ButtonVariant::Secondary
                                                    on_click=open_return
                                                >
                                                    "Tạo yêu cầu trả hàng"
                                                </Button>
                                            </div>
                                        })}
                                    </Panel>
                                })}
                            </div>

                            <div class="space-y-6">
                                <Panel title="Hành trình" label="LUỒNG SỰ KIỆN">
                                    {move || {
                                        if events_loading.get() {
                                            return view! {
                                                <LoadingRows columns=2 rows=4 />
                                            }
                                            .into_any();
                                        }
                                        if let Some(message) = events_error.get() {
                                            return view! {
                                                <ErrorState
                                                    message=message
                                                    on_retry=Callback::new(move |_| reload())
                                                />
                                            }
                                            .into_any();
                                        }
                                        let list = events.get();
                                        if list.is_empty() {
                                            return view! {
                                                <EmptyState
                                                    title="Chưa có sự kiện tracking"
                                                    description="Sự kiện xuất hiện khi đơn bắt đầu di chuyển."
                                                />
                                            }
                                            .into_any();
                                        }
                                        let items: Vec<TimelineItem> = list
                                            .iter()
                                            .map(|event| {
                                                let event_status = text(event, "status");
                                                TimelineItem::new(
                                                    format_datetime(&text(event, "timestamp")),
                                                    text(event, "description"),
                                                    order_status_label(&event_status).to_string(),
                                                    order_status_tone(&event_status),
                                                )
                                            })
                                            .collect();
                                        view! { <Timeline items=items /> }.into_any()
                                    }}
                                </Panel>

                                <Panel title="SLA" label="HẶN GIAO">
                                    {move || {
                                        if sla_loading.get() {
                                            return view! {
                                                <LoadingRows columns=2 rows=2 />
                                            }
                                            .into_any();
                                        }
                                        if let Some(message) = sla_error.get() {
                                            return view! {
                                                <ErrorState
                                                    message=message
                                                    on_retry=Callback::new(move |_| reload())
                                                />
                                            }
                                            .into_any();
                                        }
                                        let Some(value) = sla.get() else {
                                            return view! {
                                                <EmptyState
                                                    title="Chưa có dữ liệu SLA"
                                                    description="SLA cần hẹn giao và thời điệm giao thật tế."
                                                />
                                            }
                                            .into_any();
                                        };
                                        let satisfied = value
                                            .get("satisfied")
                                            .and_then(Value::as_bool);
                                        let (badge_label, badge_tone) = match satisfied {
                                            Some(true) => ("Đạt SLA".to_string(), StatusTone::Success),
                                            Some(false) => ("Trễ hạn".to_string(), StatusTone::Danger),
                                            None => {
                                                ("Không đủ dữ liệu".to_string(), StatusTone::Neutral)
                                            }
                                        };
                                        let promised = text(&value, "promisedAt");
                                        let actual = text(&value, "actualAt");
                                        view! {
                                            <div class="space-y-3">
                                                <StatusChip tone=badge_tone>{badge_label}</StatusChip>
                                                <DefinitionList
                                                    items=vec![
                                                        (
                                                            "Hẹn giao".to_string(),
                                                            if promised.is_empty() {
                                                                "—".to_string()
                                                            } else {
                                                                format_datetime(&promised)
                                                            }
                                                        ),
                                                        (
                                                            "Giao thật tế".to_string(),
                                                            if actual.is_empty() {
                                                                "—".to_string()
                                                            } else {
                                                                format_datetime(&actual)
                                                            }
                                                        ),
                                                        (
                                                            "Kết luận".to_string(),
                                                            text(&value, "reason")
                                                        ),
                                                    ]
                                                />
                                            </div>
                                        }
                                        .into_any()
                                    }}
                                </Panel>

                                <Panel title="Vị trí hiện tại" label="THEO DÕI LIVE">
                                    {move || {
                                        if live_loading.get() {
                                            return view! {
                                                <LoadingRows columns=2 rows=3 />
                                            }
                                            .into_any();
                                        }
                                        if let Some(message) = live_error.get() {
                                            return view! {
                                                <ErrorState
                                                    message=message
                                                    on_retry=Callback::new(move |_| reload())
                                                />
                                            }
                                            .into_any();
                                        }
                                        let Some(value) = live.get() else {
                                            return view! {
                                                <EmptyState
                                                    title="Chưa có vị trí hiện tại"
                                                    description="Tài xế chưa cập nhật GPS hoặc đơn chưa được gán chuyến."
                                                />
                                            }
                                            .into_any();
                                        };
                                        let current =
                                            value.get("current").cloned().unwrap_or(Value::Null);
                                        let driver =
                                            value.get("driver").cloned().unwrap_or(Value::Null);
                                        let driver_id = text(&driver, "id");
                                        let driver_name = text(&driver, "name");
                                        let driver_phone = text(&driver, "phone");
                                        let driver_plate = text(&driver, "plate");
                                        let eta = text(&value, "eta");
                                        let has_live = !driver_id.is_empty()
                                            || !driver_name.is_empty()
                                            || !eta.is_empty();
                                        if !has_live {
                                            return view! {
                                                <EmptyState
                                                    title="Chưa có vị trí hiện tại"
                                                    description="Tài xế chưa cập nhật GPS hoặc đơn chưa được gán chuyến."
                                                />
                                            }
                                            .into_any();
                                        }
                                        let lat = number(&current, "lat");
                                        let lng = number(&current, "lng");
                                        let coords = if lat == 0.0 && lng == 0.0 {
                                            "—".to_string()
                                        } else {
                                            format!("{lat:.5}, {lng:.5}")
                                        };
                                        view! {
                                            <DefinitionList
                                                items=vec![
                                                    (
                                                        "Tài xế".to_string(),
                                                        if driver_name.is_empty() {
                                                            "—".to_string()
                                                        } else {
                                                            driver_name
                                                        }
                                                    ),
                                                    (
                                                        "Điện thoại".to_string(),
                                                        if driver_phone.is_empty() {
                                                            "—".to_string()
                                                        } else {
                                                            driver_phone
                                                        }
                                                    ),
                                                    (
                                                        "Biển số".to_string(),
                                                        if driver_plate.is_empty() {
                                                            "—".to_string()
                                                        } else {
                                                            driver_plate
                                                        }
                                                    ),
                                                    ("Toạ độ cuối".to_string(), coords),
                                                    (
                                                        "ETA".to_string(),
                                                        if eta.is_empty() {
                                                            "—".to_string()
                                                        } else {
                                                            format_datetime(&eta)
                                                        }
                                                    ),
                                                ]
                                            />
                                        }
                                        .into_any()
                                    }}
                                </Panel>

                                <Panel title="Thông tin" label="THÔNG TIN GHI NHẬN">
                                    <DefinitionList
                                        items=vec![
                                            ("Người nhận".to_string(), recipient),
                                            ("Điện thoại".to_string(), phone),
                                            ("Địa chỉ".to_string(), address),
                                            ("COD".to_string(), cod),
                                            ("Phí vận chuyển".to_string(), fee),
                                            ("Tạo lúc".to_string(), created),
                                            ("Ghi chú".to_string(), if note.is_empty() { "—".to_string() } else { note }),
                                        ]
                                    />
                                </Panel>
                            </div>
                        </div>
                    </>
                }
                .into_any()
            }}

            {move || {
                if !edit_open.get() {
                    return ().into_any();
                }
                let disable = saving.get();
                view! {
                    <Drawer
                        open=Signal::derive(move || edit_open.get())
                        title="Sửa đơn hàng"
                        on_close=Callback::new(move |_: ()| {
                            if !saving.get_untracked() {
                                set_edit_open.set(false);
                            }
                        })
                    >
                        <form class="flex flex-col gap-3" on:submit=move |event| {
                            event.prevent_default();
                            save_edit.run(());
                        }>
                            <Input
                                id="order-edit-name"
                                label="Tên người nhận"
                                value=e_name.get()
                                placeholder="Nguyễn Văn A"
                                disabled=disable
                                on_input=Callback::new(move |value| set_e_name.set(value))
                            />
                            <Input
                                id="order-edit-phone"
                                label="Số điện thoại"
                                value=e_phone.get()
                                placeholder="09xx xxx xxx"
                                disabled=disable
                                on_input=Callback::new(move |value| set_e_phone.set(value))
                            />
                            <Input
                                id="order-edit-address"
                                label="Địa chỉ giao"
                                value=e_address.get()
                                placeholder="Số nhà, đường, phường, quận, tỉnh"
                                disabled=disable
                                on_input=Callback::new(move |value| set_e_address.set(value))
                            />
                            <div class="grid gap-3 sm:grid-cols-2">
                                <Input
                                    id="order-edit-cod"
                                    label="COD (₫)"
                                    value=e_cod.get()
                                    placeholder="0"
                                    disabled=disable
                                    on_input=Callback::new(move |value| set_e_cod.set(value))
                                />
                                <Input
                                    id="order-edit-fee"
                                    label="Phí vận chuyển (₫)"
                                    value=e_fee.get()
                                    placeholder="0"
                                    disabled=disable
                                    on_input=Callback::new(move |value| set_e_fee.set(value))
                                />
                            </div>
                            <Textarea
                                id="order-edit-notes"
                                label="Ghi chú"
                                value=e_notes.get()
                                disabled=disable
                                on_input=Callback::new(move |value| set_e_notes.set(value))
                            />
                            {move || form_error.get().map(|message| view! {
                                <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                            })}
                            <div class="mt-2 flex items-center justify-end gap-2">
                                <Button
                                    variant=ButtonVariant::Secondary
                                    on_click=Callback::new(move |_: ()| {
                                        if !saving.get_untracked() {
                                            set_edit_open.set(false);
                                        }
                                    })
                                >
                                    "Huỷ"
                                </Button>
                                <Button
                                    variant=ButtonVariant::Primary
                                    disabled=saving.get_untracked()
                                    on_click=Callback::new(move |_: ()| save_edit.run(()))
                                >
                                    {move || if saving.get() { "Đang lưu…" } else { "Lưu thay đổi" }}
                                </Button>
                            </div>
                        </form>
                    </Drawer>
                }
                .into_any()
            }}

            {move || {
                if !reschedule_open.get() {
                    return ().into_any();
                }
                let disable = saving.get();
                view! {
                    <Drawer
                        open=Signal::derive(move || reschedule_open.get())
                        title="Đổi lịch giao"
                        on_close=Callback::new(move |_: ()| {
                            if !saving.get_untracked() {
                                set_reschedule_open.set(false);
                            }
                        })
                    >
                        <form class="flex flex-col gap-3" on:submit=move |event| {
                            event.prevent_default();
                            save_reschedule.run(());
                        }>
                            <p class="text-[12px] text-ink-soft">
                                "Chọn hẹn giao mới; backend ghi sự kiện vào hành trình đơn."
                            </p>
                            <Input
                                id="order-reschedule-at"
                                label="Ngày giờ giao mới"
                                type_="datetime-local"
                                value=rs_at.get()
                                placeholder="2026-12-20T09:30"
                                disabled=disable
                                on_input=Callback::new(move |value| set_rs_at.set(value))
                            />
                            <Input
                                id="order-reschedule-reason"
                                label="Lý do (tuỳ chọn)"
                                value=rs_reason.get()
                                placeholder="Khách hàng yêu cầu đổi giờ"
                                disabled=disable
                                on_input=Callback::new(move |value| set_rs_reason.set(value))
                            />
                            {move || form_error.get().map(|message| view! {
                                <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                            })}
                            <div class="mt-2 flex items-center justify-end gap-2">
                                <Button
                                    variant=ButtonVariant::Secondary
                                    on_click=Callback::new(move |_: ()| {
                                        if !saving.get_untracked() {
                                            set_reschedule_open.set(false);
                                        }
                                    })
                                >
                                    "Huỷ"
                                </Button>
                                <Button
                                    variant=ButtonVariant::Primary
                                    disabled=saving.get_untracked()
                                    on_click=Callback::new(move |_: ()| save_reschedule.run(()))
                                >
                                    {move || if saving.get() { "Đang lưu…" } else { "Xác nhận đổi lịch" }}
                                </Button>
                            </div>
                        </form>
                    </Drawer>
                }
                .into_any()
            }}

            {move || {
                if !partial_open.get() {
                    return ().into_any();
                }
                let disable = saving.get();
                view! {
                    <Drawer
                        open=Signal::derive(move || partial_open.get())
                        title="Giao một phần"
                        on_close=Callback::new(move |_: ()| {
                            if !saving.get_untracked() {
                                set_partial_open.set(false);
                            }
                        })
                    >
                        <form class="flex flex-col gap-3" on:submit=move |event| {
                            event.prevent_default();
                            save_partial.run(());
                        }>
                            <p class="text-[12px] text-ink-soft">
                                "Ghi nhận một phần đơn đã giao; nội dung ghi chú là bắt buộc."
                            </p>
                            <Textarea
                                id="order-partial-note"
                                label="Ghi chú giao một phần"
                                value=partial_note.get()
                                disabled=disable
                                on_input=Callback::new(move |value| set_partial_note.set(value))
                            />
                            {move || form_error.get().map(|message| view! {
                                <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                            })}
                            <div class="mt-2 flex items-center justify-end gap-2">
                                <Button
                                    variant=ButtonVariant::Secondary
                                    on_click=Callback::new(move |_: ()| {
                                        if !saving.get_untracked() {
                                            set_partial_open.set(false);
                                        }
                                    })
                                >
                                    "Huỷ"
                                </Button>
                                <Button
                                    variant=ButtonVariant::Primary
                                    disabled=saving.get_untracked()
                                    on_click=Callback::new(move |_: ()| save_partial.run(()))
                                >
                                    {move || if saving.get() { "Đang ghi…" } else { "Xác nhận giao một phần" }}
                                </Button>
                            </div>
                        </form>
                    </Drawer>
                }
                .into_any()
            }}

            {move || {
                if !return_open.get() {
                    return ().into_any();
                }
                let disable = saving.get();
                let row = order.get();
                let product_options = item_options(&row);
                let selected_product = rr_product.get();
                let max_quantity = item_quantity(&row, &selected_product);
                let reason_choices = reason_options(&reasons.get());
                let type_choices = vec![
                    ("REFUND".to_string(), "Hoàn tiền".to_string()),
                    ("EXCHANGE".to_string(), "Đổi hàng".to_string()),
                ];
                view! {
                    <Drawer
                        open=Signal::derive(move || return_open.get())
                        title="Tạo yêu cầu trả hàng"
                        on_close=Callback::new(move |_: ()| {
                            if !saving.get_untracked() {
                                set_return_open.set(false);
                            }
                        })
                    >
                        <form class="flex flex-col gap-3" on:submit=move |event| {
                            event.prevent_default();
                            save_return.run(());
                        }>
                            <Select
                                id="order-return-product"
                                label="Sản phẩm trong đơn"
                                value=rr_product.get()
                                options=product_options
                                disabled=disable
                                on_change=Callback::new(move |value| {
                                    set_rr_product.set(value);
                                    set_rr_quantity.set("1".to_string());
                                })
                            />
                            <Input
                                id="order-return-quantity"
                                label=format!("Số lượng trả (tối đa {max_quantity})")
                                type_="number"
                                value=rr_quantity.get()
                                placeholder="1"
                                disabled=disable
                                on_input=Callback::new(move |value| set_rr_quantity.set(value))
                            />
                            <Select
                                id="order-return-reason"
                                label="Lý do trả"
                                value=rr_reason.get()
                                options=reason_choices
                                disabled=disable
                                on_change=Callback::new(move |value| set_rr_reason.set(value))
                            />
                            {move || reasons_error.get().map(|message| view! {
                                <PartialBanner tone=StatusTone::Warning>
                                    {format!("Không tải được lý do trả: {message}")}
                                </PartialBanner>
                            })}
                            <Select
                                id="order-return-type"
                                label="Loại trả"
                                value=rr_type.get()
                                options=type_choices
                                disabled=disable
                                on_change=Callback::new(move |value| set_rr_type.set(value))
                            />
                            <Textarea
                                id="order-return-note"
                                label="Ghi chú"
                                value=rr_reason_note.get()
                                disabled=disable
                                on_input=Callback::new(move |value| set_rr_reason_note.set(value))
                            />
                            {move || form_error.get().map(|message| view! {
                                <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                            })}
                            <div class="mt-2 flex items-center justify-end gap-2">
                                <Button
                                    variant=ButtonVariant::Secondary
                                    on_click=Callback::new(move |_: ()| {
                                        if !saving.get_untracked() {
                                            set_return_open.set(false);
                                        }
                                    })
                                >
                                    "Huỷ"
                                </Button>
                                <Button
                                    variant=ButtonVariant::Primary
                                    disabled=saving.get_untracked()
                                    on_click=Callback::new(move |_: ()| save_return.run(()))
                                >
                                    {move || if saving.get() { "Đang tạo…" } else { "Tạo yêu cầu trả" }}
                                </Button>
                            </div>
                        </form>
                    </Drawer>
                }
                .into_any()
            }}
        </section>
    }
}
