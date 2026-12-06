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
                shell::ColumnDef::new("Đơn", shell::Cell::Text("orderId")),
                shell::ColumnDef::new("Kho", shell::Cell::Text("warehouseId")),
                shell::ColumnDef::new("Thiết bị", shell::Cell::Mono("deviceId")),
                shell::ColumnDef::new("Khối lượng (g)", shell::Cell::Number("weightGrams")).compact(),
                shell::ColumnDef::new("Lúc", shell::Cell::DateTime("createdAt")),
            ]
            empty_title="Chưa có lần đóng gói"
            empty_description="Thao tác đóng gói sẽ được ghi ở đây."
        />
    }
}

