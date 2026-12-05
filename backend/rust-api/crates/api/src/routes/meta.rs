use axum::{routing::get, Json, Router};
use domain::Envelope;
use serde::Serialize;

use crate::state::AppState;

#[derive(Serialize)]
struct ModuleCount {
    module: &'static str,
    total: usize,
}

#[derive(Serialize)]
struct RouteInfo {
    service: &'static str,
    contract: &'static str,
    /// Route trả dữ liệu thật (hiện chỉ health và meta).
    implemented: Vec<&'static str>,
    /// Route AI trả dữ liệu tổng hợp tất định — KHÔNG gọi model, không đọc DB.
    synthetic: Vec<&'static str>,
    /// Route đã khai báo nhưng handler hiện trả 501 — đã trừ implemented/synthetic.
    pending: Vec<&'static str>,
    /// Số route theo module nghiệp vụ, dùng để theo dõi tiến độ B1..B15.
    by_module: Vec<ModuleCount>,
    /// Ghi chú để client không hiểu nhầm độ hoàn thiện của service.
    notes: Vec<&'static str>,
}

const IMPLEMENTED: &[&str] = &[
    "GET /api/v1/health",
    "GET /api/v1/meta/routes",
    // B1 — auth (Google còn pending, xem B1b).
    "POST /api/v1/auth/login",
    "POST /api/v1/tenant/auth/login",
    "POST /api/v1/tenant/auth/refresh",
    "POST /api/v1/tenant/auth/forgot-password",
    "POST /api/v1/tenant/auth/reset-password",
    "POST /api/v1/tenant/auth/change-password",
    "GET /api/v1/tenant/auth/profile",
    "PATCH /api/v1/tenant/auth/profile",
    "GET /api/v1/tenant/auth/tenants",
    "POST /api/v1/mobile/auth/login",
    "POST /api/v1/mobile/auth/refresh",
    "POST /api/v1/mobile/auth/forgot-password",
    "POST /api/v1/mobile/auth/reset-password",
    "POST /api/v1/api-keys/verify",
    // B2 — client + admin auth (Google còn pending, xem B1b/B2b).
    "POST /api/v1/client/auth/login",
    "POST /api/v1/client/auth/refresh",
    "POST /api/v1/client/auth/forgot-password",
    "POST /api/v1/client/auth/reset-password",
    "POST /api/v1/client/auth/change-password",
    "GET /api/v1/client/auth/profile",
    "PATCH /api/v1/client/auth/profile",
    "POST /api/v1/admin/auth/login",
    "POST /api/v1/admin/auth/refresh",
    "POST /api/v1/admin/auth/forgot-password",
    "POST /api/v1/admin/auth/reset-password",
    "POST /api/v1/admin/auth/change-password",
    "GET /api/v1/admin/auth/profile",
    "PATCH /api/v1/admin/auth/profile",
];

/// Không còn route AI synthetic: 8 path cũ không có trong hợp đồng Nest.
/// B14b sẽ port đúng `/ai/models`, `/logistics/ai/*`, `/logistics/routing/*`.
const SYNTHETIC: &[&str] = &[];

const NOTES: &[&str] = &[
    "Health, meta và 28 route auth đã port; 258 route còn lại trả 501 not_implemented.",
    "Bảng contract.rs sinh từ controller Nest, đã đổi :id → {id} cho axum 0.8.",
];

/// Toàn bộ route của Nest (nguồn: `scripts/rust/gen-route-meta.mjs`), gồm cả
/// route đã port. Tên `PENDING` do script sinh giữ nguyên; danh sách thật sự
/// còn thiếu được tính ở `routes()`.
// BEGIN GENERATED — chạy scripts/rust/gen-route-meta.mjs, đừng sửa tay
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
// END GENERATED

pub fn router() -> Router<AppState> {
    Router::new().route("/meta/routes", get(routes))
}

async fn routes() -> Json<Envelope<RouteInfo>> {
    Json(Envelope::new(route_info()))
}

fn route_info() -> RouteInfo {
    let done: std::collections::HashSet<&'static str> =
        IMPLEMENTED.iter().chain(SYNTHETIC).copied().collect();
    let mut modules: std::collections::BTreeMap<&'static str, usize> =
        std::collections::BTreeMap::new();
    for route in super::contract::ROUTES {
        *modules.entry(route.module).or_default() += 1;
    }
    let by_module = modules
        .into_iter()
        .map(|(module, total)| ModuleCount { module, total })
        .collect();
    let pending = PENDING
        .iter()
        .copied()
        .filter(|route| !done.contains(route))
        .collect();

    RouteInfo {
        service: "smartlogi-rust-api",
        contract: "/api/v1 (shared with backend/core-api)",
        implemented: IMPLEMENTED.to_vec(),
        synthetic: SYNTHETIC.to_vec(),
        pending,
        by_module,
        notes: NOTES.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_excludes_implemented_and_synthetic() {
        let info = route_info();
        assert!(!info.pending.contains(&"GET /api/v1/health"));
        assert!(!info.pending.contains(&"GET /api/v1/meta/routes"));
        // Ranking không còn synthetic → vẫn nằm trong pending.
        assert!(info
            .pending
            .contains(&"GET /api/v1/logistics/drivers/ranking"));
        // 287 route Nest; 29 route đã port (health + 28 auth) ⇒ còn 258.
        assert_eq!(info.pending.len(), PENDING.len() - 29);
        assert_eq!(info.pending.len(), 258);
    }

    #[test]
    fn by_module_covers_every_contract_route() {
        let info = route_info();
        let total: usize = info.by_module.iter().map(|module| module.total).sum();
        assert_eq!(total, 287);
    }

    #[test]
    fn inventory_has_no_duplicate_route() {
        let unique: std::collections::HashSet<_> = PENDING.iter().collect();
        assert_eq!(unique.len(), PENDING.len());
        assert_eq!(PENDING.len(), 287);
    }
}
