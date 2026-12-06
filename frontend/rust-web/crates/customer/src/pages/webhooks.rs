//! Đăng ký webhook nhận sự kiện đơn hàng của khách.

use leptos::prelude::*;

use shared::auth::Portal;
use shell::{Cell, ColumnDef, CrudConfig, FormField, ResourcePage};

const WEBHOOK_FIELDS: &[FormField] = &[
    FormField::text(
        "URL nhận sự kiện",
        "url",
        true,
        "https://example.com/webhooks/smartlogi",
    ),
    FormField::list("Sự kiện", "events", "order.created, order.status_changed"),
];

#[component]
pub fn Webhooks() -> impl IntoView {
    view! {
        <ResourcePage
            eyebrow="KHÁCH HÀNG · TÍCH HỢP"
            title="Webhook"
            description="Điểm nhận sự kiện đơn hàng."
            endpoint="/client/webhooks"
            portal=Portal::Customer
            columns=vec![
                ColumnDef::new("URL", Cell::Mono("url")),
                ColumnDef::new("Sự kiện", Cell::Text("events")),
                ColumnDef::new("Kích hoạt", Cell::Bool("isActive")),
                ColumnDef::new("Tạo lúc", Cell::DateTime("createdAt")).least(),
            ]
            empty_title="Chưa có webhook"
            empty_description="Đăng ký URL để nhận sự kiện đơn hàng."
            crud=CrudConfig::create_delete(WEBHOOK_FIELDS, "Đăng ký webhook")
        />
    }
}
