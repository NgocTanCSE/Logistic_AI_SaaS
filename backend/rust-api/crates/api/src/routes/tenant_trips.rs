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

//! Chuyến, POD, mobile trips, driver-app.
//!
//! Hành vi map 1:1 module logistics/trips + fleet của bản Nest cũ và
//! `logistics.service.ts#dispatchTrip`:
//! - chỉ trip `PLANNED|DRAFT|NEW` mới dispatch được;
//! - tài xế phải `AVAILABLE`, bằng lái chưa hết hạn, không đang giữ trip khác;
//! - xe phải `AVAILABLE`, không đang giữ trip khác;
//! - complete/start/cancel giải phóng tài xế + xe.

use axum::{
    extract::{Path, Query, State},
    routing::{get, patch, post},
    Json, Router,
};
use domain::Permission;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{Postgres, Transaction};

use chrono::Utc;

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

use infra::{DbTime, TenantTx};

pub const PUBLIC_PATHS: &[&str] = &[];

pub const PROTECTED_PATHS: &[&str] = &[
    "GET /api/v1/trips",
    "POST /api/v1/trips",
    "GET /api/v1/trips/{id}",
    "PATCH /api/v1/trips/{id}",
    "POST /api/v1/trips/{id}/start",
    "POST /api/v1/trips/{id}/complete",
    "POST /api/v1/trips/{id}/cancel",
    "POST /api/v1/trips/{id}/stops",
    "POST /api/v1/trips/{id}/assign",
    "GET /api/v1/logistics/trips",
    "POST /api/v1/logistics/trips/{id}/dispatch",
    "POST /api/v1/logistics/trips/{id}/start",
    "POST /api/v1/logistics/trips/{id}/complete",
    "PATCH /api/v1/logistics/trips/{id}/status",
    "GET /api/v1/logistics/dispatch/unassigned-orders",
    "GET /api/v1/mobile/trips",
    "GET /api/v1/mobile/trips/{id}/stops",
    "GET /api/v1/driver-app/sos",
    "GET /api/v1/driver-app/profile",
    "GET /api/v1/driver-app/remittance",
    "POST /api/v1/driver-app/remittance",
    "POST /api/v1/driver-app/expenses",
    "POST /api/v1/driver-app/sos",
];

pub fn public_router() -> Router<AppState> {
    Router::new()
}

pub fn protected_router() -> Router<AppState> {
    Router::new()
        .route("/trips", get(list_trips).post(create_trip))
        .route("/trips/{id}", get(trip_detail).patch(update_trip))
        .route("/trips/{id}/start", post(start_trip))
        .route("/trips/{id}/complete", post(complete_trip))
        .route("/trips/{id}/cancel", post(cancel_trip))
        .route("/trips/{id}/stops", post(add_stop))
        .route("/trips/{id}/assign", post(assign_trip))
        .route("/logistics/trips", get(list_trips))
        .route("/logistics/trips/{id}/dispatch", post(dispatch_trip))
        .route("/logistics/trips/{id}/start", post(start_trip))
        .route("/logistics/trips/{id}/complete", post(complete_trip))
        .route("/logistics/trips/{id}/status", patch(trip_status))
        .route(
            "/logistics/dispatch/unassigned-orders",
            get(unassigned_orders),
        )
        .route("/mobile/trips", get(list_trips))
        .route("/mobile/trips/{id}/stops", get(trip_stops))
        .route("/driver-app/profile", get(driver_profile))
        // GET trả lịch sử nộp, POST tạo phiếu rồi trả cùng danh sách: app tài xế
        // đọc lịch sử bằng GET, nhưng trước đây chỉ khai POST nên màn Thu nhập
        // nhận 405 vĩnh viễn và không bao giờ hiện được lần nộp nào.
        .route(
            "/driver-app/remittance",
            get(driver_remittance_list).post(driver_remittance),
        )
        .route("/driver-app/expenses", post(create_driver_expense))
        // Tài xế xem **cảnh báo của chính mình**. `GET /logistics/sos` là màn
        // điều phối (đòi `sos:manage`) nên tài xế nhận 403 trên trang An toàn
        // của chính app mình; route này lọc theo `driver_id` của phiên.
        .route(
            "/driver-app/sos",
            get(driver_sos_list).post(create_driver_sos),
        )
}

async fn ctx(
    tx: &TenantTx,
) -> Result<tokio::sync::MutexGuard<'_, Option<Transaction<'static, Postgres>>>, ApiError> {
    guard(tx).await
}

const TRIP_DRAFT_STATUSES: &[&str] = &["PLANNED", "DRAFT", "NEW", "SCHEDULED"];

fn trip_status_allowed(current: &str, next: &str) -> bool {
    let targets: &[&str] = if TRIP_DRAFT_STATUSES.contains(&current) {
        &["DISPATCHED", "CANCELLED"]
    } else {
        match current {
            "ASSIGNED" => &["DISPATCHED", "IN_PROGRESS", "CANCELLED"],
            "DISPATCHED" => &["IN_PROGRESS", "CANCELLED"],
            "IN_PROGRESS" | "STARTED" | "IN_TRANSIT" => &["COMPLETED", "CANCELLED"],
            _ => &[],
        }
    };
    targets.contains(&next)
}

