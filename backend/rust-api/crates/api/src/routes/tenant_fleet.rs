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

//! Đội xe: xe, tài xế, geofence, GPS, và logistics control-tower (shipments,
//! dispatch, routing, báo cáo, SOS, chi phí, COD).
//!
//! Hành vi bám controller Nest; chỗ nào Nest gọi service/model không có trong
//! schema thì trả 400 kèm lý do rõ ràng thay vì số liệu bịa.

use axum::{
    extract::{Path, Query, State},
    routing::{get, post},
    Json, Router,
};
use domain::Permission;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{Postgres, Transaction};

use crate::{
    auth::AuthUser,
    error::ApiError,
    routes::{
        audit::{self, Entry},
        net::ClientIp,
        support::{guard, iso, opt_iso, page, tx_of, PageQuery},
    },
    state::AppState,
};

use chrono::Utc;
use infra::{DbTime, TenantTx};

pub const PUBLIC_PATHS: &[&str] = &[];

pub const PROTECTED_PATHS: &[&str] = &[
    "GET /api/v1/vehicles",
    "POST /api/v1/vehicles",
    "GET /api/v1/vehicles/fleet",
    "GET /api/v1/vehicles/{id}",
    "PATCH /api/v1/vehicles/{id}",
    "DELETE /api/v1/vehicles/{id}",
    "POST /api/v1/vehicles/fuel",
    "POST /api/v1/vehicles/maintenance",
    "GET /api/v1/drivers",
    "POST /api/v1/drivers",
    "GET /api/v1/drivers/{id}",
    "PATCH /api/v1/drivers/{id}",
    "GET /api/v1/logistics/drivers/{id}/trip-log",
    "GET /api/v1/logistics/shipments",
    "GET /api/v1/logistics/reports/trips",
    "GET /api/v1/logistics/reports/fleet",
];

pub fn public_router() -> Router<AppState> {
    Router::new()
}

pub fn protected_router() -> Router<AppState> {
    Router::new()
        .route("/vehicles", get(list_vehicles).post(create_vehicle))
        .route("/vehicles/fleet", get(fleet_utilization))
        .route(
            "/vehicles/{id}",
            get(vehicle_detail)
                .patch(update_vehicle)
                .delete(remove_vehicle),
        )
        .route("/vehicles/fuel", post(log_fuel))
        .route("/vehicles/maintenance", post(log_maintenance))
        .route("/drivers", get(list_drivers).post(create_driver))
        .route("/drivers/{id}", get(driver_detail).patch(update_driver))
        .route("/logistics/drivers/{id}/trip-log", get(driver_trip_log))
        .route("/logistics/shipments", get(list_shipments))
        .route("/logistics/reports/trips", get(report_trips))
        .route("/logistics/reports/fleet", get(report_fleet))
}

async fn ctx(
    tx: &TenantTx,
) -> Result<tokio::sync::MutexGuard<'_, Option<Transaction<'static, Postgres>>>, ApiError> {
    guard(tx).await
}

#[derive(Debug, Deserialize)]
struct ListQuery {
    #[serde(default)]
    status: String,
    #[serde(default)]
    search: String,
    #[serde(default)]
    q: String,
    #[serde(default = "one")]
    page: i64,
    #[serde(default = "twenty")]
    limit: i64,
}

fn one() -> i64 {
    1
}

fn twenty() -> i64 {
    20
}

impl ListQuery {
    fn page_query(&self) -> PageQuery {
        PageQuery {
            page: self.page,
            limit: self.limit,
        }
    }

    fn term(&self) -> &str {
        if self.search.trim().is_empty() {
            self.q.trim()
        } else {
            self.search.trim()
        }
    }
}

/// `(id, plate_number, type, capacity_kg, capacity_cbm, status, created_at, updated_at)`.
#[allow(clippy::type_complexity)]
type VehicleRow = (
    String,
    String,
    String,
    f64,
    f64,
    String,
    DbTime,
    DbTime,
    String,
    Option<DbTime>,
);

const VEHICLE_SELECT: &str = "id, plate_number, \"type\", capacity_kg::float8, \
     capacity_cbm::float8, status, created_at, updated_at, tenant_id, deleted_at";

fn vehicle_json(row: &VehicleRow) -> Value {
    json!({
        "id": row.0,
        "plateNumber": row.1,
        "type": row.2,
        "capacityKg": row.3,
        "capacityCbm": row.4,
        "status": row.5,
        "createdAt": iso(row.6),
        "updatedAt": iso(row.7),
        // Nest `vehicle.findMany` không `select` → trả cả hai cột.
        "tenantId": row.8,
        "deletedAt": opt_iso(row.9),
    })
}

async fn list_vehicles(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::VehiclesRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let page_query = query.page_query();
    let pattern = format!("%{}%", query.term());

    let rows: Vec<VehicleRow> = sqlx::query_as(&format!(
        "SELECT {VEHICLE_SELECT} FROM vehicles \
         WHERE deleted_at IS NULL AND ($1 = '' OR status = $1) \
           AND ($2 = '%%' OR plate_number ILIKE $2 OR \"type\" ILIKE $2) \
         ORDER BY created_at DESC LIMIT $3 OFFSET $4"
    ))
    .bind(query.status.trim())
    .bind(&pattern)
    .bind(page_query.limit())
    .bind(page_query.offset())
    .fetch_all(&mut **tx)
    .await?;

    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM vehicles WHERE deleted_at IS NULL \
           AND ($1 = '' OR status = $1) \
           AND ($2 = '%%' OR plate_number ILIKE $2 OR \"type\" ILIKE $2)",
    )
    .bind(query.status.trim())
    .bind(&pattern)
    .fetch_one(&mut **tx)
    .await?;

    let items: Vec<Value> = rows.iter().map(vehicle_json).collect();
    Ok(page(items, total, &page_query))
}

