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

//! Bảng giá gói dịch vụ (Super Admin) — chế độ ĐỌC + LÀM.
//!
//! `GET /admin/billing/plans` trả mảng gói đang bán kèm số tenant dùng. Mỗi
//! gói là một Panel danh nghĩa–giá trị để so sánh giới hạn, kèm hành động
//! sửa (`PUT /admin/billing/plans/{id}`) và xoá (`DELETE /admin/billing/plans/{id}`).
//!
//! Backend (`tenant_admin.rs`):
//! - `POST /admin/billing/plans` — tạo gói, `PlanBody`.
//! - `PUT /admin/billing/plans/{id}` — sửa toàn bộ trường của `PlanBody`
//!   (`name`, `code`, `priceMonthly`, `maxUsers`, `maxWarehouses`,
//!   `maxVehicles`, `featuresJson`), nên Drawer sửa gửi lại đủ mọi trường
//!   đã prefill (thiếu trường là BE đặt lại mặc định).
//! - `DELETE /admin/billing/plans/{id}` — xoá gói; BE chặn nếu còn tenant dùng
//!   (409 kèm lý do).
//!
//! Ghi gói đòi `SUPER_ADMIN` + app `platform` (`require_super_admin`), nên FE
//! gate theo `role == "SUPER_ADMIN"` (hoặc `plans:manage` cho tương lai).

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use shared::api;
use shared::auth::{self, Portal};
use shared::format::{format_currency, format_number};
use ui::{
    Button, ButtonSize, ButtonVariant, ConfirmDialog, Drawer, EmptyState, ErrorState, Input,
    LoadingRows, PageBar, Panel, PartialBanner, StatusChip, StatusTone,
};

fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| value.as_array().cloned())
        .unwrap_or_default()
}

