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

use leptos::prelude::*;

use shared::auth::Portal;
use shell::{Cell, ColumnDef, Presentation, ResourcePage};

fn spec(path: &str) -> (&'static str, &'static str, &'static str, &'static str) {
    match path {
        "/trips" => (
            "VẬN TẢI · CHUYẾN",
            "Danh sách chuyến",
            "Chuyến theo trạng thái và tài xế.",
            "/logistics/trips",
        ),
        "/control-tower" => (
            "VẬN TẢI · THEO DÕI",
            "Control Tower",
            "Chuyến đang chạy và ngoại lệ.",
            "/logistics/shipments",
        ),
        "/optimize" => (
            "VẬN TẢI · TỐI ƯU",
            "Lịch sử tối ưu",
            "Lần tối ưu tuyến và trạng thái.",
            "/logistics/routing/jobs",
        ),
        "/vehicles" => (
            "ĐỘI XE · PHƯƠNG TIỆN",
            "Phương tiện",
            "Xe, loại xe và trạng thái.",
            "/vehicles",
        ),
        "/drivers" => (
            "ĐỘI XE · TÀI XẾ",
            "Tài xế",
            "Hồ sơ, bằng lái và trạng thái.",
            "/drivers",
        ),
        "/drivers/ranking" => (
            "ĐỘI XE · HIỆU SUẤT",
            "Xếp hạng tài xế",
            "Chuyến, km, đúng giờ và sự cố theo tháng.",
            "/logistics/drivers/ranking",
        ),
        "/geofences" => (
            "ĐỘI XE · VÙNG",
            "Geofence",
            "Vùng địa lý và cảnh báo.",
            "/geofences",
        ),
        "/sos" => (
            "NGOẠI LỆ · KHẨN",
            "Cảnh báo SOS",
            "Cảnh báo đang mở cần xử lý.",
            "/logistics/sos",
        ),
        "/returns" => (
            "NGOẠI LỆ · TRẢ HÀNG",
            "Yêu cầu trả hàng",
            "Phiếu trả chờ duyệt và đang lấy.",
            "/logistics/returns",
        ),
        "/expenses" => (
            "CHI PHÍ · CHUYẾN",
            "Chi phí chuyến",
            "Nhiên liệu, bảo trì và phạt.",
            "/logistics/finance/expenses",
        ),
        "/ai-models" => (
            "VẬN TẢI · AI",
            "Mô hình AI",
            "Mô hình và phiên bản đang dùng cho điều phối.",
            "/logistics/ai/models",
        ),
        "/ai-insights" => (
            "VẬN TẢI · AI",
            "Phản hồi AI",
            "Phản hồi của con người với dự đoán AI.",
            "/logistics/ai/feedbacks",
        ),
        _ => (
            "CHI PHÍ · BÁO CÁO",
            "Báo cáo vận tải",
            "Chuyến và đội xe theo kỳ.",
            "/logistics/reports/fleet",
        ),
    }
}

