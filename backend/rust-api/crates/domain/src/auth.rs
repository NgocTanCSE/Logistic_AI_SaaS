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

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Role {
    SuperAdmin,
    TenantAdmin,
    WarehouseManager,
    WarehouseStaff,
    LogisticsManager,
    Driver,
    CustomerClient,
    TenantUser,
    Accountant,
}

impl Role {
    pub const ALL: [Role; 9] = [
        Role::SuperAdmin,
        Role::TenantAdmin,
        Role::WarehouseManager,
        Role::WarehouseStaff,
        Role::LogisticsManager,
        Role::Driver,
        Role::CustomerClient,
        Role::TenantUser,
        Role::Accountant,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::SuperAdmin => "SUPER_ADMIN",
            Self::TenantAdmin => "TENANT_ADMIN",
            Self::WarehouseManager => "WAREHOUSE_MANAGER",
            Self::WarehouseStaff => "WAREHOUSE_STAFF",
            Self::LogisticsManager => "LOGISTICS_MANAGER",
            Self::Driver => "DRIVER",
            Self::CustomerClient => "CUSTOMER_CLIENT",
            Self::TenantUser => "TENANT_USER",
            Self::Accountant => "ACCOUNTANT",
        }
    }

    pub fn from_claim(value: &str) -> Option<Self> {
        match value {
            "SUPER_ADMIN" => Some(Self::SuperAdmin),
            "TENANT_ADMIN" => Some(Self::TenantAdmin),
            "WAREHOUSE_MANAGER" => Some(Self::WarehouseManager),
            "WAREHOUSE_STAFF" => Some(Self::WarehouseStaff),
            "LOGISTICS_MANAGER" => Some(Self::LogisticsManager),
            "DRIVER" => Some(Self::Driver),
            "CUSTOMER_CLIENT" => Some(Self::CustomerClient),
            "TENANT_USER" => Some(Self::TenantUser),
            "ACCOUNTANT" => Some(Self::Accountant),
            _ => None,
        }
    }

    pub fn portal_group(self) -> PortalGroup {
        match self {
            Self::SuperAdmin => PortalGroup::Admin,
            Self::CustomerClient => PortalGroup::Customer,
            Self::Driver => PortalGroup::Mobile,
            Self::TenantAdmin
            | Self::TenantUser
            | Self::WarehouseManager
            | Self::WarehouseStaff
            | Self::LogisticsManager
            | Self::Accountant => PortalGroup::Staff,
        }
    }

    pub fn default_permissions(self) -> &'static [&'static str] {
        match self {
            Self::SuperAdmin => &["*"],
            Self::TenantAdmin => &[
                "inventory:read",
                "inventory:adjust",
                "warehouses:manage",
                "warehouses:read",
                "tasks:read",
                "tasks:create",
                "tasks:update",
                "orders:read",
                "orders:create",
                "trips:read",
                "trips:dispatch",
                "vehicles:read",
                "vehicles:manage",
                "drivers:manage",
                "users:read",
                "users:invite",
                "roles:manage",
                "settings:manage",
                "audit-logs:read",
                "billing:read",
                "api-keys:manage",
                "notifications:read",
                "mobile:sync:pull",
                "mobile:sync:push",
                "mobile:uploads",
                "mobile:gps:batch",
                "mobile:sos",
                "pack-station:scan",
                "clients:manage",
                "clients:read",
                "returns:read",
                "returns:create",
                "returns:approve",
                "returns:inspect",
                "returns:refund",
                "tenant-dashboard:read",
                "feature-flags:read",
                "ops:shift",
                "ops:equipment",
                "sos:manage",
                "finance:read",
                "finance:reconcile",
                "finance:approve",
                "cod:submit",
            ],
            Self::WarehouseManager => &[
                "inventory:read",
                "inventory:adjust",
                "warehouses:manage",
                "warehouses:read",
                "tasks:read",
                "tasks:create",
                "tasks:update",
                "orders:read",
                "trips:read",
                "users:read",
                "clients:read",
                "notifications:read",
                "tenant-dashboard:read",
                "feature-flags:read",
                "audit-logs:read",
                "pack-station:scan",
                "returns:read",
                "mobile:sync:pull",
                "mobile:sync:push",
                "mobile:uploads",
                "ops:shift",
                "ops:equipment",
            ],
            Self::WarehouseStaff => &[
                "inventory:read",
                "inventory:receive",
                "orders:read",
                "clients:read",
                "tasks:read",
                "tasks:update",
                "pack-station:scan",
                "mobile:sync:pull",
                "mobile:sync:push",
                "notifications:read",
                "feature-flags:read",
                "tenant-dashboard:read",
                "ops:shift",
                "ops:equipment",
            ],
            Self::LogisticsManager => &[
                "inventory:read",
                "orders:read",
                "orders:create",
                "trips:read",
                "trips:dispatch",
                "vehicles:read",
                "vehicles:manage",
                "drivers:manage",
                "clients:read",
                "warehouses:read",
                "returns:read",
                "returns:create",
                "returns:approve",
                "returns:inspect",
                "returns:refund",
                "notifications:read",
                "tenant-dashboard:read",
                "feature-flags:read",
                "mobile:sync:pull",
                "mobile:sync:push",
                "mobile:sos",
                "sos:manage",
            ],
            Self::Driver => &[
                "trips:read",
                "mobile:sync:pull",
                "mobile:sync:push",
                "mobile:uploads",
                "mobile:gps:batch",
                "mobile:sos",
                "notifications:read",
                "feature-flags:read",
                "tenant-dashboard:read",
                "cod:submit",
            ],
            Self::CustomerClient => &[
                "orders:read",
                "orders:create",
                "inventory:read",
                "notifications:read",
                "returns:read",
                "returns:create",
                "billing:read",
                "feature-flags:read",
                "clients:read",
                "clients:manage",
            ],
            Self::TenantUser => &[
                "inventory:read",
                "orders:read",
                "tasks:read",
                "trips:read",
                "notifications:read",
                "feature-flags:read",
                "tenant-dashboard:read",
            ],
            Self::Accountant => &[
                "orders:read",
                "trips:read",
                "returns:read",
                "billing:read",
                "finance:read",
                "finance:reconcile",
                "finance:approve",
                "cod:submit",
                "notifications:read",
                "feature-flags:read",
                "tenant-dashboard:read",
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    InventoryRead,
    InventoryAdjust,
    InventoryReceive,
    TasksCreate,
    TasksRead,
    TasksUpdate,
    OrdersRead,
    OrdersCreate,
    TripsRead,
    TripsDispatch,
    VehiclesRead,
    VehiclesManage,
    DriversManage,
    MobileSyncPull,
    MobileSyncPush,
    MobileUploads,
    MobileGpsBatch,
    MobileSos,
    BillingRead,
    TenantsManage,
    ClientsManage,
    ClientsRead,
    PlansManage,
    FeatureFlagsManage,
    FeatureFlagsRead,
    AuditLogsRead,
    SettingsManage,
    UsersRead,
    UsersInvite,
    RolesManage,
    ApiKeysManage,
    WarehousesManage,
    WarehousesRead,
    NotificationsRead,
    PackStationScan,
    ReturnsRead,
    ReturnsCreate,
    ReturnsApprove,
    ReturnsInspect,
    ReturnsRefund,
    TenantDashboardRead,
    OpsShift,
    OpsEquipment,
    SosManage,
    FinanceRead,
    FinanceReconcile,
    FinanceApprove,
    CodSubmit,
}

impl Permission {
    pub const ALL: [Permission; 48] = [
        Permission::InventoryRead,
        Permission::InventoryAdjust,
        Permission::InventoryReceive,
        Permission::TasksCreate,
        Permission::TasksRead,
        Permission::TasksUpdate,
        Permission::OrdersRead,
        Permission::OrdersCreate,
        Permission::TripsRead,
        Permission::TripsDispatch,
        Permission::VehiclesRead,
        Permission::VehiclesManage,
        Permission::DriversManage,
        Permission::MobileSyncPull,
        Permission::MobileSyncPush,
        Permission::MobileUploads,
        Permission::MobileGpsBatch,
        Permission::MobileSos,
        Permission::BillingRead,
        Permission::TenantsManage,
        Permission::ClientsManage,
        Permission::ClientsRead,
        Permission::PlansManage,
        Permission::FeatureFlagsManage,
        Permission::FeatureFlagsRead,
        Permission::AuditLogsRead,
        Permission::SettingsManage,
        Permission::UsersRead,
        Permission::UsersInvite,
        Permission::RolesManage,
        Permission::ApiKeysManage,
        Permission::WarehousesManage,
        Permission::WarehousesRead,
        Permission::NotificationsRead,
        Permission::PackStationScan,
        Permission::ReturnsRead,
        Permission::ReturnsCreate,
        Permission::ReturnsApprove,
        Permission::ReturnsInspect,
        Permission::ReturnsRefund,
        Permission::TenantDashboardRead,
        Permission::OpsShift,
        Permission::OpsEquipment,
        Permission::SosManage,
        Permission::FinanceRead,
        Permission::FinanceReconcile,
        Permission::FinanceApprove,
        Permission::CodSubmit,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::InventoryRead => "inventory:read",
            Self::InventoryAdjust => "inventory:adjust",
            Self::InventoryReceive => "inventory:receive",
            Self::TasksCreate => "tasks:create",
            Self::TasksRead => "tasks:read",
            Self::TasksUpdate => "tasks:update",
            Self::OrdersRead => "orders:read",
            Self::OrdersCreate => "orders:create",
            Self::TripsRead => "trips:read",
            Self::TripsDispatch => "trips:dispatch",
            Self::VehiclesRead => "vehicles:read",
            Self::VehiclesManage => "vehicles:manage",
            Self::DriversManage => "drivers:manage",
            Self::MobileSyncPull => "mobile:sync:pull",
            Self::MobileSyncPush => "mobile:sync:push",
            Self::MobileUploads => "mobile:uploads",
            Self::MobileGpsBatch => "mobile:gps:batch",
            Self::MobileSos => "mobile:sos",
            Self::BillingRead => "billing:read",
            Self::TenantsManage => "tenants:manage",
            Self::ClientsManage => "clients:manage",
            Self::ClientsRead => "clients:read",
            Self::PlansManage => "plans:manage",
            Self::FeatureFlagsManage => "feature-flags:manage",
            Self::FeatureFlagsRead => "feature-flags:read",
            Self::AuditLogsRead => "audit-logs:read",
            Self::SettingsManage => "settings:manage",
            Self::UsersRead => "users:read",
            Self::UsersInvite => "users:invite",
            Self::RolesManage => "roles:manage",
            Self::ApiKeysManage => "api-keys:manage",
            Self::WarehousesManage => "warehouses:manage",
            Self::WarehousesRead => "warehouses:read",
            Self::NotificationsRead => "notifications:read",
            Self::PackStationScan => "pack-station:scan",
            Self::ReturnsRead => "returns:read",
            Self::ReturnsCreate => "returns:create",
            Self::ReturnsApprove => "returns:approve",
            Self::ReturnsInspect => "returns:inspect",
            Self::ReturnsRefund => "returns:refund",
            Self::TenantDashboardRead => "tenant-dashboard:read",
            Self::OpsShift => "ops:shift",
            Self::OpsEquipment => "ops:equipment",
            Self::SosManage => "sos:manage",
            Self::FinanceRead => "finance:read",
            Self::FinanceReconcile => "finance:reconcile",
            Self::FinanceApprove => "finance:approve",
            Self::CodSubmit => "cod:submit",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortalGroup {
    Admin,
    Staff,
    Customer,
    Mobile,
}

impl PortalGroup {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::Staff => "tenant",
            Self::Customer => "customer",
            Self::Mobile => "mobile",
        }
    }

    pub fn for_path(path: &str) -> Self {
        let path = path.split('?').next().unwrap_or(path);
        if path.starts_with("/admin/") {
            return Self::Admin;
        }
        if path.starts_with("/client/") {
            return Self::Customer;
        }
        // `/gps/active-fleet` là màn điều phối (staff đọc), chỉ `/gps/batch` và
        // `/gps/ingest` là thiết bị gửi lên. Xếp cả `/gps/` vào mobile làm điều
        // phối nhận 403 trên chính bản đồ của mình.
        if path.starts_with("/mobile/") || path.starts_with("/driver-app/") {
            return Self::Mobile;
        }
        // `/gps/*` của device nằm ở router public (không qua middleware này);
        // route cần JWT dưới `/gps/` là `active-fleet` do điều phối đọc.

        Self::Staff
    }

    /// Path mọi portal đã đăng nhập đều gọi được.
    pub fn is_shared(path: &str) -> bool {
        let path = path.split('?').next().unwrap_or(path);
        matches!(
            path,
            "/events" | "/meta/routes" | "/api-keys" | "/api-keys/verify"
        ) || path.starts_with("/api-keys/")
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub email: String,
    pub role: String,
    #[serde(default)]
    pub tenant_id: String,
    #[serde(default)]
    pub tenant_slug: String,
    #[serde(default)]
    pub schema_name: String,
    #[serde(default)]
    pub roles: Vec<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub portal: String,
    /// App tài khoản này vào được, tính từ **toàn bộ** vai trò đã gán.
    ///
    /// Token cũ không có trường này (`default`) nên vẫn giải mã được; khi rỗng,
    /// phạm vi route suy từ `portal` như trước.
    #[serde(default)]
    pub apps: Vec<crate::AppRef>,
    pub iat: usize,
    pub exp: usize,
}

impl Claims {
    pub fn allows(&self, permission: Permission) -> bool {
        if self.role == "SUPER_ADMIN" {
            return true;
        }
        // Khoá tích hợp (tenant API key hoặc client API key): chỉ đúng scopes,
        // không fallback sang quyền mặc định của role để scope luôn là trần.
        if self.role == "API_KEY" || self.sub.starts_with("client-api-key:") {
            return self
                .permissions
                .iter()
                .any(|value| value == "*" || value == permission.as_str());
        }
        if self.permissions.iter().any(|value| value == "*") {
            return true;
        }
        if self
            .permissions
            .iter()
            .any(|value| value == permission.as_str())
        {
            return true;
        }
        Role::from_claim(&self.role)
            .map(|role| {
                role.default_permissions()
                    .iter()
                    .any(|value| *value == permission.as_str())
            })
            .unwrap_or(false)
    }

    /// Vai trò dùng để tính app: ưu tiên danh sách đầy đủ `roles`, rơi về `role`.
    pub fn role_names(&self) -> Vec<String> {
        if self.roles.is_empty() {
            if self.role.is_empty() {
                Vec::new()
            } else {
                vec![self.role.clone()]
            }
        } else {
            self.roles.clone()
        }
    }

    /// App của tài khoản. Token cũ chưa có `apps` thì tính lại từ vai trò, để
    /// phiên đang mở không bị đăng xuất ở lần deploy này.
    pub fn apps(&self) -> Vec<crate::AppRef> {
        if !self.apps.is_empty() {
            return self.apps.clone();
        }
        crate::apps_for_roles(&self.role_names())
            .into_iter()
            .map(crate::AppRef::from)
            .collect()
    }

    pub fn can_enter(&self, app_id: &str) -> bool {
        self.apps().iter().any(|app| app.id == app_id)
    }

    /// Trang mở đầu tiên của tài khoản: app đầu tiên trong registry.
    pub fn landing(&self) -> Option<String> {
        self.apps().into_iter().next().map(|app| app.path)
    }

    pub fn portal_group(&self) -> Option<PortalGroup> {
        match self.portal.as_str() {
            "admin" => Some(PortalGroup::Admin),
            "customer" => Some(PortalGroup::Customer),
            "mobile" => Some(PortalGroup::Mobile),
            "" | "tenant" | "staff" | "warehouse" | "logistics" | "accounting" | "pack-station" => {
                Some(PortalGroup::Staff)
            }
            _ => None,
        }
    }

    pub fn allows_path(&self, path: &str) -> Option<bool> {
        let own = self.portal_group()?;
        if PortalGroup::is_shared(path) {
            return Some(true);
        }

        // App đã khai trong token là nguồn chuẩn: vào được nếu có app nào phục
        // vụ nhóm đường dẫn đó. Token cũ (apps rỗng) giữ nguyên luật portal.
        let required = PortalGroup::for_path(path);
        let apps = crate::apps_for_roles(&self.role_names());
        if !apps.is_empty() {
            let reachable = apps.iter().any(|app| match group_of_app(app.id) {
                group if group == required => true,
                // Quản trị nền tảng giữ quyền đọc nhóm nhân viên như trước:
                // các màn giám sát của admin-web (`/orders`, `/logistics/shipments`,
                // `/ai/models`) nằm dưới nhóm đó.
                PortalGroup::Admin => required == PortalGroup::Staff,
                _ => false,
            });
            return Some(reachable);
        }

        match required {
            PortalGroup::Admin => Some(own == PortalGroup::Admin),
            PortalGroup::Staff => Some(matches!(own, PortalGroup::Staff | PortalGroup::Admin)),
            required => Some(own == required),
        }
    }
}

/// Nhóm portal của một app. Giữ đúng luật cũ để middleware không đổi hành vi
/// ngoài việc mở rộng cho tài khoản nhiều app.
pub fn group_of_app(app_id: &str) -> PortalGroup {
    match app_id {
        crate::PLATFORM => PortalGroup::Admin,
        "customer" => PortalGroup::Customer,
        "driver" => PortalGroup::Mobile,
        _ => PortalGroup::Staff,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claims(role: &str, permissions: Vec<&str>) -> Claims {
        Claims {
            sub: "someone".into(),
            email: "someone@example.com".into(),
            role: role.into(),
            tenant_id: "1".into(),
            tenant_slug: "demo".into(),
            schema_name: "demo".into(),
            roles: vec![role.to_string()],
            permissions: permissions.into_iter().map(ToString::to_string).collect(),
            portal: String::new(),
            apps: crate::apps_for_roles(&[role.to_string()])
                .into_iter()
                .map(crate::AppRef::from)
                .collect(),
            iat: 0,
            exp: 0,
        }
    }

    #[test]
    fn admin_roles_bypass_all_scopes() {
        assert!(claims("SUPER_ADMIN", vec![]).allows(Permission::OrdersRead));
        assert!(claims("SUPER_ADMIN", vec![]).allows(Permission::TenantDashboardRead));

        assert!(claims("TENANT_ADMIN", vec![]).allows(Permission::OrdersRead));
        assert!(claims("TENANT_ADMIN", vec![]).allows(Permission::SettingsManage));
    }

    #[test]
    fn tenant_admin_cannot_reach_platform_permissions() {
        let tenant_admin = claims("TENANT_ADMIN", vec![]);
        assert!(!tenant_admin.allows(Permission::TenantsManage));
        assert!(!tenant_admin.allows(Permission::PlansManage));
        assert!(!tenant_admin.allows(Permission::FeatureFlagsManage));

        assert!(tenant_admin.allows(Permission::BillingRead));
        assert!(tenant_admin.allows(Permission::AuditLogsRead));
    }

    #[test]
    fn wildcard_scope_grants_everything() {
        assert!(claims("WAREHOUSE_STAFF", vec!["*"]).allows(Permission::OrdersRead));
        assert!(claims("WAREHOUSE_STAFF", vec!["*"]).allows(Permission::TripsDispatch));
    }

    #[test]
    fn explicit_scope_only_allows_itself() {
        let user = claims("TENANT_USER", vec!["orders:read"]);
        assert!(user.allows(Permission::OrdersRead));
        assert!(!user.allows(Permission::OrdersCreate));
        assert!(!user.allows(Permission::TenantsManage));
        assert!(!user.allows(Permission::WarehousesManage));
    }

    #[test]
    fn role_default_permissions_apply() {
        let logistics = claims("LOGISTICS_MANAGER", vec![]);
        assert!(logistics.allows(Permission::TripsRead));
        assert!(logistics.allows(Permission::TripsDispatch));
        assert!(logistics.allows(Permission::ReturnsApprove));
        assert!(!logistics.allows(Permission::TenantsManage));
        assert!(!logistics.allows(Permission::UsersInvite));

        let staff = claims("WAREHOUSE_STAFF", vec![]);
        assert!(staff.allows(Permission::PackStationScan));
        assert!(!staff.allows(Permission::InventoryAdjust));
        assert!(!staff.allows(Permission::TripsDispatch));
    }

    #[test]
    fn default_permissions_only_use_known_permissions() {
        let known: std::collections::BTreeSet<&str> =
            Permission::ALL.iter().map(|item| item.as_str()).collect();

        for role in Role::ALL {
            let permissions = role.default_permissions();
            if role == Role::SuperAdmin {
                assert_eq!(permissions, &["*"], "SUPER_ADMIN phải là wildcard");
                continue;
            }
            for permission in permissions {
                assert!(
                    known.contains(permission),
                    "role {role:?} khai quyền không có trong Permission::ALL: {permission}"
                );
            }
        }
    }

    #[test]
    fn tenant_permissions_are_granted_to_someone() {
        let granted: std::collections::BTreeSet<&str> = Role::ALL
            .iter()
            .filter(|role| **role != Role::SuperAdmin)
            .flat_map(|role| role.default_permissions().iter().copied())
            .collect();

        let platform_only = ["tenants:manage", "plans:manage", "feature-flags:manage"];

        for permission in Permission::ALL {
            let name = permission.as_str();
            if platform_only.contains(&name) {
                continue;
            }
            assert!(
                granted.contains(name),
                "quyền {name} không được cấp cho vai trò tenant nào"
            );
        }
    }

    #[test]
    fn driver_outside_write_scope() {
        let driver = claims("DRIVER", vec![]);
        assert!(driver.allows(Permission::TripsRead));
        assert!(!driver.allows(Permission::TripsDispatch));
        assert!(!driver.allows(Permission::BillingRead));
        assert!(!driver.allows(Permission::OrdersCreate));
    }

    #[test]
    fn accountant_owns_cod_and_nothing_else() {
        let accountant = claims("ACCOUNTANT", vec![]);
        assert!(accountant.allows(Permission::FinanceRead));
        assert!(accountant.allows(Permission::FinanceReconcile));
        assert!(accountant.allows(Permission::FinanceApprove));
        assert!(accountant.allows(Permission::BillingRead));
        assert!(!accountant.allows(Permission::TripsDispatch));
        assert!(!accountant.allows(Permission::InventoryAdjust));
        assert!(!accountant.allows(Permission::RolesManage));
    }

    #[test]
    fn dispatch_roles_can_manage_sos_and_returns() {
        let logistics = claims("LOGISTICS_MANAGER", vec![]);
        assert!(logistics.allows(Permission::MobileSos));
        assert!(logistics.allows(Permission::SosManage));
        assert!(logistics.allows(Permission::ReturnsCreate));
        assert!(!logistics.allows(Permission::FinanceApprove));
    }

    #[test]
    fn warehouse_staff_can_receive_but_not_adjust() {
        let staff = claims("WAREHOUSE_STAFF", vec![]);
        assert!(staff.allows(Permission::InventoryReceive));
        assert!(staff.allows(Permission::OpsShift));
        assert!(staff.allows(Permission::OpsEquipment));
        assert!(!staff.allows(Permission::InventoryAdjust));
    }

    #[test]
    fn driver_can_declare_cod_submission() {
        let driver = claims("DRIVER", vec![]);
        assert!(driver.allows(Permission::CodSubmit));
        assert!(!driver.allows(Permission::SosManage));
        assert!(!driver.allows(Permission::FinanceRead));
    }

    #[test]
    fn client_api_key_claim_cannot_inherit_customer_defaults_beyond_scope() {
        let mut customer_key = claims("CUSTOMER_CLIENT", vec!["orders:read"]);
        customer_key.sub = "client-api-key:key-1".into();
        assert!(customer_key.allows(Permission::OrdersRead));
        assert!(!customer_key.allows(Permission::OrdersCreate));
        assert!(!customer_key.allows(Permission::ClientsManage));
        assert!(!customer_key.allows(Permission::BillingRead));

        // JWT khách hàng thường (không phải API key) vẫn dùng default của role.
        let customer_user = claims("CUSTOMER_CLIENT", vec![]);
        assert!(customer_user.allows(Permission::ClientsManage));
    }

    #[test]
    fn read_scoped_roles_gain_no_write_ops() {
        let customer = claims("CUSTOMER_CLIENT", vec![]);
        assert!(!customer.allows(Permission::OpsShift));
        assert!(!customer.allows(Permission::OpsEquipment));
        assert!(!customer.allows(Permission::InventoryReceive));

        let basic = claims("TENANT_USER", vec![]);
        assert!(!basic.allows(Permission::OpsShift));
        assert!(!basic.allows(Permission::FinanceApprove));
    }

    #[test]
    fn portal_claim_routes_token_to_its_own_group() {
        let mut staff = claims("TENANT_ADMIN", vec![]);
        staff.portal = "tenant".into();
        assert_eq!(staff.allows_path("/orders"), Some(true));
        assert_eq!(staff.allows_path("/finance/cod"), Some(true));
        assert_eq!(staff.allows_path("/client/orders"), Some(false));
        assert_eq!(staff.allows_path("/mobile/sync"), Some(false));

        let mut customer = claims("CUSTOMER_CLIENT", vec![]);
        customer.portal = "customer".into();
        assert_eq!(customer.allows_path("/client/orders"), Some(true));
        assert_eq!(customer.allows_path("/orders"), Some(false));

        let mut driver = claims("DRIVER", vec![]);
        driver.portal = "mobile".into();
        assert_eq!(driver.allows_path("/mobile/sync"), Some(true));
        assert_eq!(driver.allows_path("/driver-app/profile"), Some(true));
        assert_eq!(driver.allows_path("/logistics/sos"), Some(false));

        let mut admin = claims("SUPER_ADMIN", vec![]);
        admin.portal = "admin".into();
        assert_eq!(admin.allows_path("/admin/tenants"), Some(true));

        let mut legacy = claims("TENANT_ADMIN", vec![]);
        legacy.portal = String::new();
        assert_eq!(legacy.allows_path("/orders"), Some(true));

        let mut bogus = claims("TENANT_ADMIN", vec![]);
        bogus.portal = "khong-ton-tai".into();
        assert_eq!(bogus.allows_path("/orders"), None);
    }

    #[test]
    fn shared_paths_stay_open_for_every_portal() {
        for portal in ["admin", "tenant", "warehouse", "customer", "mobile"] {
            let mut claims = claims("DRIVER", vec![]);
            claims.portal = portal.into();
            assert_eq!(claims.allows_path("/events"), Some(true), "{portal}");
            assert_eq!(claims.allows_path("/meta/routes"), Some(true), "{portal}");
        }
    }

    #[test]
    fn every_role_belongs_to_exactly_one_portal_group() {
        for role in Role::ALL {
            let group = role.portal_group();
            assert!(matches!(
                group,
                PortalGroup::Admin
                    | PortalGroup::Staff
                    | PortalGroup::Customer
                    | PortalGroup::Mobile
            ));
        }
        assert_eq!(Role::Accountant.portal_group(), PortalGroup::Staff);
        assert_eq!(
            Role::from_claim("ACCOUNTANT"),
            Some(Role::Accountant),
            "ACCOUNTANT phải là role thật, không phải role ma ở mock"
        );
    }

    #[test]
    fn token_apps_carry_every_app_of_a_multi_role_account() {
        let mut multi = claims("WAREHOUSE_MANAGER", vec![]);
        multi.roles = vec!["WAREHOUSE_MANAGER".into(), "LOGISTICS_MANAGER".into()];
        multi.apps = crate::apps_for_roles(&multi.roles)
            .into_iter()
            .map(crate::AppRef::from)
            .collect();

        let apps = multi.apps();
        let ids: Vec<&str> = apps.iter().map(|app| app.id.as_str()).collect();
        assert_eq!(ids, vec!["wms", "pack", "tms"]);
        assert!(multi.can_enter("wms"));
        assert!(multi.can_enter("tms"));
        assert!(!multi.can_enter("fin"));
        assert_eq!(multi.landing().as_deref(), Some("/warehouse/today"));
    }

    #[test]
    fn legacy_token_without_apps_is_backfilled_from_roles() {
        let mut legacy = claims("LOGISTICS_MANAGER", vec![]);
        legacy.apps = Vec::new();
        assert_eq!(legacy.landing().as_deref(), Some("/logistics/dashboard"));
        assert!(legacy.can_enter("tms"));
    }

    #[test]
    fn platform_admin_keeps_read_access_to_staff_routes() {
        let mut admin = claims("SUPER_ADMIN", vec![]);
        admin.portal = "admin".into();
        assert_eq!(admin.allows_path("/admin/tenants"), Some(true));
        assert_eq!(admin.allows_path("/orders"), Some(true));

        // Nhưng tài khoản nhân viên không đi ngược lên nhóm nền tảng.
        let mut staff = claims("WAREHOUSE_MANAGER", vec![]);
        staff.portal = "warehouse".into();
        assert_eq!(staff.allows_path("/admin/tenants"), Some(false));
    }

    #[test]
    fn multi_role_token_reaches_both_staff_groups() {
        let mut multi = claims("WAREHOUSE_MANAGER", vec![]);
        multi.roles = vec!["WAREHOUSE_MANAGER".into(), "LOGISTICS_MANAGER".into()];
        multi.apps = crate::apps_for_roles(&multi.roles)
            .into_iter()
            .map(crate::AppRef::from)
            .collect();
        multi.portal = "warehouse".into();

        assert_eq!(multi.allows_path("/inventory"), Some(true));
        assert_eq!(multi.allows_path("/logistics/trips"), Some(true));
        assert_eq!(multi.allows_path("/client/orders"), Some(false));
        assert_eq!(multi.allows_path("/admin/tenants"), Some(false));
    }
}
