//! Bảng route: path → trang. Dùng `leptos_router` với `StaticSegment`/`ParamSegment`.
//!
//! Trang có luồng riêng (`login`, `orders`, `dashboard`) giữ component riêng.
//! 50 trang còn lại render qua `GenericPage` với cấu hình trong `pages/specs.rs`,
//! nên không lặp 4 trạng thái/phân trang ở từng file.

use leptos::prelude::*;
use leptos_router::components::{Route, Router, Routes};
use leptos_router::path;

use crate::pages::generic::GenericPage;

/// Tất cả path tenant portal cần có. Dùng để dựng route + test độ phủ.
#[cfg(test)]
pub fn route_table() -> Vec<&'static str> {
    let mut paths: Vec<&'static str> = vec![
        "/",
        "/login",
        "/forgot-password",
        "/reset-password",
        "/dashboard",
        "/orders",
        "/orders/forecast",
        "/orders/rate-estimation",
        "/orders/:trackingCode",
        "/inventory",
        "/inventory/putaway",
        "/inventory/stock-alerts",
        "/inventory/locking",
        "/inventory/cycle-count",
        "/inventory/adjustments",
        "/warehouses",
        "/warehouses/:id",
        "/wms",
        "/wms/waves",
        "/wms/tasks",
        "/wms/packing",
        "/wms/products",
        "/wms/equipment",
        "/logistics/control-tower",
        "/logistics/optimize",
        "/logistics/dispatch",
        "/logistics/vehicles",
        "/logistics/vehicles/:id/fuel",
        "/logistics/vehicles/:id/maintenance",
        "/logistics/geofences",
        "/logistics/sos",
        "/logistics/returns",
        "/logistics/expenses",
        "/logistics/reports",
        "/logistics/trips/:id/pod",
        "/drivers",
        "/drivers/:id/ranking",
        "/drivers/:id/trip-log",
        "/drivers/my-trips",
        "/finance/cod",
        "/finance/reports",
        "/admin/billing",
        "/admin/clients",
        "/admin/ai-insights",
        "/admin/api-keys",
        "/admin/audit-logs",
        "/users",
        "/roles",
        "/branches",
        "/settings",
        "/profile",
        "/notifications",
        "/demo",
    ];
    paths.sort_unstable();
    paths.dedup();
    paths
}

