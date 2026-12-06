//! Điều hướng ngang.
//!
//! Bố cục lấy từ ảnh tham chiếu (`tasks/design-language.md`): nav NGANG cao
//! 56px, không sidebar dọc. Mục đang chọn là **pill nền ink, chữ paper** —
//! không dùng teal, vì teal để dành cho link và chỉ số.

/// Một mục điều hướng.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NavItem {
    pub label: &'static str,
    pub href: &'static str,
}

/// Nhóm menu cấp 1. `children` rỗng nghĩa là mục lá, bấm là đi luôn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NavGroup {
    pub label: &'static str,
    pub href: &'static str,
    pub children: &'static [NavItem],
}

const ORDERS: &[NavItem] = &[
    NavItem {
        label: "Danh sách đơn",
        href: "/orders",
    },
    NavItem {
        label: "Dự báo nhu cầu",
        href: "/orders/forecast",
    },
    NavItem {
        label: "Định giá vận chuyển",
        href: "/orders/rate-estimation",
    },
];

const WAREHOUSE: &[NavItem] = &[
    NavItem {
        label: "Tồn kho",
        href: "/inventory",
    },
    NavItem {
        label: "Cất hàng thông minh",
        href: "/inventory/putaway",
    },
    NavItem {
        label: "Cảnh báo tồn kho",
        href: "/inventory/stock-alerts",
    },
    NavItem {
        label: "Khoá lạc quan",
        href: "/inventory/locking",
    },
    NavItem {
        label: "Kiểm kê định kỳ",
        href: "/inventory/cycle-count",
    },
    NavItem {
        label: "Phiếu điều chỉnh",
        href: "/inventory/adjustments",
    },
    NavItem {
        label: "Kho bãi",
        href: "/warehouses",
    },
];

const WMS: &[NavItem] = &[
    NavItem {
        label: "Tổng quan kho",
        href: "/wms",
    },
    NavItem {
        label: "Wave picking",
        href: "/wms/waves",
    },
    NavItem {
        label: "Tác vụ soạn hàng",
        href: "/wms/tasks",
    },
    NavItem {
        label: "Đóng gói",
        href: "/wms/packing",
    },
    NavItem {
        label: "Sản phẩm",
        href: "/wms/products",
    },
    NavItem {
        label: "Thiết bị",
        href: "/wms/equipment",
    },
];

const LOGISTICS: &[NavItem] = &[
    NavItem {
        label: "Control Tower",
        href: "/logistics/control-tower",
    },
    NavItem {
        label: "Tối ưu lộ trình",
        href: "/logistics/optimize",
    },
    NavItem {
        label: "Điều phối",
        href: "/logistics/dispatch",
    },
    NavItem {
        label: "Tài xế",
        href: "/drivers",
    },
    NavItem {
        label: "Phương tiện",
        href: "/logistics/vehicles",
    },
    NavItem {
        label: "Geofence",
        href: "/logistics/geofences",
    },
    NavItem {
        label: "Cảnh báo SOS",
        href: "/logistics/sos",
    },
    NavItem {
        label: "Trả hàng",
        href: "/logistics/returns",
    },
    NavItem {
        label: "Chi phí chuyến",
        href: "/logistics/expenses",
    },
    NavItem {
        label: "Báo cáo vận tải",
        href: "/logistics/reports",
    },
];

const FINANCE: &[NavItem] = &[
    NavItem {
        label: "Đối soát COD",
        href: "/finance/cod",
    },
    NavItem {
        label: "Hoá đơn",
        href: "/admin/billing",
    },
    NavItem {
        label: "Báo cáo doanh nghiệp",
        href: "/finance/reports",
    },
];

const ADMIN: &[NavItem] = &[
    NavItem {
        label: "Khách hàng",
        href: "/admin/clients",
    },
    NavItem {
        label: "AI Insights",
        href: "/admin/ai-insights",
    },
    NavItem {
        label: "Người dùng",
        href: "/users",
    },
    NavItem {
        label: "Phân quyền",
        href: "/roles",
    },
    NavItem {
        label: "API key",
        href: "/admin/api-keys",
    },
    NavItem {
        label: "Audit log",
        href: "/admin/audit-logs",
    },
    NavItem {
        label: "Chi nhánh",
        href: "/branches",
    },
    NavItem {
        label: "Cài đặt",
        href: "/settings",
    },
];

/// Menu cấp 1 của tenant portal, đúng thứ tự trong sidebar Next.
pub const TENANT_NAV: &[NavGroup] = &[
    NavGroup {
        label: "Tổng quan",
        href: "/dashboard",
        children: &[],
    },
    NavGroup {
        label: "Đơn hàng",
        href: "/orders",
        children: ORDERS,
    },
    NavGroup {
        label: "Kho",
        href: "/inventory",
        children: WAREHOUSE,
    },
    NavGroup {
        label: "WMS",
        href: "/wms",
        children: WMS,
    },
    NavGroup {
        label: "Vận tải",
        href: "/logistics/control-tower",
        children: LOGISTICS,
    },
    NavGroup {
        label: "Tài chính",
        href: "/finance/cod",
        children: FINANCE,
    },
    NavGroup {
        label: "Quản trị",
        href: "/settings",
        children: ADMIN,
    },
];