fn is_active_trip_status(status: &str) -> bool {
    matches!(
        status,
        "ASSIGNED" | "DISPATCHED" | "IN_TRANSIT" | "IN_PROGRESS"
    )
}

type DriverSessionRow = (String, String, Option<String>, String, String);

type TripRow = (String, Value);

fn trip_json(row: &TripRow) -> Value {
    crate::routes::support::camelize(row.1.clone())
}

async fn load_trip(tx: &mut Transaction<'static, Postgres>, id: &str) -> Result<TripRow, ApiError> {
    sqlx::query_as("SELECT id, to_jsonb(t) FROM trips t WHERE t.id = $1 LIMIT 1")
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(ApiError::NotFound)
}

async fn load_driver_json(
    tx: &mut Transaction<'static, Postgres>,
    driver_id: Option<&str>,
) -> Result<Value, ApiError> {
    let Some(driver_id) = driver_id else {
        return Ok(Value::Null);
    };

    let row: Option<(Value, Option<Value>)> = sqlx::query_as(
        "SELECT to_jsonb(d) AS driver, \
                (to_jsonb(u) - 'password_hash' - 'reset_token' - 'reset_token_expiry') \
                  AS user_json \
         FROM drivers d LEFT JOIN tenant_users u ON u.id = d.user_id \
         WHERE d.id = $1 LIMIT 1",
    )
    .bind(driver_id)
    .fetch_optional(&mut **tx)
    .await?;

    Ok(row.map_or(Value::Null, |(driver, user)| {
        let mut value = crate::routes::support::camelize(driver);
        if let Some(object) = value.as_object_mut() {
            object.insert(
                "user".to_string(),
                user.map_or(Value::Null, crate::routes::support::camelize),
            );
        }
        value
    }))
}

async fn load_vehicle_json(
    tx: &mut Transaction<'static, Postgres>,
    vehicle_id: Option<&str>,
) -> Result<Value, ApiError> {
    let Some(vehicle_id) = vehicle_id else {
        return Ok(Value::Null);
    };

    let row: Option<(Value,)> =
        sqlx::query_as("SELECT to_jsonb(v) FROM vehicles v WHERE v.id = $1 LIMIT 1")
            .bind(vehicle_id)
            .fetch_optional(&mut **tx)
            .await?;

    Ok(row.map_or(Value::Null, |(vehicle,)| {
        crate::routes::support::camelize(vehicle)
    }))
}

async fn load_stops(
    tx: &mut Transaction<'static, Postgres>,
    trip_id: &str,
) -> Result<Value, ApiError> {
    let rows: Vec<(Value, Option<Value>)> = sqlx::query_as(
        "SELECT to_jsonb(s) AS stop, \
                CASE WHEN o.id IS NULL THEN NULL ELSE jsonb_build_object( \
                  'trackingCode', o.tracking_code, 'recipientName', o.recipient_name, \
                  'lat', o.lat, 'lng', o.lng, 'codAmount', o.cod_amount) END AS order_json \
         FROM trip_stops s LEFT JOIN orders o ON o.id = s.order_id \
         WHERE s.trip_id = $1 ORDER BY s.sequence ASC",
    )
    .bind(trip_id)
    .fetch_all(&mut **tx)
    .await?;

    Ok(Value::Array(
        rows.into_iter()
            .map(|(stop, order)| {
                let mut value = crate::routes::support::camelize(stop);
                if let Some(object) = value.as_object_mut() {
                    object.insert(
                        "order".to_string(),
                        order.map_or(Value::Null, crate::routes::support::camelize),
                    );
                }
                value
            })
            .collect(),
    ))
}

async fn full_trip(
    tx: &mut Transaction<'static, Postgres>,
    row: &TripRow,
) -> Result<Value, ApiError> {
    let mut value = trip_json(row);
    let driver_id = row.1.get("driver_id").and_then(Value::as_str);
    let vehicle_id = row.1.get("vehicle_id").and_then(Value::as_str);
    let driver = load_driver_json(tx, driver_id).await?;
    let vehicle = load_vehicle_json(tx, vehicle_id).await?;
    let stops = load_stops(tx, &row.0).await?;

    if let Some(object) = value.as_object_mut() {
        object.insert("driver".to_string(), driver);
        object.insert("vehicle".to_string(), vehicle);
        object.insert("stops".to_string(), stops);
    }

    Ok(value)
}

