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

//! Chế độ: LÀM — form đăng nhập. Khuôn `shell::LoginSplit`: bên trái là
//! statement + 3 điểm tin cậy của sản phẩm, bên phải là form; nhỏ hơn md
//! chỉ còn form.
//!
//! Luồng: nhập slug + email + mật khẩu → `POST /tenant/auth/login` với header
//! `x-tenant-slug` → lưu phiên → chuyển `/orders`.
//!
//! Ô "Mã doanh nghiệp" gợi ý doanh nghiệp khi người dùng gõ ≥ 2 ký tự qua
//! `GET /tenant/auth/tenants?q=...` (route public, không cần JWT, trả
//! `{ ok, data: [{ slug, name }] }`, tối đa 5 tenant ACTIVE). Lỗi gợi ý bị bỏ
//! qua im lặng để không làm hỏng form đăng nhập.
//!
//! Validate phía client trước khi gọi mạng, để người dùng không phải chờ một
//! vòng request chỉ để biết mật khẩu quá ngắn.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use shared::api::{self, ApiError};
use shared::auth::{self, Portal, Session};
use shared::model::LoginResponse;
use ui::{Button, ButtonVariant, Input, PartialBanner, StatusTone};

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

/// Một doanh nghiệp trong danh sách gợi ý của ô "Mã doanh nghiệp".
#[derive(Debug, Clone, PartialEq, Eq)]
struct TenantSuggestion {
    slug: String,
    name: String,
}

impl TenantSuggestion {
    /// Nhãn hiển thị `{name} · {slug}`; tên rỗng/trùng slug thì chỉ hiện slug.
    fn label(&self) -> String {
        let name = self.name.trim();
        if name.is_empty() || name.eq_ignore_ascii_case(&self.slug) {
            self.slug.clone()
        } else {
            format!("{name} · {}", self.slug)
        }
    }
}

/// Mã hoá tối thiểu cho query `q` (giữ chữ/số và `-_.~`, còn lại `%XX`) để
/// tên doanh nghiệp có dấu cách/tiếng Việt không làm hỏng URL.
fn encode_query_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push_str(&format!("{byte:02X}"));
        }
    }
    out
}

/// Đường dẫn gợi ý tenant. `None` khi người dùng chưa gõ đủ 2 ký tự — BE trả
/// rỗng dưới ngưỡng đó nên không cần gọi mạng.
fn suggestions_path(slug: &str) -> Option<String> {
    let query = slug.trim();
    if query.chars().count() < 2 {
        return None;
    }
    Some(format!(
        "/tenant/auth/tenants?q={}",
        encode_query_value(query)
    ))
}

/// Đọc `{ ok, data: [{ slug, name }] }` từ `GET /tenant/auth/tenants`; bỏ
/// phần tử thiếu slug hoặc response không phải mảng.
fn parse_suggestions(value: &Value) -> Vec<TenantSuggestion> {
    value
        .get("data")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let slug = item
                        .get("slug")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or_default()
                        .to_string();
                    if slug.is_empty() {
                        return None;
                    }
                    let name = item
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or_default()
                        .to_string();
                    Some(TenantSuggestion { slug, name })
                })
                .collect()
        })
        .unwrap_or_default()
}

