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

//! Router ứng dụng tài xế (PWA).
//!
//! Menu dưới đáy theo kiểu app di động thay vì nav ngang 7 nhóm của portal
//! web: màn hình điện thoại chỉ đủ chỗ cho 4–5 mục.

use leptos::prelude::*;
use leptos_router::components::{Route, Router, Routes};
use leptos_router::path;

use ui::{Icon, IconName};

use crate::pages::login::Login;
use crate::pages::screens::{
    DriverExpenses, DriverHome, DriverProfile, DriverSafety, DriverTracking, DriverTripDetail,
    DriverTrips, PodUpload,
};

#[cfg(test)]
pub fn route_table() -> Vec<&'static str> {
    vec![
        "/",
        "/login",
        "/forgot-password",
        "/reset-password",
        "/trips",
        "/trip/:id",
        "/trip/:id/stop/:stop_id/pod",
        "/earnings",
        "/remittance",
        "/expenses",
        "/safety",
        "/tracking",
        "/profile",
    ]
}

#[component]
pub fn AppRouter() -> impl IntoView {
    view! {
        <Router base=shared::auth::Portal::router_base()>
            <Routes fallback=|| view! { <MobileShell><NotFound /></MobileShell> }>
                <Route path=path!("/login") view=Login />
                <Route path=path!("/forgot-password") view=|| view! {
                    <shell::ForgotPassword
                        portal=shared::auth::Portal::Driver
                        endpoint="/mobile/auth/forgot-password"
                        login_path="/login"
                        require_slug=true
                        standalone=true
                    />
                } />
                <Route path=path!("/reset-password") view=|| view! {
                    <shell::ResetPassword
                        portal=shared::auth::Portal::Driver
                        endpoint="/mobile/auth/reset-password"
                        login_path="/login"
                        require_slug=true
                        standalone=true
                    />
                } />
                <Route path=path!("/") view=|| view! { <MobileShell nav=Nav::Home><DriverHome /></MobileShell> } />
                <Route path=path!("/trips") view=|| view! { <MobileShell><DriverTrips /></MobileShell> } />
                <Route path=path!("/trip/:id") view=DriverTripPage />
                <Route path=path!("/trip/:id/stop/:stop_id/pod") view=PodPage />
                <Route path=path!("/earnings") view=|| view! { <MobileShell><crate::pages::earnings::EarningsPage /></MobileShell> } />
                <Route path=path!("/remittance") view=|| view! { <MobileShell nav=Nav::Earnings><RemittancePage /></MobileShell> } />
                <Route path=path!("/expenses") view=|| view! { <MobileShell><DriverExpenses /></MobileShell> } />
                <Route path=path!("/safety") view=|| view! { <MobileShell><DriverSafety /></MobileShell> } />
                <Route path=path!("/tracking") view=|| view! { <MobileShell><DriverTracking /></MobileShell> } />
                <Route path=path!("/profile") view=|| view! { <MobileShell><DriverProfile /></MobileShell> } />
                <Route path=path!("/*any") view=|| view! { <MobileShell><NotFound /></MobileShell> } />
            </Routes>
        </Router>
    }
}

#[component]
fn DriverTripPage() -> impl IntoView {
    let params = leptos_router::hooks::use_params_map();
    let id = move || {
        params
            .read()
            .get("id")
            .map(|value| value.to_string())
            .unwrap_or_default()
    };
    view! {
        <MobileShell>
            {move || {
                let id = id();
                view! { <DriverTripDetail id=id /> }
            }}
        </MobileShell>
    }
}

#[component]
fn PodPage() -> impl IntoView {
    let params = leptos_router::hooks::use_params_map();
    let delivery = move || {
        params
            .read()
            .get("stop_id")
            .map(|value| value.to_string())
            .unwrap_or_default()
    };
    view! {
        <MobileShell nav=Nav::Home>
            {move || {
                let delivery_id = delivery();
                view! { <PodUpload delivery_id=delivery_id /> }
            }}
        </MobileShell>
    }
}

#[component]
fn RemittancePage() -> impl IntoView {
    view! { <DriverRemittanceWrapper /> }
}

#[component]
fn DriverRemittanceWrapper() -> impl IntoView {
    view! { <crate::pages::screens::Remittance /> }
}

/// Mục nav dưới đáy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Nav {
    #[default]
    Home,
    Trips,
    Earnings,
    Safety,
    Profile,
}

const NAV_ITEMS: &[(Nav, &str, &str, IconName)] = &[
    (Nav::Home, "Hôm nay", "/", IconName::Home),
    (Nav::Trips, "Chuyến", "/trips", IconName::Route),
    (Nav::Earnings, "Thu nhập", "/earnings", IconName::Wallet),
    (Nav::Safety, "An toàn", "/safety", IconName::Shield),
    (Nav::Profile, "Hồ sơ", "/profile", IconName::User),
];