#[derive(Debug, Deserialize)]
struct TripListQuery {
    #[serde(default)]
    status: String,
    #[serde(default)]
    search: String,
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

impl TripListQuery {
    fn page_query(&self) -> PageQuery {
        PageQuery {
            page: self.page,
            limit: self.limit,
        }
    }
}

async fn list_trips(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<TripListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let page_query = query.page_query();
    let pattern = format!("%{}%", query.search.trim());
    let status = query.status.trim();

    let rows: Vec<TripRow> = sqlx::query_as(
        "SELECT id, to_jsonb(t) FROM trips t \
         WHERE ($1 = '' OR t.status = $1) \
           AND ($2 = '%%' OR t.trip_code ILIKE $2) \
         ORDER BY t.created_at DESC, t.id DESC LIMIT $3 OFFSET $4",
    )
    .bind(status)
    .bind(&pattern)
    .bind(page_query.limit())
    .bind(page_query.offset())
    .fetch_all(&mut **tx)
    .await?;

    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM trips t \
         WHERE ($1 = '' OR t.status = $1) AND ($2 = '%%' OR t.trip_code ILIKE $2)",
    )
    .bind(status)
    .bind(&pattern)
    .fetch_one(&mut **tx)
    .await?;

    let mut items = Vec::with_capacity(rows.len());
    for row in &rows {
        items.push(full_trip(tx, row).await?);
    }

    Ok(page(items, total, &page_query))
}

async fn trip_detail(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let row = load_trip(tx, &id).await?;

    Ok(Json(full_trip(tx, &row).await?))
}

#[derive(Debug, Deserialize)]
struct CreateTripBody {
    #[serde(rename = "totalWeightKg", default)]
    total_weight_kg: Option<f64>,
    #[serde(rename = "totalVolumeCbm", default)]
    total_volume_cbm: Option<f64>,
    #[serde(rename = "vehicleId", default)]
    vehicle_id: Option<String>,
    #[serde(rename = "driverId", default)]
    driver_id: Option<String>,
}

async fn create_trip(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<CreateTripBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsDispatch)?;
    user.require_app("tms")?;

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let code = format!("TRP-{}", DbTime::now().timestamp_millis() % 100_000_000_i64);

    let row: TripRow = sqlx::query_as(
        "INSERT INTO trips AS t (trip_code, vehicle_id, driver_id, status, total_weight_kg, total_volume_cbm, id, updated_at) \
         VALUES ($1, $2, $3, 'PLANNED', $4, $5, gen_random_uuid(), now()) RETURNING t.id, to_jsonb(t)",
    )
    .bind(&code)
    .bind(body.vehicle_id.as_deref())
    .bind(body.driver_id.as_deref())
    .bind(body.total_weight_kg.unwrap_or(0.0).max(0.0))
    .bind(body.total_volume_cbm.unwrap_or(0.0).max(0.0))
    .fetch_one(&mut **tx)
    .await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "TRIP_CREATED", "Trip")
            .with_resource(&row.0)
            .with_new(json!({
                "tripCode": &code,
                "status": "PLANNED",
                "vehicleId": &body.vehicle_id,
                "driverId": &body.driver_id,
                "totalWeightKg": body.total_weight_kg,
                "totalVolumeCbm": body.total_volume_cbm,
            })),
    )
    .await?;

    Ok(Json(full_trip(tx, &row).await?))
}

#[derive(Debug, Deserialize)]
struct UpdateTripBody {
    #[serde(rename = "vehicleId", default)]
    vehicle_id: Option<String>,
    #[serde(rename = "driverId", default)]
    driver_id: Option<String>,
    #[serde(rename = "totalWeightKg", default)]
    total_weight_kg: Option<f64>,
    #[serde(rename = "totalVolumeCbm", default)]
    total_volume_cbm: Option<f64>,
    #[serde(rename = "aiOptimized", default)]
    ai_optimized: Option<bool>,
}

async fn update_trip(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<UpdateTripBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsDispatch)?;
    user.require_app("tms")?;

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: Option<TripRow> = sqlx::query_as(
        "UPDATE trips t SET vehicle_id = COALESCE($2, t.vehicle_id), \
           driver_id = COALESCE($3, t.driver_id), \
           total_weight_kg = COALESCE($4, t.total_weight_kg), \
           total_volume_cbm = COALESCE($5, t.total_volume_cbm), \
           ai_optimized = COALESCE($6, t.ai_optimized), updated_at = now() \
         WHERE t.id = $1 RETURNING t.id, to_jsonb(t)",
    )
    .bind(&id)
    .bind(body.vehicle_id.as_deref())
    .bind(body.driver_id.as_deref())
    .bind(body.total_weight_kg)
    .bind(body.total_volume_cbm)
    .bind(body.ai_optimized)
    .fetch_optional(&mut **tx)
    .await?;

    let row = row.ok_or(ApiError::NotFound)?;
    audit::record(
        tx,
        Entry::new(&user, &ip, "TRIP_UPDATED", "Trip")
            .with_resource(&id)
            .with_new(json!({
                "vehicleId": &body.vehicle_id,
                "driverId": &body.driver_id,
                "totalWeightKg": body.total_weight_kg,
                "totalVolumeCbm": body.total_volume_cbm,
                "aiOptimized": body.ai_optimized,
            })),
    )
    .await?;
    Ok(Json(full_trip(tx, &row).await?))
}