fn number_of(row: &Value, key: &str) -> f64 {
    row.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

fn text_of(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Số trong form sửa: `priceMonthly` là số thực, giới hạn là số nguyên.
/// Định dạng gọn để điền lại đúng giá trị đang có, không thêm `.0` thừa.
fn num_input(row: &Value, key: &str) -> String {
    match row.get(key) {
        Some(Value::Number(number)) => {
            if let Some(int) = number.as_i64() {
                int.to_string()
            } else if let Some(float) = number.as_f64() {
                if float.fract() == 0.0 {
                    format!("{}", float as i64)
                } else {
                    float.to_string()
                }
            } else {
                String::new()
            }
        }
        Some(Value::String(text)) => text.clone(),
        _ => String::new(),
    }
}

fn can_edit_plan() -> bool {
    auth::current(Portal::Admin)
        .is_some_and(|session| session.role == "SUPER_ADMIN" || session.allows("plans:manage"))
}

/// Một gói: danh nghĩa–giá trị của giới hạn. "Đang bán" là chip duy nhất —
/// một điểm màu theo ý nghĩa trên trang. Khi có quyền sửa thì thêm hai nút
/// "Sửa"/"Xoá" ở chân Panel.
#[component]
fn PlanCard(
    row: Value,
    can_edit: bool,
    on_edit: Callback<Value>,
    on_delete: Callback<Value>,
) -> impl IntoView {
    let active = row
        .get("isActive")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let items = vec![
        (
            "Giá/tháng".to_string(),
            format_currency(number_of(&row, "priceMonthly")),
        ),
        (
            "Người dùng".to_string(),
            format_number(number_of(&row, "maxUsers")),
        ),
        (
            "Kho".to_string(),
            format_number(number_of(&row, "maxWarehouses")),
        ),
        (
            "Xe".to_string(),
            format_number(number_of(&row, "maxVehicles")),
        ),
        (
            "Tenant đang dùng".to_string(),
            format_number(number_of(&row, "tenantCount")),
        ),
        ("Mã".to_string(), text_of(&row, "code")),
    ];
    let edit_row = row.clone();
    let delete_row = row.clone();
    view! {
        <Panel title=format!("{} · {}", text_of(&row, "name"), text_of(&row, "code"))>
            <div class="mb-3">
                <StatusChip tone=if active { StatusTone::Success } else { StatusTone::Danger }>
                    {if active { "Đang bán" } else { "Ngừng bán" }}
                </StatusChip>
            </div>
            <ui::DefinitionList items=items />
            {can_edit.then(|| view! {
                <div class="mt-4 flex items-center justify-end gap-2 border-t border-line pt-3">
                    <Button
                        size=ButtonSize::Sm
                        variant=ButtonVariant::Secondary
                        on_click=Callback::new(move |_: ()| on_edit.run(edit_row.clone()))
                    >
                        "Sửa"
                    </Button>
                    <Button
                        size=ButtonSize::Sm
                        variant=ButtonVariant::Danger
                        on_click=Callback::new(move |_: ()| on_delete.run(delete_row.clone()))
                    >
                        "Xoá"
                    </Button>
                </div>
            })}
        </Panel>
    }
}

/// Kiểm và đọc giá trị form tạo/sửa gói thành body đúng `PlanBody`.
///
/// `price` cho phép bỏ trống (backend mặc định 0), giới hạn cho phép bỏ trống
/// (backend mặc định 10 người / 3 kho / 10 xe). `featuresJson` phải là chuỗi
/// JSON (object) — backend lưu nguyên chuỗi vào `features_json`.
fn build_plan_body(
    name: &str,
    code: &str,
    price: &str,
    max_users: &str,
    max_warehouses: &str,
    max_vehicles: &str,
    features_json: &str,
) -> Result<Value, String> {
    let plan_name = name.trim().to_string();
    let plan_code = code.trim().to_ascii_uppercase();
    if plan_name.is_empty() || plan_code.is_empty() {
        return Err("Tên và mã gói là bắt buộc.".to_string());
    }
    if !plan_code
        .chars()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
    {
        return Err("Mã gói chỉ gồm chữ in hoa, số và underscore.".to_string());
    }

    let mut body = json!({ "name": plan_name, "code": plan_code });

    let price_raw = price.trim().replace('.', "");
    if !price_raw.is_empty() {
        match price_raw.parse::<f64>() {
            Ok(value) if value.is_finite() && value >= 0.0 => body["priceMonthly"] = json!(value),
            _ => return Err("Giá/tháng phải là số không âm.".to_string()),
        }
    }

    for (key, raw) in [
        ("maxUsers", max_users),
        ("maxWarehouses", max_warehouses),
        ("maxVehicles", max_vehicles),
    ] {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        match raw.parse::<i64>() {
            Ok(value) if value > 0 => body[key] = json!(value),
            _ => return Err("Giới hạn người dùng, kho, xe phải là số nguyên dương.".to_string()),
        }
    }

    let features = features_json.trim();
    if !features.is_empty() {
        match serde_json::from_str::<Value>(features) {
            Ok(parsed) if parsed.is_object() => {
                body["featuresJson"] =
                    Value::String(serde_json::to_string(&parsed).unwrap_or_default());
            }
            Ok(_) => {
                return Err(
                    "Tính năng phải là một đối tượng JSON, ví dụ {\"wms\":true}.".to_string(),
                )
            }
            Err(_) => return Err("Tính năng không đúng định dạng JSON.".to_string()),
        }
    }

    Ok(body)
}

/// Form tạo gói dịch vụ.
///
/// `POST /admin/billing/plans` đã có handler, nhưng trang Bảng giá chỉ đọc nên
/// nền tảng không có cách nào bán thêm gói. Chỉ Super Admin vào được route này,
/// nên form không cần lọc quyền thêm.
#[component]
fn CreatePlan(on_created: Callback<()>) -> impl IntoView {
    let (name, set_name) = signal(String::new());
    let (code, set_code) = signal(String::new());
    let (price, set_price) = signal(String::new());
    let (max_users, set_max_users) = signal(String::new());
    let (max_warehouses, set_max_warehouses) = signal(String::new());
    let (max_vehicles, set_max_vehicles) = signal(String::new());
    let (features, set_features) = signal(String::new());
    let (busy, set_busy) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (notice, set_notice) = signal(None::<String>);

    let submit = Callback::new(move |_: ()| {
        if busy.get_untracked() {
            return;
        }
        let body = match build_plan_body(
            &name.get_untracked(),
            &code.get_untracked(),
            &price.get_untracked(),
            &max_users.get_untracked(),
            &max_warehouses.get_untracked(),
            &max_vehicles.get_untracked(),
            &features.get_untracked(),
        ) {
            Ok(body) => body,
            Err(message) => {
                set_error.set(Some(message));
                return;
            }
        };

        set_busy.set(true);
        set_error.set(None);
        set_notice.set(None);

        spawn_local(async move {
            match api::post(Portal::Admin, "/admin/billing/plans", &body).await {
                Ok(_) => {
                    set_notice.set(Some("Đã tạo gói dịch vụ.".to_string()));
                    set_name.set(String::new());
                    set_code.set(String::new());
                    set_price.set(String::new());
                    set_max_users.set(String::new());
                    set_max_warehouses.set(String::new());
                    set_max_vehicles.set(String::new());
                    set_features.set(String::new());
                    on_created.run(());
                }
                Err(err) => set_error.set(Some(err.message())),
            }
            set_busy.set(false);
        });
    });

    view! {
        <Panel title="Tạo gói" label="LÀM">
            <div class="sl-stagger grid gap-4 sm:grid-cols-2">
                <Input
                    id="plan-name"
                    label="Tên gói"
                    value=name.get()
                    placeholder="Doanh nghiệp"
                    disabled=busy.get_untracked()
                    on_input=Callback::new(move |value| set_name.set(value))
                />
                <Input
                    id="plan-code"
                    label="Mã gói"
                    value=code.get()
                    placeholder="BUSINESS"
                    disabled=busy.get_untracked()
                    on_input=Callback::new(move |value| set_code.set(value))
                />
                <Input
                    id="plan-price"
                    label="Giá/tháng (VND)"
                    value=price.get()
                    placeholder="0"
                    disabled=busy.get_untracked()
                    on_input=Callback::new(move |value| set_price.set(value))
                />
                <Input
                    id="plan-users"
                    label="Giới hạn người dùng"
                    value=max_users.get()
                    placeholder="10"
                    disabled=busy.get_untracked()
                    on_input=Callback::new(move |value| set_max_users.set(value))
                />
                <Input
                    id="plan-warehouses"
                    label="Giới hạn kho"
                    value=max_warehouses.get()
                    placeholder="3"
                    disabled=busy.get_untracked()
                    on_input=Callback::new(move |value| set_max_warehouses.set(value))
                />
                <Input
                    id="plan-vehicles"
                    label="Giới hạn xe"
                    value=max_vehicles.get()
                    placeholder="10"
                    disabled=busy.get_untracked()
                    on_input=Callback::new(move |value| set_max_vehicles.set(value))
                />
            </div>
            <div class="mt-4">
                <Input
                    id="plan-features"
                    label="Tính năng (JSON, tuỳ chọn)"
                    value=features.get()
                    placeholder="{\"wms\":true}"
                    disabled=busy.get_untracked()
                    on_input=Callback::new(move |value| set_features.set(value))
                />
            </div>
            <div class="mt-3 space-y-2">
                {move || error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}
                {move || notice.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Success>{message}</PartialBanner>
                })}
                <Button
                    variant=ButtonVariant::Primary
                    disabled=busy.get_untracked()
                    on_click=submit
                >
                    "Tạo gói"
                </Button>
            </div>
        </Panel>
    }
}