#[component]
fn MobileShell(#[prop(optional)] nav: Nav, children: Children) -> impl IntoView {
    let location = leptos_router::hooks::use_location();
    let path = move || location.pathname.get();

    let current = move || {
        let mut path = path();
        if let Some(stripped) = path.strip_prefix(shared::auth::Portal::site_base()) {
            path = stripped.to_string();
        }
        let path = format!("/{}", path.trim_start_matches('/'));
        if path == "/" {
            Nav::Home
        } else if path.starts_with("/trips") || path.starts_with("/trip/") {
            Nav::Trips
        } else if path.starts_with("/earnings")
            || path.starts_with("/remittance")
            || path.starts_with("/expenses")
        {
            Nav::Earnings
        } else if path.starts_with("/safety") || path.starts_with("/tracking") {
            Nav::Safety
        } else if path.starts_with("/profile") {
            Nav::Profile
        } else {
            nav
        }
    };

    let items = NAV_ITEMS
        .iter()
        .map(|(item, label, href, icon)| {
            let item = *item;
            let href = *href;
            let icon = *icon;
            view! {
                <a
                    href=shared::auth::Portal::Driver.href(href)
                    class=move || {
                        let active = current() == item;
                        let text = if active {
                            "font-semibold text-ink"
                        } else {
                            "text-ink-faint"
                        };
                        format!(
                            "flex flex-1 flex-col items-center justify-center gap-1 min-h-[44px] px-1 text-[10px] {text}"
                        )
                    }
                >
                    <span class=move || {
                        if current() == item {
                            "flex text-accent"
                        } else {
                            "flex text-ink-faint"
                        }
                    }>
                        <Icon name=icon class="h-[18px] w-[18px]" />
                    </span>
                    {*label}
                </a>
            }
        })
        .collect_view();

    view! {
        <div class="sl-driver-shell min-h-screen bg-surface pb-24">
            <main class="mx-auto max-w-[520px] space-y-6 px-4 py-5">{children()}</main>
            <nav
                data-nav="mobile-tabs"
                class="sl-driver-nav fixed inset-x-0 bottom-0 z-30 flex flex-col border-t border-line bg-surface"
            >
                <div class="mx-auto flex w-full max-w-[520px] pb-[env(safe-area-inset-bottom)]">
                    {items}
                </div>
            </nav>
        </div>
    }
}

#[component]
fn NotFound() -> impl IntoView {
    view! {
        <section class="py-2">
            <p class="font-editorial text-[26px] font-semibold leading-none text-ink">"Không tìm thấy trang"</p>
            <p class="mt-3 text-[12px] text-ink-soft">"Đường dẫn không tồn tại trong ứng dụng tài xế."</p>
            <p class="mt-4"><a class="text-[12px] text-accent underline" href=shared::auth::Portal::Driver.href("/")>"← Về trang chủ"</a></p>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::route_table;

    /// Mỗi màn hình của bản React Native cũ phải có route tương ứng, nếu không
    /// người dùng mất chức năng khi chuyển sang PWA.
    #[test]
    fn routes_cover_the_react_native_screens() {
        let table = route_table();
        for path in [
            "/login",                      // LoginScreen
            "/",                           // HomeScreen
            "/trips",                      // TripsScreen
            "/trip/:id",                   // TripDetailScreen
            "/remittance",                 // RemittanceScreen
            "/expenses",                   // ExpenseScreen
            "/safety",                     // SafetyScreen
            "/tracking",                   // TelematicsScreen
            "/profile",                    // ProfileScreen
            "/earnings",                   // EarningScreen
            "/trip/:id/stop/:stop_id/pod", // PODScreen
        ] {
            assert!(table.contains(&path), "thiếu route {path}");
        }
    }

    #[test]
    fn pod_route_carries_the_delivery_id() {
        let table = route_table();
        let pod = table
            .iter()
            .find(|path| path.contains("/pod"))
            .expect("route POD");
        assert!(
            pod.contains(":stop_id"),
            "route POD phải có tham số mã giao"
        );
    }

    /// Service worker phải bump cache khi release, HTML đi network-first, asset
    /// có hash cache-first, file không hash (trunk-inline/manifest) không bị
    /// cache-first vĩnh viễn.
    #[test]
    fn service_worker_cache_strategy_handles_new_builds() {
        let sw = include_str!("../sw.js");
        assert!(sw.contains(r#"const CACHE = "smartlogi-driver-v2""#));
        assert!(!sw.contains("smartlogi-driver-v1"));
        assert!(sw.contains("async function networkFirst"));
        assert!(sw.contains("async function cacheFirst"));
        assert!(sw.contains(r#"request.mode === "navigate""#));
        assert!(sw.contains("HASHED_ASSET"));
        assert!(sw.contains("trunk-inline"));
        assert!(sw.contains("fallbackUrl"));
        assert!(sw.contains(".keys()"));
    }
}
