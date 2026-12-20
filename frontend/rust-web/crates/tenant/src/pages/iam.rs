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

//! Quản trị tenant IAM: người dùng, vai trò, chi nhánh.
//!
//! Người dùng và vai trò có quan hệ lồng nhau (`user.roles[].role`,
//! `role.permissions`) nên hai trang này tự vẽ danh sách + Drawer thay vì
//! dùng CRUD phẳng:
//! - Vai trò: tạo/sửa kèm chọn danh mục 48 quyền, gửi `permissions` dạng
//!   `[{resource, action}]`.
//! - Người dùng: tạo/sửa/ngừng, chọn vai trò lúc tạo (`roleId`) và hành động
//!   "Gán vai trò" gọi `PATCH /tenant/users/{id}/roles` với `roleIds[]`.
//!
//! Chi nhánh là bảng phẳng nên giữ CRUD chung.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use std::sync::Arc;

use shared::api;
use shared::auth::{self, Portal};
use shared::format::format_datetime;
use shell::{status_label, Cell, ColumnDef, CrudConfig, FormField, ResourcePage};
use ui::{
    Button, ButtonSize, ButtonVariant, Checkbox, Column, ConfirmDialog, DataTable, Drawer,
    EmptyState, ErrorState, Input, LoadingRows, PageBar, Panel, PartialBanner, Select, StatusLabel,
    StatusTone,
};

const USER_STATUSES: &[(&str, &str)] = &[
    ("ACTIVE", "Đang hoạt động"),
    ("INACTIVE", "Ngừng hoạt động"),
];

/// Danh mục quyền chuẩn, khớp `domain::auth::Permission::ALL`.
const PERMISSION_CODES: &[&str] = &[
    "inventory:read",
    "inventory:adjust",
    "inventory:receive",
    "tasks:create",
    "tasks:read",
    "tasks:update",
    "orders:read",
    "orders:create",
    "trips:read",
    "trips:dispatch",
    "vehicles:read",
    "vehicles:manage",
    "drivers:manage",
    "mobile:sync:pull",
    "mobile:sync:push",
    "mobile:uploads",
    "mobile:gps:batch",
    "mobile:sos",
    "billing:read",
    "tenants:manage",
    "clients:manage",
    "clients:read",
    "plans:manage",
    "feature-flags:manage",
    "feature-flags:read",
    "audit-logs:read",
    "settings:manage",
    "users:read",
    "users:invite",
    "roles:manage",
    "api-keys:manage",
    "warehouses:manage",
    "warehouses:read",
    "notifications:read",
    "pack-station:scan",
    "returns:read",
    "returns:create",
    "returns:approve",
    "returns:inspect",
    "returns:refund",
    "tenant-dashboard:read",
    "ops:shift",
    "ops:equipment",
    "sos:manage",
    "finance:read",
    "finance:reconcile",
    "finance:approve",
    "cod:submit",
];

const BRANCH_FIELDS: &[FormField] = &[
    FormField::select(
        "Loại",
        "type",
        true,
        &[("HUB", "Hub"), ("SPOKE", "Spoke"), ("STORE", "Cửa hàng")],
    ),
    FormField::text("Mã chi nhánh", "code", true, "CN-HCM"),
    FormField::text("Tên chi nhánh", "name", true, "Chi nhánh Hồ Chí Minh"),
    FormField::text("Địa chỉ", "address", true, "12 Lê Lợi, Quận 1"),
    FormField::text("Quản lý", "managerId", false, "user-1"),
    FormField::select(
        "Trạng thái",
        "status",
        false,
        &[
            ("ACTIVE", "Đang hoạt động"),
            ("INACTIVE", "Ngừng hoạt động"),
        ],
    ),
];

fn text_of(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| value.as_array().cloned())
        .unwrap_or_default()
}

fn allows(permission: &str) -> bool {
    auth::current(Portal::Tenant).is_some_and(|session| session.allows(permission))
}

fn status_options() -> Vec<(String, String)> {
    USER_STATUSES
        .iter()
        .map(|(value, label)| ((*value).to_string(), (*label).to_string()))
        .collect()
}

