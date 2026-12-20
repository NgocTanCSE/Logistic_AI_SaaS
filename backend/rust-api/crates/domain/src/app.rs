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

//! Danh mục "app" (sản phẩm) mà một tài khoản được vào.
//!
//! Trước đây app được **suy ra** từ role (`Role::portal_group`), nên mỗi tài
//! khoản chỉ thuộc đúng một portal và portal tenant phải chứa hộ chức năng của
//! app khác. Từ đây app là thực thể hạng nhất:
//!
//! - `AppDef` khai app, tiền tố đường dẫn, trang vào đầu tiên, vai trò được vào
//!   và **resource app sở hữu** (ghi/sửa);
//! - `apps_for_roles` tính danh sách app của một tài khoản từ *toàn bộ* vai trò
//!   đã gán, không phải từ site đang đăng nhập;
//! - resource chỉ có **một** app sở hữu; app khác chỉ đọc qua API và deep-link
//!   sang app chủ. Nhờ vậy ranh giới "module chảy máu sang nhau" kiểm được
//!   bằng test thay vì bằng quy ước.
//!
//! `base` phải khớp `location` trong `deploy/edge/nginx.conf` — có test đọc
//! thẳng file conf, nên đổi một bên mà quên bên kia là đỏ ngay.

use serde::{Deserialize, Serialize};

use crate::Role;

/// Thực thể nghiệp vụ. Mỗi thực thể có đúng một app sở hữu (xem `AppDef::owns`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Resource {
    // OMS — đơn và quản trị tenant
    Order,
    ReturnRequest,
    Client,
    User,
    Role,
    ApiKey,
    Setting,
    AuditLog,
    Notification,
    // WMS — kho
    Stock,
    Product,
    Warehouse,
    Location,
    CycleCount,
    Task,
    Wave,
    Shift,
    Equipment,
    // PACK
    PackLog,
    // TMS — vận tải
    Trip,
    TripStop,
    Vehicle,
    Driver,
    Geofence,
    GpsPoint,
    Sos,
    // FIN — tài chính
    Cod,
    Remittance,
    Invoice,
    Payout,
    Expense,
    // CUSTOMER
    Webhook,
    // PLATFORM
    Tenant,
    Plan,
    PlatformInvoice,
    // DRIVER
    Pod,
}

impl Resource {
    pub const ALL: [Resource; 36] = [
        Resource::Order,
        Resource::ReturnRequest,
        Resource::Client,
        Resource::User,
        Resource::Role,
        Resource::ApiKey,
        Resource::Setting,
        Resource::AuditLog,
        Resource::Notification,
        Resource::Stock,
        Resource::Product,
        Resource::Warehouse,
        Resource::Location,
        Resource::CycleCount,
        Resource::Task,
        Resource::Wave,
        Resource::Shift,
        Resource::Equipment,
        Resource::PackLog,
        Resource::Trip,
        Resource::TripStop,
        Resource::Vehicle,
        Resource::Driver,
        Resource::Geofence,
        Resource::GpsPoint,
        Resource::Sos,
        Resource::Cod,
        Resource::Remittance,
        Resource::Invoice,
        Resource::Payout,
        Resource::Expense,
        Resource::Webhook,
        Resource::Tenant,
        Resource::Plan,
        Resource::PlatformInvoice,
        Resource::Pod,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Order => "order",
            Self::ReturnRequest => "return-request",
            Self::Client => "client",
            Self::User => "user",
            Self::Role => "role",
            Self::ApiKey => "api-key",
            Self::Setting => "setting",
            Self::AuditLog => "audit-log",
            Self::Notification => "notification",
            Self::Stock => "stock",
            Self::Product => "product",
            Self::Warehouse => "warehouse",
            Self::Location => "location",
            Self::CycleCount => "cycle-count",
            Self::Task => "task",
            Self::Wave => "wave",
            Self::Shift => "shift",
            Self::Equipment => "equipment",
            Self::PackLog => "pack-log",
            Self::Trip => "trip",
            Self::TripStop => "trip-stop",
            Self::Vehicle => "vehicle",
            Self::Driver => "driver",
            Self::Geofence => "geofence",
            Self::GpsPoint => "gps-point",
            Self::Sos => "sos",
            Self::Cod => "cod",
            Self::Remittance => "remittance",
            Self::Invoice => "invoice",
            Self::Payout => "payout",
            Self::Expense => "expense",
            Self::Webhook => "webhook",
            Self::Tenant => "tenant",
            Self::Plan => "plan",
            Self::PlatformInvoice => "platform-invoice",
            Self::Pod => "pod",
        }
    }
}