async fn vehicle_detail(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::VehiclesRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: Option<VehicleRow> = sqlx::query_as(&format!(
        "SELECT {VEHICLE_SELECT} FROM vehicles WHERE id = $1 AND deleted_at IS NULL LIMIT 1"
    ))
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    let row = row.ok_or(ApiError::NotFound)?;
    let mut value = vehicle_json(&row);

    // 10 chuyến gần nhất, như Nest include `trips: take 10`.
    let trips: Vec<(String, String, Option<DbTime>)> = sqlx::query_as(
        "SELECT id, trip_code, departure_time FROM trips \
         WHERE vehicle_id = $1 ORDER BY created_at DESC LIMIT 10",
    )
    .bind(&id)
    .fetch_all(&mut **tx)
    .await?;

    if let Some(object) = value.as_object_mut() {
        object.insert(
            "trips".to_string(),
            Value::Array(
                trips
                    .into_iter()
                    .map(|(id, code, departure)| {
                        json!({
                            "id": id,
                            "tripCode": code,
                            "departureTime": opt_iso(departure),
                        })
                    })
                    .collect(),
            ),
        );
    }

    Ok(Json(value))
}

#[derive(Debug, Deserialize)]
struct CreateVehicleBody {
    #[serde(rename = "plateNumber")]
    plate_number: String,
    #[serde(rename = "type")]
    vehicle_type: String,
    #[serde(rename = "capacityKg", default)]
    capacity_kg: Option<f64>,
    #[serde(rename = "capacityCbm", default)]
    capacity_cbm: Option<f64>,
}

async fn create_vehicle(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<CreateVehicleBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("tms")?;
    user.require(Permission::VehiclesManage)?;

    // Nest từng tạo với status "ACTIVE" — giá trị không tồn tại trong bộ
    // AVAILABLE|IN_USE|MAINTENANCE, khiến xe mới không dispatch được.
    let plate = body.plate_number.trim();
    if plate.is_empty() || body.vehicle_type.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "Biển số và loại xe là bắt buộc.".to_string(),
        ));
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let duplicate: Option<String> = sqlx::query_scalar(
        // Không lọc `deleted_at`: unique index `(tenant_id, plate_number)` vẫn
        // tính bản ghi đã xoá mềm, nên biển số của xe đã xoá vẫn chiếm chỗ.
        // Lọc `deleted_at IS NULL` ở đây khiến INSERT bên dưới ném 23505 và
        // người dùng nhận 500 thay vì 409 kèm lý do.
        "SELECT id FROM vehicles WHERE plate_number = $1",
    )
    .bind(plate)
    .fetch_optional(&mut **tx)
    .await?;
    if duplicate.is_some() {
        return Err(ApiError::Conflict(format!("Biển số {plate} đã tồn tại.")));
    }

    let row: VehicleRow = sqlx::query_as(&format!(
        "INSERT INTO vehicles (plate_number, \"type\", capacity_kg, capacity_cbm, status, id, updated_at) \
         VALUES ($1, $2, $3, $4, 'AVAILABLE', gen_random_uuid(), now()) RETURNING {VEHICLE_SELECT}"
    ))
    .bind(plate)
    .bind(body.vehicle_type.trim())
    .bind(body.capacity_kg.unwrap_or(0.0).max(0.0))
    .bind(body.capacity_cbm.unwrap_or(0.0).max(0.0))
    .fetch_one(&mut **tx)
    .await
    // Chốt chặn cuối: hai request tạo cùng biển số song song có thể lọt qua
    // bước kiểm tra phía trên; 23505 phải thành 409, không phải 500.
    .map_err(|error| match &error {
        sqlx::Error::Database(database) if database.code().as_deref() == Some("23505") => {
            ApiError::Conflict(format!("Biển số {plate} đã tồn tại."))
        }
        _ => ApiError::Database(error),
    })?;

    let value = vehicle_json(&row);
    audit::record(
        tx,
        Entry::new(&user, &ip, "VEHICLE_CREATED", "Vehicle")
            .with_resource(&row.0)
            .with_new(value.clone()),
    )
    .await?;

    Ok(Json(value))
}

#[derive(Debug, Deserialize)]
struct UpdateVehicleBody {
    #[serde(rename = "plateNumber", default)]
    plate_number: Option<String>,
    #[serde(rename = "type", default)]
    vehicle_type: Option<String>,
    #[serde(rename = "capacityKg", default)]
    capacity_kg: Option<f64>,
    #[serde(rename = "capacityCbm", default)]
    capacity_cbm: Option<f64>,
    #[serde(default)]
    status: Option<String>,
}

pub(crate) fn valid_vehicle_status(status: &str) -> bool {
    matches!(status, "AVAILABLE" | "IN_USE" | "MAINTENANCE")
}

async fn update_vehicle(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<UpdateVehicleBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("tms")?;
    user.require(Permission::VehiclesManage)?;

    if let Some(status) = body.status.as_deref() {
        if !valid_vehicle_status(status) {
            return Err(ApiError::BadRequest(format!(
                "Trạng thái xe {status} không hợp lệ (AVAILABLE|IN_USE|MAINTENANCE)."
            )));
        }
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    // Đổi biển số: kiểm trùng **không** lọc `deleted_at` vì unique index
    // `(tenant_id, plate_number)` vẫn giữ bản ghi đã xoá mềm. Báo 409 kèm biển
    // số thay vì để UPDATE ném 23505 thành 500.
    if let Some(plate) = body
        .plate_number
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        let duplicate: Option<String> =
            sqlx::query_scalar("SELECT id FROM vehicles WHERE plate_number = $1 AND id <> $2")
                .bind(plate)
                .bind(&id)
                .fetch_optional(&mut **tx)
                .await?;
        if duplicate.is_some() {
            return Err(ApiError::Conflict(format!(
                "Biển số {plate} đã thuộc về xe khác."
            )));
        }
    }

    let before: Option<VehicleRow> = sqlx::query_as(&format!(
        "SELECT {VEHICLE_SELECT} FROM vehicles WHERE id = $1 AND deleted_at IS NULL LIMIT 1"
    ))
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;
    let before = before.ok_or(ApiError::NotFound)?;

    let row: Option<VehicleRow> = sqlx::query_as(&format!(
        "UPDATE vehicles SET plate_number = COALESCE($2, plate_number), \
           \"type\" = COALESCE($3, \"type\"), \
           capacity_kg = COALESCE($4, capacity_kg), \
           capacity_cbm = COALESCE($5, capacity_cbm), \
           status = COALESCE($6, status), updated_at = now() \
         WHERE id = $1 AND deleted_at IS NULL RETURNING {VEHICLE_SELECT}"
    ))
    .bind(&id)
    .bind(body.plate_number.as_deref().map(str::trim))
    .bind(body.vehicle_type.as_deref().map(str::trim))
    .bind(body.capacity_kg)
    .bind(body.capacity_cbm)
    .bind(body.status.as_deref())
    .fetch_optional(&mut **tx)
    .await
    // Đổi sang biển số của xe khác (kể cả xe đã xoá mềm) đụng unique index
    // `(tenant_id, plate_number)`; 23505 phải là 409 chứ không phải 500.
    .map_err(|error| match &error {
        sqlx::Error::Database(database) if database.code().as_deref() == Some("23505") => {
            ApiError::Conflict("Biển số đã thuộc về xe khác.".to_string())
        }
        _ => ApiError::Database(error),
    })?;

    match row {
        Some(row) => {
            audit::record(
                tx,
                Entry::new(&user, &ip, "VEHICLE_UPDATED", "Vehicle")
                    .with_resource(&id)
                    .with_old(vehicle_json(&before))
                    .with_new(vehicle_json(&row)),
            )
            .await?;
            Ok(Json(vehicle_json(&row)))
        }
        None => Err(ApiError::NotFound),
    }
}

