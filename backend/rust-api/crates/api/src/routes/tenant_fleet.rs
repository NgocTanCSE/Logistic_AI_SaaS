//! Đội xe: xe, tài xế, geofence, GPS, và logistics control-tower (shipments,
//! dispatch, routing, báo cáo, SOS, chi phí, COD).
//!
//! Hành vi bám controller Nest; chỗ nào Nest gọi service/model không có trong
//! schema thì trả 400 kèm lý do rõ ràng thay vì 501 hoặc số liệu bịa.

use axum::{
    extract::{Path, Query, State},
    routing::{get, patch, post},
    Json, Router,
};
use chrono::{DateTime, Utc};
use domain::Permission;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{Postgres, Transaction};

use crate::{
    auth::AuthUser,
    error::ApiError,
    routes::support::{guard, iso, opt_iso, page, tx_of, PageQuery},
    state::AppState,
};

use infra::TenantTx;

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
    "GET /api/v1/geofences",
    "POST /api/v1/geofences",
    "PATCH /api/v1/geofences/{id}",
    "DELETE /api/v1/geofences/{id}",
    "GET /api/v1/gps/active-fleet",
    "POST /api/v1/gps/batch",
    "POST /api/v1/mobile/gps-batch",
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
        .route("/geofences", get(list_geofences).post(create_geofence))
        .route(
            "/geofences/{id}",
            patch(update_geofence).delete(remove_geofence),
        )
        .route("/gps/active-fleet", get(active_fleet))
        .route("/gps/batch", post(gps_batch))
        .route("/mobile/gps-batch", post(gps_batch))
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
    DateTime<Utc>,
    DateTime<Utc>,
);

const VEHICLE_SELECT: &str = "id, plate_number, \"type\", capacity_kg::float8, \
     capacity_cbm::float8, status, created_at, updated_at";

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
    let trips: Vec<(String, String, Option<DateTime<Utc>>)> = sqlx::query_as(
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
    Json(body): Json<CreateVehicleBody>,
) -> Result<Json<Value>, ApiError> {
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
        "SELECT id FROM vehicles WHERE plate_number = $1 AND deleted_at IS NULL",
    )
    .bind(plate)
    .fetch_optional(&mut **tx)
    .await?;
    if duplicate.is_some() {
        return Err(ApiError::Conflict(format!("Biển số {plate} đã tồn tại.")));
    }

    let row: VehicleRow = sqlx::query_as(&format!(
        "INSERT INTO vehicles (plate_number, \"type\", capacity_kg, capacity_cbm, status) \
         VALUES ($1, $2, $3, $4, 'AVAILABLE') RETURNING {VEHICLE_SELECT}"
    ))
    .bind(plate)
    .bind(body.vehicle_type.trim())
    .bind(body.capacity_kg.unwrap_or(0.0).max(0.0))
    .bind(body.capacity_cbm.unwrap_or(0.0).max(0.0))
    .fetch_one(&mut **tx)
    .await?;

    Ok(Json(vehicle_json(&row)))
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

fn valid_vehicle_status(status: &str) -> bool {
    matches!(status, "AVAILABLE" | "IN_USE" | "MAINTENANCE")
}

async fn update_vehicle(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
    Json(body): Json<UpdateVehicleBody>,
) -> Result<Json<Value>, ApiError> {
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
    .await?;

    match row {
        Some(row) => Ok(Json(vehicle_json(&row))),
        None => Err(ApiError::NotFound),
    }
}

