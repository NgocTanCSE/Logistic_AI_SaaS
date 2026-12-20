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

//! Menu tài khoản — chế độ LÀM (đăng xuất) trên masthead.
//!
//! Thay avatar "SL" giả của bản cũ: lấy **phiên thật** từ
//! `shared::auth::current(portal)`, hiện chữ cái đầu của email, vai trò và
//! tenant. Không có phiên thì hiện "Khách" + link đăng nhập.
//!
//! Đóng bằng Esc hoặc click ngoài (overlay trong suốt). Không pill, không
//! shadow; panel radius 2px.

use leptos::html::Details;
use leptos::prelude::*;
use leptos_router::hooks::use_navigate;

use shared::auth::{current, Portal};
use ui::{Icon, IconName};

/// Nhãn vai trò đọc được. Mã lạ giữ nguyên để không bịa nghĩa.
fn role_label(role: &str) -> String {
    match role {
        "OWNER" => "Chủ doanh nghiệp".to_string(),
        "ADMIN" | "TENANT_ADMIN" => "Quản trị tenant".to_string(),
        "SUPER_ADMIN" => "Quản trị nền tảng".to_string(),
        "TENANT_USER" => "Nhân viên tenant".to_string(),
        "WAREHOUSE_MANAGER" => "Quản lý kho".to_string(),
        "WAREHOUSE_STAFF" => "Nhân viên kho".to_string(),
        "LOGISTICS_MANAGER" => "Điều phối vận tải".to_string(),
        "ACCOUNTANT" => "Kế toán".to_string(),
        "STAFF" | "OPERATOR" => "Nhân viên vận hành".to_string(),
        "DRIVER" => "Tài xế".to_string(),
        "CUSTOMER_CLIENT" | "CUSTOMER" => "Khách hàng".to_string(),
        "" => "Chưa rõ vai trò".to_string(),
        other => other.replace('_', " ").to_lowercase(),
    }
}

/// Chữ cái đầu của tên đăng nhập — không phải avatar giả, đây là ký tự thật
/// suy ra từ email đang đăng nhập.
fn initial_of(email: &str) -> String {
    email
        .trim()
        .chars()
        .next()
        .map(|character| character.to_uppercase().to_string())
        .unwrap_or_else(|| "?".to_string())
}

fn close(details: NodeRef<Details>) {
    if let Some(element) = details.get_untracked() {
        let _ = element.remove_attribute("open");
    }
}

/// App khác app đang mở, sắp theo thứ tự backend trả (registry), bỏ app hiện
/// tại để danh sách không có một dòng trỏ về chính trang đang xem.
fn other_apps(portal: Portal) -> Vec<shared::auth::AppRef> {
    current(portal)
        .map(|session| select_other_apps(&session.apps, portal))
        .unwrap_or_default()
}

/// Phần lọc thuần (không chạm `localStorage`) để test được ngoài trình duyệt.
fn select_other_apps(apps: &[shared::auth::AppRef], portal: Portal) -> Vec<shared::auth::AppRef> {
    apps.iter()
        .filter(|app| app.id != portal.app_id() && !app.path.trim().is_empty())
        .cloned()
        .collect()
}