async fn dispatch_trip(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsDispatch)?;
    user.require_app("tms")?;

    let driver_id = body
        .get("driverId")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .map(str::to_string);
    let vehicle_id = body
        .get("vehicleId")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .map(str::to_string);

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let trip = load_trip(tx, &id).await?;
    let trip_status = trip
        .1
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if !TRIP_DRAFT_STATUSES.contains(&trip_status.as_str()) {
        return Err(ApiError::BadRequest(format!(
            "Chuyến đang ở trạng thái {trip_status} không dispatch lại được."
        )));
    }

    if let Some(driver_id) = &driver_id {
        let driver: Option<(String, DbTime)> =
            sqlx::query_as("SELECT status, license_expiry FROM drivers WHERE id = $1 LIMIT 1")
                .bind(driver_id)
                .fetch_optional(&mut **tx)
                .await?;
        let (status, expiry) = driver.ok_or(ApiError::NotFound)?;

        if status != "AVAILABLE" {
            return Err(ApiError::BadRequest(format!(
                "Tài xế không sẵn sàng (trạng thái {status})."
            )));
        }
        if expiry < DbTime::now() {
            return Err(ApiError::BadRequest(format!(
                "Bằng lái đã hết hạn từ {}.",
                expiry.to_rfc3339()
            )));
        }

        let active: Option<(String,)> = sqlx::query_as(
            "SELECT trip_code FROM trips \
             WHERE driver_id = $1 AND id <> $2 AND status IN ('ASSIGNED','DISPATCHED','IN_TRANSIT','IN_PROGRESS') \
             LIMIT 1",
        )
        .bind(driver_id)
        .bind(&id)
        .fetch_optional(&mut **tx)
        .await?;
        if let Some((code,)) = active {
            return Err(ApiError::BadRequest(format!(
                "Tài xế đang chạy chuyến {code}."
            )));
        }
    }

    if let Some(vehicle_id) = &vehicle_id {
        let vehicle: Option<(String,)> = sqlx::query_as(
            "SELECT status FROM vehicles WHERE id = $1 AND deleted_at IS NULL LIMIT 1",
        )
        .bind(vehicle_id)
        .fetch_optional(&mut **tx)
        .await?;
        let (status,) = vehicle.ok_or(ApiError::NotFound)?;
        if status != "AVAILABLE" {
            return Err(ApiError::BadRequest(format!(
                "Xe không sẵn sàng (trạng thái {status})."
            )));
        }

        let active: Option<(String,)> = sqlx::query_as(
            "SELECT trip_code FROM trips \
             WHERE vehicle_id = $1 AND id <> $2 AND status IN ('ASSIGNED','DISPATCHED','IN_TRANSIT','IN_PROGRESS') \
             LIMIT 1",
        )
        .bind(vehicle_id)
        .bind(&id)
        .fetch_optional(&mut **tx)
        .await?;
        if let Some((code,)) = active {
            return Err(ApiError::BadRequest(format!(
                "Xe đang được dùng ở chuyến {code}."
            )));
        }
    }

    let row: TripRow = sqlx::query_as(
        "UPDATE trips t SET driver_id = COALESCE($2, t.driver_id), \
           vehicle_id = COALESCE($3, t.vehicle_id), status = 'DISPATCHED', updated_at = now() \
         WHERE t.id = $1 RETURNING t.id, to_jsonb(t)",
    )
    .bind(&id)
    .bind(driver_id.as_deref())
    .bind(vehicle_id.as_deref())
    .fetch_one(&mut **tx)
    .await?;

    if let Some(driver_id) = &driver_id {
        sqlx::query("UPDATE drivers SET status = 'ON_TRIP', updated_at = now() WHERE id = $1")
            .bind(driver_id)
            .execute(&mut **tx)
            .await?;
    }
    if let Some(vehicle_id) = &vehicle_id {
        sqlx::query("UPDATE vehicles SET status = 'IN_USE', updated_at = now() WHERE id = $1")
            .bind(vehicle_id)
            .execute(&mut **tx)
            .await?;
    }

    audit::record(
        tx,
        Entry::new(&user, &ip, "TRIP_DISPATCHED", "Trip")
            .with_resource(&id)
            .with_old(json!({ "status": trip_status }))
            .with_new(json!({
                "status": "DISPATCHED",
                "driverId": &driver_id,
                "vehicleId": &vehicle_id,
            })),
    )
    .await?;

    Ok(Json(full_trip(tx, &row).await?))
}

async fn assign_trip(
    state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let value = dispatch_trip(state, user, tx, ip, Path(id), Json(body)).await?;
    Ok(value)
}

async fn trip_owner(
    tx: &mut Transaction<'static, Postgres>,
    id: &str,
) -> Result<(String, Option<String>, Option<String>), ApiError> {
    sqlx::query_as("SELECT status, driver_id, vehicle_id FROM trips WHERE id = $1 LIMIT 1")
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(ApiError::NotFound)
}

