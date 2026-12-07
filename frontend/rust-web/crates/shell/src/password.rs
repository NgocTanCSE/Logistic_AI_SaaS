//! Trang quên / đặt lại mật khẩu dùng chung cho 4 portal.
//!
//! Luồng giống bản Next:
//! `POST {prefix}/forgot-password` nhận email (tenant/pack kèm mã doanh nghiệp),
//! `POST {prefix}/reset-password` nhận email + token trong email + mật khẩu mới.
//! Backend đã có route; phần gửi email thật vẫn là việc của hạ tầng.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::json;

use shared::api::{self, ApiError};
use shared::auth::Portal;
use ui::{Button, ButtonVariant, EditorialPageHeader, EmptyNote, Input};

fn portal_label(portal: Portal) -> &'static str {
    match portal {
        Portal::Tenant => "BÀN GIAO CA VÀ ĐIỀU HÀNH VẬN HÀNH",
        Portal::Customer => "CUSTOMER PORTAL",
        Portal::Pack => "PACK STATION",
        Portal::Admin => "SUPER ADMIN",
        Portal::Driver => "TÀI XẾ",
    }
}

fn valid_email(email: &str) -> bool {
    let email = email.trim();
    !email.is_empty() && email.contains('@') && !email.starts_with('@') && !email.ends_with('@')
}

async fn post_public(
    portal: Portal,
    endpoint: &str,
    body: &serde_json::Value,
    slug: &str,
    require_slug: bool,
) -> Result<serde_json::Value, ApiError> {
    if require_slug {
        api::post_with_tenant_slug(portal, endpoint, body, slug).await
    } else {
        api::post(portal, endpoint, body).await
    }
}

#[component]
pub fn ForgotPassword(
    portal: Portal,
    #[prop(into)] endpoint: String,
    #[prop(into)] login_path: String,
    #[prop(default = false)] require_slug: bool,
    #[prop(default = false)] standalone: bool,
) -> impl IntoView {
    let (slug, set_slug) = signal(String::new());
    let (email, set_email) = signal(String::new());
    let (loading, set_loading) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (sent, set_sent) = signal(false);

    let submit = Callback::new(move |_: ()| {
        if loading.get_untracked() {
            return;
        }
        let slug_value = slug.get_untracked();
        let email_value = email.get_untracked();
        if require_slug && slug_value.trim().is_empty() {
            set_error.set(Some("Vui lòng nhập mã doanh nghiệp.".to_string()));
            return;
        }
        if !valid_email(&email_value) {
            set_error.set(Some("Email không hợp lệ.".to_string()));
            return;
        }

        set_loading.set(true);
        set_error.set(None);
        let endpoint = endpoint.clone();
        spawn_local(async move {
            let body = json!({ "email": email_value.trim() });
            match post_public(portal, &endpoint, &body, slug_value.trim(), require_slug).await {
                Ok(_) => set_sent.set(true),
                Err(ApiError::NotFound(_)) => {
                    // Backend luôn trả "nếu email tồn tại" để không dò tài khoản;
                    // 404 ở đây là route chưa gắn, không phải email sai.
                    set_error.set(Some(
                        "Máy chủ chưa bật chức năng gửi email đặt lại mật khẩu.".to_string(),
                    ));
                }
                Err(err) => set_error.set(Some(err.message())),
            }
            set_loading.set(false);
        });
    });

    let body = view! {
        <p class="text-[10px] font-semibold uppercase tracking-[0.18em] text-ink-faint">
            {portal_label(portal)}
        </p>
        <h1 class="mt-2 font-editorial text-[32px] font-semibold leading-none text-ink">
            "Quên mật khẩu"
        </h1>
        <p class="mt-3 text-[12px] leading-5 text-ink-soft">
            "Nhập email đã đăng ký. Nếu tài khoản tồn tại, liên kết đặt lại mật khẩu sẽ được gửi."
        </p>

        {move || if sent.get() {
            view! {
                <div class="mt-6 space-y-4">
                    <EmptyNote>
                        "Đã gửi yêu cầu tới "
                        <strong class="text-ink">{email.get()}</strong>
                        ". Kiểm tra hộp thư và thư mục spam."
                    </EmptyNote>
                    <a href=login_path.clone() class="text-[12px] font-medium text-accent underline decoration-accent/30 underline-offset-2">
                        "Về trang đăng nhập"
                    </a>
                </div>
            }.into_any()
        } else {
            view! {
                <form class="mt-8 flex flex-col gap-4" on:submit=move |event| {
                    event.prevent_default();
                    submit.run(());
                }>
                    {require_slug.then(|| view! {
                        <Input
                            id="forgot-slug"
                            label="Mã doanh nghiệp"
                            value=slug.get()
                            placeholder="demo_logistics_vn"
                            disabled=loading.get()
                            on_input=Callback::new(move |value: String| set_slug.set(value))
                        />
                    })}
                    <Input
                        id="forgot-email"
                        label="Email"
                        type_="email"
                        value=email.get()
                        placeholder="email@doanh nghiep.vn"
                        disabled=loading.get()
                        on_input=Callback::new(move |value: String| set_email.set(value))
                    />
                    {move || error.get().map(|message| view! {
                        <p role="alert" class="border-l-2 border-danger py-1 pl-3 text-[12px] text-danger">
                            {message}
                        </p>
                    })}
                    <Button
                        variant=ButtonVariant::Primary
                        disabled=loading.get()
                        on_click=submit
                    >
                        {move || if loading.get() { "Đang gửi…" } else { "Gửi liên kết" }}
                    </Button>
                    <a href=login_path.clone() class="text-center text-[11px] font-medium text-ink-soft hover:text-ink">
                        "Quay lại đăng nhập"
                    </a>
                </form>
            }.into_any()
        }}
    };

    if standalone {
        view! {
            <section class="mx-auto flex min-h-[100dvh] max-w-md flex-col justify-center px-4">
                {body}
            </section>
        }
        .into_any()
    } else {
        view! {
            <section class="py-2">
                <EditorialPageHeader
                    eyebrow="TÀI KHOẢN"
                    title="Quên mật khẩu"
                    description="Gửi liên kết đặt lại mật khẩu về email đã đăng ký."
                />
                <div class="mt-6 max-w-md">{body}</div>
            </section>
        }
        .into_any()
    }
}

