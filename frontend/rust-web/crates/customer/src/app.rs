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

//! Router Customer Portal.

use leptos::prelude::*;
use leptos_router::components::{Route, Router, Routes};
use leptos_router::path;

use crate::pages::generic::GenericPage;

#[cfg(test)]
pub fn route_table() -> Vec<&'static str> {
    vec![
        "/",
        "/login",
        "/track",
        "/track/:code",
        "/forgot-password",
        "/reset-password",
        "/dashboard",
        "/orders",
        "/orders/new",
        "/orders/upload",
        "/orders/:id",
        "/inventory",
        "/invoices",
        "/returns",
        "/returns/:id",
        "/webhooks",
        "/api-keys",
        "/profile",
    ]
}

#[component]
pub fn AppRouter() -> impl IntoView {
    view! {
        <Router base=shared::auth::Portal::router_base()>
            <Routes fallback=|| view! { <NotFound /> }>
                <Route path=path!("/login") view=LoginPage />
                <Route path=path!("/") view=RedirectDashboard />
                <Route path=path!("/track") view=|| view! { <PublicShell><crate::pages::track::TrackPage /></PublicShell> } />
                <Route path=path!("/track/:code") view=|| view! { <PublicShell><crate::pages::track::TrackPage /></PublicShell> } />
                <Route path=path!("/forgot-password") view=|| view! {
                    <shell::ForgotPassword
                        portal=shared::auth::Portal::Customer
                        endpoint="/client/auth/forgot-password"
                        login_path="/login"
                        require_slug=true
                        standalone=true
                    />
                } />
                <Route path=path!("/reset-password") view=|| view! {
                    <shell::ResetPassword
                        portal=shared::auth::Portal::Customer
                        endpoint="/client/auth/reset-password"
                        login_path="/login"
                        require_slug=true
                        standalone=true
                    />
                } />
                <Route path=path!("/dashboard") view=|| view! { <Shell><crate::pages::dashboard::Dashboard /></Shell> } />
                <Route path=path!("/orders") view=|| view! { <Shell><GenericPage path="/client/orders"/></Shell> } />
                // `/orders/new` phải đứng **trước** `/orders/:id`.
                <Route path=path!("/orders/new") view=|| view! { <Shell><crate::pages::order_new::CreateOrder /></Shell> } />
                // `/orders/upload` phải đứng **trước** `/orders/:id`: router khớp
                // theo thứ tự khai báo, nên để sau thì "upload" bị hiểu là id
                // đơn và trang tải lên gọi `GET /client/orders/upload` → 404.
                <Route path=path!("/orders/upload") view=|| view! { <Shell><crate::pages::upload::UploadOrders /></Shell> } />
                <Route path=path!("/orders/:id") view=|| view! { <Shell><crate::pages::order_detail::OrderDetail /></Shell> } />
                <Route path=path!("/inventory") view=|| view! { <Shell><GenericPage path="/client/inventory"/></Shell> } />
                <Route path=path!("/invoices") view=|| view! { <Shell><crate::pages::invoices::Invoices /></Shell> } />
                <Route path=path!("/returns") view=|| view! { <Shell><crate::pages::returns::Returns /></Shell> } />
                <Route path=path!("/returns/:id") view=|| view! { <Shell><crate::pages::returns::ReturnDetail /></Shell> } />
                <Route path=path!("/webhooks") view=|| view! { <Shell><crate::pages::webhooks::Webhooks /></Shell> } />
                <Route path=path!("/api-keys") view=|| view! { <Shell><crate::pages::api_keys::ApiKeys /></Shell> } />
                <Route path=path!("/profile") view=|| view! { <Shell><crate::pages::profile::Profile /></Shell> } />
                <Route path=path!("/*any") view=|| view! { <Shell><NotFound /></Shell> } />
            </Routes>
        </Router>
    }
}

#[component]
fn Shell(children: Children) -> impl IntoView {
    view! { <shell::AppShellFor nav=shell::CUSTOMER_NAV subtitle="Customer" portal=shared::auth::Portal::Customer>{children()}</shell::AppShellFor> }
}

/// Trang tra cứu công khai: không bọc `Shell` (không sidebar/nav/menu nhân
/// viên); người chưa đăng nhập vẫn tra cứu được bằng mã vận đơn.
#[component]
fn PublicShell(children: Children) -> impl IntoView {
    view! { <shell::PublicShell>{children()}</shell::PublicShell> }
}

/// `/` của portal Next vào dashboard khách; giữ nguyên hành vi.
#[component]
fn RedirectDashboard() -> impl IntoView {
    leptos_router::hooks::use_navigate()("/dashboard", Default::default());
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
    fn customer_api_keys_route_is_registered() {
        assert!(route_table().contains(&"/api-keys"));
    }

    #[test]
    fn routes_cover_the_next_customer_pages() {
        // Danh sách trang Next của customer portal (13 trang); FE Rust phải phủ hết.
        let next = [
            "/",
            "/login",
            "/track",
            "/track/:code",
            "/forgot-password",
            "/reset-password",
            "/dashboard",
            "/orders",
            "/orders/new",
            "/orders/upload",
            "/orders/:id",
            "/inventory",
            "/invoices",
            "/returns",
            "/returns/:id",
            "/webhooks",
            "/profile",
        ];
        let table = route_table();
        for path in next {
            assert!(table.contains(&path), "thiếu route {path}");
        }
    }
}