async fn release_resources(
    tx: &mut Transaction<'static, Postgres>,
    driver_id: Option<&str>,
    vehicle_id: Option<&str>,
) -> Result<(), ApiError> {
    if let Some(driver_id) = driver_id {
        sqlx::query("UPDATE drivers SET status = 'AVAILABLE', updated_at = now() WHERE id = $1")
            .bind(driver_id)
            .execute(&mut **tx)
            .await?;
    }
    if let Some(vehicle_id) = vehicle_id {
        sqlx::query("UPDATE vehicles SET status = 'AVAILABLE', updated_at = now() WHERE id = $1")
            .bind(vehicle_id)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

async fn start_trip(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsDispatch)?;
    user.require_app("tms")?;

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let (status, _, _) = trip_owner(tx, &id).await?;

    if !trip_status_allowed(&status, "IN_PROGRESS") {
        return Err(ApiError::BadRequest(format!(
            "Không bắt đầu được chuyến ở trạng thái {status}."
        )));
    }

    let row: TripRow = sqlx::query_as(
        "UPDATE trips t SET status = 'IN_PROGRESS', departure_time = now(), updated_at = now() \
         WHERE t.id = $1 RETURNING t.id, to_jsonb(t)",
    )
    .bind(&id)
    .fetch_one(&mut **tx)
    .await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "TRIP_STARTED", "Trip")
            .with_resource(&id)
            .with_old(json!({ "status": status }))
            .with_new(json!({ "status": "IN_PROGRESS" })),
    )
    .await?;

    Ok(Json(full_trip(tx, &row).await?))
}

async fn complete_trip(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsDispatch)?;
    user.require_app("tms")?;

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let (status, driver_id, vehicle_id) = trip_owner(tx, &id).await?;

    if !trip_status_allowed(&status, "COMPLETED") {
        return Err(ApiError::BadRequest(format!(
            "Không hoàn thành được chuyến ở trạng thái {status}."
        )));
    }

    let row: TripRow = sqlx::query_as(
        "UPDATE trips t SET status = 'COMPLETED', return_time = now(), updated_at = now() \
         WHERE t.id = $1 RETURNING t.id, to_jsonb(t)",
    )
    .bind(&id)
    .fetch_one(&mut **tx)
    .await?;

    release_resources(tx, driver_id.as_deref(), vehicle_id.as_deref()).await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "TRIP_COMPLETED", "Trip")
            .with_resource(&id)
            .with_old(json!({ "status": status }))
            .with_new(json!({
                "status": "COMPLETED",
                "driverId": &driver_id,
                "vehicleId": &vehicle_id,
            })),
    )
    .await?;

    Ok(Json(full_trip(tx, &row).await?))
}

async fn cancel_trip(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsDispatch)?;
    user.require_app("tms")?;

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let (status, driver_id, vehicle_id) = trip_owner(tx, &id).await?;

    if !trip_status_allowed(&status, "CANCELLED") {
        return Err(ApiError::BadRequest(format!(
            "Không huỷ được chuyến ở trạng thái {status}."
        )));
    }

    let row: TripRow = sqlx::query_as(
        "UPDATE trips t SET status = 'CANCELLED', updated_at = now() \
         WHERE t.id = $1 RETURNING t.id, to_jsonb(t)",
    )
    .bind(&id)
    .fetch_one(&mut **tx)
    .await?;

    if is_active_trip_status(&status) {
        release_resources(tx, driver_id.as_deref(), vehicle_id.as_deref()).await?;
    }

    audit::record(
        tx,
        Entry::new(&user, &ip, "TRIP_CANCELLED", "Trip")
            .with_resource(&id)
            .with_old(json!({ "status": status }))
            .with_new(json!({ "status": "CANCELLED" })),
    )
    .await?;

    Ok(Json(full_trip(tx, &row).await?))
}

async fn trip_status(
    state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let next = body
        .get("status")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ApiError::BadRequest("Thiếu status.".to_string()))?;

    match next {
        "IN_PROGRESS" => start_trip(state.clone(), user, tx, ip, Path(id)).await,
        "COMPLETED" => complete_trip(state, user, tx, ip, Path(id)).await,
        "CANCELLED" => cancel_trip(state, user, tx, ip, Path(id)).await,
        "DISPATCHED" => dispatch_trip(state, user, tx, ip, Path(id), Json(json!({}))).await,
        other => Err(ApiError::BadRequest(format!(
            "Trạng thái {other} không đổi được qua route này."
        ))),
    }
}

#[derive(Debug, Deserialize)]
struct StopBody {
    #[serde(rename = "stopType", default)]
    stop_type: Option<String>,
    #[serde(default)]
    sequence: Option<i32>,
    #[serde(default)]
    address: Option<String>,
    #[serde(rename = "plannedEta", default)]
    planned_eta: Option<String>,
    #[serde(rename = "orderId", default)]
    order_id: Option<String>,
}

