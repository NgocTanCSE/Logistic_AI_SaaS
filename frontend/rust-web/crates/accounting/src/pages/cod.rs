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

//! Đối soát phiếu thu hộ COD (`/cod`) — app Kế toán.
//!
//! Backend (`tenant_finance.rs`):
//! - `GET /finance/cod?limit=100` (`finance:read`) — danh sách phiếu kèm
//!   `driver.user.fullName`.
//! - `GET /finance/cod/{id}` (`finance:read`) — chi tiết phiếu.
//! - `POST /finance/cod` (`finance:reconcile`, app `fin`) — tạo phiếu
//!   `PENDING`, `driverId` bắt buộc, `totalCodCollected > 0`,
//!   `0 <= totalExpensesDeducted <= totalCodCollected`.
//! - `PATCH /logistics/finance/remittances/{id}/status` — `cod_status`:
//!   đòi `require_any_app(&["fin","tms"])` + `finance:reconcile` hoặc
//!   `finance:approve` (`tenant_finance.rs`), body `{ "status": "<next>" }`
//!   theo bảng `cod_transition`; nút hiện đúng theo quyền tài chính.
//! - `PATCH /finance/cod/{id}/submit` (`cod:submit`, app `fin`/`driver`) — body
//!   `{ submittedAmount }`; status đi ra `SUBMITTED` hoặc `DISPUTED` (lệch
//!   quá 1.000 ₫) và trả thêm `expectedAmount`/`variance`; chỉ từ `PENDING`,
//!   `SUBMITTED`, `DISPUTED`.
//! - `PATCH /finance/cod/{id}/approve|reject|settle` (`finance:approve`, app
//!   `fin`) — `APPROVED`/`REJECTED`/`SETTLED`.
//! - `PATCH /finance/cod/{id}/reconcile` (`finance:reconcile`, app `fin`) —
//!   `RECONCILED`.
//!
//! Luật chuyển trạng thái (`cod_transition`): `PENDING` → `SUBMITTED` /
//! `DISPUTED` / `APPROVED` / `REJECTED`; `SUBMITTED` → `DISPUTED` /
//! `APPROVED` / `REJECTED` / `RECONCILED`; `DISPUTED` → `SUBMITTED` /
//! `APPROVED` / `REJECTED` / `RECONCILED`; `RECONCILED` → `APPROVED` /
//! `SETTLED`; `APPROVED` → `SETTLED`. Nút trên dòng chỉ hiện khi trạng thái
//! đích hợp lệ và phiên có đúng quyền handler đòi.
//!
//! Trang `/cod` cũng gồm hai khối liên quan:
//! - "Đối soát sao kê" (`POST /logistics/finance/reconcile`, gác
//!   `finance:reconcile` — xem `pages::reconcile`).
//! - "Cảnh báo SOS liên quan tài chính" (`GET /logistics/finance/sos`,
//!   `PATCH .../sos/{id}/resolve`, gác `sos:manage` — xem `pages::fin_sos`).

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use shared::api::{self, ApiError};
use shared::auth::{self, Portal};
use shared::format::{format_currency, format_datetime};
use ui::{
    Button, ButtonSize, ButtonVariant, DefinitionList, Drawer, EmptyState, ErrorState, Input,
    LoadingRows, PageBar, Panel, PartialBanner, Select, StatusChip, StatusTone,
};

use crate::pages::fin_sos::FinanceSosPanel;
use crate::pages::reconcile::ReconcilePanel;

fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| value.as_array())
        .cloned()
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

fn error_message(err: ApiError) -> String {
    if matches!(err, ApiError::Forbidden) {
        "Tài khoản không có quyền thực hiện thao tác này.".to_string()
    } else {
        err.message()
    }
}

fn cod_status_label(status: &str) -> String {
    match status {
        "PENDING" => "Chờ xử lý".to_string(),
        "SUBMITTED" => "Tài xế đã nộp".to_string(),
        "DISPUTED" => "Lệch tiền, cần đối soát".to_string(),
        "APPROVED" => "Đã duyệt".to_string(),
        "REJECTED" => "Từ chối".to_string(),
        "RECONCILED" => "Đã đối soát".to_string(),
        "SETTLED" => "Đã quyết toán".to_string(),
        "" => "—".to_string(),
        other => shared::format::code_label(other),
    }
}

fn status_tone(status: &str) -> StatusTone {
    match status {
        "APPROVED" | "SETTLED" => StatusTone::Success,
        "REJECTED" => StatusTone::Danger,
        "DISPUTED" => StatusTone::Danger,
        "RECONCILED" | "SUBMITTED" => StatusTone::Info,
        _ => StatusTone::Warning,
    }
}

fn can_submit() -> bool {
    auth::current(Portal::Accounting).is_some_and(|s| s.allows("cod:submit"))
}

fn can_approve() -> bool {
    auth::current(Portal::Accounting).is_some_and(|s| s.allows("finance:approve"))
}

