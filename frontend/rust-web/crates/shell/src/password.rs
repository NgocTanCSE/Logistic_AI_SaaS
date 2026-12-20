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

//! Trang quên / đặt lại mật khẩu dùng chung cho 8 portal.
//!
//! Luồng giống bản Next:
//! `POST {prefix}/forgot-password` nhận email (tenant/pack kèm mã doanh nghiệp),
//! `POST {prefix}/reset-password` nhận email + token trong email + mật khẩu mới.
//! Liên kết trong email có dạng `.../reset-password?token=...&email=...`; trang
//! đặt lại mật khẩu đọc sẵn hai tham số này để điền sẵn form, người dùng vẫn
//! sửa/dán tay được. Không ghi token ra console.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::json;

use shared::api::{self, ApiError};
use shared::auth::Portal;
use ui::{Button, ButtonVariant, Input, PageBar, Panel, PartialBanner, StatusTone};

use crate::search::query_param;

fn portal_label(portal: Portal) -> &'static str {
    match portal {
        Portal::Tenant => "BÀN GIAO CA VÀ ĐIỀU HÀNH VẬN HÀNH",
        Portal::Warehouse => "KHO VẬN HÀNH",
        Portal::Logistics => "ĐIỀU PHỐI VẬN TẢI",
        Portal::Accounting => "KẾ TOÁN VÀ ĐỐI SOÁT",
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

/// Token + email điền sẵn từ query string của liên kết đặt lại mật khẩu.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct ResetPrefill {
    email: String,
    token: String,
}

/// Đọc `token` và `email` từ query string (`?token=...&email=...`), chấp nhận
/// giá trị URL-encoded (`%40`, `%2B`…). Thiếu/tham số rỗng trả chuỗi rỗng để
/// người dùng nhập tay như trước.
fn parse_reset_prefill(query: &str) -> ResetPrefill {
    ResetPrefill {
        email: query_param(query, "email")
            .map(|value| value.trim().to_string())
            .unwrap_or_default(),
        token: query_param(query, "token")
            .map(|value| value.trim().to_string())
            .unwrap_or_default(),
    }
}

fn current_query() -> String {
    web_sys::window()
        .and_then(|window| window.location().search().ok())
        .unwrap_or_default()
}

fn login_href(login_path: &str) -> String {
    let base = shared::auth::Portal::site_base();
    let path = login_path
        .strip_prefix(base)
        .unwrap_or(login_path)
        .trim_start_matches('/');
    shared::auth::Portal::site_href(path)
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
        <p class="font-mono text-[10px] font-semibold uppercase tracking-[0.14em] text-ink-faint">
            {portal_label(portal)}
        </p>
        <h1 class="mt-1 text-[20px] font-semibold leading-[26px] tracking-[-0.02em] text-ink">
            "Quên mật khẩu"
        </h1>
        <p class="mt-2 text-[12px] leading-5 text-ink-soft">
            "Nhập email đã đăng ký. Nếu tài khoản tồn tại, liên kết đặt lại mật khẩu sẽ được gửi."
        </p>

        {move || if sent.get() {
            view! {
                <div class="mt-6 space-y-4">
                    <PartialBanner tone=StatusTone::Success>
                        <span>
                            "Đã gửi yêu cầu tới "
                            <strong class="text-ink">{email.get()}</strong>
                            ". Kiểm tra hộp thư và thư mục spam."
                        </span>
                    </PartialBanner>
                    <a href=login_href(&login_path) class="text-[12px] font-medium text-accent underline decoration-accent/30 underline-offset-2">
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
                    <a href=login_href(&login_path) class="text-center text-[11px] font-medium text-ink-soft hover:text-ink">
                        "Quay lại đăng nhập"
                    </a>
                </form>
            }.into_any()
        }}
    };

    if standalone {
        view! {
            <LoginSplit
                title="Lấy lại quyền vào sổ vận hành."
                description="Gửi liên kết đặt lại mật khẩu về email đã đăng ký."
            >
                {body}
            </LoginSplit>
        }
        .into_any()
    } else {
        view! {
            <section class="py-2">
                <PageBar
                    eyebrow="TÀI KHOẢN"
                    title="Quên mật khẩu"
                    description="Gửi liên kết đặt lại mật khẩu về email đã đăng ký."
                />
                <div class="mt-5 max-w-lg">
                    <Panel label="TÀI KHOẢN" title="Gửi liên kết">{body}</Panel>
                </div>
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
    let prefill = parse_reset_prefill(&current_query());
    let (slug, set_slug) = signal(String::new());
    let (email, set_email) = signal(prefill.email);
    let (token, set_token) = signal(prefill.token);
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
        <p class="font-mono text-[10px] font-semibold uppercase tracking-[0.14em] text-ink-faint">
            {portal_label(portal)}
        </p>
        <h1 class="mt-1 text-[20px] font-semibold leading-[26px] tracking-[-0.02em] text-ink">
            "Đặt lại mật khẩu"
        </h1>
        <p class="mt-2 text-[12px] leading-5 text-ink-soft">
            "Kiểm tra email và token trong liên kết đặt lại mật khẩu (có thể sửa hoặc dán tay) rồi chọn mật khẩu mới."
        </p>

        {move || if done.get() {
            view! {
                <div class="mt-6 space-y-4">
                    <PartialBanner tone=StatusTone::Success>
                        <span>"Mật khẩu đã được đặt lại. Đăng nhập bằng mật khẩu mới."</span>
                    </PartialBanner>
                    <a href=login_href(&login_path) class="text-[12px] font-medium text-accent underline decoration-accent/30 underline-offset-2">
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
                    <a href=login_href(&login_path) class="text-center text-[11px] font-medium text-ink-soft hover:text-ink">
                        "Quay lại đăng nhập"
                    </a>
                </form>
            }.into_any()
        }}
    };

    if standalone {
        view! {
            <LoginSplit
                title="Đặt mật khẩu mới cho tài khoản."
                description="Dùng token trong email để chọn mật khẩu mới."
            >
                {body}
            </LoginSplit>
        }
        .into_any()
    } else {
        view! {
            <section class="py-2">
                <PageBar
                    eyebrow="TÀI KHOẢN"
                    title="Đặt lại mật khẩu"
                    description="Dùng token trong email để chọn mật khẩu mới."
                />
                <div class="mt-5 max-w-lg">
                    <Panel label="TÀI KHOẢN" title="Mật khẩu mới">{body}</Panel>
                </div>
            </section>
        }
        .into_any()
    }
}

