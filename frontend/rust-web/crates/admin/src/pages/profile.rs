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

//! Hồ sơ quản trị nền tảng (`/profile`, Super Admin) — chế độ ĐỌC + LÀM.
//!
//! Backend `auth.rs`:
//! - `GET /admin/auth/profile` (chỉ cần JWT super admin) trả
//!   `{ id, email, fullName, status }` (camelCase, `AdminProfileResponse`).
//! - `PATCH /admin/auth/profile` nhận `{ fullName? }` (`admin_update_profile`),
//!   trả `{ ok, message }`; `fullName` rỗng bị bỏ qua phía BE (COALESCE).
//! - `POST /admin/auth/change-password` nhận `{ oldPassword, newPassword }`
//!   (`admin_change_password`): `newPassword` ≥ 8 ký tự, sai mật khẩu cũ trả
//!   401. Vì route nằm dưới `/auth/`, `api` không refresh/redirect khi 401 —
//!   trang hiển thị lỗi trực tiếp.
//!
//! Khuôn giống `tenant/src/pages/profile.rs`: panel thông tin đọc + panel sửa
//! hồ sơ + panel đổi mật khẩu, đủ 4 trạng thái loading/rỗng/lỗi/có dữ liệu.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use shared::api::{self, ApiError};
use shared::auth::Portal;
use shared::format::code_label;
use ui::{
    Button, ButtonVariant, DefinitionList, EmptyState, ErrorState, Input, LoadingRows, PageBar,
    Panel, PartialBanner, StatusTone,
};

