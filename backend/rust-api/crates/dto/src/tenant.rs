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

//! DTOs cho module tenant (T1.1a / T2.2). Shape lấy từ controller Nest
//! (`tenant-*.controller.ts`). Trường nào schema thật khác brief thì ghi chú
//! ngay ở đây thay vì để sai.

use serde::{Deserialize, Serialize};

/// Dòng danh sách người dùng tenant. Nest `GET /tenant/users` trả `roles`
/// lồng nhích; domain view dùng `role` phẳng (FE đã fallback `row.role`),
/// nên dto chuẩn hóa thành một chuỗi.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TenantUserRow {
    pub id: String,
    pub email: String,
    pub full_name: String,
    pub role: String,
    pub status: String,
    pub created_at: String,
}

/// Vai trò tenant. Ghi chú chỗ lệch schema: `custom_roles` không có cột
/// `code` — handler ánh xạ `code` ← `name` (FE dùng `name` làm key).
/// `permissions` ở dạng chuỗi `"resource:action"` theo cách FE dùng.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleRow {
    pub id: String,
    pub code: String,
    pub name: String,
    pub permissions: Vec<String>,
    pub member_count: i64,
}

/// Chi nhánh. Ghi chú chỗ lệch schema: bảng `branches` không có cột `phone`
/// và không có `is_active` (có `status` = 'ACTIVE'/'INACTIVE'); handler
/// đặt `phone` = "" và `is_active` ← `status = 'ACTIVE'`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchRow {
    pub id: String,
    pub code: String,
    pub name: String,
    pub address: String,
    pub phone: String,
    pub is_active: bool,
}

/// `GET|PATCH /tenant/settings` — object phẳng, đúng shape
/// `buildResponse` trong `tenant-settings.controller.ts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TenantSettingsView {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub timezone: String,
    pub currency: String,
    pub locale: String,
    pub address: String,
    pub contact_name: String,
    pub contact_email: String,
    pub auto_allocate_strategy: String,
    pub cod_cutoff_hour: i64,
    pub low_stock_threshold: i64,
    pub notify_channels: Vec<String>,
    pub updated_at: String,
}

/// `GET /tenant/dashboard/stats` — 17 field FE portal đang đọc, cộng 4 field
/// legacy (`totalDeliveries`, `activeVehicles`, `delayedTrips`,
/// `avgOptimization`) để không phá consumer cũ — đúng response của
/// `tenant-dashboard.controller.ts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardSummary {
    pub open_orders: i64,
    pub orders_today: i64,
    pub delivered_today: i64,
    pub late_orders: i64,
    pub inventory_accuracy: f64,
    pub out_of_stock_skus: i64,
    pub active_waves: i64,
    pub active_trips: i64,
    pub unassigned_orders: i64,
    pub cod_pending: f64,
    pub fleet_utilization: f64,
    pub on_time_rate: f64,
    pub sos_open: i64,
    pub returns_open: i64,
    pub revenue_month: f64,
    pub cost_month: f64,
    // Field legacy giữ lại cho consumer cũ.
    pub total_deliveries: i64,
    pub active_vehicles: i64,
    pub delayed_trips: i64,
    pub avg_optimization: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(json: &str, parsed: &serde_json::Value) {
        let value = serde_json::to_value(parsed).expect("serialize parsed struct");
        let original: serde_json::Value =
            serde_json::from_str(json).expect("sample json must be valid");
        assert_eq!(value, original, "round-trip must preserve every field");
    }

    #[test]
    fn tenant_user_row_roundtrip() {
        let json = r#"{
            "id": "user-1",
            "email": "lan@demo.vn",
            "fullName": "Nguyễn Thị Lan",
            "role": "TENANT_USER",
            "status": "ACTIVE",
            "createdAt": "2026-01-15T09:30:00.000Z"
        }"#;
        let parsed: TenantUserRow = serde_json::from_str(json).expect("parse TenantUserRow");
        assert_eq!(parsed.full_name, "Nguyễn Thị Lan");
        assert_eq!(parsed.role, "TENANT_USER");
        roundtrip(json, &serde_json::to_value(parsed).expect("serialize"));
    }

    #[test]
    fn role_row_roundtrip() {
        let json = r#"{
            "id": "role-1",
            "code": "WAREHOUSE_STAFF",
            "name": "Nhân viên kho",
            "permissions": ["orders:read", "tasks:read"],
            "memberCount": 4
        }"#;
        let parsed: RoleRow = serde_json::from_str(json).expect("parse RoleRow");
        assert_eq!(parsed.member_count, 4);
        assert_eq!(parsed.permissions, vec!["orders:read", "tasks:read"]);
        roundtrip(json, &serde_json::to_value(parsed).expect("serialize"));
    }

    #[test]
    fn branch_row_roundtrip() {
        let json = r#"{
            "id": "branch-1",
            "code": "HN-01",
            "name": "Kho Hà Nội",
            "address": "12 Phố Tạ Quang Bửu, Hai Bà Trưng, Hà Nội",
            "phone": "",
            "isActive": true
        }"#;
        let parsed: BranchRow = serde_json::from_str(json).expect("parse BranchRow");
        assert_eq!(parsed.code, "HN-01");
        assert!(parsed.is_active);
        roundtrip(json, &serde_json::to_value(parsed).expect("serialize"));
    }

    #[test]
    fn tenant_settings_view_roundtrip() {
        let json = r#"{
            "id": "tenant-settings",
            "name": "Demo Logistics",
            "slug": "demo-logistics",
            "timezone": "Asia/Ho_Chi_Minh",
            "currency": "VND",
            "locale": "vi-VN",
            "address": "Số 1 đường 30/4",
            "contactName": "Ông A",
            "contactEmail": "a@demo.vn",
            "autoAllocateStrategy": "FEFO",
            "codCutoffHour": 17,
            "lowStockThreshold": 20,
            "notifyChannels": ["email", "sms"],
            "updatedAt": "2026-02-01T12:00:00.000Z"
        }"#;
        let parsed: TenantSettingsView =
            serde_json::from_str(json).expect("parse TenantSettingsView");
        assert_eq!(parsed.timezone, "Asia/Ho_Chi_Minh");
        assert_eq!(parsed.cod_cutoff_hour, 17);
        assert_eq!(parsed.notify_channels, vec!["email", "sms"]);
        roundtrip(json, &serde_json::to_value(parsed).expect("serialize"));
    }

    #[test]
    fn dashboard_summary_roundtrip() {
        let json = r#"{
            "openOrders": 12,
            "ordersToday": 5,
            "deliveredToday": 3,
            "lateOrders": 1,
            "inventoryAccuracy": 0.0,
            "outOfStockSkus": 2,
            "activeWaves": 1,
            "activeTrips": 2,
            "unassignedOrders": 4,
            "codPending": 1500000.0,
            "fleetUtilization": 66.7,
            "onTimeRate": 80.5,
            "sosOpen": 0,
            "returnsOpen": 1,
            "revenueMonth": 42000000.0,
            "costMonth": 18000000.0,
            "totalDeliveries": 300,
            "activeVehicles": 3,
            "delayedTrips": 1,
            "avgOptimization": "—"
        }"#;
        let parsed: DashboardSummary = serde_json::from_str(json).expect("parse DashboardSummary");
        assert_eq!(parsed.open_orders, 12);
        assert_eq!(parsed.cod_pending, 1500000.0);
        assert_eq!(parsed.on_time_rate, 80.5);
        assert_eq!(parsed.avg_optimization, "—");
        roundtrip(json, &serde_json::to_value(parsed).expect("serialize"));
    }
}
