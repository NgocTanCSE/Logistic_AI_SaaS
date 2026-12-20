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

//! Router Admin Portal (Super Admin).

use leptos::prelude::*;
use leptos_router::components::{Route, Router, Routes};
use leptos_router::path;

use crate::pages::generic::GenericPage;
use shell::HandoffCard;

#[cfg(test)]
pub fn route_table() -> Vec<&'static str> {
    vec![
        "/",
        "/login",
        "/tenant",
        "/forgot-password",
        "/reset-password",
        "/dashboard",
        "/tenants",
        "/tenants/:id",
        "/billing",
        "/platform-report",
        "/audit-logs",
        // Các đường dẫn dưới đây vẫn là route của portal Nền tảng nhưng render
        // `HandoffCard` sang app sở hữu (đơn/OMS, vận đơn/AI/TMS). Giữ trong bảng
        // route vì URL vẫn phải mở được, chỉ không dựng bảng dữ liệu tenant.
        "/orders",
        "/orders/new",
        "/orders/upload",
        "/shipments",
        "/control-tower",
        "/ai-insights",
        "/ai-models",
        "/pricing",
        "/customer-support",
        "/driver-assistant",
        "/managerial-insights",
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
                <Route path=path!("/tenant") view=RedirectDashboard />
                <Route path=path!("/forgot-password") view=|| view! {
                    <shell::ForgotPassword
                        portal=shared::auth::Portal::Admin
                        endpoint="/admin/auth/forgot-password"
                        login_path="/admin/login"
                        standalone=true
                    />
                } />
                <Route path=path!("/reset-password") view=|| view! {
                    <shell::ResetPassword
                        portal=shared::auth::Portal::Admin
                        endpoint="/admin/auth/reset-password"
                        login_path="/admin/login"
                        standalone=true
                    />
                } />
                <Route path=path!("/dashboard") view=|| view! { <Shell><crate::pages::dashboard::Dashboard /></Shell> } />
                <Route path=path!("/tenants") view=|| view! { <Shell><crate::pages::tenants::Tenants /></Shell> } />
                <Route path=path!("/tenants/:id") view=|| view! { <Shell><crate::pages::details::TenantDetail /></Shell> } />
                <Route path=path!("/billing") view=|| view! { <Shell><crate::pages::billing::BillingPage /></Shell> } />
                <Route path=path!("/platform-report") view=|| view! { <Shell><crate::pages::platform_report::PlatformReportPage /></Shell> } />
                <Route path=path!("/audit-logs") view=|| view! { <Shell><crate::pages::audit_logs::AuditLogsPage /></Shell> } />
                // Đơn, vận đơn và AI là dữ liệu **của tenant**: app Nền tảng không
                // sở hữu (`domain::app::APPS`: platform chỉ owns tenant/plan/
                // platform-invoice). Token SUPER_ADMIN không có `tenant_id` nên
                // mọi handler tenant-scope trả 500 — dựng lại bảng ở đây chỉ tạo
                // một màn hình luôn lỗi. Dẫn sang app sở hữu.
                <Route path=path!("/orders") view=|| view! { <Shell><HandoffCard app="oms" inner="orders" reason="Đơn hàng của từng tenant nằm trong app Quản trị đơn."/></Shell> } />
                <Route path=path!("/orders/new") view=|| view! { <Shell><HandoffCard app="oms" inner="orders" reason="Tạo đơn là việc của app Quản trị đơn, nơi có đủ ngữ cảnh kho và tuyến."/></Shell> } />
                <Route path=path!("/orders/upload") view=|| view! { <Shell><HandoffCard app="oms" inner="orders" reason="Tải đơn lên thuộc app Quản trị đơn."/></Shell> } />
                <Route path=path!("/shipments") view=|| view! { <Shell><HandoffCard app="tms" inner="trips" reason="Vận đơn và tiến độ chuyến nằm trong app Điều phối."/></Shell> } />
                <Route path=path!("/control-tower") view=|| view! { <Shell><HandoffCard app="tms" inner="control-tower" reason="Control Tower là màn điều phối realtime của app Điều phối."/></Shell> } />
                <Route path=path!("/pricing") view=|| view! { <Shell><crate::pages::pricing::Pricing /></Shell> } />
                <Route path=path!("/ai-insights") view=|| view! { <Shell><HandoffCard app="tms" inner="ai-insights" reason="Phản hồi dự đoán AI gắn với chuyến, thuộc app Điều phối."/></Shell> } />
                <Route path=path!("/ai-models") view=|| view! { <Shell><HandoffCard app="tms" inner="ai-models" reason="Mô hình AI phục vụ điều phối nên thuộc app Điều phối."/></Shell> } />
                <Route path=path!("/customer-support") view=|| view! { <Shell><crate::pages::assistants::CustomerSupport /></Shell> } />
                <Route path=path!("/driver-assistant") view=|| view! { <Shell><crate::pages::assistants::DriverAssistant /></Shell> } />
                <Route path=path!("/managerial-insights") view=|| view! { <Shell><GenericPage path="/admin/managerial-insights"/></Shell> } />
                <Route path=path!("/profile") view=|| view! { <Shell><crate::pages::profile::ProfilePage /></Shell> } />

                <Route path=path!("/*any") view=|| view! { <Shell><NotFound /></Shell> } />
            </Routes>
        </Router>
    }
}

/// `/` và `/tenant` chỉ là lối vào dashboard, giống `redirect()` của Next.
#[component]
fn RedirectDashboard() -> impl IntoView {
    leptos_router::hooks::use_navigate()("/dashboard", Default::default());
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
    view! { <shell::AppShellFor nav=shell::ADMIN_NAV subtitle="Super Admin" portal=shared::auth::Portal::Admin>{children()}</shell::AppShellFor> }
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
            "/login",
            "/tenant",
            "/forgot-password",
            "/reset-password",
            "/dashboard",
            "/tenants",
            "/tenants/:id",
            "/billing",
            "/platform-report",
            "/audit-logs",
            "/orders",
            "/orders/new",
            "/orders/upload",
            "/shipments",
            "/control-tower",
            "/ai-insights",
            "/ai-models",
            "/pricing",
            "/customer-support",
            "/driver-assistant",
            "/managerial-insights",
            "/profile",
        ];
        let table = route_table();
        for path in next {
            assert!(table.contains(&path), "thiếu route {path}");
        }
    }
}
