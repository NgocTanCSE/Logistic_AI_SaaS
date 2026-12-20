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

use axum::{routing::get, Json, Router};
use domain::Envelope;
use serde::Serialize;

use crate::state::AppState;

pub const PATHS: &[&str] = &["GET /api/v1/meta/routes"];

#[derive(Serialize)]
struct ModuleCount {
    module: &'static str,
    total: usize,
}

#[derive(Serialize)]
struct RouteInfo {
    service: &'static str,
    contract: &'static str,

    implemented: Vec<String>,

    pending: Vec<String>,

    extensions: Vec<&'static str>,

    by_module: Vec<ModuleCount>,

    notes: Vec<&'static str>,
}

const NOTES: &[&str] = &[
    "Toàn bộ 287 route của hợp đồng cũ đã có handler trong binary này.",
    "`pending` rỗng; route lạ trả 404, route đã khai mà chưa port sẽ trả 501.",
    "Realtime: `GET /api/v1/events` (SSE) thay socket.io; cron nền chạy trong tiến trình.",
    "App registry: `domain::app::APPS`; token mang `apps[]` (id, label, path) thay cho suy diễn từ role.",
    "Route ghi gọi `AuthUser::require_app(<app>)`: quyền nói được làm gì, app nói làm ở sản phẩm nào.",
];

