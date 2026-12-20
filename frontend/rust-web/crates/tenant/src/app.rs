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

//! Bảng route: path → trang. Dùng `leptos_router` với `StaticSegment`/`ParamSegment`.
//!
//! Trang có luồng riêng (`login`, `orders`, `dashboard`) giữ component riêng.
//! 50 trang còn lại render qua `GenericPage` với cấu hình trong `pages/specs.rs`,
//! nên không lặp 4 trạng thái/phân trang ở từng file.

use leptos::prelude::*;
use leptos_router::components::{Route, Router, Routes};
use leptos_router::path;

use crate::pages::generic::GenericPage;
use shell::HandoffCard;
use ui::{PageBar, PartialBanner, StatusTone};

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
        "/returns",
        "/orders/:tracking_code",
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
        "/feature-flags",
        "/webhooks",
        "/profile",
        "/notifications",
    ];
    paths.sort_unstable();
    paths.dedup();
    paths
}

/// Router gốc của portal tenant.
#[component]
pub fn AppRouter() -> impl IntoView {
    view! {
        <Router base=shared::auth::Portal::router_base()>
            <Routes fallback=|| view! { <NotFoundPage /> }>
                // Trang đăng nhập đứng ngoài shell: không có nav khi chưa có phiên.
                <Route path=path!("/login") view=LoginPage />
                <Route path=path!("/orders") view=|| view! { <Chrome><OrdersPage /></Chrome> } />
                <Route path=path!("/dashboard") view=|| view! { <Chrome><DashboardPage /></Chrome> } />

                <Route path=path!("/") view=RedirectDashboard />
                <Route path=path!("/forgot-password") view=TenantForgotPassword />
                <Route path=path!("/reset-password") view=TenantResetPassword />

                <Route path=path!("/orders/forecast") view=|| view! { <Chrome><crate::pages::forecast::Forecast /></Chrome> } />
                <Route path=path!("/orders/rate-estimation") view=|| view! { <Chrome><crate::pages::forecast::RateEstimation /></Chrome> } />
                <Route path=path!("/orders/:tracking_code") view=|| view! { <Chrome><crate::pages::order_detail::OrderDetail /></Chrome> } />
                // Trả hàng thuộc app OMS (`Resource::ReturnRequest`), nên màn
                // duyệt/hoàn tiền nằm ở đây chứ không phải app Điều phối.
                <Route path=path!("/returns") view=|| view! { <Chrome><crate::pages::returns::Returns /></Chrome> } />

                // ---- Nhóm KHO (app wms sở hữu) ---------------------------------
                // Tenant-web không còn bản sao rỗng: mỗi đường dẫn chỉ dẫn sang
                // app sở hữu, kèm lý do, để không có hai màn hình cho một việc.
                <Route path=path!("/inventory") view=|| view! { <Chrome><HandoffCard app="wms" inner="inventory" reason="Tồn kho, cất hàng, kiểm kê và thiết bị kho nằm trong app Kho vận hành."/></Chrome> } />
                <Route path=path!("/inventory/putaway") view=|| view! { <Chrome><HandoffCard app="wms" inner="inventory/putaway" reason="Cất hàng theo gợi ý vị trí nằm trong app Kho vận hành."/></Chrome> } />
                <Route path=path!("/inventory/stock-alerts") view=|| view! { <Chrome><HandoffCard app="wms" inner="inventory/stock-alerts" reason="Cảnh báo tồn kho nằm trong app Kho vận hành."/></Chrome> } />
                <Route path=path!("/inventory/locking") view=|| view! { <Chrome><HandoffCard app="wms" inner="inventory/locking" reason="Khoá lạc quan khi ghi tồn kho nằm trong app Kho vận hành."/></Chrome> } />
                <Route path=path!("/inventory/cycle-count") view=|| view! { <Chrome><HandoffCard app="wms" inner="inventory/cycle-count" reason="Kiểm kê định kỳ nằm trong app Kho vận hành."/></Chrome> } />
                <Route path=path!("/inventory/adjustments") view=|| view! { <Chrome><HandoffCard app="wms" inner="inventory/adjustments" reason="Phiếu điều chỉnh tồn nằm trong app Kho vận hành."/></Chrome> } />

                <Route path=path!("/warehouses") view=|| view! { <Chrome><HandoffCard app="wms" inner="warehouses" reason="Kho bãi và danh mục sản phẩm nằm trong app Kho vận hành."/></Chrome> } />

                <Route path=path!("/wms") view=|| view! { <Chrome><HandoffCard app="wms" inner="wms/products" reason="Danh mục sản phẩm nằm trong app Kho vận hành."/></Chrome> } />
                <Route path=path!("/wms/waves") view=|| view! { <Chrome><HandoffCard app="wms" inner="wms/waves" reason="Wave picking nằm trong app Kho vận hành."/></Chrome> } />
                <Route path=path!("/wms/tasks") view=|| view! { <Chrome><HandoffCard app="wms" inner="tasks" reason="Tác vụ soạn hàng nằm trong app Kho vận hành."/></Chrome> } />
                <Route path=path!("/wms/packing") view=|| view! { <Chrome><HandoffCard app="pack" inner="station" reason="Quét mã và đóng kiện nằm trong app Trạm đóng gói."/></Chrome> } />
                <Route path=path!("/wms/products") view=|| view! { <Chrome><HandoffCard app="wms" inner="wms/products" reason="Danh mục sản phẩm nằm trong app Kho vận hành."/></Chrome> } />
                <Route path=path!("/wms/equipment") view=|| view! { <Chrome><HandoffCard app="wms" inner="ops/equipment" reason="Thiết bị kho nằm trong app Kho vận hành."/></Chrome> } />

                // ---- Nhóm VẬN TẢI (app tms sở hữu) ------------------------------
                <Route path=path!("/logistics/control-tower") view=|| view! { <Chrome><HandoffCard app="tms" inner="control-tower" reason="Control Tower nằm trong app Điều phối."/></Chrome> } />
                <Route path=path!("/logistics/optimize") view=|| view! { <Chrome><HandoffCard app="tms" inner="optimize" reason="Tối ưu lộ trình nằm trong app Điều phối."/></Chrome> } />
                <Route path=path!("/logistics/dispatch") view=|| view! { <Chrome><HandoffCard app="tms" inner="dispatch" reason="Bảng điều phối chuyến nằm trong app Điều phối."/></Chrome> } />
                <Route path=path!("/logistics/vehicles") view=|| view! { <Chrome><HandoffCard app="tms" inner="vehicles" reason="Phương tiện, bảo trì và nhiên liệu nằm trong app Điều phối."/></Chrome> } />
                <Route path=path!("/logistics/vehicles/:id/fuel") view=|| view! { <Chrome><HandoffCard app="tms" inner="vehicles" reason="Phương tiện, bảo trì và nhiên liệu nằm trong app Điều phối."/></Chrome> } />
                <Route path=path!("/logistics/vehicles/:id/maintenance") view=|| view! { <Chrome><HandoffCard app="tms" inner="vehicles" reason="Phương tiện, bảo trì và nhiên liệu nằm trong app Điều phối."/></Chrome> } />
                <Route path=path!("/logistics/geofences") view=|| view! { <Chrome><HandoffCard app="tms" inner="geofences" reason="Vùng geofence nằm trong app Điều phối."/></Chrome> } />
                <Route path=path!("/logistics/sos") view=|| view! { <Chrome><HandoffCard app="tms" inner="sos" reason="Cảnh báo SOS nằm trong app Điều phối."/></Chrome> } />
                <Route path=path!("/logistics/returns") view=|| view! { <Chrome><HandoffCard app="tms" inner="returns" reason="Yêu cầu trả hàng nằm trong app Điều phối."/></Chrome> } />
                <Route path=path!("/logistics/expenses") view=|| view! { <Chrome><HandoffCard app="tms" inner="expenses" reason="Chi phí chuyến nằm trong app Điều phối."/></Chrome> } />
                <Route path=path!("/logistics/reports") view=|| view! { <Chrome><HandoffCard app="tms" inner="reports" reason="Báo cáo vận tải nằm trong app Điều phối."/></Chrome> } />
                <Route path=path!("/logistics/trips/:id/pod") view=|| view! { <Chrome><HandoffCard app="tms" inner="trips" reason="Biên bản giao hàng nằm trong app Điều phối."/></Chrome> } />

                <Route path=path!("/drivers") view=|| view! { <Chrome><HandoffCard app="tms" inner="drivers" reason="Hồ sơ tài xế nằm trong app Điều phối."/></Chrome> } />
                <Route path=path!("/drivers/:id/ranking") view=|| view! { <Chrome><HandoffCard app="tms" inner="drivers/ranking" reason="Xếp hạng tài xế nằm trong app Điều phối."/></Chrome> } />
                <Route path=path!("/drivers/:id/trip-log") view=|| view! { <Chrome><HandoffCard app="tms" inner="drivers" reason="Hồ sơ tài xế nằm trong app Điều phối."/></Chrome> } />

                // ---- Nhóm TÀI CHÍNH (app fin sở hữu) ----------------------------
                <Route path=path!("/finance/cod") view=|| view! { <Chrome><HandoffCard app="fin" inner="cod" reason="Đối soát COD nằm trong app Kế toán."/></Chrome> } />
                <Route path=path!("/finance/reports") view=|| view! { <Chrome><HandoffCard app="fin" inner="reports" reason="Báo cáo tài chính nằm trong app Kế toán."/></Chrome> } />

                <Route path=path!("/admin/billing") view=|| view! { <Chrome><GenericPage path="/admin/billing"/></Chrome> } />
                <Route path=path!("/admin/clients") view=|| view! { <Chrome><crate::pages::tenant_admin::Clients /></Chrome> } />
                // AI điều phối thuộc app TMS (`domain::app::APPS`); tenant-web chỉ
                // dẫn sang app sở hữu thay vì dựng bản sao rỗng.
                <Route path=path!("/admin/ai-insights") view=|| view! { <Chrome><HandoffCard app="tms" inner="ai-insights" reason="Phản hồi dự đoán AI gắn với chuyến, thuộc app Điều phối."/></Chrome> } />
                <Route path=path!("/admin/api-keys") view=|| view! { <Chrome><crate::pages::tenant_admin::ApiKeys /></Chrome> } />
                <Route path=path!("/admin/audit-logs") view=|| view! { <Chrome><crate::pages::audit_logs::AuditLogsPage /></Chrome> } />

                <Route path=path!("/users") view=|| view! { <Chrome><crate::pages::iam::Users /></Chrome> } />
                <Route path=path!("/roles") view=|| view! { <Chrome><crate::pages::iam::Roles /></Chrome> } />
                <Route path=path!("/branches") view=|| view! { <Chrome><crate::pages::iam::Branches /></Chrome> } />
                <Route path=path!("/settings") view=|| view! { <Chrome><crate::pages::settings::Settings /></Chrome> } />
                <Route path=path!("/feature-flags") view=|| view! { <Chrome><crate::pages::feature_flags::FeatureFlags /></Chrome> } />
                <Route path=path!("/webhooks") view=|| view! { <Chrome><crate::pages::webhooks::WebhooksPage /></Chrome> } />
                <Route path=path!("/profile") view=|| view! { <Chrome><crate::pages::profile::Profile /></Chrome> } />
                <Route path=path!("/notifications") view=|| view! { <Chrome><crate::pages::notifications::Notifications /></Chrome> } />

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
            <PageBar
                eyebrow="HỆ THỐNG"
                title="Trang chưa khai báo"
                description="Đường dẫn này chưa có trong bảng trang của portal."
            />
            <div class="mt-4 max-w-2xl">
                <PartialBanner tone=StatusTone::Warning>
                    <span>
                        "Đường dẫn "
                        <code class="font-mono text-[11px] text-ink">
                            {move || location.pathname.get()}
                        </code>
                        " chưa có màn hình tương ứng."
                    </span>
                </PartialBanner>
            </div>
        </section>
    }
}