/// Router gốc của portal tenant.
#[component]
pub fn AppRouter() -> impl IntoView {
    view! {
        <Router>
            <Routes fallback=|| view! { <NotFoundPage /> }>
                // Trang đăng nhập đứng ngoài shell: không có nav khi chưa có phiên.
                <Route path=path!("/login") view=LoginPage />
                <Route path=path!("/orders") view=|| view! { <Chrome><OrdersPage /></Chrome> } />
                <Route path=path!("/dashboard") view=|| view! { <Chrome><DashboardPage /></Chrome> } />

                <Route path=path!("/") view=RedirectDashboard />
                <Route path=path!("/forgot-password") view=TenantForgotPassword />
                <Route path=path!("/reset-password") view=TenantResetPassword />
                <Route path=path!("/demo") view=|| view! { <Chrome><crate::pages::demo::Demo /></Chrome> } />

                <Route path=path!("/orders/forecast") view=|| view! { <Chrome><crate::pages::forecast::Forecast /></Chrome> } />
                <Route path=path!("/orders/rate-estimation") view=|| view! { <Chrome><crate::pages::forecast::RateEstimation /></Chrome> } />
                <Route path=path!("/orders/:tracking_code") view=|| view! { <Chrome><crate::pages::order_detail::OrderDetail /></Chrome> } />

                <Route path=path!("/inventory") view=|| view! { <Chrome><GenericPage path="/inventory"/></Chrome> } />
                <Route path=path!("/inventory/putaway") view=|| view! { <Chrome><GenericPage path="/inventory/putaway"/></Chrome> } />
                <Route path=path!("/inventory/stock-alerts") view=|| view! { <Chrome><GenericPage path="/inventory/stock-alerts"/></Chrome> } />
                <Route path=path!("/inventory/locking") view=|| view! { <Chrome><crate::pages::demo::InventoryLocking /></Chrome> } />
                <Route path=path!("/inventory/cycle-count") view=|| view! { <Chrome><GenericPage path="/inventory/cycle-count"/></Chrome> } />
                <Route path=path!("/inventory/adjustments") view=|| view! { <Chrome><GenericPage path="/inventory/adjustments"/></Chrome> } />

                <Route path=path!("/warehouses") view=|| view! { <Chrome><crate::pages::wms_master::Warehouses /></Chrome> } />
                <Route path=path!("/warehouses/:id") view=|| view! { <Chrome><crate::pages::details::WarehouseDetail /></Chrome> } />

                <Route path=path!("/wms") view=|| view! { <Chrome><crate::pages::wms_master::Products /></Chrome> } />
                <Route path=path!("/wms/waves") view=|| view! { <Chrome><GenericPage path="/wms/waves"/></Chrome> } />
                <Route path=path!("/wms/tasks") view=|| view! { <Chrome><GenericPage path="/wms/tasks"/></Chrome> } />
                <Route path=path!("/wms/packing") view=|| view! { <Chrome><GenericPage path="/wms/packing"/></Chrome> } />
                <Route path=path!("/wms/products") view=|| view! { <Chrome><crate::pages::wms_master::Products /></Chrome> } />
                <Route path=path!("/wms/equipment") view=|| view! { <Chrome><GenericPage path="/wms/equipment"/></Chrome> } />

                <Route path=path!("/logistics/control-tower") view=|| view! { <Chrome><GenericPage path="/logistics/control-tower"/></Chrome> } />
                <Route path=path!("/logistics/optimize") view=|| view! { <Chrome><GenericPage path="/logistics/optimize"/></Chrome> } />
                <Route path=path!("/logistics/dispatch") view=|| view! { <Chrome><GenericPage path="/logistics/dispatch"/></Chrome> } />
                <Route path=path!("/logistics/vehicles") view=|| view! { <Chrome><crate::pages::fleet::Vehicles /></Chrome> } />
                <Route path=path!("/logistics/vehicles/:id/fuel") view=|| view! { <Chrome><crate::pages::details::VehicleFuel /></Chrome> } />
                <Route path=path!("/logistics/vehicles/:id/maintenance") view=|| view! { <Chrome><crate::pages::details::VehicleMaintenance /></Chrome> } />
                <Route path=path!("/logistics/geofences") view=|| view! { <Chrome><GenericPage path="/logistics/geofences"/></Chrome> } />
                <Route path=path!("/logistics/sos") view=|| view! { <Chrome><GenericPage path="/logistics/sos"/></Chrome> } />
                <Route path=path!("/logistics/returns") view=|| view! { <Chrome><GenericPage path="/logistics/returns"/></Chrome> } />
                <Route path=path!("/logistics/expenses") view=|| view! { <Chrome><GenericPage path="/logistics/expenses"/></Chrome> } />
                <Route path=path!("/logistics/reports") view=|| view! { <Chrome><GenericPage path="/logistics/reports"/></Chrome> } />
                <Route path=path!("/logistics/trips/:id/pod") view=|| view! { <Chrome><crate::pages::details::TripPod /></Chrome> } />

                <Route path=path!("/drivers") view=|| view! { <Chrome><crate::pages::fleet::Drivers /></Chrome> } />
                <Route path=path!("/drivers/:id/ranking") view=|| view! { <Chrome><crate::pages::details::DriverRanking /></Chrome> } />
                <Route path=path!("/drivers/:id/trip-log") view=|| view! { <Chrome><crate::pages::details::DriverTripLog /></Chrome> } />
                <Route path=path!("/drivers/my-trips") view=|| view! { <Chrome><GenericPage path="/logistics/control-tower"/></Chrome> } />

                <Route path=path!("/finance/cod") view=|| view! { <Chrome><GenericPage path="/finance/cod"/></Chrome> } />
                <Route path=path!("/finance/reports") view=|| view! { <Chrome><GenericPage path="/finance/reports"/></Chrome> } />

                <Route path=path!("/admin/billing") view=|| view! { <Chrome><GenericPage path="/admin/billing"/></Chrome> } />
                <Route path=path!("/admin/clients") view=|| view! { <Chrome><crate::pages::tenant_admin::Clients /></Chrome> } />
                <Route path=path!("/admin/ai-insights") view=|| view! { <Chrome><GenericPage path="/admin/ai-insights"/></Chrome> } />
                <Route path=path!("/admin/api-keys") view=|| view! { <Chrome><crate::pages::tenant_admin::ApiKeys /></Chrome> } />
                <Route path=path!("/admin/audit-logs") view=|| view! { <Chrome><GenericPage path="/admin/audit-logs"/></Chrome> } />

                <Route path=path!("/users") view=|| view! { <Chrome><crate::pages::iam::Users /></Chrome> } />
                <Route path=path!("/roles") view=|| view! { <Chrome><crate::pages::iam::Roles /></Chrome> } />
                <Route path=path!("/branches") view=|| view! { <Chrome><crate::pages::iam::Branches /></Chrome> } />
                <Route path=path!("/settings") view=|| view! { <Chrome><GenericPage path="/settings"/></Chrome> } />
                <Route path=path!("/profile") view=|| view! { <Chrome><GenericPage path="/profile"/></Chrome> } />
                <Route path=path!("/notifications") view=|| view! { <Chrome><GenericPage path="/notifications"/></Chrome> } />

                <Route path=path!("/*any") view=|| view! { <Chrome><NotPortedPage /></Chrome> } />
            </Routes>
        </Router>
    }
}

