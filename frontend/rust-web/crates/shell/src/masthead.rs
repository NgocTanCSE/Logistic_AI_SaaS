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

//! Masthead hai tầng — chế độ ĐỌC (điều hướng) + LÀM (tài khoản).
//!
//! Tầng 1 cao 52px: wordmark + badge portal + tenant + tìm kiếm + trạng thái
//! trực tuyến + chuông + theme + menu tài khoản.
//! Tầng 2 cao 40px: tab chữ theo nhóm; mục active là **gạch chân ink 2px**,
//! không pill. Nhóm có con mở **mega panel 2 cột**; đóng bằng Esc, click ngoài
//! hoặc bấm lại. Dưới 1280px gom nhóm thừa vào "Thêm"; dưới 768px dùng sheet
//! toàn màn hình.
//!
//! Không shadow, không icon trang trí — chỉ chữ và hairline.

use std::time::Duration;

use leptos::html::Details;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::use_location;
use serde_json::Value;

use shared::api::{self, ApiError};
use shared::auth::{current, Portal};

use crate::account::{AccountMenu, AppSwitcher};
use crate::nav::{active_nav_in, group_hint, NavGroup};
use crate::search::GlobalSearch;
use crate::theme::ThemeToggle;
use ui::{Icon, IconName};

/// Nhãn ngắn hiện trong badge cạnh wordmark.
fn portal_badge(portal: Portal) -> &'static str {
    match portal {
        Portal::Tenant => "TENANT",
        Portal::Warehouse => "WAREHOUSE",
        Portal::Logistics => "LOGISTICS",
        Portal::Accounting => "ACCOUNTING",
        Portal::Customer => "CUSTOMER",
        Portal::Pack => "PACK",
        Portal::Admin => "ADMIN",
        Portal::Driver => "DRIVER",
    }
}

/// Trang gốc của portal — bấm wordmark quay về đây.
///
/// Lấy từ `Portal::home()` để một định nghĩa duy nhất: trang mở đầu của app
/// cũng là đích của wordmark và của `landing` khi backend không trả gì.
pub fn portal_home(portal: Portal) -> &'static str {
    portal.home()
}

fn close_details(node: NodeRef<Details>) {
    if let Some(element) = node.get_untracked() {
        let _ = element.remove_attribute("open");
    }
}

/// Sheet toàn màn hình cho <768px (sidebar ẩn dưới breakpoint md).
///
/// Dùng cùng `active_nav_in` với sidebar để trên mobile cũng chỉ đúng một mục
/// được chọn, kể cả khi href nhóm là tiền tố của href nhóm khác.
fn mobile_sheet(nav: &'static [NavGroup], path: Signal<String>) -> impl IntoView {
    let details = NodeRef::<Details>::default();
    let sections = nav
        .iter()
        .map(|group| {
            let root_taken_by_child = group.children.iter().any(|item| item.href == group.href);
            let items = group
                .children
                .iter()
                .map(|item| {
                    let active = move || {
                        active_nav_in(nav, &path.get()) == Some((group.href, item.href))
                    };
                    view! {
                        <a
                            href=shared::auth::Portal::site_href(item.href)
                            class=move || {
                                if active() {
                                    "block rounded-[7px] bg-ink px-3 py-2.5 text-[13px] font-medium text-surface"
                                } else {
                                    "block rounded-[7px] px-3 py-2.5 text-[13px] text-ink-soft"
                                }
                            }
                        >
                            {item.label}
                        </a>
                    }
                })
                .collect_view();
            let root_href = group.href;
            let hint = group_hint(root_href);
            let root_only = group.children.is_empty();
            let root_active = move || {
                active_nav_in(nav, &path.get()) == Some((root_href, root_href))
                    && !root_taken_by_child
            };
            view! {
                <div class="border-b border-line py-2">
                    {if root_only {
                        view! {
                            <a
                                href=shared::auth::Portal::site_href(root_href)
                                class=move || {
                                    let base = "block rounded-[7px] px-3 py-2.5 text-[13px] transition-colors";
                                    if root_active() {
                                        format!("{base} bg-ink font-medium text-surface")
                                    } else {
                                        format!("{base} text-ink-soft")
                                    }
                                }
                            >
                                {group.label}
                            </a>
                        }.into_any()
                    } else {
                        view! {
                            <a
                                href=shared::auth::Portal::site_href(root_href)
                                class=move || {
                                    let base = "block px-3 pb-1 font-mono text-[10px] font-semibold uppercase tracking-[0.14em] transition-colors";
                                    if root_active() {
                                        format!("{base} text-ink")
                                    } else {
                                        format!("{base} text-ink-faint")
                                    }
                                }
                            >
                                {group.label}
                            </a>
                        }.into_any()
                    }}
                    {(!hint.is_empty()).then(|| view! {
                        <p class="px-3 py-1 text-[11px] leading-4 text-ink-faint">{hint}</p>
                    })}
                    {items}
                </div>
            }
        })
        .collect_view();

    view! {
        <details
            node_ref=details
            class="group relative md:hidden"
            on:keydown=move |event| {
                if event.key() == "Escape" {
                    close_details(details);
                }
            }
        >
            <summary
                class="sl-glass-control flex h-10 w-10 cursor-pointer list-none items-center justify-center rounded-[12px] text-ink-soft hover:text-ink"
                aria-label="Mở menu điều hướng"
                title="Mở menu điều hướng"
            >
                <Icon name=IconName::Menu class="h-[18px] w-[18px]" />
            </summary>
            <button
                type="button"
                class="fixed inset-0 top-16 z-30 hidden cursor-default bg-ink/20 group-open:block"
                aria-label="Đóng menu"
                on:click=move |_| close_details(details)
            ></button>
            <div class="sl-mobile-sheet fixed inset-x-0 bottom-0 top-16 z-40 hidden overflow-y-auto border-t border-line bg-surface px-3 pb-8 group-open:block">
                {sections}
            </div>
        </details>
    }
}

