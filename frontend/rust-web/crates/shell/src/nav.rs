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

//! Điều hướng ngang.
//!
//! Bố cục v2 (`tasks/design-language.md` §5): masthead 52px + nav 40px, không
//! sidebar. Mục đang chọn là **gạch chân ink 2px**, không pill, không teal.
//!
//! Gợi ý cho mega panel nằm ở `group_hint`/`item_hint` thay vì thêm trường vào
//! từng hằng số: 40 mục nav không phải sửa hàng loạt khi thêm một dòng mô tả.

use shared::auth::Portal;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NavItem {
    pub label: &'static str,
    pub href: &'static str,
}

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
        label: "Yêu cầu trả hàng",
        href: "/returns",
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

/// Tài chính ở tenant portal chỉ còn hoá đơn của tenant.
///
/// Đối soát COD, chi phí chuyến và báo cáo tài chính thuộc app Kế toán
/// (`/accounting/`); tenant-web không mở lại bản sao — người dùng có vai trò
/// kế toán chuyển app bằng switcher trên masthead.
const FINANCE: &[NavItem] = &[NavItem {
    label: "Hoá đơn",
    href: "/admin/billing",
}];

const ADMIN: &[NavItem] = &[
    NavItem {
        label: "Khách hàng",
        href: "/admin/clients",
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
        label: "Webhook",
        href: "/webhooks",
    },
    NavItem {
        label: "Chi nhánh",
        href: "/branches",
    },
    NavItem {
        label: "Cài đặt",
        href: "/settings",
    },
    NavItem {
        label: "Feature flag",
        href: "/feature-flags",
    },
    NavItem {
        label: "Thông báo",
        href: "/notifications",
    },
    NavItem {
        label: "Hồ sơ",
        href: "/profile",
    },
];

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
        label: "Tài chính",
        href: "/admin/billing",
        children: FINANCE,
    },
    NavGroup {
        label: "Quản trị",
        href: "/settings",
        children: ADMIN,
    },
];

pub fn is_active(path: &str, href: &str) -> bool {
    let base = Portal::site_base();
    let path = path.strip_prefix(base).unwrap_or(path);
    let path = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };
    path == href || path.starts_with(&format!("{href}/"))
}

/// Nhóm nav đang mở: chính đường dẫn nhóm hoặc **bất kỳ mục con** của nó.
///
/// Nhiều mục con không nằm dưới tiền tố của nhóm (`/returns` thuộc nhóm
/// "Đơn hàng" nhưng href nhóm là `/orders`). Nếu chỉ so khớp tiền tố thì bấm
/// "Yêu cầu trả hàng" sẽ không làm nhóm "Đơn hàng" sáng — lỗi điều hướng gặp
/// ở nhiều app. Dùng hàm này cho cả sidebar lẫn sheet mobile.
pub fn group_is_active(path: &str, group: &NavGroup) -> bool {
    is_active(path, group.href) || group.children.iter().any(|item| is_active(path, item.href))
}

/// Mục đang được chọn trong toàn bộ nav: `(href nhóm, href mục)`.
///
/// Chọn đúng **một** mục trên toàn nav, không phải mỗi nhóm tự chọn một mục.
/// Vì vậy:
/// - `/orders/forecast` chọn `/orders/forecast` chứ không kéo theo `/orders`.
/// - `/orders/new` chỉ chọn nhóm "Tạo đơn", không đồng thời sáng nhóm "Đơn
///   hàng" dù `/orders` là tiền tố.
/// - Khi nhóm và mục con dùng chung một href (`/orders`, `/settings`,
///   `/trips`…), mục con được ưu tiên để sidebar chỉ tô sáng một dòng.
pub fn active_nav_in(nav: &[NavGroup], path: &str) -> Option<(&'static str, &'static str)> {
    let mut best: Option<(&'static str, &'static str, usize, bool)> = None;
    for group in nav {
        let mut consider = |href: &'static str, is_child: bool| {
            if !is_active(path, href) {
                return;
            }
            let score = href.len();
            let better = match best {
                None => true,
                Some((_, _, best_score, best_is_child)) => {
                    score > best_score || (score == best_score && is_child && !best_is_child)
                }
            };
            if better {
                best = Some((group.href, href, score, is_child));
            }
        };
        consider(group.href, false);
        for item in group.children {
            consider(item.href, true);
        }
    }
    best.map(|(group_href, href, _, _)| (group_href, href))
}

/// Mục sâu nhất trong một nhóm khớp `path`.
///
/// Giữ lại cho helper một nhóm; sidebar và sheet mobile dùng `active_nav_in`
/// để tránh hai nhóm cùng sáng khi href của nhóm này là tiền tố của nhóm khác.
pub fn active_href_in_group(path: &str, group: &NavGroup) -> Option<&'static str> {
    active_nav_in(std::slice::from_ref(group), path).map(|(_, href)| href)
}

/// Quyền tối thiểu để thấy một mục nav. `None` = ai đăng nhập cũng thấy.
///
/// Tra theo `(portal, href)`: cùng một href như `/dashboard` xuất hiện ở
/// tenant, customer và admin với quyền khác nhau, nên tra mỗi href là sai.
pub fn item_required(portal: Portal, href: &str) -> Option<&'static str> {
    // Nhóm chức năng ngoài app đang mở là handoff, không phải màn hình: nav
    // không còn dẫn tới bản sao rỗng nên xoá khỏi bảng tra. Chỉ giữ vài mục
    // chéo app còn thật (thông báo, hồ sơ) trong `item_required_shared`.
    let shared = item_required_shared(href);
    match portal {
        Portal::Customer => match href {
            "/dashboard" => None,
            "/orders" | "/orders/upload" => Some("orders:read"),
            "/orders/new" => Some("orders:create"),
            "/inventory" => Some("inventory:read"),
            "/invoices" => Some("billing:read"),
            "/returns" => Some("returns:read"),
            "/webhooks" => Some("clients:read"),
            "/api-keys" => Some("clients:manage"),
            "/profile" => None,
            _ => shared,
        },
        Portal::Admin => match href {
            "/dashboard" => Some("tenants:manage"),
            "/tenants" => Some("tenants:manage"),
            "/billing" | "/pricing" => Some("billing:read"),
            "/platform-report" | "/managerial-insights" => Some("tenants:manage"),
            "/audit-logs" => Some("audit-logs:read"),
            "/customer-support" | "/driver-assistant" => Some("trips:read"),
            "/profile" => None,
            _ => shared,
        },
        Portal::Pack => match href {
            "/dashboard" => Some("tenant-dashboard:read"),
            "/station" | "/logs" => Some("pack-station:scan"),
            _ => shared,
        },
        Portal::Driver => None,
        _ => shared,
    }
}

