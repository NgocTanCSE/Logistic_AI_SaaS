//! Các trang chi tiết có tham số đường dẫn.
//!
//! Route động không thể dùng bảng `spec_for(path)` cố định, nên mỗi trang đọc
//! segment cuối của pathname rồi gọi đúng endpoint chi tiết. Không hiển thị lại
//! danh sách mẹ — người dùng bấm vào một dòng phải thấy đúng bản ghi đó.

use leptos::prelude::*;
use leptos_router::hooks::use_location;

use shared::auth::Portal;
use shell::{Cell, ColumnDef, DetailField, DetailKind, DetailPage, ResourcePage};

fn last_segment() -> String {
    use_location()
        .pathname
        .get_untracked()
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_string()
}

/// `/logistics/trips/{id}/pod` và `/drivers/{id}/trip-log`: id nằm ngay trước
/// segment cuối, không phải segment cuối.
fn segment_before_last() -> String {
    use_location()
        .pathname
        .get_untracked()
        .rsplit('/')
        .nth(1)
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
            portal=Portal::Tenant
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

#[component]
pub fn TripPod() -> impl IntoView {
    let id = segment_before_last();
    view! {
        <DetailPage
            eyebrow="VẬN TẢI · CHUYẾN"
            title="Biên bản giao hàng"
            description="Chuyến, tài xế, xe và số km thực tế."
            endpoint=format!("/trips/{id}")
            portal=Portal::Tenant
            title_key="tripCode"
            back_href="/logistics/control-tower"
            back_text="Control Tower"
            fields=vec![
                DetailField::new("Mã chuyến", "tripCode", DetailKind::Mono),
                DetailField::new("Trạng thái", "status", DetailKind::Status),
                DetailField::new("Xe", "vehicleId", DetailKind::Mono),
                DetailField::new("Tài xế", "driverId", DetailKind::Mono),
                DetailField::new("Xuất bến", "departureTime", DetailKind::DateTime),
                DetailField::new("Về bến", "returnTime", DetailKind::DateTime),
                DetailField::new("Km dự kiến", "estimatedDistanceKm", DetailKind::Number),
                DetailField::new("Km thực tế", "actualDistanceKm", DetailKind::Number),
    ]
        />
    }
}

#[component]
pub fn DriverRanking() -> impl IntoView {
    view! {
        <ResourcePage
            eyebrow="VẬN TẢI · ĐỘI XE"
            title="Xếp hạng tài xế"
            description="Số chuyến, đúng giờ và chi phí nhiên liệu trong tháng."
            endpoint="/logistics/drivers/ranking"
            portal=Portal::Tenant
            columns=vec![
                ColumnDef::new("Tài xế", Cell::Text("driverName")),
                ColumnDef::new("Chuyến", Cell::Number("trips")),
                ColumnDef::new("Đơn", Cell::Number("orders")).compact(),
                ColumnDef::new("Km", Cell::Number("distanceKm")).compact(),
                ColumnDef::new("Đúng giờ", Cell::Number("onTimeRate")),
                ColumnDef::new("Nhiên liệu", Cell::Currency("fuelCost")).least(),
                ColumnDef::new("Sự cố", Cell::Number("incidents")).least(),
            ]
            status_key="status"
            status_options=vec!["AVAILABLE".to_string(), "ON_TRIP".to_string(), "OFF_DUTY".to_string(), "SUSPENDED".to_string()]
            empty_title="Chưa có dữ liệu xếp hạng"
            empty_description="Xếp hạng có sau khi tài xế hoàn thành chuyến."
        />
    }
}

#[component]
pub fn DriverTripLog() -> impl IntoView {
    let id = segment_before_last();
    view! {
        <ResourcePage
            eyebrow="VẬN TẢI · ĐỘI XE"
            title="Nhật ký tài xế"
            description="Mốc xuất bến, giao hàng và chi phí của tài xế."
            endpoint=format!("/logistics/drivers/{id}/trip-log")
            portal=Portal::Tenant
            columns=vec![
                ColumnDef::new("Loại", Cell::Text("kind")),
                ColumnDef::new("Chuyến", Cell::Mono("tripCode")),
                ColumnDef::new("Ghi chú", Cell::Text("note")).compact(),
                ColumnDef::new("Lúc", Cell::DateTime("at")),
            ]
            empty_title="Chưa có hoạt động"
            empty_description="Hoạt động ghi nhận từ chuyến và chi phí thực tế."
        />
    }
}

fn expense_list(category: &'static str) -> impl IntoView {
    view! {
        <ResourcePage
            eyebrow="VẬN TẢI · CHI PHÍ"
            title=if category == "FUEL" { "Nhiên liệu" } else { "Bảo trì" }
            description="Phiếu chi gắn chuyến, chờ duyệt hoặc đã duyệt."
            endpoint=format!("/logistics/finance/expenses?category={category}")
            portal=Portal::Tenant
            columns=vec![
                ColumnDef::new("Tài xế", Cell::Text("driverName")),
                ColumnDef::new("Chuyến", Cell::Mono("tripCode")).compact(),
                ColumnDef::new("Số tiền", Cell::Currency("amount")),
                ColumnDef::new("Ghi chú", Cell::Text("note")).least(),
                ColumnDef::new("Trạng thái", Cell::Text("status")),
                ColumnDef::new("Lúc", Cell::DateTime("createdAt")),
            ]
            status_key="status"
            status_options=vec!["PENDING".to_string(), "SUBMITTED".to_string(), "APPROVED".to_string(), "REJECTED".to_string()]
            empty_title="Chưa có phiếu chi"
            empty_description="Tài xế gửi chi phí sẽ xuất hiện ở đây."
        />
    }
}

#[component]
pub fn VehicleFuel() -> impl IntoView {
    expense_list("FUEL")
}

#[component]
pub fn VehicleMaintenance() -> impl IntoView {
    expense_list("MAINTENANCE")
}