/// Bộ chuyển ứng dụng trên masthead.
///
/// Chỉ hiện khi tài khoản được cấp từ hai app trở lên: một app thì không có gì
/// để chuyển, và một tab thừa trên mỗi trang chỉ làm rối header.
///
/// Ẩn trên màn hẹp (`sm`): mobile đã có sheet điều hướng, và mục chuyển app
/// trong menu tài khoản vẫn dùng được.
#[component]
pub fn AppSwitcher(portal: Portal) -> impl IntoView {
    let details = NodeRef::<Details>::default();
    let apps = other_apps(portal);
    if apps.is_empty() {
        return view! { <span></span> }.into_any();
    }

    let current_label = shared::auth::app_directory_entry(portal.app_id())
        .map(|(label, _, _)| label)
        .unwrap_or("Ứng dụng");
    let total = apps.len() + 1;

    view! {
        <details
            node_ref=details
            class="group relative hidden shrink-0 md:block"
            on:keydown=move |event| {
                if event.key() == "Escape" {
                    close(details);
                }
            }
        >
            <summary
                class="sl-glass-control flex h-10 cursor-pointer list-none items-center gap-1.5 rounded-[12px] px-3 text-[12px] font-medium text-ink-soft hover:text-ink"
                aria-label="Chuyển ứng dụng"
            >
                <span class="truncate">{current_label}</span>
                <span class="font-mono text-[9px] text-ink-faint">
                    {format!("{total}")}
                </span>
                <Icon name=IconName::ChevronDown class="h-3.5 w-3.5 text-ink-faint" />
            </summary>

            <button
                type="button"
                class="fixed inset-0 z-30 hidden cursor-default group-open:block"
                aria-label="Đóng bộ chuyển ứng dụng"
                on:click=move |_| close(details)
            ></button>

            <div class="absolute left-0 top-full z-40 mt-1.5 hidden w-[240px] overflow-hidden rounded-panel border border-line bg-surface shadow-panel group-open:block">
                <p class="border-b border-line px-3 py-2 text-[10px] uppercase tracking-[0.12em] text-ink-faint">
                    "Chuyển ứng dụng"
                </p>
                <ul class="divide-y divide-line">
                    {apps.into_iter().map(|app| view! {
                        <li>
                            <a
                                href=app.path
                                class="block px-3.5 py-2.5 text-[13px] font-medium text-ink-soft hover:bg-surface-alt hover:text-ink"
                            >
                                {app.label}
                            </a>
                        </li>
                    }).collect_view()}
                </ul>
            </div>
        </details>
    }
    .into_any()
}