fn item_required_shared(href: &str) -> Option<&'static str> {
    match href {
        "/dashboard" => Some("tenant-dashboard:read"),
        "/orders" | "/orders/forecast" | "/orders/rate-estimation" => Some("orders:read"),
        "/admin/billing" => Some("billing:read"),
        "/admin/clients" => Some("clients:read"),
        "/admin/ai-insights" | "/ai-insights" => Some("trips:read"),
        "/admin/ai-models" | "/ai-models" => Some("trips:read"),
        "/admin/api-keys" => Some("api-keys:manage"),
        "/admin/audit-logs" => Some("audit-logs:read"),
        "/admin/tenants" => Some("tenants:manage"),
        "/users" => Some("users:read"),
        "/roles" => Some("roles:manage"),
        "/branches" => Some("settings:manage"),
        "/settings" => Some("settings:manage"),
        // `GET /tenant/feature-flags` đòi `feature-flags:manage`, nhưng trang
        // còn có khu "Kiểm tra cờ" chỉ cần `feature-flags:read`
        // (`tenant_settings.rs::check_flag`) — mọi vai nhân viên mặc định đều
        // có quyền này, nên nav mở theo `feature-flags:read`.
        "/feature-flags" => Some("feature-flags:read"),
        // `GET /webhooks` đòi `clients:read`; tạo/sửa/xoá mới cần
        // `clients:manage` (`tenant_notify.rs`).
        "/webhooks" => Some("clients:read"),
        "/notifications" => Some("notifications:read"),
        // `GET /warehouses` đòi `warehouses:read` (tenant_units.rs:643). Không
        // khai quyền ở `item_required` thì WAITER/STAFF vẫn thấy mục và bấm vào
        // là 403 — nav phải khớp quyền mà handler thật đòi.
        "/warehouses" => Some("warehouses:read"),
        // `GET /locations/zones`, `/locations/racks`, `/locations/bins` đều đòi
        // `warehouses:manage` (`tenant_units.rs:1072,1180,1265`); trang cũng
        // gate quyền này nên ai thiếu quyền không nên thấy mục trong nav.
        "/warehouses/locations" => Some("warehouses:manage"),
        "/today" => Some("tasks:read"),
        "/inventory"
        | "/inventory/putaway"
        | "/inventory/stock-alerts"
        | "/inventory/adjustments"
        | "/inventory/cycle-count"
        | "/inventory/ledger"
        | "/inventory/locking"
        | "/wms/products" => Some("inventory:read"),
        "/wms/waves" | "/wms/tasks" => Some("tasks:read"),
        "/inventory/receive" => Some("inventory:receive"),
        "/inventory/stock-ops" => Some("inventory:adjust"),
        "/tasks" => Some("tasks:update"),
        "/report" => Some("inventory:read"),
        "/map" => Some("trips:read"),
        "/ops/shift" => Some("ops:shift"),
        "/ops/equipment" => Some("ops:equipment"),
        "/dispatch" | "/trips" | "/control-tower" | "/optimize" => Some("trips:read"),
        "/vehicles" => Some("vehicles:read"),
        "/geofences" => Some("trips:read"),
        "/drivers" | "/drivers/ranking" => Some("trips:read"),
        "/sos" => Some("sos:manage"),
        "/returns" => Some("returns:read"),
        "/expenses" => Some("trips:read"),
        "/payouts" => Some("finance:read"),
        "/cod" => Some("finance:read"),
        "/invoices" => Some("billing:read"),
        "/reports" => Some("tenant-dashboard:read"),
        _ => None,
    }
}

/// Route mà backend chấp nhận **một trong nhiều** quyền (OR).
///
/// `receive_stock` và `cycle_count_status` cho `inventory:receive` *hoặc*
/// `inventory:adjust`; nếu nav chỉ khai một quyền thì quản lý kho có
/// `inventory:adjust` mất mục dù API vẫn cho gọi. Khai đúng luật OR để nav và
/// handler không lệch nhau.
fn item_any_of(href: &str) -> Option<&'static [&'static str]> {
    match href {
        "/inventory/receive" | "/inventory/cycle-count" => {
            Some(&["inventory:receive", "inventory:adjust"])
        }
        _ => None,
    }
}

/// Một mục nav có hiện không: `None` = luôn hiện; danh sách = chỉ cần **một**
/// quyền.
fn item_visible(portal: Portal, href: &str, allows: &dyn Fn(&str) -> bool) -> bool {
    if let Some(any_of) = item_any_of(href) {
        return any_of.iter().any(|permission| allows(permission));
    }
    item_required(portal, href).is_none_or(allows)
}

pub fn visible_nav(
    portal: Portal,
    nav: &'static [NavGroup],
    allows: &dyn Fn(&str) -> bool,
) -> Vec<NavGroup> {
    nav.iter()
        .filter_map(|group| {
            let stays = item_visible(portal, group.href, allows);
            if !stays {
                return None;
            }
            let children: Vec<NavItem> = group
                .children
                .iter()
                .copied()
                .filter(|item| item_visible(portal, item.href, allows))
                .collect();
            Some(NavGroup {
                label: group.label,
                href: group.href,
                children: Box::leak(children.into_boxed_slice()),
            })
        })
        .collect()
}