const PENDING: &[&str] = &[
    "DELETE /api/v1/admin/billing/plans/:id",
    "DELETE /api/v1/admin/tenants/:id",
    "DELETE /api/v1/api-keys/:id",
    "DELETE /api/v1/branches/:id",
    "DELETE /api/v1/client/webhooks/:id",
    "DELETE /api/v1/geofences/:id",
    "DELETE /api/v1/products/:id",
    "DELETE /api/v1/tenant/branches/:id",
    "DELETE /api/v1/tenant/feature-flags/:id",
    "DELETE /api/v1/tenant/roles/:id",
    "DELETE /api/v1/tenant/users/:id",
    "DELETE /api/v1/vehicles/:id",
    "DELETE /api/v1/webhooks/:id",
    "GET /api/v1/admin/audit-logs",
    "GET /api/v1/admin/audit-logs/actions",
    "GET /api/v1/admin/auth/profile",
    "GET /api/v1/admin/billing",
    "GET /api/v1/admin/billing/invoices",
    "GET /api/v1/admin/billing/plans",
    "GET /api/v1/admin/dashboard/logistics",
    "GET /api/v1/admin/dashboard/stats",
    "GET /api/v1/admin/tenants",
    "GET /api/v1/admin/tenants/:id",
    "GET /api/v1/ai/models",
    "GET /api/v1/ai/models/:id",
    "GET /api/v1/api-keys",
    "GET /api/v1/bins",
    "GET /api/v1/bins/:id",
    "GET /api/v1/branches",
    "GET /api/v1/branches/:id",
    "GET /api/v1/client/auth/profile",
    "GET /api/v1/client/inventory",
    "GET /api/v1/client/invoices",
    "GET /api/v1/client/orders",
    "GET /api/v1/client/orders/:id",
    "GET /api/v1/client/returns",
    "GET /api/v1/client/returns/:id",
    "GET /api/v1/client/webhooks",
    "GET /api/v1/clients",
    "GET /api/v1/driver-app/profile",
    "GET /api/v1/drivers",
    "GET /api/v1/drivers/:id",
    "GET /api/v1/finance/cod",
    "GET /api/v1/finance/cod/:id",
    "GET /api/v1/geofences",
    "GET /api/v1/gps/active-fleet",
    "GET /api/v1/health",
    "GET /api/v1/health/ready",
    "GET /api/v1/inventory",
    "GET /api/v1/inventory/:id",
    "GET /api/v1/inventory/adjustments",
    "GET /api/v1/inventory/cycle-counts",
    "GET /api/v1/inventory/ledger",
    "GET /api/v1/inventory/ops/equipment/logs",
    "GET /api/v1/inventory/ops/pack-log",
    "GET /api/v1/inventory/summary",
    "GET /api/v1/locations/bins",
    "GET /api/v1/locations/racks",
    "GET /api/v1/locations/zones",
    "GET /api/v1/logistics/ai/feedbacks",
    "GET /api/v1/logistics/ai/models",
    "GET /api/v1/logistics/dispatch/unassigned-orders",
    "GET /api/v1/logistics/drivers/:id/trip-log",
    "GET /api/v1/logistics/drivers/ranking",
    "GET /api/v1/logistics/finance/expenses",
    "GET /api/v1/logistics/finance/remittances",
    "GET /api/v1/logistics/finance/sos",
    "GET /api/v1/logistics/reports/fleet",
    "GET /api/v1/logistics/reports/trips",
    "GET /api/v1/logistics/returns",
    "GET /api/v1/logistics/returns/:id",
    "GET /api/v1/logistics/routing/jobs/:jobId",
    "GET /api/v1/logistics/shipments",
    "GET /api/v1/logistics/sos",
    "GET /api/v1/logistics/sos/:id",
    "GET /api/v1/logistics/trips",
    "GET /api/v1/metrics",
    "GET /api/v1/mobile/sync",
    "GET /api/v1/mobile/trips",
    "GET /api/v1/mobile/trips/:id/stops",
    "GET /api/v1/mobile/wallet",
    "GET /api/v1/notifications",
    "GET /api/v1/notifications/unread-count",
    "GET /api/v1/orders",
    "GET /api/v1/orders/:code/live",
    "GET /api/v1/orders/:code/sla",
    "GET /api/v1/orders/:id",
    "GET /api/v1/orders/:id/tracking",
    "GET /api/v1/orders/:orderId/return-requests",
    "GET /api/v1/orders/track/:code",
    "GET /api/v1/products",
    "GET /api/v1/products/:id",
    "GET /api/v1/public/:trackingCode",
    "GET /api/v1/public/track/:trackingCode",
    "GET /api/v1/public/verify/:trackingCode",
    "GET /api/v1/return-reasons",
    "GET /api/v1/return-requests/:id",
    "GET /api/v1/tasks",
    "GET /api/v1/tasks/:id",
    "GET /api/v1/tenant/audit-logs",
    "GET /api/v1/tenant/audit-logs/actions",
    "GET /api/v1/tenant/auth/profile",
    "GET /api/v1/tenant/auth/tenants",
    "GET /api/v1/tenant/billing/invoices",
    "GET /api/v1/tenant/billing/plan",
    "GET /api/v1/tenant/branches",
    "GET /api/v1/tenant/branches/:id",
    "GET /api/v1/tenant/dashboard/stats",
    "GET /api/v1/tenant/feature-flags",
    "GET /api/v1/tenant/feature-flags/check/:key",
    "GET /api/v1/tenant/reports/costs",
    "GET /api/v1/tenant/reports/fleet",
    "GET /api/v1/tenant/reports/on-time",
    "GET /api/v1/tenant/reports/summary",
    "GET /api/v1/tenant/roles",
    "GET /api/v1/tenant/roles/:id",
    "GET /api/v1/tenant/settings",
    "GET /api/v1/tenant/users",
    "GET /api/v1/tenant/users/:id",
    "GET /api/v1/trips",
    "GET /api/v1/trips/:id",
    "GET /api/v1/vehicles",
    "GET /api/v1/vehicles/:id",
    "GET /api/v1/vehicles/fleet",
    "GET /api/v1/warehouses",
    "GET /api/v1/warehouses/:id",
    "GET /api/v1/waves",
    "GET /api/v1/waves/:id",
    "GET /api/v1/webhooks",
    "PATCH /api/v1/admin/auth/profile",
    "PATCH /api/v1/admin/tenants/:id",
    "PATCH /api/v1/ai/models/:id",
    "PATCH /api/v1/bins/:id",
    "PATCH /api/v1/branches/:id",
    "PATCH /api/v1/client/auth/profile",
    "PATCH /api/v1/client/orders/:id",
    "PATCH /api/v1/drivers/:id",
    "PATCH /api/v1/finance/cod/:id/approve",
    "PATCH /api/v1/finance/cod/:id/reconcile",
    "PATCH /api/v1/finance/cod/:id/reject",
    "PATCH /api/v1/finance/cod/:id/submit",
    "PATCH /api/v1/geofences/:id",
    "PATCH /api/v1/inventory/cycle-counts/:id/status",
    "PATCH /api/v1/inventory/ops/equipment/:id/return",
    "PATCH /api/v1/inventory/ops/shift/:id/end",
    "PATCH /api/v1/logistics/ai/feedback/:id/used",
    "PATCH /api/v1/logistics/ai/models/:id",
    "PATCH /api/v1/logistics/finance/expenses/:id/decision",
    "PATCH /api/v1/logistics/finance/remittances/:id/status",
    "PATCH /api/v1/logistics/finance/sos/:id/resolve",
    "PATCH /api/v1/logistics/trips/:id/status",
    "PATCH /api/v1/orders/:id",
    "PATCH /api/v1/orders/:id/reschedule",
    "PATCH /api/v1/products/:id",
    "PATCH /api/v1/products/:id/soft-delete",
    "PATCH /api/v1/return-requests/:id/approve",
    "PATCH /api/v1/return-requests/:id/reject",
    "PATCH /api/v1/tenant/auth/profile",
    "PATCH /api/v1/tenant/branches/:id",
    "PATCH /api/v1/tenant/feature-flags/:id",
    "PATCH /api/v1/tenant/roles/:id",
    "PATCH /api/v1/tenant/settings",
    "PATCH /api/v1/tenant/users/:id",
    "PATCH /api/v1/tenant/users/:id/roles",
    "PATCH /api/v1/trips/:id",
    "PATCH /api/v1/vehicles/:id",
    "PATCH /api/v1/warehouses/:id",
    "PATCH /api/v1/warehouses/:id/soft-delete",
    "PATCH /api/v1/webhooks/:id",
    "POST /api/v1/admin/auth/change-password",
    "POST /api/v1/admin/auth/forgot-password",
    "POST /api/v1/admin/auth/google",
    "POST /api/v1/admin/auth/login",
    "POST /api/v1/admin/auth/refresh",
    "POST /api/v1/admin/auth/reset-password",
    "POST /api/v1/admin/billing/invoices",
    "POST /api/v1/admin/billing/payments",
    "POST /api/v1/admin/billing/plans",
    "POST /api/v1/admin/tenants",
    "POST /api/v1/ai/models",
    "POST /api/v1/api-keys",
    "POST /api/v1/api-keys/verify",
    "POST /api/v1/auth/login",
    "POST /api/v1/auth/refresh-token",
    "POST /api/v1/bins",
    "POST /api/v1/branches",
    "POST /api/v1/client/auth/change-password",
    "POST /api/v1/client/auth/forgot-password",
    "POST /api/v1/client/auth/google",
    "POST /api/v1/client/auth/login",
    "POST /api/v1/client/auth/refresh",
    "POST /api/v1/client/auth/reset-password",
    "POST /api/v1/client/invoices/:id/pay",
    "POST /api/v1/client/orders",
    "POST /api/v1/client/orders/bulk-upload",
    "POST /api/v1/client/returns",
    "POST /api/v1/client/webhooks",
    "POST /api/v1/clients",
    "POST /api/v1/clients/:id/users",
    "POST /api/v1/driver-app/deliveries/:id/check-in",
    "POST /api/v1/driver-app/deliveries/:id/complete",
    "POST /api/v1/driver-app/expenses",
    "POST /api/v1/driver-app/remittance",
    "POST /api/v1/driver-app/sos",
    "POST /api/v1/drivers",
    "POST /api/v1/geofences",
    "POST /api/v1/gps/batch",
    "POST /api/v1/inventory/adjust",
    "POST /api/v1/inventory/cycle-counts",
    "POST /api/v1/inventory/ops/equipment/checkout",
    "POST /api/v1/inventory/ops/pack-log",
    "POST /api/v1/inventory/ops/shift/start",
    "POST /api/v1/inventory/putaway-suggestion",
    "POST /api/v1/inventory/receive",
    "POST /api/v1/inventory/transfer",
    "POST /api/v1/locations/bins",
    "POST /api/v1/locations/racks",
    "POST /api/v1/locations/zones",
    "POST /api/v1/logistics/ai/feedback",
    "POST /api/v1/logistics/ai/models",
    "POST /api/v1/logistics/finance/ai/feedback",
    "POST /api/v1/logistics/finance/reconcile",
    "POST /api/v1/logistics/returns/:id/complete-return",
    "POST /api/v1/logistics/returns/:id/confirm-pickup",
    "POST /api/v1/logistics/returns/:id/create-pickup-trip",
    "POST /api/v1/logistics/routing/jobs/:jobId/apply",
    "POST /api/v1/logistics/routing/optimize-async",
    "POST /api/v1/logistics/sos",
    "POST /api/v1/logistics/sos/:id/acknowledge",
    "POST /api/v1/logistics/sos/:id/resolve",
    "POST /api/v1/logistics/trips/:id/complete",
    "POST /api/v1/logistics/trips/:id/dispatch",
    "POST /api/v1/logistics/trips/:id/start",
    "POST /api/v1/mobile/auth/forgot-password",
    "POST /api/v1/mobile/auth/google",
    "POST /api/v1/mobile/auth/login",
    "POST /api/v1/mobile/auth/refresh",
    "POST /api/v1/mobile/auth/reset-password",
    "POST /api/v1/mobile/gps-batch",
    "POST /api/v1/mobile/scan-logs",
    "POST /api/v1/mobile/uploads/pod/:deliveryId",
    "POST /api/v1/notifications/send",
    "POST /api/v1/orders",
    "POST /api/v1/orders/:id/cancel",
    "POST /api/v1/orders/:id/partial",
    "POST /api/v1/orders/:id/status",
    "POST /api/v1/orders/:orderId/return-requests",
    "POST /api/v1/orders/assign-trip",
    "POST /api/v1/orders/bulk/upload",
    "POST /api/v1/products",
    "POST /api/v1/products/import",
    "POST /api/v1/return-requests/:id/inspect",
    "POST /api/v1/return-requests/:id/pickup",
    "POST /api/v1/return-requests/:id/refund",
    "POST /api/v1/tasks",
    "POST /api/v1/tasks/:id/assign",
    "POST /api/v1/tasks/:id/complete",
    "POST /api/v1/tenant/auth/change-password",
    "POST /api/v1/tenant/auth/forgot-password",
    "POST /api/v1/tenant/auth/google",
    "POST /api/v1/tenant/auth/login",
    "POST /api/v1/tenant/auth/refresh",
    "POST /api/v1/tenant/auth/reset-password",
    "POST /api/v1/tenant/billing/payment-intent",
    "POST /api/v1/tenant/billing/payments",
    "POST /api/v1/tenant/branches",
    "POST /api/v1/tenant/feature-flags",
    "POST /api/v1/tenant/feature-flags/bulk",
    "POST /api/v1/tenant/roles",
    "POST /api/v1/tenant/users",
    "POST /api/v1/tracking/events",
    "POST /api/v1/trips",
    "POST /api/v1/trips/:id/assign",
    "POST /api/v1/trips/:id/cancel",
    "POST /api/v1/trips/:id/complete",
    "POST /api/v1/trips/:id/start",
    "POST /api/v1/trips/:id/stops",
    "POST /api/v1/vehicles",
    "POST /api/v1/vehicles/fuel",
    "POST /api/v1/vehicles/maintenance",
    "POST /api/v1/warehouses",
    "POST /api/v1/waves/generate",
    "POST /api/v1/webhooks",
    "POST /api/v1/webhooks/stripe",
    "PUT /api/v1/admin/billing/plans/:id",
    "PUT /api/v1/notifications/read",
    "PUT /api/v1/notifications/read-all",
];

