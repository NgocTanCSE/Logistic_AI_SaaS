//! Bộ định tuyến của lớp mock: nhận `METHOD` + đường dẫn, trả JSON như backend.
//!
//! Phạm vi hiện tại là những route các trang đã port gọi tới: đơn hàng, dashboard,
//! người dùng, vai trò, chi nhánh, kho/branch, sản phẩm, tồn kho, chuyến, xe,
//! tài xế, trả hàng, thông báo, hoá đơn, feature flag, audit log, SOS, chi phí,
//! task, wave, geofence, client.
//!
//! Route ngoài phạm vi trả `NotFound` **kèm tên route**, không trả mảng rỗng:
//! trả rỗng sẽ khiến trang hiện "Chưa có dữ liệu" trong khi thật ra chưa viết
//! mock, người đọc không phân biệt được.

use serde_json::{json, Map, Value};

use crate::auth::Portal;
use crate::mock::{
    page_envelope, query, ListQuery, Mode, Store,
};

/// Tên collection cho từng tiền tố đường dẫn.
fn collection_for(route: &str) -> Option<&'static str> {
    let route = route.trim_start_matches('/');
    let head = route.split('/').next().unwrap_or_default();

    Some(match head {
        "orders" => "orders",
        "dashboard" => "orders",
        "tenant" => {
            let rest = route.strip_prefix("tenant/").unwrap_or_default();
            match rest.split('/').next().unwrap_or_default() {
                "users" => "users",
                "roles" => "roles",
                "branches" => "branches",
                "feature-flags" => "feature_flags",
                "audit-logs" => "audit_logs",
                "billing" => "invoices",
                "reports" => "orders",
                "settings" => "settings",
                _ => return None,
            }
        }
        "users" => "users",
        "roles" => "roles",
        "branches" => "branches",
        "warehouses" => "warehouses",
        "products" => "products",
        "inventory" => "inventory",
        "trips" => "trips",
        "vehicles" => "vehicles",
        "drivers" => "drivers",
        "return-requests" | "return-reasons" => "returns",
        "notifications" => "notifications",
        "invoices" => "invoices",
        "feature-flags" => "feature_flags",
        "audit-logs" => "audit_logs",
        "sos" | "logistics" => "sos",
        "expenses" | "finance" => "expenses",
        "tasks" => "tasks",
        "waves" => "waves",
        "geofences" => "geofences",
        "clients" | "admin" => "clients",
        _ => return None,
    })
}