async fn remove_vehicle(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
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

    let row: Option<VehicleRow> = sqlx::query_as(&format!(
        "UPDATE vehicles SET deleted_at = now(), updated_at = now() \
         WHERE id = $1 AND deleted_at IS NULL RETURNING {VEHICLE_SELECT}"
    ))
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    match row {
        Some(row) => Ok(Json(vehicle_json(&row))),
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

    let utilization = if total > 0 {
        (active_trips as f64 / total as f64 * 1000.0).round() / 1000.0
    } else {
        0.0
    };

    Ok(Json(json!({
        "data": {
            "totalVehicles": total,
            "activeVehicles": ready,
            "utilization": utilization,
            "activeTrips": active_trips,
        },
    })))
}

/// `(id, full_name, phone, license_class, status, license_expiry)`.
type DriverRow = (
    String,
    String,
    Option<String>,
    String,
    String,
    DateTime<Utc>,
);

fn driver_view(row: &DriverRow, vehicle: Option<String>) -> Value {
    json!({
        "id": row.0,
        "name": row.1,
        "fullName": row.1,
        "phone": row.2,
        "licenseNumber": format!("{}-{}", row.3, row.0.chars().take(6).collect::<String>().to_uppercase()),
        "licenseClass": row.3,
        "licenseExpiry": iso(row.5),
        "status": row.4,
        "vehicleAssigned": vehicle,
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
        "SELECT d.id, d.full_name, u.phone, d.license_class, d.status, d.license_expiry \
         FROM drivers d LEFT JOIN tenant_users u ON u.id = d.user_id \
         WHERE ($1 = '' OR d.status = $1) AND ($2 = '%%' OR d.full_name ILIKE $2) \
         ORDER BY d.full_name ASC",
    )
    .bind(query.status.trim())
    .bind(&pattern)
    .fetch_all(&mut **tx)
    .await?;

    let mut items = Vec::with_capacity(rows.len());
    for row in &rows {
        let vehicle: Option<String> = sqlx::query_scalar(
            "SELECT v.plate_number FROM trips t JOIN vehicles v ON v.id = t.vehicle_id \
             WHERE t.driver_id = $1 AND t.status IN ('DISPATCHED','IN_PROGRESS') \
             ORDER BY t.created_at DESC LIMIT 1",
        )
        .bind(&row.0)
        .fetch_optional(&mut **tx)
        .await?;
        items.push(driver_view(row, vehicle));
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
        "SELECT d.id, d.full_name, u.phone, d.license_class, d.status, d.license_expiry \
         FROM drivers d LEFT JOIN tenant_users u ON u.id = d.user_id WHERE d.id = $1 LIMIT 1",
    )
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;
    let row = row.ok_or(ApiError::NotFound)?;

    let mut value = driver_view(&row, None);
    let trips: Vec<(String, String, Option<DateTime<Utc>>)> = sqlx::query_as(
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
    Json(body): Json<CreateDriverBody>,
) -> Result<Json<Value>, ApiError> {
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

    let expiry = match body.license_expiry.as_deref().map(str::trim) {
        Some(raw) if !raw.is_empty() => chrono::DateTime::parse_from_rfc3339(raw)
            .map_err(|_| ApiError::BadRequest("licenseExpiry không hợp lệ.".to_string()))?
            .with_timezone(&Utc),
        _ => Utc::now() + chrono::Duration::days(365 * 5),
    };
    if expiry < Utc::now() {
        return Err(ApiError::BadRequest(
            "Bằng lái đã hết hạn, không tạo hồ sơ được.".to_string(),
        ));
    }

    let row: DriverRow = sqlx::query_as(
        "INSERT INTO drivers (user_id, license_class, license_expiry, status) \
         VALUES ($1, $2, $3, 'AVAILABLE') \
         RETURNING id, full_name, NULL::text, license_class, status, license_expiry",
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

    Ok(Json(driver_view(&row, None)))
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
    Path(id): Path<String>,
    Json(body): Json<UpdateDriverBody>,
) -> Result<Json<Value>, ApiError> {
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

    let row: Option<DriverRow> = sqlx::query_as(
        "UPDATE drivers SET license_class = COALESCE($2, license_class), \
           license_expiry = COALESCE($3, license_expiry), \
           status = COALESCE($4, status), updated_at = now() \
         WHERE id = $1 \
         RETURNING id, full_name, NULL::text, license_class, status, license_expiry",
    )
    .bind(&id)
    .bind(body.license_class.as_deref().map(str::trim))
    .bind(expiry)
    .bind(body.status.as_deref())
    .fetch_optional(&mut **tx)
    .await?;

    match row {
        Some(row) => Ok(Json(driver_view(&row, None))),
        None => Err(ApiError::NotFound),
    }
}

/// `(id, trip_code, plate_number, status, departure_time, return_time, actual_distance_km)`.
type TripLogRow = (
    String,
    String,
    Option<String>,
    String,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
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

    let exists: Option<String> = sqlx::query_scalar("SELECT id FROM drivers WHERE id = $1")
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
        "SELECT id, driver_id FROM trips \
         WHERE driver_id IS NOT NULL \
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
    let row: (String, f64, String, Option<String>, String, DateTime<Utc>) = sqlx::query_as(
        "INSERT INTO driver_expenses (driver_id, trip_id, amount, category, note, status) \
         VALUES ($1, $2, $3, $4, $5, 'PENDING') \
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
    Json(body): Json<ExpenseLogBody>,
) -> Result<Json<Value>, ApiError> {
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
        trip_id,
        amount,
        "FUEL",
        (!note.is_empty()).then_some(note),
    )
    .await?;

    Ok(Json(value))
}

async fn log_maintenance(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<ExpenseLogBody>,
) -> Result<Json<Value>, ApiError> {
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
        trip_id,
        amount,
        "MAINTENANCE",
        (!note.is_empty()).then_some(note),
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
    let filter = match status {
        "ACTIVE" => "AND t.status IN ('DISPATCHED','IN_PROGRESS','IN_TRANSIT','STARTED')",
        "" => "",
        _ => "AND t.status = $1",
    };

    let sql = format!(
        "SELECT t.id, t.trip_code, t.status, d.full_name, v.plate_number, \
                t.departure_time, t.return_time \
         FROM trips t \
         LEFT JOIN drivers d ON d.id = t.driver_id \
         LEFT JOIN vehicles v ON v.id = t.vehicle_id \
         WHERE TRUE {filter} \
         ORDER BY t.created_at DESC LIMIT $2"
    );

    let mut request = sqlx::query_as::<
        _,
        (
            String,
            String,
            String,
            Option<String>,
            Option<String>,
            Option<DateTime<Utc>>,
            Option<DateTime<Utc>>,
        ),
    >(&sql);
    if status != "ACTIVE" && !status.is_empty() {
        request = request.bind(status);
    }
    let rows = request
        .bind(query.limit.clamp(1, 100))
        .fetch_all(&mut **tx)
        .await?;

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
            json!({
                "id": id,
                "trackingNumber": code,
                "driver": driver.unwrap_or_else(|| "Unassigned".to_string()),
                "vehicle": plate.unwrap_or_else(|| "—".to_string()),
                "status": state,
                "progress": progress,
                "eta": opt_iso(returned.or(departure)),
            })
        })
        .collect();

    Ok(Json(json!({ "data": items })))
}

async fn report_trips(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let rows: Vec<(String, i64, f64)> = sqlx::query_as(
        "SELECT status, count(*)::int8, COALESCE(sum(actual_distance_km), 0)::float8 \
         FROM trips GROUP BY status ORDER BY status",
    )
    .fetch_all(&mut **tx)
    .await?;

    let by_status: Vec<Value> = rows
        .into_iter()
        .map(|(status, count, distance)| {
            json!({ "status": status, "count": count, "distanceKm": distance })
        })
        .collect();

    let (total, completed, distance): (i64, i64, f64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE status = 'COMPLETED'), \
                COALESCE(sum(actual_distance_km), 0)::float8 FROM trips",
    )
    .fetch_one(&mut **tx)
    .await?;

    Ok(Json(json!({
        "total": total,
        "completed": completed,
        "completionRate": if total > 0 { ((completed as f64 / total as f64) * 1000.0).round() / 10.0 } else { 0.0 },
        "distanceKm": distance,
        "byStatus": by_status,
    })))
}

async fn report_fleet(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let rows: Vec<(String, String, String, i64, f64)> = sqlx::query_as(
        "SELECT v.id, v.plate_number, v.status, count(t.id)::int8, \
                COALESCE(sum(t.actual_distance_km), 0)::float8 \
         FROM vehicles v LEFT JOIN trips t ON t.vehicle_id = v.id \
         WHERE v.deleted_at IS NULL GROUP BY v.id ORDER BY v.plate_number",
    )
    .fetch_all(&mut **tx)
    .await?;

    let items: Vec<Value> = rows
        .into_iter()
        .map(|(id, plate, status, trips, distance)| {
            json!({
                "id": id,
                "plateNumber": plate,
                "status": status,
                "trips": trips,
                "distanceKm": distance,
            })
        })
        .collect();

    Ok(Json(json!({ "data": items })))
}

// ---------------------------------------------------------------------------
// Geofence + GPS
// ---------------------------------------------------------------------------

/// `(id, name, lat, lng, radius_meters, status, created_at, updated_at)`.
type GeofenceRow = (
    String,
    String,
    f64,
    f64,
    f64,
    String,
    DateTime<Utc>,
    DateTime<Utc>,
);

fn geofence_json(row: &GeofenceRow) -> Value {
    json!({
        "id": row.0,
        "name": row.1,
        "lat": row.2,
        "lng": row.3,
        "radiusMeters": row.4,
        "status": row.5,
        "createdAt": iso(row.6),
        "updatedAt": iso(row.7),
    })
}

async fn list_geofences(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let rows: Vec<GeofenceRow> = sqlx::query_as(
        "SELECT id, name, lat::float8, lng::float8, radius_meters::float8, status, \
                created_at, updated_at FROM geofences WHERE deleted_at IS NULL ORDER BY name",
    )
    .fetch_all(&mut **tx)
    .await?;

    Ok(Json(Value::Array(rows.iter().map(geofence_json).collect())))
}

#[derive(Debug, Deserialize)]
struct GeofenceBody {
    name: String,
    lat: f64,
    lng: f64,
    #[serde(rename = "radiusMeters", default)]
    radius_meters: Option<f64>,
}

async fn create_geofence(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<GeofenceBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsDispatch)?;
    if body.name.trim().is_empty() {
        return Err(ApiError::BadRequest("Tên vùng là bắt buộc.".to_string()));
    }
    if !(-90.0..=90.0).contains(&body.lat) || !(-180.0..=180.0).contains(&body.lng) {
        return Err(ApiError::BadRequest(
            "Toạ độ nằm ngoài phạm vi hợp lệ.".to_string(),
        ));
    }
    let radius = body.radius_meters.unwrap_or(500.0);
    if !radius.is_finite() || radius <= 0.0 {
        return Err(ApiError::BadRequest("Bán kính phải lớn hơn 0.".to_string()));
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: GeofenceRow = sqlx::query_as(
        "INSERT INTO geofences (name, lat, lng, radius_meters, status) \
         VALUES ($1, $2, $3, $4, 'ACTIVE') \
         RETURNING id, name, lat::float8, lng::float8, radius_meters::float8, status, \
                   created_at, updated_at",
    )
    .bind(body.name.trim())
    .bind(body.lat)
    .bind(body.lng)
    .bind(radius)
    .fetch_one(&mut **tx)
    .await?;

    Ok(Json(geofence_json(&row)))
}

async fn update_geofence(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsDispatch)?;
    let name = body
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let radius = body.get("radiusMeters").and_then(Value::as_f64);
    let status = body
        .get("status")
        .and_then(Value::as_str)
        .filter(|value| matches!(*value, "ACTIVE" | "INACTIVE"));

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: Option<GeofenceRow> = sqlx::query_as(
        "UPDATE geofences SET name = COALESCE($2, name), \
           radius_meters = COALESCE($3, radius_meters), \
           status = COALESCE($4, status), updated_at = now() \
         WHERE id = $1 AND deleted_at IS NULL \
         RETURNING id, name, lat::float8, lng::float8, radius_meters::float8, status, \
                   created_at, updated_at",
    )
    .bind(&id)
    .bind(name)
    .bind(radius)
    .bind(status)
    .fetch_optional(&mut **tx)
    .await?;

    match row {
        Some(row) => Ok(Json(geofence_json(&row))),
        None => Err(ApiError::NotFound),
    }
}