fn columns(path: &str) -> Vec<ColumnDef> {
    match path {
        // `/logistics/trips` include `driver.user.fullName` và `vehicle.plateNumber`;
        // `driverId`/`vehicleId` là UUID nên hiện ra chỉ thêm nhiễu.
        "/trips" => vec![
            ColumnDef::new("Chuyến", Cell::Mono("tripCode")),
            ColumnDef::new("Trạng thái", Cell::Mono("status")),
            ColumnDef::new("Tài xế", Cell::Text("driver.user.fullName")).compact(),
            ColumnDef::new("Xe", Cell::Text("vehicle.plateNumber")).compact(),
            ColumnDef::new("Tạo lúc", Cell::DateTime("createdAt")),
        ],
        // `/logistics/shipments` trả `trackingNumber`, `driver`, `vehicle`,
        // `origin`, `destination`, `status`, `progress`, `eta` — không phải
        // bản ghi chuyến thô. Bản cũ đọc `tripCode`/`driverId`/`updatedAt`
        // nên cột đầu (tiêu đề thẻ board) luôn trống.
        "/control-tower" => vec![
            ColumnDef::new("Chuyến", Cell::Mono("trackingNumber")),
            ColumnDef::new("Trạng thái", Cell::Mono("status")),
            ColumnDef::new("Tài xế", Cell::Text("driver")).compact(),
            ColumnDef::new("Xe", Cell::Text("vehicle")).compact(),
        ],
        "/optimize" => vec![
            ColumnDef::new("Job", Cell::Mono("id")),
            ColumnDef::new("Trạng thái", Cell::Mono("status")),
            ColumnDef::new("Lúc", Cell::DateTime("createdAt")),
        ],
        "/vehicles" => vec![
            ColumnDef::new("Biển số", Cell::Mono("plateNumber")),
            ColumnDef::new("Loại", Cell::Code("type")),
            ColumnDef::new("Trạng thái", Cell::Mono("status")),
            ColumnDef::new("Cập nhật", Cell::DateTime("updatedAt")).compact(),
        ],
        // `/drivers` trả `name`, `licenseNumber`, không có `fullName`/`licenseClass`/`updatedAt`.
        "/drivers" => vec![
            ColumnDef::new("Tài xế", Cell::Text("name")),
            ColumnDef::new("Bằng lái", Cell::Mono("licenseNumber")).compact(),
            ColumnDef::new("Xe đang gán", Cell::Text("vehicleAssigned")).compact(),
            ColumnDef::new("Trạng thái", Cell::Mono("status")),
        ],
        "/drivers/ranking" => vec![
            ColumnDef::new("Tài xế", Cell::Text("driverName")),
            ColumnDef::new("Chuyến", Cell::Number("trips")),
            ColumnDef::new("Km", Cell::Number("distanceKm")).compact(),
            ColumnDef::new("Đúng giờ (%)", Cell::Number("onTimeRate")).compact(),
            ColumnDef::new("Sự cố", Cell::Number("incidents")).compact(),
        ],
        "/geofences" => vec![
            ColumnDef::new("Tên", Cell::Text("name")),
            ColumnDef::new("Loại", Cell::Code("zoneType")),
            ColumnDef::new("Bật", Cell::Bool("isActive")).compact(),
        ],
        "/sos" => vec![
            ColumnDef::new("Tài xế", Cell::Text("driverName")),
            ColumnDef::new("Trạng thái", Cell::Mono("status")),
            ColumnDef::new("Lời nhắn", Cell::Text("message")).compact(),
            ColumnDef::new("Lúc", Cell::DateTime("createdAt")),
        ],
        "/returns" => vec![
            ColumnDef::new("Phiếu", Cell::Mono("returnCode")),
            ColumnDef::new("Trạng thái", Cell::Mono("status")),
            ColumnDef::new("Đơn", Cell::Mono("order.trackingCode")).compact(),
            ColumnDef::new("Lúc", Cell::DateTime("createdAt")),
        ],
        "/expenses" => vec![
            ColumnDef::new("Tài xế", Cell::Text("driver.user.fullName")),
            ColumnDef::new("Loại", Cell::Code("category")),
            ColumnDef::new("Số tiền", Cell::Currency("amount")),
            ColumnDef::new("Trạng thái", Cell::Mono("status")).compact(),
        ],
        "/ai-models" => vec![
            ColumnDef::new("Tên", Cell::Text("name")),
            ColumnDef::new("Phiên bản", Cell::Mono("version")),
            ColumnDef::new("Loại", Cell::Text("type")).compact(),
            ColumnDef::new("Độ chính xác", Cell::Number("accuracy")).compact(),
            ColumnDef::new("Hiện hành", Cell::Bool("isCurrent")),
            ColumnDef::new("Huấn luyện", Cell::DateTime("trainedAt")).least(),
        ],
        "/ai-insights" => vec![
            ColumnDef::new("Model", Cell::Mono("modelId")),
            ColumnDef::new("Đối tượng", Cell::Text("resourceType")),
            ColumnDef::new("AI dự đoán", Cell::Text("aiPrediction")).compact(),
            ColumnDef::new("Người sửa", Cell::Text("humanCorrected")),
            ColumnDef::new("Lúc", Cell::DateTime("createdAt")).least(),
        ],
        _ => vec![
            ColumnDef::new("Tài xế", Cell::Text("fullName")),
            ColumnDef::new("Chuyến", Cell::Number("trips")),
            ColumnDef::new("Km", Cell::Number("distance")).compact(),
        ],
    }
}

#[component]
pub fn ListPage(#[prop(into)] path: String) -> impl IntoView {
    let (eyebrow, title, description, endpoint) = spec(&path);
    let presentation = if path == "/control-tower" {
        Presentation::Board
    } else {
        Presentation::Table
    };
    let status_options: Vec<String> = if matches!(path.as_str(), "/trips" | "/sos" | "/returns") {
        status_options(&path)
            .iter()
            .map(|value| (*value).to_string())
            .collect()
    } else {
        Vec::new()
    };
    let status_key = if status_options.is_empty() {
        ""
    } else {
        "status"
    };

    view! {
        <ResourcePage
            eyebrow=eyebrow
            title=title
            description=description
            endpoint=endpoint
            portal=Portal::Logistics
            columns=columns(&path)
            presentation=presentation
            status_key=status_key
            status_options=status_options
            empty_title="Chưa có bản ghi"
            empty_description="Dữ liệu sẽ hiện ở đây khi điều phối bắt đầu ghi nhận."
        />
    }
}

fn status_options(path: &str) -> &'static [&'static str] {
    match path {
        "/trips" => TRIP_STATUSES,
        "/sos" => &["OPEN", "ACKNOWLEDGED", "RESOLVED"],
        _ => RETURN_STATUSES,
    }
}

const TRIP_STATUSES: &[&str] = &[
    "PLANNED",
    "DISPATCHED",
    "IN_PROGRESS",
    "COMPLETED",
    "CANCELLED",
];

const RETURN_STATUSES: &[&str] = &[
    "PENDING",
    "APPROVED",
    "REJECTED",
    "PICKUP_SCHEDULED",
    "PICKED_UP",
    "INSPECTED",
    "REFUNDED",
    "CLOSED",
];
