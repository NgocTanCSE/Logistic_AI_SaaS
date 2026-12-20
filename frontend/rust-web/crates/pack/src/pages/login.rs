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

//! Chế độ: LÀM — form đăng nhập Pack Station. Khuôn `shell::LoginSplit`:
//! statement + 3 điểm tin cậy bên trái, form bên phải; nhỏ hơn md chỉ còn
//! form. Dùng `POST /tenant/auth/login` với `x-portal: pack-station`.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::json;

use shared::api::{self, ApiError};
use shared::auth::{self, Portal, Session};
use shared::model::LoginResponse;
use ui::{Button, ButtonVariant, Input, PartialBanner, StatusTone};

pub fn validate(slug: &str, email: &str, password: &str) -> Option<String> {
    if slug.trim().is_empty() {
        return Some("Vui lòng nhập mã doanh nghiệp.".to_string());
    }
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
    let (slug, set_slug) = signal(String::new());
    let (email, set_email) = signal(String::new());
    let (password, set_password) = signal(String::new());
    let (loading, set_loading) = signal(false);
    let (error, set_error) = signal(None::<String>);

    let submit = move |_| {
        if loading.get_untracked() {
            return;
        }
        let slug_value = slug.get_untracked();
        let email_value = email.get_untracked();
        let password_value = password.get_untracked();

        if let Some(message) = validate(&slug_value, &email_value, &password_value) {
            set_error.set(Some(message));
            return;
        }

        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            let body = json!({ "email": email_value.trim(), "password": password_value });
            match api::post_with_tenant_slug(
                Portal::Pack,
                "/tenant/auth/login",
                &body,
                slug_value.trim(),
            )
            .await
            {
                Ok(value) => match serde_json::from_value::<LoginResponse>(value) {
                    Ok(login) if login.ok && !login.access_token.is_empty() => {
                        auth::save(
                            Portal::Pack,
                            &Session {
                                token: login.access_token,
                                role: login.role,
                                slug: slug_value.trim().to_string(),
                                email: email_value.trim().to_string(),
                                permissions: login.permissions,
                                apps: login.apps,
                            },
                        );
                        if let Some(window) = web_sys::window() {
                            let target = auth::landing_target_own(Portal::Pack, &login.landing);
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
            title="Một sổ cho đơn, kho và chuyến."
            description="Đăng nhập để xem việc cần làm hôm nay."
            proofs=vec![
                (
                    "Đơn và tồn kho".to_string(),
                    "Cùng một nguồn, cập nhật theo thời gian thực.".to_string(),
                ),
                (
                    "Chuyến và tài xế".to_string(),
                    "Điều phối, theo dõi, đối soát COD.".to_string(),
                ),
                (
                    "Phân quyền theo vai".to_string(),
                    "Mỗi người chỉ thấy việc của mình.".to_string(),
                ),
            ]
            badge="PACK STATION"
            heading="Đăng nhập trạm đóng gói"
            hint="Quét SKU, chốt kiện và theo dõi nhật ký."
        >
            <form class="space-y-4" on:submit=move |event| { event.prevent_default(); submit(()); }>
                <Input id="pack-slug" label="Mã doanh nghiệp" value=slug.get()
                    on_input=Callback::new(move |value: String| set_slug.set(value)) />
                <Input id="pack-email" label="Email" value=email.get()
                    on_input=Callback::new(move |value: String| set_email.set(value)) />
                <Input id="pack-password" label="Mật khẩu" type_="password" value=password.get()
                    on_input=Callback::new(move |value: String| set_password.set(value)) />

                {move || error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}

                <Button variant=ButtonVariant::Primary disabled=loading.get()
                    on_click=Callback::new(move |_| submit(()))>
                    {if loading.get() { "Đang đăng nhập…" } else { "Đăng nhập" }}
                </Button>
                <a href=Portal::Pack.href("/forgot-password") class="text-center text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2">
                    "Quên mật khẩu?"
                </a>
            </form>
        </shell::LoginSplit>
    }
}
