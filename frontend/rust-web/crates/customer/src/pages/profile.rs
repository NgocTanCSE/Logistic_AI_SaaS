//! Hồ sơ tài khoản khách hàng.

use leptos::prelude::*;

use shared::auth::Portal;
use shell::{DetailField, DetailKind, DetailPage};

#[component]
pub fn Profile() -> impl IntoView {
    view! {
        <DetailPage
            eyebrow="KHÁCH HÀNG"
            title="Hồ sơ"
            description="Tài khoản khách hàng đang đăng nhập."
            endpoint="/client/auth/profile"
            portal=Portal::Customer
            title_key="fullName"
            fields=vec![
                DetailField::new("Họ tên", "fullName", DetailKind::Text),
                DetailField::new("Email", "email", DetailKind::Text),
                DetailField::new("Điện thoại", "phone", DetailKind::Text),
                DetailField::new("Vai trò", "role", DetailKind::Text),
                DetailField::new("Trạng thái", "status", DetailKind::Status),
            ]
        />
    }
}