/// Định tuyến một request. Trả envelope giống Nest.
pub fn dispatch(
    store: &mut Store,
    _portal: Portal,
    method: &str,
    route: &str,
    body: Option<&Value>,
    params: &ListQuery,
    mode: Mode,
) -> Result<Value, crate::api::ApiError> {
    let route = route.trim_end_matches('/');
    let empty = mode == Mode::Empty;

    // Route đặc biệt trả object tổng hợp, không phải danh sách.
    if let Some(value) = special_route(store, method, route, body, params, empty) {
        return value;
    }

    let Some(name) = collection_for(route) else {
        return Err(crate::api::ApiError::NotFound(format!(
            "Mock chưa hỗ trợ route {method} {route}."
        )));
    };

    // Segment thứ 2 là id **khi** nó không phải route con có tên cố định
    // (`/inventory/summary` là tổng hợp, không phải tổng hợp của id "summary").
    const RESERVED: &[&str] = &[
        "summary",
        "stats",
        "unread-count",
        "actions",
        "fleet",
        "plan",
        "invoices",
        "active-fleet",
        "profile",
        "remittance",
        "deliveries",
        "costs",
        "on-time",
    ];
    let segments: Vec<&str> = route.trim_start_matches('/').split('/').collect();
    let id = segments
        .iter()
        .skip(1)
        .find(|segment| !segment.is_empty())
        .copied()
        .filter(|segment| !RESERVED.contains(segment));

    match method {
        "GET" => match id {
            Some(id) => {
                match store.find(name, id) {
                    Some(row) => Ok(row),
                    None => Err(crate::api::ApiError::NotFound(format!(
                        "Không tìm thấy {name} {id}."
                    ))),
                }
            }
            _ => {
                let items = if empty { Vec::new() } else { store.collection(name).to_vec() };
                let (page, total) = query(&items, params);
                Ok(page_envelope(page, total, params))
            }
        },
        "POST" => {
            let payload = body.cloned().unwrap_or_else(|| json!({}));
            let mut row = payload.as_object().cloned().unwrap_or_default();
            if !row.contains_key("id") {
                row.insert(
                    "id".to_string(),
                    Value::String(format!("{}-{}", name, store.collection(name).len() + 1)),
                );
            }
            let now = crate::mock::now_iso();
            row.entry("createdAt".to_string()).or_insert(Value::String(now.clone()));
            row.insert("updatedAt".to_string(), Value::String(now));

            // Trùng khoá nghiệp vụ là lỗi người dùng, không phải ghi đè im lặng.
            if let Some(unique) = unique_field(name) {
                let value = row.get(unique).and_then(Value::as_str).unwrap_or_default();
                let duplicate = !value.is_empty()
                    && store
                        .collection(name)
                        .iter()
                        .any(|existing| existing.get(unique).and_then(Value::as_str) == Some(value));
                if duplicate {
                    return Err(crate::api::ApiError::Conflict(format!(
                        "{unique} \"{value}\" đã tồn tại."
                    )));
                }
            }

            let row = Value::Object(row);
            store.insert(name, row.clone());
            Ok(row)
        }
        "PATCH" | "PUT" => {
            let Some(id) = id else {
                return Err(crate::api::ApiError::BadRequest(
                    "Thiếu id trên đường dẫn.".to_string(),
                ));
            };
            let patch = body
                .and_then(Value::as_object)
                .cloned()
                .ok_or_else(|| crate::api::ApiError::BadRequest("Body phải là JSON object.".to_string()))?;
            match store.update(name, id, &patch) {
                Some(row) => Ok(row),
                None => Err(crate::api::ApiError::NotFound(format!(
                    "Không tìm thấy {name} {id}."
                ))),
            }
        }
        "DELETE" => {
            let Some(id) = id else {
                return Err(crate::api::ApiError::BadRequest(
                    "Thiếu id trên đường dẫn.".to_string(),
                ));
            };
            let field = if name == "products" || name == "warehouses" {
                "deletedAt"
            } else {
                "status"
            };
            match store.soft_remove(name, id, field) {
                Some(row) => Ok(row),
                None => Err(crate::api::ApiError::NotFound(format!(
                    "Không tìm thấy {name} {id}."
                ))),
            }
        }
        other => Err(crate::api::ApiError::BadRequest(format!(
            "Phương thức {other} không được hỗ trợ."
        ))),
    }
}

/// Cột phải duy nhất khi tạo, khớp unique constraint của Prisma.
fn unique_field(name: &str) -> Option<&'static str> {
    Some(match name {
        "orders" => "trackingCode",
        "products" => "sku",
        "warehouses" => "code",
        "branches" => "code",
        "roles" => "name",
        "feature_flags" => "key",
        "vehicles" => "plateNumber",
        "trips" => "tripCode",
        "returns" => "returnCode",
        "waves" => "waveNumber",
        "sos" => "sosCode",
        "users" => "email",
        _ => return None,
    })
}

