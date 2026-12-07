//! Dữ liệu seed tiếng Việt cho lớp mock.
//!
//! Quy ước repo: mã `SLG-YYYYMMDD-XXXXXX` (đơn), `TRP-xxxx` (chuyến),
//! `WAV-xxxx` (wave), `RET-xxxx` (trả hàng), `COD-xxxx` (quyết toán), `SOS-xxxx`.
//! Ngày lưu ISO 8601. Tiền là `number` VND.
//!
//! `populate` chạy khi chưa có dữ liệu; `ensure_missing` chỉ thêm collection
//! mới xuất hiện (schema tiến hoá) mà không ghi đè dữ liệu người dùng đã sửa.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::mock::Store;

fn list(items: Vec<Value>) -> Value {
    Value::Array(items)
}

/// Ngày cố định để seed tất định — test so snapshot không phụ thuộc hôm nay.
fn day(offset: usize) -> String {
    let index = offset.min(7);
    format!("2026-12-{:02}T0{}:15:00.000Z", 5 - index.min(4), 8 - index)
}

pub fn populate(collections: &mut BTreeMap<String, Vec<Value>>) {
    let mut put = |name: &str, value: Value| {
        let rows = value.as_array().cloned().unwrap_or_default();
        collections.insert(name.to_string(), rows);
    };

    put("orders", list(seed_orders()));
    put("order_items", list(seed_order_items()));
    put("users", list(seed_users()));
    put("roles", list(seed_roles()));
    put("branches", list(seed_branches()));
    put("warehouses", list(seed_warehouses()));
    put("products", list(seed_products()));
    put("inventory", list(seed_inventory()));
    put("cycle_counts", list(seed_cycle_counts()));
    put("adjustments", list(seed_adjustments()));
    put("pack_logs", list(seed_pack_logs()));
    put("equipment_logs", list(seed_equipment_logs()));
    put("api_keys", list(seed_api_keys()));
    put("trips", list(seed_trips()));
    put("trip_stops", list(seed_trip_stops()));
    put("vehicles", list(seed_vehicles()));
    put("drivers", list(seed_drivers()));
    put("returns", list(seed_returns()));
    put("notifications", list(seed_notifications()));
    put("invoices", list(seed_invoices()));
    put("feature_flags", list(seed_flags()));
    put("audit_logs", list(seed_audit_logs()));
    put("sos", list(seed_sos()));
    put("expenses", list(seed_expenses()));
    put("tasks", list(seed_tasks()));
    put("waves", list(seed_waves()));
    put("geofences", list(seed_geofences()));
    put("clients", list(seed_clients()));
    put("tenants", list(seed_tenants()));
    put("ai_models", list(seed_ai_models()));
    put("ai_feedbacks", list(seed_ai_feedbacks()));
    put("client_webhooks", list(seed_client_webhooks()));
    put("return_reasons", list(seed_return_reasons()));
    put("plans", list(seed_plans()));
    put("settings", Value::Array(Vec::new()));
}

/// Thêm collection còn thiếu, không đụng dữ liệu đã có.
pub fn ensure_missing(store: &mut Store) {
    let mut fresh = BTreeMap::new();
    populate(&mut fresh);
    for (name, rows) in fresh {
        if store.collection(&name).is_empty() {
            store.replace(&name, rows);
        }
    }
}

