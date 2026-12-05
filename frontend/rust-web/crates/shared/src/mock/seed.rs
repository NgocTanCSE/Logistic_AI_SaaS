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
    put("users", list(seed_users()));
    put("roles", list(seed_roles()));
    put("branches", list(seed_branches()));
    put("warehouses", list(seed_warehouses()));
    put("products", list(seed_products()));
    put("inventory", list(seed_inventory()));
    put("trips", list(seed_trips()));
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

fn seed_users() -> Vec<Value> {
    let rows = [
        ("Nguyễn Thị Lan", "lan.nguyen@demo.vn", "TENANT_ADMIN", "ACTIVE"),
        ("Trần Văn Minh", "minh.tran@demo.vn", "LOGISTICS_MANAGER", "ACTIVE"),
        ("Lê Hoàng Yến", "yen.le@demo.vn", "WAREHOUSE_MANAGER", "ACTIVE"),
        ("Phạm Quốc Bảo", "bao.pham@demo.vn", "WAREHOUSE_STAFF", "ACTIVE"),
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
            vec!["trips:read", "trips:dispatch", "vehicles:manage", "orders:read"],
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
        ("ACCOUNTANT", "Kế toán", false, vec!["billing:read", "reports:read"]),
        ("DRIVER", "Tài xế", true, vec!["trips:read", "mobile:sync:pull"]),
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
        ("CN-HCM", "Chi nhánh Hồ Chí Minh", "12 Lê Lợi, Quận 1", "HUB"),
        ("CN-HN", "Chi nhánh Hà Nội", "45 Nguyễn Huệ, Hoàn Kiếm", "HUB"),
        ("CN-DN", "Chi nhánh Đà Nẵng", "88 Bạch Đằng, Hải Châu", "SPOKE"),
        ("CN-CT", "Chi nhánh Cần Thơ", "7 Hòa Bình, Ninh Kiều", "SPOKE"),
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
        ("KHO-HCM-01", "Kho trung tâm Hồ Chí Minh", "KCN Tân Bình, TP.HCM"),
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
        ("SP- AO-007", "Áo khoác gió", 0.40, 0.0018),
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

    quantities
        .iter()
        .enumerate()
        .map(|(index, quantity)| {
            json!({
                "id": format!("inventory-{}", index + 1),
                "productId": format!("product-{}", index + 1),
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

fn seed_trips() -> Vec<Value> {
    let statuses = ["PLANNED", "DISPATCHED", "IN_PROGRESS", "COMPLETED", "CANCELLED"];

    (0..8)
        .map(|index| {
            json!({
                "id": format!("trip-{}", index + 1),
                "tripCode": format!("TRP-{:04}", 1200 + index),
                "vehicleId": format!("vehicle-{}", (index % 4) + 1),
                "driverId": format!("driver-{}", (index % 4) + 1),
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

fn seed_vehicles() -> Vec<Value> {
    let rows = [
        ("51C-123.45", "TRUCK_5T", 5000.0, 18.0, "AVAILABLE"),
        ("51C-678.90", "TRUCK_2T", 2000.0, 9.0, "IN_USE"),
        ("51C-246.80", "VAN_1T", 1000.0, 5.0, "AVAILABLE"),
        ("51C-135.79", "TRUCK_8T", 8000.0, 26.0, "MAINTENANCE"),
    ];

    rows.iter()
        .enumerate()
        .map(|(index, (plate, vehicle_type, capacity_kg, capacity_cbm, status))| {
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
        })
        .collect()
}

fn seed_drivers() -> Vec<Value> {
    let rows = [
        ("Nguyễn Văn Hùng", "0911223344", "C", "AVAILABLE"),
        ("Trần Đức Long", "0922334455", "C", "ON_TRIP"),
        ("Lê Quốc Khánh", "0933445566", "B2", "AVAILABLE"),
        ("Phạm Anh Dũng", "0944556677", "C", "OFFLINE"),
    ];

    rows.iter()
        .enumerate()
        .map(|(index, (name, phone, license_class, status))| {
            json!({
                "id": format!("driver-{}", index + 1),
                "userId": format!("user-{}", index + 1),
                "fullName": name,
                "phone": phone,
                "licenseClass": license_class,
                "licenseExpiry": "2028-06-30T00:00:00.000Z",
                "status": status,
                "createdAt": day(index % 5),
                "updatedAt": day(index % 5),
            })
        })
        .collect()
}

fn seed_returns() -> Vec<Value> {
    let statuses = ["PENDING", "APPROVED", "PICKUP_SCHEDULED", "INSPECTED", "REFUNDED", "REJECTED"];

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
    let clients = ["Công ty TNHH An Phát", "Cửa hàng Minh Anh", "Chuỗi bán lẻ SunMart"];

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
        ("SOS-0002", "ACKNOWLEDGED", "Khách không nhận hàng, yêu cầu hỗ trợ"),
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
                "status": "APPROVED",
                "driverId": format!("driver-{}", (index % 4) + 1),
                "tripId": format!("trip-{}", (index % 4) + 1),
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
        ("Vùng kho Tân Bình", 10.801, 106.652, 800.0),
        ("Vùng giao Quận 1", 10.776, 106.700, 1200.0),
        ("Vùng giao Quận 7", 10.734, 106.721, 1500.0),
    ];

    rows.iter()
        .enumerate()
        .map(|(index, (name, lat, lng, radius))| {
            json!({
                "id": format!("geofence-{}", index + 1),
                "name": name,
                "lat": lat,
                "lng": lng,
                "radiusMeters": radius,
                "status": "ACTIVE",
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
            let code = order.get("trackingCode").and_then(Value::as_str).unwrap_or("");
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
            assert!(chrono_like_iso(created), "createdAt không phải ISO: {created}");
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