/// Drawer sửa gói: prefill toàn bộ trường hiện có, gửi `PUT /admin/billing/plans/{id}`.
#[component]
fn EditPlanDrawer(
    plan: Signal<Value>,
    open: Signal<bool>,
    on_close: Callback<()>,
    on_saved: Callback<String>,
) -> impl IntoView {
    let (name, set_name) = signal(String::new());
    let (code, set_code) = signal(String::new());
    let (price, set_price) = signal(String::new());
    let (max_users, set_max_users) = signal(String::new());
    let (max_warehouses, set_max_warehouses) = signal(String::new());
    let (max_vehicles, set_max_vehicles) = signal(String::new());
    let (features, set_features) = signal(String::new());
    let (busy, set_busy) = signal(false);
    let (error, set_error) = signal(None::<String>);

    Effect::new(move |_| {
        if !open.get() {
            return;
        }
        let current = plan.get_untracked();
        set_name.set(text_of(&current, "name"));
        set_code.set(text_of(&current, "code"));
        set_price.set(num_input(&current, "priceMonthly"));
        set_max_users.set(num_input(&current, "maxUsers"));
        set_max_warehouses.set(num_input(&current, "maxWarehouses"));
        set_max_vehicles.set(num_input(&current, "maxVehicles"));
        set_features.set(text_of(&current, "featuresJson"));
        set_error.set(None);
        set_busy.set(false);
    });

    let submit = Callback::new(move |_: ()| {
        if busy.get_untracked() {
            return;
        }
        let current = plan.get_untracked();
        let id = text_of(&current, "id");
        if id.is_empty() {
            set_error.set(Some("Thiếu mã gói.".to_string()));
            return;
        }
        let body = match build_plan_body(
            &name.get_untracked(),
            &code.get_untracked(),
            &price.get_untracked(),
            &max_users.get_untracked(),
            &max_warehouses.get_untracked(),
            &max_vehicles.get_untracked(),
            &features.get_untracked(),
        ) {
            Ok(body) => body,
            Err(message) => {
                set_error.set(Some(message));
                return;
            }
        };

        set_busy.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::put(Portal::Admin, &format!("/admin/billing/plans/{id}"), &body).await {
                Ok(_) => {
                    let label = text_of(&body, "code");
                    on_saved.run(if label.is_empty() {
                        "Đã lưu gói dịch vụ.".to_string()
                    } else {
                        format!("Đã lưu gói dịch vụ {label}.")
                    });
                }
                Err(err) => set_error.set(Some(err.message())),
            }
            set_busy.set(false);
        });
    });

    view! {
        <Drawer
            open=open
            title="Sửa gói dịch vụ"
            on_close=on_close
        >
            <form class="flex flex-col gap-3" on:submit=move |event| {
                event.prevent_default();
                submit.run(());
            }>
                <div class="grid gap-4 sm:grid-cols-2">
                    <Input
                        id="edit-plan-name"
                        label="Tên gói"
                        value=name.get()
                        placeholder="Doanh nghiệp"
                        disabled=busy.get()
                        on_input=Callback::new(move |value| set_name.set(value))
                    />
                    <Input
                        id="edit-plan-code"
                        label="Mã gói"
                        value=code.get()
                        placeholder="BUSINESS"
                        disabled=busy.get()
                        on_input=Callback::new(move |value| set_code.set(value))
                    />
                    <Input
                        id="edit-plan-price"
                        label="Giá/tháng (VND)"
                        value=price.get()
                        placeholder="0"
                        disabled=busy.get()
                        on_input=Callback::new(move |value| set_price.set(value))
                    />
                    <Input
                        id="edit-plan-users"
                        label="Giới hạn người dùng"
                        value=max_users.get()
                        placeholder="10"
                        disabled=busy.get()
                        on_input=Callback::new(move |value| set_max_users.set(value))
                    />
                    <Input
                        id="edit-plan-warehouses"
                        label="Giới hạn kho"
                        value=max_warehouses.get()
                        placeholder="3"
                        disabled=busy.get()
                        on_input=Callback::new(move |value| set_max_warehouses.set(value))
                    />
                    <Input
                        id="edit-plan-vehicles"
                        label="Giới hạn xe"
                        value=max_vehicles.get()
                        placeholder="10"
                        disabled=busy.get()
                        on_input=Callback::new(move |value| set_max_vehicles.set(value))
                    />
                </div>
                <Input
                    id="edit-plan-features"
                    label="Tính năng (JSON)"
                    value=features.get()
                    placeholder="{\"wms\":true}"
                    disabled=busy.get()
                    on_input=Callback::new(move |value| set_features.set(value))
                />
                {move || error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}
                <div class="mt-2 flex items-center justify-end gap-2">
                    <Button variant=ButtonVariant::Secondary on_click=on_close>
                        "Huỷ"
                    </Button>
                    <Button variant=ButtonVariant::Primary button_type="submit" disabled=busy.get()>
                        {move || if busy.get() { "Đang lưu…" } else { "Lưu gói" }}
                    </Button>
                </div>
            </form>
        </Drawer>
    }
}

