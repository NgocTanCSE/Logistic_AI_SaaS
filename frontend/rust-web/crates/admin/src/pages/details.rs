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

//! Trang chi tiết tenant của Super Admin.

use leptos::prelude::*;
use leptos_router::hooks::use_location;

use shared::auth::Portal;
use shell::{DetailField, DetailKind, DetailPage};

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
            back_href="/tenants"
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