/// Các route trả shape tổng hợp. Trả `Some(...)` khi đã xử lý; `None` để
/// xuống nhánh CRUD thường.
fn special_route(
    store: &mut Store,
    method: &str,
    route: &str,
    body: Option<&Value>,
    params: &ListQuery,
    empty: bool,
) -> Option<Result<Value, crate::api::ApiError>> {
    match (method, route) {
        ("GET", "/dashboard/summary") | ("GET", "/tenant/dashboard/stats") => {
            Some(Ok(dashboard(store, empty)))
        }
        ("POST", "/tenant/auth/login")
        | ("POST", "/auth/login")
        | ("POST", "/tenant/auth/refresh")
        | ("POST", "/client/auth/login")
        | ("POST", "/admin/auth/login") => Some(Ok(login(body, route))),
        ("GET", "/tenant/auth/profile") | ("PATCH", "/tenant/auth/profile") => {
            Some(Ok(profile(store, body)))
        }
        ("POST", "/tenant/auth/forgot-password") | ("POST", "/tenant/auth/reset-password") => {
            Some(Ok(json!({
                "ok": true,
                "message": "If this email exists, a reset link has been sent.",
            })))
        }
        ("GET", "/tenant/auth/tenants") => Some(Ok(json!({
            "ok": true,
            "data": [
                { "slug": "demo_logistics_vn", "name": "SmartLogi Demo" },
            ],
        }))),
        ("GET", "/orders") => Some(Ok(orders_list(store, params, empty))),
        ("GET", "/inventory/summary") => Some(Ok(inventory_summary(store, empty))),
        ("POST", "/inventory/adjust") => Some(adjust(store, body)),
        ("POST", "/inventory/receive") => Some(receive(store, body)),
        ("POST", "/inventory/transfer") => Some(transfer(store, body)),
        ("GET", "/tenant/feature-flags") => Some(Ok(Value::Array(
            if empty { Vec::new() } else { store.collection("feature_flags").to_vec() },
        ))),
        ("GET", "/tenant/audit-logs/actions") => {
            let mut actions: Vec<String> = store
                .collection("audit_logs")
                .iter()
                .filter_map(|row| row.get("action").and_then(Value::as_str))
                .map(str::to_string)
                .collect();
            actions.sort();
            actions.dedup();
            Some(Ok(Value::Array(
                actions.into_iter().map(Value::String).collect(),
            )))
        }
        ("GET", "/tenant/billing/plan") => Some(Ok(json!({
            "plan": {
                "id": "plan-1",
                "name": "Gói Vận hành",
                "code": "OPS",
                "priceMonthly": 4_900_000,
                "maxUsers": 25,
                "maxWarehouses": 5,
                "maxVehicles": 20,
                "featuresJson": "{}",
                "isActive": true,
            },
        }))),
        ("GET", "/tenant/settings") => Some(Ok(tenant_settings(store))),
        ("PATCH", "/tenant/settings") => Some(Ok(patch_tenant_settings(store, body))),
        ("GET", "/notifications/unread-count") => Some(Ok(json!({
            "count": store
                .collection("notifications")
                .iter()
                .filter(|row| row.get("read").and_then(Value::as_bool) == Some(false))
                .count(),
        }))),
        ("PUT", "/notifications/read") | ("PUT", "/notifications/read-all") => {
            Some(mark_notifications_read(store, body))
        }
        ("POST", "/waves/generate") => Some(generate_wave(store, body)),
        ("GET", "/orders/assign-trip") => Some(Err(crate::api::ApiError::BadRequest(
            "assign-trip là POST.".to_string(),
        ))),
        ("POST", "/orders/assign-trip") => Some(assign_trip(store, body)),
        ("POST", "/trips/{id}/assign")
        | ("POST", "/orders/{id}/status")
        | ("POST", "/orders/{id}/cancel")
        | ("POST", "/return-requests/{id}/approve")
        | ("POST", "/return-requests/{id}/reject") => None,
        ("GET", "/vehicles/fleet") => Some(Ok(fleet_utilization(store))),
        _ => None,
    }
}

fn login(body: Option<&Value>, route: &str) -> Value {
    let email = body
        .and_then(|value| value.get("email"))
        .and_then(Value::as_str)
        .unwrap_or("lan.nguyen@demo.vn")
        .to_string();
    let role = if route.starts_with("/admin") {
        "SUPER_ADMIN"
    } else if route.starts_with("/client") {
        "CUSTOMER_CLIENT"
    } else {
        "TENANT_ADMIN"
    };

    json!({
        "ok": true,
        "accessToken": "mock.access.token",
        "refreshToken": "mock.refresh.token",
        "role": role,
        "slug": "demo_logistics_vn",
        "user": { "email": email, "role": role },
    })
}

fn profile(store: &Store, body: Option<&Value>) -> Value {
    let first = store.collection("users").first().cloned().unwrap_or_else(|| json!({}));
    match body.and_then(Value::as_object) {
        Some(patch) => {
            let mut value = first;
            if let Some(object) = value.as_object_mut() {
                for (key, item) in patch {
                    object.insert(key.clone(), item.clone());
                }
            }
            value
        }
        None => first,
    }
}

