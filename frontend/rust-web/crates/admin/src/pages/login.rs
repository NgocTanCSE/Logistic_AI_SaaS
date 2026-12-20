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

//! Đăng nhập Super Admin: `POST /admin/auth/login`.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::json;

use shared::api::{self, ApiError};
use shared::auth::{self, Portal, Session};
use shared::model::LoginResponse;
use ui::{Button, ButtonVariant, Input};

pub fn validate(email: &str, password: &str) -> Option<String> {
    if !email.contains('@') {
        return Some("Email không hợp lệ.".to_string());
    }
    if password.len() < 8 {
        return Some("Mật khẩu phải có ít nhất 8 ký tự.".to_string());
    }
    None
}

#[component]
pub fn Login() -> impl IntoView {
    let (email, set_email) = signal(String::new());
    let (password, set_password) = signal(String::new());
    let (loading, set_loading) = signal(false);
    let (error, set_error) = signal(None::<String>);

    let submit = move |_| {
        if loading.get_untracked() {
            return;
        }
        let email_value = email.get_untracked();
        let password_value = password.get_untracked();
        if let Some(message) = validate(&email_value, &password_value) {
            set_error.set(Some(message));
            return;
        }

        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            let body = json!({ "email": email_value.trim(), "password": password_value });
            match api::post(Portal::Admin, "/admin/auth/login", &body).await {
                Ok(value) => match serde_json::from_value::<LoginResponse>(value) {
                    Ok(login) if login.ok && !login.access_token.is_empty() => {
                        auth::save(
                            Portal::Admin,
                            &Session {
                                token: login.access_token,
                                role: login.role,
                                slug: String::new(),
                                email: email_value.trim().to_string(),
                                permissions: login.permissions,
                                apps: login.apps,
                            },
                        );
                        if let Some(window) = web_sys::window() {
                            let target = auth::landing_target_own(Portal::Admin, &login.landing);
                            let _ = window.location().set_href(&target);
                        }
                    }
                    Ok(_) => set_error.set(Some("Máy chủ không trả access token.".to_string())),
                    Err(err) => {
                        set_error.set(Some(format!("Phản hồi không đúng định dạng: {err}")))
                    }
                },
                Err(ApiError::Unauthorized) => {
                    set_error.set(Some("Email hoặc mật khẩu không đúng.".to_string()))
                }
                Err(other) => set_error.set(Some(other.message())),
            }
            set_loading.set(false);
        });
    };

    view! {
        <shell::LoginSplit
            title="Quản trị toàn bộ nền tảng từ một sổ — tenant, đơn hàng và doanh thu."
            description="Tài khoản quản trị nền tảng. Không dùng tài khoản tenant."
            proofs=vec![
                (
                    "Xem xuyên tenant".to_string(),
                    "Danh sách tenant, đơn hàng và doanh thu toàn nền tảng ở một chỗ.".to_string(),
                ),
                (
                    "Tạo đơn thay khách".to_string(),
                    "Nhập người nhận, chọn sản phẩm — mã vận đơn do hệ thống sinh.".to_string(),
                ),
                (
                    "Tải hàng loạt".to_string(),
                    "Chọn file .csv/.xlsx, chọn tenant đích, kết quả từng dòng.".to_string(),
                ),
            ]
            badge="SUPER ADMIN"
            heading="Đăng nhập quản trị"
            hint="Quản trị tenant, đơn hàng và doanh thu nền tảng."
        >
            <form class="flex flex-col gap-4" on:submit=move |event| { event.prevent_default(); submit(()); }>
                <Input id="admin-email" label="Email" value=email.get()
                    on_input=Callback::new(move |value: String| set_email.set(value)) />
                <Input id="admin-password" label="Mật khẩu" type_="password" value=password.get()
                    on_input=Callback::new(move |value: String| set_password.set(value)) />

                {move || error.get().map(|message| view! {
                    <p role="alert" class="text-[12px] text-danger">{message}</p>
                })}

                <Button variant=ButtonVariant::Primary disabled=loading.get()
                    on_click=Callback::new(move |_| submit(()))>
                    {if loading.get() { "Đang đăng nhập…" } else { "Đăng nhập" }}
                </Button>
                <a href=Portal::Admin.href("/forgot-password") class="text-center text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2">
                    "Quên mật khẩu?"
                </a>
            </form>
        </shell::LoginSplit>
    }
}
