//! Bảng cấu hình trang Super Admin.

use shell::{Cell, ColumnDef};

use crate::pages::generic::Spec;

fn list(spec: ListSpec) -> Spec {
    Spec::List(spec)
}
fn object(spec: ObjectSpec) -> Spec {
    Spec::Object(spec)
}
fn info(spec: InfoSpec) -> Spec {
    Spec::Info(spec)
}

pub struct ListSpec {
    pub eyebrow: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub endpoint: &'static str,
    pub columns: Vec<ColumnDef>,
    pub status_key: Option<&'static str>,
    pub status_options: Vec<&'static str>,
    pub empty_title: &'static str,
    pub empty_description: &'static str,
}

pub struct ObjectSpec {
    pub eyebrow: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub endpoint: &'static str,
    pub fields: Vec<(&'static str, &'static str)>,
}

pub struct InfoSpec {
    pub eyebrow: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub note: &'static str,
}

pub fn spec_for(path: &str) -> Option<Spec> {
    Some(match path {
        "/" | "/login" | "/tenant" => info(InfoSpec {
            eyebrow: "NỀN TẢNG",
            title: "SmartLogi Admin",
            description: "Quản trị nền tảng: tenant, gói dịch vụ và audit log.",
            note: "Đăng nhập bằng tài khoản super admin để vào dashboard. Portal này chạy ở schema public, không thuộc tenant nào.",
        }),
        "/admin/forgot-password" | "/admin/reset-password" => info(InfoSpec {
            eyebrow: "TÀI KHOẢN",
            title: "Đặt lại mật khẩu",
            description: "Khôi phục mật khẩu super admin.",
            note: "Backend đã có POST /admin/auth/forgot-password và /admin/auth/reset-password nhưng chưa nối dịch vụ gửi email.",
        }),
        "/admin/dashboard" => object(ObjectSpec {
            eyebrow: "NỀN TẢNG",
            title: "Dashboard",
            description: "Số tenant, đơn hàng và doanh thu toàn nền tảng.",
            endpoint: "/admin/dashboard/stats",
            fields: vec![
                ("tenants", "Tổng tenant"),
                ("activeTenants", "Tenant hoạt động"),
                ("pendingTenants", "Tenant chờ duyệt"),
                ("orders", "Đơn hàng"),
                ("deliveredOrders", "Đơn đã giao"),
                ("failedOrders", "Đơn thất bại"),
                ("vehicles", "Xe"),
                ("activeVehicles", "Xe đang dùng"),
                ("revenue", "Doanh thu"),
            ],
        }),
        "/admin/tenants" => list(ListSpec {
            eyebrow: "NỀN TẢNG · TENANT",
            title: "Tenant",
            description: "Danh sách khách hàng doanh nghiệp của nền tảng.",
            endpoint: "/admin/tenants?limit=100",
            columns: vec![
                ColumnDef::new("Tên", Cell::Text("name")),
                ColumnDef::new("Slug", Cell::Mono("slug")),
                ColumnDef::new("Schema", Cell::Mono("dbSchemaName")).compact(),
                ColumnDef::new("Gói", Cell::Text("planName")).compact(),
                ColumnDef::new("Người dùng", Cell::Number("maxUsers")).least(),
                ColumnDef::new("Trạng thái", Cell::Text("status")),
                ColumnDef::new("Tạo lúc", Cell::DateTime("createdAt")).least(),
            ],
            status_key: Some("status"),
            status_options: vec!["PENDING", "ACTIVE", "SUSPENDED", "INACTIVE"],
            empty_title: "Chưa có tenant",
            empty_description: "Tạo tenant đầu tiên để bắt đầu.",
        }),
        "/admin/billing" => object(ObjectSpec {
            eyebrow: "NỀN TẢNG · BILLING",
            title: "Billing",
            description: "Doanh thu, hoá đơn chưa thu và các gói đang bán.",
            endpoint: "/admin/billing",
            fields: vec![
                ("tenants", "Tổng tenant"),
                ("activeTenants", "Tenant hoạt động"),
                ("invoices", "Hoá đơn"),
                ("unpaidInvoices", "Hoá đơn chưa thu"),
                ("revenue", "Đã thu"),
            ],
        }),
        "/admin/audit-logs" => list(ListSpec {
            eyebrow: "NỀN TẢNG · NHẬT KÝ",
            title: "Audit log",
            description: "Thao tác trên toàn nền tảng.",
            endpoint: "/admin/audit-logs?limit=200",
            columns: vec![
                ColumnDef::new("Hành động", Cell::Mono("action")),
                ColumnDef::new("Đối tượng", Cell::Text("resourceType")),
                ColumnDef::new("Người thực hiện", Cell::Text("actorEmail")),
                ColumnDef::new("IP", Cell::Mono("ipAddress")).compact(),
                ColumnDef::new("Lúc", Cell::DateTime("createdAt")),
            ],
            status_key: None,
            status_options: Vec::new(),
            empty_title: "Chưa có nhật ký",
            empty_description: "Thao tác quản trị sẽ được ghi tự động.",
        }),
        "/admin/orders" => list(ListSpec {
            eyebrow: "NỀN TẢNG · ĐƠN HÀNG",
            title: "Đơn hàng",
            description: "Đơn hàng toàn nền tảng.",
            endpoint: "/orders?limit=200",
            columns: vec![
                ColumnDef::new("Mã vận đơn", Cell::Mono("trackingCode")),
                ColumnDef::new("Người nhận", Cell::Text("recipientName")),
                ColumnDef::new("COD", Cell::Currency("codAmount")),
                ColumnDef::new("Trạng thái", Cell::Text("status")),
                ColumnDef::new("Ngày tạo", Cell::DateTime("createdAt")).compact(),
            ],
            status_key: Some("status"),
            status_options: vec![
                "NEW", "UNASSIGNED", "PENDING_PICKUP", "PICKING", "PACKED", "IN_TRANSIT",
                "OUT_FOR_DELIVERY", "DELIVERED", "FAILED", "RETURN_REQUESTED", "RETURNED",
                "CANCELLED",
            ],
            empty_title: "Chưa có đơn",
            empty_description: "Đơn từ mọi tenant hiển thị ở đây.",
        }),
        "/admin/shipments" | "/admin/control-tower" => list(ListSpec {
            eyebrow: "NỀN TẢNG · VẬN TẢI",
            title: "Vận đơn",
            description: "Chuyến và tiến độ giao toàn nền tảng.",
            endpoint: "/logistics/shipments?limit=100",
            columns: vec![
                ColumnDef::new("Mã chuyến", Cell::Mono("trackingNumber")),
                ColumnDef::new("Tài xế", Cell::Text("driver")),
                ColumnDef::new("Xe", Cell::Mono("vehicle")).compact(),
                ColumnDef::new("Trạng thái", Cell::Text("status")),
                ColumnDef::new("Tiến độ", Cell::Number("progress")).least(),
            ],
            status_key: Some("status"),
            status_options: vec!["PLANNED", "DISPATCHED", "IN_PROGRESS", "COMPLETED", "CANCELLED"],
            empty_title: "Chưa có chuyến",
            empty_description: "Chuyến của mọi tenant hiển thị ở đây.",
        }),
        "/admin/pricing" => info(InfoSpec {
            eyebrow: "NỀN TẢNG · GÓI DỊCH VỤ",
            title: "Bảng giá",
            description: "Các gói đang bán và giới hạn theo gói.",
            note: "Hợp đồng /api/v1 có GET /admin/billing/plans nhưng bản Leptos chưa dựng bảng so sánh gói. Portal Next đang đọc dữ liệu mock.",
        }),
        "/admin/orders/new" => info(InfoSpec {
            eyebrow: "NỀN TẢNG · ĐƠN HÀNG",
            title: "Tạo đơn",
            description: "Tạo đơn mới cho khách của tenant.",
            note: "POST /orders đã có nhưng bắt buộc ít nhất một dòng hàng (items). Bản Leptos chưa dựng form chọn sản phẩm và số lượng, nên chưa mở màn hình này để tránh tạo đơn thiếu dòng hàng.",
        }),
        "/admin/orders/upload" => info(InfoSpec {
            eyebrow: "NỀN TẢNG · ĐƠN HÀNG",
            title: "Tải đơn lên",
            description: "Nhập nhiều đơn từ file CSV.",
            note: "POST /orders/bulk/upload nhận CSV. Bản Leptos chưa có form tải file nhị phân; Customer Portal đã có trang dán CSV tạo từng đơn qua POST /client/orders.",
        }),
        "/admin/ai-insights" => list(ListSpec {
            eyebrow: "NỀN TẢNG · AI",
            title: "AI insights",
            description: "Phản hồi của con người với dự đoán AI.",
            endpoint: "/logistics/ai/feedbacks",
            columns: vec![
                ColumnDef::new("Model", Cell::Mono("modelId")),
                ColumnDef::new("Đối tượng", Cell::Text("resourceType")),
                ColumnDef::new("AI dự đoán", Cell::Text("aiPrediction")).compact(),
                ColumnDef::new("Người sửa", Cell::Text("humanCorrected")),
                ColumnDef::new("Lúc", Cell::DateTime("createdAt")).least(),
            ],
            status_key: None,
            status_options: Vec::new(),
            empty_title: "Chưa có phản hồi",
            empty_description: "Phản hồi gửi từ portal sẽ xuất hiện ở đây.",
        }),
        "/admin/ai-models" => list(ListSpec {
            eyebrow: "NỀN TẢNG · AI",
            title: "AI models",
            description: "Mô hình và phiên bản đang dùng.",
            endpoint: "/ai/models",
            columns: vec![
                ColumnDef::new("Tên", Cell::Text("name")),
                ColumnDef::new("Phiên bản", Cell::Mono("version")),
                ColumnDef::new("Loại", Cell::Text("type")).compact(),
                ColumnDef::new("Độ chính xác", Cell::Number("accuracy")).compact(),
                ColumnDef::new("Hiện hành", Cell::Bool("isCurrent")),
                ColumnDef::new("Huấn luyện", Cell::DateTime("trainedAt")).least(),
            ],
            status_key: None,
            status_options: Vec::new(),
            empty_title: "Chưa có mô hình",
            empty_description: "Huấn luyện và đăng ký mô hình để dùng dự đoán.",
        }),
        "/admin/customer-support" | "/admin/driver-assistant" => info(InfoSpec {
            eyebrow: "NỀN TẢNG",
            title: "Trợ lý",
            description: "Kênh hỗ trợ khách hàng và tài xế.",
            note: "Chưa có route hợp đồng cho hội thoại hỗ trợ; portal Next đang dùng dữ liệu mock.",
        }),
        "/admin/managerial-insights" => object(ObjectSpec {
            eyebrow: "NỀN TẢNG · BÁO CÁO",
            title: "Báo cáo quản trị",
            description: "Đơn hàng theo tenant.",
            endpoint: "/admin/dashboard/logistics",
            fields: vec![("byTenant", "Đơn theo tenant")],
        }),
        "/admin/profile" => object(ObjectSpec {
            eyebrow: "NỀN TẢNG",
            title: "Hồ sơ",
            description: "Tài khoản super admin đang đăng nhập.",
            endpoint: "/admin/auth/profile",
            fields: vec![
                ("fullName", "Họ tên"),
                ("email", "Email"),
                ("status", "Trạng thái"),
            ],
        }),
        _ => return None,
    })
}