/// Một app (sản phẩm) độc lập trong suite.
///
/// `base` là tiền tố do edge nginx phục vụ; `landing` là đường dẫn nội bộ app
/// mở đầu tiên sau đăng nhập. `owns` là các thực thể app được ghi; thực thể
/// ngoài `owns` chỉ đọc.
#[derive(Debug, Clone, Copy)]
pub struct AppDef {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub base: &'static str,
    pub landing: &'static str,
    pub roles: &'static [Role],
    pub owns: &'static [Resource],
}

impl AppDef {
    /// Đường dẫn tuyệt đối mở app, ví dụ `/warehouse/today`.
    pub fn path(self) -> String {
        format!("{}{}", self.base, self.landing.trim_start_matches('/'))
    }

    /// Đường dẫn tuyệt đối của một màn trong app, ví dụ `path_of("/inventory")`.
    pub fn path_of(self, inner: &str) -> String {
        format!("{}{}", self.base, inner.trim_start_matches('/'))
    }

    pub fn admits(self, role: Role) -> bool {
        if self.roles.contains(&role) {
            return true;
        }
        // Quản trị tenant vào mọi app **nhóm nhân viên** (staff), nhưng không
        // vào cổng khách hàng, app tài xế hay nền tảng — đó là danh tính khác.
        role == Role::TenantAdmin && crate::group_of_app(self.id) == crate::PortalGroup::Staff
    }
}

pub const PLATFORM: &str = "platform";

pub const APPS: &[AppDef] = &[
    AppDef {
        id: "oms",
        label: "Quản trị đơn",
        description: "Đơn hàng, khách hàng, người dùng và cấu hình tenant.",
        base: "/ops/",
        landing: "/dashboard",
        roles: &[Role::TenantAdmin, Role::TenantUser],
        owns: &[
            Resource::Order,
            Resource::ReturnRequest,
            Resource::Client,
            Resource::User,
            Resource::Role,
            Resource::ApiKey,
            Resource::Setting,
            Resource::AuditLog,
            Resource::Notification,
        ],
    },
    AppDef {
        id: "wms",
        label: "Kho vận hành",
        description: "Nhận, cất, soạn, kiểm kê, ca và thiết bị.",
        base: "/warehouse/",
        landing: "/today",
        roles: &[Role::WarehouseManager, Role::WarehouseStaff],
        owns: &[
            Resource::Stock,
            Resource::Product,
            Resource::Warehouse,
            Resource::Location,
            Resource::CycleCount,
            Resource::Task,
            Resource::Wave,
            Resource::Shift,
            Resource::Equipment,
        ],
    },
    AppDef {
        id: "pack",
        label: "Trạm đóng gói",
        description: "Quét mã đối chiếu, đóng kiện và nhật ký.",
        base: "/pack/",
        landing: "/dashboard",
        roles: &[Role::WarehouseManager, Role::WarehouseStaff],
        owns: &[Resource::PackLog],
    },
    AppDef {
        id: "tms",
        label: "Điều phối",
        description: "Gán đơn, lập chuyến, đội xe, bản đồ và SOS.",
        base: "/logistics/",
        landing: "/dashboard",
        roles: &[Role::LogisticsManager],
        owns: &[
            Resource::Trip,
            Resource::TripStop,
            Resource::Vehicle,
            Resource::Driver,
            Resource::Geofence,
            Resource::GpsPoint,
            Resource::Sos,
        ],
    },
    AppDef {
        id: "fin",
        label: "Kế toán",
        description: "Đối soát COD, chi phí chuyến, hoá đơn và báo cáo.",
        base: "/accounting/",
        landing: "/dashboard",
        roles: &[Role::Accountant],
        owns: &[
            Resource::Cod,
            Resource::Remittance,
            Resource::Invoice,
            Resource::Payout,
            Resource::Expense,
        ],
    },
    AppDef {
        id: "customer",
        label: "Cổng khách hàng",
        description: "Đơn của doanh nghiệp, hoá đơn, trả hàng và webhook.",
        base: "/client/",
        landing: "/dashboard",
        roles: &[Role::CustomerClient],
        owns: &[Resource::Webhook],
    },
    AppDef {
        id: PLATFORM,
        label: "Nền tảng",
        description: "Tenant, gói dịch vụ và doanh thu nền tảng.",
        base: "/admin/",
        landing: "/dashboard",
        roles: &[Role::SuperAdmin],
        owns: &[Resource::Tenant, Resource::Plan, Resource::PlatformInvoice],
    },
    AppDef {
        id: "driver",
        label: "Ứng dụng tài xế",
        description: "Chuyến, chứng từ giao hàng, GPS, COD và SOS.",
        base: "/driver/",
        landing: "/",
        roles: &[Role::Driver],
        owns: &[Resource::Pod],
    },
];