fn can_reconcile() -> bool {
    auth::current(Portal::Accounting).is_some_and(|s| s.allows("finance:reconcile"))
}

/// `PATCH /logistics/finance/remittances/{id}/status` (`cod_status`) đòi
/// `any_app(fin,tms)` + `finance:reconcile` hoặc `finance:approve`.
fn can_set_cod_status() -> bool {
    let Some(s) = auth::current(Portal::Accounting) else {
        return false;
    };
    if !s.allows("finance:reconcile") && !s.allows("finance:approve") {
        return false;
    }
    match s.role.as_str() {
        "SUPER_ADMIN" => true,
        _ => {
            if s.apps.is_empty() {
                true
            } else {
                s.can_enter("fin") || s.can_enter("tms")
            }
        }
    }
}

/// Các trạng thái đích hợp lệ của `cod_status` từ `current` — đúng bảng
/// `cod_transition` (`tenant_finance.rs:374-385`), gồm cả `DISPUTED → SUBMITTED`
/// (UI rút gọn của `transition_allowed` ở trên không liệt kê nhưng BE cho phép).
fn cod_status_targets(current: &str) -> &'static [(&'static str, &'static str)] {
    match current {
        "PENDING" => &[
            ("SUBMITTED", "Tài xế đã nộp"),
            ("DISPUTED", "Lệch tiền, cần đối soát"),
            ("APPROVED", "Đã duyệt"),
            ("REJECTED", "Từ chối"),
        ],
        "SUBMITTED" => &[
            ("DISPUTED", "Lệch tiền, cần đối soát"),
            ("APPROVED", "Đã duyệt"),
            ("REJECTED", "Từ chối"),
            ("RECONCILED", "Đã đối soát"),
        ],
        "DISPUTED" => &[
            ("SUBMITTED", "Tài xế đã nộp"),
            ("APPROVED", "Đã duyệt"),
            ("REJECTED", "Từ chối"),
            ("RECONCILED", "Đã đối soát"),
        ],
        "RECONCILED" => &[("APPROVED", "Đã duyệt"), ("SETTLED", "Đã quyết toán")],
        "APPROVED" => &[("SETTLED", "Đã quyết toán")],
        _ => &[],
    }
}

/// Các trạng thái `cod_submit` chấp nhận đầu vào (`COD_SUBMITTABLE_STATUSES`).
fn can_submit_status(status: &str) -> bool {
    matches!(status, "PENDING" | "SUBMITTED" | "DISPUTED")
}

/// Trạng thái đích của `approve`/`reject`/`reconcile`/`settle` có đến được từ
/// `current` không — đúng bảng `cod_transition` của BE.
fn transition_allowed(current: &str, next: &str) -> bool {
    let targets: &[&str] = match current {
        "PENDING" => &["SUBMITTED", "DISPUTED", "APPROVED", "REJECTED"],
        "SUBMITTED" | "DISPUTED" => &["DISPUTED", "APPROVED", "REJECTED", "RECONCILED"],
        "RECONCILED" => &["APPROVED", "SETTLED"],
        "APPROVED" => &["SETTLED"],
        _ => &[],
    };
    targets.contains(&next)
}

