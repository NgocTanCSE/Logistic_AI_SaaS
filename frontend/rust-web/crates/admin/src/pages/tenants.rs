//! CRUD tenant của Super Admin.
//!
//! `POST /admin/tenants` nhận name + slug; `PATCH /admin/tenants/{id}` nhận
//! name/status/maxUsers. Cùng một form gửi đủ trường, backend bỏ qua trường
//! không áp dụng cho từng thao tác.

use leptos::prelude::*;

use shell::{Cell, ColumnDef, CrudConfig, FormField, ResourcePage};
use shared::auth::Portal;

const TENANT_FIELDS: &[FormField] = &[
    FormField::text("Tên tenant", "name", true, "An Phát Logistics"),
    FormField::text("Slug", "slug", true, "an_phat"),
    FormField::select(
        "Trạng thái",
        "status",
        false,
        &[
            ("PENDING", "Chờ duyệt"),
            ("ACTIVE", "Đang hoạt động"),
            ("SUSPENDED", "Tạm ngưng"),
            ("INACTIVE", "Ngừng hoạt động"),
        ],
    ),
    FormField::number("Người dùng tối đa", "maxUsers", false),
];

#[component]
pub fn Tenants() -> impl IntoView {
    view! {
        <ResourcePage
            eyebrow="NỀN TẢNG · TENANT"
            title="Tenant"
            description="Danh sách khách hàng doanh nghiệp của nền tảng."
            endpoint="/admin/tenants?limit=100"
            portal=Portal::Admin
            columns=vec![
                ColumnDef::new("Tên", Cell::Text("name")),
                ColumnDef::new("Slug", Cell::Mono("slug")),
                ColumnDef::new("Schema", Cell::Mono("dbSchemaName")).compact(),
                ColumnDef::new("Gói", Cell::Text("planName")).compact(),
                ColumnDef::new("Người dùng", Cell::Number("maxUsers")).least(),
                ColumnDef::new("Trạng thái", Cell::Text("status")),
                ColumnDef::new("Tạo lúc", Cell::DateTime("createdAt")).least(),
            ]
            status_key="status"
            status_options=vec![
                "PENDING".to_string(),
                "ACTIVE".to_string(),
                "SUSPENDED".to_string(),
                "INACTIVE".to_string(),
            ]
            empty_title="Chưa có tenant"
            empty_description="Tạo tenant đầu tiên để bắt đầu."
            crud=CrudConfig {
                delete: false,
                create_label: "Tạo tenant",
                ..CrudConfig::new(TENANT_FIELDS)
            }
        />
    }
}