async fn remove_geofence(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsDispatch)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: Option<GeofenceRow> = sqlx::query_as(
        "UPDATE geofences SET deleted_at = now(), updated_at = now() \
         WHERE id = $1 AND deleted_at IS NULL \
         RETURNING id, name, lat::float8, lng::float8, radius_meters::float8, status, \
                   created_at, updated_at",
    )
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    match row {
        Some(row) => Ok(Json(geofence_json(&row))),
        None => Err(ApiError::NotFound),
    }
}

/// `(trip_id, trip_code, driver, plate, lat, lng, last_seen_at)`.
type ActiveFleetRow = (
    String,
    String,
    Option<String>,
    Option<String>,
    Option<f64>,
    Option<f64>,
    Option<DateTime<Utc>>,
);

async fn active_fleet(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    // Điểm GPS cuối của mỗi chuyến đang chạy — dữ liệu thật, không nội suy.
    let rows: Vec<ActiveFleetRow> = sqlx::query_as(
        "SELECT t.id, t.trip_code, d.full_name, v.plate_number, \
                g.lat::float8, g.lng::float8, g.\"timestamp\" \
         FROM trips t \
         LEFT JOIN drivers d ON d.id = t.driver_id \
         LEFT JOIN vehicles v ON v.id = t.vehicle_id \
         LEFT JOIN LATERAL ( \
           SELECT lat, lng, \"timestamp\" FROM gps_tracking_logs \
           WHERE trip_id = t.id ORDER BY \"timestamp\" DESC LIMIT 1 \
         ) g ON TRUE \
         WHERE t.status IN ('DISPATCHED','IN_PROGRESS','IN_TRANSIT') \
         ORDER BY t.created_at DESC",
    )
    .fetch_all(&mut **tx)
    .await?;

    let items: Vec<Value> = rows
        .into_iter()
        .map(|(id, code, driver, plate, lat, lng, at)| {
            json!({
                "tripId": id,
                "tripCode": code,
                "driver": driver,
                "plateNumber": plate,
                "lat": lat,
                "lng": lng,
                "lastSeenAt": opt_iso(at),
            })
        })
        .collect();

    Ok(Json(json!({ "data": items })))
}