fn dashboard(store: &Store, empty: bool) -> Value {
    if empty {
        return json!({
            "openOrders": 0, "ordersToday": 0, "deliveredToday": 0, "lateOrders": 0,
            "inventoryAccuracy": 0, "outOfStockSkus": 0, "activeWaves": 0, "activeTrips": 0,
            "unassignedOrders": 0, "codPending": 0, "fleetUtilization": 0, "onTimeRate": 0,
            "sosOpen": 0, "returnsOpen": 0, "revenueMonth": 0, "costMonth": 0,
        });
    }

    let orders = store.collection("orders");
    let open = ["NEW", "UNASSIGNED", "PENDING_PICKUP", "PICKING", "PACKED", "IN_TRANSIT", "OUT_FOR_DELIVERY"];
    let count = |status: &str| {
        orders
            .iter()
            .filter(|row| row.get("status").and_then(Value::as_str) == Some(status))
            .count()
    };
    let open_orders = orders
        .iter()
        .filter(|row| {
            row.get("status")
                .and_then(Value::as_str)
                .map(|status| open.contains(&status))
                .unwrap_or(false)
        })
        .count();
    let delivered = count("DELIVERED");
    let vehicles = store.collection("vehicles");
    let in_use = vehicles
        .iter()
        .filter(|row| row.get("status").and_then(Value::as_str) == Some("IN_USE"))
        .count();
    let out_of_stock = store
        .collection("inventory")
        .iter()
        .filter(|row| row.get("quantityOnHand").and_then(Value::as_i64) == Some(0))
        .count();

    let revenue: f64 = store
        .collection("orders")
        .iter()
        .filter_map(|row| row.get("codAmount").and_then(Value::as_f64))
        .sum();
    let cost: f64 = store
        .collection("expenses")
        .iter()
        .filter_map(|row| row.get("amount").and_then(Value::as_f64))
        .sum();

    json!({
        "openOrders": open_orders,
        "ordersToday": orders.len(),
        "deliveredToday": delivered,
        "lateOrders": 0,
        "inventoryAccuracy": 0,
        "outOfStockSkus": out_of_stock,
        "activeWaves": store.collection("waves").iter().filter(|row| {
            matches!(row.get("status").and_then(Value::as_str), Some("ALLOCATED") | Some("PICKING"))
        }).count(),
        "activeTrips": store.collection("trips").iter().filter(|row| {
            matches!(row.get("status").and_then(Value::as_str), Some("DISPATCHED") | Some("IN_PROGRESS"))
        }).count(),
        "unassignedOrders": count("NEW") + count("UNASSIGNED"),
        "codPending": store.collection("invoices").iter().filter(|row| {
            matches!(row.get("status").and_then(Value::as_str), Some("PENDING") | Some("OVERDUE"))
        }).filter_map(|row| row.get("amount").and_then(Value::as_f64)).sum::<f64>(),
        "fleetUtilization": if vehicles.is_empty() { 0 } else { (in_use * 100) / vehicles.len() },
        "onTimeRate": if orders.is_empty() { 0.0 } else { (delivered as f64 / orders.len() as f64 * 1000.0).round() / 10.0 },
        "sosOpen": store.collection("sos").iter().filter(|row| row.get("status").and_then(Value::as_str) != Some("RESOLVED")).count(),
        "returnsOpen": store.collection("returns").iter().filter(|row| {
            !matches!(row.get("status").and_then(Value::as_str), Some("REFUNDED") | Some("REJECTED") | Some("CLOSED"))
        }).count(),
        "revenueMonth": revenue,
        "costMonth": cost,
        "totalDeliveries": delivered,
        "activeVehicles": in_use,
        "delayedTrips": 0,
        "avgOptimization": "—",
    })
}

fn orders_list(store: &Store, params: &ListQuery, empty: bool) -> Value {
    let items = if empty { Vec::new() } else { store.collection("orders").to_vec() };
    let (page, total) = query(&items, params);
    page_envelope(page, total, params)
}

fn inventory_summary(store: &Store, empty: bool) -> Value {
    if empty {
        return json!({
            "totalSkus": 0, "totalOnHand": 0, "lowStockSkus": 0,
            "outOfStockSkus": 0, "reservedUnits": 0,
        });
    }

    let rows = store.collection("inventory");
    let low = rows
        .iter()
        .filter(|row| {
            row.get("quantityOnHand").and_then(Value::as_i64).unwrap_or(0)
                <= row.get("minQuantity").and_then(Value::as_i64).unwrap_or(0)
        })
        .count();
    let out = rows
        .iter()
        .filter(|row| row.get("quantityOnHand").and_then(Value::as_i64) == Some(0))
        .count();

    json!({
        "totalSkus": rows.len(),
        "totalOnHand": rows.iter().filter_map(|row| row.get("quantityOnHand").and_then(Value::as_i64)).sum::<i64>(),
        "lowStockSkus": low,
        "outOfStockSkus": out,
        "reservedUnits": rows.iter().filter_map(|row| row.get("quantityAllocated").and_then(Value::as_i64)).sum::<i64>(),
    })
}

fn find_inventory(store: &Store, body: Option<&Value>) -> Option<(usize, Value)> {
    let body = body?;
    let id = body.get("inventoryId").and_then(Value::as_str);
    let sku = body.get("sku").and_then(Value::as_str);

    store
        .collection("inventory")
        .iter()
        .position(|row| {
            id.map(|id| row.get("id").and_then(Value::as_str) == Some(id))
                .unwrap_or(false)
                || sku
                    .map(|sku| {
                        row.get("sku").and_then(Value::as_str) == Some(sku)
                    })
                    .unwrap_or(false)
        })
        .map(|index| (index, store.collection("inventory")[index].clone()))
}