async fn add_stop(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<StopBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsDispatch)?;
    user.require_app("tms")?;

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    load_trip(tx, &id).await?;

    if let Some(order_id) = body.order_id.as_deref() {
        let exists: Option<String> =
            sqlx::query_scalar("SELECT id FROM orders WHERE id = $1 AND deleted_at IS NULL")
                .bind(order_id)
                .fetch_optional(&mut **tx)
                .await?;
        if exists.is_none() {
            return Err(ApiError::BadRequest(format!(
                "Đơn {order_id} không tồn tại trong tenant này."
            )));
        }
    }

    let planned_eta = match body.planned_eta.as_deref().map(str::trim) {
        Some(raw) if !raw.is_empty() => Some(
            chrono::DateTime::parse_from_rfc3339(raw)
                .map_err(|_| {
                    ApiError::BadRequest("plannedEta không phải ngày hợp lệ.".to_string())
                })?
                .with_timezone(&Utc),
        ),
        _ => None,
    };

    let next_sequence: i32 = sqlx::query_scalar(
        "SELECT COALESCE(max(sequence), 0) + 1 FROM trip_stops WHERE trip_id = $1",
    )
    .bind(&id)
    .fetch_one(&mut **tx)
    .await?;

    let row: (String, String, i32, Option<String>, String, Option<DbTime>) = sqlx::query_as(
        "INSERT INTO trip_stops (trip_id, order_id, stop_type, sequence, address, planned_eta, id, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, gen_random_uuid(), now()) \
         RETURNING id, stop_type, sequence, address, status, planned_eta",
    )
    .bind(&id)
    .bind(body.order_id.as_deref())
    .bind(
        body.stop_type
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("DELIVERY"),
    )
    .bind(body.sequence.unwrap_or(next_sequence).max(1))
    .bind(body.address.as_deref().map(str::trim).unwrap_or_default())
    .bind(planned_eta)
    .fetch_one(&mut **tx)
    .await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "TRIP_STOP_ADDED", "TripStop")
            .with_resource(&row.0)
            .with_new(json!({
                "tripId": &id,
                "orderId": body.order_id,
                "stopType": &row.1,
                "sequence": row.2,
                "address": &row.3,
            })),
    )
    .await?;

    Ok(Json(json!({
        "id": row.0,
        "stopType": row.1,
        "sequence": row.2,
        "address": row.3,
        "status": row.4,
        "plannedEta": opt_iso(row.5),
    })))
}

async fn trip_stops(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    load_trip(tx, &id).await?;

    Ok(Json(load_stops(tx, &id).await?))
}

async fn unassigned_orders(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let rows: Vec<(Value,)> = sqlx::query_as(
        "SELECT to_jsonb(o) FROM orders o \
         WHERE o.status IN ('NEW','UNASSIGNED') AND o.driver_id IS NULL \
         ORDER BY o.created_at DESC, o.id DESC LIMIT 50",
    )
    .fetch_all(&mut **tx)
    .await?;

    Ok(Json(Value::Array(
        rows.into_iter()
            .map(|(order,)| crate::routes::support::camelize(order))
            .collect(),
    )))
}

async fn current_driver(
    tx: &mut Transaction<'static, Postgres>,
    sub: &str,
) -> Result<DriverSessionRow, ApiError> {
    sqlx::query_as(
        "SELECT d.id, COALESCE(u.full_name, ''), u.phone, d.license_class, d.status \
         FROM drivers d LEFT JOIN tenant_users u ON u.id = d.user_id \
         WHERE d.user_id = $1 LIMIT 1",
    )
    .bind(sub)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or_else(|| ApiError::Forbidden)
}

async fn driver_profile(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::MobileSyncPull)?;

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let (id, name, phone, license, status) = current_driver(tx, &user.0.sub).await?;

    Ok(Json(json!({
        "id": id,
        "fullName": name,
        "email": user.0.email,
        "phone": phone,
        "licenseClass": license,
        "status": status,
    })))
}

/// Lịch sử nộp COD của tài xế đang đăng nhập.
///
/// Tách khỏi `driver_remittance` (POST) thay vì dùng chung handler với
/// `Option<Json<Value>>`: FE luôn gắn `content-type: application/json`, nên một
/// GET không body bị axum cố parse thành JSON và trả 400 "EOF while parsing".
/// GET riêng không có extractor body thì không phụ thuộc header của client.
async fn driver_remittance_list(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::CodSubmit)?;
    user.require_app("driver")?;

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let (driver_id, _, _, _, _) = current_driver(tx, &user.0.sub).await?;
    remittance_payload(tx, &driver_id).await
}

