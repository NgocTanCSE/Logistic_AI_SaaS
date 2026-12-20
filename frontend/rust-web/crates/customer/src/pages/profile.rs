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

//! Hồ sơ tài khoản khách hàng — chế độ ĐỌC + LÀM.
//!
//! `GET /client/auth/profile` đọc; `PATCH /client/auth/profile` cập nhật
//! fullName và phone (email, vai trò, trạng thái do hệ thống quản lý).
//!
//! `POST /client/auth/change-password` nhận `{ oldPassword, newPassword }`
//! (cùng handler `change_password` của `/tenant/auth/change-password`):
//! `newPassword` ≥ 8 ký tự, sai mật khẩu cũ trả 401. Route nằm dưới `/auth/`
//! nên `api` không refresh/redirect khi 401 — form hiển thị lỗi trực tiếp.
//! Đổi mật khẩu xong không thu hồi token, nên không bắt đăng nhập lại.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::json;

use shared::api::{self, ApiError};
use shared::auth::Portal;
use ui::{
    Button, ButtonVariant, DefinitionList, EmptyState, ErrorState, Input, LoadingRows, PageBar,
    Panel, PartialBanner, StatusTone,
};

fn text_of(value: &serde_json::Value, keys: &[&str]) -> String {
    keys.iter()
        .find_map(|key| value.get(*key).and_then(serde_json::Value::as_str))
        .unwrap_or_default()
        .to_string()
}

/// Kiểm `oldPassword`/`newPassword` trước khi gửi. Khớp `require_password`
/// của BE (≥ 8 ký tự) và bắt buộc mật khẩu mới nhập lại khớp.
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

/// 401 ở `/auth/change-password` là sai mật khẩu hiện tại (không phải hết
/// phiên — `api` không redirect trên route `/auth/`).
fn password_error_message(err: &ApiError) -> String {
    match err {
        ApiError::Unauthorized => "Mật khẩu hiện tại không đúng.".to_string(),
        other => other.message(),
    }
}