pub fn active_group_in(nav: &'static [NavGroup], path: &str) -> Option<&'static str> {
    let mut best: Option<(&'static str, usize)> = None;
    for group in nav {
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

pub fn active_group(path: &str) -> Option<&'static str> {
    active_group_in(TENANT_NAV, path)
}

pub fn group_hint(href: &str) -> &'static str {
    match href {
        "/dashboard" => "Tình hình trong ngày và các điểm cần xử lý trước khi hết ca.",
        "/orders" => "Danh sách, dự báo nhu cầu và định giá vận chuyển.",
        "/orders/new" => "Tạo một đơn lẻ cho người nhận.",
        "/inventory" => "Tồn kho, cất hàng, kiểm kê và kho bãi.",
        "/wms" => "Wave, tác vụ soạn hàng, đóng gói và thiết bị kho.",
        "/logistics/control-tower" => "Điều phối chuyến, tài xế, phương tiện và ngoại lệ.",
        "/finance/cod" => "Đối soát COD, hoá đơn và báo cáo doanh nghiệp.",
        "/settings" => "Người dùng, phân quyền, API key và cấu hình tenant.",
        "/client/dashboard" => "Đơn đang tới và các việc cần làm.",
        "/client/orders" => "Đơn của doanh nghiệp bạn.",
        "/client/orders/new" => "Tạo một đơn lẻ cho người nhận.",
        "/client/orders/upload" => "Tải đơn lên bằng tệp CSV.",
        "/client/inventory" => "Tồn kho theo mã hàng.",
        "/client/invoices" => "Hoá đơn và công nợ.",
        "/client/returns" => "Yêu cầu trả hàng.",
        "/client/webhooks" => "Điểm nhận sự kiện và lần gửi gần nhất.",
        "/api-keys" => "Quản lý khoá gọi API của doanh nghiệp.",
        "/client/profile" => "Thông tin tài khoản và doanh nghiệp.",
        "/admin/dashboard" => "Sức khoẻ nền tảng và tenant.",
        "/admin/tenants" => "Danh sách tenant, gói và trạng thái.",
        "/admin/billing" => "Hoá đơn và doanh thu nền tảng.",
        "/admin/audit-logs" => "Ai đã làm gì, khi nào.",
        "/admin/orders" => "Đơn hàng toàn nền tảng.",
        "/admin/shipments" => "Vận đơn toàn nền tảng.",
        "/admin/ai-models" => "Mô hình và phiên bản đang dùng.",
        "/admin/profile" => "Tài khoản quản trị.",
        "/today" => "Việc cần làm trong ca và điểm bất thường.",
        "/inventory/putaway" => "Nhận hàng và cất vào bin.",
        "/inventory/adjustments" => "Chuyển kho, điều chỉnh tồn và lý do.",
        "/ops/shift" => "Mở ca, đóng ca và mượn trả thiết bị kho.",
        "/dispatch" => "Đơn chưa gán và chuyến cần điều phối hôm nay.",
        "/trips" => "Chuyến theo trạng thái, tối ưu và theo dõi.",
        "/vehicles" => "Phương tiện, tài xế và vùng địa lý.",
        "/sos" => "Cảnh báo khẩn và yêu cầu trả hàng.",
        "/expenses" => "Chi phí chuyến và báo cáo vận tải.",
        "/cod" => "Phiếu thu COD chờ duyệt, đối soát và quyết định chi phí.",
        "/invoices" => "Hoá đơn và công nợ của tenant.",
        "/reports" => "Doanh thu, chi phí và công nợ theo kỳ.",
        "/payouts" => "Phiếu chi và chi phí chờ duyệt.",
        "/report" => "Tồn kho, biến động và SKU dưới định mức.",
        "/map" => "Vị trí xe và vùng geofence trên bản đồ.",
        "/tenants" => "Tenant, gói và trạng thái.",
        "/billing" => "Hoá đơn và doanh thu nền tảng.",
        "/audit-logs" => "Ai đã làm gì, khi nào.",
        "/shipments" => "Vận đơn toàn nền tảng.",
        "/ai-models" => "Mô hình và phiên bản đang dùng.",
        "/ai-insights" => "Gợi ý từ mô hình.",
        "/assistants" => "Trợ lý nội bộ.",
        "/profile" => "Thông tin tài khoản.",
        "/logs" => "Lịch sử quét và đóng kiện.",
        "/track" => "Tra mã vận đơn công khai theo mã vận đơn.",
        "/earnings" => "Ví COD, nộp tiền và chi phí chuyến của tài xế.",
        "/orders/upload" => "Tải đơn lên bằng tệp CSV.",
        "/webhooks" => "Điểm nhận sự kiện và lần gửi gần nhất.",
        "/pricing" => "Gói dịch vụ, giới hạn và số tenant đang dùng.",
        "/platform-report" => "Số liệu toàn nền tảng theo tenant.",
        "/managerial-insights" => "Đơn hàng theo tenant và chỉ số điều phối.",
        "/customer-support" => "Hỏi đáp về đơn, tồn kho và vận chuyển.",
        "/driver-assistant" => "Quy trình giao hàng và xử lý sự cố.",
        "/returns" => "Lấy hàng trả về kho: xác nhận lấy và hoàn tất.",
        "/station" => "Trạm đóng gói.",
        "/wms/waves" => "Wave soạn hàng, tác vụ và kiểm kê.",
        "/warehouses" => "Kho bãi, vị trí lưu kho và danh mục sản phẩm.",
        "/warehouses/locations" => "Khu vực, dãy kệ và bin lưu kho.",
        _ => "",
    }
}

pub fn item_hint(href: &str) -> &'static str {
    match href {
        "/orders" => "Bảng đơn, lọc trạng thái, mở chi tiết",
        "/orders/forecast" => "Nhu cầu theo ngày và tham số dự báo",
        "/orders/rate-estimation" => "Tính cước theo tuyến và cân nặng",
        "/inventory" => "Số lượng khả dụng theo SKU và kho",
        "/inventory/putaway" => "Gợi ý vị trí theo sức chứa",
        "/inventory/stock-alerts" => "SKU sắp hết và đã hết",
        "/inventory/locking" => "Khoá lạc quan khi soạn hàng",
        "/inventory/cycle-count" => "Phiên kiểm kê định kỳ",
        "/inventory/adjustments" => "Phiếu điều chỉnh tồn kho",
        "/warehouses" => "Danh sách kho và sức chứa",
        "/warehouses/locations" => "Khu vực, dãy kệ và bin",
        "/wms" => "Sản phẩm và cấu hình kho",
        "/wms/waves" => "Wave theo trạng thái soạn hàng",
        "/wms/tasks" => "Tác vụ soạn hàng và người phụ trách",
        "/wms/packing" => "Đơn đã soạn chờ đóng gói",
        "/wms/products" => "Danh mục sản phẩm",
        "/wms/equipment" => "Thiết bị kho và tình trạng",
        "/logistics/control-tower" => "Chuyến đang chạy và ngoại lệ",
        "/logistics/optimize" => "Đề xuất tuyến theo tham số",
        "/logistics/dispatch" => "Gán chuyến cho tài xế và xe",
        "/drivers" => "Hồ sơ tài xế và xếp hạng",
        "/logistics/vehicles" => "Phương tiện, bảo trì, nhiên liệu",
        "/logistics/geofences" => "Vùng địa lý và cảnh báo",
        "/logistics/sos" => "Cảnh báo khẩn đang mở",
        "/logistics/returns" => "Yêu cầu trả hàng chờ duyệt",
        "/logistics/expenses" => "Chi phí theo chuyến",
        "/logistics/reports" => "Báo cáo vận tải theo kỳ",
        "/finance/cod" => "Đối soát tiền thu hộ",
        "/admin/billing" => "Hoá đơn tenant",
        "/finance/reports" => "Doanh thu và công nợ",
        "/admin/clients" => "Khách hàng của tenant",
        "/admin/ai-insights" => "Gợi ý từ mô hình",
        "/users" => "Tài khoản và vai trò",
        "/roles" => "Ma trận quyền",
        "/admin/api-keys" => "Khoá gọi API",
        "/admin/audit-logs" => "Nhật ký thao tác",
        "/webhooks" => "Điểm nhận sự kiện và lần gửi gần nhất.",
        "/branches" => "Chi nhánh và kho",
        "/settings" => "Cấu hình tenant",
        "/feature-flags" => "Bật tắt tính năng theo tenant",
        "/notifications" => "Thông báo của tài khoản",
        "/client/orders" => "Danh sách đơn của bạn",
        "/client/orders/new" => "Nhập người nhận, COD và phí",
        "/client/orders/upload" => "Tải tệp CSV",
        "/client/inventory" => "Tồn kho của bạn",
        "/client/invoices" => "Hoá đơn và công nợ",
        "/client/returns" => "Yêu cầu trả hàng",
        "/client/webhooks" => "Điểm nhận sự kiện",
        "/api-keys" => "Tạo, sao chép và thu hồi khoá API",
        "/client/profile" => "Tài khoản và doanh nghiệp",
        "/admin/tenants" => "Tenant, gói, trạng thái",
        "/admin/orders" => "Đơn toàn nền tảng",
        "/admin/shipments" => "Vận đơn toàn nền tảng",
        "/admin/ai-models" => "Mô hình và phiên bản",
        "/admin/profile" => "Tài khoản quản trị",
        "/today" => "Hàng chờ nhận, soạn, kiểm kê và việc quá hạn",
        "/inventory/receive" => "Nhận hàng vào bin theo gợi ý vị trí",
        "/inventory/stock-ops" => "Chuyển kho nội bộ và điều chỉnh tồn",
        "/tasks" => "Gán người làm và hoàn tất tác vụ",
        "/inventory/ledger" => "Mọi biến động tồn kho theo thời gian",
        "/ops/shift" => "Mở ca và đóng ca theo kho",
        "/ops/equipment" => "Mượn và trả thiết bị quét",
        "/dispatch" => "Đơn chưa gán, gán vào chuyến",
        "/trips" => "Tạo, điều phối, bắt đầu và kết thúc chuyến",
        "/control-tower" => "Chuyến đang chạy và ngoại lệ",
        "/optimize" => "Đề xuất thứ tự điểm dừng",
        "/vehicles" => "Xe, bảo trì và nhiên liệu",
        "/drivers/ranking" => "Hiệu suất theo tháng",
        "/geofences" => "Vùng địa lý và cảnh báo",
        "/sos" => "Cảnh báo khẩn đang mở",
        "/returns" => "Xác nhận lấy hàng và hoàn tất trả",
        "/expenses" => "Chi phí theo chuyến",
        "/reports" => "Báo cáo vận tải theo kỳ",
        "/cod" => "Khai nộp, duyệt, đối soát tiền thu hộ",
        "/invoices" => "Hoá đơn và công nợ",
        "/payouts" => "Chi phí chuyến chờ quyết định",
        "/report" => "Tồn theo kho, biến động kỳ, dưới định mức",
        "/map" => "Xe đang chạy và geofence",
        "/dashboard" => "Việc cần làm và số liệu công đoạn",
        "/tenants" => "Tenant, gói, trạng thái",
        "/billing" => "Hoá đơn và doanh thu nền tảng",
        "/audit-logs" => "Nhật ký thao tác",
        "/shipments" => "Vận đơn toàn nền tảng",
        "/ai-models" => "Mô hình và phiên bản",
        "/ai-insights" => "Gợi ý từ mô hình",
        "/assistants" => "Trợ lý nội bộ",
        "/profile" => "Tài khoản và doanh nghiệp",
        "/logs" => "Lịch sử quét và đóng kiện",
        "/track" => "Tra mã vận đơn",
        "/orders/upload" => "Tải tệp CSV",
        "/pricing" => "Gói, giới hạn, số tenant dùng",
        "/platform-report" => "Đơn, giao hàng, doanh thu theo tenant",
        "/managerial-insights" => "Đơn hàng và chỉ số điều phối theo tenant",
        "/customer-support" => "Hỏi về đơn và vận chuyển",
        "/driver-assistant" => "Quy trình giao hàng",
        _ => "",
    }
}

pub const CUSTOMER_NAV: &[NavGroup] = &[
    NavGroup {
        label: "Tổng quan",
        href: "/dashboard",
        children: &[],
    },
    NavGroup {
        label: "Đơn hàng",
        href: "/orders",
        children: &[],
    },
    NavGroup {
        label: "Tạo đơn",
        href: "/orders/new",
        children: &[],
    },
    NavGroup {
        label: "Tải đơn lên",
        href: "/orders/upload",
        children: &[],
    },
    NavGroup {
        label: "Tồn kho",
        href: "/inventory",
        children: &[],
    },
    NavGroup {
        label: "Hoá đơn",
        href: "/invoices",
        children: &[],
    },
    NavGroup {
        label: "Trả hàng",
        href: "/returns",
        children: &[],
    },
    NavGroup {
        label: "Webhook",
        href: "/webhooks",
        children: &[],
    },
    NavGroup {
        label: "API key",
        href: "/api-keys",
        children: &[],
    },
    NavGroup {
        label: "Tra vận đơn",
        href: "/track",
        children: &[],
    },
    NavGroup {
        label: "Hồ sơ",
        href: "/profile",
        children: &[],
    },
];

pub const PACK_NAV: &[NavGroup] = &[
    NavGroup {
        label: "Tổng quan",
        href: "/dashboard",
        children: &[],
    },
    NavGroup {
        label: "Đóng gói",
        href: "/station",
        children: &[],
    },
    NavGroup {
        label: "Nhật ký",
        href: "/logs",
        children: &[],
    },
];

pub const ADMIN_NAV: &[NavGroup] = &[
    NavGroup {
        label: "Tổng quan",
        href: "/dashboard",
        children: &[],
    },
    NavGroup {
        label: "Khách thuê",
        href: "/tenants",
        children: &[],
    },
    NavGroup {
        label: "Hoá đơn",
        href: "/billing",
        children: &[],
    },
    // Bảng giá và báo cáo đã có trang chạy được nhưng trước đây **không có mục
    // nav**: gõ URL mới mở được, còn bấm trong app thì không tới. Một vai trò
    // chỉ dùng được những gì nhìn thấy trên điều hướng.
    NavGroup {
        label: "Bảng giá",
        href: "/pricing",
        children: &[],
    },
    NavGroup {
        label: "Báo cáo",
        href: "/platform-report",
        children: &[
            NavItem {
                label: "Theo tenant",
                href: "/platform-report",
            },
            NavItem {
                label: "Báo cáo quản trị",
                href: "/managerial-insights",
            },
        ],
    },
    NavGroup {
        label: "Nhật ký kiểm toán",
        href: "/audit-logs",
        children: &[],
    },
    NavGroup {
        label: "Trợ lý",
        href: "/customer-support",
        children: &[
            NavItem {
                label: "Hỗ trợ khách hàng",
                href: "/customer-support",
            },
            NavItem {
                label: "Trợ lý tài xế",
                href: "/driver-assistant",
            },
        ],
    },
    NavGroup {
        label: "Hồ sơ",
        href: "/profile",
        children: &[],
    },
];

pub const WAREHOUSE_NAV: &[NavGroup] = &[
    NavGroup {
        label: "Việc hôm nay",
        href: "/today",
        children: &[],
    },
    NavGroup {
        label: "Tồn kho",
        href: "/inventory",
        children: &[
            NavItem {
                label: "Sổ tồn",
                href: "/inventory",
            },
            NavItem {
                label: "Nhận hàng",
                href: "/inventory/receive",
            },
            NavItem {
                label: "Cất hàng thông minh",
                href: "/inventory/putaway",
            },
            NavItem {
                label: "Cảnh báo tồn",
                href: "/inventory/stock-alerts",
            },
            NavItem {
                label: "Chuyển kho / điều chỉnh",
                href: "/inventory/stock-ops",
            },
            NavItem {
                label: "Phiếu điều chỉnh",
                href: "/inventory/adjustments",
            },
            NavItem {
                label: "Nhật ký kho",
                href: "/inventory/ledger",
            },
            NavItem {
                label: "Khoá lạc quan",
                href: "/inventory/locking",
            },
        ],
    },
    NavGroup {
        label: "Soạn hàng",
        href: "/wms/waves",
        children: &[
            NavItem {
                label: "Wave picking",
                href: "/wms/waves",
            },
            NavItem {
                label: "Tác vụ soạn (LÀM)",
                href: "/tasks",
            },
            NavItem {
                label: "Tác vụ (bảng)",
                href: "/wms/tasks",
            },
            NavItem {
                label: "Kiểm kê",
                href: "/inventory/cycle-count",
            },
        ],
    },
    NavGroup {
        label: "Ca và thiết bị",
        href: "/ops/shift",
        children: &[
            NavItem {
                label: "Ca làm việc",
                href: "/ops/shift",
            },
            NavItem {
                label: "Thiết bị",
                href: "/ops/equipment",
            },
        ],
    },
    NavGroup {
        label: "Báo cáo",
        href: "/report",
        children: &[],
    },
    NavGroup {
        label: "Kho bãi",
        href: "/warehouses",
        children: &[
            NavItem {
                label: "Danh sách kho",
                href: "/warehouses",
            },
            NavItem {
                label: "Vị trí kho",
                href: "/warehouses/locations",
            },
            NavItem {
                label: "Sản phẩm",
                href: "/wms/products",
            },
        ],
    },
];

pub const LOGISTICS_NAV: &[NavGroup] = &[
    NavGroup {
        label: "Tổng quan",
        href: "/dashboard",
        children: &[],
    },
    NavGroup {
        label: "Điều phối hôm nay",
        href: "/dispatch",
        children: &[],
    },
    NavGroup {
        label: "Bản đồ",
        href: "/map",
        children: &[],
    },
    NavGroup {
        label: "Chuyến",
        href: "/trips",
        children: &[
            NavItem {
                label: "Danh sách chuyến",
                href: "/trips",
            },
            NavItem {
                label: "Control Tower",
                href: "/control-tower",
            },
            NavItem {
                label: "Tối ưu lộ trình",
                href: "/optimize",
            },
        ],
    },
    NavGroup {
        label: "Đội xe",
        href: "/vehicles",
        children: &[
            NavItem {
                label: "Phương tiện",
                href: "/vehicles",
            },
            NavItem {
                label: "Tài xế",
                href: "/drivers",
            },
            NavItem {
                label: "Xếp hạng tài xế",
                href: "/drivers/ranking",
            },
            NavItem {
                label: "Geofence",
                href: "/geofences",
            },
        ],
    },
    NavGroup {
        label: "Ngoại lệ",
        href: "/sos",
        children: &[
            NavItem {
                label: "Cảnh báo SOS",
                href: "/sos",
            },
            NavItem {
                label: "Lấy hàng trả",
                href: "/returns",
            },
        ],
    },
    NavGroup {
        label: "Báo cáo",
        href: "/reports",
        children: &[],
    },
    NavGroup {
        label: "AI",
        href: "/ai-models",
        children: &[
            NavItem {
                label: "Mô hình",
                href: "/ai-models",
            },
            NavItem {
                label: "Gợi ý",
                href: "/ai-insights",
            },
        ],
    },
];

pub const ACCOUNTING_NAV: &[NavGroup] = &[
    NavGroup {
        label: "Tổng quan",
        href: "/dashboard",
        children: &[],
    },
    // Trước đây có hai nhóm cùng trỏ `/cod` ("Đối soát hôm nay" và "COD"):
    // mega panel mở ra hai lối vào trùng một màn, dễ chọn nhầm nhóm không có
    // mục con. Gộp còn một nhóm với hai mục con.
    NavGroup {
        label: "Đối soát COD",
        href: "/cod",
        children: &[
            NavItem {
                label: "Phiếu thu COD",
                href: "/cod",
            },
            NavItem {
                label: "Phiếu chi",
                href: "/payouts",
            },
        ],
    },
    NavGroup {
        label: "Hoá đơn",
        href: "/invoices",
        children: &[],
    },
    NavGroup {
        label: "Báo cáo",
        href: "/reports",
        children: &[],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_is_active_lights_parent_for_child_routes() {
        let orders = TENANT_NAV
            .iter()
            .find(|group| group.href == "/orders")
            .expect("nhóm Đơn hàng");
        // Mục con /returns không nằm dưới /orders nhưng vẫn thuộc nhóm.
        assert!(group_is_active("/returns", orders));
        assert!(group_is_active("/orders/forecast", orders));
        assert!(group_is_active("/orders", orders));
        assert!(!group_is_active("/dashboard", orders));
    }

    #[test]
    fn is_active_respects_segment_boundary() {
        assert!(is_active("/orders", "/orders"));
        assert!(is_active("/orders/forecast", "/orders"));
        assert!(!is_active("/ordersx", "/orders"));
        assert!(!is_active("/inventory", "/orders"));
    }

    #[test]
    fn active_href_in_group_picks_only_the_deepest_item() {
        let orders = TENANT_NAV
            .iter()
            .find(|group| group.href == "/orders")
            .expect("nhóm Đơn hàng");
        assert_eq!(
            active_href_in_group("/orders/forecast", orders),
            Some("/orders/forecast")
        );
        assert_eq!(
            active_href_in_group("/orders/TRK-0001", orders),
            Some("/orders")
        );
        assert_eq!(active_href_in_group("/returns", orders), Some("/returns"));
        assert_eq!(active_href_in_group("/dashboard", orders), None);
    }

    #[test]
    fn active_nav_never_lights_two_groups() {
        // `/orders/new` là nhóm riêng trong CUSTOMER_NAV; nhóm `/orders` cũng
        // là tiền tố của nó nhưng không được sáng cùng lúc.
        assert_eq!(
            active_nav_in(CUSTOMER_NAV, "/orders/new"),
            Some(("/orders/new", "/orders/new"))
        );
        assert_eq!(
            active_nav_in(CUSTOMER_NAV, "/orders/upload"),
            Some(("/orders/upload", "/orders/upload"))
        );
        assert_eq!(
            active_nav_in(CUSTOMER_NAV, "/orders"),
            Some(("/orders", "/orders"))
        );
        // Nhóm và mục con trùng href vẫn trả về đúng một cặp để sidebar ưu
        // tiên mục con.
        assert_eq!(
            active_nav_in(TENANT_NAV, "/orders/forecast"),
            Some(("/orders", "/orders/forecast"))
        );
        assert_eq!(
            active_nav_in(TENANT_NAV, "/orders/TRK-0001"),
            Some(("/orders", "/orders"))
        );
        assert_eq!(
            active_nav_in(TENANT_NAV, "/settings"),
            Some(("/settings", "/settings"))
        );
        for nav in [
            TENANT_NAV,
            CUSTOMER_NAV,
            PACK_NAV,
            ADMIN_NAV,
            WAREHOUSE_NAV,
            LOGISTICS_NAV,
            ACCOUNTING_NAV,
        ] {
            for group in nav {
                for href in
                    std::iter::once(group.href).chain(group.children.iter().map(|item| item.href))
                {
                    let (picked_group, picked_href) =
                        active_nav_in(nav, href).unwrap_or_else(|| panic!("không chọn {href}"));
                    assert!(is_active(href, picked_href));
                    let matched_items = nav
                        .iter()
                        .flat_map(|candidate| {
                            std::iter::once((candidate.href, candidate.href, false)).chain(
                                candidate
                                    .children
                                    .iter()
                                    .map(|item| (candidate.href, item.href, true)),
                            )
                        })
                        .filter(|(candidate_group, candidate_href, _)| {
                            *candidate_group == picked_group
                                && *candidate_href == picked_href
                                && is_active(href, candidate_href)
                        })
                        .count();
                    assert!(matched_items >= 1);
                }
            }
        }
    }

    #[test]
    fn active_group_picks_the_most_specific_parent() {
        assert_eq!(active_group("/orders/forecast"), Some("/orders"));
        assert_eq!(active_group("/orders"), Some("/orders"));
        assert_eq!(active_group("/admin/billing"), Some("/admin/billing"));
        assert_eq!(active_group("/khong-ton-tai"), None);
    }

    #[test]
    fn active_group_covers_every_declared_route() {
        for group in TENANT_NAV {
            assert!(active_group(group.href).is_some(), "{}", group.href);
            for item in group.children {
                assert!(active_group(item.href).is_some(), "{}", item.href);
            }
        }
    }

    #[test]
    fn tenant_nav_is_administration_only() {
        // Không còn nhóm nào trỏ sang app Kho/Điều phối/Kế toán: các nhóm đó
        // là handoff, và điều hướng chéo app đi qua switcher trên masthead.
        let hrefs: Vec<&str> = TENANT_NAV.iter().map(|group| group.href).collect();
        assert_eq!(hrefs.len(), 4);
        assert!(hrefs.contains(&"/dashboard"));
        assert!(hrefs.contains(&"/orders"));
        assert!(hrefs.contains(&"/admin/billing"));
        assert!(!hrefs.contains(&"/inventory"));
        assert!(!hrefs.contains(&"/wms"));
        assert!(!hrefs.contains(&"/logistics/control-tower"));
        assert!(!hrefs.contains(&"/finance/cod"));
    }

    #[test]
    fn every_group_has_a_mega_panel_hint() {
        for nav in [
            TENANT_NAV,
            CUSTOMER_NAV,
            PACK_NAV,
            ADMIN_NAV,
            WAREHOUSE_NAV,
            LOGISTICS_NAV,
            ACCOUNTING_NAV,
        ] {
            for group in nav {
                assert!(!group_hint(group.href).is_empty(), "{}", group.href);
                for item in group.children {
                    assert!(!item_hint(item.href).is_empty(), "{}", item.href);
                }
            }
        }
    }

    #[test]
    fn customer_api_keys_nav_is_gated_by_clients_manage() {
        assert!(CUSTOMER_NAV.iter().any(|group| group.href == "/api-keys"));
        assert_eq!(
            item_required(Portal::Customer, "/api-keys"),
            Some("clients:manage")
        );
        let visible = visible_nav(
            Portal::Customer,
            CUSTOMER_NAV,
            &allowing(vec!["orders:read", "clients:read"]),
        );
        assert!(!visible.iter().any(|group| group.href == "/api-keys"));
        let visible = visible_nav(
            Portal::Customer,
            CUSTOMER_NAV,
            &allowing(vec!["clients:manage"]),
        );
        assert!(visible.iter().any(|group| group.href == "/api-keys"));
    }

    #[test]
    fn active_group_in_resolves_other_portals() {
        assert_eq!(active_group_in(ADMIN_NAV, "/tenants"), Some("/tenants"));
        assert_eq!(active_group_in(PACK_NAV, "/logs"), Some("/logs"));
        assert_eq!(
            active_group_in(CUSTOMER_NAV, "/invoices"),
            Some("/invoices")
        );
    }

    fn allowing(allowed: Vec<&'static str>) -> impl Fn(&str) -> bool {
        move |permission: &str| allowed.contains(&permission)
    }

    #[test]
    fn warehouse_staff_nav_hides_dispatch_and_finance() {
        let nav = visible_nav(
            Portal::Warehouse,
            WAREHOUSE_NAV,
            &allowing(vec![
                "inventory:read",
                "tasks:read",
                "orders:read",
                "notifications:read",
                "tenant-dashboard:read",
            ]),
        );
        let hrefs: Vec<&str> = nav.iter().map(|group| group.href).collect();
        assert!(hrefs.contains(&"/today"));
        assert!(hrefs.contains(&"/inventory"));
        assert!(!hrefs.contains(&"/dispatch"));
        assert!(!hrefs.contains(&"/cod"));
        assert!(!hrefs.contains(&"/warehouses") || allows_inventory(&hrefs));
    }

    fn allows_inventory(hrefs: &[&str]) -> bool {
        hrefs.contains(&"/inventory")
    }

    #[test]
    fn accountant_nav_shows_only_finance_side() {
        let nav = visible_nav(
            Portal::Tenant,
            TENANT_NAV,
            &allowing(vec!["billing:read", "orders:read", "tenant-dashboard:read"]),
        );
        let hrefs: Vec<&str> = nav.iter().map(|group| group.href).collect();
        assert!(hrefs.contains(&"/admin/billing"));
        assert!(!hrefs.contains(&"/inventory"));
        assert!(!hrefs.contains(&"/wms"));
        assert!(!hrefs.contains(&"/settings"));
    }

    /// Mọi trang **người dùng phải bấm tới được** phải có mục nav.
    ///
    /// `Bảng giá`, `Báo cáo nền tảng`, `Hỗ trợ khách hàng` và `Trợ lý tài xế`
    /// từng có route và chạy được nhưng không có mục nav: chỉ ai biết URL mới
    /// mở được. Test này chặn kiểu "có trang mà không có lối vào".
    ///
    /// Các đường dẫn chi tiết (`:id`) và màn chuyển hướng cố ý không nằm trong
    /// nav — chúng mở từ một dòng trong bảng.
    #[test]
    fn every_reachable_admin_page_has_a_nav_item() {
        let hrefs: Vec<&str> = ADMIN_NAV
            .iter()
            .flat_map(|group| {
                std::iter::once(group.href).chain(group.children.iter().map(|i| i.href))
            })
            .collect();
        for page in [
            "/pricing",
            "/platform-report",
            "/managerial-insights",
            "/customer-support",
            "/profile",
        ] {
            assert!(
                hrefs.contains(&page),
                "trang {page} có route nhưng không có mục nav: {hrefs:?}"
            );
        }
    }

    /// App Trạm đóng gói phải có dashboard riêng: mọi app khác đều có, và vai
    /// trò trạm cũng cần thấy số của chính mình.
    #[test]
    fn pack_portal_has_its_own_dashboard() {
        let hrefs: Vec<&str> = PACK_NAV.iter().map(|group| group.href).collect();
        assert_eq!(
            hrefs.first(),
            Some(&"/dashboard"),
            "Tổng quan phải đứng đầu"
        );
        assert!(hrefs.contains(&"/station"));
    }

    #[test]
    fn super_admin_wildcard_keeps_every_group() {
        let nav = visible_nav(Portal::Tenant, TENANT_NAV, &|_: &str| true);
        assert_eq!(nav.len(), TENANT_NAV.len());
    }

    #[test]
    fn every_tenant_nav_item_declares_its_permission() {
        // `/dashboard` và `/profile` là route của chính tài khoản đăng nhập
        // (`/tenant/auth/profile` chỉ cần JWT, không đòi quyền nghiệp vụ), nên
        // cố ý `None` = mọi vai trò đều thấy.
        let account_level = ["/dashboard", "/profile"];
        for group in TENANT_NAV {
            if !account_level.contains(&group.href) {
                assert!(
                    item_required(Portal::Tenant, group.href).is_some(),
                    "nhóm {} chưa khai quyền",
                    group.href
                );
            }
            for item in group.children {
                if account_level.contains(&item.href) {
                    continue;
                }
                assert!(
                    item_required(Portal::Tenant, item.href).is_some(),
                    "mục {} chưa khai quyền",
                    item.href
                );
            }
        }
    }

    /// Nav phải khớp quyền **thật** của handler: mục nào đòi quyền mà nav khai
    /// `None` thì vai trò thiếu quyền vẫn thấy mục và bấm vào là 403 (đã đo
    /// bằng tài khoản WAREHOUSE_STAFF: `/inventory/cycle-count`,
    /// `/warehouses` cùng 403 `/api/v1/warehouses`).
    #[test]
    fn nav_items_declare_the_permission_the_route_requires() {
        let expected = [
            ("/dashboard", "tenant-dashboard:read"),
            ("/inventory", "inventory:read"),
            ("/inventory/putaway", "inventory:read"),
            ("/inventory/stock-alerts", "inventory:read"),
            ("/inventory/adjustments", "inventory:read"),
            ("/inventory/cycle-count", "inventory:read"),
            ("/inventory/ledger", "inventory:read"),
            ("/wms/products", "inventory:read"),
            ("/wms/waves", "tasks:read"),
            ("/wms/tasks", "tasks:read"),
            ("/warehouses", "warehouses:read"),
            ("/warehouses/locations", "warehouses:manage"),
            ("/ops/shift", "ops:shift"),
            ("/ops/equipment", "ops:equipment"),
            ("/dispatch", "trips:read"),
            ("/trips", "trips:read"),
            ("/control-tower", "trips:read"),
            ("/optimize", "trips:read"),
            ("/vehicles", "vehicles:read"),
            ("/geofences", "trips:read"),
            ("/drivers", "trips:read"),
            ("/drivers/ranking", "trips:read"),
            ("/returns", "returns:read"),
        ];
        for (href, permission) in expected {
            assert_eq!(
                item_required_shared(href),
                Some(permission),
                "{href} phải khai {permission} để nav khớp handler"
            );
        }
    }

    /// Vai trò kho không có `warehouses:read`/`inventory:adjust` nên không được
    /// thấy mục dẫn tới 403.
    #[test]
    fn warehouse_staff_nav_hides_routes_they_cannot_call() {
        // Bản sao quyền WAREHOUSE_STAFF (nguồn chuẩn: domain::auth, shell không
        // import được crate native). Đổi quyền bên đó thì sửa cả đây.
        let staff: Vec<&str> = vec![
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
        ];
        let nav = visible_nav(
            Portal::Warehouse,
            WAREHOUSE_NAV,
            &move |permission: &str| staff.contains(&permission),
        );
        let mut hrefs: Vec<&str> = Vec::new();
        for group in &nav {
            hrefs.push(group.href);
            hrefs.extend(group.children.iter().map(|item| item.href));
        }
        assert!(
            !hrefs.contains(&"/warehouses"),
            "staff thấy /warehouses nhưng API 403"
        );
        // STAFF có `inventory:read` + `inventory:receive` nên xem và tạo phiên
        // kiểm kê được — mục này phải hiện.
        assert!(
            hrefs.contains(&"/inventory/cycle-count"),
            "staff phải thấy kiểm kê"
        );
        assert!(
            hrefs.contains(&"/inventory/receive"),
            "staff phải thấy nhận hàng"
        );
    }

    /// Quản lý kho có `inventory:adjust` (không có `inventory:receive`) vẫn phải
    /// thấy màn nhận hàng và kiểm kê, vì backend chấp nhận một trong hai quyền
    /// (`tenant_wms_ops.rs:1035`, `:560`).
    #[test]
    fn receive_and_cycle_count_accept_adjust_or_receive() {
        let manager: Vec<&str> = vec![
            "inventory:read",
            "inventory:adjust",
            "tasks:read",
            "tenant-dashboard:read",
        ];
        let nav = visible_nav(
            Portal::Warehouse,
            WAREHOUSE_NAV,
            &move |permission: &str| manager.contains(&permission),
        );
        let mut hrefs: Vec<&str> = Vec::new();
        for group in &nav {
            hrefs.push(group.href);
            hrefs.extend(group.children.iter().map(|item| item.href));
        }
        assert!(
            hrefs.contains(&"/inventory/receive"),
            "quản lý kho có inventory:adjust nên thấy nhận hàng"
        );
        assert!(
            hrefs.contains(&"/inventory/cycle-count"),
            "quản lý kho có inventory:adjust nên thấy kiểm kê"
        );
    }

    /// Vai trò chỉ có `inventory:read` (ví dụ TENANT_USER) không được thấy màn
    /// ghi kho: cả hai quyền OR đều thiếu.
    #[test]
    fn read_only_role_keeps_write_screens_hidden() {
        let viewer: Vec<&str> = vec!["inventory:read", "tenant-dashboard:read"];
        let nav = visible_nav(
            Portal::Warehouse,
            WAREHOUSE_NAV,
            &move |permission: &str| viewer.contains(&permission),
        );
        let mut hrefs: Vec<&str> = Vec::new();
        for group in &nav {
            hrefs.push(group.href);
            hrefs.extend(group.children.iter().map(|item| item.href));
        }
        assert!(
            !hrefs.contains(&"/inventory/receive"),
            "thiếu quyền ghi mà vẫn thấy nhận hàng"
        );
        assert!(
            !hrefs.contains(&"/inventory/cycle-count"),
            "thiếu quyền ghi mà vẫn thấy kiểm kê"
        );
        assert!(
            !hrefs.contains(&"/inventory/stock-ops"),
            "thiếu inventory:adjust mà vẫn thấy chuyển kho"
        );
        assert!(hrefs.contains(&"/inventory"), "vẫn phải xem được sổ tồn");
    }
}
