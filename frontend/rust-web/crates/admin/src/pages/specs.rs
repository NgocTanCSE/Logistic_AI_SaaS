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

//! Bảng cấu hình trang Super Admin.

use shell::resource::{Cell, ColumnDef, Presentation};

use crate::pages::generic::Spec;

/// Cách trình bày danh sách theo đường dẫn — chọn một lần cho cả sổ, không
/// phải khai lại `presentation` trong mỗi literal `ListSpec`. Các trang admin
/// đều là bảng sổ nhiều cột nên mặc định `Table`.
pub fn presentation_for(path: &str) -> Presentation {
    match path {
        "/admin/shipments" => Presentation::Table,
        _ => Presentation::Table,
    }
}

fn list(spec: ListSpec) -> Spec {
    Spec::List(spec)
}
fn object(spec: ObjectSpec) -> Spec {
    Spec::Object(spec)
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

pub fn spec_for(path: &str) -> Option<Spec> {
    Some(match path {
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
                ("unpaidAmount", "Tiền chưa thu"),
                ("revenue", "Tổng phát hành"),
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