#[component]
pub fn Login() -> impl IntoView {
    // Không điền sẵn slug: ô đã có giá trị mà người dùng gõ thêm thì thành
    // `demo-logistics-vndemo-logistics-vn` và đăng nhập trả 401, dù họ gõ đúng.
    // Slug nhớ lại sau lần đăng nhập thành công, còn lần đầu phải để trống.
    let (slug, set_slug) = signal(auth::remembered_slug());

    let (email, set_email) = signal(String::new());
    let (password, set_password) = signal(String::new());
    let (loading, set_loading) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (touched, set_touched) = signal(false);

    // Gợi ý doanh nghiệp cho ô slug.
    let (suggestions, set_suggestions) = signal(Vec::<TenantSuggestion>::new());
    let (suggesting, set_suggesting) = signal(false);
    // Tăng mỗi lần đổi truy vấn để bỏ response cũ đến muộn khi gõ nhanh.
    let (suggest_seq, set_suggest_seq) = signal(0_u64);
    // Slug người dùng vừa chọn từ gợi ý: không gọi lại gợi ý cho chính slug đó.
    let (picked_slug, set_picked_slug) = signal(None::<String>);
    // Chỉ gợi ý sau khi người dùng đã gõ, không tự bung gợi ý cho slug nhớ sẵn.
    let (typed, set_typed) = signal(false);

    Effect::new(move |_| {
        let current = slug.get();
        if !typed.get_untracked() {
            return;
        }
        let Some(path) = suggestions_path(&current) else {
            set_suggestions.set(Vec::new());
            set_suggesting.set(false);
            set_suggest_seq.update(|value| *value += 1);
            return;
        };
        if picked_slug.get_untracked().as_deref() == Some(current.trim()) {
            set_suggestions.set(Vec::new());
            set_suggesting.set(false);
            set_suggest_seq.update(|value| *value += 1);
            return;
        }
        let seq = suggest_seq.get_untracked() + 1;
        set_suggest_seq.set(seq);
        set_suggesting.set(true);
        spawn_local(async move {
            let result = api::get(Portal::Tenant, &path).await;
            // Chỉ áp dụng kết quả nếu người dùng chưa đổi slug trong lúc chờ.
            if suggest_seq.get_untracked() != seq {
                return;
            }
            match result {
                Ok(value) => set_suggestions.set(parse_suggestions(&value)),
                // Lỗi gợi ý bỏ qua im lặng, không làm hỏng form đăng nhập.
                Err(_) => set_suggestions.set(Vec::new()),
            }
            set_suggesting.set(false);
        });
    });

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

            let result = api::post_shared_login(&body, slug_value.trim()).await;

            match result {
                Ok(value) => match serde_json::from_value::<LoginResponse>(value) {
                    Ok(login) if login.ok && !login.access_token.is_empty() => {
                        // Backend trả `landing` tính từ toàn bộ vai trò: một
                        // quản lý kho vào thẳng app Kho, kế toán vào app Kế toán,
                        // người 2 vai trò vào app đầu tiên và còn app switcher.
                        let target = auth::landing_target(Portal::Tenant, &login.landing);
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
                                permissions: login.permissions,
                                apps: login.apps,
                            },
                        );
                        if let Some(window) = web_sys::window() {
                            let _ = window.location().set_href(&target);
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
            badge="CỔNG VẬN HÀNH"
            heading="Đăng nhập"
            hint="Dùng tài khoản doanh nghiệp được cấp để vào sổ vận hành."
        >
            <form
                class="space-y-3"
                on:submit=move |event| {
                    event.prevent_default();
                    submit(());
                }
            >
                    <div>
                        <Input
                            id="login-slug"
                            label="Mã doanh nghiệp"
                            value=slug.get()
                            placeholder="demo-logistics-vn"
                            disabled=loading.get()
                            on_input=Callback::new(move |value| {
                                set_typed.set(true);
                                set_picked_slug.set(None);
                                set_suggestions.set(Vec::new());
                                set_slug.set(value);
                            })
                        />
                        {move || suggesting.get().then(|| view! {
                            <p class="mt-1.5 text-[11px] text-ink-faint">"Đang tìm doanh nghiệp…"</p>
                        })}
                        {move || {
                            let items = suggestions.get();
                            if items.is_empty() {
                                return ().into_any();
                            }
                            view! {
                                <div class="mt-1.5 overflow-hidden rounded-[9px] border border-line bg-surface">
                                    {items.into_iter().map(|item| {
                                        let slug_value = item.slug.clone();
                                        view! {
                                            <button
                                                type="button"
                                                class="block w-full px-3.5 py-2 text-left text-[13px] text-ink transition-colors hover:bg-surface-alt focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/30"
                                                on:click=move |_| {
                                                    set_picked_slug.set(Some(slug_value.clone()));
                                                    set_suggestions.set(Vec::new());
                                                    set_slug.set(slug_value.clone());
                                                }
                                            >
                                                {item.label()}
                                            </button>
                                        }
                                    }).collect_view()}
                                </div>
                            }
                            .into_any()
                        }}
                    </div>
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
                        <a href=Portal::Tenant.href("/forgot-password") class="font-medium text-accent underline decoration-accent/30 underline-offset-2">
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

    #[test]
    fn suggestions_path_skips_short_queries_and_encodes() {
        assert!(suggestions_path("").is_none());
        assert!(suggestions_path("a").is_none());
        assert!(suggestions_path("  a  ").is_none());
        assert_eq!(
            suggestions_path("demo").as_deref(),
            Some("/tenant/auth/tenants?q=demo")
        );
        assert_eq!(
            suggestions_path("  Smart Logi  ").as_deref(),
            Some("/tenant/auth/tenants?q=Smart%20Logi")
        );
        // Tiếng Việt được encode theo UTF-8 để URL không hỏng.
        assert_eq!(
            suggestions_path("Đại").as_deref(),
            Some("/tenant/auth/tenants?q=%C4%90%E1%BA%A1i")
        );
    }

    #[test]
    fn parse_suggestions_reads_data_and_skips_missing_slug() {
        let payload = json!({
            "ok": true,
            "data": [
                { "slug": "demo_logistics_vn", "name": "SmartLogi Demo" },
                { "slug": "  ", "name": "Rỗng" },
                { "name": "Thiếu slug" },
            ]
        });
        let items = parse_suggestions(&payload);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].slug, "demo_logistics_vn");
        assert_eq!(items[0].label(), "SmartLogi Demo · demo_logistics_vn");
        assert!(parse_suggestions(&json!({ "ok": true })).is_empty());
        assert!(parse_suggestions(&Value::Null).is_empty());
    }
}
