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

//! Đăng nhập Customer Portal: `POST /client/auth/login` + header slug.
//!
//! Ô "Mã doanh nghiệp" gợi ý doanh nghiệp khi gõ ≥ 2 ký tự qua endpoint
//! public dùng chung `GET /tenant/auth/tenants?q=...` (không cần JWT; trả
//! `{ ok, data: [{ slug, name }] }`). Lỗi gợi ý bỏ qua im lặng để không làm
//! hỏng luồng đăng nhập.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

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

/// Mã hoá tối thiểu cho query `q` (giữ chữ/số và `-_.~`, còn lại `%XX`).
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

/// Đường dẫn gợi ý tenant (endpoint public dùng chung). `None` khi chưa đủ
/// 2 ký tự — BE trả rỗng dưới ngưỡng đó nên không gọi mạng.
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

/// Đọc `{ ok, data: [{ slug, name }] }`; bỏ phần tử thiếu slug.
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
    let (slug, set_slug) = signal(String::new());
    let (email, set_email) = signal(String::new());
    let (password, set_password) = signal(String::new());
    let (loading, set_loading) = signal(false);
    let (error, set_error) = signal(None::<String>);

    // Gợi ý doanh nghiệp cho ô slug (endpoint public dùng chung).
    let (suggestions, set_suggestions) = signal(Vec::<TenantSuggestion>::new());
    let (suggesting, set_suggesting) = signal(false);
    // Tăng mỗi lần đổi truy vấn để bỏ response cũ đến muộn khi gõ nhanh.
    let (suggest_seq, set_suggest_seq) = signal(0_u64);
    // Slug vừa chọn từ gợi ý: không gọi lại gợi ý cho chính slug đó.
    let (picked_slug, set_picked_slug) = signal(None::<String>);
    // Chỉ gợi ý sau khi người dùng đã gõ vào ô slug.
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
            let result = api::get(Portal::Customer, &path).await;
            // Chỉ áp dụng nếu người dùng chưa đổi slug trong lúc chờ.
            if suggest_seq.get_untracked() != seq {
                return;
            }
            match result {
                Ok(value) => set_suggestions.set(parse_suggestions(&value)),
                // Lỗi gợi ý bỏ qua im lặng, không làm hỏng luồng đăng nhập.
                Err(_) => set_suggestions.set(Vec::new()),
            }
            set_suggesting.set(false);
        });
    });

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
                                permissions: login.permissions,
                                apps: login.apps,
                            },
                        );
                        if let Some(window) = web_sys::window() {
                            let target = auth::landing_target_own(Portal::Customer, &login.landing);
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
            title="Vận chuyển là công việc của chúng tôi — quản lý đơn, theo dõi và COD trên một sổ."
            description="Customer Portal dùng cho doanh nghiệp đặt hàng, tải đơn hàng loạt và tra cứu vận đơn."
            proofs=vec![
                (
                    "Tra cứu công khai".to_string(),
                    "Mọi ai cũng tra được đơn qua mã vận đơn, không cần đăng nhập.".to_string(),
                ),
                (
                    "Tải hàng loạt".to_string(),
                    "Dán CSV hoặc chọn file .csv/.xlsx, tối đa 1.000 đơn mỗi lần.".to_string(),
                ),
                (
                    "Theo dõi từng mốc".to_string(),
                    "Mỗi lần đơn đổi trạng thái, hành trình cập nhật ngay từ mốc giao thật.".to_string(),
                ),
            ]
            badge="CUSTOMER PORTAL"
            heading="Đăng nhập khách hàng"
            hint="Quản lý đơn, theo dõi vận chuyển và COD."
        >
            <form class="flex flex-col gap-4" on:submit=move |event| { event.prevent_default(); submit(()); }>
                <div>
                    <Input
                        id="customer-slug"
                        label="Mã doanh nghiệp"
                        value=slug.get()
                        placeholder="demo-logistics-vn"
                        on_input=Callback::new(move |value: String| {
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
                <a href=Portal::Customer.href("/forgot-password") class="text-center text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2">
                    "Quên mật khẩu?"
                </a>
            </form>
        </shell::LoginSplit>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_checks_required_fields_and_password_length() {
        assert!(validate("demo", "lan@demo.vn", "matkhau123").is_none());
        assert_eq!(
            validate("", "lan@demo.vn", "matkhau123").as_deref(),
            Some("Vui lòng nhập mã doanh nghiệp.")
        );
        assert_eq!(
            validate("demo", "khong-co-a-cong", "matkhau123").as_deref(),
            Some("Email không hợp lệ.")
        );
        assert_eq!(
            validate("demo", "lan@demo.vn", "1234567").as_deref(),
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