fn user_role_ids(user: &Value) -> Vec<String> {
    user.get("roles")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|entry| {
            entry
                .get("roleId")
                .or_else(|| entry.get("role").and_then(|role| role.get("id")))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect()
}

fn user_role_names(user: &Value) -> String {
    let names = user
        .get("roles")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|entry| {
            entry
                .get("role")
                .and_then(|role| role.get("name"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect::<Vec<_>>();
    names.join(", ")
}

fn role_permission_codes(role: &Value) -> Vec<String> {
    role.get("permissions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|permission| {
            let resource = permission.get("resource").and_then(Value::as_str)?;
            let action = permission.get("action").and_then(Value::as_str)?;
            Some(format!("{resource}:{action}"))
        })
        .collect()
}

fn role_permission_values(codes: &[String]) -> Value {
    Value::Array(
        codes
            .iter()
            .filter_map(|code| {
                let (resource, action) = code.split_once(':')?;
                Some(json!({
                    "resource": resource.to_string(),
                    "action": action.to_string(),
                }))
            })
            .collect(),
    )
}

#[component]
pub fn Users() -> impl IntoView {
    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload_token, set_reload_token) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (action_error, set_action_error) = signal(None::<String>);

    let may_invite = allows("users:invite");
    let may_roles = allows("roles:manage");
    let show_actions = may_invite || may_roles;

    // Vai trò cho form tạo người dùng và Drawer gán vai trò. Chỉ tải khi
    // phiên có `roles:manage`, nếu không thì `GET /tenant/roles` trả 403.
    let (role_rows, set_role_rows) = signal(Vec::<Value>::new());
    let load_roles = move || {
        if !may_roles {
            return;
        }
        spawn_local(async move {
            match api::get(Portal::Tenant, "/tenant/roles?limit=200").await {
                Ok(value) => set_role_rows.set(rows_of(&value)),
                Err(err) => {
                    set_action_error.set(Some(format!("Không tải được vai trò: {}", err.message())))
                }
            }
        });
    };

    // Form tạo/sửa người dùng.
    let (form_open, set_form_open) = signal(false);
    let (editing, set_editing) = signal(None::<Value>);
    let (full_name, set_full_name) = signal(String::new());
    let (email, set_email) = signal(String::new());
    let (phone, set_phone) = signal(String::new());
    let (status, set_status) = signal("ACTIVE".to_string());
    let (password, set_password) = signal(String::new());
    let (role_id, set_role_id) = signal(String::new());
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    // Drawer gán vai trò cho một người dùng.
    let (assign_open, set_assign_open) = signal(false);
    let (assign_user_id, set_assign_user_id) = signal(String::new());
    let (assign_user_label, set_assign_user_label) = signal(String::new());
    let (assign_selected, set_assign_selected) = signal(Vec::<String>::new());
    let (assign_saving, set_assign_saving) = signal(false);
    let (assign_error, set_assign_error) = signal(None::<String>);

    // Xác nhận ngừng người dùng.
    let (pending_deactivate, set_pending_deactivate) = signal(None::<Value>);
    let (deactivating, set_deactivating) = signal(false);

    Effect::new(move |_| {
        let _ = reload_token.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Tenant, "/tenant/users?limit=200").await {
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
    });

    let retry = Callback::new(move |_: ()| set_reload_token.update(|value| *value += 1));

    let open_create = Callback::new(move |_: ()| {
        set_editing.set(None);
        set_full_name.set(String::new());
        set_email.set(String::new());
        set_phone.set(String::new());
        set_status.set("ACTIVE".to_string());
        set_password.set(String::new());
        set_role_id.set(String::new());
        set_form_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        set_form_open.set(true);
        load_roles();
    });

    let open_edit = Callback::new(move |row: Value| {
        set_editing.set(Some(row.clone()));
        set_full_name.set(text_of(&row, "fullName"));
        set_email.set(text_of(&row, "email"));
        set_phone.set(text_of(&row, "phone"));
        let status_value = text_of(&row, "status");
        set_status.set(if status_value.is_empty() {
            "ACTIVE".to_string()
        } else {
            status_value
        });
        set_password.set(String::new());
        set_role_id.set(String::new());
        set_form_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        set_form_open.set(true);
    });

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let name_value = full_name.get_untracked().trim().to_string();
        if name_value.is_empty() {
            set_form_error.set(Some("Họ tên là bắt buộc.".to_string()));
            return;
        }
        let email_value = email.get_untracked().trim().to_string();
        let editing = editing.get_untracked();
        if editing.is_none() && !email_value.contains('@') {
            set_form_error.set(Some("Email hợp lệ là bắt buộc.".to_string()));
            return;
        }
        let phone_value = phone.get_untracked().trim().to_string();
        let status_value = status.get_untracked();
        let password_value = password.get_untracked();
        let role_value = role_id.get_untracked();
        let was_edit = editing.is_some();

        set_saving.set(true);
        set_form_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            let result = match editing {
                Some(row) => {
                    let id = text_of(&row, "id");
                    let mut body = json!({
                        "fullName": name_value.clone(),
                        "phone": phone_value.clone(),
                        "status": status_value.clone(),
                    });
                    if !password_value.trim().is_empty() {
                        body["password"] = Value::String(password_value.trim().to_string());
                    }
                    api::patch(Portal::Tenant, &format!("/tenant/users/{id}"), &body).await
                }
                None => {
                    let mut body = json!({
                        "email": email_value.clone(),
                        "fullName": name_value.clone(),
                    });
                    if !password_value.trim().is_empty() {
                        body["password"] = Value::String(password_value.trim().to_string());
                    }
                    if !role_value.is_empty() {
                        body["roleId"] = Value::String(role_value.clone());
                    }
                    api::post(Portal::Tenant, "/tenant/users", &body).await
                }
            };
            match result {
                Ok(value) => {
                    set_form_open.set(false);
                    if was_edit {
                        set_notice.set(Some("Đã lưu người dùng.".to_string()));
                    } else {
                        let temporary = text_of(&value, "temporaryPassword");
                        if temporary.is_empty() {
                            set_notice.set(Some("Đã tạo người dùng.".to_string()));
                        } else {
                            set_notice.set(Some(format!(
                                "Đã tạo người dùng. Mật khẩu tạm: {temporary}"
                            )));
                        }
                    }
                    set_reload_token.update(|value| *value += 1);
                }
                Err(err) => set_form_error.set(Some(err.message())),
            }
            set_saving.set(false);
        });
    });

    let open_assign = Callback::new(move |row: Value| {
        let id = text_of(&row, "id");
        set_assign_user_id.set(id.clone());
        set_assign_user_label.set(format!(
            "{} · {}",
            text_of(&row, "fullName"),
            text_of(&row, "email")
        ));
        set_assign_selected.set(user_role_ids(&row));
        set_assign_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        set_assign_open.set(true);
        load_roles();
        spawn_local(async move {
            match api::get(Portal::Tenant, &format!("/tenant/users/{id}")).await {
                Ok(detail) => set_assign_selected.set(user_role_ids(&detail)),
                Err(err) => set_assign_error.set(Some(format!(
                    "Không đọc được vai trò hiện tại: {}",
                    err.message()
                ))),
            }
        });
    });

    let submit_assign = Callback::new(move |_: ()| {
        if assign_saving.get_untracked() {
            return;
        }
        let id = assign_user_id.get_untracked();
        if id.is_empty() {
            set_assign_error.set(Some("Thiếu mã người dùng.".to_string()));
            return;
        }
        let selected = assign_selected.get_untracked();
        set_assign_saving.set(true);
        set_assign_error.set(None);
        spawn_local(async move {
            let mut body = json!({});
            body["roleIds"] = Value::Array(selected.into_iter().map(Value::String).collect());
            match api::patch(Portal::Tenant, &format!("/tenant/users/{id}/roles"), &body).await {
                Ok(_) => {
                    set_assign_open.set(false);
                    set_notice.set(Some("Đã gán vai trò.".to_string()));
                    set_reload_token.update(|value| *value += 1);
                }
                Err(err) => set_assign_error.set(Some(err.message())),
            }
            set_assign_saving.set(false);
        });
    });

    let confirm_deactivate = Callback::new(move |_: ()| {
        if deactivating.get_untracked() {
            return;
        }
        let Some(row) = pending_deactivate.get_untracked() else {
            return;
        };
        let id = text_of(&row, "id");
        if id.is_empty() {
            set_pending_deactivate.set(None);
            set_action_error.set(Some("Bản ghi thiếu id.".to_string()));
            return;
        }
        set_deactivating.set(true);
        set_action_error.set(None);
        spawn_local(async move {
            match api::del(Portal::Tenant, &format!("/tenant/users/{id}")).await {
                Ok(_) => {
                    set_pending_deactivate.set(None);
                    set_notice.set(Some("Đã ngừng người dùng.".to_string()));
                    set_reload_token.update(|value| *value += 1);
                }
                Err(err) => {
                    set_pending_deactivate.set(None);
                    set_action_error.set(Some(err.message()));
                }
            }
            set_deactivating.set(false);
        });
    });

    let build_rows = move || {
        rows.get()
            .into_iter()
            .map(|row| {
                let row_id = text_of(&row, "id");
                let name = text_of(&row, "fullName");
                let email = text_of(&row, "email");
                let phone = text_of(&row, "phone");
                let status_value = text_of(&row, "status");
                let status_for_cell = status_value.clone();
                let role_names = user_role_names(&row);
                let created = format_datetime(&text_of(&row, "createdAt"));
                let mut cells: Vec<ChildrenFn> = vec![
                    Arc::new(move || {
                        view! { <span class="text-[13px] font-medium text-ink">{name.clone()}</span> }.into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! { <span class="block font-mono text-[12px] text-ink-soft">{email.clone()}</span> }.into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! { <span class="block font-mono text-[12px] text-ink-soft">{phone.clone()}</span> }.into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! { <span class="block text-[12px] text-ink-soft">{role_names.clone()}</span> }.into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        let label = status_label(&status_for_cell);
                        let tone = if status_for_cell == "ACTIVE" {
                            StatusTone::Success
                        } else {
                            StatusTone::Danger
                        };
                        view! { <StatusLabel tone=tone>{label}</StatusLabel> }.into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! { <span class="block text-[12px] tabular-nums text-ink-soft">{created.clone()}</span> }.into_any()
                    }) as ChildrenFn,
                ];

                if show_actions {
                    let edit_cb = {
                        let row_value = row.clone();
                        Callback::new(move |_: ()| open_edit.run(row_value.clone()))
                    };
                    let assign_cb = {
                        let row_value = row.clone();
                        Callback::new(move |_: ()| open_assign.run(row_value.clone()))
                    };
                    let deactivate_cb = {
                        let row_value = row.clone();
                        Callback::new(move |_: ()| {
                            set_notice.set(None);
                            set_action_error.set(None);
                            set_pending_deactivate.set(Some(row_value.clone()));
                        })
                    };
                    let active = status_value == "ACTIVE";
                    cells.push(Arc::new(move || {
                        view! {
                            <span class="flex items-center justify-end gap-1.5 whitespace-nowrap">
                                {may_invite.then(|| view! {
                                    <Button
                                        size=ButtonSize::Sm
                                        variant=ButtonVariant::Secondary
                                        on_click=edit_cb
                                    >
                                        "Sửa"
                                    </Button>
                                })}
                                {may_roles.then(|| view! {
                                    <Button
                                        size=ButtonSize::Sm
                                        variant=ButtonVariant::Secondary
                                        on_click=assign_cb
                                    >
                                        "Gán vai trò"
                                    </Button>
                                })}
                                {(may_invite && active).then(|| view! {
                                    <Button
                                        size=ButtonSize::Sm
                                        variant=ButtonVariant::Danger
                                        on_click=deactivate_cb
                                    >
                                        "Ngừng"
                                    </Button>
                                })}
                            </span>
                        }
                        .into_any()
                    }) as ChildrenFn);
                }

                let _ = row_id;
                cells
            })
            .collect()
    };

    view! {
        <section class="py-2">
            <PageBar
                eyebrow="QUẢN TRỊ · NGƯỜI DÙNG"
                title="Người dùng"
                description="Tài khoản thuộc tenant và vai trò."
                actions=view! {
                    {may_invite.then(|| view! {
                        <Button
                            variant=ButtonVariant::Primary
                            on_click=Callback::new(move |_: ()| open_create.run(()))
                        >
                            "Thêm người dùng"
                        </Button>
                    })}
                }.into_any()
            />

            <div class="mt-4 w-full space-y-4">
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

                <Panel index="01" label="DANH SÁCH" title="Người dùng thuộc tenant">
                    {move || {
                        if loading.get() {
                            return view! { <LoadingRows columns=6 rows=5 /> }.into_any();
                        }
                        if let Some(message) = error.get() {
                            return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                        }
                        if rows.get().is_empty() {
                            return view! {
                                <EmptyState
                                    title="Chưa có người dùng"
                                    description="Thêm người dùng để cấp quyền vào portal."
                                />
                            }
                            .into_any();
                        }
                        let mut columns = vec![
                            Column::identity("Họ tên"),
                            Column::always("Email"),
                            Column::from_sm("SĐT"),
                            Column::from_sm("Vai trò"),
                            Column::always("Trạng thái"),
                            Column::from_xl("Tạo lúc"),
                        ];
                        if show_actions {
                            columns.push(Column::right("Thao tác"));
                        }
                        view! { <DataTable columns=columns rows=build_rows() /> }.into_any()
                    }}
                </Panel>
            </div>

            {move || {
                if !form_open.get() {
                    return ().into_any();
                }
                let is_edit = editing.get().is_some();
                let drawer_title = if is_edit { "Sửa người dùng" } else { "Thêm người dùng" };
                let status_choices = status_options();
                let mut role_choices = vec![("".to_string(), "— Không gán (mặc định) —".to_string())];
                for role in role_rows.get() {
                    role_choices.push((text_of(&role, "id"), text_of(&role, "name")));
                }
                view! {
                    <Drawer
                        open=Signal::derive(move || form_open.get())
                        title=drawer_title
                        on_close=Callback::new(move |_: ()| set_form_open.set(false))
                    >
                        <form class="flex flex-col gap-3" on:submit=move |event| {
                            event.prevent_default();
                            submit.run(());
                        }>
                            <Input
                                id="user-full-name"
                                label="Họ tên"
                                value=full_name.get()
                                placeholder="Nguyễn Văn A"
                                disabled=saving.get_untracked()
                                on_input=Callback::new(move |value| set_full_name.set(value))
                            />
                            <Input
                                id="user-email"
                                label="Email"
                                value=email.get()
                                placeholder="email@doanh nghiep.vn"
                                disabled=is_edit || saving.get_untracked()
                                on_input=Callback::new(move |value| set_email.set(value))
                            />
                            {is_edit.then(|| view! {
                                <Input
                                    id="user-phone"
                                    label="Số điện thoại"
                                    value=phone.get()
                                    placeholder="09xx xxx xxx"
                                    disabled=saving.get_untracked()
                                    on_input=Callback::new(move |value| set_phone.set(value))
                                />
                            })}
                            {is_edit.then(|| view! {
                                <Select
                                    id="user-status"
                                    label="Trạng thái"
                                    value=status.get()
                                    options=status_choices.clone()
                                    disabled=saving.get_untracked()
                                    on_change=Callback::new(move |value| set_status.set(value))
                                />
                            })}
                            {(!is_edit && may_roles).then(|| view! {
                                <Select
                                    id="user-role"
                                    label="Vai trò"
                                    value=role_id.get()
                                    options=role_choices.clone()
                                    disabled=saving.get_untracked()
                                    on_change=Callback::new(move |value| set_role_id.set(value))
                                />
                            })}
                            <Input
                                id="user-password"
                                label="Mật khẩu"
                                type_="password"
                                value=password.get()
                                placeholder="Để trống để hệ thống tạo mật khẩu tạm"
                                disabled=saving.get_untracked()
                                on_input=Callback::new(move |value| set_password.set(value))
                            />
                            {move || form_error.get().map(|message| view! {
                                <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                            })}
                            <div class="mt-2 flex items-center justify-end gap-2">
                                <Button
                                    variant=ButtonVariant::Secondary
                                    on_click=Callback::new(move |_: ()| set_form_open.set(false))
                                >
                                    "Huỷ"
                                </Button>
                                <Button
                                    variant=ButtonVariant::Primary
                                    disabled=saving.get_untracked()
                                    on_click=Callback::new(move |_: ()| submit.run(()))
                                >
                                    {move || if saving.get() { "Đang lưu…" } else { "Lưu" }}
                                </Button>
                            </div>
                        </form>
                    </Drawer>
                }
                .into_any()
            }}

            {move || {
                if !assign_open.get() {
                    return ().into_any();
                }
                view! {
                    <Drawer
                        open=Signal::derive(move || assign_open.get())
                        title=format!("Gán vai trò · {}", assign_user_label.get())
                        on_close=Callback::new(move |_: ()| set_assign_open.set(false))
                    >
                        <div class="space-y-4">
                            <p class="text-[12px] text-ink-soft">
                                "Chọn một hoặc nhiều vai trò cho tài khoản. Danh sách gửi lên thay toàn bộ vai trò hiện tại."
                            </p>
                            {move || {
                                let roles = role_rows.get();
                                if roles.is_empty() {
                                    return view! {
                                        <p class="text-[12px] text-ink-soft">
                                            "Chưa có vai trò nào hoặc danh sách đang được tải."
                                        </p>
                                    }
                                    .into_any();
                                }
                                view! {
                                    <div class="grid gap-2 sm:grid-cols-2">
                                        {roles.into_iter().map(|role| {
                                            let role_id = text_of(&role, "id");
                                            let role_name = text_of(&role, "name");
                                            let id_for_check = role_id.clone();
                                            let checked = move || {
                                                assign_selected
                                                    .get()
                                                    .iter()
                                                    .any(|item| item == &id_for_check)
                                            };
                                            let toggle = {
                                                let id_for_toggle = role_id.clone();
                                                Callback::new(move |on: bool| {
                                                    set_assign_selected.update(|list| {
                                                        if on {
                                                            if !list.contains(&id_for_toggle) {
                                                                list.push(id_for_toggle.clone());
                                                            }
                                                        } else {
                                                            list.retain(|item| item != &id_for_toggle);
                                                        }
                                                    });
                                                    set_assign_error.set(None);
                                                })
                                            };
                                            view! {
                                                <Checkbox
                                                    id=format!("assign-role-{role_id}")
                                                    label=role_name
                                                    checked=checked()
                                                    on_change=toggle
                                                />
                                            }
                                        }).collect_view()}
                                    </div>
                                }
                                .into_any()
                            }}
                            {move || assign_error.get().map(|message| view! {
                                <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                            })}
                            <div class="flex items-center justify-end gap-2">
                                <Button
                                    variant=ButtonVariant::Secondary
                                    on_click=Callback::new(move |_: ()| set_assign_open.set(false))
                                >
                                    "Huỷ"
                                </Button>
                                <Button
                                    variant=ButtonVariant::Primary
                                    disabled=assign_saving.get_untracked()
                                    on_click=Callback::new(move |_: ()| submit_assign.run(()))
                                >
                                    {move || if assign_saving.get() { "Đang lưu…" } else { "Lưu vai trò" }}
                                </Button>
                            </div>
                        </div>
                    </Drawer>
                }
                .into_any()
            }}

            {move || pending_deactivate.get().map(|row| view! {
                <ConfirmDialog
                    open=true
                    title="Ngừng người dùng"
                    message=format!(
                        "Ngừng hoạt động tài khoản {}?",
                        text_of(&row, "email")
                    )
                    confirm_label=if deactivating.get() { "Đang xử lý…".to_string() } else { "Ngừng".to_string() }
                    on_confirm=confirm_deactivate
                    on_cancel=Callback::new(move |_: ()| {
                        if !deactivating.get_untracked() {
                            set_pending_deactivate.set(None);
                        }
                    })
                />
            })}
        </section>
    }
}

