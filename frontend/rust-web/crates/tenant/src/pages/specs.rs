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

//! Bảng cấu hình cho các trang tenant portal.
//!
//! Mỗi trang còn lại chỉ là một dòng trong bảng này: endpoint, cột, bộ lọc.
//! Component render nằm ở `pages/generic.rs`; nhờ vậy 50 trang không lặp lại
//! 4 trạng thái/phân trang/tìm kiếm.

use shell::resource::{Cell, ColumnDef, Presentation};

/// Cách render một trang.
pub enum Spec {
    /// Bảng danh sách có 4 trạng thái.
    List(ListSpec),
    /// Một object (dashboard/báo cáo) render thành các dòng nhãn–giá trị.
    Object(ObjectSpec),
}

pub struct ListSpec {
    pub eyebrow: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub endpoint: &'static str,
    pub columns: Vec<ColumnDef>,
    pub status_key: Option<&'static str>,
    pub status_options: &'static [&'static str],
    pub empty_title: &'static str,
    pub empty_description: &'static str,
}

pub struct ObjectSpec {
    pub eyebrow: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub endpoint: &'static str,
    pub fields: &'static [(&'static str, &'static str)],
}

/// Cách trình bày danh sách theo đường dẫn — chọn một lần cho cả sổ, không
/// phải khai lại `presentation` trong 30 literal `ListSpec`.
///
/// `Board` cho luồng có bước (wave soạn hàng theo trạng thái), `Rows` cho dữ
/// liệu ít cột đọc theo dòng (chuyến của tôi, thông báo), còn lại là bảng sổ.
pub fn presentation_for(path: &str) -> Presentation {
    match path {
        "/notifications" => Presentation::Rows,
        _ => Presentation::Table,
    }
}

fn list(spec: ListSpec) -> Spec {
    Spec::List(spec)
}

fn object(spec: ObjectSpec) -> Spec {
    Spec::Object(spec)
}