fn text_of(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Kiểm `newPassword`/`oldPassword` trước khi gửi. Trả lỗi tiếng Việt đầu
/// tiên gặp phải, hoặc `Ok(())` khi hợp lệ.
fn validate_password_change(old: &str, new: &str, confirm: &str) -> Result<(), String> {
    if old.is_empty() {
        return Err("Vui lòng nhập mật khẩu hiện tại.".to_string());
    }
    if new.len() < 8 {
        return Err("Mật khẩu mới phải có ít nhất 8 ký tự.".to_string());
    }
    if new != confirm {
        return Err("Mật khẩu mới nhập lại không khớp.".to_string());
    }
    Ok(())
}

/// Thông điệp lỗi cho form đổi mật khẩu: 401 ở đây là sai mật khẩu hiện tại
/// (không phải hết phiên, vì route `/auth/` không redirect).
fn password_error_message(err: &ApiError) -> String {
    match err {
        ApiError::Unauthorized => "Mật khẩu hiện tại không đúng.".to_string(),
        other => other.message(),
    }
}

#[component]
pub fn ProfilePage() -> impl IntoView {
    let (profile, set_profile) = signal(Value::Null);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload_token, set_reload_token) = signal(0_u32);

    let (full_name, set_full_name) = signal(String::new());
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);
    let (notice, set_notice) = signal(None::<String>);

    let (old_password, set_old_password) = signal(String::new());
    let (new_password, set_new_password) = signal(String::new());
    let (confirm_password, set_confirm_password) = signal(String::new());
    let (changing, set_changing) = signal(false);
    let (password_error, set_password_error) = signal(None::<String>);
    let (password_notice, set_password_notice) = signal(None::<String>);

    Effect::new(move |_| {
        let _ = reload_token.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Admin, "/admin/auth/profile").await {
                Ok(value) => {
                    if value.is_null() || value.as_object().is_none() {
                        set_profile.set(Value::Null);
                    } else {
                        set_full_name.set(text_of(&value, "fullName"));
                        set_profile.set(value);
                    }
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_loading.set(false);
                }
            }
        });
    });

    let retry = Callback::new(move |_: ()| set_reload_token.update(|value| *value += 1));

    let submit_profile = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let name_value = full_name.get_untracked().trim().to_string();
        if name_value.is_empty() {
            set_form_error.set(Some("Họ tên không được để trống.".to_string()));
            return;
        }
        let body = json!({ "fullName": name_value });
        set_saving.set(true);
        set_form_error.set(None);
        set_notice.set(None);
        spawn_local(async move {
            match api::patch(Portal::Admin, "/admin/auth/profile", &body).await {
                Ok(_) => {
                    set_notice.set(Some("Đã cập nhật hồ sơ.".to_string()));
                    set_reload_token.update(|value| *value += 1);
                }
                Err(err) => set_form_error.set(Some(err.message())),
            }
            set_saving.set(false);
        });
    });

    let submit_password = Callback::new(move |_: ()| {
        if changing.get_untracked() {
            return;
        }
        let old_value = old_password.get_untracked();
        let new_value = new_password.get_untracked();
        let confirm_value = confirm_password.get_untracked();
        if let Err(message) = validate_password_change(&old_value, &new_value, &confirm_value) {
            set_password_error.set(Some(message));
            return;
        }
        let body = json!({ "oldPassword": old_value, "newPassword": new_value });
        set_changing.set(true);
        set_password_error.set(None);
        set_password_notice.set(None);
        spawn_local(async move {
            match api::post(Portal::Admin, "/admin/auth/change-password", &body).await {
                Ok(_) => {
                    set_old_password.set(String::new());
                    set_new_password.set(String::new());
                    set_confirm_password.set(String::new());
                    set_password_notice.set(Some("Đã đổi mật khẩu.".to_string()));
                }
                Err(err) => set_password_error.set(Some(password_error_message(&err))),
            }
            set_changing.set(false);
        });
    });

    let rows = move || {
        let profile = profile.get();
        if profile.as_object().is_none() {
            return Vec::new();
        }
        let status = text_of(&profile, "status");
        vec![
            ("Email".to_string(), text_of(&profile, "email")),
            ("Họ tên".to_string(), {
                let name = text_of(&profile, "fullName");
                if name.is_empty() {
                    "—".to_string()
                } else {
                    name
                }
            }),
            (
                "Trạng thái".to_string(),
                if status.is_empty() {
                    "—".to_string()
                } else {
                    code_label(&status)
                },
            ),
        ]
    };

    view! {
        <section class="py-2">
            <PageBar
                eyebrow="NỀN TẢNG · TÀI KHOẢN"
                title="Hồ sơ quản trị"
                description="Thông tin tài khoản quản trị nền tảng đang đăng nhập. Email do hệ thống quản lý."
            />

            <div class="mt-4 max-w-2xl space-y-4">
                {move || notice.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Success>
                        <span class="flex-1">{message}</span>
                        <button
                            type="button"
                            class="ml-auto text-ink-faint hover:text-ink"
                            aria-label="Đóng thông báo"
                            on:click=move |_| set_notice.set(None)
                        >"×"</button>
                    </PartialBanner>
                })}

                {move || {
                    if loading.get() {
                        return view! {
                            <Panel index="01" label="THÔNG TIN" title="Tài khoản">
                                <LoadingRows columns=2 rows=3 />
                            </Panel>
                        }
                        .into_any();
                    }
                    if let Some(message) = error.get() {
                        return view! {
                            <Panel index="01" label="THÔNG TIN" title="Tài khoản">
                                <ErrorState message=message on_retry=retry />
                            </Panel>
                        }
                        .into_any();
                    }
                    if profile.get().as_object().is_none() {
                        return view! {
                            <Panel index="01" label="THÔNG TIN" title="Tài khoản">
                                <EmptyState
                                    title="Chưa có hồ sơ"
                                    description="Đăng nhập lại để tải thông tin tài khoản."
                                />
                            </Panel>
                        }
                        .into_any();
                    }
                    view! {
                        <Panel index="01" label="THÔNG TIN" title="Bản ghi">
                            <DefinitionList items=rows() />
                        </Panel>

                        <Panel index="02" label="CẬP NHẬT" title="Tên hiển thị">
                            <form
                                class="flex flex-col gap-3"
                                on:submit=move |event| {
                                    event.prevent_default();
                                    submit_profile.run(());
                                }
                            >
                                <Input
                                    id="admin-profile-name"
                                    label="Họ tên"
                                    value=full_name.get()
                                    placeholder="Quản trị nền tảng"
                                    disabled=saving.get()
                                    on_input=Callback::new(move |value: String| {
                                        set_full_name.set(value);
                                        set_form_error.set(None);
                                    })
                                />
                                {move || form_error.get().map(|message| view! {
                                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                                })}
                                <div class="flex items-center justify-end">
                                    <Button
                                        variant=ButtonVariant::Primary
                                        disabled=saving.get()
                                        on_click=Callback::new(move |_: ()| submit_profile.run(()))
                                    >
                                        {move || if saving.get() { "Đang lưu…" } else { "Lưu thay đổi" }}
                                    </Button>
                                </div>
                            </form>
                        </Panel>

                        <Panel index="03" label="BẢO MẬT" title="Đổi mật khẩu">
                            <form
                                class="flex flex-col gap-3"
                                on:submit=move |event| {
                                    event.prevent_default();
                                    submit_password.run(());
                                }
                            >
                                <Input
                                    id="admin-old-password"
                                    label="Mật khẩu hiện tại"
                                    type_="password"
                                    value=old_password.get()
                                    disabled=changing.get()
                                    on_input=Callback::new(move |value: String| {
                                        set_old_password.set(value);
                                        set_password_error.set(None);
                                    })
                                />
                                <Input
                                    id="admin-new-password"
                                    label="Mật khẩu mới"
                                    type_="password"
                                    value=new_password.get()
                                    placeholder="Tối thiểu 8 ký tự"
                                    disabled=changing.get()
                                    on_input=Callback::new(move |value: String| {
                                        set_new_password.set(value);
                                        set_password_error.set(None);
                                    })
                                />
                                <Input
                                    id="admin-confirm-password"
                                    label="Nhập lại mật khẩu mới"
                                    type_="password"
                                    value=confirm_password.get()
                                    disabled=changing.get()
                                    on_input=Callback::new(move |value: String| {
                                        set_confirm_password.set(value);
                                        set_password_error.set(None);
                                    })
                                />
                                {move || password_error.get().map(|message| view! {
                                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                                })}
                                {move || password_notice.get().map(|message| view! {
                                    <PartialBanner tone=StatusTone::Success>{message}</PartialBanner>
                                })}
                                <div class="flex items-center justify-end">
                                    <Button
                                        variant=ButtonVariant::Primary
                                        disabled=changing.get()
                                        on_click=Callback::new(move |_: ()| submit_password.run(()))
                                    >
                                        {move || if changing.get() { "Đang đổi…" } else { "Đổi mật khẩu" }}
                                    </Button>
                                </div>
                            </form>
                        </Panel>
                    }
                    .into_any()
                }}
            </div>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_change_validation() {
        assert!(validate_password_change("oldpass1", "newpass12", "newpass12").is_ok());
        assert_eq!(
            validate_password_change("", "newpass12", "newpass12").unwrap_err(),
            "Vui lòng nhập mật khẩu hiện tại."
        );
        assert_eq!(
            validate_password_change("oldpass1", "short", "short").unwrap_err(),
            "Mật khẩu mới phải có ít nhất 8 ký tự."
        );
        assert_eq!(
            validate_password_change("oldpass1", "newpass12", "newpass13").unwrap_err(),
            "Mật khẩu mới nhập lại không khớp."
        );
    }

    #[test]
    fn wrong_old_password_message_is_not_logged_out() {
        assert_eq!(
            password_error_message(&ApiError::Unauthorized),
            "Mật khẩu hiện tại không đúng."
        );
        assert_eq!(
            password_error_message(&ApiError::BadRequest("x".to_string())),
            "x"
        );
    }
}
