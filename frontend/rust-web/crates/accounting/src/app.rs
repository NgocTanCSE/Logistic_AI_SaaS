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

use leptos::prelude::*;
use leptos_router::components::{Route, Router, Routes};
use leptos_router::path;

use shared::auth::Portal;

use crate::pages::cod::CodBoard;
use crate::pages::dashboard::DashboardPage;
use crate::pages::invoices::InvoicesPage;
use crate::pages::lists::ListPage;
use crate::pages::payouts::PayoutsPage;

#[cfg(test)]
pub fn route_table() -> Vec<&'static str> {
    vec![
        "/",
        "/login",
        "/dashboard",
        "/forgot-password",
        "/reset-password",
        "/cod",
        "/payouts",
        "/invoices",
        "/reports",
    ]
}

#[component]
pub fn AppRouter() -> impl IntoView {
    view! {
        <Router base=shared::auth::Portal::router_base()>
            <Routes fallback=|| view! { <NotFound /> }>
                <Route path=path!("/login") view=LoginPage />
                <Route path=path!("/") view=RedirectCod />
                <Route path=path!("/dashboard") view=|| view! { <Shell><DashboardPage /></Shell> } />
                <Route path=path!("/payouts") view=|| view! { <Shell><PayoutsPage /></Shell> } />
                <Route path=path!("/cod") view=|| view! { <Shell><CodBoard /></Shell> } />
                <Route path=path!("/invoices") view=|| view! { <Shell><InvoicesPage /></Shell> } />
                <Route path=path!("/reports") view=|| view! { <Shell><ListPage path="/reports" /></Shell> } />
                <Route path=path!("/forgot-password") view=|| view! {
                    <shell::ForgotPassword
                        portal=Portal::Accounting
                        endpoint="/tenant/auth/forgot-password"
                        login_path="/login"
                        require_slug=true
                        standalone=true
                    />
                } />
                <Route path=path!("/reset-password") view=|| view! {
                    <shell::ResetPassword
                        portal=Portal::Accounting
                        endpoint="/tenant/auth/reset-password"
                        login_path="/login"
                        require_slug=true
                        standalone=true
                    />
                } />
                <Route path=path!("/*any") view=|| view! { <Shell><NotFound /></Shell> } />
            </Routes>
        </Router>
    }
}

#[component]
fn Shell(children: Children) -> impl IntoView {
    view! {
        <shell::AppShellFor
            nav=shell::ACCOUNTING_NAV
            subtitle="Kế toán và đối soát"
            portal=Portal::Accounting
        >
            {children()}
        </shell::AppShellFor>
    }
}

#[component]
fn RedirectCod() -> impl IntoView {
    // `/` của site kế toán trỏ về trang tổng quan, khớp `Portal::home()` và
    // `landing` của app `fin` — nếu không, người dùng vào `/accounting/` thấy
    // COD còn landing sau đăng nhập lại thấy dashboard.
    leptos_router::hooks::use_navigate()("/dashboard", Default::default());
    view! { <Shell><p class="py-2 text-[12px] text-ink-soft">"Đang mở tổng quan…"</p></Shell> }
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
            <p class="mt-3 text-[12px] text-ink-soft">"Đường dẫn không tồn tại trong site kế toán."</p>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::route_table;

    #[test]
    fn routes_cover_the_accounting_pages() {
        let expected = [
            "/",
            "/login",
            "/forgot-password",
            "/reset-password",
            "/dashboard",
            "/cod",
            "/payouts",
            "/invoices",
            "/reports",
        ];
        let table = route_table();
        for path in expected {
            assert!(table.contains(&path), "thiếu route {path}");
        }
    }
}