async fn remove_vehicle(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("tms")?;
    user.require(Permission::VehiclesManage)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    // Xe đang chạy chuyến thì không xoá: xoá mềm sẽ làm chuyến trỏ tới xe
    // "không tồn tại" trong mọi màn hình.
    let active: Option<String> = sqlx::query_scalar(
        "SELECT id FROM trips WHERE vehicle_id = $1 \
         AND status IN ('DISPATCHED','IN_PROGRESS','IN_TRANSIT') LIMIT 1",
    )
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;
    if active.is_some() {
        return Err(ApiError::BadRequest(
            "Xe đang chạy chuyến, không xoá được.".to_string(),
        ));
    }

    let before: Option<VehicleRow> = sqlx::query_as(&format!(
        "SELECT {VEHICLE_SELECT} FROM vehicles WHERE id = $1 AND deleted_at IS NULL LIMIT 1"
    ))
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;
    let before = before.ok_or(ApiError::NotFound)?;

    let row: Option<VehicleRow> = sqlx::query_as(&format!(
        "UPDATE vehicles SET deleted_at = now(), updated_at = now() \
         WHERE id = $1 AND deleted_at IS NULL RETURNING {VEHICLE_SELECT}"
    ))
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    match row {
        Some(row) => {
            audit::record(
                tx,
                Entry::new(&user, &ip, "VEHICLE_DELETED", "Vehicle")
                    .with_resource(&id)
                    .with_old(vehicle_json(&before))
                    .with_new(json!({ "plateNumber": &row.1, "deleted": true })),
            )
            .await?;
            Ok(Json(vehicle_json(&row)))
        }
        None => Err(ApiError::NotFound),
    }
}

async fn fleet_utilization(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::VehiclesRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let (total, ready): (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE status IN ('AVAILABLE','IN_USE')) \
         FROM vehicles WHERE deleted_at IS NULL",
    )
    .fetch_one(&mut **tx)
    .await?;

    let active_trips: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM trips WHERE status IN ('DISPATCHED','IN_PROGRESS')",
    )
    .fetch_one(&mut **tx)
    .await?;

    // Nest trả `activeTrips / totalVehicles` **không làm tròn** và không có
    // field `activeTrips`.
    let utilization = if total > 0 {
        active_trips as f64 / total as f64
    } else {
        0.0
    };

    Ok(Json(json!({
        "data": {
            "totalVehicles": total,
            "activeVehicles": ready,
            "utilization": utilization,
        },
    })))
}

/// `(id, user_full_name, phone, license_class, status, license_expiry, email)`.
///
/// Tên tài xế nằm ở `tenant_users.full_name`; bảng `drivers` chỉ có `user_id`
/// (xem `backend/rust-api/migrations/20240615000000_init_full_schema.sql`).
/// `email` cần cho fallback `phone` giống Nest
/// (`phone = user.phone || user.email || 'N/A'`).
type DriverRow = (
    String,
    String,
    Option<String>,
    String,
    String,
    DbTime,
    String,
);

/// Shape đúng như `drivers.controller.ts` của Nest: chỉ 7 field
/// (`id, name, phone, licenseNumber, status, vehicleAssigned, currentLocation`).
/// Rust trước đây thêm `fullName`/`licenseClass`/`licenseExpiry` — keys thừa làm
/// parity lệch và portal Next không đọc.
/// Đọc `last_known_location` (cột `geometry`) thành GeoJSON như Nest.
///
/// Prisma không select được cột PostGIS nên Nest đọc riêng bằng `ST_AsGeoJSON`;
/// thiếu bước này thì mọi tài xế trả `currentLocation: null` dù GPS đã ghi, và
/// bản đồ điều phối trống.
async fn load_location(
    tx: &mut Transaction<'static, Postgres>,
    driver_id: &str,
) -> Result<Option<Value>, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT ST_AsGeoJSON(last_known_location)::json FROM drivers \
         WHERE id = $1 AND last_known_location IS NOT NULL LIMIT 1",
    )
    .bind(driver_id)
    .fetch_optional(&mut **tx)
    .await?)
}

fn driver_view(row: &DriverRow, vehicle: Option<String>, location: Option<Value>) -> Value {
    let phone = row
        .2
        .clone()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| (!row.6.trim().is_empty()).then(|| row.6.clone()))
        .unwrap_or_else(|| "N/A".to_string());

    json!({
        "id": row.0,
        "name": row.1,
        "phone": phone,
        "licenseNumber": format!("{}-{}", row.3, row.0.chars().take(6).collect::<String>().to_uppercase()),
        "status": row.4,
        "vehicleAssigned": vehicle,
        "currentLocation": location,
    })
}