/// Khuôn đăng nhập thống nhất 8 portal — chế độ THỂ HIỆN + LÀM.
///
/// Một khối liền mạch toàn màn hình: nền tối có lưới và quầng teal chuyển
/// động nhẹ, ở giữa là wordmark, câu statement Cormorant, thẻ form và dải
/// điểm tin cậy — không chia đôi trái/phải, không khoảng trống thừa.
#[component]
pub fn LoginSplit(
    /// Một câu statement (Cormorant) — mỗi site chỉ một câu.
    #[prop(into)]
    title: String,
    #[prop(into)] description: String,
    /// Các cặp `(nhãn, mô tả)` cho 3 điểm tin cậy.
    #[prop(default = Vec::new())]
    proofs: Vec<(String, String)>,
    /// Nhãn cổng hiển thị trên thẻ đăng nhập (ví dụ "KHO VẬN HÀNH").
    #[prop(default = String::new(), into)]
    badge: String,
    /// Tiêu đề thẻ đăng nhập. Rỗng thì không vẽ (trang quên/đặt lại đã có
    /// tiêu đề riêng trong form).
    #[prop(default = String::new(), into)]
    heading: String,
    /// Dòng mô tả ngắn dưới tiêu đề thẻ đăng nhập.
    #[prop(default = String::new(), into)]
    hint: String,
    children: Children,
) -> impl IntoView {
    let has_proofs = !proofs.is_empty();
    let points = proofs
        .into_iter()
        .enumerate()
        .map(|(index, (label, detail))| {
            view! {
                <li class="sl-login-proof">
                    <span class="sl-login-proof-index" aria-hidden="true">
                        {format!("{:02}", index + 1)}
                    </span>
                    <div class="min-w-0">
                        <p class="text-[13px] font-semibold leading-5 text-[#fbfdfb]">{label}</p>
                        <p class="mt-1 text-[12px] leading-5 text-[#aab5ad]">{detail}</p>
                    </div>
                </li>
            }
        })
        .collect_view();

    view! {
        <section class="sl-login-login min-h-[100dvh] w-full bg-canvas">
            <div class="grid min-h-[100dvh] w-full lg:grid-cols-[minmax(0,1.04fr)_minmax(0,0.96fr)]">
                // Nửa trái: một khối tối liền mạch. Wordmark, statement và ba
                // điểm tin cậy nằm trong cùng một cột chữ (gom lại một chỗ),
                // không rải thành các thẻ rời.
                <div class="relative flex flex-col overflow-hidden bg-[#090c0b] px-6 py-7 sm:px-10 lg:px-12 lg:py-9 xl:px-16">
                    <div class="sl-login-ambient pointer-events-none absolute inset-0" aria-hidden="true">
                        <span class="sl-login-hero-grid"></span>
                        <span class="sl-login-grid"></span>
                        <span class="sl-login-orb sl-login-orb-a"></span>
                        <span class="sl-login-orb sl-login-orb-b"></span>
                        <span class="sl-login-ring sl-login-ring-a"></span>
                        <span class="sl-login-ring sl-login-ring-b"></span>
                    </div>

                    <header class="relative z-10 flex items-center justify-between gap-4">
                        <div class="flex items-center gap-3">
                            <span class="sl-login-mark" aria-hidden="true">"S"</span>
                            <div>
                                <p class="font-editorial text-[24px] font-semibold leading-none tracking-[-0.01em] text-[#fbfdfb]">
                                    "SmartLogi"
                                </p>
                                <p class="mt-1.5 font-mono text-[10px] uppercase tracking-[0.18em] text-[#aab5ad]">
                                    "Sổ vận hành logistics"
                                </p>
                            </div>
                        </div>
                        <span class="sl-login-badge hidden xl:inline-flex">
                            <span class="h-1.5 w-1.5 rounded-full bg-[#86b3a6]"></span>
                            "Vận hành trên một sổ"
                        </span>
                    </header>

                    <div class="relative z-10 flex flex-1 flex-col justify-center py-10 lg:py-12">
                        <div class="max-w-[600px]">
                            <p class="sl-login-kicker font-mono text-[10px] font-semibold uppercase tracking-[0.2em] text-[#86b3a6]">
                                "Một sổ · tám cổng vận hành"
                            </p>
                            <h1 class="sl-login-statement mt-4 font-editorial text-[40px] font-medium leading-[1.06] tracking-[-0.02em] text-[#fbfdfb] sm:text-[50px] xl:text-[58px]">
                                {title}
                            </h1>
                            <p class="sl-login-desc mt-5 max-w-[46ch] text-[14px] leading-6 text-[#aab5ad] sm:text-[15px]">
                                {description}
                            </p>

                            {(has_proofs).then(|| view! {
                                <ul class="sl-login-proofs mt-9 max-w-[520px]">
                                    {points}
                                </ul>
                            })}
                        </div>
                    </div>

                    <footer class="relative z-10 font-mono text-[10px] uppercase tracking-[0.16em] text-[#7e8d85]">
                        "Từ đơn đến giao, trên một sổ"
                    </footer>
                </div>

                // Nửa phải: nền giấy, đúng một thẻ form đặt giữa cột. Không
                // thêm khối trang trí nào khác để mắt chỉ có một đích.
                <div class="relative flex flex-col items-center justify-center bg-canvas px-4 py-10 sm:px-8 lg:border-l lg:border-line lg:py-12">
                    <div class="w-full max-w-[460px]">
                        <div class="sl-login-card relative rounded-[20px] border border-line bg-surface px-6 py-7 text-ink sm:px-8 sm:py-8">
                            {(!heading.is_empty()).then(|| {
                                let badge = badge.clone();
                                let heading = heading.clone();
                                let hint = hint.clone();
                                view! {
                                    <div class="mb-6">
                                        {(!badge.is_empty()).then(|| view! {
                                            <span class="sl-login-chip">
                                                <span class="h-1.5 w-1.5 rounded-full bg-accent"></span>
                                                {badge}
                                            </span>
                                        })}
                                        <h2 class="mt-3.5 text-[24px] font-semibold leading-[30px] tracking-[-0.03em] text-ink">
                                            {heading}
                                        </h2>
                                        {(!hint.is_empty()).then(|| view! {
                                            <p class="mt-1.5 text-[13px] leading-5 text-ink-soft">{hint}</p>
                                        })}
                                    </div>
                                }
                            })}
                            {children()}
                        </div>

                        <p class="mt-5 text-center text-[11px] leading-5 text-ink-faint">
                            "Cần hỗ trợ? Liên hệ quản trị viên doanh nghiệp của bạn."
                        </p>
                    </div>
                </div>
            </div>
        </section>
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

    #[test]
    fn reset_prefill_reads_token_and_url_encoded_email() {
        let prefill = parse_reset_prefill("?token=abc123def456&email=lan%2B1%40demo.vn");
        assert_eq!(prefill.token, "abc123def456");
        assert_eq!(prefill.email, "lan+1@demo.vn");

        // Thứ tự tham số không cố định; query không có dấu `?` vẫn đọc được.
        let reversed = parse_reset_prefill("email=admin%40smartlogi.vn&token=deadbeef");
        assert_eq!(reversed.email, "admin@smartlogi.vn");
        assert_eq!(reversed.token, "deadbeef");

        // Giá trị rỗng/khoảng trắng được bỏ qua; tham số lạ không ảnh hưởng.
        let trimmed = parse_reset_prefill("?email=%20a%40b.vn%20&token=%20tok%20&next=%2F");
        assert_eq!(trimmed.email, "a@b.vn");
        assert_eq!(trimmed.token, "tok");
    }

    #[test]
    fn reset_prefill_missing_or_empty_params_fall_back_to_blank() {
        let empty = parse_reset_prefill("");
        assert_eq!(empty.email, "");
        assert_eq!(empty.token, "");
        assert_eq!(parse_reset_prefill("?foo=bar"), ResetPrefill::default());
        assert_eq!(
            parse_reset_prefill("?token=&email="),
            ResetPrefill::default()
        );
        // Chỉ một tham số: tham số còn lại vẫn rỗng để người dùng nhập tay.
        let only_email = parse_reset_prefill("?email=lan%40demo.vn");
        assert_eq!(only_email.email, "lan@demo.vn");
        assert_eq!(only_email.token, "");
        let only_token = parse_reset_prefill("?token=abc");
        assert_eq!(only_token.email, "");
        assert_eq!(only_token.token, "abc");
    }
}