#[component]
pub fn ResetPassword(
    portal: Portal,
    #[prop(into)] endpoint: String,
    #[prop(into)] login_path: String,
    #[prop(default = false)] require_slug: bool,
    #[prop(default = false)] standalone: bool,
) -> impl IntoView {
    let (slug, set_slug) = signal(String::new());
    let (email, set_email) = signal(String::new());
    let (token, set_token) = signal(String::new());
    let (password, set_password) = signal(String::new());
    let (confirm, set_confirm) = signal(String::new());
    let (loading, set_loading) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (done, set_done) = signal(false);

    let submit = Callback::new(move |_: ()| {
        if loading.get_untracked() {
            return;
        }
        let slug_value = slug.get_untracked();
        let email_value = email.get_untracked();
        let token_value = token.get_untracked();
        let password_value = password.get_untracked();
        let confirm_value = confirm.get_untracked();

        if require_slug && slug_value.trim().is_empty() {
            set_error.set(Some("Vui lòng nhập mã doanh nghiệp.".to_string()));
            return;
        }
        if !valid_email(&email_value) {
            set_error.set(Some("Email không hợp lệ.".to_string()));
            return;
        }
        if token_value.trim().is_empty() {
            set_error.set(Some("Vui lòng dán token trong email.".to_string()));
            return;
        }
        if password_value.len() < 8 {
            set_error.set(Some("Mật khẩu phải có ít nhất 8 ký tự.".to_string()));
            return;
        }
        if password_value != confirm_value {
            set_error.set(Some("Mật khẩu nhập lại không khớp.".to_string()));
            return;
        }

        set_loading.set(true);
        set_error.set(None);
        let endpoint = endpoint.clone();
        spawn_local(async move {
            let body = json!({
                "email": email_value.trim(),
                "token": token_value.trim(),
                "password": password_value,
            });
            match post_public(portal, &endpoint, &body, slug_value.trim(), require_slug).await {
                Ok(_) => set_done.set(true),
                Err(err) => set_error.set(Some(err.message())),
            }
            set_loading.set(false);
        });
    });

    let body = view! {
        <p class="text-[10px] font-semibold uppercase tracking-[0.18em] text-ink-faint">
            {portal_label(portal)}
        </p>
        <h1 class="mt-2 font-editorial text-[32px] font-semibold leading-none text-ink">
            "Đặt lại mật khẩu"
        </h1>
        <p class="mt-3 text-[12px] leading-5 text-ink-soft">
            "Dán token trong email đặt lại mật khẩu và chọn mật khẩu mới."
        </p>

        {move || if done.get() {
            view! {
                <div class="mt-6 space-y-4">
                    <EmptyNote>"Mật khẩu đã được đặt lại. Đăng nhập bằng mật khẩu mới."</EmptyNote>
                    <a href=login_path.clone() class="text-[12px] font-medium text-accent underline decoration-accent/30 underline-offset-2">
                        "Về trang đăng nhập"
                    </a>
                </div>
            }.into_any()
        } else {
            view! {
                <form class="mt-8 flex flex-col gap-4" on:submit=move |event| {
                    event.prevent_default();
                    submit.run(());
                }>
                    {require_slug.then(|| view! {
                        <Input
                            id="reset-slug"
                            label="Mã doanh nghiệp"
                            value=slug.get()
                            placeholder="demo_logistics_vn"
                            disabled=loading.get()
                            on_input=Callback::new(move |value: String| set_slug.set(value))
                        />
                    })}
                    <Input
                        id="reset-email"
                        label="Email"
                        type_="email"
                        value=email.get()
                        placeholder="email@doanh nghiep.vn"
                        disabled=loading.get()
                        on_input=Callback::new(move |value: String| set_email.set(value))
                    />
                    <Input
                        id="reset-token"
                        label="Token trong email"
                        value=token.get()
                        placeholder="Dán token"
                        disabled=loading.get()
                        on_input=Callback::new(move |value: String| set_token.set(value))
                    />
                    <Input
                        id="reset-password"
                        label="Mật khẩu mới"
                        type_="password"
                        value=password.get()
                        placeholder="Tối thiểu 8 ký tự"
                        disabled=loading.get()
                        on_input=Callback::new(move |value: String| set_password.set(value))
                    />
                    <Input
                        id="reset-confirm"
                        label="Nhập lại mật khẩu"
                        type_="password"
                        value=confirm.get()
                        disabled=loading.get()
                        on_input=Callback::new(move |value: String| set_confirm.set(value))
                    />
                    {move || error.get().map(|message| view! {
                        <p role="alert" class="border-l-2 border-danger py-1 pl-3 text-[12px] text-danger">
                            {message}
                        </p>
                    })}
                    <Button
                        variant=ButtonVariant::Primary
                        disabled=loading.get()
                        on_click=submit
                    >
                        {move || if loading.get() { "Đang lưu…" } else { "Đặt lại mật khẩu" }}
                    </Button>
                    <a href=login_path.clone() class="text-center text-[11px] font-medium text-ink-soft hover:text-ink">
                        "Quay lại đăng nhập"
                    </a>
                </form>
            }.into_any()
        }}
    };

    if standalone {
        view! {
            <section class="mx-auto flex min-h-[100dvh] max-w-md flex-col justify-center px-4">
                {body}
            </section>
        }
        .into_any()
    } else {
        view! {
            <section class="py-2">
                <EditorialPageHeader
                    eyebrow="TÀI KHOẢN"
                    title="Đặt lại mật khẩu"
                    description="Dùng token trong email để chọn mật khẩu mới."
                />
                <div class="mt-6 max-w-md">{body}</div>
            </section>
        }
        .into_any()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_validation_rejects_obvious_typos() {
        assert!(valid_email("lan@demo.vn"));
        assert!(!valid_email(""));
        assert!(!valid_email("demo.vn"));
        assert!(!valid_email("@demo.vn"));
        assert!(!valid_email("lan@"));
    }
}