async fn driver_remittance(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    body: Option<Json<Value>>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::CodSubmit)?;
    user.require_app("driver")?;

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let (driver_id, _, _, _, _) = current_driver(tx, &user.0.sub).await?;

    if let Some(Json(value)) = body {
        let number = |key: &str| {
            value.get(key).and_then(|raw| match raw {
                Value::Number(number) => number.as_f64(),
                Value::String(text) => text.trim().parse::<f64>().ok(),
                _ => None,
            })
        };
        if let Some(collected) = number("totalCod") {
            if !collected.is_finite() || collected <= 0.0 {
                return Err(ApiError::BadRequest(
                    "totalCod phải là số dương.".to_string(),
                ));
            }
            let expenses = number("expenses").unwrap_or(0.0);
            if !expenses.is_finite() || expenses < 0.0 || expenses > collected {
                return Err(ApiError::BadRequest(
                    "Chi phí không được âm và không vượt quá COD.".to_string(),
                ));
            }

            let remittance_id: String = sqlx::query_scalar(
                "INSERT INTO cod_remittances (id, driver_id, total_cod_collected, \
                   total_expenses_deducted, amount_remitted, status, updated_at) \
                 VALUES (gen_random_uuid(), $1, $2, $3, $4, 'PENDING', now()) RETURNING id",
            )
            .bind(&driver_id)
            .bind(collected)
            .bind(expenses)
            .bind(collected - expenses)
            .fetch_one(&mut **tx)
            .await?;

            audit::record(
                tx,
                Entry::new(&user, &ip, "COD_CREATED", "CodRemittance")
                    .with_resource(&remittance_id)
                    .with_new(json!({
                        "driverId": &driver_id,
                        "totalCodCollected": collected,
                        "totalExpensesDeducted": expenses,
                        "amountRemitted": collected - expenses,
                        "status": "PENDING",
                        "source": "driver-app",
                    })),
            )
            .await?;
        }
    }

    remittance_payload(tx, &driver_id).await
}

/// Danh sách phiếu nộp + tổng còn chờ, dùng chung cho GET và POST.
async fn remittance_payload(
    tx: &mut Transaction<'static, Postgres>,
    driver_id: &str,
) -> Result<Json<Value>, ApiError> {
    let rows: Vec<(String, f64, f64, f64, String, DbTime)> = sqlx::query_as(
        "SELECT id, total_cod_collected::float8, total_expenses_deducted::float8, \
                amount_remitted::float8, status, created_at \
         FROM cod_remittances WHERE driver_id = $1 ORDER BY created_at DESC LIMIT 20",
    )
    .bind(driver_id)
    .fetch_all(&mut **tx)
    .await?;

    let items: Vec<Value> = rows
        .into_iter()
        .map(|(id, collected, deducted, remitted, status, created_at)| {
            json!({
                "id": id,
                "totalCodCollected": collected,
                "totalExpensesDeducted": deducted,
                "amountRemitted": remitted,
                "status": status,
                "createdAt": iso(created_at),
            })
        })
        .collect();

    let pending: f64 = items
        .iter()
        .filter(|row| row["status"] != "SETTLED")
        .filter_map(|row| row["amountRemitted"].as_f64())
        .sum();

    Ok(Json(json!({ "data": items, "pendingAmount": pending })))
}

#[derive(Debug, Deserialize)]
struct ExpenseBody {
    amount: f64,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    note: Option<String>,
    #[serde(rename = "tripId", default)]
    trip_id: Option<String>,
}

async fn create_driver_expense(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<ExpenseBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::MobileSyncPush)?;
    user.require_app("driver")?;
    if !body.amount.is_finite() || body.amount <= 0.0 {
        return Err(ApiError::BadRequest("amount phải lớn hơn 0.".to_string()));
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let (driver_id, _, _, _, _) = current_driver(tx, &user.0.sub).await?;

    let category = match body
        .category
        .as_deref()
        .map(str::trim)
        .map(str::to_uppercase)
    {
        Some(value)
            if matches!(
                value.as_str(),
                "FUEL" | "TOLL" | "PARKING" | "MAINTENANCE" | "ALLOWANCE" | "OTHER"
            ) =>
        {
            value
        }
        _ => "OTHER".to_string(),
    };

    let row: (String, f64, String, Option<String>, String, DbTime) = sqlx::query_as(
        "INSERT INTO driver_expenses (driver_id, trip_id, amount, category, note, status, id, updated_at) \
         VALUES ($1, $2, $3, $4, $5, 'PENDING', gen_random_uuid(), now()) \
         RETURNING id, amount::float8, category, note, status, created_at",
    )
    .bind(&driver_id)
    .bind(body.trip_id.as_deref())
    .bind(body.amount)
    .bind(&category)
    .bind(body.note.as_deref())
    .fetch_one(&mut **tx)
    .await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "EXPENSE_RECORDED", "TripExpense")
            .with_resource(&row.0)
            .with_new(json!({
                "driverId": &driver_id,
                "tripId": &body.trip_id,
                "amount": row.1,
                "category": &row.2,
                "status": &row.4,
                "source": "driver-app",
            })),
    )
    .await?;

    Ok(Json(json!({
        "id": row.0,
        "amount": row.1,
        "category": row.2,
        "note": row.3,
        "status": row.4,
        "createdAt": iso(row.5),
    })))
}

#[derive(Debug, Deserialize)]
struct SosBody {
    #[serde(default)]
    message: Option<String>,
    #[serde(rename = "tripId", default)]
    trip_id: Option<String>,
}

