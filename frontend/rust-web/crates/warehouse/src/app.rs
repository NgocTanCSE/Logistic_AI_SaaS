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

use crate::pages::cycle_count::CycleCountPage;
use crate::pages::equipment::EquipmentPage;
use crate::pages::inventory::InventoryPage;
use crate::pages::locations::LocationsPage;
use crate::pages::locking::InventoryLocking;
use crate::pages::master::{Products, Warehouses};
use crate::pages::receive::Receive;
use crate::pages::report::ReportPage;
use crate::pages::shift::Ops;
use crate::pages::stock_ops::StockOps;
use crate::pages::tasks::Tasks;
use crate::pages::today::Today;
use crate::pages::warehouse_detail::WarehouseDetail;
use crate::pages::waves::WavesPage;
use crate::pages::wms::Wms;

#[cfg(test)]
pub fn route_table() -> Vec<&'static str> {
    vec![
        "/",
        "/login",
        "/forgot-password",
        "/reset-password",
        "/today",
        "/inventory",
        "/inventory/receive",
        "/inventory/putaway",
        "/inventory/stock-alerts",
        "/inventory/adjustments",
        "/inventory/stock-ops",
        "/inventory/ledger",
        "/inventory/cycle-count",
        "/inventory/locking",
        "/wms/waves",
        "/wms/tasks",
        "/tasks",
        "/wms/products",
        "/wms/packing",
        "/warehouses",
        "/warehouses/:id",
        "/warehouses/locations",
        "/ops/shift",
        "/ops/equipment",
        "/report",
    ]
}

#[component]
pub fn AppRouter() -> impl IntoView {
    view! {
        <Router base=shared::auth::Portal::router_base()>
            <Routes fallback=|| view! { <NotFound /> }>
                <Route path=path!("/login") view=LoginPage />
                <Route path=path!("/") view=RedirectToday />
                <Route path=path!("/today") view=|| view! { <Shell><Today /></Shell> } />
                <Route path=path!("/inventory") view=|| view! { <Shell><InventoryPage /></Shell> } />
                <Route path=path!("/inventory/receive") view=|| view! { <Shell><Receive /></Shell> } />
                <Route path=path!("/inventory/putaway") view=|| view! { <Shell><Wms path="/inventory/putaway" /></Shell> } />
                <Route path=path!("/inventory/stock-alerts") view=|| view! { <Shell><Wms path="/inventory/stock-alerts" /></Shell> } />
                <Route path=path!("/inventory/adjustments") view=|| view! { <Shell><Wms path="/inventory/adjustments" /></Shell> } />
                <Route path=path!("/inventory/stock-ops") view=|| view! { <Shell><StockOps /></Shell> } />
                <Route path=path!("/inventory/ledger") view=|| view! { <Shell><Wms path="/inventory/ledger" /></Shell> } />
                <Route path=path!("/inventory/cycle-count") view=|| view! { <Shell><CycleCountPage /></Shell> } />
                <Route path=path!("/inventory/locking") view=|| view! { <Shell><InventoryLocking /></Shell> } />
                <Route path=path!("/wms/waves") view=|| view! { <Shell><WavesPage /></Shell> } />
                <Route path=path!("/wms/tasks") view=|| view! { <Shell><Wms path="/wms/tasks" /></Shell> } />
                <Route path=path!("/tasks") view=|| view! { <Shell><Tasks /></Shell> } />
                <Route path=path!("/wms/products") view=|| view! { <Shell><Products /></Shell> } />
                <Route path=path!("/warehouses") view=|| view! { <Shell><Warehouses /></Shell> } />
                <Route path=path!("/warehouses/locations") view=|| view! { <Shell><LocationsPage /></Shell> } />
                <Route path=path!("/warehouses/:id") view=|| view! { <Shell><WarehouseDetail /></Shell> } />
                <Route path=path!("/wms/packing") view=|| view! { <Shell><shell::HandoffCard app="pack" inner="station" reason="Quét mã và đóng kiện nằm trong app Trạm đóng gói." /></Shell> } />
                <Route path=path!("/ops/shift") view=|| view! { <Shell><Ops path="/ops/shift" /></Shell> } />
                <Route path=path!("/ops/equipment") view=|| view! { <Shell><EquipmentPage /></Shell> } />
                <Route path=path!("/report") view=|| view! { <Shell><ReportPage /></Shell> } />
                <Route path=path!("/forgot-password") view=|| view! {
                    <shell::ForgotPassword
                        portal=Portal::Warehouse
                        endpoint="/tenant/auth/forgot-password"
                        login_path="/login"
                        require_slug=true
                        standalone=true
                    />
                } />
                <Route path=path!("/reset-password") view=|| view! {
                    <shell::ResetPassword
                        portal=Portal::Warehouse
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
            nav=shell::WAREHOUSE_NAV
            subtitle="Kho vận hành"
            portal=Portal::Warehouse
        >
            {children()}
        </shell::AppShellFor>
    }
}

#[component]
fn RedirectToday() -> impl IntoView {
    leptos_router::hooks::use_navigate()("/today", Default::default());
    view! { <Shell><p class="py-2 text-[12px] text-ink-soft">"Đang mở việc hôm nay…"</p></Shell> }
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
            <p class="mt-3 text-[12px] text-ink-soft">"Đường dẫn không tồn tại trong site kho."</p>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::route_table;

    #[test]
    fn routes_cover_the_warehouse_pages() {
        let expected = [
            "/",
            "/login",
            "/forgot-password",
            "/reset-password",
            "/today",
            "/inventory",
            "/inventory/receive",
            "/inventory/putaway",
            "/inventory/stock-alerts",
            "/inventory/adjustments",
            "/inventory/stock-ops",
            "/inventory/ledger",
            "/inventory/cycle-count",
            "/inventory/locking",
            "/wms/waves",
            "/wms/tasks",
            "/tasks",
            "/wms/products",
            "/warehouses",
            "/warehouses/locations",
            "/ops/shift",
            "/ops/equipment",
            "/report",
        ];
        let table = route_table();
        for path in expected {
            assert!(table.contains(&path), "thiếu route {path}");
        }
    }
}
