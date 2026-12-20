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
    // Nhân viên kho/điều phối/kế toán dùng chung phiên với portal tenant
    // (`Portal::shares_staff_session`), nên mã doanh nghiệp phải là slug đã
    // nhớ của chính tenant đó. Hardcode "demo-logistics-vn" khiến tenant thật
    // đăng nhập portal kho bị đẩy sang tenant demo — và không khớp với ô slug
    // của portal tenant, nơi đã đọc từ localStorage.
    let (slug, set_slug) = signal(auth::remembered_slug());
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
                Portal::Warehouse,
                "/tenant/auth/login",
                &body,
                slug_value.trim(),
            )
            .await
            {
                Ok(value) => match serde_json::from_value::<LoginResponse>(value) {
                    Ok(login) if login.ok && !login.access_token.is_empty() => {
                        auth::save(
                            Portal::Warehouse,
                            &Session {
                                token: login.access_token,
                                role: login.role,
                                slug: if login.slug.is_empty() {
                                    slug_value.trim().to_string()
                                } else {
                                    login.slug
                                },
                                email: email_value.trim().to_string(),
                                permissions: login.permissions,
                                apps: login.apps,
                            },
                        );
                        if let Some(window) = web_sys::window() {
                            let target =
                                auth::landing_target_own(Portal::Warehouse, &login.landing);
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
                Err(ApiError::Forbidden) => {
                    set_error.set(Some("Tài khoản này không thuộc site kho.".to_string()))
                }
                Err(other) => set_error.set(Some(other.message())),
            }
            set_loading.set(false);
        });
    };

    view! {
        <shell::LoginSplit
            title="Nhận, cất, soạn và đóng hàng trong một ca."
            description="Đăng nhập để mở hàng chờ của kho hôm nay."
            proofs=vec![
                (
                    "Việc trong ca".to_string(),
                    "Hàng chờ nhận, soạn, kiểm kê và việc quá hạn.".to_string(),
                ),
                (
                    "Tồn kho thật".to_string(),
                    "Mỗi lần nhận, chuyển, điều chỉnh đều ghi sổ.".to_string(),
                ),
                (
                    "Ca và thiết bị".to_string(),
                    "Mở ca, đóng ca, mượn trả thiết bị quét.".to_string(),
                ),
            ]
            badge="KHO VẬN HÀNH"
            heading="Đăng nhập kho"
            hint="Mở hàng chờ trong ca, tồn kho và thiết bị quét."
        >
            <form
                class="space-y-3"
                on:submit=move |event| {
                    event.prevent_default();
                    submit(());
                }
            >
                <Input
                    id="login-slug"
                    label="Mã doanh nghiệp"
                    value=slug.get()
                    placeholder="demo-logistics-vn"
                    disabled=loading.get()
                    on_input=Callback::new(move |value| set_slug.set(value))
                />
                <Input
                    id="login-email"
                    label="Email"
                    type_="email"
                    value=email.get()
                    placeholder="email@doanh nghiep.vn"
                    disabled=loading.get()
                    on_input=Callback::new(move |value| set_email.set(value))
                />
                <Input
                    id="login-password"
                    label="Mật khẩu"
                    type_="password"
                    value=password.get()
                    placeholder="Tối thiểu 8 ký tự"
                    disabled=loading.get()
                    on_input=Callback::new(move |value| set_password.set(value))
                />

                {move || error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}

                <Button
                    variant=ButtonVariant::Primary
                    disabled=loading.get()
                    on_click=Callback::new(move |_| submit(()))
                >
                    {move || if loading.get() { "Đang đăng nhập…" } else { "Đăng nhập" }}
                </Button>

                <p class="pt-1 text-[11px] text-ink-faint">
                    "Quên mật khẩu? "
                    <a href=Portal::Warehouse.href("/forgot-password") class="font-medium text-accent underline decoration-accent/30 underline-offset-2">
                        "Đặt lại bằng email"
                    </a>
                </p>
            </form>
        </shell::LoginSplit>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_form_has_no_error() {
        assert!(validate("demo-logistics-vn", "manager@warehouse.vn", "matkhau123").is_none());
    }

    #[test]
    fn empty_fields_are_rejected() {
        assert!(validate("", "a@b.c", "matkhau123").is_some());
        assert!(validate("demo", "", "matkhau123").is_some());
        assert!(validate("demo", "a@b.c", "").is_some());
    }

    #[test]
    fn short_password_is_rejected() {
        assert!(validate("demo", "a@b.c", "1234567").is_some());
    }
}
