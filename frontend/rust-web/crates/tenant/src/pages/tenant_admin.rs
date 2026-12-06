//! CRUD quản trị tenant: khách hàng B2B và API key.

use leptos::prelude::*;

use shell::{Cell, ColumnDef, CrudConfig, FormField, ResourcePage};
use shared::auth::Portal;

const CLIENT_FIELDS: &[FormField] = &[FormField::text(
    "Tên khách hàng",
    "name",
    true,
    "Công ty TNHH An Phát",
)];

const API_KEY_FIELDS: &[FormField] = &[
    FormField::text("Tên khoá", "name", true, "ERP nội bộ"),
    FormField::list("Quyền", "scopes", "orders:read, inventory:read"),
];

#[component]
pub fn Clients() -> impl IntoView {
    view! {
        <ResourcePage
            eyebrow="QUẢN TRỊ · KHÁCH HÀNG"
            title="Khách hàng"
            description="Danh sách khách hàng B2B và tài khoản."
            endpoint="/clients"
            portal=Portal::Tenant
            columns=vec![
                ColumnDef::new("Tên khách hàng", Cell::Text("name")),
                ColumnDef::new("Tạo lúc", Cell::DateTime("createdAt")).compact(),
                ColumnDef::new("Cập nhật", Cell::DateTime("updatedAt")).least(),
            ]
            empty_title="Chưa có khách hàng"
            empty_description="Tạo khách hàng để cấp tài khoản customer portal."
            crud=CrudConfig::create_only(CLIENT_FIELDS, "Thêm khách hàng")
        />
    }
}

#[component]
pub fn ApiKeys() -> impl IntoView {
    view! {
        <ResourcePage
            eyebrow="QUẢN TRỊ · API"
            title="API key"
            description="Khoá truy cập API của tenant."
            endpoint="/api-keys"
            portal=Portal::Tenant
            columns=vec![
                ColumnDef::new("Tên", Cell::Text("name")),
                ColumnDef::new("Tiền tố", Cell::Mono("prefix")),
                ColumnDef::new("Kích hoạt", Cell::Bool("isActive")),
                ColumnDef::new("Tạo lúc", Cell::DateTime("createdAt")).compact(),
                ColumnDef::new("Thu hồi", Cell::DateTime("revokedAt")).least(),
            ]
            empty_title="Chưa có API key"
            empty_description="Tạo khoá để tích hợp hệ thống ngoài."
            crud=CrudConfig::create_delete(API_KEY_FIELDS, "Tạo khoá")
        />
    }
}
