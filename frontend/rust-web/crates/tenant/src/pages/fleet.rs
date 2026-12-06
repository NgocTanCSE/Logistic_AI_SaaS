//! CRUD đội xe: tài xế và xe.

use leptos::prelude::*;

use shell::{Cell, ColumnDef, CrudConfig, FormField, ResourcePage};
use shared::auth::Portal;

const DRIVER_FIELDS: &[FormField] = &[
    FormField::text("Mã người dùng", "userId", false, "user-4"),
    FormField::select(
        "Hạng bằng",
        "licenseClass",
        true,
        &[("B2", "B2"), ("C", "C"), ("D", "D"), ("E", "E")],
    ),
    FormField::date("Hết hạn bằng lái", "licenseExpiry"),
    FormField::select(
        "Trạng thái",
        "status",
        false,
        &[
            ("AVAILABLE", "Sẵn sàng"),
            ("ON_TRIP", "Đang chuyến"),
            ("OFF_DUTY", "Nghỉ ca"),
            ("SUSPENDED", "Đình chỉ"),
            ("OFFLINE", "Ngoại tuyến"),
        ],
    ),
];

const VEHICLE_FIELDS: &[FormField] = &[
    FormField::text("Biển số", "plateNumber", true, "51C-123.45"),
    FormField::select(
        "Loại xe",
        "type",
        true,
        &[
            ("VAN_1T", "Van 1 tấn"),
            ("TRUCK_2T", "Tải 2 tấn"),
            ("TRUCK_5T", "Tải 5 tấn"),
            ("TRUCK_8T", "Tải 8 tấn"),
        ],
    ),
    FormField::number("Tải trọng (kg)", "capacityKg", true),
    FormField::number("Thể tích (m³)", "capacityCbm", true),
    FormField::select(
        "Trạng thái",
        "status",
        false,
        &[
            ("AVAILABLE", "Sẵn sàng"),
            ("IN_USE", "Đang dùng"),
            ("MAINTENANCE", "Bảo trì"),
        ],
    ),
];

#[component]
pub fn Drivers() -> impl IntoView {
    view! {
        <ResourcePage
            eyebrow="VẬN TẢI · ĐỘI XE"
            title="Tài xế"
            description="Hồ sơ tài xế và trạng thái."
            endpoint="/drivers"
            portal=Portal::Tenant
            columns=vec![
                ColumnDef::new("Tên", Cell::Text("name")),
                ColumnDef::new("SĐT", Cell::Mono("phone")).compact(),
                ColumnDef::new("Bằng lái", Cell::Mono("licenseNumber")).compact(),
                ColumnDef::new("Hết hạn", Cell::Date("licenseExpiry")).least(),
                ColumnDef::new("Xe đang gán", Cell::Text("vehicleAssigned")).least(),
                ColumnDef::new("Trạng thái", Cell::Text("status")),
            ]
            status_key="status"
            status_options=vec![
                "AVAILABLE".to_string(),
                "ON_TRIP".to_string(),
                "OFF_DUTY".to_string(),
                "SUSPENDED".to_string(),
                "OFFLINE".to_string(),
            ]
            empty_title="Chưa có tài xế"
            empty_description="Thêm hồ sơ tài xế để điều phối chuyến."
            crud=CrudConfig {
                delete: false,
                ..CrudConfig::new(DRIVER_FIELDS)
            }
        />
    }
}

#[component]
pub fn Vehicles() -> impl IntoView {
    view! {
        <ResourcePage
            eyebrow="VẬN TẢI · ĐỘI XE"
            title="Xe"
            description="Danh sách xe và trạng thái sử dụng."
            endpoint="/vehicles?limit=200"
            portal=Portal::Tenant
            columns=vec![
                ColumnDef::new("Biển số", Cell::Mono("plateNumber")),
                ColumnDef::new("Loại", Cell::Text("type")),
                ColumnDef::new("Tải trọng (kg)", Cell::Number("capacityKg")).compact(),
                ColumnDef::new("Thể tích (m³)", Cell::Number("capacityCbm")).compact(),
                ColumnDef::new("Trạng thái", Cell::Text("status")),
                ColumnDef::new("Tạo lúc", Cell::DateTime("createdAt")).least(),
            ]
            status_key="status"
            status_options=vec![
                "AVAILABLE".to_string(),
                "IN_USE".to_string(),
                "MAINTENANCE".to_string(),
            ]
            empty_title="Chưa có xe"
            empty_description="Thêm xe để điều phối chuyến."
            crud=CrudConfig::new(VEHICLE_FIELDS)
        />
    }
}
