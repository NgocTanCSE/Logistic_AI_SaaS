//! Trang đăng nhập tenant.
//!
//! Luồng: nhập slug + email + mật khẩu → `POST /tenant/auth/login` với header
//! `x-tenant-slug` → lưu phiên → chuyển `/orders`.
//!
//! Validate phía client trước khi gọi mạng, để người dùng không phải chờ một
//! vòng request chỉ để biết mật khẩu quá ngắn.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::json;

use shared::api::{self, ApiError};
use shared::auth::{self, Portal, Session};
use shared::model::LoginResponse;
use ui::{Button, ButtonVariant, Input};

/// Validate form. Trả `(lỗi slug, lỗi email, lỗi mật khẩu)`.
///
/// Tách hàm để test được không cần DOM.
pub fn validate(
    slug: &str,
    email: &str,
    password: &str,
) -> (Option<String>, Option<String>, Option<String>) {
    let slug_error = if slug.trim().is_empty() {
        Some("Vui lòng nhập mã doanh nghiệp.".to_string())
    } else if !slug
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        Some("Mã doanh nghiệp chỉ gồm chữ thường, số, dấu gạch ngang hoặc gạch dưới.".to_string())
    } else {
        None
    };

    let email = email.trim();
    let email_error = if email.is_empty() {
        Some("Vui lòng nhập email.".to_string())
    } else if !email.contains('@') || email.starts_with('@') || email.ends_with('@') {
        Some("Email không hợp lệ.".to_string())
    } else {
        None
    };

    let password_error = if password.is_empty() {
        Some("Vui lòng nhập mật khẩu.".to_string())
    } else if password.len() < 8 {
        Some("Mật khẩu phải có ít nhất 8 ký tự.".to_string())
    } else {
        None
    };

    (slug_error, email_error, password_error)
}

#[component]
pub fn Login() -> impl IntoView {
    let (slug, set_slug) = signal("demo-logistics-vn".to_string());
    let (email, set_email) = signal(String::new());
    let (password, set_password) = signal(String::new());
    let (loading, set_loading) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (touched, set_touched) = signal(false);

    let errors = move || validate(&slug.get(), &email.get(), &password.get());

    let submit = move |_| {
        if loading.get_untracked() {
            return;
        }
        set_touched.set(true);
        let (slug_error, email_error, password_error) = errors();
        if slug_error.or(email_error).or(password_error).is_some() {
            return;
        }

        let slug_value = slug.get_untracked();
        let email_value = email.get_untracked();
        let password_value = password.get_untracked();

        set_loading.set(true);
        set_error.set(None);

        spawn_local(async move {
            let body = json!({ "email": email_value, "password": password_value });

            // Login là route public nhưng vẫn cần slug; gửi header thủ công vì
            // chưa có phiên để `api` tự gắn.
            let result = api::post_with_tenant_slug(
                Portal::Tenant,
                "/tenant/auth/login",
                &body,
                &slug_value,
            )
            .await;

            match result {
                Ok(value) => match serde_json::from_value::<LoginResponse>(value) {
                    Ok(login) if login.ok && !login.access_token.is_empty() => {
                        auth::save(
                            Portal::Tenant,
                            &Session {
                                token: login.access_token,
                                role: login.role,
                                slug: if login.slug.is_empty() {
                                    slug_value
                                } else {
                                    login.slug
                                },
                                email: email_value,
                            },
                        );
                        if let Some(window) = web_sys::window() {
                            let _ = window.location().set_href("/orders");
                        }
                    }
                    Ok(_) => {
                        set_error.set(Some(
                            "Máy chủ không trả access token. Kiểm tra lại mã doanh nghiệp."
                                .to_string(),
                        ));
                        set_loading.set(false);
                    }
                    Err(_) => {
                        set_error.set(Some("Phản hồi đăng nhập không đúng định dạng.".to_string()));
                        set_loading.set(false);
                    }
                },
                Err(ApiError::Unauthorized) => {
                    set_error.set(Some("Email hoặc mật khẩu không đúng.".to_string()));
                    set_loading.set(false);
                }
                Err(error) => {
                    set_error.set(Some(error.message()));
                    set_loading.set(false);
                }
            }
        });
    };

    view! {
        <div class="flex min-h-[100dvh] items-center justify-center bg-canvas px-4 py-10">
            <div class="w-full max-w-[380px]">
                <div class="mb-6 flex flex-col leading-none">
                    <span class="font-editorial text-[30px] font-semibold tracking-[-0.015em] text-ink">
                        "SmartLogi"
                    </span>
                    <span class="mt-1 text-[9px] font-semibold uppercase tracking-[0.18em] text-ink-faint">
                        "Bàn giao ca và điều hành vận hành"
                    </span>
                </div>

                <form
                    class="space-y-3 border-t border-line pt-5"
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
                        error=move || {
                            if !touched.get() {
                                return String::new();
                            }
                            errors().2.unwrap_or_default()
                        }
                        on_input=Callback::new(move |value| set_password.set(value))
                    />

                    {move || error.get().map(|message| view! {
                        <div class="border-l-2 border-danger bg-surface px-3 py-2 text-[11px] text-danger">
                            {message}
                        </div>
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
                        <a href="/forgot-password" class="font-medium text-accent underline decoration-accent/30 underline-offset-2">
                            "Đặt lại bằng email"
                        </a>
                    </p>
                </form>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_form_has_no_errors() {
        let (slug, email, password) = validate("demo_logistics_vn", "lan@demo.vn", "matkhau123");
        assert!(slug.is_none() && email.is_none() && password.is_none());
    }

    #[test]
    fn empty_fields_are_reported() {
        let (slug, email, password) = validate("", "", "");
        assert_eq!(slug.as_deref(), Some("Vui lòng nhập mã doanh nghiệp."));
        assert_eq!(email.as_deref(), Some("Vui lòng nhập email."));
        assert_eq!(password.as_deref(), Some("Vui lòng nhập mật khẩu."));
    }

    #[test]
    fn slug_rejects_uppercase_and_spaces() {
        let (slug, ..) = validate("Demo Logistics", "a@b.c", "matkhau123");
        assert!(slug.is_some(), "slug phải bị chặn");
    }

    #[test]
    fn email_must_contain_at_sign() {
        let (_, email, _) = validate("demo", "khong-co-a-cong", "matkhau123");
        assert_eq!(email.as_deref(), Some("Email không hợp lệ."));

        let (_, email, _) = validate("demo", "@demo.vn", "matkhau123");
        assert!(email.is_some(), "thiếu phần trước @");

        let (_, email, _) = validate("demo", "lan@", "matkhau123");
        assert!(email.is_some(), "thiếu phần sau @");
    }

    #[test]
    fn password_shorter_than_eight_is_rejected() {
        let (_, _, password) = validate("demo", "a@b.c", "1234567");
        assert_eq!(
            password.as_deref(),
            Some("Mật khẩu phải có ít nhất 8 ký tự.")
        );
    }
}