async fn list_drivers(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let pattern = format!("%{}%", query.term());
    let rows: Vec<DriverRow> = sqlx::query_as(
        // `d.deleted_at IS NULL`: hồ sơ tài xế đã xoá mềm vẫn còn trong bảng,
        // nhưng không được hiện ở màn hình đội xe (xe đã lọc đúng như vậy).
        "SELECT d.id, COALESCE(u.full_name, ''), u.phone, d.license_class, d.status, \
                d.license_expiry, COALESCE(u.email, '') \
         FROM drivers d LEFT JOIN tenant_users u ON u.id = d.user_id \
         WHERE d.deleted_at IS NULL \
           AND ($1 = '' OR d.status = $1) AND ($2 = '%%' OR u.full_name ILIKE $2) \
         ORDER BY u.full_name ASC",
    )
    .bind(query.status.trim())
    .bind(&pattern)
    .fetch_all(&mut **tx)
    .await?;

    let mut items = Vec::with_capacity(rows.len());
    for row in &rows {
        // Nest chỉ coi chuyến `IN_PROGRESS` là "đang chạy" nên tài xế đã được
        // điều phối nhưng chưa xuất bến hiện `vehicleAssigned: undefined`, dù
        // xe đã gán thật. Danh sách tài xế dùng để biết ai đang dùng xe nào,
        // nên tính cả `DISPATCHED` — đúng nghiệp vụ hơn (xem
        // `ASSIGNED_VEHICLE_TRIP_STATUSES`).
        let vehicle: Option<String> = sqlx::query_scalar(
            "SELECT v.plate_number FROM trips t JOIN vehicles v ON v.id = t.vehicle_id \
             WHERE t.driver_id = $1 AND t.status IN ('DISPATCHED','IN_PROGRESS') \
             ORDER BY t.created_at DESC LIMIT 1",
        )
        .bind(&row.0)
        .fetch_optional(&mut **tx)
        .await?;
        // `last_known_location` là `geometry` mà Prisma không select được, nên
        // Nest đọc riêng bằng `ST_AsGeoJSON`. Trước đây Rust luôn trả `null` ⇒
        // bản đồ điều phối không thấy tài xế dù GPS đã ghi.
        let location = load_location(tx, &row.0).await?;
        items.push(driver_view(row, vehicle, location));
    }

    Ok(Json(Value::Array(items)))
}

async fn driver_detail(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: Option<DriverRow> = sqlx::query_as(
        "SELECT d.id, COALESCE(u.full_name, ''), u.phone, d.license_class, d.status, \
                d.license_expiry, COALESCE(u.email, '') \
         FROM drivers d LEFT JOIN tenant_users u ON u.id = d.user_id \
         WHERE d.id = $1 AND d.deleted_at IS NULL LIMIT 1",
    )
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;
    let row = row.ok_or(ApiError::NotFound)?;

    let location = load_location(tx, &row.0).await?;
    let mut value = driver_view(&row, None, location);
    let trips: Vec<(String, String, Option<DbTime>)> = sqlx::query_as(
        "SELECT id, trip_code, departure_time FROM trips WHERE driver_id = $1 \
         ORDER BY created_at DESC LIMIT 10",
    )
    .bind(&id)
    .fetch_all(&mut **tx)
    .await?;

    if let Some(object) = value.as_object_mut() {
        object.insert(
            "trips".to_string(),
            Value::Array(
                trips
                    .into_iter()
                    .map(|(trip_id, code, departure)| {
                        json!({
                            "id": trip_id,
                            "tripCode": code,
                            "departureTime": opt_iso(departure),
                        })
                    })
                    .collect(),
            ),
        );
    }

    Ok(Json(value))
}

#[derive(Debug, Deserialize)]
struct CreateDriverBody {
    #[serde(rename = "userId", default)]
    user_id: Option<String>,
    #[serde(rename = "licenseClass", default)]
    license_class: Option<String>,
    #[serde(rename = "licenseExpiry", default)]
    license_expiry: Option<String>,
}

async fn create_driver(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<CreateDriverBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("tms")?;
    user.require(Permission::DriversManage)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    // Nest cho bỏ `userId` và tự lấy user ACTIVE chưa gắn hồ sơ tài xế.
    let user_id = match body
        .user_id
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        Some(id) => {
            let exists: Option<String> = sqlx::query_scalar(
                "SELECT id FROM tenant_users WHERE id = $1 AND deleted_at IS NULL",
            )
            .bind(id)
            .fetch_optional(&mut **tx)
            .await?;
            if exists.is_none() {
                return Err(ApiError::BadRequest(format!(
                    "Người dùng {id} không tồn tại trong tenant này."
                )));
            }
            id.to_string()
        }
        None => sqlx::query_scalar(
            "SELECT u.id FROM tenant_users u LEFT JOIN drivers d ON d.user_id = u.id \
             WHERE d.id IS NULL AND u.status = 'ACTIVE' AND u.deleted_at IS NULL LIMIT 1",
        )
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| {
            ApiError::BadRequest("Không còn người dùng ACTIVE nào để gán hồ sơ tài xế.".to_string())
        })?,
    };

    let license_class = body
        .license_class
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("C");

    let expiry: DbTime = match body.license_expiry.as_deref().map(str::trim) {
        Some(raw) if !raw.is_empty() => DbTime::from(
            chrono::DateTime::parse_from_rfc3339(raw)
                .map_err(|_| ApiError::BadRequest("licenseExpiry không hợp lệ.".to_string()))?
                .with_timezone(&Utc),
        ),
        _ => DbTime::now() + chrono::Duration::days(365 * 5),
    };
    if expiry < DbTime::now() {
        return Err(ApiError::BadRequest(
            "Bằng lái đã hết hạn, không tạo hồ sơ được.".to_string(),
        ));
    }

    let row: DriverRow = sqlx::query_as(
        "INSERT INTO drivers (user_id, license_class, license_expiry, status, id, updated_at) \
         VALUES ($1, $2, $3, 'AVAILABLE', gen_random_uuid(), now()) \
         RETURNING id, (SELECT full_name FROM tenant_users WHERE id = $1), NULL::text, \
                   license_class, status, license_expiry, \
                   (SELECT COALESCE(email, '') FROM tenant_users WHERE id = $1)",
    )
    .bind(&user_id)
    .bind(license_class)
    .bind(expiry)
    .fetch_one(&mut **tx)
    .await
    .map_err(|error| match &error {
        sqlx::Error::Database(database) if database.code().as_deref() == Some("23505") => {
            ApiError::Conflict("Người dùng này đã có hồ sơ tài xế.".to_string())
        }
        _ => ApiError::Database(error),
    })?;

    let value = driver_view(&row, None, None);
    audit::record(
        tx,
        Entry::new(&user, &ip, "DRIVER_CREATED", "Driver")
            .with_resource(&row.0)
            .with_new(json!({
                "userId": &user_id,
                "name": &row.1,
                "licenseClass": &row.3,
                "licenseExpiry": row.5,
                "status": &row.4,
            })),
    )
    .await?;

    Ok(Json(value))
}