/// Cấu hình cho một path. `None` = chưa khai (router sẽ render `NotPorted`).
pub fn spec_for(path: &str) -> Option<Spec> {
    Some(match path {
        "/admin/billing" => object(ObjectSpec {
            eyebrow: "QUẢN TRỊ · GÓI DỊCH VỤ",
            title: "Gói dịch vụ",
            description: "Gói hiện tại và hoá đơn của tenant.",
            endpoint: "/tenant/billing/plan",
            fields: &[
                ("plan.name", "Tên gói"),
                ("plan.code", "Mã gói"),
                ("plan.priceMonthly", "Giá/tháng"),
                ("plan.maxUsers", "Số người dùng"),
            ],
        }),
        "/admin/clients" => list(ListSpec {
            eyebrow: "QUẢN TRỊ · KHÁCH HÀNG",
            title: "Khách hàng",
            description: "Danh sách khách hàng B2B và tài khoản.",
            endpoint: "/clients",
            columns: vec![
                ColumnDef::new("Tên khách hàng", Cell::Text("name")),
                ColumnDef::new("Tạo lúc", Cell::DateTime("createdAt")).compact(),
                ColumnDef::new("Cập nhật", Cell::DateTime("updatedAt")).least(),
            ],
            status_key: None,
            status_options: &[],
            empty_title: "Chưa có khách hàng",
            empty_description: "Tạo khách hàng để cấp tài khoản customer portal.",
        }),
        "/users" => list(ListSpec {
            eyebrow: "QUẢN TRỊ · NGƯỜI DÙNG",
            title: "Người dùng",
            description: "Tài khoản thuộc tenant và vai trò.",
            endpoint: "/tenant/users?limit=200",
            columns: vec![
                ColumnDef::new("Họ tên", Cell::Text("fullName")),
                ColumnDef::new("Email", Cell::Mono("email")),
                ColumnDef::new("SĐT", Cell::Mono("phone")).compact(),
                ColumnDef::new("Trạng thái", Cell::Text("status")),
                ColumnDef::new("Đăng nhập cuối", Cell::DateTime("lastLogin")).least(),
                ColumnDef::new("Tạo lúc", Cell::DateTime("createdAt")).least(),
            ],
            status_key: Some("status"),
            status_options: &["ACTIVE", "INACTIVE"],
            empty_title: "Chưa có người dùng",
            empty_description: "Mời người dùng để cấp quyền vào portal.",
        }),
        "/roles" => list(ListSpec {
            eyebrow: "QUẢN TRỊ · NGƯỜI DÙNG",
            title: "Vai trò",
            description: "Vai trò và số thành viên.",
            endpoint: "/tenant/roles?limit=200",
            columns: vec![
                ColumnDef::new("Tên vai trò", Cell::Text("name")),
                ColumnDef::new("Hệ thống", Cell::Bool("isSystemDefault")),
                ColumnDef::new("Thành viên", Cell::Number("_count.users")).compact(),
                ColumnDef::new("Tạo lúc", Cell::DateTime("createdAt")).least(),
            ],
            status_key: None,
            status_options: &[],
            empty_title: "Chưa có vai trò",
            empty_description: "Tạo vai trò để gán quyền theo nhóm.",
        }),
        "/admin/api-keys" => list(ListSpec {
            eyebrow: "QUẢN TRỊ · API",
            title: "API key",
            description: "Khoá truy cập API của tenant.",
            endpoint: "/api-keys",
            columns: vec![
                ColumnDef::new("Tên", Cell::Text("name")),
                ColumnDef::new("Tiền tố", Cell::Mono("prefix")),
                ColumnDef::new("Kích hoạt", Cell::Bool("isActive")),
                ColumnDef::new("Tạo lúc", Cell::DateTime("createdAt")).compact(),
                ColumnDef::new("Thu hồi", Cell::DateTime("revokedAt")).least(),
            ],
            status_key: None,
            status_options: &[],
            empty_title: "Chưa có API key",
            empty_description: "Tạo khoá để tích hợp hệ thống ngoài.",
        }),
        "/admin/audit-logs" => list(ListSpec {
            eyebrow: "QUẢN TRỊ · NHẬT KÝ",
            title: "Audit log",
            description: "Thao tác của người dùng trong tenant.",
            endpoint: "/tenant/audit-logs?limit=200",
            columns: vec![
                ColumnDef::new("Hành động", Cell::Mono("action")),
                ColumnDef::new("Đối tượng", Cell::Text("resourceType")),
                ColumnDef::new("Người thực hiện", Cell::Text("actorEmail")),
                ColumnDef::new("IP", Cell::Mono("ipAddress")).compact(),
                ColumnDef::new("Lúc", Cell::DateTime("createdAt")),
            ],
            status_key: None,
            status_options: &[],
            empty_title: "Chưa có nhật ký",
            empty_description: "Thao tác ghi sẽ được ghi nhật ký tự động.",
        }),
        "/branches" => list(ListSpec {
            eyebrow: "QUẢN TRỊ · CHI NHÁNH",
            title: "Chi nhánh",
            description: "Chi nhánh và kho trực thuộc.",
            endpoint: "/branches",
            columns: vec![
                ColumnDef::new("Mã", Cell::Mono("code")),
                ColumnDef::new("Tên", Cell::Text("name")),
                ColumnDef::new("Loại", Cell::Code("type")).compact(),
                ColumnDef::new("Địa chỉ", Cell::Text("address")).least(),
                ColumnDef::new("Trạng thái", Cell::Text("status")),
                ColumnDef::new("Tạo lúc", Cell::DateTime("createdAt")).least(),
            ],
            status_key: Some("status"),
            status_options: &["ACTIVE", "INACTIVE"],
            empty_title: "Chưa có chi nhánh",
            empty_description: "Tạo chi nhánh để gán kho và nhân sự.",
        }),
        "/notifications" => list(ListSpec {
            eyebrow: "HỆ THỐNG",
            title: "Thông báo",
            description: "Thông báo của tài khoản đang đăng nhập.",
            endpoint: "/notifications",
            columns: vec![
                ColumnDef::new("Tiêu đề", Cell::Text("title")),
                ColumnDef::new("Nội dung", Cell::Text("body")).compact(),
                ColumnDef::new("Kênh", Cell::Code("channel")).least(),
                ColumnDef::new("Đã đọc", Cell::Bool("isRead")),
                ColumnDef::new("Lúc", Cell::DateTime("createdAt")),
            ],
            status_key: None,
            status_options: &[],
            empty_title: "Không có thông báo",
            empty_description: "Thông báo mới sẽ xuất hiện ở đây.",
        }),
        "/profile" => object(ObjectSpec {
            eyebrow: "HỆ THỐNG",
            title: "Hồ sơ",
            description: "Thông tin tài khoản đang đăng nhập.",
            endpoint: "/tenant/auth/profile",
            fields: &[
                ("fullName", "Họ tên"),
                ("email", "Email"),
                ("phone", "Số điện thoại"),
                ("role", "Vai trò"),
                ("status", "Trạng thái"),
            ],
        }),
        "/settings" => object(ObjectSpec {
            eyebrow: "QUẢN TRỊ · CẤU HÌNH",
            title: "Cấu hình tenant",
            description: "Múi giờ, tiền tệ, chiến lược phân bổ và ngưỡng tồn.",
            endpoint: "/tenant/settings",
            fields: &[
                ("name", "Tên tenant"),
                ("timezone", "Múi giờ"),
                ("currency", "Tiền tệ"),
                ("locale", "Ngôn ngữ"),
                ("autoAllocateStrategy", "Chiến lược phân bổ"),
                ("codCutoffHour", "Giờ chốt COD"),
                ("lowStockThreshold", "Ngưỡng tồn thấp"),
            ],
        }),
        _ => return None,
    })
}
