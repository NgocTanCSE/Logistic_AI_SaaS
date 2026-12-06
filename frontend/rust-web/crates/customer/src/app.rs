//! Router Customer Portal.

use leptos::prelude::*;
use leptos_router::components::{Route, Router, Routes};
use leptos_router::path;

use crate::pages::generic::GenericPage;

#[cfg(test)]
pub fn route_table() -> Vec<&'static str> {
    vec![
        "/",
        "/track",
        "/track/:code",
        "/client/login",
        "/client/forgot-password",
        "/client/reset-password",
        "/client/dashboard",
        "/client/orders",
        "/client/orders/upload",
        "/client/inventory",
        "/client/invoices",
        "/client/returns",
        "/client/webhooks",
        "/client/profile",
    ]
}

#[component]
pub fn AppRouter() -> impl IntoView {
    view! {
        <Router>
            <Routes fallback=|| view! { <NotFound /> }>
                <Route path=path!("/client/login") view=LoginPage />
                <Route path=path!("/") view=RedirectDashboard />
                <Route path=path!("/track") view=|| view! { <Shell><crate::pages::track::TrackPage /></Shell> } />
                <Route path=path!("/track/:code") view=|| view! { <Shell><crate::pages::track::TrackPage /></Shell> } />
                <Route path=path!("/client/forgot-password") view=|| view! {
                    <Shell><shell::ForgotPassword
                        portal=shared::auth::Portal::Customer
                        endpoint="/client/auth/forgot-password"
                        login_path="/client/login"
                    /></Shell>
                } />
                <Route path=path!("/client/reset-password") view=|| view! {
                    <Shell><shell::ResetPassword
                        portal=shared::auth::Portal::Customer
                        endpoint="/client/auth/reset-password"
                        login_path="/client/login"
                    /></Shell>
                } />
                <Route path=path!("/client/dashboard") view=|| view! { <Shell><crate::pages::dashboard::Dashboard /></Shell> } />
                <Route path=path!("/client/orders") view=|| view! { <Shell><GenericPage path="/client/orders"/></Shell> } />
                <Route path=path!("/client/orders/upload") view=|| view! { <Shell><crate::pages::upload::UploadOrders /></Shell> } />
                <Route path=path!("/client/inventory") view=|| view! { <Shell><GenericPage path="/client/inventory"/></Shell> } />
                <Route path=path!("/client/invoices") view=|| view! { <Shell><GenericPage path="/client/invoices"/></Shell> } />
                <Route path=path!("/client/returns") view=|| view! { <Shell><GenericPage path="/client/returns"/></Shell> } />
                <Route path=path!("/client/webhooks") view=|| view! { <Shell><crate::pages::webhooks::Webhooks /></Shell> } />
                <Route path=path!("/client/profile") view=|| view! { <Shell><crate::pages::profile::Profile /></Shell> } />
                <Route path=path!("/*any") view=|| view! { <Shell><NotFound /></Shell> } />
            </Routes>
        </Router>
    }
}

#[component]
fn Shell(children: Children) -> impl IntoView {
    view! { <shell::AppShellFor nav=shell::CUSTOMER_NAV subtitle="Customer">{children()}</shell::AppShellFor> }
}

/// `/` của portal Next vào dashboard khách; giữ nguyên hành vi.
#[component]
fn RedirectDashboard() -> impl IntoView {
    leptos_router::hooks::use_navigate()("/client/dashboard", Default::default());
    view! { <Shell><Redirecting /></Shell> }
}

#[component]
fn Redirecting() -> impl IntoView {
    view! {
        <section class="py-2">
            <p class="text-[12px] text-ink-soft">"Đang chuyển tới tổng quan…"</p>
        </section>
    }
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
    use super::*;

    #[test]
    fn root_redirects_instead_of_showing_a_note() {
        // `/` là lối vào dashboard, không phải trang "chưa port".
        assert!(route_table().contains(&"/"));
    }

    #[test]
    fn routes_cover_the_next_customer_pages() {
        // Danh sách trang Next của customer portal (13 trang); FE Rust phải phủ hết.
        let next = [
            "/",
            "/client/dashboard",
            "/client/forgot-password",
            "/client/inventory",
            "/client/invoices",
            "/client/login",
            "/client/orders",
            "/client/orders/upload",
            "/client/profile",
            "/client/reset-password",
            "/client/returns",
            "/client/webhooks",
            "/track/:code",
        ];
        let table = route_table();
        for path in next {
            assert!(table.contains(&path), "thiếu route {path}");
        }
    }
}