#[derive(Debug, Deserialize)]
struct UpdateDriverBody {
    #[serde(rename = "licenseClass", default)]
    license_class: Option<String>,
    #[serde(rename = "licenseExpiry", default)]
    license_expiry: Option<String>,
    #[serde(default)]
    status: Option<String>,
}

fn valid_driver_status(status: &str) -> bool {
    matches!(
        status,
        "AVAILABLE" | "ON_TRIP" | "OFF_DUTY" | "SUSPENDED" | "OFFLINE"
    )
}

async fn update_driver(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<UpdateDriverBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("tms")?;
    user.require(Permission::DriversManage)?;

    if let Some(status) = body.status.as_deref() {
        if !valid_driver_status(status) {
            return Err(ApiError::BadRequest(format!(
                "Trạng thái tài xế {status} không hợp lệ."
            )));
        }
    }

    let expiry = match body.license_expiry.as_deref().map(str::trim) {
        Some(raw) if !raw.is_empty() => Some(
            chrono::DateTime::parse_from_rfc3339(raw)
                .map_err(|_| ApiError::BadRequest("licenseExpiry không hợp lệ.".to_string()))?
                .with_timezone(&Utc),
        ),
        _ => None,
    };

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    // `$1` là `drivers.id`, nên không được dùng làm `tenant_users.id` — subquery
    // cũ luôn trả NULL, và `DriverRow.1` là `String` (không `Option`) ⇒ decode
    // UnexpectedNull ⇒ 500 sau khi UPDATE đã thành công. Tra user qua `drivers`.
    let before: Option<DriverRow> = sqlx::query_as(
        "SELECT d.id, COALESCE(u.full_name, ''), u.phone, d.license_class, d.status, \
                d.license_expiry, COALESCE(u.email, '') \
         FROM drivers d LEFT JOIN tenant_users u ON u.id = d.user_id \
         WHERE d.id = $1 AND d.deleted_at IS NULL LIMIT 1",
    )
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;
    let before = before.ok_or(ApiError::NotFound)?;

    let row: Option<DriverRow> = sqlx::query_as(
        "UPDATE drivers SET license_class = COALESCE($2, license_class), \
           license_expiry = COALESCE($3, license_expiry), \
           status = COALESCE($4, status), updated_at = now() \
         WHERE id = $1 AND deleted_at IS NULL \
         RETURNING id, \
                   (SELECT u.full_name FROM tenant_users u \
                     JOIN drivers dd ON dd.user_id = u.id WHERE dd.id = $1), \
                   NULL::text, license_class, status, license_expiry, \
                   (SELECT COALESCE(u.email, '') FROM tenant_users u \
                     JOIN drivers dd ON dd.user_id = u.id WHERE dd.id = $1)",
    )
    .bind(&id)
    .bind(body.license_class.as_deref().map(str::trim))
    .bind(expiry)
    .bind(body.status.as_deref())
    .fetch_optional(&mut **tx)
    .await?;

    match row {
        Some(row) => {
            audit::record(
                tx,
                Entry::new(&user, &ip, "DRIVER_UPDATED", "Driver")
                    .with_resource(&id)
                    .with_old(json!({
                        "licenseClass": &before.3,
                        "licenseExpiry": before.5,
                        "status": &before.4,
                    }))
                    .with_new(json!({
                        "licenseClass": &row.3,
                        "licenseExpiry": row.5,
                        "status": &row.4,
                    })),
            )
            .await?;
            let location = load_location(tx, &row.0).await?;
            Ok(Json(driver_view(&row, None, location)))
        }
        None => Err(ApiError::NotFound),
    }
}

/// `(id, trip_code, plate_number, status, departure_time, return_time, actual_distance_km)`.
type TripLogRow = (
    String,
    String,
    Option<String>,
    String,
    Option<DbTime>,
    Option<DbTime>,
    Option<f64>,
);

async fn driver_trip_log(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let exists: Option<String> =
        sqlx::query_scalar("SELECT id FROM drivers WHERE id = $1 AND deleted_at IS NULL")
            .bind(&id)
            .fetch_optional(&mut **tx)
            .await?;
    if exists.is_none() {
        return Err(ApiError::NotFound);
    }

    let rows: Vec<TripLogRow> = sqlx::query_as(
        "SELECT t.id, t.trip_code, v.plate_number, t.status, t.departure_time, \
                t.return_time, t.actual_distance_km::float8 \
         FROM trips t LEFT JOIN vehicles v ON v.id = t.vehicle_id \
         WHERE t.driver_id = $1 ORDER BY t.created_at DESC LIMIT 100",
    )
    .bind(&id)
    .fetch_all(&mut **tx)
    .await?;

    Ok(Json(Value::Array(
        rows.into_iter()
            .map(
                |(trip_id, code, plate, status, departure, returned, distance)| {
                    json!({
                        "id": trip_id,
                        "tripCode": code,
                        "plateNumber": plate,
                        "status": status,
                        "departureTime": opt_iso(departure),
                        "returnTime": opt_iso(returned),
                        "actualDistanceKm": distance,
                    })
                },
            )
            .collect(),
    )))
}

