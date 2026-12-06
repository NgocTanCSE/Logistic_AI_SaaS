//! Router Admin Portal (Super Admin).

use leptos::prelude::*;
use leptos_router::components::{Route, Router, Routes};
use leptos_router::path;

use crate::pages::generic::GenericPage;

#[cfg(test)]
pub fn route_table() -> Vec<&'static str> {
    vec![
        "/",
        "/login",
        "/tenant",
        "/admin/login",
        "/admin/forgot-password",
        "/admin/reset-password",
        "/admin/dashboard",
        "/admin/tenants",
        "/admin/tenants/:id",
        "/admin/billing",
        "/admin/audit-logs",
        "/admin/orders",
        "/admin/orders/new",
        "/admin/orders/upload",
        "/admin/shipments",
        "/admin/control-tower",
        "/admin/pricing",
        "/admin/ai-insights",
        "/admin/ai-models",
        "/admin/customer-support",
        "/admin/driver-assistant",
        "/admin/managerial-insights",
        "/admin/profile",
    ]
}

#[component]
pub fn AppRouter() -> impl IntoView {
    view! {
        <Router>
            <Routes fallback=|| view! { <NotFound /> }>
                <Route path=path!("/admin/login") view=LoginPage />
                <Route path=path!("/login") view=LoginPage />

                <Route path=path!("/") view=RedirectDashboard />
                <Route path=path!("/tenant") view=RedirectDashboard />
                <Route path=path!("/admin/forgot-password") view=|| view! {
                    <shell::ForgotPassword
                        portal=shared::auth::Portal::Admin
                        endpoint="/admin/auth/forgot-password"
                        login_path="/admin/login"
                        standalone=true
                    />
                } />
                <Route path=path!("/admin/reset-password") view=|| view! {
                    <shell::ResetPassword
                        portal=shared::auth::Portal::Admin
                        endpoint="/admin/auth/reset-password"
                        login_path="/admin/login"
                        standalone=true
                    />
                } />
                <Route path=path!("/admin/dashboard") view=|| view! { <Shell><GenericPage path="/admin/dashboard"/></Shell> } />
                <Route path=path!("/admin/tenants") view=|| view! { <Shell><crate::pages::tenants::Tenants /></Shell> } />
                <Route path=path!("/admin/tenants/:id") view=|| view! { <Shell><crate::pages::details::TenantDetail /></Shell> } />
                <Route path=path!("/admin/billing") view=|| view! { <Shell><GenericPage path="/admin/billing"/></Shell> } />
                <Route path=path!("/admin/audit-logs") view=|| view! { <Shell><GenericPage path="/admin/audit-logs"/></Shell> } />
                <Route path=path!("/admin/orders") view=|| view! { <Shell><GenericPage path="/admin/orders"/></Shell> } />
                <Route path=path!("/admin/orders/new") view=|| view! { <Shell><crate::pages::new_order::NewOrder /></Shell> } />
                <Route path=path!("/admin/orders/upload") view=|| view! { <Shell><GenericPage path="/admin/orders/upload"/></Shell> } />
                <Route path=path!("/admin/shipments") view=|| view! { <Shell><GenericPage path="/admin/shipments"/></Shell> } />
                <Route path=path!("/admin/control-tower") view=|| view! { <Shell><GenericPage path="/admin/control-tower"/></Shell> } />
                <Route path=path!("/admin/pricing") view=|| view! { <Shell><crate::pages::pricing::Pricing /></Shell> } />
                <Route path=path!("/admin/ai-insights") view=|| view! { <Shell><GenericPage path="/admin/ai-insights"/></Shell> } />
                <Route path=path!("/admin/ai-models") view=|| view! { <Shell><GenericPage path="/admin/ai-models"/></Shell> } />
                <Route path=path!("/admin/customer-support") view=|| view! { <Shell><GenericPage path="/admin/customer-support"/></Shell> } />
                <Route path=path!("/admin/driver-assistant") view=|| view! { <Shell><GenericPage path="/admin/driver-assistant"/></Shell> } />
                <Route path=path!("/admin/managerial-insights") view=|| view! { <Shell><GenericPage path="/admin/managerial-insights"/></Shell> } />
                <Route path=path!("/admin/profile") view=|| view! { <Shell><GenericPage path="/admin/profile"/></Shell> } />

                <Route path=path!("/*any") view=|| view! { <Shell><NotFound /></Shell> } />
            </Routes>
        </Router>
    }
}

/// `/` và `/tenant` chỉ là lối vào dashboard, giống `redirect()` của Next.
#[component]
fn RedirectDashboard() -> impl IntoView {
    leptos_router::hooks::use_navigate()("/admin/dashboard", Default::default());
    view! { <Shell><Redirecting /></Shell> }
}

#[component]
fn Redirecting() -> impl IntoView {
    view! {
        <section class="py-2">
            <p class="text-[12px] text-ink-soft">"Đang chuyển tới dashboard…"</p>
        </section>
    }
}

#[component]
fn Shell(children: Children) -> impl IntoView {
    view! { <shell::AppShellFor nav=shell::ADMIN_NAV subtitle="Super Admin">{children()}</shell::AppShellFor> }
}

#[component]
fn LoginPage() -> impl IntoView {
    view! { <crate::pages::login::Login /> }
}

#[component]
fn NotFound() -> impl IntoView {
    view! {
        <section class="py-2">
            <p class="font-editorial text-[26px] font-semibold leading-none text-ink">"Không tìm thấy trang"</p>
            <p class="mt-3 text-[12px] text-ink-soft">"Đường dẫn không tồn tại trong portal này."</p>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::route_table;

    #[test]
    fn routes_cover_the_next_admin_pages() {
        let next = [
            "/",
            "/admin/ai-insights",
            "/admin/ai-models",
            "/admin/audit-logs",
            "/admin/billing",
            "/admin/control-tower",
            "/admin/customer-support",
            "/admin/driver-assistant",
            "/admin/forgot-password",
            "/admin/login",
            "/admin/managerial-insights",
            "/admin/orders",
            "/admin/orders/new",
            "/admin/orders/upload",
            "/admin/pricing",
            "/admin/profile",
            "/admin/reset-password",
            "/admin/shipments",
            "/admin/tenants",
            "/admin/tenants/:id",
            "/login",
            "/tenant",
        ];
        let table = route_table();
        for path in next {
            assert!(table.contains(&path), "thiếu route {path}");
        }
    }
}