/// Một app trong token — đủ để FE dựng app switcher và chuyển hướng.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppRef {
    pub id: String,
    pub label: String,
    pub path: String,
}

impl From<&AppDef> for AppRef {
    fn from(def: &AppDef) -> Self {
        Self {
            id: def.id.to_string(),
            label: def.label.to_string(),
            path: def.path(),
        }
    }
}

pub fn app_by_id(id: &str) -> Option<&'static AppDef> {
    APPS.iter().find(|app| app.id == id)
}

/// App của một tài khoản, tính từ **toàn bộ** vai trò đã gán.
///
/// Thứ tự theo `APPS` nên launcher và app switcher ổn định giữa các lần đăng
/// nhập; không phụ thuộc thứ tự role trong DB.
pub fn apps_for_roles(role_names: &[String]) -> Vec<&'static AppDef> {
    let roles: Vec<Role> = role_names
        .iter()
        .filter_map(|name| Role::from_claim(name))
        .collect();

    APPS.iter()
        .filter(|app| roles.iter().any(|role| app.admits(*role)))
        .collect()
}

/// App mặc định để chuyển hướng sau đăng nhập: app đầu tiên trong danh sách.
pub fn landing_for_roles(role_names: &[String]) -> Option<&'static AppDef> {
    apps_for_roles(role_names).into_iter().next()
}