/// Cảnh báo SOS do tài xế đang đăng nhập đã gửi.
async fn driver_sos_list(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::MobileSos)?;
    user.require_app("driver")?;

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let (driver_id, _, _, _, _) = current_driver(tx, &user.0.sub).await?;

    let rows: Vec<(String, Option<String>, String, String, DbTime)> = sqlx::query_as(
        "SELECT s.id, s.message, s.status, COALESCE(t.trip_code, ''), s.created_at \
         FROM sos_alerts s LEFT JOIN trips t ON t.id = s.trip_id \
         WHERE s.driver_id = $1 ORDER BY s.created_at DESC LIMIT 50",
    )
    .bind(&driver_id)
    .fetch_all(&mut **tx)
    .await?;

    let items: Vec<Value> = rows
        .into_iter()
        .map(|(id, message, status, trip_code, created_at)| {
            json!({
                "id": id,
                "message": message.unwrap_or_default(),
                "status": status,
                "tripCode": trip_code,
                "createdAt": iso(created_at),
            })
        })
        .collect();

    Ok(Json(json!({ "data": items })))
}

async fn create_driver_sos(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<SosBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::MobileSos)?;
    user.require_app("driver")?;

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let (driver_id, _, _, _, _) = current_driver(tx, &user.0.sub).await?;

    let row: (String, String, Option<String>, DbTime) = sqlx::query_as(
        "INSERT INTO sos_alerts (driver_id, trip_id, message, status, id, updated_at) \
         VALUES ($1, $2, $3, 'OPEN', gen_random_uuid(), now()) \
         RETURNING id, status, message, created_at",
    )
    .bind(&driver_id)
    .bind(body.trip_id.as_deref())
    .bind(body.message.as_deref())
    .fetch_one(&mut **tx)
    .await?;

    let sequence: i64 = sqlx::query_scalar("SELECT count(*)::int8 FROM sos_alerts")
        .fetch_one(&mut **tx)
        .await?;

    crate::routes::orders::enqueue_outbox(
        tx,
        &user.0.tenant_id,
        "sos.alert",
        &json!({
            "sosId": &row.0,
            "driverId": &driver_id,
            "message": &row.2,
        }),
    )
    .await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "SOS_CREATED", "SosAlert")
            .with_resource(&row.0)
            .with_new(json!({
                "driverId": &driver_id,
                "tripId": &body.trip_id,
                "message": &row.2,
                "status": &row.1,
                "source": "driver-app",
            })),
    )
    .await?;

    Ok(Json(json!({
        "id": row.0,
        "sosCode": format!("SOS-{sequence:04}"),
        "status": row.1,
        "message": row.2,
        "createdAt": iso(row.3),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[allow(unused_imports)]
    use chrono::{DateTime, Utc};

    #[test]
    fn only_planned_trips_can_dispatch() {
        assert!(trip_status_allowed("PLANNED", "DISPATCHED"));
        assert!(trip_status_allowed("DRAFT", "DISPATCHED"));
        assert!(trip_status_allowed("NEW", "DISPATCHED"));
        assert!(!trip_status_allowed("DISPATCHED", "DISPATCHED"));
        assert!(!trip_status_allowed("COMPLETED", "DISPATCHED"));
        assert!(!trip_status_allowed("CANCELLED", "DISPATCHED"));
    }

    #[test]
    fn scheduled_and_draft_trips_can_dispatch() {
        assert!(TRIP_DRAFT_STATUSES.contains(&"SCHEDULED"));
        assert!(TRIP_DRAFT_STATUSES.contains(&"DRAFT"));
        assert!(trip_status_allowed("SCHEDULED", "DISPATCHED"));
        assert!(trip_status_allowed("SCHEDULED", "CANCELLED"));
    }

    #[test]
    fn terminal_trips_cannot_transition() {
        for terminal in ["COMPLETED", "CANCELLED"] {
            assert!(!trip_status_allowed(terminal, "IN_PROGRESS"));
            assert!(!trip_status_allowed(terminal, "COMPLETED"));
            assert!(!trip_status_allowed(terminal, "CANCELLED"));
        }
    }

    #[test]
    fn start_and_complete_follow_the_chain() {
        assert!(trip_status_allowed("DISPATCHED", "IN_PROGRESS"));
        assert!(trip_status_allowed("IN_PROGRESS", "COMPLETED"));
        assert!(!trip_status_allowed("PLANNED", "COMPLETED"));
        assert!(trip_status_allowed("IN_PROGRESS", "CANCELLED"));
    }

    #[test]
    fn only_running_trips_hold_resources() {
        assert!(is_active_trip_status("DISPATCHED"));
        assert!(is_active_trip_status("IN_PROGRESS"));
        assert!(!is_active_trip_status("PLANNED"));
        assert!(!is_active_trip_status("COMPLETED"));
        assert!(!is_active_trip_status("CANCELLED"));
    }
}