#[component]
pub fn Pricing() -> impl IntoView {
    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (generation, set_generation) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (action_error, set_action_error) = signal(None::<String>);

    let may_edit = can_edit_plan();

    let (edit_open, set_edit_open) = signal(false);
    let (editing, set_editing) = signal(Value::Null);
    let (pending_delete, set_pending_delete) = signal(None::<Value>);
    let (deleting, set_deleting) = signal(false);

    let reload = move || {
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Admin, "/admin/billing/plans").await {
                Ok(value) => {
                    set_rows.set(rows_of(&value));
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_loading.set(false);
                }
            }
        });
    };
    // Nạp lại mỗi khi tạo/sửa/xoá gói xong: danh sách phải phản ánh dữ liệu thật.
    Effect::new(move |_| {
        let _ = generation.get();
        reload();
    });
    let retry = Callback::new(move |_| set_generation.update(|value| *value += 1));
    let refresh = Callback::new(move |_: ()| set_generation.update(|value| *value += 1));

    let open_edit = Callback::new(move |row: Value| {
        set_notice.set(None);
        set_action_error.set(None);
        set_editing.set(row);
        set_edit_open.set(true);
    });

    let ask_delete = Callback::new(move |row: Value| {
        set_notice.set(None);
        set_action_error.set(None);
        set_pending_delete.set(Some(row));
    });

    let confirm_delete = Callback::new(move |_: ()| {
        if deleting.get_untracked() {
            return;
        }
        let Some(row) = pending_delete.get_untracked() else {
            return;
        };
        let id = text_of(&row, "id");
        if id.is_empty() {
            set_pending_delete.set(None);
            set_action_error.set(Some("Gói thiếu mã nên không xoá được.".to_string()));
            return;
        }
        let label = text_of(&row, "code");
        set_deleting.set(true);
        set_action_error.set(None);
        spawn_local(async move {
            match api::del(Portal::Admin, &format!("/admin/billing/plans/{id}")).await {
                Ok(_) => {
                    set_pending_delete.set(None);
                    set_notice.set(Some(if label.is_empty() {
                        "Đã xoá gói dịch vụ.".to_string()
                    } else {
                        format!("Đã xoá gói dịch vụ {label}.")
                    }));
                    set_generation.update(|value| *value += 1);
                }
                Err(err) => {
                    set_pending_delete.set(None);
                    set_action_error.set(Some(format!("Không xoá được gói: {}", err.message())));
                }
            }
            set_deleting.set(false);
        });
    });

    view! {
        <section class="py-2">
            <PageBar
                eyebrow="NỀN TẢNG · GÓI DỊCH VỤ"
                title="Bảng giá"
                description="Các gói đang bán, giới hạn theo gói và số tenant đang dùng."
            />

            <div class="mt-4 max-w-3xl space-y-3">
                {move || notice.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Success>
                        <span class="flex-1">{message}</span>
                        <button
                            type="button"
                            class="text-ink-faint hover:text-ink"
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
                            class="text-ink-faint hover:text-ink"
                            aria-label="Đóng lỗi"
                            on:click=move |_| set_action_error.set(None)
                        >"×"</button>
                    </PartialBanner>
                })}

                {may_edit.then(|| view! { <CreatePlan on_created=refresh /> })}
            </div>

            {move || {
                if loading.get() {
                    return view! {
                        <div class="mt-6 max-w-3xl">
                            <LoadingRows columns=2 rows=6 />
                        </div>
                    }
                    .into_any();
                }
                if let Some(message) = error.get() {
                    return view! {
                        <div class="mt-6 max-w-3xl">
                            <ErrorState message=message on_retry=retry />
                        </div>
                    }
                    .into_any();
                }
                if rows.get().is_empty() {
                    return view! {
                        <div class="mt-6 max-w-3xl">
                            <EmptyState
                                title="Chưa có gói dịch vụ"
                                description="Dùng form phía trên để tạo gói đầu tiên."
                            />
                        </div>
                    }
                    .into_any();
                }
                view! {
                    <div class="mt-6 grid w-full gap-3">
                        {rows.get().into_iter().map(|row| view! {
                            <PlanCard
                                row=row
                                can_edit=may_edit
                                on_edit=open_edit
                                on_delete=ask_delete
                            />
                        }).collect_view()}
                    </div>
                }
                .into_any()
            }}

            <EditPlanDrawer
                plan=Signal::derive(move || editing.get())
                open=Signal::derive(move || edit_open.get())
                on_close=Callback::new(move |_: ()| set_edit_open.set(false))
                on_saved=Callback::new(move |message: String| {
                    set_edit_open.set(false);
                    set_notice.set(Some(message));
                    set_generation.update(|value| *value += 1);
                })
            />

            {move || pending_delete.get().map(|row| {
                let name = text_of(&row, "name");
                let code = text_of(&row, "code");
                let tenant_count = number_of(&row, "tenantCount");
                let message = if tenant_count > 0.0 {
                    format!(
                        "Gói {name} ({code}) đang được {:.0} tenant dùng. Xoá gói sẽ bị từ chối cho tới khi gỡ gói khỏi các tenant.",
                        tenant_count
                    )
                } else {
                    format!("Gói {name} ({code}) sẽ bị xoá vĩnh viễn khỏi danh mục. Không hoàn tác được.")
                };
                view! {
                    <ConfirmDialog
                        open=true
                        title="Xoá gói dịch vụ"
                        message=message
                        confirm_label=if deleting.get() { "Đang xoá…".to_string() } else { "Xoá gói".to_string() }
                        tone=StatusTone::Danger
                        on_confirm=confirm_delete
                        on_cancel=Callback::new(move |_: ()| {
                            if !deleting.get_untracked() {
                                set_pending_delete.set(None);
                            }
                        })
                    />
                }
            })}
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_plan_body_validates_and_normalises() {
        let body = build_plan_body(
            " Doanh nghiệp ",
            " business ",
            "1.500.000",
            "25",
            "4",
            "12",
            "{\"wms\": true}",
        )
        .expect("valid body");
        assert_eq!(body["name"], "Doanh nghiệp");
        assert_eq!(body["code"], "BUSINESS");
        assert_eq!(body["priceMonthly"], 1_500_000.0);
        assert_eq!(body["maxUsers"], 25);
        assert_eq!(body["maxWarehouses"], 4);
        assert_eq!(body["maxVehicles"], 12);
        assert_eq!(body["featuresJson"], "{\"wms\":true}");

        let minimal = build_plan_body("Gói", "BASIC", "", "", "", "", "").expect("minimal");
        assert_eq!(minimal["code"], "BASIC");
        assert!(minimal.get("priceMonthly").is_none());
        assert!(minimal.get("featuresJson").is_none());
    }

    #[test]
    fn build_plan_body_rejects_invalid_input() {
        assert!(build_plan_body("", "BASIC", "", "", "", "", "").is_err());
        assert!(build_plan_body("Gói", "bad-code", "", "", "", "", "").is_err());
        assert!(build_plan_body("Gói", "BASIC", "-5", "", "", "", "").is_err());
        assert!(build_plan_body("Gói", "BASIC", "", "0", "", "", "").is_err());
        assert!(build_plan_body("Gói", "BASIC", "", "", "", "", "[]").is_err());
        assert!(build_plan_body("Gói", "BASIC", "", "", "", "", "{bad").is_err());
    }

    #[test]
    fn num_input_formats_numbers_compactly() {
        let row = json!({ "priceMonthly": 4900000.0, "maxUsers": 25, "featuresJson": "{}" });
        assert_eq!(num_input(&row, "priceMonthly"), "4900000");
        assert_eq!(num_input(&row, "maxUsers"), "25");
        assert_eq!(num_input(&row, "missing"), "");
    }
}
