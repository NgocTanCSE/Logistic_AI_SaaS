//! CRUD kho và sản phẩm (WMS master data).
//!
//! Xoá dùng route `soft-delete` riêng của backend, không gửi DELETE vào
//! `/warehouses/{id}` (route đó không tồn tại).

use leptos::prelude::*;

use shared::auth::Portal;
use shell::{Cell, ColumnDef, CrudConfig, FormField, ResourcePage};

const WAREHOUSE_FIELDS: &[FormField] = &[
    FormField::text("Mã kho", "code", true, "KHO-HCM-01"),
    FormField::text("Tên kho", "name", true, "Kho trung tâm Hồ Chí Minh"),
    FormField::text("Địa chỉ", "address", true, "KCN Tân Bình, TP.HCM"),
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

const PRODUCT_FIELDS: &[FormField] = &[
    FormField::text("SKU", "sku", true, "SP-ARO-001"),
    FormField::text("Tên sản phẩm", "name", true, "Áo thun cotton nam"),
    FormField::text("Barcode", "barcode", false, "893..."),
    FormField::number("Khối lượng (kg)", "weightKg", true),
    FormField::number("Thể tích (m³)", "volumeCbm", true),
    FormField::textarea("Mô tả", "description"),
    FormField::select(
        "Trạng thái",
        "status",
        false,
        &[("ACTIVE", "Đang bán"), ("INACTIVE", "Ngừng bán")],
    ),
];

#[component]
pub fn Warehouses() -> impl IntoView {
    view! {
        <ResourcePage
            eyebrow="KHO · KHO BÃI"
            title="Kho bãi"
            description="Danh sách kho thuộc tenant."
            endpoint="/warehouses?limit=200"
            portal=Portal::Tenant
            columns=vec![
                ColumnDef::new("Mã kho", Cell::Mono("code")),
                ColumnDef::new("Tên kho", Cell::Text("name")),
                ColumnDef::new("Địa chỉ", Cell::Text("address")).compact(),
                ColumnDef::new("Trạng thái", Cell::Text("status")),
                ColumnDef::new("Tạo lúc", Cell::DateTime("createdAt")).least(),
            ]
            status_key="status"
            status_options=vec!["ACTIVE".to_string(), "INACTIVE".to_string()]
            empty_title="Chưa có kho"
            empty_description="Tạo kho đầu tiên để bắt đầu nhận hàng."
            crud=CrudConfig {
                delete_path: "/warehouses/{id}/soft-delete",
                ..CrudConfig::new(WAREHOUSE_FIELDS)
            }
        />
    }
}

#[component]
pub fn Products() -> impl IntoView {
    view! {
        <ResourcePage
            eyebrow="KHO · WMS"
            title="Sản phẩm"
            description="Danh mục SKU và thuộc tính đóng gói."
            endpoint="/products?limit=200"
            portal=Portal::Tenant
            columns=vec![
                ColumnDef::new("SKU", Cell::Mono("sku")),
                ColumnDef::new("Tên", Cell::Text("name")),
                ColumnDef::new("Barcode", Cell::Mono("barcode")).least(),
                ColumnDef::new("Khối lượng (kg)", Cell::Number("weightKg")).compact(),
                ColumnDef::new("Thể tích (m³)", Cell::Number("volumeCbm")).least(),
                ColumnDef::new("Trạng thái", Cell::Text("status")),
            ]
            status_key="status"
            status_options=vec!["ACTIVE".to_string(), "INACTIVE".to_string()]
            empty_title="Chưa có sản phẩm"
            empty_description="Tạo SKU để bắt đầu dùng WMS."
            crud=CrudConfig {
                delete_path: "/products/{id}/soft-delete",
                ..CrudConfig::new(PRODUCT_FIELDS)
            }
        />
    }
}
