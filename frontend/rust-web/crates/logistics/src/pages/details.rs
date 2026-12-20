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

//! Các trang chi tiết có tham số đường dẫn (app Điều phối).
//!
//! Route động không thể dùng bảng `spec_for(path)` cố định, nên mỗi trang đọc
//! segment của pathname rồi gọi đúng endpoint chi tiết. Không hiển thị lại
//! danh sách mẹ — người dùng bấm vào một dòng phải thấy đúng bản ghi đó.

use leptos::prelude::*;
use leptos_router::hooks::use_location;

use shared::auth::Portal;
use shell::{Cell, ColumnDef, DetailField, DetailKind, DetailPage, ResourcePage};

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
pub fn TripPod() -> impl IntoView {
    let id = segment_before_last();
    view! {
        <DetailPage
            eyebrow="VẬN TẢI · CHUYẾN"
            title="Biên bản giao hàng"
            description="Chuyến, tài xế, xe và số km thực tế."
            endpoint=format!("/trips/{id}")
            portal=Portal::Logistics
            title_key="tripCode"
            back_href="/control-tower"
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
            portal=Portal::Logistics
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
            portal=Portal::Logistics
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
