//! Đăng nhập Customer Portal: `POST /client/auth/login` + header slug.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::json;

use shared::api::{self, ApiError};
use shared::auth::{self, Portal, Session};
use shared::model::LoginResponse;
use ui::{Button, ButtonVariant, Input};

pub fn validate(slug: &str, email: &str, password: &str) -> Option<String> {
    if slug.trim().is_empty() {
        return Some("Vui lòng nhập mã doanh nghiệp.".to_string());
    }
    if !email.contains('@') || email.trim().is_empty() {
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
                Portal::Customer,
                "/client/auth/login",
                &body,
                slug_value.trim(),
            )
            .await
            {
                Ok(value) => match serde_json::from_value::<LoginResponse>(value) {
                    Ok(login) if login.ok && !login.access_token.is_empty() => {
                        auth::save(
                            Portal::Customer,
                            &Session {
                                token: login.access_token,
                                role: login.role,
                                slug: slug_value.trim().to_string(),
                                email: email_value.trim().to_string(),
                            },
                        );
                        if let Some(window) = web_sys::window() {
                            let _ = window.location().set_href("/client/orders");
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
        <section class="mx-auto flex min-h-[100dvh] max-w-md flex-col justify-center px-4">
            <p class="text-[10px] font-semibold uppercase tracking-[0.18em] text-ink-faint">
                "CUSTOMER PORTAL"
            </p>
            <h1 class="mt-2 font-editorial text-[32px] font-semibold leading-none text-ink">
                "Đăng nhập"
            </h1>
            <p class="mt-3 text-[12px] leading-5 text-ink-soft">
                "Dùng tài khoản khách hàng do doanh nghiệp cấp."
            </p>

            <form class="mt-8 flex flex-col gap-4" on:submit=move |event| { event.prevent_default(); submit(()); }>
                <Input
                    id="customer-slug"
                    label="Mã doanh nghiệp"
                    value=slug.get()
                    on_input=Callback::new(move |value: String| set_slug.set(value))
                />
                <Input
                    id="customer-email"
                    label="Email"
                    value=email.get()
                    on_input=Callback::new(move |value: String| set_email.set(value))
                />
                <Input
                    id="customer-password"
                    label="Mật khẩu"
                    type_="password"
                    value=password.get()
                    on_input=Callback::new(move |value: String| set_password.set(value))
                />

                {move || error.get().map(|message| view! {
                    <p role="alert" class="text-[12px] text-danger">{message}</p>
                })}

                <Button
                    variant=ButtonVariant::Primary
                    disabled=loading.get()
                    on_click=Callback::new(move |_| submit(()))
                >
                    {if loading.get() { "Đang đăng nhập…" } else { "Đăng nhập" }}
                </Button>
                <a href="/client/forgot-password" class="text-center text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2">
                    "Quên mật khẩu?"
                </a>
            </form>
        </section>
    }
}