/// `path` có thuộc `href` không. Ranh giới segment để `/orders` không khớp
/// `/orders/forecast` khi tìm mục active.
pub fn is_active(path: &str, href: &str) -> bool {
    path == href || path.starts_with(&format!("{href}/"))
}

/// Mục cấp 1 đang active: khớp dài nhất, để `/orders/forecast` chọn "Đơn hàng"
/// chứ không phải một mục cha ngắn hơn.
pub fn active_group(path: &str) -> Option<&'static str> {
    let mut best: Option<(&'static str, usize)> = None;
    for group in TENANT_NAV {
        let candidates =
            std::iter::once(group.href).chain(group.children.iter().map(|item| item.href));
        for href in candidates {
            if is_active(path, href) {
                let score = href.len();
                if best.is_none_or(|(_, current)| score > current) {
                    best = Some((group.href, score));
                }
            }
        }
    }
    best.map(|(href, _)| href)
}

// ---------------------------------------------------------------------------
// Menu 3 portal còn lại
// ---------------------------------------------------------------------------

/// Menu phẳng: mỗi mục là một lá, không cần dropdown. Portal ít mục nên hiện
/// thẳng trên nav giúp một bấm là tới, không phải mở menu.
pub const CUSTOMER_NAV: &[NavGroup] = &[
    NavGroup {
        label: "Tổng quan",
        href: "/client/dashboard",
        children: &[],
    },
    NavGroup {
        label: "Đơn hàng",
        href: "/client/orders",
        children: &[],
    },
    NavGroup {
        label: "Tải đơn lên",
        href: "/client/orders/upload",
        children: &[],
    },
    NavGroup {
        label: "Tồn kho",
        href: "/client/inventory",
        children: &[],
    },
    NavGroup {
        label: "Hoá đơn",
        href: "/client/invoices",
        children: &[],
    },
    NavGroup {
        label: "Trả hàng",
        href: "/client/returns",
        children: &[],
    },
    NavGroup {
        label: "Webhook",
        href: "/client/webhooks",
        children: &[],
    },
    NavGroup {
        label: "Hồ sơ",
        href: "/client/profile",
        children: &[],
    },
];

pub const PACK_NAV: &[NavGroup] = &[
    NavGroup {
        label: "Đóng gói",
        href: "/pack",
        children: &[],
    },
    NavGroup {
        label: "Nhật ký",
        href: "/pack/logs",
        children: &[],
    },
];

pub const ADMIN_NAV: &[NavGroup] = &[
    NavGroup {
        label: "Dashboard",
        href: "/admin/dashboard",
        children: &[],
    },
    NavGroup {
        label: "Tenant",
        href: "/admin/tenants",
        children: &[],
    },
    NavGroup {
        label: "Billing",
        href: "/admin/billing",
        children: &[],
    },
    NavGroup {
        label: "Audit log",
        href: "/admin/audit-logs",
        children: &[],
    },
    NavGroup {
        label: "Đơn hàng",
        href: "/admin/orders",
        children: &[],
    },
    NavGroup {
        label: "Vận đơn",
        href: "/admin/shipments",
        children: &[],
    },
    NavGroup {
        label: "AI models",
        href: "/admin/ai-models",
        children: &[],
    },
    NavGroup {
        label: "Hồ sơ",
        href: "/admin/profile",
        children: &[],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_active_respects_segment_boundary() {
        assert!(is_active("/orders", "/orders"));
        assert!(is_active("/orders/forecast", "/orders"));
        assert!(!is_active("/ordersx", "/orders"));
        assert!(!is_active("/inventory", "/orders"));
    }

    #[test]
    fn active_group_picks_the_most_specific_parent() {
        assert_eq!(active_group("/orders/forecast"), Some("/orders"));
        assert_eq!(active_group("/orders"), Some("/orders"));
        assert_eq!(active_group("/wms/waves"), Some("/wms"));
        assert_eq!(active_group("/finance/cod"), Some("/finance/cod"));
        assert_eq!(active_group("/khong-ton-tai"), None);
    }

    #[test]
    fn active_group_covers_every_declared_route() {
        // Mọi href khai báo phải tự tìm thấy mình, nếu không menu sẽ mất
        // trạng thái active ở trang đó.
        for group in TENANT_NAV {
            assert!(active_group(group.href).is_some(), "{}", group.href);
            for item in group.children {
                assert!(active_group(item.href).is_some(), "{}", item.href);
            }
        }
    }

    #[test]
    fn nav_has_seven_top_level_groups() {
        assert_eq!(TENANT_NAV.len(), 7);
    }
}
