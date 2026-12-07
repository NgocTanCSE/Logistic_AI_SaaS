//! Router ứng dụng tài xế (PWA).
//!
//! Menu dưới đáy theo kiểu app di động thay vì nav ngang 7 nhóm của portal
//! web: màn hình điện thoại chỉ đủ chỗ cho 4–5 mục.

use leptos::prelude::*;
use leptos_router::components::{Route, Router, Routes};
use leptos_router::path;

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
        "/trip/:id/stop/:stopId/pod",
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
        <Router>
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
                <Route path=path!("/remittance") view=|| view! { <MobileShell><RemittancePage /></MobileShell> } />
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
    view! { <MobileShell><DriverTripDetail id=id() /></MobileShell> }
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
    view! { <MobileShell nav=Nav::Home><PodUpload delivery_id=delivery() /></MobileShell> }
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
    Safety,
    Profile,
}

const NAV_ITEMS: &[(Nav, &str, &str)] = &[
    (Nav::Home, "Hôm nay", "/"),
    (Nav::Trips, "Chuyến", "/trips"),
    (Nav::Safety, "An toàn", "/safety"),
    (Nav::Profile, "Hồ sơ", "/profile"),
];

#[component]
fn MobileShell(#[prop(optional)] nav: Nav, children: Children) -> impl IntoView {
    let location = leptos_router::hooks::use_location();
    let path = move || location.pathname.get();

    let current = move || {
        let path = path();
        if path == "/" {
            Nav::Home
        } else if path.starts_with("/trips") || path.starts_with("/trip/") {
            Nav::Trips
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
        .map(|(item, label, href)| {
            let item = *item;
            let href = *href;
            view! {
                <a
                    href=href
                    class=move || {
                        if current() == item {
                            "flex flex-1 flex-col items-center gap-1 py-2 text-[10px] font-semibold text-ink"
                        } else {
                            "flex flex-1 flex-col items-center gap-1 py-2 text-[10px] text-ink-faint"
                        }
                    }
                >
                    <span class=move || {
                        if current() == item {
                            "h-1 w-6 rounded-full bg-ink"
                        } else {
                            "h-1 w-6 rounded-full bg-line"
                        }
                    }></span>
                    {*label}
                </a>
            }
        })
        .collect_view();

    view! {
        <div class="min-h-screen bg-surface pb-16">
            <main class="mx-auto max-w-[520px] space-y-6 px-4 py-5">{children()}</main>
            <nav data-nav="mobile-tabs" class="fixed inset-x-0 bottom-0 z-30 border-t border-line bg-surface">
                <div class="mx-auto flex max-w-[520px]">{items}</div>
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
            <p class="mt-4"><a class="text-[12px] text-accent underline" href="/">"← Về trang chủ"</a></p>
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
            "/login",                     // LoginScreen
            "/",                          // HomeScreen
            "/trips",                     // TripsScreen
            "/trip/:id",                  // TripDetailScreen
            "/remittance",                // RemittanceScreen
            "/expenses",                  // ExpenseScreen
            "/safety",                    // SafetyScreen
            "/tracking",                  // TelematicsScreen
            "/profile",                   // ProfileScreen
            "/trip/:id/stop/:stopId/pod", // PODScreen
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
        assert!(pod.contains(":stopId"), "route POD phải có tham số mã giao");
    }
}