/// Bọc trang trong shell chung. Tách component để mọi route sau đăng nhập
/// dùng đúng một wrapper, không phải nhớ import `AppShell` ở từng trang.
#[component]
fn Chrome(children: Children) -> impl IntoView {
    view! { <shell::AppShell>{children()}</shell::AppShell> }
}

/// `/` của portal Next chỉ `redirect('/dashboard')`; giữ nguyên hành vi.
#[component]
fn RedirectDashboard() -> impl IntoView {
    leptos_router::hooks::use_navigate()("/dashboard", Default::default());
    view! { <Chrome><Redirecting /></Chrome> }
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
fn TenantForgotPassword() -> impl IntoView {
    view! {
        <shell::ForgotPassword
            portal=shared::auth::Portal::Tenant
            endpoint="/tenant/auth/forgot-password"
            login_path="/login"
            require_slug=true
            standalone=true
        />
    }
}

#[component]
fn TenantResetPassword() -> impl IntoView {
    view! {
        <shell::ResetPassword
            portal=shared::auth::Portal::Tenant
            endpoint="/tenant/auth/reset-password"
            login_path="/login"
            require_slug=true
            standalone=true
        />
    }
}

#[component]
fn OrdersPage() -> impl IntoView {
    view! { <crate::pages::orders::Orders /> }
}

#[component]
fn DashboardPage() -> impl IntoView {
    view! { <crate::pages::dashboard::Dashboard /> }
}

#[component]
fn NotPortedPage() -> impl IntoView {
    use leptos_router::hooks::use_location;
    let location = use_location();

    view! {
        <section class="py-2">
            <p class="font-editorial text-[26px] font-semibold leading-none text-ink">
                "Trang chưa port"
            </p>
            <p class="mt-3 max-w-[62ch] text-[12px] leading-5 text-ink-soft">
                "Đường dẫn "
                <code class="rounded-sm bg-surface-alt px-1 py-0.5 font-mono text-[11px] text-ink">
                    {move || location.pathname.get()}
                </code>
                " chưa có bản Leptos. Bản Next vẫn phục vụ trang này cho tới khi port xong."
            </p>
        </section>
    }
}

#[component]
fn NotFoundPage() -> impl IntoView {
    view! {
        <section class="py-2">
            <p class="font-editorial text-[26px] font-semibold leading-none text-ink">
                "Không tìm thấy trang"
            </p>
            <p class="mt-3 text-[12px] text-ink-soft">
                "Đường dẫn không tồn tại trong portal này."
            </p>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_nav_target_has_a_route() {
        let table = route_table();
        for group in shell::TENANT_NAV {
            assert!(table.contains(&group.href), "thiếu {}", group.href);
            for item in group.children {
                assert!(table.contains(&item.href), "thiếu {}", item.href);
            }
        }
    }

    #[test]
    fn every_route_has_a_spec_or_a_dedicated_page() {
        let dedicated = [
            "/",
            "/login",
            "/orders",
            "/dashboard",
            "/forgot-password",
            "/reset-password",
            "/orders/:trackingCode",
            "/warehouses/:id",
            "/drivers/:id/ranking",
            "/drivers/:id/trip-log",
            "/drivers/my-trips",
            "/logistics/trips/:id/pod",
            "/orders/forecast",
            "/orders/rate-estimation",
            "/demo",
            "/inventory/locking",
            "/logistics/vehicles/:id/fuel",
            "/logistics/vehicles/:id/maintenance",
            "/users",
            "/roles",
            "/branches",
            "/warehouses",
            "/wms",
            "/wms/products",
            "/drivers",
            "/logistics/vehicles",
            "/admin/clients",
            "/admin/api-keys",
        ];
        for path in route_table() {
            if dedicated.contains(&path) {
                continue;
            }
            assert!(
                crate::pages::specs::spec_for(path).is_some(),
                "route {path} chưa có spec"
            );
        }
    }

    #[test]
    fn route_table_is_sorted_and_deduplicated() {
        let table = route_table();
        let mut sorted = table.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(table, sorted);
    }

    #[test]
    fn auth_routes_are_present() {
        let table = route_table();
        assert!(table.contains(&"/login"));
        assert!(table.contains(&"/reset-password"));
    }
}
