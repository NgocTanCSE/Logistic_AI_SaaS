//! Trang Pack Station: hàng chờ đóng gói + nhật ký + thông tin.

use leptos::prelude::*;
use shared::auth::Portal;
use shell::ResourcePage;
use ui::{EditorialPageHeader, EmptyNote};

#[component]
pub fn PackQueue() -> impl IntoView {
    view! {
        <ResourcePage
            eyebrow="TRẠM ĐÓNG GÓI"
            title="Hàng chờ đóng gói"
            description="Đơn đã soạn xong, chờ đóng gói và bàn giao."
            endpoint="/orders?status=PICKING&limit=200"
            portal=Portal::Pack
            columns=vec![
                shell::ColumnDef::new("Mã vận đơn", shell::Cell::Mono("trackingCode")),
                shell::ColumnDef::new("Người nhận", shell::Cell::Text("recipientName")),
                shell::ColumnDef::new("SĐT", shell::Cell::Mono("recipientPhone")).compact(),
                shell::ColumnDef::new("COD", shell::Cell::Currency("codAmount")),
                shell::ColumnDef::new("Trạng thái", shell::Cell::Text("status")),
                shell::ColumnDef::new("Ngày tạo", shell::Cell::DateTime("createdAt")).least(),
            ]
            status_key="status"
            status_options=vec!["PICKING".to_string(), "PACKED".to_string()]
            empty_title="Không có đơn chờ đóng gói"
            empty_description="Đơn sẽ xuất hiện sau khi kho soạn xong."
        />
    }
}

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

#[component]
pub fn PackInfo() -> impl IntoView {
    view! {
        <section class="py-2">
            <EditorialPageHeader
                eyebrow="TRẠM ĐÓNG GÓI"
                title="SmartLogi Pack Station"
                description="Trạm đóng gói tại kho."
            />
            <div class="mt-6 max-w-2xl">
                <EmptyNote>
                    "Trang gốc dành cho màn hình trạm. Vào "
                    <a href="/pack" class="text-accent hover:underline">"Đóng gói"</a>
                    " để xem hàng chờ."
                </EmptyNote>
            </div>
        </section>
    }
}
