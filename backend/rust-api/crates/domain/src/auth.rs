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
}

impl Role {
    /// Every variant. The parity test walks this list; adding a role without
    /// updating it turns into a compile error here first.
    pub const ALL: [Role; 8] = [
        Role::SuperAdmin,
        Role::TenantAdmin,
        Role::WarehouseManager,
        Role::WarehouseStaff,
        Role::LogisticsManager,
        Role::Driver,
        Role::CustomerClient,
        Role::TenantUser,
    ];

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
            _ => None,
        }
    }

    /// Permissions are also embedded in the JWT by the IAM module. This mapping
    /// is only the fallback used when a token was issued before scopes existed.
    /// Strings match `packages/shared-types/src/role-permission-map.ts` exactly;
    /// `SUPER_ADMIN` is handled separately there (not a `CustomRole`).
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
            ],
            Self::WarehouseStaff => &[
                "inventory:read",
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
                "returns:approve",
                "returns:inspect",
                "returns:refund",
                "notifications:read",
                "tenant-dashboard:read",
                "feature-flags:read",
                "mobile:sync:pull",
                "mobile:sync:push",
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
        }
    }
}

/// Every permission string issued by the NestJS IAM module. The variant names
/// and `as_str` values must match `packages/shared-types/src/permissions.ts`
/// exactly — a drift here turns into 403 for every real user after cutover.
/// `tests/permissions_parity.rs` fails the build if the two disagree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    InventoryRead,
    InventoryAdjust,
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
}

impl Permission {
    /// Every variant. The parity test walks this list; adding a permission
    /// without updating it turns into a compile error here first.
    pub const ALL: [Permission; 40] = [
        Permission::InventoryRead,
        Permission::InventoryAdjust,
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
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::InventoryRead => "inventory:read",
            Self::InventoryAdjust => "inventory:adjust",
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
        }
    }
}

/// JWT payload. `tenant_slug` selects the PostgreSQL schema for tenant data;
/// `tenant_id` is used for row-level security and audit logs.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub email: String,
    pub role: String,
    /// Token super admin (platform) không có tenant; để `default` cho deserialize.
    #[serde(default)]
    pub tenant_id: String,
    #[serde(default)]
    pub tenant_slug: String,
    /// Schema PostgreSQL thật (`Tenant.dbSchemaName`). Token cũ có thể thiếu;
    /// khi đó `tenant_scope` fallback về `tenant_slug`.
    #[serde(default)]
    pub schema_name: String,
    /// Toàn bộ tên role của tài khoản (Nest `roles`).
    #[serde(default)]
    pub roles: Vec<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
    pub iat: usize,
    pub exp: usize,
}

impl Claims {
    pub fn allows(&self, permission: Permission) -> bool {
        // Chỉ SUPER_ADMIN (SystemAdmin) có toàn quyền. TENANT_ADMIN **không**:
        // `role-permission-map.ts` cấp cho họ đúng danh sách quyền, và Nest kiểm
        // theo danh sách đó. Cho TENANT_ADMIN qua hết là leo thang đặc quyền —
        // họ sẽ gọi được route platform như `admin/tenants`, `plans:manage`.
        if self.role == "SUPER_ADMIN" {
            return true;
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
            iat: 0,
            exp: 0,
        }
    }

    /// Super-administered roles pass every permission directly.
    #[test]
    fn admin_roles_bypass_all_scopes() {
        assert!(claims("SUPER_ADMIN", vec![]).allows(Permission::OrdersRead));
        assert!(claims("SUPER_ADMIN", vec![]).allows(Permission::TenantDashboardRead));
        // TENANT_ADMIN chỉ có đúng danh sách quyền của vai trò, **không** toàn
        // quyền: Nest trả 403 ở `admin/tenants` cho họ, Rust phải giống vậy.
        assert!(claims("TENANT_ADMIN", vec![]).allows(Permission::OrdersRead));
        assert!(claims("TENANT_ADMIN", vec![]).allows(Permission::SettingsManage));
    }

    /// TENANT_ADMIN không được leo thang sang quyền platform.
    #[test]
    fn tenant_admin_cannot_reach_platform_permissions() {
        let tenant_admin = claims("TENANT_ADMIN", vec![]);
        assert!(!tenant_admin.allows(Permission::TenantsManage));
        assert!(!tenant_admin.allows(Permission::PlansManage));
        assert!(!tenant_admin.allows(Permission::FeatureFlagsManage));
        // Quyền đọc mà Nest cấp cho họ thì vẫn phải qua.
        assert!(tenant_admin.allows(Permission::BillingRead));
        assert!(tenant_admin.allows(Permission::AuditLogsRead));
    }

    /// A `*` scope grants everything, before the role fallback runs.
    #[test]
    fn wildcard_scope_grants_everything() {
        assert!(claims("WAREHOUSE_STAFF", vec!["*"]).allows(Permission::OrdersRead));
        assert!(claims("WAREHOUSE_STAFF", vec!["*"]).allows(Permission::TripsDispatch));
    }

    /// Explicit scopes grant only what they name; the role fallback does not
    /// extend beyond `RolePermissionMap`.
    #[test]
    fn explicit_scope_only_allows_itself() {
        let user = claims("TENANT_USER", vec!["orders:read"]);
        assert!(user.allows(Permission::OrdersRead));
        assert!(!user.allows(Permission::OrdersCreate));
        assert!(!user.allows(Permission::TenantsManage));
        assert!(!user.allows(Permission::WarehousesManage));
    }

    /// Fallback roles map to their default permission set.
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

    /// A driver reads trips but cannot dispatch or manage billing.
    #[test]
    fn driver_outside_write_scope() {
        let driver = claims("DRIVER", vec![]);
        assert!(driver.allows(Permission::TripsRead));
        assert!(!driver.allows(Permission::TripsDispatch));
        assert!(!driver.allows(Permission::BillingRead));
        assert!(!driver.allows(Permission::OrdersCreate));
    }
}
