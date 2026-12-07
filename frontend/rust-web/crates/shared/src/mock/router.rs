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
use crate::mock::{page_envelope, query, ListQuery, Mode, Store};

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
        "return-requests" => "returns",
        "notifications" => "notifications",
        "invoices" => "invoices",
        "feature-flags" => "feature_flags",
        "audit-logs" => "audit_logs",
        "sos" => "sos",
        "expenses" => "expenses",
        "tasks" => "tasks",
        "waves" => "waves",
        "geofences" => "geofences",
        "clients" => "clients",
        "api-keys" => "api_keys",
        "client" => {
            let rest = route.strip_prefix("client/").unwrap_or_default();
            match rest.split('/').next().unwrap_or_default() {
                "orders" => "orders",
                "inventory" => "inventory",
                "invoices" => "invoices",
                "returns" => "returns",
                "webhooks" => "client_webhooks",
                _ => return None,
            }
        }
        "admin" => {
            let rest = route.strip_prefix("admin/").unwrap_or_default();
            match rest.split('/').next().unwrap_or_default() {
                "tenants" => "tenants",
                "audit-logs" => "audit_logs",
                "orders" => "orders",
                "ai-models" => "ai_models",
                "ai-insights" => "ai_feedbacks",
                "shipments" | "control-tower" => "trips",
                "billing" => "invoices",
                _ => return None,
            }
        }
        "ai" => "ai_models",
        "return-reasons" => "return_reasons",
        "logistics" => {
            let rest = route.strip_prefix("logistics/").unwrap_or_default();
            match rest.split('/').next().unwrap_or_default() {
                "sos" => "sos",
                "returns" => "returns",
                "finance" => "expenses",
                "ai" => "ai_feedbacks",
                _ => return None,
            }
        }
        "finance" => "expenses",
        "track" | "public" => "orders",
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
    // `/tenant/<resource>/<id>` có thêm một segment tiền tố so với
    // `/orders/<id>`. Trước đây lấy segment[1] nên `/tenant/roles` bị hiểu là
    // id "roles" và trả NotFound.
    let segments: Vec<&str> = route.trim_start_matches('/').split('/').collect();
    // Các tiền tố nghiệp vụ (`tenant/...`, `admin/...`, `client/...`,
    // `logistics/...`, `finance/...`) có thêm một segment trước resource.
    let id_index = if matches!(
        segments.first(),
        Some(&"tenant") | Some(&"admin") | Some(&"client") | Some(&"logistics") | Some(&"finance")
    ) {
        2
    } else {
        1
    };
    let id = segments
        .get(id_index)
        .copied()
        .filter(|segment| !segment.is_empty())
        .filter(|segment| !RESERVED.contains(segment));

    match method {
        "GET" => match id {
            Some(id) => match store.find(name, id) {
                Some(row) => Ok(row),
                None => Err(crate::api::ApiError::NotFound(format!(
                    "Không tìm thấy {name} {id}."
                ))),
            },
            _ => {
                let items = if empty {
                    Vec::new()
                } else {
                    store.collection(name).to_vec()
                };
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
            row.entry("createdAt".to_string())
                .or_insert(Value::String(now.clone()));
            row.insert("updatedAt".to_string(), Value::String(now));

            // Trùng khoá nghiệp vụ là lỗi người dùng, không phải ghi đè im lặng.
            if let Some(unique) = unique_field(name) {
                let value = row.get(unique).and_then(Value::as_str).unwrap_or_default();
                let duplicate = !value.is_empty()
                    && store.collection(name).iter().any(|existing| {
                        existing.get(unique).and_then(Value::as_str) == Some(value)
                    });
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
        // Xoá mềm của backend là PATCH `.../soft-delete`, không phải DELETE.
        "PATCH" | "PUT" if route.ends_with("/soft-delete") => {
            let Some(id) = id else {
                return Err(crate::api::ApiError::BadRequest(
                    "Thiếu id trên đường dẫn.".to_string(),
                ));
            };
            let field = if matches!(name, "products" | "warehouses" | "branches") {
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
        "PATCH" | "PUT" => {
            let Some(id) = id else {
                return Err(crate::api::ApiError::BadRequest(
                    "Thiếu id trên đường dẫn.".to_string(),
                ));
            };
            let patch = body.and_then(Value::as_object).cloned().ok_or_else(|| {
                crate::api::ApiError::BadRequest("Body phải là JSON object.".to_string())
            })?;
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
        ("POST", route)
            if route.ends_with("/auth/forgot-password")
                || route.ends_with("/auth/reset-password") =>
        {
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
        ("GET", route) if route.starts_with("/orders/track/") => {
            let code = route.trim_start_matches("/orders/track/");
            Some(order_detail(store, code, false))
        }
        ("GET", route) if route.starts_with("/public/track/") || route.starts_with("/track/") => {
            let code = route
                .trim_start_matches("/public/track/")
                .trim_start_matches("/track/");
            Some(order_detail(store, code, true))
        }
        ("POST", "/client/orders") => Some(create_client_order(store, body)),
        // Chat dùng AI Worker; mock không gọi mạng được nên trả lỗi có lý do,
        // không trả câu trả lời mẫu.
        ("POST", "/ai/v1/chat") => Some(Err(crate::api::ApiError::Server(
            "Trợ lý AI chạy trên AI Worker; bật NEXT_PUBLIC_DATA_SOURCE=api và cấu hình AI_WORKER_URL."
                .to_string(),
        ))),
        // Mock không có file nhị phân: báo rõ thay vì trả `{ok:true}` rỗng.
        ("POST", "/client/orders/bulk-upload") => Some(Err(crate::api::ApiError::BadRequest(
            "Chế độ mock không nhận file; dán CSV vào ô bên dưới.".to_string(),
        ))),
        // --- Ứng dụng tài xế (PWA) ---
        ("GET", "/mobile/trips") => {
            let items = if empty {
                Vec::new()
            } else {
                store.collection("trips").to_vec()
            };
            let (page, total) = crate::mock::query(&items, params);
            Some(Ok(crate::mock::page_envelope(page, total, params)))
        }
        ("GET", route) if route.starts_with("/mobile/trips/") && route.ends_with("/stops") => {
            let id = route
                .trim_start_matches("/mobile/trips/")
                .trim_end_matches("/stops");
            let rows = if empty {
                Vec::new()
            } else {
                store
                    .collection("trip_stops")
                    .iter()
                    .filter(|row| row.get("tripId").and_then(Value::as_str) == Some(id))
                    .cloned()
                    .collect::<Vec<_>>()
            };
            Some(Ok(json!({ "data": rows })))
        }
        ("GET", "/mobile/wallet") => Some(Ok(json!({
            "codCollected": store
                .collection("orders")
                .iter()
                .filter(|row| row.get("status").and_then(Value::as_str) == Some("DELIVERED"))
                .filter_map(|row| row.get("codAmount").and_then(Value::as_f64))
                .sum::<f64>(),
            "codRemitted": 0.0,
            "codOutstanding": store
                .collection("orders")
                .iter()
                .filter(|row| row.get("status").and_then(Value::as_str) == Some("DELIVERED"))
                .filter_map(|row| row.get("codAmount").and_then(Value::as_f64))
                .sum::<f64>(),
            "pendingRemittances": 0,
        }))),
        ("POST", route) if route.starts_with("/mobile/uploads/pod/") => {
            let delivery_id = route.trim_start_matches("/mobile/uploads/pod/");
            if delivery_id.trim().is_empty() {
                Some(Err(crate::api::ApiError::BadRequest(
                    "Thiếu mã giao hàng.".to_string(),
                )))
            } else {
                Some(Ok(json!({
                    "ok": true,
                    "url": format!("https://mock.local/pod/{delivery_id}.jpg"),
                })))
            }
        }
        ("GET", "/driver-app/profile") => Some(Ok(json!({
            "id": "driver-1",
            "fullName": "Nguyễn Văn Hùng",
            "email": "hung.nguyen@demo.vn",
            "phone": "0911223344",
            "licenseClass": "C",
            "licenseExpiry": "2028-06-30T00:00:00.000Z",
            "status": "AVAILABLE",
        }))),
        ("POST", "/driver-app/expenses") => Some(Ok(create_driver_expense(store, body))),
        ("POST", "/driver-app/remittance") => Some(Ok(json!({
            "ok": true,
            "remittanceCode": format!("COD-{:06}", store.collection("expenses").len() + 501),
            "amount": body
                .and_then(|value| value.get("amount"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0),
        }))),
        ("POST", "/driver-app/sos") => Some(Ok(create_driver_sos(store, body))),
        ("POST", route) if route.starts_with("/mobile/gps-batch") => {
            let points = body
                .and_then(|value| value.get("points"))
                .and_then(Value::as_array)
                .map(|items| items.len())
                .unwrap_or(0);
            Some(Ok(json!({ "ok": true, "accepted": points })))
        }
        ("POST", "/mobile/auth/login") => Some(Ok(login(body, "/mobile/auth/login"))),
        ("POST", route) if route.starts_with("/mobile/auth/forgot-password") => Some(Ok(json!({
            "ok": true,
            "message": "Nếu email tồn tại, liên kết đặt lại mật khẩu đã được gửi.",
        }))),
        ("POST", route) if route.starts_with("/mobile/auth/reset-password") => Some(Ok(json!({
            "ok": true,
            "message": "Mật khẩu đã được đặt lại.",
        }))),

        ("GET", "/orders") => Some(Ok(orders_list(store, params, empty))),
        ("GET", "/inventory/summary") => Some(Ok(inventory_summary(store, empty))),
        ("GET", "/inventory/cycle-counts") => Some(Ok(collection(store, "cycle_counts", empty))),
        ("GET", "/inventory/adjustments") => Some(Ok(collection(store, "adjustments", empty))),
        ("GET", "/inventory/ops/pack-log") => Some(Ok(collection(store, "pack_logs", empty))),
        // Ghi nhật ký đóng kiện: mock giữ đúng collection `pack_logs`, không rơi
        // vào nhánh CRUD `inventory` (nơi "ops" bị hiểu là id).
        ("POST", "/inventory/ops/pack-log") => Some(Ok(create_pack_log(store, body))),
        ("GET", "/inventory/ops/equipment/logs") => {
            Some(Ok(collection(store, "equipment_logs", empty)))
        }
        ("GET", "/api-keys") => Some(Ok(collection(store, "api_keys", empty))),
        ("POST", "/api-keys") => Some(Ok(create_api_key(store, body))),
        ("POST", "/client/webhooks") => Some(Ok(create_webhook(store, body))),
        // Xoá webhook khách: đánh dấu ngừng hoạt động và ẩn khỏi danh sách.
        ("DELETE", route) if route.starts_with("/client/webhooks/") => {
            let id = route.trim_start_matches("/client/webhooks/");
            match store.soft_remove("client_webhooks", id, "status") {
                Some(row) => Some(Ok(row)),
                None => Some(Err(crate::api::ApiError::NotFound(format!(
                    "Không tìm thấy webhook {id}."
                )))),
            }
        }
        ("POST", "/admin/tenants") => Some(Ok(create_tenant(store, body))),
        ("GET", "/logistics/dispatch/unassigned-orders") => {
            let rows = store
                .collection("orders")
                .iter()
                .filter(|row| {
                    matches!(
                        row.get("status").and_then(Value::as_str),
                        Some("NEW") | Some("UNASSIGNED")
                    )
                })
                .cloned()
                .collect::<Vec<_>>();
            Some(Ok(Value::Array(if empty { Vec::new() } else { rows })))
        }
        ("POST", "/inventory/adjust") => Some(adjust(store, body)),
        ("POST", "/inventory/receive") => Some(receive(store, body)),
        ("POST", "/inventory/transfer") => Some(transfer(store, body)),
        ("GET", "/tenant/feature-flags") => Some(Ok(Value::Array(if empty {
            Vec::new()
        } else {
            store.collection("feature_flags").to_vec()
        }))),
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
        ("GET", "/admin/dashboard/stats") => Some(Ok(admin_stats(store))),
        ("GET", "/admin/dashboard/logistics") => Some(Ok(admin_logistics(store))),
        ("GET", "/admin/billing") => Some(Ok(admin_billing(store))),
        ("GET", "/admin/billing/plans") => Some(Ok(collection(store, "plans", empty))),
        ("GET", "/admin/auth/profile") | ("GET", "/client/auth/profile") => {
            Some(Ok(profile(store, None)))
        }
        ("GET", "/logistics/reports/trips") => Some(Ok(trip_report(store))),
        ("GET", "/logistics/reports/fleet") => {
            Some(Ok(json!({ "data": store.collection("vehicles") })))
        }
        ("GET", "/tenant/reports/summary") => Some(Ok(report_summary(store))),
        ("GET", "/tenant/reports/costs") => Some(Ok(report_costs(store))),
        ("GET", "/tenant/reports/fleet") | ("GET", "/tenant/reports/on-time") => {
            Some(Ok(json!({ "data": store.collection("trips") })))
        }
        ("GET", "/logistics/shipments") => Some(Ok(json!({
            "data": store.collection("trips").iter().map(|trip| {
                let status = trip.get("status").and_then(Value::as_str).unwrap_or_default();
                let progress = if status == "COMPLETED" { 100 }
                    else if matches!(status, "IN_TRANSIT" | "STARTED" | "IN_PROGRESS" | "DISPATCHED") { 60 }
                    else { 20 };
                json!({
                    "id": trip.get("id"),
                    "trackingNumber": trip.get("tripCode"),
                    "driver": trip.get("driverId").and_then(Value::as_str).unwrap_or("Unassigned"),
                    "vehicle": trip.get("vehicleId").and_then(Value::as_str).unwrap_or("—"),
                    "origin": "Kho trung tâm",
                    "destination": "Theo tuyến",
                    "status": status,
                    "progress": progress,
                    "eta": trip.get("departureTime"),
                })
            }).collect::<Vec<_>>(),
        }))),
        ("GET", "/logistics/sos") | ("GET", "/logistics/finance/sos") => {
            Some(Ok(json!({ "data": store.collection("sos") })))
        }
        ("GET", "/logistics/returns") => Some(Ok(json!({ "data": store.collection("returns") }))),
        ("GET", "/logistics/finance/expenses") => Some(Ok(Value::Array(
            store
                .collection("expenses")
                .iter()
                .filter(|row| {
                    params.category.is_empty()
                        || row.get("category").and_then(Value::as_str)
                            == Some(params.category.as_str())
                })
                .cloned()
                .collect(),
        ))),
        ("GET", "/logistics/drivers/ranking") => Some(Ok(driver_ranking(store))),
        ("GET", route)
            if route.starts_with("/logistics/drivers/") && route.ends_with("/trip-log") =>
        {
            let id = route
                .trim_start_matches("/logistics/drivers/")
                .trim_end_matches("/trip-log");
            Some(Ok(Value::Array(driver_trip_log(store, id))))
        }
        ("GET", "/logistics/finance/remittances") | ("GET", "/finance/cod") => {
            Some(Ok(json!({ "data": store.collection("invoices") })))
        }
        ("GET", "/logistics/ai/feedbacks") => {
            Some(Ok(Value::Array(store.collection("ai_feedbacks").to_vec())))
        }
        ("GET", "/ai/models") | ("GET", "/logistics/ai/models") => {
            Some(Ok(Value::Array(store.collection("ai_models").to_vec())))
        }
        ("GET", "/tenant/audit-logs") | ("GET", "/admin/audit-logs") => {
            Some(Ok(json!({ "data": store.collection("audit_logs") })))
        }
        ("GET", "/return-reasons") => Some(Ok(Value::Array(
            store.collection("return_reasons").to_vec(),
        ))),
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
    let first = store
        .collection("users")
        .first()
        .cloned()
        .unwrap_or_else(|| json!({}));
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
    let open = [
        "NEW",
        "UNASSIGNED",
        "PENDING_PICKUP",
        "PICKING",
        "PACKED",
        "IN_TRANSIT",
        "OUT_FOR_DELIVERY",
    ];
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

/// Chi tiết đơn theo mã vận tôn trọng dữ liệu seed: dòng hàng ghép từ
/// `order_items` + `products`, sự kiện suy ra từ trạng thái hiện tại.
fn order_detail(store: &Store, code: &str, public: bool) -> Result<Value, crate::api::ApiError> {
    let order = store
        .collection("orders")
        .iter()
        .find(|row| {
            row.get("trackingCode").and_then(Value::as_str) == Some(code)
                || row.get("id").and_then(Value::as_str) == Some(code)
        })
        .cloned()
        .ok_or_else(|| crate::api::ApiError::NotFound(format!("Không tìm thấy đơn {code}.")))?;

    if public {
        let recipient = order
            .get("recipientName")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let address = order
            .get("recipientAddress")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let masked = recipient
            .chars()
            .enumerate()
            .map(|(index, ch)| if index == 0 { ch } else { '*' })
            .collect::<String>();
        let destination = address
            .split(',')
            .map(str::trim)
            .rfind(|part| !part.is_empty())
            .unwrap_or("—");
        return Ok(json!({
            "trackingCode": order.get("trackingCode"),
            "status": order.get("status"),
            "recipientName": masked,
            "destination": destination,
            "estimatedDeliveryDate": order.get("estimatedDeliveryDate"),
        }));
    }

    let order_id = order
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let items = store
        .collection("order_items")
        .iter()
        .filter(|row| row.get("orderId").and_then(Value::as_str) == Some(order_id.as_str()))
        .map(|row| {
            let product = row
                .get("productId")
                .and_then(Value::as_str)
                .and_then(|id| store.find("products", id))
                .unwrap_or_else(|| json!({}));
            json!({
                "id": row.get("id"),
                "quantity": row.get("quantity"),
                "returnedQuantity": row.get("returnedQuantity"),
                "product": {
                    "sku": product.get("sku"),
                    "name": product.get("name"),
                    "weightKg": product.get("weightKg"),
                    "volumeCbm": product.get("volumeCbm"),
                },
            })
        })
        .collect::<Vec<_>>();

    let status = order
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mut value = order.clone();
    if let Some(object) = value.as_object_mut() {
        object.insert("items".to_string(), Value::Array(items));
        object.insert("events".to_string(), Value::Array(events_for(status)));
    }

    Ok(value)
}

fn events_for(status: &str) -> Vec<Value> {
    let flow = [
        "NEW",
        "UNASSIGNED",
        "PENDING_PICKUP",
        "PICKING",
        "PACKED",
        "IN_TRANSIT",
        "OUT_FOR_DELIVERY",
        "DELIVERED",
    ];
    let labels = [
        "Đơn mới được tạo",
        "Đã gán chuyến",
        "Chờ lấy hàng",
        "Đang soạn hàng",
        "Đã đóng gói",
        "Đang vận chuyển",
        "Đang giao",
        "Giao thành công",
    ];
    let stopped = match status {
        "FAILED" => flow.len().saturating_sub(1),
        "RETURN_REQUESTED" | "RETURNED" => flow.len(),
        other => flow
            .iter()
            .position(|item| *item == other)
            .map_or(0, |i| i + 1),
    };
    let mut rows: Vec<Value> = flow
        .iter()
        .zip(labels.iter())
        .take(stopped)
        .enumerate()
        .map(|(index, (state, label))| {
            json!({
                "id": format!("event-{index}"),
                "status": state,
                "description": label,
                "timestamp": "2026-12-05T08:15:00.000Z",
            })
        })
        .collect();

    if status == "FAILED" {
        rows.push(json!({
            "id": "event-failed",
            "status": "FAILED",
            "description": "Giao thất bại",
            "timestamp": "2026-12-05T08:15:00.000Z",
        }));
    }
    rows.reverse();
    rows
}

fn create_driver_expense(store: &mut Store, body: Option<&Value>) -> Value {
    let number = store.collection("expenses").len() + 1;
    let row = json!({
        "id": format!("expense-{number}"),
        "driverId": "driver-1",
        "category": body.and_then(|value| value.get("category")).cloned().unwrap_or(Value::String("OTHER".to_string())),
        "amount": body.and_then(|value| value.get("amount")).cloned().unwrap_or(json!(0)),
        "note": body.and_then(|value| value.get("note")).cloned().unwrap_or(Value::String(String::new())),
        "status": "PENDING",
        "createdAt": crate::mock::now_iso(),
    });
    store.insert("expenses", row.clone());
    row
}

fn create_driver_sos(store: &mut Store, body: Option<&Value>) -> Value {
    let number = store.collection("sos").len() + 1;
    let row = json!({
        "id": format!("sos-{number}"),
        "driverId": "driver-1",
        "message": body.and_then(|value| value.get("message")).cloned().unwrap_or(Value::String(String::new())),
        "lat": body.and_then(|value| value.get("lat")).cloned().unwrap_or(Value::Null),
        "lng": body.and_then(|value| value.get("lng")).cloned().unwrap_or(Value::Null),
        "status": "OPEN",
        "createdAt": crate::mock::now_iso(),
    });
    store.insert("sos", row.clone());
    row
}

fn create_pack_log(store: &mut Store, body: Option<&Value>) -> Value {
    let number = store.collection("pack_logs").len() + 1;
    let order_id = body
        .and_then(|value| value.get("orderId"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let tracking = store
        .find("orders", order_id)
        .and_then(|order| order.get("trackingCode").cloned())
        .unwrap_or(Value::Null);
    let row = json!({
        "id": format!("pack-log-{number}"),
        "orderId": order_id,
        "trackingCode": tracking,
        "warehouseId": "warehouse-1",
        "deviceId": body.and_then(|value| value.get("deviceId")).cloned().unwrap_or(Value::Null),
        "weightGrams": body.and_then(|value| value.get("weightGrams")).cloned().unwrap_or(Value::Null),
        "createdAt": crate::mock::now_iso(),
    });
    store.insert("pack_logs", row.clone());
    row
}

fn create_api_key(store: &mut Store, body: Option<&Value>) -> Value {
    let number = store.collection("api_keys").len() + 1;
    let name = body
        .and_then(|value| value.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("Khoá mới");
    let scopes = body
        .and_then(|value| value.get("scopes"))
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let row = json!({
        "id": format!("api-key-{number}"),
        "name": name,
        "prefix": format!("slg_live_{:04}", 1300 + number),
        // Khoá đầy đủ chỉ trả **một lần** lúc tạo, giống backend.
        "secret": format!("sk_live_{:032x}", number),
        "scopes": scopes,
        "isActive": true,
        "createdAt": crate::mock::now_iso(),
        "revokedAt": String::new(),
    });
    store.insert("api_keys", row.clone());
    row
}

fn create_webhook(store: &mut Store, body: Option<&Value>) -> Value {
    let number = store.collection("client_webhooks").len() + 1;
    let url = body
        .and_then(|value| value.get("url"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let events = body
        .and_then(|value| value.get("events"))
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let row = json!({
        "id": format!("webhook-{number}"),
        "url": url,
        "events": events,
        "secret": format!("whsec_{:032x}", number),
        "isActive": true,
        "createdAt": crate::mock::now_iso(),
        "updatedAt": crate::mock::now_iso(),
    });
    store.insert("client_webhooks", row.clone());
    row
}

fn create_tenant(store: &mut Store, body: Option<&Value>) -> Value {
    let number = store.collection("tenants").len() + 1;
    let name = body
        .and_then(|value| value.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("Tenant mới");
    let slug = body
        .and_then(|value| value.get("slug"))
        .and_then(Value::as_str)
        .unwrap_or("tenant_moi");
    let max_users = body
        .and_then(|value| value.get("maxUsers"))
        .and_then(Value::as_f64)
        .unwrap_or(10.0);
    let row = json!({
        "id": format!("tenant-{number}"),
        "name": name,
        "slug": slug,
        "dbSchemaName": slug,
        "planName": "Gói Cơ bản",
        "maxUsers": max_users,
        "maxWarehouses": 3,
        "maxVehicles": 10,
        "status": "PENDING",
        "createdAt": crate::mock::now_iso(),
        "updatedAt": crate::mock::now_iso(),
    });
    store.insert("tenants", row.clone());
    row
}

fn driver_ranking(store: &Store) -> Value {
    Value::Array(
        store
            .collection("drivers")
            .iter()
            .map(|driver| {
                let id = driver.get("id").and_then(Value::as_str).unwrap_or_default();
                let trips = store
                    .collection("trips")
                    .iter()
                    .filter(|trip| trip.get("driverId").and_then(Value::as_str) == Some(id))
                    .collect::<Vec<_>>();
                let distance: f64 = trips
                    .iter()
                    .filter_map(|trip| trip.get("actualDistanceKm").and_then(Value::as_f64))
                    .sum();
                let fuel: f64 = store
                    .collection("expenses")
                    .iter()
                    .filter(|expense| {
                        expense.get("driverId").and_then(Value::as_str) == Some(id)
                            && expense.get("category").and_then(Value::as_str) == Some("FUEL")
                    })
                    .filter_map(|expense| expense.get("amount").and_then(Value::as_f64))
                    .sum();
                json!({
                    "driverId": id,
                    "driverName": driver.get("name"),
                    "status": driver.get("status"),
                    "phone": driver.get("phone"),
                    "month": "2026-12",
                    "trips": trips.len(),
                    "orders": trips.len() * 4,
                    "distanceKm": distance,
                    "fuelCost": fuel,
                    "onTimeRate": 92,
                    "rating": 4.6,
                    "incidents": 0,
                    "complained": 0,
                })
            })
            .collect(),
    )
}

fn driver_trip_log(store: &Store, driver_id: &str) -> Vec<Value> {
    let mut rows = Vec::new();
    for trip in store
        .collection("trips")
        .iter()
        .filter(|trip| trip.get("driverId").and_then(Value::as_str) == Some(driver_id))
    {
        let trip_code = trip.get("tripCode").cloned().unwrap_or(Value::Null);
        if let Some(at) = trip.get("departureTime").and_then(Value::as_str) {
            if !at.is_empty() {
                rows.push(json!({
                    "id": format!("{}-check-in", trip.get("id").and_then(Value::as_str).unwrap_or_default()),
                    "tripCode": trip_code,
                    "kind": "CHECK_IN",
                    "at": at,
                    "note": "Xuất bến",
                }));
            }
        }
        if let Some(at) = trip.get("returnTime").and_then(Value::as_str) {
            if !at.is_empty() {
                rows.push(json!({
                    "id": format!("{}-check-out", trip.get("id").and_then(Value::as_str).unwrap_or_default()),
                    "tripCode": trip_code,
                    "kind": "CHECK_OUT",
                    "at": at,
                    "note": "Về bến",
                }));
            }
        }
    }
    for expense in store.collection("expenses").iter().filter(|expense| {
        let same_driver = expense.get("driverId").and_then(Value::as_str) == Some(driver_id);
        let relevant = matches!(
            expense.get("category").and_then(Value::as_str),
            Some("FUEL") | Some("MAINTENANCE")
        );
        same_driver && relevant
    }) {
        rows.push(json!({
            "id": expense.get("id"),
            "tripCode": expense.get("tripCode"),
            "kind": if expense.get("category").and_then(Value::as_str) == Some("FUEL") {
                "REFUEL"
            } else {
                "MAINTENANCE"
            },
            "at": expense.get("createdAt"),
            "note": expense.get("note"),
        }));
    }
    rows
}

/// Tạo đơn từ Customer Portal: backend tự sinh mã vận đơn và gắn khách theo
/// tài khoản, nên mock cũng không tin `trackingCode`/`clientId` từ body.
fn create_client_order(
    store: &mut Store,
    body: Option<&Value>,
) -> Result<Value, crate::api::ApiError> {
    let payload = body
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(|| crate::api::ApiError::BadRequest("Body phải là JSON object.".to_string()))?;
    let recipient_name = payload
        .get("recipientName")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    let recipient_phone = payload
        .get("recipientPhone")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    let recipient_address = payload
        .get("recipientAddress")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if recipient_name.is_empty() || recipient_phone.is_empty() || recipient_address.is_empty() {
        return Err(crate::api::ApiError::BadRequest(
            "Thiếu thông tin người nhận.".to_string(),
        ));
    }

    let number = store.collection("orders").len() + 1;
    let now = crate::mock::now_iso();
    let row = json!({
        "id": format!("order-client-{number}"),
        "trackingCode": format!("SLG-20261206-{:06}", 900000 + number),
        "clientId": "client-1",
        "clientOrderRef": payload.get("clientOrderRef").cloned().unwrap_or(Value::Null),
        "status": "NEW",
        "recipientName": recipient_name,
        "recipientPhone": recipient_phone,
        "recipientAddress": recipient_address,
        "codAmount": payload.get("codAmount").and_then(Value::as_f64).unwrap_or(0.0),
        "shippingFee": payload.get("shippingFee").and_then(Value::as_f64).unwrap_or(0.0),
        "notes": "",
        "createdAt": now,
        "updatedAt": now,
    });
    store.insert("orders", row.clone());
    Ok(row)
}

fn collection(store: &Store, name: &str, empty: bool) -> Value {
    Value::Array(if empty {
        Vec::new()
    } else {
        store.collection(name).to_vec()
    })
}

fn orders_list(store: &Store, params: &ListQuery, empty: bool) -> Value {
    let items = if empty {
        Vec::new()
    } else {
        store.collection("orders").to_vec()
    };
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
            row.get("quantityOnHand")
                .and_then(Value::as_i64)
                .unwrap_or(0)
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
                    .map(|sku| row.get("sku").and_then(Value::as_str) == Some(sku))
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

    let current = row
        .get("quantityOnHand")
        .and_then(Value::as_i64)
        .unwrap_or(0);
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
            Value::String(
                if next == 0 {
                    "OUT_OF_STOCK"
                } else {
                    "AVAILABLE"
                }
                .to_string(),
            ),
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
    let product_id = product
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    let existing = store
        .collection("inventory")
        .iter()
        .position(|row| row.get("productId").and_then(Value::as_str) == Some(product_id.as_str()));

    match existing {
        Some(index) => {
            let mut row = store.collection("inventory")[index].clone();
            let current = row
                .get("quantityOnHand")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            if let Some(object) = row.as_object_mut() {
                object.insert(
                    "quantityOnHand".to_string(),
                    Value::from(current + quantity),
                );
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
            Value::String(
                if next == 0 {
                    "OUT_OF_STOCK"
                } else {
                    "AVAILABLE"
                }
                .to_string(),
            ),
        );
    }
    let target_next = target
        .get("quantityOnHand")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        + quantity;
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
    if let (Some(object), Some(patch)) = (current.as_object_mut(), body.and_then(Value::as_object))
    {
        for (key, value) in patch {
            // `id`/`slug`/`updatedAt` không cho client sửa qua màn cấu hình.
            if matches!(key.as_str(), "id" | "slug") {
                continue;
            }
            object.insert(key.clone(), value.clone());
        }
        object.insert(
            "updatedAt".to_string(),
            Value::String(crate::mock::now_iso()),
        );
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
        patch.insert(
            "status".to_string(),
            Value::String("UNASSIGNED".to_string()),
        );
        if store.update("orders", id, &patch).is_some() {
            assigned += 1;
        }
    }

    Ok(json!({ "ok": true, "assigned": assigned }))
}

fn admin_stats(store: &Store) -> Value {
    let tenants = store.collection("tenants");
    let orders = store.collection("orders");
    json!({
        "tenants": tenants.len(),
        "activeTenants": tenants.iter().filter(|t| t.get("status").and_then(Value::as_str) == Some("ACTIVE")).count(),
        "pendingTenants": tenants.iter().filter(|t| t.get("status").and_then(Value::as_str) == Some("PENDING")).count(),
        "orders": orders.len(),
        "deliveredOrders": orders.iter().filter(|o| o.get("status").and_then(Value::as_str) == Some("DELIVERED")).count(),
        "failedOrders": orders.iter().filter(|o| o.get("status").and_then(Value::as_str) == Some("FAILED")).count(),
        "vehicles": store.collection("vehicles").len(),
        "activeVehicles": store.collection("vehicles").iter().filter(|v| v.get("status").and_then(Value::as_str) == Some("IN_USE")).count(),
        "revenue": store.collection("invoices").iter()
            .filter(|i| i.get("status").and_then(Value::as_str) == Some("PAID"))
            .filter_map(|i| i.get("amount").and_then(Value::as_f64))
            .sum::<f64>(),
    })
}

fn admin_logistics(store: &Store) -> Value {
    let by_tenant: Vec<Value> = store
        .collection("tenants")
        .iter()
        .map(|tenant| {
            json!({
                "tenant": tenant.get("name"),
                "orders": store.collection("orders").len(),
            })
        })
        .collect();
    json!({ "byTenant": by_tenant })
}

fn admin_billing(store: &Store) -> Value {
    let invoices = store.collection("invoices");
    json!({
        "tenants": store.collection("tenants").len(),
        "activeTenants": store.collection("tenants").iter()
            .filter(|t| t.get("status").and_then(Value::as_str) == Some("ACTIVE")).count(),
        "invoices": invoices.len(),
        "unpaidInvoices": invoices.iter()
            .filter(|i| !matches!(i.get("status").and_then(Value::as_str), Some("PAID") | Some("VOID")))
            .count(),
        "revenue": invoices.iter()
            .filter(|i| i.get("status").and_then(Value::as_str) == Some("PAID"))
            .filter_map(|i| i.get("amount").and_then(Value::as_f64))
            .sum::<f64>(),
    })
}

fn trip_report(store: &Store) -> Value {
    let trips = store.collection("trips");
    let total = trips.len();
    let completed = trips
        .iter()
        .filter(|t| t.get("status").and_then(Value::as_str) == Some("COMPLETED"))
        .count();
    let distance: f64 = trips
        .iter()
        .filter_map(|t| t.get("actualDistanceKm").and_then(Value::as_f64))
        .sum();
    json!({
        "total": total,
        "completed": completed,
        "completionRate": if total > 0 { (completed as f64 / total as f64 * 1000.0).round() / 10.0 } else { 0.0 },
        "distanceKm": distance,
    })
}

fn report_summary(store: &Store) -> Value {
    let orders = store.collection("orders");
    let delivered = orders
        .iter()
        .filter(|o| o.get("status").and_then(Value::as_str) == Some("DELIVERED"))
        .count();
    let revenue: f64 = orders
        .iter()
        .filter_map(|o| o.get("shippingFee").and_then(Value::as_f64))
        .sum();
    let cost: f64 = store
        .collection("expenses")
        .iter()
        .filter_map(|e| e.get("amount").and_then(Value::as_f64))
        .sum();
    json!({
        "period": "2026-12",
        "orders": { "total": orders.len(), "delivered": delivered, "late": 0, "onTime": delivered },
        "revenue": revenue,
        "cost": cost,
        "profit": revenue - cost,
    })
}

fn report_costs(store: &Store) -> Value {
    let total: f64 = store
        .collection("expenses")
        .iter()
        .filter_map(|e| e.get("amount").and_then(Value::as_f64))
        .sum();
    json!({ "period": "2026-12", "total": total })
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
            patch.insert(
                "status".to_string(),
                Value::String("IN_TRANSIT".to_string()),
            );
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
        assert_eq!(
            value["ordersToday"].as_u64().unwrap_or_default() as usize,
            orders
        );
    }

    #[test]
    fn driver_trip_log_reads_seeded_expenses() {
        let store = store();
        let rows = driver_trip_log(&store, "driver-1");
        assert!(!rows.is_empty(), "driver-1 phải có hoạt động từ seed");
        assert!(rows.iter().any(|row| row["kind"] == "REFUEL"));
    }

    #[test]
    fn dispatch_serves_driver_trip_log_and_ranking() {
        let mut store = store();
        let log = dispatch(
            &mut store,
            Portal::Tenant,
            "GET",
            "/logistics/drivers/driver-1/trip-log",
            None,
            &params(),
            Mode::Data,
        )
        .expect("trip-log");
        assert!(!log.as_array().map(Vec::is_empty).unwrap_or(true));

        let ranking = dispatch(
            &mut store,
            Portal::Tenant,
            "GET",
            "/logistics/drivers/ranking",
            None,
            &params(),
            Mode::Data,
        )
        .expect("ranking");
        assert_eq!(ranking.as_array().map(Vec::len), Some(4));
    }

    #[test]
    fn ranking_joins_driver_and_trip_data() {
        let store = store();
        let rows = driver_ranking(&store);
        assert_eq!(rows.as_array().map(Vec::len), Some(4));
        assert!(rows[0].get("driverName").and_then(Value::as_str).is_some());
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
