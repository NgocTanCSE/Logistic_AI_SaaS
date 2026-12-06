//! Bảng giá gói dịch vụ (Super Admin).
//!
//! `GET /admin/billing/plans` trả mảng gói đang bán kèm số tenant dùng. Trang
//! hiển thị dạng bảng để so sánh giới hạn, không phải "trang đang phát triển".

use leptos::prelude::*;

use shared::auth::Portal;
use shell::{Cell, ColumnDef, ResourcePage};

#[component]
pub fn Pricing() -> impl IntoView {
    view! {
        <ResourcePage
            eyebrow="NỀN TẢNG · GÓI DỊCH VỤ"
            title="Bảng giá"
            description="Các gói đang bán, giới hạn theo gói và số tenant đang dùng."
            endpoint="/admin/billing/plans"
            portal=Portal::Admin
            columns=vec![
                ColumnDef::new("Tên gói", Cell::Text("name")),
                ColumnDef::new("Mã", Cell::Mono("code")),
                ColumnDef::new("Giá/tháng", Cell::Currency("priceMonthly")),
                ColumnDef::new("Người dùng", Cell::Number("maxUsers")).compact(),
                ColumnDef::new("Kho", Cell::Number("maxWarehouses")).least(),
                ColumnDef::new("Xe", Cell::Number("maxVehicles")).least(),
                ColumnDef::new("Tenant", Cell::Number("tenantCount")),
                ColumnDef::new("Đang bán", Cell::Bool("isActive")),
            ]
            empty_title="Chưa có gói dịch vụ"
            empty_description="Tạo gói trong bảng subscription_plans để bán được."
        />
    }
}