/// Trạng thái sức khoẻ thật của API (`GET /api/v1/health`) thay cho badge
/// "Trực tuyến" tĩnh trước đây.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HealthState {
    Checking,
    Online,
    Degraded,
    Offline,
}

fn parse_health(value: &Value) -> HealthState {
    let Some(data) = value.get("data") else {
        return HealthState::Offline;
    };
    let status = data
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let database = data.get("database").and_then(Value::as_bool);
    if status == "ok" && database != Some(false) {
        HealthState::Online
    } else if data.is_object() {
        HealthState::Degraded
    } else {
        HealthState::Offline
    }
}

fn health_from_result(result: Result<Value, ApiError>) -> HealthState {
    match result {
        Ok(value) => parse_health(&value),
        Err(ApiError::Network(_)) => HealthState::Offline,
        Err(_) => HealthState::Degraded,
    }
}

fn health_label(state: HealthState) -> &'static str {
    match state {
        HealthState::Checking => "Đang kiểm tra",
        HealthState::Online => "Trực tuyến",
        HealthState::Degraded => "Suy giảm",
        HealthState::Offline => "Mất kết nối",
    }
}

fn health_dot_class(state: HealthState) -> &'static str {
    match state {
        HealthState::Checking => "bg-ink-faint",
        HealthState::Online => "bg-success",
        HealthState::Degraded => "bg-warning",
        HealthState::Offline => "bg-danger",
    }
}

fn refresh_health(set_health: WriteSignal<HealthState>) {
    spawn_local(async move {
        let result = api::get(Portal::Tenant, "/health").await;
        set_health.set(health_from_result(result));
    });
}

#[component]
fn HealthBadge() -> impl IntoView {
    let (health, set_health) = signal(HealthState::Checking);

    Effect::new(move |_| {
        refresh_health(set_health);
        let handle = set_interval_with_handle(
            move || {
                let visible = web_sys::window()
                    .and_then(|window| window.document())
                    .map(|document| !document.hidden())
                    .unwrap_or(true);
                if visible {
                    refresh_health(set_health);
                }
            },
            Duration::from_secs(30),
        )
        .ok();
        on_cleanup(move || {
            if let Some(handle) = handle {
                handle.clear();
            }
        });
    });

    view! {
        <span
            class="hidden items-center gap-1.5 rounded-full border border-line px-2.5 py-1 text-[10px] uppercase tracking-[0.12em] text-ink-faint xl:flex"
            title=move || format!("Sức khoẻ API: {}", health_label(health.get()))
        >
            <span class=move || format!("h-1.5 w-1.5 rounded-full {}", health_dot_class(health.get()))></span>
            {move || health_label(health.get())}
        </span>
    }
}

/// Header hai tầng. Portal quyết định badge, trang gốc, tìm kiếm và chuông.
#[component]
pub fn Masthead(
    portal: Portal,
    #[prop(into)] subtitle: String,
    #[prop(default = crate::nav::TENANT_NAV)] nav: &'static [NavGroup],
) -> impl IntoView {
    let location = use_location();
    let path = Signal::derive(move || location.pathname.get());

    let slug = current(portal)
        .map(|session| session.slug.trim().to_string())
        .unwrap_or_default();
    let crumb = if slug.is_empty() { subtitle } else { slug };

    view! {
        <header class="sl-masthead sticky top-0 z-30 border-b border-line bg-surface">
            <div class="flex h-16 w-full items-center gap-3 px-4 sm:px-6 lg:px-8">
                <div class="md:hidden">
                    {mobile_sheet(nav, path)}
                </div>
                <div class="hidden min-w-0 max-w-[180px] shrink-0 flex-col md:flex">
                    <span class="truncate text-[14px] font-semibold leading-none text-ink">
                        {crumb}
                    </span>
                    <span class="mt-1 font-mono text-[10px] uppercase tracking-[0.12em] text-ink-faint">
                        {portal_badge(portal)}
                    </span>
                </div>

                <div class="ml-auto flex shrink-0 items-center gap-2.5">
                    <div class="hidden lg:block">
                        <GlobalSearch portal=portal />
                    </div>
                    <HealthBadge />
                    {(portal == Portal::Tenant).then(|| view! { <crate::realtime::NotificationBell /> })}
                    <ThemeToggle />
                    <AppSwitcher portal=portal />
                    <AccountMenu portal=portal />
                </div>
            </div>
        </header>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn health_badge_reflects_real_health_payload() {
        assert_eq!(
            parse_health(&json!({ "data": { "status": "ok", "database": true } })),
            HealthState::Online
        );
        assert_eq!(
            parse_health(&json!({ "data": { "status": "degraded", "database": false } })),
            HealthState::Degraded
        );
        assert_eq!(parse_health(&json!({ "data": null })), HealthState::Offline);
        assert_eq!(
            health_from_result(Err(ApiError::Network("mất mạng".to_string()))),
            HealthState::Offline
        );
        assert_eq!(
            health_from_result(Err(ApiError::Server("503".to_string()))),
            HealthState::Degraded
        );
        // Không còn badge tĩnh "Trực tuyến" khi chưa có kết quả health.
        assert_eq!(health_label(HealthState::Checking), "Đang kiểm tra");
        assert_eq!(health_label(HealthState::Online), "Trực tuyến");
        assert_eq!(health_dot_class(HealthState::Offline), "bg-danger");
    }
}