fn driver_name(row: &Value) -> String {
    let nested = row
        .get("driver")
        .and_then(|driver| driver.get("user"))
        .and_then(|user| user.get("fullName"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if nested.is_empty() {
        let direct = row
            .get("driver")
            .and_then(|driver| driver.get("fullName"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if direct.is_empty() {
            text_of(row, "driverId")
        } else {
            direct
        }
    } else {
        nested
    }
}

fn short_id(id: &str) -> String {
    if id.len() > 8 {
        format!("#{}", &id[..8])
    } else {
        id.to_string()
    }
}

/// Phân tích số tiền > 0; `required` đổi thông điệp khi để trống.
fn parse_amount(
    raw: &str,
    label: &str,
    positive: bool,
    required: bool,
) -> Result<Option<f64>, String> {
    let trimmed = raw.trim().replace(['.', ','], "");
    if trimmed.is_empty() {
        if required {
            return Err(format!("{label} là bắt buộc."));
        }
        return Ok(None);
    }
    let value = trimmed
        .parse::<f64>()
        .map_err(|_| format!("{label} phải là số."))?;
    if !value.is_finite() {
        return Err(format!("{label} phải là số."));
    }
    if positive && value <= 0.0 {
        return Err(format!("{label} phải lớn hơn 0."));
    }
    if !positive && value < 0.0 {
        return Err(format!("{label} không được âm."));
    }
    Ok(Some(value))
}

// ---------------------------------------------------------------------------
// Drawer tạo phiếu COD: POST /finance/cod
// ---------------------------------------------------------------------------

#[component]
fn CreateCodDrawer(
    open: Signal<bool>,
    on_close: Callback<()>,
    on_created: Callback<()>,
) -> impl IntoView {
    let (drivers, set_drivers) = signal(vec![("".to_string(), "Chọn tài xế".to_string())]);
    let (drivers_error, set_drivers_error) = signal(false);
    let (driver, set_driver) = signal(String::new());
    let (collected, set_collected) = signal(String::new());
    let (deducted, set_deducted) = signal(String::new());
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    Effect::new(move |_| {
        if !open.get() {
            return;
        }
        set_driver.set(String::new());
        set_collected.set(String::new());
        set_deducted.set(String::new());
        set_form_error.set(None);
        set_saving.set(false);
        spawn_local(async move {
            let mut options = vec![("".to_string(), "Chọn tài xế".to_string())];
            // `GET /drivers` đòi `trips:read` (tenant_fleet.rs::list_drivers);
            // kế toán có `trips:read` nên gọi được. Nếu lỗi/tắt quyền thì không
            // chặn form: người dùng vẫn nhập được mã tài xế thủ công.
            match api::get(Portal::Accounting, "/drivers").await {
                Ok(value) => {
                    for row in rows_of(&value) {
                        let id = text_of(&row, "id");
                        if id.is_empty() {
                            continue;
                        }
                        let name = {
                            let name = text_of(&row, "name");
                            if name.is_empty() {
                                text_of(&row, "fullName")
                            } else {
                                name
                            }
                        };
                        let status = text_of(&row, "status");
                        let label = match (name.is_empty(), status.is_empty()) {
                            (false, false) => format!("{name} · {status}"),
                            (false, true) => name,
                            (true, false) => format!("{id} · {status}"),
                            (true, true) => id.clone(),
                        };
                        options.push((id, label));
                    }
                    set_drivers_error.set(options.len() <= 1);
                }
                Err(_) => set_drivers_error.set(true),
            }
            set_drivers.set(options);
        });
    });

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let driver_value = driver.get_untracked().trim().to_string();
        if driver_value.is_empty() {
            set_form_error.set(Some("Chọn tài xế.".to_string()));
            return;
        }
        let collected_value =
            match parse_amount(&collected.get_untracked(), "Tổng COD đã thu", true, true) {
                Ok(value) => value.unwrap_or(0.0),
                Err(message) => {
                    set_form_error.set(Some(message));
                    return;
                }
            };
        let deducted_value =
            match parse_amount(&deducted.get_untracked(), "Chi phí đã trừ", false, false) {
                Ok(value) => value.unwrap_or(0.0),
                Err(message) => {
                    set_form_error.set(Some(message));
                    return;
                }
            };
        if deducted_value > collected_value {
            set_form_error.set(Some("Chi phí trừ không được vượt quá COD thu.".to_string()));
            return;
        }
        let body = json!({
            "driverId": driver_value,
            "totalCodCollected": collected_value,
            "totalExpensesDeducted": deducted_value,
        });
        set_saving.set(true);
        set_form_error.set(None);
        spawn_local(async move {
            match api::post(Portal::Accounting, "/finance/cod", &body).await {
                Ok(_) => {
                    set_saving.set(false);
                    on_created.run(());
                }
                Err(err) => {
                    set_saving.set(false);
                    set_form_error.set(Some(error_message(err)));
                }
            }
        });
    });

    view! {
        <Drawer open=open title="Tạo phiếu COD" on_close=on_close>
            <form class="flex flex-col gap-3" on:submit=move |event| {
                event.prevent_default();
                submit.run(());
            }>
                <Select
                    id="cod-create-driver"
                    label="Tài xế"
                    value=driver.get()
                    options=drivers.get()
                    disabled=saving.get()
                    on_change=Callback::new(move |value| {
                        set_driver.set(value);
                        set_form_error.set(None);
                    })
                />
                {move || (drivers_error.get() || driver.get().trim().is_empty()).then(|| view! {
                    <Input
                        id="cod-create-driver-id"
                        label="Hoặc nhập mã tài xế thủ công"
                        value=driver.get()
                        placeholder="Mã tài xế"
                        disabled=saving.get()
                        on_input=Callback::new(move |value| {
                            set_driver.set(value);
                            set_form_error.set(None);
                        })
                    />
                })}
                {move || drivers_error.get().then(|| view! {
                    <p class="text-[11px] text-ink-faint">
                        "Không tải được danh sách tài xế — nhập mã tài xế nếu đã biết."
                    </p>
                })}
                <Input
                    id="cod-create-collected"
                    label="Tổng COD đã thu (₫)"
                    value=collected.get()
                    placeholder="1500000"
                    disabled=saving.get()
                    on_input=Callback::new(move |value| set_collected.set(value))
                />
                <Input
                    id="cod-create-deducted"
                    label="Chi phí đã trừ (₫, tuỳ chọn)"
                    value=deducted.get()
                    placeholder="0"
                    disabled=saving.get()
                    on_input=Callback::new(move |value| set_deducted.set(value))
                />
                <p class="text-[11px] text-ink-faint">
                    "Phiếu tạo mới ở trạng thái Chờ xử lý. Chi phí trừ không được vượt quá COD thu."
                </p>
                {move || form_error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}
                <div class="mt-2 flex items-center justify-end gap-2">
                    <Button variant=ButtonVariant::Secondary on_click=on_close>
                        "Huỷ"
                    </Button>
                    <Button variant=ButtonVariant::Primary button_type="submit" disabled=saving.get()>
                        {move || if saving.get() { "Đang tạo…" } else { "Tạo phiếu" }}
                    </Button>
                </div>
            </form>
        </Drawer>
    }
}

// ---------------------------------------------------------------------------
// Drawer chi tiết + nộp tiền: GET /finance/cod/{id}, PATCH .../submit
// ---------------------------------------------------------------------------

#[component]
fn CodDetailDrawer(
    cod_id: String,
    open: Signal<bool>,
    reload_token: Signal<u32>,
    on_close: Callback<()>,
    on_changed: Callback<String>,
) -> impl IntoView {
    let (detail, set_detail) = signal(None::<Value>);
    let (loading, set_loading) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (busy, set_busy) = signal(false);
    let (action_error, set_action_error) = signal(None::<String>);
    let (action_notice, set_action_notice) = signal(None::<String>);
    let (local_reload, set_local_reload) = signal(0_u32);
    let (submit_amount, set_submit_amount) = signal(String::new());
    let (next_status, set_next_status) = signal(String::new());

    Effect::new(move |_| {
        let _ = reload_token.get();
        let _ = local_reload.get();
        if !open.get() {
            return;
        }
        let id = cod_id.clone();
        if id.is_empty() {
            return;
        }
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Accounting, &format!("/finance/cod/{id}")).await {
                Ok(value) if open.get_untracked() => {
                    let expected = value
                        .get("totalCodCollected")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0)
                        - value
                            .get("totalExpensesDeducted")
                            .and_then(Value::as_f64)
                            .unwrap_or(0.0);
                    set_submit_amount.set(if expected > 0.0 {
                        format!("{}", expected.round() as i64)
                    } else {
                        String::new()
                    });
                    set_next_status.set(String::new());
                    set_detail.set(Some(value));
                    set_loading.set(false);
                }
                Ok(_) => set_loading.set(false),
                Err(err) if open.get_untracked() => {
                    set_error.set(Some(error_message(err)));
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
            set_action_error.set(None);
            set_action_notice.set(None);
            set_next_status.set(String::new());
        }
    });

    let close_drawer = Callback::new(move |_: ()| {
        set_detail.set(None);
        on_close.run(());
    });

    let retry = Callback::new(move |_: ()| set_local_reload.update(|value| *value += 1));

    let submit_remit = Callback::new(move |_: ()| {
        if busy.get_untracked() {
            return;
        }
        let Some(current) = detail.get_untracked() else {
            return;
        };
        let id = text_of(&current, "id");
        if id.is_empty() {
            set_action_error.set(Some("Thiếu mã phiếu COD.".to_string()));
            return;
        }
        let amount =
            match parse_amount(&submit_amount.get_untracked(), "Số tiền đã nộp", true, true)
            {
                Ok(value) => value.unwrap_or(0.0),
                Err(message) => {
                    set_action_error.set(Some(message));
                    return;
                }
            };
        set_busy.set(true);
        set_action_error.set(None);
        set_action_notice.set(None);
        spawn_local(async move {
            match api::patch(
                Portal::Accounting,
                &format!("/finance/cod/{id}/submit"),
                &json!({ "submittedAmount": amount }),
            )
            .await
            {
                Ok(value) => {
                    let next = text_of(&value, "status");
                    let expected = value.get("expectedAmount").and_then(Value::as_f64);
                    let variance = value.get("variance").and_then(Value::as_f64);
                    let message = match (next.as_str(), variance) {
                        ("DISPUTED", Some(variance)) => format!(
                            "Đã ghi nộp {} nhưng lệch {} so với {} cần nộp — phiếu chuyển sang cần đối soát.",
                            format_currency(amount),
                            format_currency(variance),
                            expected
                                .map(format_currency)
                                .unwrap_or_else(|| "—".to_string()),
                        ),
                        _ => format!("Đã ghi nộp {} cho phiếu COD.", format_currency(amount)),
                    };
                    set_action_notice.set(Some(message.clone()));
                    set_busy.set(false);
                    set_local_reload.update(|value| *value += 1);
                    on_changed.run(message);
                }
                Err(err) => {
                    set_busy.set(false);
                    set_action_error.set(Some(error_message(err)));
                }
            }
        });
    });

    let change_status = Callback::new(move |_: ()| {
        if busy.get_untracked() {
            return;
        }
        let Some(current) = detail.get_untracked() else {
            return;
        };
        let id = text_of(&current, "id");
        if id.is_empty() {
            set_action_error.set(Some("Thiếu mã phiếu COD.".to_string()));
            return;
        }
        let next = next_status.get_untracked().trim().to_string();
        let current_status = text_of(&current, "status");
        if next.is_empty() {
            set_action_error.set(Some("Chọn trạng thái đích.".to_string()));
            return;
        }
        // Kiểm tại client đúng bảng `cod_transition` để không gửi yêu cầu chắc
        // chắn bị BE trả 400; trạng thái đích cũng chỉ lấy từ bảng này.
        if next != current_status
            && !cod_status_targets(&current_status)
                .iter()
                .any(|(value, _)| *value == next)
        {
            set_action_error.set(Some(format!(
                "Không chuyển quyết toán từ {current_status} sang {next}."
            )));
            return;
        }
        set_busy.set(true);
        set_action_error.set(None);
        set_action_notice.set(None);
        spawn_local(async move {
            match api::patch(
                Portal::Accounting,
                &format!("/logistics/finance/remittances/{id}/status"),
                &json!({ "status": next }),
            )
            .await
            {
                Ok(value) => {
                    let applied = text_of(&value, "status");
                    let label = cod_status_label(if applied.is_empty() { &next } else { &applied });
                    let message = format!("Đã chuyển phiếu COD sang {label}.");
                    set_action_notice.set(Some(message.clone()));
                    set_busy.set(false);
                    set_local_reload.update(|value| *value += 1);
                    on_changed.run(message);
                }
                Err(err) => {
                    set_busy.set(false);
                    set_action_error.set(Some(error_message(err)));
                }
            }
        });
    });

    view! {
        <Drawer open=open title="Chi tiết phiếu COD" on_close=close_drawer>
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
                            title="Chưa có dữ liệu phiếu COD"
                            description="Chọn một phiếu trong danh sách rồi bấm Chi tiết."
                        />
                    }
                    .into_any();
                };
                let id = text_of(&value, "id");
                let status = text_of(&value, "status");
                let status_for_select = status.clone();
                let collected = number_of(&value, "totalCodCollected");
                let deducted = number_of(&value, "totalExpensesDeducted");
                let remitted = number_of(&value, "amountRemitted");
                let expected = collected - deducted;
                let partner = driver_name(&value);
                let created = text_of(&value, "createdAt");
                let updated = text_of(&value, "updatedAt");
                let qr = text_of(&value, "qrCodeToken");
                let may_submit = can_submit() && can_submit_status(&status);
                let fields = vec![
                    ("Mã phiếu".to_string(), short_id(&id)),
                    ("Trạng thái".to_string(), cod_status_label(&status)),
                    ("Tài xế".to_string(), partner),
                    (
                        "Tổng COD đã thu".to_string(),
                        format_currency(collected),
                    ),
                    (
                        "Chi phí đã trừ".to_string(),
                        format_currency(deducted),
                    ),
                    ("Cần nộp".to_string(), format_currency(expected)),
                    (
                        "Đã nộp".to_string(),
                        format_currency(remitted),
                    ),
                    (
                        "Lúc tạo".to_string(),
                        if created.is_empty() {
                            "—".to_string()
                        } else {
                            format_datetime(&created)
                        },
                    ),
                    (
                        "Cập nhật".to_string(),
                        if updated.is_empty() {
                            "—".to_string()
                        } else {
                            format_datetime(&updated)
                        },
                    ),
                ];
                view! {
                    <div class="space-y-4">
                        {move || action_error.get().map(|message| view! {
                            <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                        })}
                        {move || action_notice.get().map(|message| view! {
                            <PartialBanner tone=StatusTone::Success>{message}</PartialBanner>
                        })}
                        <div class="flex items-center justify-between gap-2">
                            <span class="text-[11px] font-semibold uppercase tracking-[0.14em] text-ink-faint">
                                "Thông tin phiếu thu"
                            </span>
                            <StatusChip tone=status_tone(&status)>
                                {cod_status_label(&status)}
                            </StatusChip>
                        </div>
                        <DefinitionList items=fields />
                        {(!qr.is_empty()).then(|| view! {
                            <p class="text-[11px] text-ink-soft">
                                "Mã QR: "
                                <span class="font-mono text-ink">{qr}</span>
                            </p>
                        })}
                        {may_submit.then(|| view! {
                            <div class="space-y-2 border-t border-line pt-3">
                                <Input
                                    id="cod-submit-amount"
                                    label="Số tiền đã nộp (₫)"
                                    value=submit_amount.get()
                                    placeholder="0"
                                    disabled=busy.get()
                                    on_input=Callback::new(move |value| set_submit_amount.set(value))
                                />
                                <p class="text-[11px] text-ink-faint">
                                    "Số tiền lệch quá 1.000 ₫ so với số cần nộp sẽ chuyển phiếu sang cần đối soát."
                                </p>
                                <div class="flex items-center justify-end">
                                    <Button
                                        size=ButtonSize::Sm
                                        variant=ButtonVariant::Primary
                                        disabled=busy.get()
                                        on_click=submit_remit
                                    >
                                        {move || if busy.get() { "Đang ghi…" } else { "Ghi nộp tiền" }}
                                    </Button>
                                </div>
                            </div>
                        })}
                        {move || {
                            let targets: Vec<(String, String)> = cod_status_targets(&status_for_select)
                                .iter()
                                .map(|(value, label)| ((*value).to_string(), (*label).to_string()))
                                .collect();
                            let may_change = can_set_cod_status();
                            if targets.is_empty() {
                                return ().into_any();
                            }
                            if !may_change {
                                return view! {
                                    <div class="space-y-1 border-t border-line pt-3">
                                        <p class="text-[11px] text-ink-faint">
                                            "Chuyển trạng thái quyết toán cần quyền finance:reconcile hoặc finance:approve."
                                        </p>
                                    </div>
                                }.into_any();
                            }
                            let options = std::iter::once(("".to_string(), "Chọn trạng thái mới".to_string()))
                                .chain(targets)
                                .collect::<Vec<_>>();
                            view! {
                                <div class="space-y-2 border-t border-line pt-3">
                                    <Select
                                        id="cod-next-status"
                                        label="Chuyển trạng thái quyết toán"
                                        value=next_status.get()
                                        options=options
                                        disabled=busy.get()
                                        on_change=Callback::new(move |value| {
                                            set_next_status.set(value);
                                            set_action_error.set(None);
                                        })
                                    />
                                    <p class="text-[11px] text-ink-faint">
                                        "Chỉ hiện các trạng thái đích hợp lệ theo luật chuyển trạng thái của backend."
                                    </p>
                                    <div class="flex items-center justify-end">
                                        <Button
                                            size=ButtonSize::Sm
                                            variant=ButtonVariant::Secondary
                                            disabled=busy.get() || next_status.get().trim().is_empty()
                                            on_click=change_status
                                        >
                                            {move || if busy.get() { "Đang chuyển…" } else { "Chuyển trạng thái" }}
                                        </Button>
                                    </div>
                                </div>
                            }.into_any()
                        }}
                    </div>
                }
                .into_any()
            }}
        </Drawer>
    }
}