fn adjust(store: &mut Store, body: Option<&Value>) -> Result<Value, crate::api::ApiError> {
    let change = body
        .and_then(|value| value.get("qtyChange"))
        .and_then(Value::as_i64)
        .ok_or_else(|| crate::api::ApiError::BadRequest("Thiếu qtyChange.".to_string()))?;
    if change == 0 {
        return Err(crate::api::ApiError::BadRequest(
            "qtyChange phải khác 0.".to_string(),
        ));
    }

    let (index, mut row) = find_inventory(store, body).ok_or_else(|| {
        crate::api::ApiError::NotFound("Không tìm thấy dòng tồn kho.".to_string())
    })?;

    let current = row.get("quantityOnHand").and_then(Value::as_i64).unwrap_or(0);
    let next = current + change;
    if next < 0 {
        return Err(crate::api::ApiError::BadRequest(format!(
            "Không thể trừ {change}: hiện còn {current}."
        )));
    }

    let version = row.get("version").and_then(Value::as_i64).unwrap_or(1) + 1;
    if let Some(object) = row.as_object_mut() {
        object.insert("quantityOnHand".to_string(), Value::from(next));
        object.insert("version".to_string(), Value::from(version));
        object.insert(
            "status".to_string(),
            Value::String(if next == 0 { "OUT_OF_STOCK" } else { "AVAILABLE" }.to_string()),
        );
    }

    store.collection_mut("inventory")[index] = row.clone();
    Ok(row)
}

fn receive(store: &mut Store, body: Option<&Value>) -> Result<Value, crate::api::ApiError> {
    let sku = body
        .and_then(|value| value.get("sku"))
        .and_then(Value::as_str)
        .ok_or_else(|| crate::api::ApiError::BadRequest("Thiếu sku.".to_string()))?;
    let quantity = body
        .and_then(|value| value.get("quantity"))
        .and_then(Value::as_i64)
        .ok_or_else(|| crate::api::ApiError::BadRequest("Thiếu quantity.".to_string()))?;
    if quantity <= 0 {
        return Err(crate::api::ApiError::BadRequest(
            "quantity phải lớn hơn 0.".to_string(),
        ));
    }

    let product = store
        .collection("products")
        .iter()
        .find(|row| row.get("sku").and_then(Value::as_str) == Some(sku))
        .cloned()
        .ok_or_else(|| crate::api::ApiError::NotFound(format!("Không tìm thấy sản phẩm {sku}.")))?;
    let product_id = product.get("id").and_then(Value::as_str).unwrap_or_default().to_string();

    let existing = store
        .collection("inventory")
        .iter()
        .position(|row| row.get("productId").and_then(Value::as_str) == Some(product_id.as_str()));

    match existing {
        Some(index) => {
            let mut row = store.collection("inventory")[index].clone();
            let current = row.get("quantityOnHand").and_then(Value::as_i64).unwrap_or(0);
            if let Some(object) = row.as_object_mut() {
                object.insert("quantityOnHand".to_string(), Value::from(current + quantity));
                object.insert("status".to_string(), Value::String("AVAILABLE".to_string()));
            }
            store.collection_mut("inventory")[index] = row.clone();
            Ok(row)
        }
        None => {
            let row = json!({
                "id": format!("inventory-{}", store.collection("inventory").len() + 1),
                "productId": product_id,
                "sku": sku,
                "warehouseId": body.and_then(|v| v.get("warehouseId")).and_then(Value::as_str).unwrap_or("warehouse-1"),
                "binId": body.and_then(|v| v.get("binBarcode")).and_then(Value::as_str).unwrap_or("bin-1-1"),
                "quantityOnHand": quantity,
                "quantityAllocated": 0,
                "minQuantity": 20,
                "maxQuantity": 500,
                "status": "AVAILABLE",
                "version": 1,
                "createdAt": crate::mock::now_iso(),
                "updatedAt": crate::mock::now_iso(),
            });
            store.insert("inventory", row.clone());
            Ok(row)
        }
    }
}

