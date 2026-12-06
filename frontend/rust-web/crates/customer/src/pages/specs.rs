//! Bảng cấu hình trang Customer Portal.
//!
//! Khác tenant ở chỗ mọi endpoint đều bị backend giới hạn theo `clientId` của
//! tài khoản đăng nhập; FE không phải tự lọc.

use shell::{Cell, ColumnDef};

use crate::pages::generic::Spec;

fn list(spec: ListSpec) -> Spec {
    Spec::List(spec)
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

pub struct InfoSpec {
    pub eyebrow: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub note: &'static str,
}

pub fn spec_for(path: &str) -> Option<Spec> {
    Some(match path {
        "/client/dashboard" | "/client" => info(InfoSpec {
            eyebrow: "KHÁCH HÀNG",
            title: "Tổng quan",
            description: "Tình hình đơn hàng của doanh nghiệp.",
            note: "Dùng mục Đơn hàng và Hoá đơn để xem chi tiết. Dashboard tổng hợp theo khách chưa có route riêng trong hợp đồng /api/v1.",
        }),
        "/client/orders" => list(ListSpec {
            eyebrow: "KHÁCH HÀNG · ĐƠN HÀNG",
            title: "Đơn hàng",
            description: "Đơn của doanh nghiệp, mới nhất trước.",
            endpoint: "/client/orders?limit=100",
            columns: vec![
                ColumnDef::new("Mã vận đơn", Cell::Mono("trackingCode")),
                ColumnDef::new("Người nhận", Cell::Text("recipientName")),
                ColumnDef::new("SĐT", Cell::Mono("recipientPhone")).compact(),
                ColumnDef::new("COD", Cell::Currency("codAmount")),
                ColumnDef::new("Trạng thái", Cell::Text("status")),
                ColumnDef::new("Ngày tạo", Cell::DateTime("createdAt")).least(),
            ],
            status_key: Some("status"),
            status_options: vec![
                "NEW", "UNASSIGNED", "PENDING_PICKUP", "PICKING", "PACKED", "IN_TRANSIT",
                "OUT_FOR_DELIVERY", "DELIVERED", "FAILED", "RETURN_REQUESTED", "RETURNED",
                "CANCELLED",
            ],
            empty_title: "Chưa có đơn",
            empty_description: "Tạo đơn hoặc tải file CSV lên để bắt đầu.",
        }),
        "/client/orders/upload" => info(InfoSpec {
            eyebrow: "KHÁCH HÀNG · ĐƠN HÀNG",
            title: "Tải đơn lên",
            description: "Nhập nhiều đơn từ file CSV.",
            note: "Hợp đồng có POST /client/orders/bulk-upload. Bản Leptos chưa có form tải file; dùng API trực tiếp với CSV gồm recipientName, recipientPhone, recipientAddress, clientOrderRef, codAmount, shippingFee.",
        }),
        "/client/inventory" => list(ListSpec {
            eyebrow: "KHÁCH HÀNG · TỒN KHO",
            title: "Tồn kho",
            description: "SKU đang bán và số lượng còn lại.",
            endpoint: "/client/inventory",
            columns: vec![
                ColumnDef::new("SKU", Cell::Mono("sku")),
                ColumnDef::new("Tên", Cell::Text("name")),
                ColumnDef::new("Khả dụng", Cell::Number("availableQuantity")),
                ColumnDef::new("Khối lượng (kg)", Cell::Number("weightKg")).least(),
                ColumnDef::new("Thể tích (m³)", Cell::Number("volumeCbm")).least(),
            ],
            status_key: None,
            status_options: Vec::new(),
            empty_title: "Chưa có tồn kho",
            empty_description: "Tồn kho hiển thị sau khi kho nhận hàng.",
        }),
        "/client/invoices" => list(ListSpec {
            eyebrow: "KHÁCH HÀNG · HOÁ ĐƠN",
            title: "Hoá đơn",
            description: "Hoá đơn và thanh toán của doanh nghiệp.",
            endpoint: "/client/invoices",
            columns: vec![
                ColumnDef::new("Số hoá đơn", Cell::Mono("invoiceNumber")),
                ColumnDef::new("Số tiền", Cell::Currency("amount")),
                ColumnDef::new("Trạng thái", Cell::Text("status")),
                ColumnDef::new("Phát hành", Cell::Date("issuedAt")).compact(),
                ColumnDef::new("Hạn", Cell::Date("dueDate")).least(),
            ],
            status_key: Some("status"),
            status_options: vec!["PENDING", "PAID", "OVERDUE", "VOID"],
            empty_title: "Chưa có hoá đơn",
            empty_description: "Hoá đơn phát sinh theo chu kỳ dịch vụ.",
        }),
        "/client/returns" => list(ListSpec {
            eyebrow: "KHÁCH HÀNG · TRẢ HÀNG",
            title: "Trả hàng",
            description: "Yêu cầu trả hàng của doanh nghiệp.",
            endpoint: "/client/returns",
            columns: vec![
                ColumnDef::new("Mã trả", Cell::Mono("returnCode")),
                ColumnDef::new("Mã vận đơn", Cell::Mono("trackingCode")).compact(),
                ColumnDef::new("Loại", Cell::Text("returnType")).least(),
                ColumnDef::new("Trạng thái", Cell::Text("status")),
                ColumnDef::new("Tạo lúc", Cell::DateTime("createdAt")),
            ],
            status_key: Some("status"),
            status_options: vec![
                "PENDING", "APPROVED", "PICKUP_SCHEDULED", "PICKED_UP",
                "INSPECTED", "REFUNDED", "REJECTED", "CLOSED",
            ],
            empty_title: "Chưa có yêu cầu trả",
            empty_description: "Tạo yêu cầu trả cho đơn đã giao.",
        }),
        "/client/webhooks" => list(ListSpec {
            eyebrow: "KHÁCH HÀNG · TÍCH HỢP",
            title: "Webhook",
            description: "Điểm nhận sự kiện đơn hàng.",
            endpoint: "/client/webhooks",
            columns: vec![
                ColumnDef::new("URL", Cell::Mono("url")),
                ColumnDef::new("Sự kiện", Cell::Text("events")),
                ColumnDef::new("Kích hoạt", Cell::Bool("isActive")),
                ColumnDef::new("Tạo lúc", Cell::DateTime("createdAt")).least(),
            ],
            status_key: None,
            status_options: Vec::new(),
            empty_title: "Chưa có webhook",
            empty_description: "Đăng ký URL để nhận sự kiện đơn hàng.",
        }),
        "/client/profile" => info(InfoSpec {
            eyebrow: "KHÁCH HÀNG",
            title: "Hồ sơ",
            description: "Tài khoản khách hàng đang đăng nhập.",
            note: "Hồ sơ khách đọc từ token và bảng client_users. Route cập nhật hồ sơ khách chưa có trong hợp đồng /api/v1.",
        }),
        "/track" => info(InfoSpec {
            eyebrow: "TRA CỨU",
            title: "Tra cứu vận đơn",
            description: "Nhập mã vận đơn để xem hành trình.",
            note: "Dùng /track/{mã} hoặc API công khai GET /public/track/{mã}. Kết quả chỉ trả trạng thái và điểm đến đã che thông tin.",
        }),
        _ => return None,
    })
}