#[derive(Debug, Deserialize)]
struct ExpenseLogBody {
    #[serde(rename = "vehicleId", default)]
    vehicle_id: Option<String>,
    #[serde(rename = "tripId", default)]
    trip_id: Option<String>,
    #[serde(rename = "driverId", default)]
    driver_id: Option<String>,
    #[serde(default)]
    cost: Option<f64>,
    #[serde(default)]
    liters: Option<f64>,
    #[serde(default)]
    km: Option<f64>,
    #[serde(default)]
    station: Option<String>,
    #[serde(rename = "type", default)]
    kind: Option<String>,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

/// Nest: nếu client không gửi `driverId`, lấy tài xế của chuyến đang chạy của xe.
async fn resolve_driver_trip(
    tx: &mut Transaction<'static, Postgres>,
    vehicle_id: Option<&str>,
    trip_id: Option<&str>,
    driver_id: Option<&str>,
) -> Result<(String, Option<String>), ApiError> {
    if let Some(driver_id) = driver_id.filter(|value| !value.trim().is_empty()) {
        return Ok((driver_id.to_string(), trip_id.map(str::to_string)));
    }

    let row: Option<(String, String)> = sqlx::query_as(
        // Chỉ lấy chuyến **đang chạy**: chuyến COMPLETED/CANCELLED vẫn giữ
        // `driver_id`, nên thiếu điều kiện này thì chi phí bị gán vào chuyến đã
        // đóng và báo cáo chi phí theo chuyến sai.
        "SELECT id, driver_id FROM trips \
         WHERE driver_id IS NOT NULL \
           AND status IN ('DISPATCHED','IN_PROGRESS','IN_TRANSIT','STARTED') \
           AND ($1 = '' OR vehicle_id = $1) \
           AND ($2 = '' OR id = $2) \
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(vehicle_id.unwrap_or_default())
    .bind(trip_id.unwrap_or_default())
    .fetch_optional(&mut **tx)
    .await?;

    match row {
        Some((id, driver_id)) => Ok((driver_id, Some(id))),
        None => Err(ApiError::BadRequest(
            "Không xác định được tài xế: cần driverId hoặc chuyến đang chạy.".to_string(),
        )),
    }
}

async fn insert_expense(
    tx: &mut Transaction<'static, Postgres>,
    driver_id: &str,
    trip_id: Option<String>,
    amount: f64,
    category: &str,
    note: Option<String>,
) -> Result<Value, ApiError> {
    let row: (String, f64, String, Option<String>, String, DbTime) = sqlx::query_as(
        "INSERT INTO driver_expenses (driver_id, trip_id, amount, category, note, status, id, updated_at) \
         VALUES ($1, $2, $3, $4, $5, 'PENDING', gen_random_uuid(), now()) \
         RETURNING id, amount::float8, category, note, status, created_at",
    )
    .bind(driver_id)
    .bind(trip_id.as_deref())
    .bind(amount)
    .bind(category)
    .bind(note.as_deref())
    .fetch_one(&mut **tx)
    .await?;

    Ok(json!({
        "id": row.0,
        "amount": row.1,
        "category": row.2,
        "note": row.3,
        "status": row.4,
        "createdAt": iso(row.5),
    }))
}

async fn log_fuel(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<ExpenseLogBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("tms")?;
    user.require(Permission::VehiclesManage)?;

    if let Some(vehicle_id) = body.vehicle_id.as_deref().filter(|v| !v.is_empty()) {
        let mut guard = ctx(&tx).await?;
        let tx = tx_of(&mut guard)?;
        let exists: Option<String> =
            sqlx::query_scalar("SELECT id FROM vehicles WHERE id = $1 AND deleted_at IS NULL")
                .bind(vehicle_id)
                .fetch_optional(&mut **tx)
                .await?;
        if exists.is_none() {
            return Err(ApiError::NotFound);
        }
    }

    let amount = match body.cost {
        Some(cost) if cost.is_finite() && cost >= 0.0 => cost,
        Some(_) => return Err(ApiError::BadRequest("cost không hợp lệ.".to_string())),
        // Nest không tự nhân lít × đơn giá (không có trường đơn giá); nếu
        // thiếu cost thì 0, không đoán giá nhiên liệu.
        None => 0.0,
    };

    let note = [
        body.liters.map(|liters| format!("{liters} L")),
        body.km.map(|km| format!("{km} km")),
        body.station.clone(),
        body.note.clone(),
    ]
    .into_iter()
    .flatten()
    .filter(|value| !value.trim().is_empty())
    .collect::<Vec<_>>()
    .join(" · ");

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let (driver_id, trip_id) = resolve_driver_trip(
        tx,
        body.vehicle_id.as_deref(),
        body.trip_id.as_deref(),
        body.driver_id.as_deref(),
    )
    .await?;

    let value = insert_expense(
        tx,
        &driver_id,
        trip_id.clone(),
        amount,
        "FUEL",
        (!note.is_empty()).then_some(note),
    )
    .await?;

    let expense_id = value
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    audit::record(
        tx,
        Entry::new(&user, &ip, "FUEL_LOGGED", "TripExpense")
            .with_resource(&expense_id)
            .with_new(json!({
                "driverId": &driver_id,
                "tripId": &trip_id,
                "vehicleId": &body.vehicle_id,
                "amount": amount,
                "category": "FUEL",
                "note": value.get("note"),
                "status": "PENDING",
            })),
    )
    .await?;

    Ok(Json(value))
}

async fn log_maintenance(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<ExpenseLogBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("tms")?;
    user.require(Permission::VehiclesManage)?;

    if let Some(vehicle_id) = body.vehicle_id.as_deref().filter(|v| !v.is_empty()) {
        let mut guard = ctx(&tx).await?;
        let tx = tx_of(&mut guard)?;
        let exists: Option<String> =
            sqlx::query_scalar("SELECT id FROM vehicles WHERE id = $1 AND deleted_at IS NULL")
                .bind(vehicle_id)
                .fetch_optional(&mut **tx)
                .await?;
        if exists.is_none() {
            return Err(ApiError::NotFound);
        }
    }

    let amount = match body.cost {
        Some(cost) if cost.is_finite() && cost >= 0.0 => cost,
        Some(_) => return Err(ApiError::BadRequest("cost không hợp lệ.".to_string())),
        None => 0.0,
    };

    let note = [body.kind.clone(), body.provider.clone(), body.note.clone()]
        .into_iter()
        .flatten()
        .filter(|value| !value.trim().is_empty())
        .collect::<Vec<_>>()
        .join(" · ");

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let (driver_id, trip_id) = resolve_driver_trip(
        tx,
        body.vehicle_id.as_deref(),
        body.trip_id.as_deref(),
        body.driver_id.as_deref(),
    )
    .await?;

    let value = insert_expense(
        tx,
        &driver_id,
        trip_id.clone(),
        amount,
        "MAINTENANCE",
        (!note.is_empty()).then_some(note),
    )
    .await?;

    let expense_id = value
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    audit::record(
        tx,
        Entry::new(&user, &ip, "MAINTENANCE_LOGGED", "TripExpense")
            .with_resource(&expense_id)
            .with_new(json!({
                "driverId": &driver_id,
                "tripId": &trip_id,
                "vehicleId": &body.vehicle_id,
                "amount": amount,
                "category": "MAINTENANCE",
                "note": value.get("note"),
                "status": "PENDING",
            })),
    )
    .await?;

    Ok(Json(value))
}

async fn list_shipments(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let status = query.status.trim();
    // Số thứ tự tham số phải khớp số `bind`: `$1` chỉ tồn tại khi lọc theo một
    // trạng thái cụ thể, còn `LIMIT` luôn là tham số cuối. Dùng `$2` cố định
    // trong khi chỉ bind một tham số làm PostgreSQL trả 500
    // ("bind message supplies 1 parameters, but prepared statement requires 2").
    let (filter, limit_placeholder) = match status {
        "ACTIVE" => (
            "AND t.status IN ('DISPATCHED','IN_PROGRESS','IN_TRANSIT','STARTED')",
            "$1",
        ),
        "" => ("", "$1"),
        _ => ("AND t.status = $1", "$2"),
    };

    let sql = format!(
        "SELECT t.id, t.trip_code, t.status, COALESCE(u.full_name, ''), v.plate_number, \
                t.departure_time, t.return_time \
         FROM trips t \
         LEFT JOIN drivers d ON d.id = t.driver_id \
         LEFT JOIN tenant_users u ON u.id = d.user_id \
         LEFT JOIN vehicles v ON v.id = t.vehicle_id \
         WHERE TRUE {filter} \
         ORDER BY t.created_at DESC LIMIT {limit_placeholder}"
    );

    let mut request = sqlx::query_as::<
        _,
        (
            String,
            String,
            String,
            Option<String>,
            Option<String>,
            Option<DbTime>,
            Option<DbTime>,
        ),
    >(&sql);
    if status != "ACTIVE" && !status.is_empty() {
        request = request.bind(status);
    }
    let rows = request
        .bind(query.limit.clamp(1, 100))
        .fetch_all(&mut **tx)
        .await?;

    // Điểm dừng theo chuyến để suy `origin`/`destination` như Nest.
    let trip_ids: Vec<String> = rows.iter().map(|row| row.0.clone()).collect();
    let mut stops_by_trip: std::collections::HashMap<String, Vec<(String, Option<String>)>> =
        std::collections::HashMap::new();
    if !trip_ids.is_empty() {
        let stop_rows: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT trip_id, stop_type, address FROM trip_stops \
             WHERE trip_id = ANY($1) ORDER BY sequence ASC",
        )
        .bind(&trip_ids)
        .fetch_all(&mut **tx)
        .await?;
        for (trip_id, kind, address) in stop_rows {
            stops_by_trip
                .entry(trip_id)
                .or_default()
                .push((kind, Some(address)));
        }
    }

    let items: Vec<Value> = rows
        .into_iter()
        .map(|(id, code, state, driver, plate, departure, returned)| {
            let progress = if state == "COMPLETED" {
                100
            } else if matches!(
                state.as_str(),
                "IN_TRANSIT" | "STARTED" | "IN_PROGRESS" | "DISPATCHED"
            ) {
                60
            } else {
                20
            };
            // Nest suy `origin`/`destination` từ điểm dừng PICKUP/DELIVERY.
            let stops: Vec<(String, Option<String>)> =
                stops_by_trip.get(&id).cloned().unwrap_or_default();
            let origin = stops
                .iter()
                .find(|(kind, _)| kind == "PICKUP")
                .or_else(|| stops.first())
                .and_then(|(_, address)| address.clone())
                .unwrap_or_else(|| "—".to_string());
            let destination = stops
                .iter()
                .rev()
                .find(|(kind, _)| kind == "DELIVERY")
                .or_else(|| stops.last())
                .and_then(|(_, address)| address.clone())
                .unwrap_or_else(|| "—".to_string());
            json!({
                "id": id,
                "trackingNumber": code,
                // Nest: `trip.driver?.user?.fullName || "Unassigned"`. `COALESCE`
                // trong SQL trả chuỗi rỗng (không phải NULL) khi driver chưa có
                // user, nên phải kiểm rỗng — `unwrap_or_else` không chạy với
                // `Some("")`, làm field ra `""` thay vì "Unassigned".
                "driver": non_empty_or(driver, "Unassigned"),
                "vehicle": non_empty_or(plate, "—"),
                "origin": origin,
                "destination": destination,
                "status": state,
                "progress": progress,
                "eta": opt_iso(returned.or(departure)),
            })
        })
        .collect();

    Ok(Json(json!({ "data": items })))
}

/// `Some("")` coi như không có, trả `fallback` — giống `x || "fallback"` của JS.
fn non_empty_or(value: Option<String>, fallback: &str) -> String {
    value
        .filter(|text| !text.trim().is_empty())
        .unwrap_or_else(|| fallback.to_string())
}

/// `GET /logistics/reports/trips` — đúng `getTripReport(range)` của Nest:
/// đếm chuyến theo `range` ngày gần nhất (mặc định 7).
async fn report_trips(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<ReportQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let range = query.normalised();
    let since = chrono::Utc::now() - chrono::Duration::days(range.days());

    let (total, completed, in_transit, cancelled): (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT count(*), \
                count(*) FILTER (WHERE status = 'COMPLETED'), \
                count(*) FILTER (WHERE status IN ('IN_PROGRESS','IN_TRANSIT')), \
                count(*) FILTER (WHERE status = 'CANCELLED') \
         FROM trips WHERE created_at >= $1",
    )
    .bind(since)
    .fetch_one(&mut **tx)
    .await?;

    Ok(Json(json!({
        "range": range.raw(),
        "total": total,
        "completed": completed,
        "inTransit": in_transit,
        "cancelled": cancelled,
    })))
}

/// Trạng thái tài xế được tính là "đang hoạt động" trong `reports/fleet`.
///
/// `ON_TRIP` là tài xế đang chạy chuyến — rõ ràng đang làm việc. Chỉ đếm
/// `AVAILABLE` khiến báo cáo hiển thị "2/10 tài xế hoạt động" trong khi 8 người
/// đang ngoài đường, và dispatcher tưởng thiếu người.
const ACTIVE_DRIVER_STATUSES: [&str; 2] = ["AVAILABLE", "ON_TRIP"];

/// `GET /logistics/reports/fleet` — đúng `getFleetReport(range)` của Nest.
async fn report_fleet(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<ReportQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let range = query.normalised();
    let since = chrono::Utc::now() - chrono::Duration::days(range.days());

    // `deleted_at IS NULL` cho cả tử số lẫn mẫu số: hồ sơ tài xế đã xoá mềm
    // không còn là người của tenant, tính vào `total` sẽ làm tỉ lệ hoạt động sai.
    let (total_drivers, active_drivers): (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE status = ANY($1)) \
         FROM drivers WHERE deleted_at IS NULL",
    )
    // Bind `Vec<String>` (không phải `Vec<&str>`) cho đồng bộ với các chỗ khác
    // trong workspace: tham số phải đúng kiểu `text[]`, nếu lệch PostgreSQL báo
    // "operator does not exist: text = text[]".
    .bind(
        ACTIVE_DRIVER_STATUSES
            .iter()
            .map(|status| (*status).to_string())
            .collect::<Vec<String>>(),
    )
    .fetch_one(&mut **tx)
    .await?;