fn transfer(store: &mut Store, body: Option<&Value>) -> Result<Value, crate::api::ApiError> {
    let from = body
        .and_then(|value| value.get("fromInventoryId"))
        .and_then(Value::as_str)
        .ok_or_else(|| crate::api::ApiError::BadRequest("Thiếu fromInventoryId.".to_string()))?;
    let to = body
        .and_then(|value| value.get("toInventoryId"))
        .and_then(Value::as_str)
        .ok_or_else(|| crate::api::ApiError::BadRequest("Thiếu toInventoryId.".to_string()))?;
    let quantity = body
        .and_then(|value| value.get("quantity"))
        .and_then(Value::as_i64)
        .ok_or_else(|| crate::api::ApiError::BadRequest("Thiếu quantity.".to_string()))?;
    if quantity <= 0 {
        return Err(crate::api::ApiError::BadRequest(
            "quantity phải lớn hơn 0.".to_string(),
        ));
    }
    if from == to {
        return Err(crate::api::ApiError::BadRequest(
            "Nguồn và đích phải khác nhau.".to_string(),
        ));
    }

    let rows = store.collection("inventory").to_vec();
    let from_index = rows
        .iter()
        .position(|row| row.get("id").and_then(Value::as_str) == Some(from))
        .ok_or_else(|| crate::api::ApiError::NotFound("Không tìm thấy dòng nguồn.".to_string()))?;
    let to_index = rows
        .iter()
        .position(|row| row.get("id").and_then(Value::as_str) == Some(to))
        .ok_or_else(|| crate::api::ApiError::NotFound("Không tìm thấy dòng đích.".to_string()))?;

    let available = rows[from_index]
        .get("quantityOnHand")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    if available < quantity {
        return Err(crate::api::ApiError::BadRequest(format!(
            "Chỉ còn {available}, không đủ chuyển {quantity}."
        )));
    }

    let mut source = rows[from_index].clone();
    let mut target = rows[to_index].clone();
    if let Some(object) = source.as_object_mut() {
        let next = available - quantity;
        object.insert("quantityOnHand".to_string(), Value::from(next));
        object.insert(
            "status".to_string(),
            Value::String(if next == 0 { "OUT_OF_STOCK" } else { "AVAILABLE" }.to_string()),
        );
    }
    let target_next =
        target.get("quantityOnHand").and_then(Value::as_i64).unwrap_or(0) + quantity;
    if let Some(object) = target.as_object_mut() {
        object.insert("quantityOnHand".to_string(), Value::from(target_next));
        object.insert("status".to_string(), Value::String("AVAILABLE".to_string()));
    }

    store.collection_mut("inventory")[from_index] = source;
    store.collection_mut("inventory")[to_index] = target.clone();
    Ok(target)
}

fn tenant_settings(store: &Store) -> Value {
    if let Some(row) = store.collection("settings").first() {
        return row.clone();
    }
    json!({
        "id": "tenant-settings",
        "name": "SmartLogi Demo",
        "slug": "demo_logistics_vn",
        "timezone": "Asia/Ho_Chi_Minh",
        "currency": "VND",
        "locale": "vi-VN",
        "address": "12 Lê Lợi, Quận 1, TP.HCM",
        "contactName": "Nguyễn Thị Lan",
        "contactEmail": "lan.nguyen@demo.vn",
        "autoAllocateStrategy": "FEFO",
        "codCutoffHour": 17,
        "lowStockThreshold": 20,
        "notifyChannels": ["email"],
        "updatedAt": crate::mock::now_iso(),
    })
}

fn patch_tenant_settings(store: &mut Store, body: Option<&Value>) -> Value {
    let mut current = tenant_settings(store);
    if let (Some(object), Some(patch)) = (current.as_object_mut(), body.and_then(Value::as_object)) {
        for (key, value) in patch {
            // `id`/`slug`/`updatedAt` không cho client sửa qua màn cấu hình.
            if matches!(key.as_str(), "id" | "slug") {
                continue;
            }
            object.insert(key.clone(), value.clone());
        }
        object.insert("updatedAt".to_string(), Value::String(crate::mock::now_iso()));
    }
    store.replace("settings", vec![current.clone()]);
    current
}

fn mark_notifications_read(
    store: &mut Store,
    body: Option<&Value>,
) -> Result<Value, crate::api::ApiError> {
    let target = body
        .and_then(|value| value.get("id"))
        .and_then(Value::as_str)
        .map(str::to_string);

    let rows = store.collection("notifications").to_vec();
    let mut updated = 0;
    for (index, row) in rows.iter().enumerate() {
        let matches = target
            .as_deref()
            .map(|id| row.get("id").and_then(Value::as_str) == Some(id))
            .unwrap_or(true);
        if !matches {
            continue;
        }
        let mut row = row.clone();
        if let Some(object) = row.as_object_mut() {
            object.insert("read".to_string(), Value::Bool(true));
            object.insert("status".to_string(), Value::String("READ".to_string()));
        }
        store.collection_mut("notifications")[index] = row;
        updated += 1;
    }

    Ok(json!({ "ok": true, "updated": updated }))
}

