//! Trang chi tiết tenant của Super Admin.

use leptos::prelude::*;
use leptos_router::hooks::use_location;

use shell::{DetailField, DetailKind, DetailPage};
use shared::auth::Portal;

#[component]
pub fn TenantDetail() -> impl IntoView {
    let id = use_location()
        .pathname
        .get_untracked()
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_string();

    view! {
        <DetailPage
            eyebrow="NỀN TẢNG · TENANT"
            title="Chi tiết tenant"
            description="Thông tin tenant, schema và giới hạn gói dịch vụ."
            endpoint=format!("/admin/tenants/{id}")
            portal=Portal::Admin
            title_key="name"
            back_href="/admin/tenants"
            back_text="Danh sách tenant"
            fields=vec![
                DetailField::new("Tên", "name", DetailKind::Text),
                DetailField::new("Slug", "slug", DetailKind::Mono),
                DetailField::new("Schema", "dbSchemaName", DetailKind::Mono),
                DetailField::new("Gói", "planName", DetailKind::Text),
                DetailField::new("Người dùng tối đa", "maxUsers", DetailKind::Number),
                DetailField::new("Kho tối đa", "maxWarehouses", DetailKind::Number),
                DetailField::new("Xe tối đa", "maxVehicles", DetailKind::Number),
                DetailField::new("Trạng thái", "status", DetailKind::Status),
                DetailField::new("Tạo lúc", "createdAt", DetailKind::DateTime),
            ]
        />
    }
}