pub fn router() -> Router<AppState> {
    Router::new().route("/meta/routes", get(routes))
}

async fn routes() -> Json<Envelope<RouteInfo>> {
    Json(Envelope::new(route_info()))
}

fn axum_style(route: &str) -> String {
    route
        .split('/')
        .map(|segment| match segment.strip_prefix(':') {
            Some(name) => format!("{{{name}}}"),
            None => segment.to_string(),
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn route_info() -> RouteInfo {
    let mut implemented = super::real_paths();
    implemented.sort_unstable();

    let done: std::collections::HashSet<&str> = implemented.iter().copied().collect();
    let pending = PENDING
        .iter()
        .map(|route| axum_style(route))
        .filter(|route| !done.contains(route.as_str()))
        .collect();

    let mut modules: std::collections::BTreeMap<&'static str, usize> =
        std::collections::BTreeMap::new();
    for route in super::contract::ROUTES {
        *modules.entry(route.module).or_default() += 1;
    }

    RouteInfo {
        service: "smartlogi-rust-api",
        contract: "/api/v1",
        implemented: implemented.into_iter().map(str::to_string).collect(),
        pending,
        extensions: super::EXTENSIONS.to_vec(),
        by_module: modules
            .into_iter()
            .map(|(module, total)| ModuleCount { module, total })
            .collect(),
        notes: NOTES.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routes::{contract, EXTENSIONS};

    #[test]
    fn pending_excludes_every_port_route() {
        let info = route_info();
        for route in &info.implemented {
            assert!(
                !info.pending.contains(route),
                "route đã port vẫn nằm trong pending: {route}"
            );
        }
    }

    #[test]
    fn pending_count_is_reported() {
        let info = route_info();
        println!(
            "ported={} pending={}",
            info.implemented.len(),
            info.pending.len()
        );

        assert_eq!(
            info.implemented.len() + info.pending.len(),
            contract::ROUTES.len() + EXTENSIONS.len() + 1
        );
    }

    #[test]
    fn pending_and_implemented_cover_the_contract() {
        let info = route_info();

        assert_eq!(
            info.pending.len() + info.implemented.len(),
            contract::ROUTES.len() + EXTENSIONS.len() + 1
        );
    }

    #[test]
    fn by_module_covers_every_contract_route() {
        let total: usize = route_info()
            .by_module
            .iter()
            .map(|module| module.total)
            .sum();
        assert_eq!(total, contract::ROUTES.len());
    }

    #[test]
    fn inventory_has_no_duplicate_route() {
        let unique: std::collections::HashSet<_> = PENDING.iter().collect();
        assert_eq!(unique.len(), PENDING.len());
        assert_eq!(PENDING.len(), 287);
    }

    #[test]
    fn legacy_params_are_translated() {
        assert_eq!(
            axum_style("GET /api/v1/orders/:id"),
            "GET /api/v1/orders/{id}"
        );
        assert_eq!(axum_style("GET /api/v1/health"), "GET /api/v1/health");
    }
}