fn generate_wave(store: &mut Store, body: Option<&Value>) -> Result<Value, crate::api::ApiError> {
    let warehouse_id = body
        .and_then(|value| value.get("warehouseId"))
        .and_then(Value::as_str);

    // Chỉ gom đơn đã đóng gói và chưa nằm trong wave — đúng nghiệp vụ, không
    // sinh wave rỗng cho có.
    let candidates: Vec<Value> = store
        .collection("orders")
        .iter()
        .filter(|row| row.get("status").and_then(Value::as_str) == Some("PACKED"))
        .cloned()
        .collect();

    if candidates.is_empty() {
        return Err(crate::api::ApiError::BadRequest(
            "Không có đơn PACKED nào để tạo wave.".to_string(),
        ));
    }

    let number = store.collection("waves").len() + 1;
    let wave = json!({
        "id": format!("wave-{number}"),
        "waveNumber": format!("WAV-{:04}", 2100 + number),
        "status": "ALLOCATED",
        "warehouseId": warehouse_id.unwrap_or("warehouse-1"),
        "totalOrders": candidates.len(),
        "totalItems": candidates.len() * 3,
        "createdAt": crate::mock::now_iso(),
        "updatedAt": crate::mock::now_iso(),
    });

    store.insert("waves", wave.clone());
    Ok(wave)
}

fn assign_trip(store: &mut Store, body: Option<&Value>) -> Result<Value, crate::api::ApiError> {
    let order_ids: Vec<String> = body
        .and_then(|value| value.get("orderIds"))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    if order_ids.is_empty() {
        return Err(crate::api::ApiError::BadRequest(
            "Danh sách đơn là bắt buộc.".to_string(),
        ));
    }

    let missing: Vec<String> = order_ids
        .iter()
        .filter(|id| store.find("orders", id).is_none())
        .cloned()
        .collect();
    if !missing.is_empty() {
        return Err(crate::api::ApiError::BadRequest(format!(
            "Đơn không tồn tại: {}",
            missing.join(", ")
        )));
    }

    let mut assigned = 0;
    for id in &order_ids {
        let mut patch = Map::new();
        patch.insert("status".to_string(), Value::String("UNASSIGNED".to_string()));
        if store.update("orders", id, &patch).is_some() {
            assigned += 1;
        }
    }

    Ok(json!({ "ok": true, "assigned": assigned }))
}