/// App nào sở hữu một thực thể. `None` nghĩa là chưa khai — test sẽ bắt.
pub fn owner_of(resource: Resource) -> Option<&'static AppDef> {
    APPS.iter().find(|app| app.owns.contains(&resource))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn roles_of(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn every_role_enters_at_least_one_app() {
        for role in Role::ALL {
            let entered = APPS
                .iter()
                .filter(|app| app.admits(role))
                .collect::<Vec<_>>();
            assert!(
                !entered.is_empty(),
                "vai trò {role:?} không vào được app nào"
            );
        }
    }

    #[test]
    fn every_app_has_a_unique_id_and_base() {
        let ids: BTreeSet<&str> = APPS.iter().map(|app| app.id).collect();
        let bases: BTreeSet<&str> = APPS.iter().map(|app| app.base).collect();
        assert_eq!(ids.len(), APPS.len(), "app id bị trùng");
        assert_eq!(bases.len(), APPS.len(), "base bị trùng");
    }

    #[test]
    fn every_resource_has_exactly_one_owner() {
        for resource in Resource::ALL {
            let owners = APPS
                .iter()
                .filter(|app| app.owns.contains(&resource))
                .collect::<Vec<_>>();
            assert_eq!(
                owners.len(),
                1,
                "thực thể {} phải có đúng một app sở hữu, đang là {:?}",
                resource.as_str(),
                owners.iter().map(|app| app.id).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn app_bases_match_edge_nginx() {
        let conf = include_str!("../../../../../deploy/edge/nginx.conf");
        for app in APPS {
            let location = format!("location {} ", app.base);
            assert!(
                conf.contains(&location),
                "app {} khai base {} nhưng edge nginx không có `{}`",
                app.id,
                app.base,
                location.trim()
            );
        }
    }

    #[test]
    fn landing_paths_are_inside_their_base() {
        for app in APPS {
            let path = app.path();
            assert!(
                path.starts_with(app.base),
                "landing của {} ra ngoài base: {path}",
                app.id
            );
            assert!(path.ends_with('/') || !path.ends_with("//"));
        }
    }

    #[test]
    fn tenant_admin_reaches_every_tenant_app_but_not_platform() {
        let apps = apps_for_roles(&roles_of(&["TENANT_ADMIN"]));
        let ids: Vec<&str> = apps.iter().map(|app| app.id).collect();

        assert!(ids.contains(&"oms"));
        assert!(ids.contains(&"wms"));
        assert!(ids.contains(&"tms"));
        assert!(ids.contains(&"fin"));
        assert!(!ids.contains(&PLATFORM));
    }

    #[test]
    fn single_role_gets_only_its_own_apps() {
        let wms = apps_for_roles(&roles_of(&["WAREHOUSE_STAFF"]));
        let ids: Vec<&str> = wms.iter().map(|app| app.id).collect();
        assert_eq!(ids, vec!["wms", "pack"]);

        let driver = apps_for_roles(&roles_of(&["DRIVER"]));
        assert_eq!(
            driver.iter().map(|app| app.id).collect::<Vec<_>>(),
            vec!["driver"]
        );

        let customer = apps_for_roles(&roles_of(&["CUSTOMER_CLIENT"]));
        assert_eq!(
            customer.iter().map(|app| app.id).collect::<Vec<_>>(),
            vec!["customer"]
        );
    }

    #[test]
    fn two_roles_combine_into_two_apps() {
        let apps = apps_for_roles(&roles_of(&["WAREHOUSE_MANAGER", "LOGISTICS_MANAGER"]));
        let ids: Vec<&str> = apps.iter().map(|app| app.id).collect();
        assert_eq!(ids, vec!["wms", "pack", "tms"]);
    }

    #[test]
    fn landing_is_the_first_app_in_registry_order() {
        let landing = landing_for_roles(&roles_of(&["ACCOUNTANT"])).map(|app| app.path());
        assert_eq!(landing.as_deref(), Some("/accounting/dashboard"));

        let landing = landing_for_roles(&roles_of(&["LOGISTICS_MANAGER"])).map(|app| app.path());
        assert_eq!(landing.as_deref(), Some("/logistics/dashboard"));

        assert!(landing_for_roles(&[]).is_none());
    }

    #[test]
    fn unknown_role_names_are_ignored() {
        let apps = apps_for_roles(&roles_of(&["KHONG_TON_TAI"]));
        assert!(apps.is_empty());
    }

    #[test]
    fn app_ref_carries_absolute_path() {
        let wms = app_by_id("wms").expect("wms có trong registry");
        let reference = AppRef::from(wms);
        assert_eq!(reference.id, "wms");
        assert_eq!(reference.path, "/warehouse/today");
        assert_eq!(wms.path_of("/inventory"), "/warehouse/inventory");
        assert_eq!(
            wms.path_of("inventory/stock-alerts"),
            "/warehouse/inventory/stock-alerts"
        );
    }
}