#[derive(Debug, Deserialize)]
struct GpsPoint {
    #[serde(rename = "tripId")]
    trip_id: String,
    #[serde(rename = "driverId", default)]
    driver_id: Option<String>,
    lat: f64,
    lng: f64,
    #[serde(default)]
    speed: Option<f64>,
    #[serde(default)]
    heading: Option<f64>,
    #[serde(default)]
    timestamp: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GpsBatchBody {
    #[serde(default)]
    points: Vec<GpsPoint>,
}

async fn gps_batch(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<GpsBatchBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::MobileGpsBatch)?;
    if body.points.is_empty() {
        return Err(ApiError::BadRequest("Danh sách điểm GPS rỗng.".to_string()));
    }
    if body.points.len() > 500 {
        return Err(ApiError::BadRequest(
            "Tối đa 500 điểm mỗi lần gửi.".to_string(),
        ));
    }

    let invalid = body.points.iter().find(|point| {
        !(-90.0..=90.0).contains(&point.lat) || !(-180.0..=180.0).contains(&point.lng)
    });
    if invalid.is_some() {
        return Err(ApiError::BadRequest(
            "Toạ độ GPS nằm ngoài phạm vi hợp lệ.".to_string(),
        ));
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let mut accepted = 0_i64;
    for point in &body.points {
        // Chuyến phải tồn tại trong tenant; bỏ điểm mồ côi thay vì ghi rác.
        let trip: Option<(Option<String>,)> =
            sqlx::query_as("SELECT driver_id FROM trips WHERE id = $1")
                .bind(&point.trip_id)
                .fetch_optional(&mut **tx)
                .await?;
        let Some((trip_driver,)) = trip else {
            continue;
        };

        let at = match point.timestamp.as_deref().map(str::trim) {
            Some(raw) if !raw.is_empty() => chrono::DateTime::parse_from_rfc3339(raw)
                .map(|value| value.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now()),
            _ => Utc::now(),
        };

        sqlx::query(
            "INSERT INTO gps_tracking_logs (trip_id, driver_id, lat, lng, speed, heading, \"timestamp\") \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(&point.trip_id)
        .bind(point.driver_id.as_deref().or(trip_driver.as_deref()))
        .bind(point.lat)
        .bind(point.lng)
        .bind(point.speed)
        .bind(point.heading)
        .bind(at)
        .execute(&mut **tx)
        .await?;

        if let Some(driver_id) = point.driver_id.as_deref().or(trip_driver.as_deref()) {
            sqlx::query(
                "UPDATE drivers SET last_known_location = \
                   ST_SetSRID(ST_MakePoint($2, $3), 4326)::geography, \
                   location_updated_at = $4, updated_at = now() WHERE id = $1",
            )
            .bind(driver_id)
            .bind(point.lng)
            .bind(point.lat)
            .bind(at)
            .execute(&mut **tx)
            .await?;
        }

        accepted += 1;
    }

    Ok(Json(json!({ "ok": true, "accepted": accepted })))
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn license_number_is_derived_from_class_and_id() {
        let row: DriverRow = (
            "abcdef123456".to_string(),
            "Nguyễn Văn A".to_string(),
            Some("0900000000".to_string()),
            "C".to_string(),
            "AVAILABLE".to_string(),
            DateTime::from_timestamp(0, 0).expect("epoch"),
        );
        let value = driver_view(&row, None);
        assert_eq!(value["licenseNumber"], "C-ABCDEF");
        assert_eq!(value["name"], "Nguyễn Văn A");
        assert!(value["vehicleAssigned"].is_null());
    }

    #[test]
    fn geofence_json_has_the_fields_portal_reads() {
        let row: GeofenceRow = (
            "g1".to_string(),
            "Vùng kho".to_string(),
            10.8,
            106.6,
            800.0,
            "ACTIVE".to_string(),
            DateTime::from_timestamp(0, 0).expect("epoch"),
            DateTime::from_timestamp(0, 0).expect("epoch"),
        );
        let value = geofence_json(&row);
        assert_eq!(value["radiusMeters"], 800.0);
        assert_eq!(value["status"], "ACTIVE");
    }
}
