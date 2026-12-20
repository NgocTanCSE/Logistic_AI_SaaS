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

//! Khung portal: masthead hai tầng + vùng nội dung.
//!
//! Bố cục v2 (`tasks/design-language.md` §5): masthead 52px, nav tab 40px,
//! không sidebar. Nội dung canh giữa tối đa 1440px, nhịp dọc 28px.
//!
//! `AppShellFor` giữ nguyên chữ ký cũ (nav + subtitle) và thêm prop optional
//! `portal` để masthead biết badge/tìm kiếm/chuông. Portal chưa truyền thì
//! suy ra từ `subtitle`, nhờ vậy 4 portal vẫn compile trước khi cập nhật.

use leptos::prelude::*;

use shared::auth::Portal;

use crate::masthead::Masthead;
use crate::nav::{is_active, visible_nav, NavGroup, TENANT_NAV};
use crate::sidebar::Sidebar;

fn infer_portal(subtitle: &str) -> Portal {
    match subtitle {
        "Customer" => Portal::Customer,
        "Pack Station" | "Pack" => Portal::Pack,
        "Super Admin" | "Admin" => Portal::Admin,
        "Driver" | "Tài xế" => Portal::Driver,
        _ => Portal::Tenant,
    }
}

#[component]
pub fn TopNav(
    #[prop(into, default = String::from("Tenant"))] subtitle: String,
    #[prop(default = TENANT_NAV)] nav: &'static [NavGroup],
) -> impl IntoView {
    view! { <Masthead portal=infer_portal(&subtitle) subtitle=subtitle nav=nav /> }
}

#[component]
pub fn AppShell(children: Children) -> impl IntoView {
    view! { <AppShellFor nav=TENANT_NAV subtitle="Tenant">{children()}</AppShellFor> }
}

fn nav_allower(portal: Portal) -> impl Fn(&str) -> bool {
    move |permission: &str| match shared::auth::current(portal) {
        Some(session) => session.allows(permission),
        None => false,
    }
}

#[component]
pub fn AppShellFor(
    nav: &'static [NavGroup],
    #[prop(into)] subtitle: String,
    #[prop(optional)] portal: Option<Portal>,
    children: Children,
) -> impl IntoView {
    let portal = portal.unwrap_or_else(|| infer_portal(&subtitle));
    let allows = nav_allower(portal);
    let filtered: &'static [NavGroup] =
        Box::leak(visible_nav(portal, nav, &allows).into_boxed_slice());
    let (expanded, set_expanded) = signal(true);
    view! {
        <div class="sl-shell min-h-[100dvh] bg-canvas text-ink">
            <Sidebar
                portal=portal
                nav=filtered
                subtitle=subtitle.clone()
                expanded=expanded
                set_expanded=set_expanded
            />
            <div class=move || {
                if expanded.get() { "md:pl-56" } else { "md:pl-16" }
            }>
                <Masthead portal=portal subtitle=subtitle nav=filtered />
                <main class="sl-page-enter w-full px-4 py-6 sm:px-6 lg:px-8 lg:py-8">{children()}</main>
            </div>
        </div>
    }
}

/// Khung trang công khai (tra cứu vận đơn, không cần đăng nhập): không
/// sidebar, không nav nhân viên, không menu tài khoản — chỉ wordmark và lối
/// vào đăng nhập.
#[component]
pub fn PublicShell(children: Children) -> impl IntoView {
    view! {
        <div class="min-h-[100dvh] bg-canvas text-ink">
            <header class="border-b border-line bg-surface">
                <div class="mx-auto flex w-full max-w-5xl items-center justify-between gap-4 px-4 py-4 sm:px-6 lg:px-8">
                    <a href=Portal::Customer.href("/track") class="flex items-center gap-2.5">
                        <span class="flex h-8 w-8 items-center justify-center rounded-[9px] bg-ink font-mono text-[12px] font-bold text-surface">"S"</span>
                        <span class="font-editorial text-[20px] font-semibold leading-none text-ink">"SmartLogi"</span>
                    </a>
                    <a
                        href=Portal::Customer.href("/login")
                        class="text-[12px] font-medium text-ink-soft hover:text-ink"
                    >
                        "Đăng nhập"
                    </a>
                </div>
            </header>
            <main class="mx-auto w-full max-w-5xl px-4 py-6 sm:px-6 lg:px-8">{children()}</main>
        </div>
    }
}

pub fn link_active_class(path: &str, href: &str) -> &'static str {
    if is_active(path, href) {
        "flex h-10 items-center border-b-2 border-ink px-2.5 text-[12px] font-medium text-ink"
    } else {
        "flex h-10 items-center border-b-2 border-transparent px-2.5 text-[12px] font-medium text-ink-soft hover:bg-surface-alt hover:text-ink"
    }
}