    let (total_vehicles, active_vehicles): (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE status IN ('AVAILABLE','IN_USE')) \
         FROM vehicles WHERE deleted_at IS NULL",
    )
    .fetch_one(&mut **tx)
    .await?;

    let (distance, cargo): (f64, f64) = sqlx::query_as(
        "SELECT COALESCE(sum(actual_distance_km), 0)::float8, \
                COALESCE(sum(total_weight_kg), 0)::float8 \
         FROM trips WHERE created_at >= $1",
    )
    .bind(since)
    .fetch_one(&mut **tx)
    .await?;

    Ok(Json(json!({
        "range": range.raw(),
        "drivers": { "total": total_drivers, "active": active_drivers },
        "vehicles": { "total": total_vehicles, "active": active_vehicles },
        "totalDistanceKm": distance,
        "totalCargoWeightKg": cargo,
    })))
}

/// `?range=7d|30d|...` — Nest chỉ `parseInt(range)` nên lấy phần số đầu tiên.
#[derive(Debug, Deserialize)]
struct ReportQuery {
    #[serde(default)]
    range: String,
}

struct NormalisedRange {
    days: i64,
    raw: String,
}

impl NormalisedRange {
    fn days(&self) -> i64 {
        self.days
    }
    fn raw(&self) -> String {
        self.raw.clone()
    }
}

