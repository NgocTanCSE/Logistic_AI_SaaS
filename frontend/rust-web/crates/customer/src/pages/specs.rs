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

//! Bảng cấu hình trang Customer Portal.
//!
//! Khác tenant ở chỗ mọi endpoint đều bị backend giới hạn theo `clientId` của
//! tài khoản đăng nhập; FE không phải tự lọc.

use shell::{Cell, ColumnDef, Presentation};

use crate::pages::generic::Spec;

fn list(spec: ListSpec) -> Spec {
    Spec::List(spec)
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
    /// Cách trình bày danh sách; các trang này đều là bảng sổ nhiều cột.
    pub presentation: Presentation,
}

pub fn spec_for(path: &str) -> Option<Spec> {
    Some(match path {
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
                "NEW",
                "UNASSIGNED",
                "PENDING_PICKUP",
                "PICKING",
                "PACKED",
                "IN_TRANSIT",
                "OUT_FOR_DELIVERY",
                "DELIVERED",
                "FAILED",
                "RETURN_REQUESTED",
                "RETURNED",
                "CANCELLED",
            ],
            empty_title: "Chưa có đơn",
            empty_description: "Tạo đơn hoặc tải file CSV lên để bắt đầu.",
            presentation: Presentation::Table,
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
            presentation: Presentation::Table,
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
            presentation: Presentation::Table,
        }),
        "/client/returns" => list(ListSpec {
            eyebrow: "KHÁCH HÀNG · TRẢ HÀNG",
            title: "Trả hàng",
            description: "Yêu cầu trả hàng của doanh nghiệp.",
            endpoint: "/client/returns",
            columns: vec![
                ColumnDef::new("Mã trả", Cell::Mono("returnCode")),
                ColumnDef::new("Mã vận đơn", Cell::Mono("trackingCode")).compact(),
                ColumnDef::new("Loại", Cell::Code("returnType")).least(),
                ColumnDef::new("Trạng thái", Cell::Text("status")),
                ColumnDef::new("Tạo lúc", Cell::DateTime("createdAt")),
            ],
            status_key: Some("status"),
            status_options: vec![
                "PENDING",
                "APPROVED",
                "PICKUP_SCHEDULED",
                "PICKED_UP",
                "INSPECTED",
                "REFUNDED",
                "REJECTED",
                "CLOSED",
            ],
            empty_title: "Chưa có yêu cầu trả",
            empty_description: "Tạo yêu cầu trả cho đơn đã giao.",
            presentation: Presentation::Table,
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
            presentation: Presentation::Table,
        }),
        _ => return None,
    })
}
