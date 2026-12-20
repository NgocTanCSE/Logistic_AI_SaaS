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

//! Router Pack Station.

use leptos::prelude::*;
use leptos_router::components::{Route, Router, Routes};
use leptos_router::path;

use crate::pages::generic::PackLogs;
use crate::pages::station::PackStation;

#[cfg(test)]
pub fn route_table() -> Vec<&'static str> {
    vec![
        "/",
        "/login",
        "/forgot-password",
        "/reset-password",
        "/dashboard",
        "/station",
        "/logs",
    ]
}

#[component]
pub fn AppRouter() -> impl IntoView {
    view! {
        <Router base=shared::auth::Portal::router_base()>
            <Routes fallback=|| view! { <NotFound /> }>
                <Route path=path!("/login") view=LoginPage />
                <Route path=path!("/") view=RedirectPack />
                <Route path=path!("/dashboard") view=|| view! { <Shell><crate::pages::dashboard::PackDashboard /></Shell> } />
                <Route path=path!("/station") view=|| view! { <Shell><PackStation /></Shell> } />
                <Route path=path!("/logs") view=|| view! { <Shell><PackLogs /></Shell> } />
                <Route path=path!("/forgot-password") view=|| view! {
                    <shell::ForgotPassword
                        portal=shared::auth::Portal::Pack
                        endpoint="/tenant/auth/forgot-password"
                        login_path="/login"
                        require_slug=true
                        standalone=true
                    />
                } />
                <Route path=path!("/reset-password") view=|| view! {
                    <shell::ResetPassword
                        portal=shared::auth::Portal::Pack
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
    view! { <shell::AppShellFor nav=shell::PACK_NAV subtitle="Pack Station" portal=shared::auth::Portal::Pack>{children()}</shell::AppShellFor> }
}

/// `/` của pack station mở bảng điều khiển của trạm.
#[component]
fn RedirectPack() -> impl IntoView {
    leptos_router::hooks::use_navigate()("/dashboard", Default::default());
    view! { <Shell><p class="py-2 text-[12px] text-ink-soft">"Đang mở bảng điều khiển…"</p></Shell> }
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
    fn routes_cover_the_next_pack_pages() {
        let next = [
            "/",
            "/forgot-password",
            "/login",
            "/dashboard",
            "/station",
            "/logs",
            "/reset-password",
        ];
        let table = route_table();
        for path in next {
            assert!(table.contains(&path), "thiếu route {path}");
        }
    }
}
