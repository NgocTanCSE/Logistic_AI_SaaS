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

//! Chi tiết kho — app Kho sở hữu.

use leptos::prelude::*;
use leptos_router::hooks::use_location;

use shared::auth::Portal;
use shell::{DetailField, DetailKind, DetailPage};

fn last_segment() -> String {
    use_location()
        .pathname
        .get_untracked()
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_string()
}

#[component]
pub fn WarehouseDetail() -> impl IntoView {
    let id = last_segment();
    view! {
        <DetailPage
            eyebrow="KHO · KHO BÃI"
            title="Chi tiết kho"
            description="Thông tin kho, sức chứa và người phụ trách."
            endpoint=format!("/warehouses/{id}")
            portal=Portal::Warehouse
            title_key="name"
            back_href="/warehouses"
            back_text="Danh sách kho"
            fields=vec![
                DetailField::new("Mã kho", "code", DetailKind::Mono),
                DetailField::new("Tên kho", "name", DetailKind::Text),
                DetailField::new("Địa chỉ", "address", DetailKind::Text),
                DetailField::new("Trạng thái", "status", DetailKind::Status),
                DetailField::new("Quản lý", "managerId", DetailKind::Mono),
                DetailField::new("Tạo lúc", "createdAt", DetailKind::DateTime),
    ]
        />
    }
}