// ---------------------------------------------------------------------------
// Một dòng phiếu COD
// ---------------------------------------------------------------------------

#[component]
fn CodRow(item: Value, on_done: Callback<()>, on_detail: Callback<String>) -> impl IntoView {
    let id = text_of(&item, "id");
    let status = text_of(&item, "status");
    let (error, set_error) = signal(None::<String>);
    let (busy, set_busy) = signal(false);

    let action_for = |action: &'static str| {
        let id = id.clone();
        Callback::new(move |_: ()| {
            if id.is_empty() || busy.get_untracked() {
                return;
            }
            set_busy.set(true);
            set_error.set(None);
            let path = format!("/finance/cod/{id}/{action}");
            spawn_local(async move {
                match api::patch(Portal::Accounting, &path, &json!({})).await {
                    Ok(_) => on_done.run(()),
                    Err(err) => set_error.set(Some(error_message(err))),
                }
                set_busy.set(false);
            });
        })
    };
    let approve = action_for("approve");
    let reconcile = action_for("reconcile");
    let reject = action_for("reject");
    let settle = action_for("settle");

    // Quyền thật của handler: duyệt/từ chối/quyết toán đòi `finance:approve`,
    // đối soát đòi `finance:reconcile` (`tenant_finance.rs`). Nộp tiền tài xế
    // được ở drawer chi tiết khi có `cod:submit`.
    let may_approve = can_approve();
    let may_reconcile = can_reconcile();
    let can_approve_action = may_approve && transition_allowed(&status, "APPROVED");
    let can_reject_action = may_approve && transition_allowed(&status, "REJECTED");
    let can_settle_action = may_approve && transition_allowed(&status, "SETTLED");
    let can_reconcile_action = may_reconcile && transition_allowed(&status, "RECONCILED");
    let partner = driver_name(&item);
    let collected = number_of(&item, "totalCodCollected");
    let deducted = number_of(&item, "totalExpensesDeducted");
    let remitted = number_of(&item, "amountRemitted");
    let created = text_of(&item, "createdAt");
    let id_detail = id.clone();

    view! {
        <li class="space-y-2 py-3">
            <div class="flex flex-wrap items-center justify-between gap-3">
                <span class="flex items-center gap-2">
                    <StatusChip tone=status_tone(&status)>{cod_status_label(&status)}</StatusChip>
                    <span class="font-mono text-[11px] text-ink">{short_id(&id)}</span>
                    <span class="text-[12px] text-ink-soft">{partner}</span>
                </span>
                <span class="tabular-nums text-[13px] font-semibold text-ink">
                    {format_currency(collected)}
                </span>
            </div>
            <div class="flex flex-wrap items-center justify-between gap-2">
                <span class="tabular-nums text-[11px] text-ink-faint">
                    {format!(
                        "{} · trừ {} · đã nộp {}",
                        if created.is_empty() { "—".to_string() } else { format_datetime(&created) },
                        format_currency(deducted),
                        format_currency(remitted),
                    )}
                </span>
                <div class="flex flex-wrap gap-1.5">
                    <Button
                        size=ButtonSize::Sm
                        variant=ButtonVariant::Secondary
                        on_click=Callback::new(move |_: ()| on_detail.run(id_detail.clone()))
                    >
                        "Chi tiết"
                    </Button>
                    {can_reconcile_action.then(|| view! {
                        <Button size=ButtonSize::Sm variant=ButtonVariant::Secondary disabled=busy.get() on_click=reconcile>
                            "Đối soát"
                        </Button>
                    })}
                    {can_approve_action.then(|| view! {
                        <Button size=ButtonSize::Sm variant=ButtonVariant::Primary disabled=busy.get() on_click=approve>
                            "Duyệt"
                        </Button>
                    })}
                    {can_settle_action.then(|| view! {
                        <Button
                            size=ButtonSize::Sm
                            variant=ButtonVariant::Primary
                            disabled=busy.get()
                            on_click=settle
                        >
                            "Quyết toán"
                        </Button>
                    })}
                    {can_reject_action.then(|| view! {
                        <Button size=ButtonSize::Sm variant=ButtonVariant::Danger disabled=busy.get() on_click=reject>
                            "Từ chối"
                        </Button>
                    })}
                </div>
            </div>
            {move || error.get().map(|message| view! {
                <span class="text-[11px] text-danger">{message}</span>
            })}
        </li>
    }
}

