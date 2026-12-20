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

//! Quản trị tenant: khách hàng B2B, tài khoản khách hàng và API key.
//!
//! Trang Khách hàng đọc `GET /clients`, tạo khách `POST /clients` và cấp
//! tài khoản customer portal bằng `POST /clients/{id}/users` (đòi
//! `clients:manage`). API key giữ CRUD chung.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use std::sync::Arc;

use shared::api;
use shared::auth::{self, Portal};
use shared::format::format_datetime;
use shell::{Cell, ColumnDef, CrudConfig, FormField, ResourcePage};
use ui::{
    Button, ButtonSize, ButtonVariant, Column, DataTable, Drawer, EmptyState, ErrorState, Input,
    LoadingRows, PageBar, Panel, PartialBanner, StatusTone,
};

const API_KEY_FIELDS: &[FormField] = &[
    FormField::text("Tên khoá", "name", true, "ERP nội bộ"),
    FormField::list("Quyền", "scopes", "orders:read, inventory:read"),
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

#[component]
pub fn Clients() -> impl IntoView {
    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload_token, set_reload_token) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (action_error, set_action_error) = signal(None::<String>);

    let may_manage = allows("clients:manage");

    // Tạo khách hàng.
    let (client_open, set_client_open) = signal(false);
    let (client_name, set_client_name) = signal(String::new());
    let (client_saving, set_client_saving) = signal(false);
    let (client_error, set_client_error) = signal(None::<String>);

    // Tạo tài khoản customer portal cho một khách.
    let (account_open, set_account_open) = signal(false);
    let (account_client_id, set_account_client_id) = signal(String::new());
    let (account_client_name, set_account_client_name) = signal(String::new());
    let (account_email, set_account_email) = signal(String::new());
    let (account_full_name, set_account_full_name) = signal(String::new());
    let (account_phone, set_account_phone) = signal(String::new());
    let (account_password, set_account_password) = signal(String::new());
    let (account_saving, set_account_saving) = signal(false);
    let (account_error, set_account_error) = signal(None::<String>);

    Effect::new(move |_| {
        let _ = reload_token.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Tenant, "/clients").await {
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

    let open_create_client = Callback::new(move |_: ()| {
        set_client_name.set(String::new());
        set_client_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        set_client_open.set(true);
    });

    let submit_client = Callback::new(move |_: ()| {
        if client_saving.get_untracked() {
            return;
        }
        let name_value = client_name.get_untracked().trim().to_string();
        if name_value.is_empty() {
            set_client_error.set(Some("Tên khách hàng là bắt buộc.".to_string()));
            return;
        }
        set_client_saving.set(true);
        set_client_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            let body = json!({ "name": name_value });
            match api::post(Portal::Tenant, "/clients", &body).await {
                Ok(_) => {
                    set_client_open.set(false);
                    set_notice.set(Some("Đã tạo khách hàng.".to_string()));
                    set_reload_token.update(|value| *value += 1);
                }
                Err(err) => set_client_error.set(Some(err.message())),
            }
            set_client_saving.set(false);
        });
    });

    let open_create_account = Callback::new(move |row: Value| {
        set_account_client_id.set(text_of(&row, "id"));
        set_account_client_name.set(text_of(&row, "name"));
        set_account_email.set(String::new());
        set_account_full_name.set(String::new());
        set_account_phone.set(String::new());
        set_account_password.set(String::new());
        set_account_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        set_account_open.set(true);
    });

    let submit_account = Callback::new(move |_: ()| {
        if account_saving.get_untracked() {
            return;
        }
        let client_id = account_client_id.get_untracked();
        if client_id.is_empty() {
            set_account_error.set(Some("Thiếu mã khách hàng.".to_string()));
            return;
        }
        let email_value = account_email.get_untracked().trim().to_string();
        let name_value = account_full_name.get_untracked().trim().to_string();
        if !email_value.contains('@') || name_value.is_empty() {
            set_account_error.set(Some(
                "Email hợp lệ và họ tên người dùng là bắt buộc.".to_string(),
            ));
            return;
        }
        let phone_value = account_phone.get_untracked().trim().to_string();
        let password_value = account_password.get_untracked();
        set_account_saving.set(true);
        set_account_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            let mut body = json!({
                "email": email_value.clone(),
                "fullName": name_value.clone(),
            });
            if !phone_value.is_empty() {
                body["phone"] = Value::String(phone_value.clone());
            }
            if !password_value.trim().is_empty() {
                body["password"] = Value::String(password_value.trim().to_string());
            }
            match api::post(
                Portal::Tenant,
                &format!("/clients/{client_id}/users"),
                &body,
            )
            .await
            {
                Ok(value) => {
                    let temporary = text_of(&value, "temporaryPassword");
                    set_account_open.set(false);
                    if temporary.is_empty() {
                        set_notice.set(Some("Đã tạo tài khoản khách hàng.".to_string()));
                    } else {
                        set_notice.set(Some(format!(
                            "Đã tạo tài khoản khách hàng. Mật khẩu tạm: {temporary}"
                        )));
                    }
                    set_reload_token.update(|value| *value += 1);
                }
                Err(err) => set_account_error.set(Some(err.message())),
            }
            set_account_saving.set(false);
        });
    });

    let build_rows = move || {
        rows.get()
            .into_iter()
            .map(|row| {
                let name_value = text_of(&row, "name");
                let users = row
                    .get("users")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let user_count = users.len();
                let user_emails = users
                    .into_iter()
                    .filter_map(|user| {
                        user.get("email")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                let created = format_datetime(&text_of(&row, "createdAt"));
                let updated = format_datetime(&text_of(&row, "updatedAt"));
                let mut cells: Vec<ChildrenFn> = vec![
                    Arc::new(move || {
                        view! { <span class="text-[13px] font-medium text-ink">{name_value.clone()}</span> }.into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="block text-[12px] text-ink-soft">
                                {format!("{user_count}")}
                                {(!user_emails.is_empty()).then(|| view! {
                                    <span class="ml-1 font-mono text-[11px] text-ink-faint">{user_emails.clone()}</span>
                                })}
                            </span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! { <span class="block text-[12px] tabular-nums text-ink-soft">{created.clone()}</span> }.into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! { <span class="block text-[12px] tabular-nums text-ink-soft">{updated.clone()}</span> }.into_any()
                    }) as ChildrenFn,
                ];

                if may_manage {
                    let create_account_cb = {
                        let row_value = row.clone();
                        Callback::new(move |_: ()| open_create_account.run(row_value.clone()))
                    };
                    cells.push(Arc::new(move || {
                        view! {
                            <span class="flex items-center justify-end whitespace-nowrap">
                                <Button
                                    size=ButtonSize::Sm
                                    variant=ButtonVariant::Secondary
                                    on_click=create_account_cb
                                >
                                    "Tạo tài khoản"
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
                eyebrow="QUẢN TRỊ · KHÁCH HÀNG"
                title="Khách hàng"
                description="Danh sách khách hàng B2B và tài khoản customer portal."
                actions=view! {
                    {may_manage.then(|| view! {
                        <Button
                            variant=ButtonVariant::Primary
                            on_click=Callback::new(move |_: ()| open_create_client.run(()))
                        >
                            "Thêm khách hàng"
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

                <Panel index="01" label="DANH SÁCH" title="Khách hàng B2B">
                    {move || {
                        if loading.get() {
                            return view! { <LoadingRows columns=5 rows=5 /> }.into_any();
                        }
                        if let Some(message) = error.get() {
                            return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                        }
                        if rows.get().is_empty() {
                            return view! {
                                <EmptyState
                                    title="Chưa có khách hàng"
                                    description="Tạo khách hàng để cấp tài khoản customer portal."
                                />
                            }
                            .into_any();
                        }
                        let mut columns = vec![
                            Column::identity("Tên khách hàng"),
                            Column::always("Tài khoản"),
                            Column::from_sm("Tạo lúc"),
                            Column::from_xl("Cập nhật"),
                        ];
                        if may_manage {
                            columns.push(Column::right("Thao tác"));
                        }
                        view! { <DataTable columns=columns rows=build_rows() /> }.into_any()
                    }}
                </Panel>
            </div>

            {move || {
                if !client_open.get() {
                    return ().into_any();
                }
                view! {
                    <Drawer
                        open=Signal::derive(move || client_open.get())
                        title="Thêm khách hàng"
                        on_close=Callback::new(move |_: ()| set_client_open.set(false))
                    >
                        <form class="flex flex-col gap-3" on:submit=move |event| {
                            event.prevent_default();
                            submit_client.run(());
                        }>
                            <Input
                                id="client-name"
                                label="Tên khách hàng"
                                value=client_name.get()
                                placeholder="Công ty TNHH An Phát"
                                disabled=client_saving.get_untracked()
                                on_input=Callback::new(move |value| set_client_name.set(value))
                            />
                            {move || client_error.get().map(|message| view! {
                                <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                            })}
                            <div class="mt-2 flex items-center justify-end gap-2">
                                <Button
                                    variant=ButtonVariant::Secondary
                                    on_click=Callback::new(move |_: ()| set_client_open.set(false))
                                >
                                    "Huỷ"
                                </Button>
                                <Button
                                    variant=ButtonVariant::Primary
                                    disabled=client_saving.get_untracked()
                                    on_click=Callback::new(move |_: ()| submit_client.run(()))
                                >
                                    {move || if client_saving.get() { "Đang lưu…" } else { "Lưu" }}
                                </Button>
                            </div>
                        </form>
                    </Drawer>
                }
                .into_any()
            }}

            {move || {
                if !account_open.get() {
                    return ().into_any();
                }
                view! {
                    <Drawer
                        open=Signal::derive(move || account_open.get())
                        title=format!("Tạo tài khoản · {}", account_client_name.get())
                        on_close=Callback::new(move |_: ()| set_account_open.set(false))
                    >
                        <form class="flex flex-col gap-3" on:submit=move |event| {
                            event.prevent_default();
                            submit_account.run(());
                        }>
                            <Input
                                id="client-account-email"
                                label="Email"
                                value=account_email.get()
                                placeholder="email@khachhang.vn"
                                disabled=account_saving.get_untracked()
                                on_input=Callback::new(move |value| set_account_email.set(value))
                            />
                            <Input
                                id="client-account-name"
                                label="Họ tên"
                                value=account_full_name.get()
                                placeholder="Nguyễn Văn A"
                                disabled=account_saving.get_untracked()
                                on_input=Callback::new(move |value| set_account_full_name.set(value))
                            />
                            <Input
                                id="client-account-phone"
                                label="Số điện thoại"
                                value=account_phone.get()
                                placeholder="09xx xxx xxx"
                                disabled=account_saving.get_untracked()
                                on_input=Callback::new(move |value| set_account_phone.set(value))
                            />
                            <Input
                                id="client-account-password"
                                label="Mật khẩu"
                                type_="password"
                                value=account_password.get()
                                placeholder="Để trống để hệ thống tạo mật khẩu tạm"
                                disabled=account_saving.get_untracked()
                                on_input=Callback::new(move |value| set_account_password.set(value))
                            />
                            {move || account_error.get().map(|message| view! {
                                <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                            })}
                            <div class="mt-2 flex items-center justify-end gap-2">
                                <Button
                                    variant=ButtonVariant::Secondary
                                    on_click=Callback::new(move |_: ()| set_account_open.set(false))
                                >
                                    "Huỷ"
                                </Button>
                                <Button
                                    variant=ButtonVariant::Primary
                                    disabled=account_saving.get_untracked()
                                    on_click=Callback::new(move |_: ()| submit_account.run(()))
                                >
                                    {move || if account_saving.get() { "Đang lưu…" } else { "Tạo tài khoản" }}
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

#[component]
pub fn ApiKeys() -> impl IntoView {
    view! {
        <ResourcePage
            eyebrow="QUẢN TRỊ · API"
            title="API key"
            description="Khoá truy cập API của tenant. Gửi header X-API-Key (hoặc Authorization: Bearer <key>)."
            endpoint="/api-keys"
            portal=Portal::Tenant
            columns=vec![
                ColumnDef::new("Tên", Cell::Text("name")),
                ColumnDef::new("Tiền tố", Cell::Mono("prefix")),
                ColumnDef::new("Kích hoạt", Cell::Bool("isActive")),
                ColumnDef::new("Tạo lúc", Cell::DateTime("createdAt")).compact(),
                ColumnDef::new("Thu hồi", Cell::DateTime("revokedAt")).least(),
            ]
            empty_title="Chưa có API key"
            empty_description="Tạo khoá để tích hợp hệ thống ngoài."
            crud=CrudConfig::create_delete(API_KEY_FIELDS, "Tạo khoá")
                .with_write_permission("api-keys:manage")
        />
    }
}