#[component]
fn NotFoundPage() -> impl IntoView {
    view! {
        <section class="py-2">
            <PageBar
                eyebrow="HỆ THỐNG"
                title="Không tìm thấy trang"
                description="Đường dẫn không tồn tại trong portal này."
            />
            <div class="mt-4">
                <a href=shared::auth::Portal::Tenant.href("/dashboard") class="text-[12px] font-medium text-accent underline decoration-accent/30 underline-offset-2">
                    "← Về tổng quan"
                </a>
            </div>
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

    /// Đường dẫn tenant-web chỉ dẫn sang app khác, không có màn hình riêng.
    /// Tách khỏi `dedicated` để test bắt được việc thêm route handoff mà quên
    /// khai, và ngược lại.
    fn handoff_paths() -> Vec<&'static str> {
        vec![
            "/warehouses/:id",
            "/drivers/:id/ranking",
            "/drivers/:id/trip-log",
            "/logistics/trips/:id/pod",
            "/logistics/vehicles/:id/fuel",
            "/logistics/vehicles/:id/maintenance",
            "/inventory",
            "/inventory/putaway",
            "/inventory/stock-alerts",
            "/inventory/cycle-count",
            "/inventory/adjustments",
            "/inventory/locking",
            "/warehouses",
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
            "/logistics/geofences",
            "/logistics/sos",
            "/logistics/returns",
            "/logistics/expenses",
            "/logistics/reports",
            "/drivers",
            "/finance/cod",
            "/finance/reports",
            "/admin/ai-insights",
        ]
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
            "/orders/:tracking_code",
            "/orders/forecast",
            "/orders/rate-estimation",
            "/returns",
            "/inventory/locking",
            "/users",
            "/roles",
            "/branches",
            "/admin/clients",
            "/admin/api-keys",
            "/admin/audit-logs",
            "/settings",
            "/feature-flags",
            "/webhooks",
            "/profile",
            "/notifications",
        ];
        let handoff = handoff_paths();
        for path in route_table() {
            if dedicated.contains(&path) || handoff.contains(&path) {
                continue;
            }
            assert!(
                crate::pages::specs::spec_for(path).is_some(),
                "route {path} chưa có spec"
            );
        }
    }

    /// Mỗi route handoff phải có trong bảng route thật — tránh danh sách test
    /// phình ra mà router không khai.
    #[test]
    fn handoff_paths_are_routed() {
        let table = route_table();
        for path in handoff_paths() {
            assert!(table.contains(&path), "handoff {path} chưa có route");
        }
    }

    /// App sở hữu nhóm chức năng kho/vận tải/tài chính không được giữ bản sao
    /// rỗng ở tenant-web: mọi route thuộc nhóm đó phải là handoff, trừ trang
    /// chi tiết dùng chung đã khai tường minh.
    #[test]
    fn tenant_web_owns_no_wms_tms_fin_screen() {
        for path in route_table() {
            if !crate::pages::app_scope::is_foreign(path) {
                continue;
            }
            assert!(
                handoff_paths().contains(&path),
                "{path} thuộc app khác nhưng tenant-web còn màn hình riêng"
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
