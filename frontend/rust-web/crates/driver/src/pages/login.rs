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

//! Đăng nhập ứng dụng tài xế — `POST /mobile/auth/login` với header `x-tenant-slug`.
//!
//! Khác 3 portal web: tài khoản tài xế đăng nhập qua nhánh `mobile` (JWT có
//! `role = DRIVER`), đúng hợp đồng mà bản React Native đang dùng nên không phải
//! đổi tài khoản khi chuyển sang bản PWA.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::json;

use shared::api::{self, ApiError};
use shared::auth::{self, Portal, Session};
use shared::model::LoginResponse;
use ui::{PartialBanner, StatusTone};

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

fn field(
    id: &'static str,
    label: &'static str,
    input_type: &'static str,
    autocomplete: &'static str,
    value: ReadSignal<String>,
    set_value: WriteSignal<String>,
    placeholder: &'static str,
) -> impl IntoView {
    view! {
        <div class="flex flex-col gap-1.5">
            <label for=id class="text-[12px] font-medium text-ink-soft">{label}</label>
            <input
                id=id
                type=input_type
                autocomplete=autocomplete
                placeholder=placeholder
                class="h-11 w-full rounded-[9px] border border-line bg-surface px-3.5 text-[14px] text-ink outline-none transition-colors placeholder:text-ink-faint focus:border-accent focus:ring-2 focus:ring-accent/15"
                prop:value=move || value.get()
                on:input=move |event| set_value.set(event_target_value(&event))
            />
        </div>
    }
}

#[component]
pub fn Login() -> impl IntoView {
    let (slug, set_slug) = signal(String::new());
    let (email, set_email) = signal(String::new());
    let (password, set_password) = signal(String::new());
    let (loading, set_loading) = signal(false);
    let (error, set_error) = signal(None::<String>);

    let submit = Callback::new(move |_: ()| {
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
                Portal::Driver,
                "/mobile/auth/login",
                &body,
                slug_value.trim(),
            )
            .await
            {
                Ok(value) => match serde_json::from_value::<LoginResponse>(value) {
                    Ok(login) if !login.access_token.is_empty() => {
                        auth::save(
                            Portal::Driver,
                            &Session {
                                token: login.access_token.clone(),
                                role: if login.role.is_empty() {
                                    "DRIVER".to_string()
                                } else {
                                    login.role.clone()
                                },
                                slug: slug_value.trim().to_string(),
                                email: email_value.trim().to_string(),
                                permissions: login.permissions.clone(),
                                apps: login.apps,
                            },
                        );
                        if let Some(window) = web_sys::window() {
                            let target = auth::landing_target(Portal::Driver, &login.landing);
                            let _ = window.location().set_href(&target);
                        }
                    }
                    _ => {
                        set_error.set(Some(
                            "Máy chủ không trả access token. Kiểm tra lại tài khoản.".to_string(),
                        ));
                        set_loading.set(false);
                    }
                },
                Err(err) => {
                    set_error.set(Some(match err {
                        ApiError::Unauthorized => "Email hoặc mật khẩu không đúng.".to_string(),
                        other => other.message(),
                    }));
                    set_loading.set(false);
                }
            }
        });
    });

    view! {
        <shell::LoginSplit
            title="Một tay lái, một sổ chuyến."
            description="Đăng nhập bằng tài khoản doanh nghiệp cấp để xem chuyến, xác nhận giao hàng và nộp COD."
            proofs=vec![
                ("Chuyến trong ngày".to_string(), "Điểm kế tiếp và tiến độ cập nhật khi bạn xác nhận.".to_string()),
                ("Ảnh giao hàng".to_string(), "Chụp tại điểm giao, gắn thẳng vào mã giao.".to_string()),
                ("COD phải nộp".to_string(), "Số phải thu hiện ngay trên chuyến, không tính tay.".to_string()),
            ]
            badge="ỨNG DỤNG TÀI XẾ"
            heading="Đăng nhập tài xế"
            hint="Chuyến trong ngày, xác nhận giao và nộp COD."
        >
            {move || error.get().map(|message| view! {
                <div class="mb-4">
                    <PartialBanner tone=StatusTone::Danger>
                        <span>{message}</span>
                    </PartialBanner>
                </div>
            })}

            <form class="space-y-3" on:submit=move |event| {
                event.prevent_default();
                submit.run(());
            }>
                {field("slug", "Mã doanh nghiệp", "text", "organization", slug, set_slug, "demo-logistics")}
                {field("email", "Email", "email", "username", email, set_email, "")}
                {field("password", "Mật khẩu", "password", "current-password", password, set_password, "")}
                <button
                    type="submit"
                    class="h-11 w-full rounded-[9px] bg-ink text-[14px] font-semibold text-surface transition-colors hover:bg-ink/90 disabled:opacity-50"
                    disabled=move || loading.get()
                >
                    {move || if loading.get() { "Đang đăng nhập…" } else { "Đăng nhập" }}
                </button>
            </form>

            <p class="mt-5 text-[12px] text-ink-soft">
                "Quên mật khẩu? "
                <a class="text-accent underline" href=Portal::Driver.href("/forgot-password")>"Đặt lại mật khẩu"</a>
            </p>

            <p class="mt-6 text-[11px] leading-4 text-ink-faint">
                "Ứng dụng chạy dạng web (PWA): có thể thêm vào màn hình chính để mở như ứng dụng."
            </p>
        </shell::LoginSplit>
    }
}