impl ReportQuery {
    /// Nest khai báo `@Query("range") range: string = "7d"`, nên thiếu tham số
    /// thì `range` vẫn là `"7d"`.
    fn normalised(&self) -> NormalisedRange {
        let raw = if self.range.trim().is_empty() {
            "7d".to_string()
        } else {
            self.range.trim().to_string()
        };
        let days = raw
            .chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>()
            .parse::<i64>()
            .unwrap_or(7);
        NormalisedRange { days, raw }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;

    #[test]
    fn vehicle_status_matches_the_documented_set() {
        assert!(valid_vehicle_status("AVAILABLE"));
        assert!(valid_vehicle_status("IN_USE"));
        assert!(valid_vehicle_status("MAINTENANCE"));
        // "ACTIVE" không phải trạng thái xe — đây chính là lỗi cũ của Nest.
        assert!(!valid_vehicle_status("ACTIVE"));
    }

    #[test]
    fn driver_status_matches_the_documented_set() {
        assert!(valid_driver_status("AVAILABLE"));
        assert!(valid_driver_status("ON_TRIP"));
        assert!(valid_driver_status("OFF_DUTY"));
        assert!(valid_driver_status("SUSPENDED"));
        assert!(!valid_driver_status("ACTIVE"));
    }

    #[test]
    fn active_driver_statuses_include_on_trip() {
        // Hồi quy: `reports/fleet` từng chỉ đếm AVAILABLE nên tài xế ON_TRIP bị
        // coi là không hoạt động, báo cáo ra "2/10 hoạt động" dù 8 người đang chạy.
        assert!(ACTIVE_DRIVER_STATUSES.contains(&"AVAILABLE"));
        assert!(ACTIVE_DRIVER_STATUSES.contains(&"ON_TRIP"));
        assert!(!ACTIVE_DRIVER_STATUSES.contains(&"OFF_DUTY"));
        assert!(!ACTIVE_DRIVER_STATUSES.contains(&"SUSPENDED"));
        assert!(!ACTIVE_DRIVER_STATUSES.contains(&"OFFLINE"));
    }

    #[test]
    fn license_number_is_derived_from_class_and_id() {
        let row: DriverRow = (
            "abcdef123456".to_string(),
            "Nguyễn Văn A".to_string(),
            Some("0900000000".to_string()),
            "C".to_string(),
            "AVAILABLE".to_string(),
            DbTime::from(DateTime::from_timestamp(0, 0).expect("epoch")),
            "a@demo.vn".to_string(),
        );
        let value = driver_view(&row, None, None);
        assert_eq!(value["licenseNumber"], "C-ABCDEF");
        assert_eq!(value["name"], "Nguyễn Văn A");
        assert!(value["vehicleAssigned"].is_null());
        // Shape giống Nest: không trả `fullName`/`licenseClass`/`licenseExpiry`.
        assert!(value.get("fullName").is_none());
        assert!(value.get("licenseClass").is_none());
        // `phone` fallback sang email khi thiếu số.
        assert_eq!(value["phone"], "0900000000");
    }
}
