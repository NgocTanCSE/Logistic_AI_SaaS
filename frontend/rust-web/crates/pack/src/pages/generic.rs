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

//! Nhật ký đóng gói của trạm. Hàng chờ và thao tác quét nằm ở `pages/station.rs`.

use leptos::prelude::*;
use shared::auth::Portal;
use shell::ResourcePage;

#[component]
pub fn PackLogs() -> impl IntoView {
    view! {
        <ResourcePage
            eyebrow="TRẠM ĐÓNG GÓI"
            title="Nhật ký đóng gói"
            description="Mỗi lần cân và đóng kiện được ghi tại đây."
            endpoint="/inventory/ops/pack-log"
            portal=Portal::Pack
            columns=vec![
                shell::ColumnDef::new("Đơn", shell::Cell::Text("order.trackingCode")),
                shell::ColumnDef::new("Kho", shell::Cell::Text("warehouse.name")),
                shell::ColumnDef::new("Thiết bị", shell::Cell::Mono("deviceId")).compact(),
                shell::ColumnDef::new("Kích thước (cm)", shell::Cell::Mono("dimensionCm")).compact(),
                shell::ColumnDef::new("Khối lượng (g)", shell::Cell::Number("weightGrams")).compact(),
                shell::ColumnDef::new("Lúc", shell::Cell::DateTime("createdAt")),
            ]
            empty_title="Chưa có lần đóng gói"
            empty_description="Thao tác đóng gói sẽ được ghi ở đây."
        />
    }
}