#[component]
pub fn Profile() -> impl IntoView {
    let (profile, set_profile) = signal(serde_json::Value::Null);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);
    let (notice, set_notice) = signal(None::<String>);

    let (name, set_name) = signal(String::new());
    let (phone, set_phone) = signal(String::new());

    let (old_password, set_old_password) = signal(String::new());
    let (new_password, set_new_password) = signal(String::new());
    let (confirm_password, set_confirm_password) = signal(String::new());
    let (changing, set_changing) = signal(false);
    let (password_error, set_password_error) = signal(None::<String>);
    let (password_notice, set_password_notice) = signal(None::<String>);

    let reload = move || {
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Customer, "/client/auth/profile").await {
                Ok(value) => {
                    set_name.set(text_of(&value, &["fullName"]));
                    set_phone.set(text_of(&value, &["phone"]));
                    set_profile.set(value);
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_loading.set(false);
                }
            }
        });
    };
    reload();
    let retry = Callback::new(move |_| reload());

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let name_value = name.get_untracked().trim().to_string();
        if name_value.is_empty() {
            set_form_error.set(Some("Họ tên không được để trống.".to_string()));
            return;
        }
        let body = json!({
            "fullName": name_value,
            "phone": phone.get_untracked().trim(),
        });
        set_saving.set(true);
        set_form_error.set(None);
        set_notice.set(None);
        spawn_local(async move {
            match api::patch(Portal::Customer, "/client/auth/profile", &body).await {
                Ok(_) => {
                    set_notice.set(Some("Đã cập nhật hồ sơ.".to_string()));
                    reload();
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
            match api::post(Portal::Customer, "/client/auth/change-password", &body).await {
                Ok(_) => {
                    set_old_password.set(String::new());
                    set_new_password.set(String::new());
                    set_confirm_password.set(String::new());
                    set_password_notice.set(Some(
                        "Đã đổi mật khẩu. Phiên hiện tại vẫn dùng được.".to_string(),
                    ));
                }
                Err(err) => set_password_error.set(Some(password_error_message(&err))),
            }
            set_changing.set(false);
        });
    });

    let rows = move || {
        let profile = profile.get();
        if profile.is_null() {
            return Vec::new();
        }
        let status = text_of(&profile, &["status"]);
        vec![
            ("Email".to_string(), text_of(&profile, &["email"])),
            ("Vai trò".to_string(), text_of(&profile, &["role"])),
            (
                "Trạng thái".to_string(),
                if status.is_empty() {
                    "—".to_string()
                } else {
                    status
                },
            ),
        ]
    };

    view! {
        <section class="py-2">
            <PageBar
                eyebrow="KHÁCH HÀNG · TÀI KHOẢN"
                title="Hồ sơ"
                description="Thông tin tài khoản khách hàng đang đăng nhập."
            />

            {move || notice.get().map(|message| view! {
                <div class="mt-3">
                    <PartialBanner tone=StatusTone::Success>
                        <span class="flex-1">{message}</span>
                    </PartialBanner>
                </div>
            })}

            {move || {
                if loading.get() {
                    return view! {
                        <div class="mt-6 max-w-2xl">
                            <LoadingRows columns=2 rows=5 />
                        </div>
                    }
                    .into_any();
                }
                if let Some(message) = error.get() {
                    return view! {
                        <div class="mt-6 max-w-2xl">
                            <ErrorState message=message on_retry=retry />
                        </div>
                    }
                    .into_any();
                }
                if profile.get().is_null() {
                    return view! {
                        <div class="mt-6 max-w-2xl">
                            <EmptyState
                                title="Chưa có hồ sơ"
                                description="Đăng nhập lại để tải thông tin tài khoản."
                            />
                        </div>
                    }
                    .into_any();
                }
                view! {
                    <div class="mt-6 grid gap-3 max-w-2xl">
                        <Panel index="01" label="THÔNG TIN" title="Bản ghi">
                            <DefinitionList items=rows() />
                        </Panel>
                        <Panel index="02" label="CẬP NHẬT" title="Thông tin liên lạc">
                            <form
                                class="flex flex-col gap-3"
                                on:submit=move |event| {
                                    event.prevent_default();
                                    submit.run(());
                                }
                            >
                                <Input
                                    id="profile-name"
                                    label="Họ tên"
                                    value=name.get()
                                    placeholder="Nguyễn Thị Lan"
                                    disabled=saving.get()
                                    on_input=Callback::new(move |value: String| set_name.set(value))
                                />
                                <Input
                                    id="profile-phone"
                                    label="Điện thoại"
                                    value=phone.get()
                                    placeholder="0901234567"
                                    disabled=saving.get()
                                    on_input=Callback::new(move |value: String| set_phone.set(value))
                                />
                                {move || form_error.get().map(|message| view! {
                                    <p role="alert" class="border-l-2 border-danger py-1 pl-3 text-[12px] text-danger">
                                        {message}
                                    </p>
                                })}
                                <Button variant=ButtonVariant::Primary disabled=saving.get() on_click=submit>
                                    {move || if saving.get() { "Đang lưu…" } else { "Lưu thay đổi" }}
                                </Button>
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
                                    id="customer-old-password"
                                    label="Mật khẩu hiện tại"
                                    type_="password"
                                    value=old_password.get()
                                    disabled=changing.get()
                                    on_input=Callback::new(move |value: String| {
                                        set_old_password.set(value);
                                        set_password_error.set(None);
                                        set_password_notice.set(None);
                                    })
                                />
                                <Input
                                    id="customer-new-password"
                                    label="Mật khẩu mới"
                                    type_="password"
                                    value=new_password.get()
                                    placeholder="Tối thiểu 8 ký tự"
                                    disabled=changing.get()
                                    on_input=Callback::new(move |value: String| {
                                        set_new_password.set(value);
                                        set_password_error.set(None);
                                        set_password_notice.set(None);
                                    })
                                />
                                <Input
                                    id="customer-confirm-password"
                                    label="Nhập lại mật khẩu mới"
                                    type_="password"
                                    value=confirm_password.get()
                                    disabled=changing.get()
                                    on_input=Callback::new(move |value: String| {
                                        set_confirm_password.set(value);
                                        set_password_error.set(None);
                                        set_password_notice.set(None);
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
                    </div>
                }
                .into_any()
            }}
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_change_validation_checks_min_length_and_confirm() {
        assert!(validate_password_change("oldpass1", "newpass12", "newpass12").is_ok());
        assert_eq!(
            validate_password_change("", "newpass12", "newpass12").unwrap_err(),
            "Vui lòng nhập mật khẩu hiện tại."
        );
        assert_eq!(
            validate_password_change("oldpass1", "1234567", "1234567").unwrap_err(),
            "Mật khẩu mới phải có ít nhất 8 ký tự."
        );
        assert_eq!(
            validate_password_change("oldpass1", "newpass12", "newpass13").unwrap_err(),
            "Mật khẩu mới nhập lại không khớp."
        );
    }

    #[test]
    fn wrong_old_password_401_is_shown_not_logged_out() {
        assert_eq!(
            password_error_message(&ApiError::Unauthorized),
            "Mật khẩu hiện tại không đúng."
        );
        assert_eq!(
            password_error_message(&ApiError::BadRequest("Mã lỗi.".to_string())),
            "Mã lỗi."
        );
    }
}
