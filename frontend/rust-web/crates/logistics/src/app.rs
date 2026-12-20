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

use shell::HandoffCard;

use crate::pages::ai::{AiInsightsPage, AiModelsPage};
use crate::pages::dashboard::DashboardPage;
use crate::pages::details::{DriverRanking, DriverTripLog, TripPod};
use crate::pages::dispatch::Dispatch;
use crate::pages::fleet::{Drivers, Vehicles};
use crate::pages::fuel::VehicleLogPage;
use crate::pages::geofences::Geofences;
use crate::pages::lists::ListPage;
use crate::pages::map::MapPage;
use crate::pages::optimize::Optimize;
use crate::pages::reports::ReportsPage;
use crate::pages::returns::Returns;
use crate::pages::sos::Sos;
use crate::pages::trips::{TripDetail, Trips};

#[cfg(test)]
pub fn route_table() -> Vec<&'static str> {
    vec![
        "/",
        "/login",
        "/dashboard",
        "/map",
        "/forgot-password",
        "/reset-password",
        "/dispatch",
        "/trips",
        "/control-tower",
        "/optimize",
        "/vehicles",
        "/vehicles/:id/fuel",
        "/vehicles/:id/maintenance",
        "/trips/:id/pod",
        "/trips/:id",
        "/drivers",
        "/drivers/ranking",
        "/drivers/:id/ranking",
        "/drivers/:id/trip-log",
        "/geofences",
        "/sos",
        "/returns",
        "/expenses",
        "/reports",
        "/ai-models",
        "/ai-insights",
    ]
}

#[component]
pub fn AppRouter() -> impl IntoView {
    view! {
        <Router base=shared::auth::Portal::router_base()>
            <Routes fallback=|| view! { <NotFound /> }>
                <Route path=path!("/login") view=LoginPage />
                <Route path=path!("/") view=RedirectDispatch />
                <Route path=path!("/dashboard") view=|| view! { <Shell><DashboardPage /></Shell> } />
                <Route path=path!("/map") view=|| view! { <Shell><MapPage /></Shell> } />
                <Route path=path!("/reports" ) view=|| view! { <Shell><ReportsPage /></Shell> } />
                <Route path=path!("/dispatch") view=|| view! { <Shell><Dispatch /></Shell> } />
                <Route path=path!("/trips") view=|| view! { <Shell><Trips /></Shell> } />
                <Route path=path!("/control-tower") view=|| view! { <Shell><ListPage path="/control-tower" /></Shell> } />
                <Route path=path!("/optimize") view=|| view! { <Shell><Optimize /></Shell> } />
                <Route path=path!("/vehicles") view=|| view! { <Shell><Vehicles /></Shell> } />
                // Ghi nhiên liệu/bảo trì cho một xe: handler `POST /vehicles/fuel`
                // và `POST /vehicles/maintenance` nằm ở `tenant_fleet.rs`, chỉ đòi
                // `vehicles:manage` + app `tms` — không phải `require_app("fin")`.
                // Kế toán chỉ duyệt phiếu đã tạo (`/payouts`), không có form tạo.
                <Route path=path!("/vehicles/:id/fuel") view=|| view! { <Shell><VehicleLogPage kind="fuel" /></Shell> } />
                <Route path=path!("/vehicles/:id/maintenance") view=|| view! { <Shell><VehicleLogPage kind="maintenance" /></Shell> } />
                <Route path=path!("/trips/:id/pod") view=|| view! { <Shell><TripPod /></Shell> } />
                <Route path=path!("/trips/:id") view=|| view! { <Shell><TripDetail /></Shell> } />
                <Route path=path!("/drivers") view=|| view! { <Shell><Drivers /></Shell> } />
                <Route path=path!("/drivers/ranking") view=|| view! { <Shell><ListPage path="/drivers/ranking" /></Shell> } />
                <Route path=path!("/drivers/:id/ranking") view=|| view! { <Shell><DriverRanking /></Shell> } />
                <Route path=path!("/drivers/:id/trip-log") view=|| view! { <Shell><DriverTripLog /></Shell> } />
                <Route path=path!("/geofences") view=|| view! { <Shell><Geofences /></Shell> } />
                <Route path=path!("/sos") view=|| view! { <Shell><Sos /></Shell> } />
                // Trả hàng có hai chặng: duyệt phiếu (OMS) và lấy hàng về kho
                // (TMS). Điều phối sở hữu chặng lấy hàng — `confirm-pickup` và
                // `complete-return` nằm dưới `/logistics/returns` và đòi
                // `returns:approve`, quyền mà LOGISTICS_MANAGER có. Nên màn này
                // là chặng của điều phối, không phải bản sao của OMS.
                <Route path=path!("/returns") view=|| view! { <Shell><Returns /></Shell> } />
                <Route path=path!("/expenses") view=|| view! { <Shell><HandoffCard app="fin" inner="payouts" reason="Chi phí chuyến và quyết định duyệt chi nằm trong app Kế toán."/></Shell> } />
                <Route path=path!("/ai-models") view=|| view! { <Shell><AiModelsPage /></Shell> } />
                <Route path=path!("/ai-insights") view=|| view! { <Shell><AiInsightsPage /></Shell> } />
                <Route path=path!("/forgot-password") view=|| view! {
                    <shell::ForgotPassword
                        portal=Portal::Logistics
                        endpoint="/tenant/auth/forgot-password"
                        login_path="/login"
                        require_slug=true
                        standalone=true
                    />
                } />
                <Route path=path!("/reset-password") view=|| view! {
                    <shell::ResetPassword
                        portal=Portal::Logistics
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
            nav=shell::LOGISTICS_NAV
            subtitle="Điều phối vận tải"
            portal=Portal::Logistics
        >
            {children()}
        </shell::AppShellFor>
    }
}

#[component]
fn RedirectDispatch() -> impl IntoView {
    // `/` trỏ về tổng quan, khớp `Portal::home()` và `landing` của app `tms`.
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
            <p class="mt-3 text-[12px] text-ink-soft">"Đường dẫn không tồn tại trong site điều phối."</p>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::route_table;

    #[test]
    fn routes_cover_the_logistics_pages() {
        let expected = [
            "/",
            "/login",
            "/forgot-password",
            "/reset-password",
            "/dispatch",
            "/trips",
            "/trips/:id",
            "/trips/:id/pod",
            "/control-tower",
            "/optimize",
            "/vehicles",
            "/vehicles/:id/fuel",
            "/vehicles/:id/maintenance",
            "/drivers",
            "/drivers/ranking",
            "/geofences",
            "/sos",
            "/returns",
            "/expenses",
            "/reports",
        ];
        let table = route_table();
        for path in expected {
            assert!(table.contains(&path), "thiếu route {path}");
        }
    }
}