// ---------------------------------------------------------------------------
// Trang /cod
// ---------------------------------------------------------------------------

#[component]
pub fn CodBoard() -> impl IntoView {
    let (items, set_items) = signal(None::<Vec<Value>>);
    let (error, set_error) = signal(None::<String>);
    let (loading, set_loading) = signal(true);
    let (reload, set_reload) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (action_error, set_action_error) = signal(None::<String>);
    let (create_open, set_create_open) = signal(false);
    let (detail_open, set_detail_open) = signal(false);
    let (detail_id, set_detail_id) = signal(String::new());
    let (detail_token, set_detail_token) = signal(0_u32);

    let may_reconcile = can_reconcile();

    Effect::new(move |_| {
        let _ = reload.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Accounting, "/finance/cod?limit=100").await {
                Ok(value) => {
                    set_items.set(Some(rows_of(&value)));
                    set_error.set(None);
                }
                Err(err) => {
                    set_error.set(Some(error_message(err)));
                    set_items.set(None);
                }
            }
            set_loading.set(false);
        });
    });

    let bump = Callback::new(move |_: ()| {
        set_detail_token.update(|value| *value += 1);
        set_reload.update(|value| *value += 1);
    });

    let refresh_with = Callback::new(move |message: String| {
        if !message.is_empty() {
            set_notice.set(Some(message));
        }
        set_detail_token.update(|value| *value += 1);
        set_reload.update(|value| *value += 1);
    });

    let open_detail = Callback::new(move |id: String| {
        if id.is_empty() {
            return;
        }
        set_notice.set(None);
        set_action_error.set(None);
        set_detail_id.set(id);
        set_detail_open.set(true);
    });

    view! {
        <section class="py-2">
            <PageBar
                eyebrow="01 · KẾ TOÁN · COD"
                title="Đối soát tiền thu hộ"
                description="Phiếu thu COD chờ duyệt, đã nộp và cần đối soát."
                actions=view! {
                    {may_reconcile.then(|| view! {
                        <Button
                            variant=ButtonVariant::Primary
                            on_click=Callback::new(move |_: ()| {
                                set_notice.set(None);
                                set_action_error.set(None);
                                set_create_open.set(true);
                            })
                        >
                            "Tạo phiếu COD"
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

                <Panel index="01" label="HÀNG CHỜ" title="Phiếu thu">
                    {move || {
                        if loading.get() {
                            return view! { <LoadingRows columns=4 rows=4 /> }.into_any();
                        }
                        if let Some(message) = error.get() {
                            let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));
                            return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                        }
                        let Some(rows) = items.get() else {
                            return view! {
                                <PartialBanner tone=StatusTone::Info>"Chưa tải được phiếu thu."</PartialBanner>
                            }.into_any();
                        };
                        if rows.is_empty() {
                            return view! {
                                <EmptyState
                                    title="Chưa có phiếu thu COD nào"
                                    description="Phiếu xuất hiện khi tài xế khai nộp hoặc kế toán tạo tay."
                                />
                            }.into_any();
                        }
                        view! {
                            <ul class="divide-y divide-line border-y border-line">
                                {rows.into_iter().map(|item| view! {
                                    <CodRow item=item on_done=bump on_detail=open_detail />
                                }).collect_view()}
                            </ul>
                        }.into_any()
                    }}
                </Panel>

                <ReconcilePanel />
                <FinanceSosPanel />
            </div>

            <CreateCodDrawer
                open=Signal::derive(move || create_open.get())
                on_close=Callback::new(move |_: ()| set_create_open.set(false))
                on_created=Callback::new(move |_: ()| {
                    set_create_open.set(false);
                    set_notice.set(Some("Đã tạo phiếu COD.".to_string()));
                    set_reload.update(|value| *value += 1);
                })
            />

            <CodDetailDrawer
                cod_id=detail_id.get()
                open=Signal::derive(move || detail_open.get())
                reload_token=Signal::derive(move || detail_token.get())
                on_close=Callback::new(move |_: ()| set_detail_open.set(false))
                on_changed=refresh_with
            />
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transitions_match_backend_table() {
        assert!(transition_allowed("PENDING", "APPROVED"));
        assert!(transition_allowed("PENDING", "REJECTED"));
        assert!(!transition_allowed("PENDING", "SETTLED"));
        assert!(transition_allowed("SUBMITTED", "RECONCILED"));
        assert!(transition_allowed("SUBMITTED", "APPROVED"));
        assert!(!transition_allowed("SUBMITTED", "SETTLED"));
        assert!(transition_allowed("RECONCILED", "SETTLED"));
        assert!(transition_allowed("RECONCILED", "APPROVED"));
        assert!(transition_allowed("APPROVED", "SETTLED"));
        assert!(!transition_allowed("REJECTED", "SETTLED"));
        assert!(!transition_allowed("SETTLED", "APPROVED"));
    }

    #[test]
    fn cod_status_targets_match_backend_transition_table() {
        let has = |from: &str, to: &str| cod_status_targets(from).iter().any(|(v, _)| *v == to);
        for from in ["PENDING", "SUBMITTED", "DISPUTED", "APPROVED", "RECONCILED"] {
            assert!(!cod_status_targets(from).is_empty(), "{from}");
        }
        assert!(has("PENDING", "SUBMITTED"));
        assert!(has("PENDING", "DISPUTED"));
        assert!(has("PENDING", "APPROVED"));
        assert!(has("PENDING", "REJECTED"));
        assert!(!has("PENDING", "RECONCILED"));
        assert!(!has("PENDING", "SETTLED"));
        assert!(has("SUBMITTED", "DISPUTED"));
        assert!(has("SUBMITTED", "APPROVED"));
        assert!(has("SUBMITTED", "REJECTED"));
        assert!(has("SUBMITTED", "RECONCILED"));
        assert!(!has("SUBMITTED", "SETTLED"));
        assert!(has("DISPUTED", "SUBMITTED"));
        assert!(has("DISPUTED", "RECONCILED"));
        assert!(has("RECONCILED", "APPROVED"));
        assert!(has("RECONCILED", "SETTLED"));
        assert!(has("APPROVED", "SETTLED"));
        assert!(cod_status_targets("REJECTED").is_empty());
        assert!(cod_status_targets("SETTLED").is_empty());
    }

    #[test]
    fn submittable_statuses_match_backend() {
        for status in ["PENDING", "SUBMITTED", "DISPUTED"] {
            assert!(can_submit_status(status), "{status}");
        }
        for status in ["APPROVED", "REJECTED", "RECONCILED", "SETTLED", ""] {
            assert!(!can_submit_status(status), "{status}");
        }
    }

    #[test]
    fn status_labels_cover_cod_states() {
        for status in [
            "PENDING",
            "SUBMITTED",
            "DISPUTED",
            "APPROVED",
            "REJECTED",
            "RECONCILED",
            "SETTLED",
            "",
            "UNKNOWN",
        ] {
            assert!(!cod_status_label(status).is_empty(), "{status}");
        }
        assert_eq!(status_tone("SETTLED"), StatusTone::Success);
        assert_eq!(status_tone("DISPUTED"), StatusTone::Danger);
    }

    #[test]
    fn amount_parsing_validates_bounds() {
        assert_eq!(
            parse_amount("1500000", "COD", true, true),
            Ok(Some(1_500_000.0))
        );
        assert_eq!(
            parse_amount("1.500.000", "COD", true, true),
            Ok(Some(1_500_000.0))
        );
        assert_eq!(parse_amount("", "Chi phí", false, false), Ok(None));
        assert!(parse_amount("", "COD", true, true).is_err());
        assert!(parse_amount("0", "COD", true, true).is_err());
        assert!(parse_amount("-5", "Chi phí", false, false).is_err());
        assert!(parse_amount("abc", "COD", true, true).is_err());
    }
}