#[component]
pub fn Roles() -> impl IntoView {
    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload_token, set_reload_token) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (action_error, set_action_error) = signal(None::<String>);

    let may_manage = allows("roles:manage");

    let (form_open, set_form_open) = signal(false);
    let (editing, set_editing) = signal(None::<Value>);
    let (name, set_name) = signal(String::new());
    let (selected, set_selected) = signal(Vec::<String>::new());
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    let (pending_delete, set_pending_delete) = signal(None::<Value>);
    let (deleting, set_deleting) = signal(false);

    Effect::new(move |_| {
        let _ = reload_token.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Tenant, "/tenant/roles?limit=200").await {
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
    });

    let retry = Callback::new(move |_: ()| set_reload_token.update(|value| *value += 1));

    let open_create = Callback::new(move |_: ()| {
        set_editing.set(None);
        set_name.set(String::new());
        set_selected.set(Vec::new());
        set_form_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        set_form_open.set(true);
    });

    let open_edit = Callback::new(move |row: Value| {
        set_name.set(text_of(&row, "name"));
        set_selected.set(role_permission_codes(&row));
        set_editing.set(Some(row));
        set_form_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        set_form_open.set(true);
    });

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let name_value = name.get_untracked().trim().to_string();
        if name_value.is_empty() {
            set_form_error.set(Some("Tên vai trò là bắt buộc.".to_string()));
            return;
        }
        let permissions = role_permission_values(&selected.get_untracked());
        let editing = editing.get_untracked();
        set_saving.set(true);
        set_form_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            let mut body = json!({ "name": name_value });
            body["permissions"] = permissions;
            let result = match editing {
                Some(row) => {
                    let id = text_of(&row, "id");
                    api::patch(Portal::Tenant, &format!("/tenant/roles/{id}"), &body).await
                }
                None => api::post(Portal::Tenant, "/tenant/roles", &body).await,
            };
            match result {
                Ok(_) => {
                    set_form_open.set(false);
                    set_notice.set(Some("Đã lưu vai trò.".to_string()));
                    set_reload_token.update(|value| *value += 1);
                }
                Err(err) => set_form_error.set(Some(err.message())),
            }
            set_saving.set(false);
        });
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
            set_action_error.set(Some("Bản ghi thiếu id.".to_string()));
            return;
        }
        set_deleting.set(true);
        set_action_error.set(None);
        spawn_local(async move {
            match api::del(Portal::Tenant, &format!("/tenant/roles/{id}")).await {
                Ok(value) => {
                    let ok = value.get("ok").and_then(Value::as_bool).unwrap_or(true);
                    set_pending_delete.set(None);
                    if ok {
                        set_notice.set(Some("Đã xoá vai trò.".to_string()));
                        set_reload_token.update(|value| *value += 1);
                    } else {
                        let message = text_of(&value, "message");
                        set_action_error.set(Some(if message.is_empty() {
                            "Không xoá được vai trò.".to_string()
                        } else {
                            format!("Không xoá được vai trò: {message}")
                        }));
                    }
                }
                Err(err) => {
                    set_pending_delete.set(None);
                    set_action_error.set(Some(err.message()));
                }
            }
            set_deleting.set(false);
        });
    });

    let build_rows = move || {
        rows.get()
            .into_iter()
            .map(|row| {
                let name_value = text_of(&row, "name");
                let is_system = row.get("isSystemDefault").and_then(Value::as_bool).unwrap_or(false);
                let permission_count = row
                    .get("permissions")
                    .and_then(Value::as_array)
                    .map(|items| items.len())
                    .unwrap_or(0);
                let member_count = row
                    .get("_count")
                    .and_then(|count| count.get("users"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let created = format_datetime(&text_of(&row, "createdAt"));
                let mut cells: Vec<ChildrenFn> = vec![
                    Arc::new(move || {
                        view! { <span class="text-[13px] font-medium text-ink">{name_value.clone()}</span> }.into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! { <span class="text-[12px] text-ink-soft">{if is_system { "Có" } else { "Không" }}</span> }.into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! { <span class="block text-right tabular-nums text-[12px] text-ink">{permission_count.to_string()}</span> }.into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! { <span class="block text-right tabular-nums text-[12px] text-ink">{format!("{member_count:.0}")}</span> }.into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! { <span class="block text-[12px] tabular-nums text-ink-soft">{created.clone()}</span> }.into_any()
                    }) as ChildrenFn,
                ];

                if may_manage {
                    let edit_cb = {
                        let row_value = row.clone();
                        Callback::new(move |_: ()| open_edit.run(row_value.clone()))
                    };
                    let delete_cb = {
                        let row_value = row.clone();
                        Callback::new(move |_: ()| {
                            set_notice.set(None);
                            set_action_error.set(None);
                            set_pending_delete.set(Some(row_value.clone()));
                        })
                    };
                    cells.push(Arc::new(move || {
                        view! {
                            <span class="flex items-center justify-end gap-1.5 whitespace-nowrap">
                                <Button
                                    size=ButtonSize::Sm
                                    variant=ButtonVariant::Secondary
                                    on_click=edit_cb
                                >
                                    "Sửa"
                                </Button>
                                <Button
                                    size=ButtonSize::Sm
                                    variant=ButtonVariant::Danger
                                    on_click=delete_cb
                                >
                                    "Xoá"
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
                eyebrow="QUẢN TRỊ · NGƯỜI DÙNG"
                title="Vai trò"
                description="Vai trò, quyền và số thành viên."
                actions=view! {
                    {may_manage.then(|| view! {
                        <Button
                            variant=ButtonVariant::Primary
                            on_click=Callback::new(move |_: ()| open_create.run(()))
                        >
                            "Thêm vai trò"
                        </Button>
                    })}
                }.into_any()
            />

            <div class="mt-4 w-full space-y-4">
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

                <Panel index="01" label="DANH SÁCH" title="Vai trò thuộc tenant">
                    {move || {
                        if loading.get() {
                            return view! { <LoadingRows columns=6 rows=5 /> }.into_any();
                        }
                        if let Some(message) = error.get() {
                            return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                        }
                        if rows.get().is_empty() {
                            return view! {
                                <EmptyState
                                    title="Chưa có vai trò"
                                    description="Tạo vai trò để gán quyền theo nhóm."
                                />
                            }
                            .into_any();
                        }
                        let mut columns = vec![
                            Column::identity("Tên vai trò"),
                            Column::always("Hệ thống"),
                            Column::num("Quyền"),
                            Column::num("Thành viên"),
                            Column::from_xl("Tạo lúc"),
                        ];
                        if may_manage {
                            columns.push(Column::right("Thao tác"));
                        }
                        view! { <DataTable columns=columns rows=build_rows() /> }.into_any()
                    }}
                </Panel>
            </div>

            {move || {
                if !form_open.get() {
                    return ().into_any();
                }
                let is_edit = editing.get().is_some();
                let drawer_title = if is_edit { "Sửa vai trò" } else { "Thêm vai trò" };
                view! {
                    <Drawer
                        open=Signal::derive(move || form_open.get())
                        title=drawer_title
                        on_close=Callback::new(move |_: ()| set_form_open.set(false))
                    >
                        <form class="flex flex-col gap-3" on:submit=move |event| {
                            event.prevent_default();
                            submit.run(());
                        }>
                            <Input
                                id="role-name"
                                label="Tên vai trò"
                                value=name.get()
                                placeholder="Quản lý kho ca sáng"
                                disabled=saving.get_untracked()
                                on_input=Callback::new(move |value| set_name.set(value))
                            />
                            <div>
                                <p class="text-[12px] font-medium text-ink-soft">"Quyền của vai trò"</p>
                                <p class="mt-1 text-[11px] text-ink-faint">
                                    "Chọn các quyền cần cấp. Bấm lưu sẽ thay toàn bộ quyền hiện tại."
                                </p>
                            </div>
                            <div class="grid gap-2 sm:grid-cols-2">
                                {PERMISSION_CODES.iter().map(|code| {
                                    let code_value = (*code).to_string();
                                    let code_for_check = code_value.clone();
                                    let checked = move || {
                                        selected
                                            .get()
                                            .iter()
                                            .any(|item| item == &code_for_check)
                                    };
                                    let toggle = {
                                        let code_for_toggle = code_value.clone();
                                        Callback::new(move |on: bool| {
                                            set_selected.update(|list| {
                                                if on {
                                                    if !list.contains(&code_for_toggle) {
                                                        list.push(code_for_toggle.clone());
                                                    }
                                                } else {
                                                    list.retain(|item| item != &code_for_toggle);
                                                }
                                            });
                                        })
                                    };
                                    view! {
                                        <Checkbox
                                            id=format!("role-permission-{code_value}")
                                            label=code_value
                                            checked=checked()
                                            on_change=toggle
                                        />
                                    }
                                }).collect_view()}
                            </div>
                            {move || form_error.get().map(|message| view! {
                                <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                            })}
                            <div class="mt-2 flex items-center justify-end gap-2">
                                <Button
                                    variant=ButtonVariant::Secondary
                                    on_click=Callback::new(move |_: ()| set_form_open.set(false))
                                >
                                    "Huỷ"
                                </Button>
                                <Button
                                    variant=ButtonVariant::Primary
                                    disabled=saving.get_untracked()
                                    on_click=Callback::new(move |_: ()| submit.run(()))
                                >
                                    {move || if saving.get() { "Đang lưu…" } else { "Lưu" }}
                                </Button>
                            </div>
                        </form>
                    </Drawer>
                }
                .into_any()
            }}

            {move || pending_delete.get().map(|row| view! {
                <ConfirmDialog
                    open=true
                    title="Xác nhận xoá"
                    message=format!("Xoá vai trò {}? Hành động này không hoàn tác được.", text_of(&row, "name"))
                    confirm_label=if deleting.get() { "Đang xoá…".to_string() } else { "Xoá".to_string() }
                    on_confirm=confirm_delete
                    on_cancel=Callback::new(move |_: ()| {
                        if !deleting.get_untracked() {
                            set_pending_delete.set(None);
                        }
                    })
                />
            })}
        </section>
    }
}

#[component]
pub fn Branches() -> impl IntoView {
    view! {
        <ResourcePage
            eyebrow="QUẢN TRỊ · CHI NHÁNH"
            title="Chi nhánh"
            description="Chi nhánh và kho trực thuộc."
            endpoint="/branches"
            portal=Portal::Tenant
            columns=vec![
                ColumnDef::new("Mã", Cell::Mono("code")),
                ColumnDef::new("Tên", Cell::Text("name")),
                ColumnDef::new("Loại", Cell::Text("type")).compact(),
                ColumnDef::new("Địa chỉ", Cell::Text("address")).least(),
                ColumnDef::new("Trạng thái", Cell::Text("status")),
                ColumnDef::new("Tạo lúc", Cell::DateTime("createdAt")).least(),
            ]
            status_key="status"
            status_options=vec!["ACTIVE".to_string(), "INACTIVE".to_string()]
            empty_title="Chưa có chi nhánh"
            empty_description="Tạo chi nhánh để gán kho và nhân sự."
            crud=CrudConfig::new(BRANCH_FIELDS).with_write_permission("settings:manage")
        />
    }
}