#[component]
pub fn AccountMenu(portal: Portal) -> impl IntoView {
    let session = current(portal);
    let navigate = use_navigate();
    let details = NodeRef::<Details>::default();

    let email = session
        .as_ref()
        .map(|session| session.email.trim().to_string())
        .filter(|email| !email.is_empty());
    let initial = email
        .as_deref()
        .map(initial_of)
        .unwrap_or_else(|| "?".to_string());
    let name = email
        .as_deref()
        .map(|email| email.split('@').next().unwrap_or(email).to_string())
        .unwrap_or_else(|| "Khách".to_string());
    let role = role_label(
        session
            .as_ref()
            .map(|session| session.role.as_str())
            .unwrap_or_default(),
    );
    let tenant = session
        .as_ref()
        .map(|session| session.slug.trim().to_string())
        .unwrap_or_default();

    // Menu tài khoản cũng liệt kê app khác: trên mobile bộ chuyển ở masthead
    // bị ẩn, nên đây là lối vào duy nhất.
    let other_apps = other_apps(portal);

    let logout = move |_| {
        shared::auth::clear(portal);
        // `use_navigate` tự ghép router base; chỉ truyền route trong site.
        navigate("/login", Default::default());
    };
    let login_path = portal.login_path();

    view! {
        <details
            node_ref=details
            class="group relative"
            on:keydown=move |event| {
                if event.key() == "Escape" {
                    close(details);
                }
            }
        >
            <summary
                class="sl-glass-control flex h-10 w-10 cursor-pointer list-none items-center justify-center rounded-[12px] text-[13px] font-semibold text-ink"
                aria-label="Mở menu tài khoản"
                title="Mở menu tài khoản"
            >
                {initial}
            </summary>

            // Overlay trong suốt: click ngoài là đóng, không phải một lớp mờ.
            <button
                type="button"
                class="fixed inset-0 z-30 hidden cursor-default group-open:block"
                aria-label="Đóng menu tài khoản"
                on:click=move |_| close(details)
            ></button>

            <div class="absolute right-0 top-full z-40 mt-1.5 hidden w-[272px] overflow-hidden rounded-panel border border-line bg-surface shadow-panel group-open:block">
                <div class="border-b border-line px-3 py-3">
                    <p class="truncate text-[13px] font-semibold text-ink">{name}</p>
                    {email.clone().map(|email| view! {
                        <p class="mt-1 truncate text-[12px] text-ink-soft">{email}</p>
                    })}
                    <div class="mt-2 flex flex-wrap gap-x-2 gap-y-1 text-[10px] uppercase tracking-[0.1em] text-ink-faint">
                        <span>{role}</span>
                        {(!tenant.is_empty()).then(|| view! {
                            <span class="font-mono normal-case tracking-normal">"· " {tenant}</span>
                        })}
                    </div>
                </div>

                // App switcher: tài khoản nhiều vai trò đổi app mà không phải
                // đăng nhập lại (5 site nhân viên dùng chung phiên).
                {(!other_apps.is_empty()).then(|| {
                    let rows = other_apps.clone();
                    view! {
                        <div class="border-b border-line px-3 py-2.5">
                            <p class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">
                                "Chuyển ứng dụng"
                            </p>
                            <ul class="mt-1.5 space-y-0.5">
                                {rows.into_iter().map(|app| {
                                    let href = app.path.clone();
                                    view! {
                                        <li>
                                            <a
                                                href=href
                                                class="block truncate py-1.5 text-[13px] font-medium text-ink-soft hover:text-accent"
                                            >
                                                {app.label}
                                            </a>
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                        </div>
                    }
                })}
                {if session.is_some() {
                    view! {
                        <button
                            type="button"
                            class="flex w-full items-center gap-2 px-3.5 py-3 text-left text-[13px] font-medium text-ink-soft hover:bg-surface-alt hover:text-ink"
                            on:click=logout
                        >
                            <Icon name=IconName::LogOut class="h-4 w-4" />
                            "Đăng xuất"
                        </button>
                    }.into_any()
                } else {
                    view! {
                        <a
                            href=login_path
                            class="block px-3.5 py-3 text-[13px] font-medium text-ink-soft hover:bg-surface-alt hover:text-ink"
                        >
                            "Đăng nhập"
                        </a>
                    }.into_any()
                }}
            </div>
        </details>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, path: &str) -> shared::auth::AppRef {
        shared::auth::AppRef {
            id: id.to_string(),
            label: id.to_uppercase(),
            path: path.to_string(),
        }
    }

    /// Bộ chuyển chỉ có nghĩa khi tài khoản thuộc nhiều app. Chỗ dễ sai là
    /// "quên bỏ app hiện tại" và "quên bỏ dòng path rỗng".
    #[test]
    fn switcher_lists_only_the_other_apps() {
        let session = vec![
            app("wms", "/warehouse/today"),
            app("pack", "/pack/dashboard"),
            app("tms", "/logistics/dispatch"),
        ];

        let rows = select_other_apps(&session, Portal::Warehouse);
        let ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, vec!["pack", "tms"]);
    }

    #[test]
    fn switcher_hides_rows_without_a_path() {
        let session = vec![app("wms", "/warehouse/today"), app("pack", "  ")];
        assert!(select_other_apps(&session, Portal::Warehouse).is_empty());
    }

    #[test]
    fn single_app_account_has_nothing_to_switch() {
        let session = vec![app("driver", "/driver/")];
        assert!(select_other_apps(&session, Portal::Driver).is_empty());
    }

    #[test]
    fn role_labels_cover_every_domain_role() {
        for (role, expected) in [
            ("TENANT_ADMIN", "Quản trị tenant"),
            ("TENANT_USER", "Nhân viên tenant"),
            ("WAREHOUSE_MANAGER", "Quản lý kho"),
            ("WAREHOUSE_STAFF", "Nhân viên kho"),
            ("LOGISTICS_MANAGER", "Điều phối vận tải"),
            ("ACCOUNTANT", "Kế toán"),
            ("DRIVER", "Tài xế"),
            ("CUSTOMER_CLIENT", "Khách hàng"),
            ("SUPER_ADMIN", "Quản trị nền tảng"),
        ] {
            assert_eq!(role_label(role), expected, "nhãn của {role}");
        }
    }

    #[test]
    fn unknown_role_falls_back_instead_of_guessing() {
        assert_eq!(role_label("SOMETHING_NEW"), "something new");
        assert_eq!(role_label(""), "Chưa rõ vai trò");
    }
}
