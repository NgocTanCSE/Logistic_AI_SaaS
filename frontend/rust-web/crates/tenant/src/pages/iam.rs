//! CRUD tenant IAM: người dùng, vai trò, chi nhánh.
//!
//! Danh sách vẫn dùng `ResourcePage` để giữ 4 trạng thái; phần ghi khai báo
//! `CrudConfig` và gọi đúng route backend:
//! `/tenant/users`, `/tenant/roles`, `/branches`.

use leptos::prelude::*;

use shared::auth::Portal;
use shell::{Cell, ColumnDef, CrudConfig, FormField, ResourcePage};

const USER_FIELDS: &[FormField] = &[
    FormField::text("Họ tên", "fullName", true, "Nguyễn Văn A"),
    FormField::text("Email", "email", true, "email@doanh nghiep.vn"),
    FormField::text("Số điện thoại", "phone", false, "09xx xxx xxx"),
    FormField::password("Mật khẩu tạm", "password"),
    FormField::select(
        "Trạng thái",
        "status",
        false,
        &[
            ("ACTIVE", "Đang hoạt động"),
            ("INACTIVE", "Ngừng hoạt động"),
        ],
    ),
];

const ROLE_FIELDS: &[FormField] = &[FormField::text(
    "Tên vai trò",
    "name",
    true,
    "Quản lý kho ca sáng",
)];

const BRANCH_FIELDS: &[FormField] = &[
    FormField::select(
        "Loại",
        "type",
        true,
        &[("HUB", "Hub"), ("SPOKE", "Spoke"), ("STORE", "Cửa hàng")],
    ),
    FormField::text("Mã chi nhánh", "code", true, "CN-HCM"),
    FormField::text("Tên chi nhánh", "name", true, "Chi nhánh Hồ Chí Minh"),
    FormField::text("Địa chỉ", "address", true, "12 Lê Lợi, Quận 1"),
    FormField::text("Quản lý", "managerId", false, "user-1"),
    FormField::select(
        "Trạng thái",
        "status",
        false,
        &[
            ("ACTIVE", "Đang hoạt động"),
            ("INACTIVE", "Ngừng hoạt động"),
        ],
    ),
];

#[component]
pub fn Users() -> impl IntoView {
    view! {
        <ResourcePage
            eyebrow="QUẢN TRỊ · NGƯỜI DÙNG"
            title="Người dùng"
            description="Tài khoản thuộc tenant và vai trò."
            endpoint="/tenant/users?limit=200"
            portal=Portal::Tenant
            columns=vec![
                ColumnDef::new("Họ tên", Cell::Text("fullName")),
                ColumnDef::new("Email", Cell::Mono("email")),
                ColumnDef::new("SĐT", Cell::Mono("phone")).compact(),
                ColumnDef::new("Trạng thái", Cell::Text("status")),
                ColumnDef::new("Đăng nhập cuối", Cell::DateTime("lastLogin")).least(),
                ColumnDef::new("Tạo lúc", Cell::DateTime("createdAt")).least(),
            ]
            status_key="status"
            status_options=vec!["ACTIVE".to_string(), "INACTIVE".to_string()]
            empty_title="Chưa có người dùng"
            empty_description="Mời người dùng để cấp quyền vào portal."
            crud=CrudConfig::new(USER_FIELDS)
        />
    }
}

#[component]
pub fn Roles() -> impl IntoView {
    view! {
        <ResourcePage
            eyebrow="QUẢN TRỊ · NGƯỜI DÙNG"
            title="Vai trò"
            description="Vai trò và số thành viên."
            endpoint="/tenant/roles?limit=200"
            portal=Portal::Tenant
            columns=vec![
                ColumnDef::new("Tên vai trò", Cell::Text("name")),
                ColumnDef::new("Hệ thống", Cell::Bool("isSystemDefault")),
                ColumnDef::new("Thành viên", Cell::Number("memberCount")).compact(),
                ColumnDef::new("Tạo lúc", Cell::DateTime("createdAt")).least(),
            ]
            empty_title="Chưa có vai trò"
            empty_description="Tạo vai trò để gán quyền theo nhóm."
            crud=CrudConfig::new(ROLE_FIELDS)
        />
    }
}

#[component]
pub fn Branches() -> impl IntoView {
    view! {
        <ResourcePage
            eyebrow="QUẢN TRỊ · CHI NHÁNH"
            title="Chi nhánh"
            description="Chi nhánh và kho trực thuộc."
            endpoint="/branches"
            portal=Portal::Tenant
            columns=vec![
                ColumnDef::new("Mã", Cell::Mono("code")),
                ColumnDef::new("Tên", Cell::Text("name")),
                ColumnDef::new("Loại", Cell::Text("type")).compact(),
                ColumnDef::new("Địa chỉ", Cell::Text("address")).least(),
                ColumnDef::new("Trạng thái", Cell::Text("status")),
                ColumnDef::new("Tạo lúc", Cell::DateTime("createdAt")).least(),
            ]
            status_key="status"
            status_options=vec!["ACTIVE".to_string(), "INACTIVE".to_string()]
            empty_title="Chưa có chi nhánh"
            empty_description="Tạo chi nhánh để gán kho và nhân sự."
            crud=CrudConfig::new(BRANCH_FIELDS)
        />
    }
}