fn seed_orders() -> Vec<Value> {
    let statuses = [
        "DELIVERED",
        "OUT_FOR_DELIVERY",
        "IN_TRANSIT",
        "PICKING",
        "FAILED",
        "NEW",
        "PACKED",
        "UNASSIGNED",
    ];
    let names = [
        "Nguyễn Thị Lan",
        "Trần Văn Minh",
        "Lê Hoàng Yến",
        "Phạm Quốc Bảo",
        "Võ Thu Hà",
        "Đặng Minh Tuấn",
    ];
    let addresses = [
        "12 Lê Lợi, Quận 1, TP.HCM",
        "45 Nguyễn Huệ, Quận 1, TP.HCM",
        "88 Cách Mạng Tháng 8, Quận 3, TP.HCM",
        "21 Trần Hưng Đạo, Quận 5, TP.HCM",
        "7 Phan Xích Long, Phú Nhuận, TP.HCM",
    ];

    (0..24)
        .map(|index| {
            let status = statuses[index % statuses.len()];
            let delivered = status == "DELIVERED";
            json!({
                "id": format!("order-{}", index + 1),
                "trackingCode": format!("SLG-20261205-{:06}", 101 + index),
                "status": status,
                "clientId": if index % 3 == 0 { Value::String("client-1".into()) } else { Value::Null },
                "recipientName": names[index % names.len()],
                "recipientPhone": format!("0901234{:03}", 560 + index),
                "recipientAddress": addresses[index % addresses.len()],
                "codAmount": 1_250_000 - (index as i64 * 50_000),
                "shippingFee": 22_000,
                "notes": if index % 4 == 0 { "Giao giờ hành chính" } else { "" },
                "cancelledReason": Value::Null,
                "driverId": if index % 4 == 1 { format!("driver-{}", (index % 4) + 1) } else { String::new() },
                "estimatedDeliveryDate": day(index % 5),
                "actualDeliveryTime": if delivered { day(index % 5) } else { String::new() },
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

fn seed_order_items() -> Vec<Value> {
    (0..24)
        .flat_map(|order_index| {
            (0..2).map(move |item_index| {
                let product_index = (order_index + item_index) % 10;
                json!({
                    "id": format!("order-item-{}-{}", order_index + 1, item_index + 1),
                    "orderId": format!("order-{}", order_index + 1),
                    "productId": format!("product-{}", product_index + 1),
                    "quantity": item_index + 1,
                    "returnedQuantity": 0,
                })
            })
        })
        .collect()
}

fn seed_users() -> Vec<Value> {
    let rows = [
        (
            "Nguyễn Thị Lan",
            "lan.nguyen@demo.vn",
            "TENANT_ADMIN",
            "ACTIVE",
        ),
        (
            "Trần Văn Minh",
            "minh.tran@demo.vn",
            "LOGISTICS_MANAGER",
            "ACTIVE",
        ),
        (
            "Lê Hoàng Yến",
            "yen.le@demo.vn",
            "WAREHOUSE_MANAGER",
            "ACTIVE",
        ),
        (
            "Phạm Quốc Bảo",
            "bao.pham@demo.vn",
            "WAREHOUSE_STAFF",
            "ACTIVE",
        ),
        ("Võ Thu Hà", "ha.vo@demo.vn", "ACCOUNTANT", "ACTIVE"),
        ("Đặng Minh Tuấn", "tuan.dang@demo.vn", "DRIVER", "INACTIVE"),
    ];

    rows.iter()
        .enumerate()
        .map(|(index, (name, email, role, status))| {
            json!({
                "id": format!("user-{}", index + 1),
                "fullName": name,
                "email": email,
                "phone": format!("0912345{:03}", 670 + index),
                "role": role,
                "status": status,
                "lastLogin": day(index % 5),
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

fn seed_roles() -> Vec<Value> {
    let rows = [
        ("TENANT_ADMIN", "Quản trị tenant", true, vec!["*"]),
        (
            "LOGISTICS_MANAGER",
            "Quản lý vận tải",
            true,
            vec![
                "trips:read",
                "trips:dispatch",
                "vehicles:manage",
                "orders:read",
            ],
        ),
        (
            "WAREHOUSE_MANAGER",
            "Quản lý kho",
            true,
            vec!["inventory:read", "inventory:adjust", "warehouses:manage"],
        ),
        (
            "WAREHOUSE_STAFF",
            "Nhân viên kho",
            true,
            vec!["inventory:read", "tasks:read", "pack-station:scan"],
        ),
        (
            "ACCOUNTANT",
            "Kế toán",
            false,
            vec!["billing:read", "reports:read"],
        ),
        (
            "DRIVER",
            "Tài xế",
            true,
            vec!["trips:read", "mobile:sync:pull"],
        ),
    ];

    rows.iter()
        .enumerate()
        .map(|(index, (name, description, builtin, permissions))| {
            json!({
                "id": format!("role-{}", index + 1),
                "name": name,
                "description": description,
                "isSystemDefault": builtin,
                "permissions": permissions,
                "memberCount": 2 + index,
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

fn seed_branches() -> Vec<Value> {
    let rows = [
        (
            "CN-HCM",
            "Chi nhánh Hồ Chí Minh",
            "12 Lê Lợi, Quận 1",
            "HUB",
        ),
        (
            "CN-HN",
            "Chi nhánh Hà Nội",
            "45 Nguyễn Huệ, Hoàn Kiếm",
            "HUB",
        ),
        (
            "CN-DN",
            "Chi nhánh Đà Nẵng",
            "88 Bạch Đằng, Hải Châu",
            "SPOKE",
        ),
        (
            "CN-CT",
            "Chi nhánh Cần Thơ",
            "7 Hòa Bình, Ninh Kiều",
            "SPOKE",
        ),
    ];

    rows.iter()
        .enumerate()
        .map(|(index, (code, name, address, branch_type))| {
            json!({
                "id": format!("branch-{}", index + 1),
                "code": code,
                "name": name,
                "address": address,
                "type": branch_type,
                "status": "ACTIVE",
                "lat": 10.77 + index as f64 * 0.4,
                "lng": 106.69 + index as f64 * 0.5,
                "capacityCbm": 1200.0 - index as f64 * 150.0,
                "managerId": format!("user-{}", index + 1),
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

fn seed_warehouses() -> Vec<Value> {
    let rows = [
        (
            "KHO-HCM-01",
            "Kho trung tâm Hồ Chí Minh",
            "KCN Tân Bình, TP.HCM",
        ),
        ("KHO-HN-01", "Kho trung tâm Hà Nội", "KCN Sài Đồng, Hà Nội"),
        ("KHO-DN-01", "Kho miền Trung", "KCN Hòa Khánh, Đà Nẵng"),
    ];

    rows.iter()
        .enumerate()
        .map(|(index, (code, name, address))| {
            json!({
                "id": format!("warehouse-{}", index + 1),
                "code": code,
                "name": name,
                "address": address,
                "status": "ACTIVE",
                "managerId": format!("user-{}", index + 3),
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

fn seed_products() -> Vec<Value> {
    let rows = [
        ("SP-ARO-001", "Áo thun cotton nam", 0.25, 0.0012),
        ("SP-QUA-002", "Quần jean nữ", 0.55, 0.0021),
        ("SP-GIA-003", "Giày sneaker", 0.85, 0.0055),
        ("SP-TUI-004", "Túi xách da", 0.65, 0.0040),
        ("SP-NON-005", "Nón lưỡi trai", 0.15, 0.0008),
        ("SP-VOT-006", "Vớ cotton (đôi)", 0.05, 0.0002),
        ("SP-AOK-007", "Áo khoác gió", 0.40, 0.0018),
        ("SP-KHA-008", "Khăn choàng", 0.20, 0.0010),
        ("SP-DON-009", "Đồng hồ đeo tay", 0.12, 0.0003),
        ("SP-VI-010", "Ví da nam", 0.18, 0.0006),
    ];

    rows.iter()
        .enumerate()
        .map(|(index, (sku, name, weight, volume))| {
            json!({
                "id": format!("product-{}", index + 1),
                "sku": sku,
                "name": name,
                "barcode": format!("89350000{:04}", 1000 + index),
                "categoryId": format!("category-{}", (index % 3) + 1),
                "weightKg": weight,
                "volumeCbm": volume,
                "description": "",
                "imageUrl": Value::Null,
                "status": if index == 9 { "INACTIVE" } else { "ACTIVE" },
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

fn seed_inventory() -> Vec<Value> {
    let quantities = [420, 180, 60, 0, 950, 15, 300, 720, 40, 8];
    let skus = [
        "SP-ARO-001",
        "SP-QUA-002",
        "SP-GIA-003",
        "SP-TUI-004",
        "SP-NON-005",
        "SP-VOT-006",
        "SP-AOK-007",
        "SP-KHA-008",
        "SP-DON-009",
        "SP-VI-010",
    ];

    quantities
        .iter()
        .enumerate()
        .map(|(index, quantity)| {
            json!({
                "id": format!("inventory-{}", index + 1),
                "productId": format!("product-{}", index + 1),
                "productSku": skus[index],
                "warehouseId": format!("warehouse-{}", (index % 3) + 1),
                "binId": format!("bin-{}-{}", (index % 3) + 1, index + 1),
                "batchNumber": format!("LOT-2026{:02}", index + 1),
                "lpn": format!("LPN{:06}", 1000 + index),
                "quantityOnHand": quantity,
                "quantityAllocated": if index % 2 == 0 { 10 } else { 0 },
                "minQuantity": 20,
                "maxQuantity": 500,
                "status": if *quantity == 0 { "OUT_OF_STOCK" } else if *quantity < 20 { "LOW_STOCK" } else { "AVAILABLE" },
                "version": 1,
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

fn seed_cycle_counts() -> Vec<Value> {
    let statuses = ["PENDING", "IN_PROGRESS", "COMPLETED"];
    (0..4)
        .map(|index| {
            json!({
                "id": format!("cycle-count-{}", index + 1),
                "warehouseId": format!("warehouse-{}", (index % 3) + 1),
                "status": statuses[index % statuses.len()],
                "scheduledAt": day(index),
                "countedItems": if statuses[index % statuses.len()] == "COMPLETED" { 120 } else { 0 },
                "varianceItems": if index == 2 { 3 } else { 0 },
                "createdAt": day(index),
                "updatedAt": day(index),
            })
        })
        .collect()
}

fn seed_adjustments() -> Vec<Value> {
    let reasons = ["DAMAGED", "LOST", "FOUND", "MISCOUNT"];
    let changes = [-6, -2, 4, -1, -10, 2, -3];
    changes
        .iter()
        .enumerate()
        .map(|(index, change)| {
            json!({
                "id": format!("adjustment-{}", index + 1),
                "productSku": format!("SP-{:03}", index + 1),
                "warehouseId": format!("warehouse-{}", (index % 3) + 1),
                "quantityChange": change,
                "reasonCode": reasons[index % reasons.len()],
                "note": "Kiểm kê định kỳ ca sáng.",
                "createdAt": day(index),
            })
        })
        .collect()
}

fn seed_pack_logs() -> Vec<Value> {
    (0..6)
        .map(|index| {
            json!({
                "id": format!("pack-log-{}", index + 1),
                "orderId": format!("order-{}", index + 1),
                "warehouseId": format!("warehouse-{}", (index % 3) + 1),
                "deviceId": format!("SCALE-{:02}", index + 1),
                "weightGrams": 1250 + index * 180,
                "createdAt": day(index),
            })
        })
        .collect()
}

fn seed_equipment_logs() -> Vec<Value> {
    let codes = ["Xe đẩy tay", "Máy quét mã", "Cân điện tử", "Xe nâng"];
    (0..5)
        .map(|index| {
            json!({
                "id": format!("equipment-log-{}", index + 1),
                "equipmentCode": format!("{}-{:02}", codes[index % codes.len()], index + 1),
                "staffId": format!("user-{}", (index % 4) + 3),
                "warehouseId": format!("warehouse-{}", (index % 3) + 1),
                "checkedOutAt": day(index),
                "returnedAt": if index % 3 == 2 { day(index) } else { String::new() },
                "status": if index % 3 == 2 { "RETURNED" } else { "CHECKED_OUT" },
            })
        })
        .collect()
}

fn seed_api_keys() -> Vec<Value> {
    let rows = [
        ("ERP nội bộ", "slg_live_erp_", true),
        ("Đối tác vận chuyển", "slg_live_carrier_", true),
        ("Báo cáo BI", "slg_live_bi_", false),
    ];
    rows.iter()
        .enumerate()
        .map(|(index, (name, prefix, active))| {
            json!({
                "id": format!("api-key-{}", index + 1),
                "name": name,
                "prefix": format!("{}{:04}", prefix, 1200 + index),
                "isActive": active,
                "createdAt": day(index),
                "revokedAt": if *active { String::new() } else { day(index + 1) },
            })
        })
        .collect()
}

fn seed_trips() -> Vec<Value> {
    let statuses = [
        "PLANNED",
        "DISPATCHED",
        "IN_PROGRESS",
        "COMPLETED",
        "CANCELLED",
    ];

    let routes = [
        ("Kho Bình Tân", "Kho Thủ Đức"),
        ("Kho Tân Bình", "Chợ Lớn, Quận 5"),
        ("Kho Thủ Đức", "Kho Cát Lái"),
        ("Kho Bình Chánh", "Kho Bình Tân"),
    ];

    (0..8)
        .map(|index| {
            let (origin, destination) = routes[index % routes.len()];
            json!({
                "id": format!("trip-{}", index + 1),
                "tripCode": format!("TRP-{:04}", 1200 + index),
                "vehicleId": format!("vehicle-{}", (index % 4) + 1),
                "driverId": format!("driver-{}", (index % 4) + 1),
                "origin": origin,
                "destination": destination,
                "status": statuses[index % statuses.len()],
                "totalWeightKg": 850.0 + index as f64 * 120.0,
                "totalVolumeCbm": 4.2 + index as f64 * 0.6,
                "estimatedDistanceKm": 120.0 + index as f64 * 15.0,
                "actualDistanceKm": if index % 5 == 3 { 132.0 + index as f64 * 15.0 } else { 0.0 },
                "aiOptimized": index % 2 == 0,
                "departureTime": if index > 0 { day(index % 5) } else { String::new() },
                "returnTime": if index % 5 == 3 { day(index % 5) } else { String::new() },
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

/// Điểm dừng của chuyến — app tài xế đọc theo `tripId`.
fn seed_trip_stops() -> Vec<Value> {
    let addresses = [
        "12 Lê Lợi, Quận 1, TP.HCM",
        "45 Nguyễn Huệ, Quận 1, TP.HCM",
        "88 Cách Mạng Tháng 8, Quận 3, TP.HCM",
        "21 Trần Hưng Đạo, Quận 5, TP.HCM",
    ];

    (1..=8)
        .flat_map(|trip| {
            (0..3).map(move |index| {
                let delivered = index == 0 && trip % 3 == 0;
                json!({
                    "id": format!("stop-{trip}-{}", index + 1),
                    "tripId": format!("trip-{trip}"),
                    "deliveryId": format!("delivery-{trip}-{}", index + 1),
                    "sequence": index + 1,
                    "address": addresses[(trip + index) % addresses.len()],
                    "status": if delivered { "DELIVERED" } else if index == 0 { "ARRIVED" } else { "PENDING" },
                    "codAmountExpected": 420_000 + index * 180_000,
                    "createdAt": day(trip % 5),
                })
            })
        })
        .collect()
}

fn seed_vehicles() -> Vec<Value> {
    let rows = [
        ("51C-123.45", "TRUCK_5T", 5000.0, 18.0, "AVAILABLE"),
        ("51C-678.90", "TRUCK_2T", 2000.0, 9.0, "IN_USE"),
        ("51C-246.80", "VAN_1T", 1000.0, 5.0, "AVAILABLE"),
        ("51C-135.79", "TRUCK_8T", 8000.0, 26.0, "MAINTENANCE"),
    ];

    rows.iter()
        .enumerate()
        .map(
            |(index, (plate, vehicle_type, capacity_kg, capacity_cbm, status))| {
                json!({
                    "id": format!("vehicle-{}", index + 1),
                    "plateNumber": plate,
                    "type": vehicle_type,
                    "capacityKg": capacity_kg,
                    "capacityCbm": capacity_cbm,
                    "status": status,
                    "createdAt": day(index % 5),
                    "updatedAt": day(index % 5),
                })
            },
        )
        .collect()
}

fn seed_drivers() -> Vec<Value> {
    let rows = [
        (
            "Nguyễn Văn Hùng",
            "0911223344",
            "C",
            "AVAILABLE",
            "51C-123.45",
        ),
        ("Trần Đức Long", "0922334455", "C", "ON_TRIP", "51C-678.90"),
        ("Lê Quốc Khánh", "0933445566", "B2", "AVAILABLE", ""),
        ("Phạm Anh Dũng", "0944556677", "C", "OFF_DUTY", ""),
    ];

    rows.iter()
        .enumerate()
        .map(|(index, (name, phone, license_class, status, vehicle))| {
            json!({
                "id": format!("driver-{}", index + 1),
                "userId": format!("user-{}", index + 1),
                "name": name,
                "fullName": name,
                "phone": phone,
                "licenseClass": license_class,
                "licenseNumber": format!("{}-{:06}", license_class, 100200 + index),
                "licenseExpiry": "2028-06-30T00:00:00.000Z",
                "vehicleAssigned": vehicle,
                "status": status,
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

fn seed_returns() -> Vec<Value> {
    let statuses = [
        "PENDING",
        "APPROVED",
        "PICKUP_SCHEDULED",
        "INSPECTED",
        "REFUNDED",
        "REJECTED",
    ];

    (0..7)
        .map(|index| {
            let status = statuses[index % statuses.len()];
            json!({
                "id": format!("return-{}", index + 1),
                "returnCode": format!("RET-{:04}", 3400 + index),
                "orderId": format!("order-{}", index + 1),
                "status": status,
                "returnType": if index % 2 == 0 { "REFUND" } else { "EXCHANGE" },
                "reasonNote": "Hàng bị lỗi đường may",
                "approvedItems": [],
                "refunds": [],
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

fn seed_notifications() -> Vec<Value> {
    let rows = [
        ("Đơn SLG-20261205-000101 đã giao", "ORDER", false),
        ("Tồn kho SP-QUA-002 dưới định mức", "INVENTORY", false),
        ("Cảnh báo SOS từ tài xế Trần Đức Long", "SOS", true),
        ("Quyết toán COD tháng 11 đã duyệt", "FINANCE", true),
        ("Tài xế Lê Quốc Khánh cập nhật bằng lái", "DRIVER", true),
    ];

    rows.iter()
        .enumerate()
        .map(|(index, (message, kind, read))| {
            json!({
                "id": format!("notification-{}", index + 1),
                "message": message,
                "type": kind,
                "status": if *read { "READ" } else { "UNREAD" },
                "read": read,
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

fn seed_invoices() -> Vec<Value> {
    let statuses = ["PAID", "PENDING", "OVERDUE", "VOID"];
    let clients = [
        "Công ty TNHH An Phát",
        "Cửa hàng Minh Anh",
        "Chuỗi bán lẻ SunMart",
    ];

    (0..6)
        .map(|index| {
            json!({
                "id": format!("invoice-{}", index + 1),
                "invoiceNumber": format!("INV-2026{:04}", 500 + index),
                "planName": "Gói Vận hành",
                "clientName": clients[index % clients.len()],
                "amount": 4_200_000 + index as i64 * 850_000,
                "status": statuses[index % statuses.len()],
                "issuedAt": day(index % 5),
                "dueDate": day(index % 5),
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

fn seed_flags() -> Vec<Value> {
    let rows = [
        ("new-checkout", "Bật luồng đặt hàng mới", true),
        ("auto-dispatch", "Tự động điều phối chuyến", false),
        ("cod-reconcile-v2", "Đối soát COD phiên bản 2", false),
        ("wave-batching", "Gộp wave theo tuyến", true),
    ];

    rows.iter()
        .enumerate()
        .map(|(index, (key, description, enabled))| {
            json!({
                "id": format!("flag-{}", index + 1),
                "key": key,
                "description": description,
                "enabled": enabled,
                "status": if *enabled { "ENABLED" } else { "DISABLED" },
                "rolloutPercentage": if *enabled { 100 } else { 0 },
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

fn seed_audit_logs() -> Vec<Value> {
    let rows = [
        ("ORDER_CREATED", "order", "lan.nguyen@demo.vn"),
        ("ORDER_STATUS_CHANGED", "order", "minh.tran@demo.vn"),
        ("INVENTORY_ADJUSTED", "inventory", "yen.le@demo.vn"),
        ("USER_INVITED", "user", "lan.nguyen@demo.vn"),
        ("TRIP_DISPATCHED", "trip", "minh.tran@demo.vn"),
        ("INVOICE_PAID", "invoice", "ha.vo@demo.vn"),
        ("RETURN_APPROVED", "return", "yen.le@demo.vn"),
    ];

    rows.iter()
        .enumerate()
        .map(|(index, (action, resource_type, actor))| {
            json!({
                "id": format!("audit-{}", index + 1),
                "action": action,
                "resourceType": resource_type,
                "resourceId": format!("{resource_type}-{}", index + 1),
                "actorEmail": actor,
                "actorId": format!("user-{}", (index % 6) + 1),
                "ipAddress": format!("10.0.0.{}", 10 + index),
                "createdAt": day(index % 5),
            })
        })
        .collect()
}

fn seed_sos() -> Vec<Value> {
    let rows = [
        ("SOS-0001", "OPEN", "Xe hỏng giữa đường, cần hỗ trợ"),
        (
            "SOS-0002",
            "ACKNOWLEDGED",
            "Khách không nhận hàng, yêu cầu hỗ trợ",
        ),
        ("SOS-0003", "RESOLVED", "Đã xử lý xong"),
    ];

    rows.iter()
        .enumerate()
        .map(|(index, (code, status, message))| {
            json!({
                "id": format!("sos-{}", index + 1),
                "sosCode": code,
                "status": status,
                "message": message,
                "driverId": format!("driver-{}", index + 1),
                "tripId": format!("trip-{}", index + 1),
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

fn seed_expenses() -> Vec<Value> {
    let driver_names = [
        "Nguyễn Văn Hùng",
        "Trần Đức Long",
        "Lê Quốc Khánh",
        "Phạm Anh Dũng",
    ];
    let rows = [
        ("FUEL", 850_000, "Đổ dầu tại Petrolimex"),
        ("TOLL", 240_000, "Phí cầu đường cao tốc"),
        ("PARKING", 60_000, "Gửi xe bãi kho"),
        ("MAINTENANCE", 1_450_000, "Thay lốp xe"),
        ("ALLOWANCE", 300_000, "Phụ cấp chuyến"),
        ("OTHER", 120_000, "Chi phí khác"),
    ];

    rows.iter()
        .enumerate()
        .map(|(index, (category, amount, note))| {
            json!({
                "id": format!("expense-{}", index + 1),
                "category": category,
                "amount": amount,
                "note": note,
                "status": if index % 4 == 3 { "PENDING" } else { "APPROVED" },
                "driverId": format!("driver-{}", (index % 4) + 1),
                "driverName": driver_names[index % driver_names.len()],
                "tripId": format!("trip-{}", (index % 4) + 1),
                "tripCode": format!("TRP-{:04}", 1200 + (index % 4)),
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

fn seed_tasks() -> Vec<Value> {
    let statuses = ["PENDING", "IN_PROGRESS", "COMPLETED", "CANCELLED"];
    let kinds = ["PICK", "PUTAWAY", "PACK", "COUNT"];

    (0..12)
        .map(|index| {
            json!({
                "id": format!("task-{}", index + 1),
                "code": format!("TSK-{:04}", 7700 + index),
                "type": kinds[index % kinds.len()],
                "status": statuses[index % statuses.len()],
                "warehouseId": format!("warehouse-{}", (index % 3) + 1),
                "assigneeId": format!("user-{}", (index % 4) + 3),
                "priority": if index % 3 == 0 { "HIGH" } else { "NORMAL" },
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

fn seed_waves() -> Vec<Value> {
    let statuses = ["PLANNED", "ALLOCATED", "PICKING", "COMPLETED"];

    (0..5)
        .map(|index| {
            json!({
                "id": format!("wave-{}", index + 1),
                "waveNumber": format!("WAV-{:04}", 2100 + index),
                "status": statuses[index % statuses.len()],
                "warehouseId": format!("warehouse-{}", (index % 3) + 1),
                "totalOrders": 12 + index * 3,
                "totalItems": 40 + index * 9,
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

fn seed_geofences() -> Vec<Value> {
    let rows = [
        ("Vùng kho Tân Bình", "WAREHOUSE"),
        ("Vùng giao Quận 1", "DELIVERY"),
        ("Vùng giao Quận 7", "DELIVERY"),
        ("Vùng cấm tải trọng", "RESTRICTED"),
    ];

    rows.iter()
        .enumerate()
        .map(|(index, (name, zone_type))| {
            json!({
                "id": format!("geofence-{}", index + 1),
                "name": name,
                "zoneType": zone_type,
                "isActive": index != 3,
                "polygon": {
                    "type": "Polygon",
                    "coordinates": [[
                        [106.652 + index as f64 * 0.01, 10.801],
                        [106.662 + index as f64 * 0.01, 10.801],
                        [106.662 + index as f64 * 0.01, 10.811],
                        [106.652 + index as f64 * 0.01, 10.811],
                        [106.652 + index as f64 * 0.01, 10.801]
                    ]]
                },
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

fn seed_clients() -> Vec<Value> {
    let rows = [
        ("Công ty TNHH An Phát", "anphat@client.vn", 45_000_000),
        ("Cửa hàng Minh Anh", "minhanh@client.vn", 12_500_000),
        ("Chuỗi bán lẻ SunMart", "sunmart@client.vn", 88_000_000),
    ];

    rows.iter()
        .enumerate()
        .map(|(index, (name, email, credit))| {
            json!({
                "id": format!("client-{}", index + 1),
                "name": name,
                "email": email,
                "creditLimit": credit,
                "status": "ACTIVE",
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

fn seed_plans() -> Vec<Value> {
    let rows = [
        ("Gói Cơ bản", "BASIC", 1_900_000.0, 10, 3, 10, 2),
        ("Gói Vận hành", "OPS", 4_900_000.0, 25, 5, 20, 1),
        (
            "Gói Doanh nghiệp",
            "ENTERPRISE",
            9_900_000.0,
            100,
            20,
            80,
            0,
        ),
    ];
    rows.iter()
        .enumerate()
        .map(
            |(index, (name, code, price, users, warehouses, vehicles, tenants))| {
                json!({
                    "id": format!("plan-{}", index + 1),
                    "name": name,
                    "code": code,
                    "priceMonthly": price,
                    "maxUsers": users,
                    "maxWarehouses": warehouses,
                    "maxVehicles": vehicles,
                    "featuresJson": "{}",
                    "isActive": index != 2,
                    "tenantCount": tenants,
                    "createdAt": day(index),
                    "updatedAt": day(index),
                })
            },
        )
        .collect()
}

fn seed_tenants() -> Vec<Value> {
    let rows = [
        (
            "SmartLogi Demo",
            "demo_logistics_vn",
            "ACTIVE",
            "Gói Vận hành",
        ),
        ("An Phát Logistics", "an_phat", "ACTIVE", "Gói Cơ bản"),
        ("SunMart Retail", "sunmart", "PENDING", "Gói Vận hành"),
        ("Minh Anh Shop", "minh_anh", "SUSPENDED", "Gói Cơ bản"),
    ];

    rows.iter()
        .enumerate()
        .map(|(index, (name, slug, status, plan))| {
            json!({
                "id": format!("tenant-{}", index + 1),
                "name": name,
                "slug": slug,
                "dbSchemaName": slug,
                "planName": plan,
                "maxUsers": 10 + index * 5,
                "maxWarehouses": 3 + index,
                "maxVehicles": 10 + index * 4,
                "status": status,
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

fn seed_ai_models() -> Vec<Value> {
    let rows = [
        ("Dự báo nhu cầu", "demand-v1", "DEMAND", 0.87, true),
        ("Dự báo nhu cầu", "demand-v0", "DEMAND", 0.79, false),
        ("Tối ưu tuyến", "routing-v1", "ROUTING", 0.91, true),
    ];

    rows.iter()
        .enumerate()
        .map(|(index, (name, version, kind, accuracy, current))| {
            json!({
                "id": format!("model-{}", index + 1),
                "name": name,
                "version": version,
                "type": kind,
                "accuracy": accuracy,
                "modelPath": format!("models/{version}.bin"),
                "isCurrent": current,
                "trainedAt": day(index % 5),
                "metadata": "{}",
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

fn seed_ai_feedbacks() -> Vec<Value> {
    let rows = [
        ("demand-v1", "PRODUCT", "120", "150", false),
        ("routing-v1", "TRIP", "60 km", "72 km", true),
        ("demand-v1", "PRODUCT", "80", "75", true),
    ];

    rows.iter()
        .enumerate()
        .map(
            |(index, (model, resource_type, prediction, corrected, used))| {
                json!({
                    "id": format!("feedback-{}", index + 1),
                    "modelId": model,
                    "resourceType": resource_type,
                    "resourceId": format!("{resource_type}-{}", index + 1),
                    "aiPrediction": prediction,
                    "humanCorrected": corrected,
                    "confidence": 0.9,
                    "isUsedForTrain": used,
                    "createdAt": day(index % 5),
                })
            },
        )
        .collect()
}

fn seed_client_webhooks() -> Vec<Value> {
    let rows = [
        (
            "https://hooks.anphat.vn/smartlogi",
            vec!["order.created", "order.status_changed"],
            true,
        ),
        (
            "https://sunmart.vn/api/webhooks/logistics",
            vec!["order.status_changed"],
            false,
        ),
    ];

    rows.iter()
        .enumerate()
        .map(|(index, (url, events, active))| {
            json!({
                "id": format!("webhook-{}", index + 1),
                "url": url,
                "events": events,
                "isActive": active,
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

fn seed_return_reasons() -> Vec<Value> {
    let rows = [
        ("DAMAGED", "Hàng hư hỏng"),
        ("WRONG_ITEM", "Giao sai sản phẩm"),
        ("NOT_RECEIVED", "Khách không nhận"),
        ("OTHER", "Lý do khác"),
    ];

    rows.iter()
        .enumerate()
        .map(|(index, (code, name))| {
            json!({
                "id": format!("reason-{}", index + 1),
                "code": code,
                "name": name,
                "description": "",
                "isActive": true,
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_is_deterministic() {
        let mut first = BTreeMap::new();
        let mut second = BTreeMap::new();
        populate(&mut first);
        populate(&mut second);
        assert_eq!(first, second);
    }

    #[test]
    fn order_codes_follow_the_documented_pattern() {
        let mut collections = BTreeMap::new();
        populate(&mut collections);
        let orders = collections.get("orders").expect("orders");
        for order in orders {
            let code = order
                .get("trackingCode")
                .and_then(Value::as_str)
                .unwrap_or("");
            assert!(code.starts_with("SLG-20261205-"), "mã sai: {code}");
            assert_eq!(code.len(), 19);
        }
    }

    #[test]
    fn order_statuses_are_in_the_documented_set() {
        let allowed = [
            "NEW",
            "UNASSIGNED",
            "PENDING_PICKUP",
            "PICKING",
            "PACKED",
            "IN_TRANSIT",
            "OUT_FOR_DELIVERY",
            "DELIVERED",
            "FAILED",
            "RETURN_REQUESTED",
            "RETURNED",
            "CANCELLED",
        ];
        for order in seed_orders() {
            let status = order.get("status").and_then(Value::as_str).unwrap_or("");
            assert!(allowed.contains(&status), "trạng thái lạ: {status}");
        }
    }

    /// App tài xế hiển thị "origin → destination"; seed thiếu hai field này thì
    /// danh sách chuyến ra mũi tên trống. Ghim bằng test.
    #[test]
    fn trips_carry_origin_and_destination() {
        for trip in seed_trips() {
            for key in ["origin", "destination"] {
                let value = trip.get(key).and_then(Value::as_str).unwrap_or("");
                assert!(!value.is_empty(), "trip thiếu {key}: {trip}");
            }
        }
    }

    /// Mỗi chuyến phải có điểm dừng: màn hình chi tiết chuyến của tài xế dựa
    /// vào đó. Điểm dừng trỏ đúng `tripId` đang tồn tại.
    #[test]
    fn every_trip_has_stops_pointing_back() {
        let trips: Vec<String> = seed_trips()
            .iter()
            .filter_map(|trip| trip.get("id").and_then(Value::as_str).map(str::to_string))
            .collect();
        let stops = seed_trip_stops();
        for trip_id in &trips {
            assert!(
                stops
                    .iter()
                    .any(|stop| stop.get("tripId").and_then(Value::as_str) == Some(trip_id)),
                "chuyến {trip_id} không có điểm dừng"
            );
        }
        for stop in &stops {
            let trip_id = stop.get("tripId").and_then(Value::as_str).unwrap_or("");
            assert!(
                trips.iter().any(|id| id == trip_id),
                "điểm dừng mồ côi: {trip_id}"
            );
        }
    }

    #[test]
    fn inventory_flags_low_and_out_of_stock() {
        let rows = seed_inventory();
        assert!(rows.iter().any(|row| row["status"] == "LOW_STOCK"));
        assert!(rows.iter().any(|row| row["status"] == "OUT_OF_STOCK"));
    }

    #[test]
    fn timestamps_are_iso_8601() {
        for order in seed_orders() {
            let created = order.get("createdAt").and_then(Value::as_str).unwrap_or("");
            assert!(
                chrono_like_iso(created),
                "createdAt không phải ISO: {created}"
            );
        }
    }

    /// Kiểm tối thiểu: `YYYY-MM-DDTHH:MM:SS(.sss)Z`. Không kéo crate `chrono`
    /// vào crate wasm chỉ để so chuỗi.
    fn chrono_like_iso(value: &str) -> bool {
        value.len() >= 20
            && value.as_bytes().get(4) == Some(&b'-')
            && value.as_bytes().get(7) == Some(&b'-')
            && value.as_bytes().get(10) == Some(&b'T')
            && value.ends_with('Z')
    }
}