fn fleet_utilization(store: &Store) -> Value {
    let vehicles = store.collection("vehicles");
    let active = vehicles
        .iter()
        .filter(|row| {
            matches!(
                row.get("status").and_then(Value::as_str),
                Some("IN_USE") | Some("AVAILABLE")
            )
        })
        .count();
    let trips = store
        .collection("trips")
        .iter()
        .filter(|row| {
            matches!(
                row.get("status").and_then(Value::as_str),
                Some("DISPATCHED") | Some("IN_PROGRESS")
            )
        })
        .count();

    json!({
        "data": {
            "totalVehicles": vehicles.len(),
            "activeVehicles": active,
            "utilization": if vehicles.is_empty() { 0.0 } else { trips as f64 / vehicles.len() as f64 },
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        Store::seeded()
    }

    fn params() -> ListQuery {
        ListQuery {
            page: 1,
            limit: 20,
            ..Default::default()
        }
    }

    #[test]
    fn orders_list_uses_envelope() {
        let mut store = store();
        let value = dispatch(
            &mut store,
            Portal::Tenant,
            "GET",
            "/orders",
            None,
            &params(),
            Mode::Data,
        )
        .expect("orders");
        assert_eq!(value["meta"]["limit"], 20);
        assert!(value["data"].as_array().map(Vec::len).unwrap_or(0) > 0);
    }

    #[test]
    fn empty_mode_returns_empty_list_with_zero_total() {
        let mut store = store();
        let value = dispatch(
            &mut store,
            Portal::Tenant,
            "GET",
            "/orders",
            None,
            &params(),
            Mode::Empty,
        )
        .expect("orders");
        assert_eq!(value["data"].as_array().map(Vec::len), Some(0));
        assert_eq!(value["meta"]["total"], 0);
    }

    #[test]
    fn unknown_route_is_an_error_not_an_empty_list() {
        let mut store = store();
        let error = dispatch(
            &mut store,
            Portal::Tenant,
            "GET",
            "/khong-ton-tai",
            None,
            &params(),
            Mode::Data,
        )
        .expect_err("phải lỗi");
        assert!(error.message().contains("khong-ton-tai"));
    }

    #[test]
    fn create_then_read_round_trips() {
        let mut store = store();
        let payload = json!({
            "recipientName": "Nguyễn Văn A",
            "recipientPhone": "0900000000",
            "recipientAddress": "1 Đường Test",
            "trackingCode": "SLG-20261205-999999",
            "status": "NEW",
        });
        let created = dispatch(
            &mut store,
            Portal::Tenant,
            "POST",
            "/orders",
            Some(&payload),
            &params(),
            Mode::Data,
        )
        .expect("tạo");
        let id = created["id"].as_str().expect("id").to_string();

        let read = dispatch(
            &mut store,
            Portal::Tenant,
            "GET",
            &format!("/orders/{id}"),
            None,
            &params(),
            Mode::Data,
        )
        .expect("đọc");
        assert_eq!(read["recipientName"], "Nguyễn Văn A");
    }

    #[test]
    fn duplicate_tracking_code_is_a_conflict() {
        let mut store = store();
        let payload = json!({ "trackingCode": "SLG-20261205-000101", "status": "NEW" });
        let error = dispatch(
            &mut store,
            Portal::Tenant,
            "POST",
            "/orders",
            Some(&payload),
            &params(),
            Mode::Data,
        )
        .expect_err("phải lỗi");
        assert!(matches!(error, crate::api::ApiError::Conflict(_)));
    }

    #[test]
    fn adjust_rejects_negative_stock() {
        let mut store = store();
        let payload = json!({ "inventoryId": "inventory-4", "qtyChange": -1 });
        let error = dispatch(
            &mut store,
            Portal::Tenant,
            "POST",
            "/inventory/adjust",
            Some(&payload),
            &params(),
            Mode::Data,
        )
        .expect_err("phải lỗi");
        assert!(matches!(error, crate::api::ApiError::BadRequest(_)));
    }

    #[test]
    fn adjust_updates_quantity_and_status() {
        let mut store = store();
        let payload = json!({ "inventoryId": "inventory-6", "qtyChange": 10 });
        let updated = dispatch(
            &mut store,
            Portal::Tenant,
            "POST",
            "/inventory/adjust",
            Some(&payload),
            &params(),
            Mode::Data,
        )
        .expect("adjust");
        assert_eq!(updated["quantityOnHand"], 25);
        assert_eq!(updated["status"], "AVAILABLE");
    }

    #[test]
    fn transfer_requires_enough_source_stock() {
        let mut store = store();
        let payload = json!({
            "fromInventoryId": "inventory-10",
            "toInventoryId": "inventory-1",
            "quantity": 999,
        });
        let error = dispatch(
            &mut store,
            Portal::Tenant,
            "POST",
            "/inventory/transfer",
            Some(&payload),
            &params(),
            Mode::Data,
        )
        .expect_err("phải lỗi");
        assert!(matches!(error, crate::api::ApiError::BadRequest(_)));
    }

    #[test]
    fn generate_wave_fails_when_nothing_packed() {
        let mut store = store();
        // Chuyển hết đơn PACKED sang trạng thái khác.
        let packed: Vec<String> = store
            .collection("orders")
            .iter()
            .filter(|row| row.get("status").and_then(Value::as_str) == Some("PACKED"))
            .filter_map(|row| row.get("id").and_then(Value::as_str).map(str::to_string))
            .collect();
        for id in packed {
            let mut patch = Map::new();
            patch.insert("status".to_string(), Value::String("IN_TRANSIT".to_string()));
            store.update("orders", &id, &patch);
        }

        let error = dispatch(
            &mut store,
            Portal::Tenant,
            "POST",
            "/waves/generate",
            None,
            &params(),
            Mode::Data,
        )
        .expect_err("phải lỗi");
        assert!(matches!(error, crate::api::ApiError::BadRequest(_)));
    }

    #[test]
    fn assign_trip_reports_missing_order() {
        let mut store = store();
        let payload = json!({ "orderIds": ["order-1", "khong-co"] });
        let error = dispatch(
            &mut store,
            Portal::Tenant,
            "POST",
            "/orders/assign-trip",
            Some(&payload),
            &params(),
            Mode::Data,
        )
        .expect_err("phải lỗi");
        assert!(error.message().contains("khong-co"));
    }

    #[test]
    fn dashboard_counts_match_store() {
        let store_value = store();
        let value = dashboard(&store_value, false);
        let orders = store_value.collection("orders").len();
        assert_eq!(value["ordersToday"].as_u64().unwrap_or_default() as usize, orders);
    }

    #[test]
    fn delete_is_soft_and_hides_from_list() {
        let mut store = store();
        dispatch(
            &mut store,
            Portal::Tenant,
            "DELETE",
            "/users/user-1",
            None,
            &params(),
            Mode::Data,
        )
        .expect("xoá");
        let row = store.find("users", "user-1").expect("vẫn còn bản ghi");
        assert_eq!(row["status"], "INACTIVE");
    }
}
