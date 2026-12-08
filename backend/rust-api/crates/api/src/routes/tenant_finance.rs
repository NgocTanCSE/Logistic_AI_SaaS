//! Finance vận tải (COD, chi phí tài xế), SOS, geofence, GPS, tracking công khai.
//!
//! Bám controller Nest; phần nào Nest gọi dịch vụ ngoài (AI worker, Stripe,
//! đọc Excel ngân hàng) thì từ chối tường minh thay vì trả dữ liệu giả.

use axum::{
    extract::{Multipart, Path, Query, State},
    routing::{get, patch, post},
    Json, Router,
};
use domain::Permission;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{Postgres, Transaction};

use crate::{
    auth::AuthUser,
    error::ApiError,
    routes::support::{camelize, guard, iso, meta, opt_iso, sql_list, tx_of, PageQuery},
    state::AppState,
    storage,
};

use chrono::Utc;
use infra::{DbTime, TenantTx};

pub const PUBLIC_PATHS: &[&str] = &[
    "GET /api/v1/public/{trackingCode}",
    "GET /api/v1/public/track/{trackingCode}",
    "GET /api/v1/public/verify/{trackingCode}",
];

pub const PROTECTED_PATHS: &[&str] = &[
    "GET /api/v1/finance/cod",
    "GET /api/v1/finance/cod/{id}",
    "PATCH /api/v1/finance/cod/{id}/approve",
    "PATCH /api/v1/finance/cod/{id}/reject",
    "PATCH /api/v1/finance/cod/{id}/reconcile",
    "PATCH /api/v1/finance/cod/{id}/submit",
    "GET /api/v1/logistics/finance/remittances",
    "PATCH /api/v1/logistics/finance/remittances/{id}/status",
    "GET /api/v1/logistics/finance/expenses",
    "PATCH /api/v1/logistics/finance/expenses/{id}/decision",
    "GET /api/v1/logistics/finance/sos",
    "PATCH /api/v1/logistics/finance/sos/{id}/resolve",
    "GET /api/v1/logistics/sos",
    "GET /api/v1/logistics/sos/{id}",
    "POST /api/v1/logistics/sos",
    "POST /api/v1/logistics/sos/{id}/acknowledge",
    "POST /api/v1/logistics/sos/{id}/resolve",
    "GET /api/v1/logistics/returns",
    "GET /api/v1/logistics/returns/{id}",
    "POST /api/v1/logistics/returns/{id}/confirm-pickup",
    "POST /api/v1/logistics/returns/{id}/complete-return",
    "POST /api/v1/logistics/returns/{id}/create-pickup-trip",
    "GET /api/v1/geofences",
    "POST /api/v1/geofences",
    "PATCH /api/v1/geofences/{id}",
    "DELETE /api/v1/geofences/{id}",
    "GET /api/v1/gps/active-fleet",
    "POST /api/v1/gps/batch",
    "POST /api/v1/mobile/gps-batch",
    "POST /api/v1/mobile/scan-logs",
    "GET /api/v1/mobile/sync",
    "GET /api/v1/mobile/wallet",
    "POST /api/v1/mobile/uploads/pod/{deliveryId}",
    "POST /api/v1/driver-app/deliveries/{id}/check-in",
    "POST /api/v1/driver-app/deliveries/{id}/complete",
    "POST /api/v1/tracking/events",
];

pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/public/{tracking_code}", get(public_track_short))
        .route("/public/track/{tracking_code}", get(public_track))
        .route("/public/verify/{tracking_code}", get(public_verify))
}

pub fn protected_router() -> Router<AppState> {
    Router::new()
        .route("/finance/cod", get(list_cod))
        .route("/finance/cod/{id}", get(cod_detail))
        .route("/finance/cod/{id}/approve", patch(cod_approve))
        .route("/finance/cod/{id}/reject", patch(cod_reject))
        .route("/finance/cod/{id}/reconcile", patch(cod_reconcile))
        .route("/finance/cod/{id}/submit", patch(cod_submit))
        .route("/logistics/finance/remittances", get(list_cod))
        .route(
            "/logistics/finance/remittances/{id}/status",
            patch(cod_status),
        )
        .route("/logistics/finance/expenses", get(list_expenses))
        .route(
            "/logistics/finance/expenses/{id}/decision",
            patch(expense_decision),
        )
        .route("/logistics/finance/sos", get(list_finance_sos))
        .route(
            "/logistics/finance/sos/{id}/resolve",
            patch(sos_resolve_patch),
        )
        .route("/logistics/sos", get(list_sos).post(create_sos))
        .route("/logistics/sos/{id}", get(sos_detail))
        .route("/logistics/sos/{id}/acknowledge", post(sos_acknowledge))
        .route("/logistics/sos/{id}/resolve", post(sos_resolve))
        .route("/logistics/returns", get(list_logistics_returns))
        .route("/logistics/returns/{id}", get(logistics_return_detail))
        .route(
            "/logistics/returns/{id}/confirm-pickup",
            post(confirm_pickup),
        )
        .route(
            "/logistics/returns/{id}/complete-return",
            post(complete_return),
        )
        .route(
            "/logistics/returns/{id}/create-pickup-trip",
            post(create_pickup_trip),
        )
        .route("/geofences", get(list_geofences).post(create_geofence))
        .route(
            "/geofences/{id}",
            patch(update_geofence).delete(remove_geofence),
        )
        .route("/gps/active-fleet", get(active_fleet))
        .route("/gps/batch", post(gps_batch))
        .route("/mobile/gps-batch", post(gps_batch))
        .route("/mobile/scan-logs", post(create_scan_log))
        .route("/mobile/sync", get(mobile_sync))
        .route("/mobile/wallet", get(mobile_wallet))
        .route("/mobile/uploads/pod/{delivery_id}", post(upload_pod))
        .route(
            "/driver-app/deliveries/{id}/check-in",
            post(delivery_check_in),
        )
        .route(
            "/driver-app/deliveries/{id}/complete",
            post(delivery_complete),
        )
        .route("/tracking/events", post(create_tracking_event))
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
    q: String,
    #[serde(rename = "driverId", default)]
    driver_id: String,
    /// `None` khi client không truyền `?page=`. Nest phân biệt `undefined` với
    /// số mặc định nên shape trả về khác nhau; phải giữ được sự khác biệt này.
    #[serde(default)]
    page: Option<i64>,
    #[serde(default = "twenty")]
    limit: i64,
}

fn twenty() -> i64 {
    20
}

impl ListQuery {
    fn page_query(&self) -> PageQuery {
        PageQuery {
            page: self.page.unwrap_or(1).max(1),
            limit: self.limit,
        }
    }
}

// ---------------------------------------------------------------------------
// COD remittance
// ---------------------------------------------------------------------------

/// `(id, driver_id, total_cod_collected, total_expenses_deducted, amount_remitted,
/// status, created_at, updated_at, tenant_id, qr_code_token, driver_json)`.
#[allow(clippy::type_complexity)]
type CodRow = (
    String,
    String,
    f64,
    f64,
    f64,
    String,
    DbTime,
    DbTime,
    String,
    Option<String>,
    Option<Value>,
);

fn cod_json(row: &CodRow) -> Value {
    json!({
        "id": row.0,
        "driverId": row.1,
        "totalCodCollected": row.2,
        "totalExpensesDeducted": row.3,
        "amountRemitted": row.4,
        "status": row.5,
        "createdAt": iso(row.6),
        "updatedAt": iso(row.7),
        // Nest `codRemittance.findMany` không `select` → trả đủ cột + `driver`.
        "tenantId": row.8,
        "qrCodeToken": row.9,
        "driver": row.10.clone().map_or(Value::Null, camelize),
    })
}

async fn cod_row(tx: &mut Transaction<'static, Postgres>, id: &str) -> Result<CodRow, ApiError> {
    sqlx::query_as(
        "SELECT r.id, r.driver_id, r.total_cod_collected::float8, \
                r.total_expenses_deducted::float8, r.amount_remitted::float8, \
                r.status, r.created_at, r.updated_at, r.tenant_id, r.qr_code_token, \
                (SELECT to_jsonb(d) || jsonb_build_object(
                          'user', (SELECT (to_jsonb(u) - 'password_hash' - 'reset_token'
                                                   - 'reset_token_expiry')
                                   FROM tenant_users u WHERE u.id = d.user_id))
                 FROM drivers d WHERE d.id = r.driver_id) AS driver_json \
         FROM cod_remittances r WHERE r.id = $1 LIMIT 1",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(ApiError::NotFound)
}

async fn list_cod(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let page_query = query.page_query();
    let status = query.status.trim();
    let driver_id = query.driver_id.trim();
    let pattern = format!("%{}%", query.q.trim());

    let rows: Vec<CodRow> = sqlx::query_as(
        "SELECT r.id, r.driver_id, r.total_cod_collected::float8, \
                r.total_expenses_deducted::float8, r.amount_remitted::float8, \
                r.status, r.created_at, r.updated_at, r.tenant_id, r.qr_code_token, \
                (SELECT to_jsonb(d) || jsonb_build_object(
                          'user', (SELECT (to_jsonb(u) - 'password_hash' - 'reset_token'
                                                   - 'reset_token_expiry')
                                   FROM tenant_users u WHERE u.id = d.user_id))
                 FROM drivers d WHERE d.id = r.driver_id) AS driver_json \
         FROM cod_remittances r \
         LEFT JOIN drivers d ON d.id = r.driver_id \
         LEFT JOIN tenant_users u ON u.id = d.user_id \
         WHERE ($1 = '' OR r.status = $1) AND ($2 = '' OR r.driver_id = $2) \
           AND ($3 = '%%' OR u.full_name ILIKE $3) \
         ORDER BY r.id DESC LIMIT $4 OFFSET $5",
    )
    .bind(status)
    .bind(driver_id)
    .bind(&pattern)
    .bind(page_query.limit())
    .bind(page_query.offset())
    .fetch_all(&mut **tx)
    .await?;

    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM cod_remittances r \
         LEFT JOIN drivers d ON d.id = r.driver_id \
         LEFT JOIN tenant_users u ON u.id = d.user_id \
         WHERE ($1 = '' OR r.status = $1) AND ($2 = '' OR r.driver_id = $2) \
           AND ($3 = '%%' OR u.full_name ILIKE $3)",
    )
    .bind(status)
    .bind(driver_id)
    .bind(&pattern)
    .fetch_one(&mut **tx)
    .await?;

    let items: Vec<Value> = rows.iter().map(cod_json).collect();
    // Nest `getRemittances` trả `{data, total, page, limit}`; `params.page` là
    // `undefined` khi client không truyền nên `page` bị bỏ khỏi JSON. Chỉ trả
    // `page` khi thực sự có tham số để giữ đúng shape.
    if query.page.is_some() {
        return Ok(Json(json!({
            "data": items,
            "total": total,
            "page": page_query.page.max(1),
            "limit": page_query.limit(),
        })));
    }
    Ok(Json(json!({
        "data": items,
        "total": total,
        "limit": page_query.limit(),
    })))
}

async fn cod_detail(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    Ok(Json(cod_json(&cod_row(tx, &id).await?)))
}

/// Chỉ cho chuyển trạng thái theo luồng quyết toán; không nhận giá trị lạ.
fn cod_transition(current: &str, next: &str) -> bool {
    let targets: &[&str] = match current {
        "PENDING" => &["SUBMITTED", "DISPUTED", "APPROVED", "REJECTED"],
        "SUBMITTED" => &["DISPUTED", "APPROVED", "REJECTED", "RECONCILED"],
        // `DISPUTED` là trạng thái thật sau khi tài xế nộp lệch; thiếu nó thì
        // phiếu lệch không bao giờ được duyệt/đối soát tiếp và kẹt vĩnh viễn.
        "DISPUTED" => &["SUBMITTED", "APPROVED", "REJECTED", "RECONCILED"],
        "RECONCILED" => &["APPROVED", "REJECTED"],
        // Đã chốt thì không đổi được nữa.
        _ => &[],
    };
    targets.contains(&next)
}

fn is_cod_status(status: &str) -> bool {
    matches!(
        status,
        "PENDING" | "SUBMITTED" | "DISPUTED" | "APPROVED" | "REJECTED" | "RECONCILED" | "SETTLED"
    )
}

async fn set_cod_status(
    tx: &mut Transaction<'static, Postgres>,
    id: &str,
    next: &str,
) -> Result<CodRow, ApiError> {
    if !is_cod_status(next) {
        return Err(ApiError::BadRequest(format!(
            "Trạng thái quyết toán {next} không hợp lệ."
        )));
    }

    let current = cod_row(tx, id).await?;
    let status = current.5.as_str();
    if status != next && !cod_transition(status, next) {
        return Err(ApiError::BadRequest(format!(
            "Không chuyển quyết toán từ {status} sang {next}."
        )));
    }

    sqlx::query("UPDATE cod_remittances SET status = $2, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(next)
        .execute(&mut **tx)
        .await?;

    cod_row(tx, id).await
}

async fn cod_approve(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsDispatch)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    Ok(Json(cod_json(&set_cod_status(tx, &id, "APPROVED").await?)))
}

async fn cod_reject(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsDispatch)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    Ok(Json(cod_json(&set_cod_status(tx, &id, "REJECTED").await?)))
}

async fn cod_reconcile(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsDispatch)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    Ok(Json(cod_json(
        &set_cod_status(tx, &id, "RECONCILED").await?,
    )))
}

/// Kết quả một lần tài xế khai số tiền đã nộp.
#[derive(Debug)]
struct CodSubmission {
    expected: f64,
    variance: f64,
    status: &'static str,
}

/// Quy tắc đối soát khi tài xế nộp tiền, giữ đúng `submitRemittance` của Nest.
///
/// `amount_remitted` là số **thực nộp**, số phải nộp là COD thu được trừ chi
/// phí; gộp hai số làm một thì `variance` luôn bằng 0 và không phát hiện được
/// thiếu tiền. Ngưỡng 1.000 ₫ là mức chấp nhận do làm tròn (Nest dùng `> 1000`).
fn cod_submission(
    submitted: f64,
    total_cod_collected: f64,
    total_expenses_deducted: f64,
) -> Result<CodSubmission, ApiError> {
    if !submitted.is_finite() || submitted <= 0.0 {
        return Err(ApiError::BadRequest(
            "submittedAmount phải lớn hơn 0".to_string(),
        ));
    }

    let expected = total_cod_collected - total_expenses_deducted;
    let variance = (submitted - expected).abs();
    Ok(CodSubmission {
        expected,
        variance,
        status: if variance > 1000.0 {
            "DISPUTED"
        } else {
            "SUBMITTED"
        },
    })
}

/// Đọc `submittedAmount` chấp nhận cả số và chuỗi số: app tài xế cũ gửi chuỗi
/// từ `FormData`, và Nest `Number(body.submittedAmount)` cũng nhận cả hai.
fn submitted_amount(body: Option<&Value>) -> Result<f64, ApiError> {
    let parsed = body
        .and_then(|value| value.get("submittedAmount"))
        .and_then(|value| match value {
            Value::Number(number) => number.as_f64(),
            Value::String(raw) => raw.trim().parse::<f64>().ok(),
            _ => None,
        });
    parsed.ok_or_else(|| ApiError::BadRequest("submittedAmount phải lớn hơn 0".to_string()))
}

/// Trạng thái còn cho tài xế khai số đã nộp. Nest chỉ chặn
/// `APPROVED|REJECTED`; Rust chặn thêm `RECONCILED`/`SETTLED` vì đó là trạng
/// thái kế toán đã xác nhận số tiền, cho nộp lại sẽ ghi đè chứng từ đã chốt.
const COD_SUBMITTABLE_STATUSES: &[&str] = &["PENDING", "SUBMITTED", "DISPUTED"];

async fn cod_submit(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
    body: Option<Json<Value>>,
) -> Result<Json<Value>, ApiError> {
    // Nest dùng `OrdersCreate`; giữ `TripsDispatch` của Rust để không đổi quyền
    // của các vai đang gọi route này trong lúc chuyển đổi backend.
    user.require(Permission::TripsDispatch)?;
    let submitted = submitted_amount(body.as_ref().map(|Json(value)| value))?;

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let current = cod_row(tx, &id).await?;
    // Đã chốt thì `amount_remitted` là con số kế toán đã duyệt; cho nộp lại sẽ
    // ghi đè chứng từ đã đối soát.
    if !COD_SUBMITTABLE_STATUSES.contains(&current.5.as_str()) {
        return Err(ApiError::BadRequest(format!(
            "Phiếu đã ở trạng thái {}",
            current.5
        )));
    }

    let submission = cod_submission(submitted, current.2, current.3)?;

    sqlx::query(
        "UPDATE cod_remittances SET amount_remitted = $2, status = $3, updated_at = now() \
         WHERE id = $1",
    )
    .bind(&id)
    .bind(submitted)
    .bind(submission.status)
    .execute(&mut **tx)
    .await?;

    let mut value = cod_json(&cod_row(tx, &id).await?);
    if let Some(object) = value.as_object_mut() {
        // Portal hiện "phải nộp / đã nộp / lệch"; suy lại từ `amountRemitted`
        // luôn ra lệch 0 vì đó chính là số vừa ghi.
        object.insert("expectedAmount".to_string(), json!(submission.expected));
        object.insert("variance".to_string(), json!(submission.variance));
    }
    Ok(Json(value))
}

async fn cod_status(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsDispatch)?;
    let next = body
        .get("status")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ApiError::BadRequest("Thiếu status.".to_string()))?;

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    Ok(Json(cod_json(&set_cod_status(tx, &id, next).await?)))
}

// ---------------------------------------------------------------------------
// Chi phí tài xế
// ---------------------------------------------------------------------------

/// `(expense_json, driver_json, trip_json)`.
///
/// Nest `driverExpense.findMany` không `select` nên trả **toàn bộ** cột
/// (`receiptImageUrl`, `fuelCost`, `syncVersion`, `tenantId`…), kèm
/// `driver.user` và `trip`. `to_jsonb(e)` giữ đúng mọi cột hiện có thay vì liệt
/// kê tay rồi lệch mỗi khi schema thêm cột.
type ExpenseRow = (Value, Option<Value>, Option<Value>);

fn expense_json(row: &ExpenseRow) -> Value {
    let (expense, driver, trip) = row;
    let mut value = camelize(expense.clone());
    if let Some(object) = value.as_object_mut() {
        object.insert(
            "driver".to_string(),
            driver.clone().map_or(Value::Null, camelize),
        );
        object.insert(
            "trip".to_string(),
            trip.clone().map_or(Value::Null, camelize),
        );
    }
    value
}

const EXPENSE_SELECT: &str = r#"to_jsonb(e) AS expense_json,
     (SELECT to_jsonb(d) || jsonb_build_object(
               'user', (SELECT (to_jsonb(u) - 'password_hash' - 'reset_token'
                                        - 'reset_token_expiry')
                        FROM tenant_users u WHERE u.id = d.user_id))
      FROM drivers d WHERE d.id = e.driver_id) AS driver_json,
     (SELECT to_jsonb(t) FROM trips t WHERE t.id = e.trip_id) AS trip_json"#;

async fn list_expenses(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let rows: Vec<ExpenseRow> = sqlx::query_as(&format!(
        // Nest `getDriverExpenses` là `driverExpense.findMany` **không take** —
        // LIMIT 200 cố định lệch khi tenant có hơn 200 phiếu chi.
        "SELECT {EXPENSE_SELECT} FROM driver_expenses e \
         WHERE ($1 = '' OR e.driver_id = $1) AND ($2 = '' OR e.status = $2) \
         ORDER BY e.created_at DESC"
    ))
    .bind(query.driver_id.trim())
    .bind(query.status.trim())
    .fetch_all(&mut **tx)
    .await?;

    Ok(Json(Value::Array(rows.iter().map(expense_json).collect())))
}

async fn expense_decision(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsDispatch)?;

    let decision = body
        .get("decision")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    if !matches!(decision, "APPROVED" | "REJECTED") {
        return Err(ApiError::BadRequest(
            "decision phải là APPROVED hoặc REJECTED.".to_string(),
        ));
    }
    let note = body
        .get("note")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let current: Option<(String,)> =
        sqlx::query_as("SELECT status FROM driver_expenses WHERE id = $1")
            .bind(&id)
            .fetch_optional(&mut **tx)
            .await?;
    let (status,) = current.ok_or(ApiError::NotFound)?;
    // Quyết toán đã chốt thì không ghi đè.
    if !matches!(status.as_str(), "PENDING" | "SUBMITTED") {
        return Err(ApiError::Conflict(format!(
            "Phiếu chi đã ở trạng thái {status}."
        )));
    }

    sqlx::query("UPDATE driver_expenses SET status = $2, note = COALESCE($3, note), updated_at = now() WHERE id = $1")
        .bind(&id)
        .bind(decision)
        .bind(note)
        .execute(&mut **tx)
        .await?;

    let row: ExpenseRow = sqlx::query_as(&format!(
        "SELECT {EXPENSE_SELECT} FROM driver_expenses e WHERE e.id = $1 LIMIT 1"
    ))
    .bind(&id)
    .fetch_one(&mut **tx)
    .await?;

    Ok(Json(expense_json(&row)))
}

// ---------------------------------------------------------------------------
// SOS
// ---------------------------------------------------------------------------

/// `(id, driver_id, driver_name, driver_phone, trip_id, trip_code, message,
/// status, created_at, updated_at)`.
///
/// Bảng `sos_alerts` **không có** `sos_code` (xem Prisma `model SosAlert`);
/// mã `SOS-xxxx` chỉ là quy ước hiển thị ở UI. Tên tài xế nằm ở `tenant_users`,
/// không phải `drivers`.
#[allow(clippy::type_complexity)]
type SosRow = (
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    String,
    DbTime,
    DbTime,
);

fn sos_json(row: &SosRow) -> Value {
    json!({
        "id": row.0,
        "driverId": row.1,
        "driverName": row.2,
        "driverPhone": row.3,
        "tripId": row.4,
        "tripCode": row.5,
        "message": row.6,
        "status": row.7,
        "createdAt": iso(row.8),
        "updatedAt": iso(row.9),
    })
}

const SOS_SELECT: &str = "s.id, s.driver_id, COALESCE(u.full_name, ''), u.phone, \
     s.trip_id, t.trip_code, s.message, s.status, s.created_at, s.updated_at";

const SOS_FROM: &str = "sos_alerts s \
     LEFT JOIN drivers d ON d.id = s.driver_id \
     LEFT JOIN tenant_users u ON u.id = d.user_id \
     LEFT JOIN trips t ON t.id = s.trip_id";

async fn list_sos(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    // Nest `list` của sos.controller: `take = Number(limit || 20)` —
    // **không clamp**. Method `PageQuery::limit()` clamp 200 thì lệch khi client
    // gọi limit > 200 (Nest trả hết, Rust cắt). Dùng field trực tiếp; offset
    // tính tay từ limit không clamp (Nest skip = (page-1)*limit).
    let page_query = query.page_query();
    let status = query.status.trim();

    let rows: Vec<SosRow> = sqlx::query_as(&format!(
        "SELECT {SOS_SELECT} FROM {SOS_FROM} \
         WHERE ($1 = '' OR s.status = $1) \
         ORDER BY s.created_at DESC LIMIT $2 OFFSET $3"
    ))
    .bind(status)
    .bind(page_query.limit)
    .bind((page_query.page - 1) * page_query.limit)
    .fetch_all(&mut **tx)
    .await?;

    let total: i64 =
        sqlx::query_scalar("SELECT count(*) FROM sos_alerts s WHERE ($1 = '' OR s.status = $1)")
            .bind(status)
            .fetch_one(&mut **tx)
            .await?;

    let items: Vec<Value> = rows.iter().map(sos_json).collect();
    // Nest chỉ trả `{data, meta}` — `total` phẳng là key thừa. `meta()` dùng
    // field limit trực tiếp (không clamp) cho khớp `limit` trong meta.
    Ok(Json(json!({
        "data": items,
        "meta": meta(page_query.page, page_query.limit, total),
    })))
}

/// `GET /logistics/finance/sos` — **khác** `GET /logistics/sos` ở Nest:
/// `finance.controller.getSosAlerts` là `sosAlert.findMany` **không take** và
/// trả `{data, total}` (không `meta`). Dùng handler riêng để shape khớp.
async fn list_finance_sos(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let status = query.status.trim();

    let rows: Vec<SosRow> = sqlx::query_as(&format!(
        "SELECT {SOS_SELECT} FROM {SOS_FROM} \
         WHERE ($1 = '' OR s.status = $1) \
         ORDER BY s.created_at DESC"
    ))
    .bind(status)
    .fetch_all(&mut **tx)
    .await?;

    let total: i64 =
        sqlx::query_scalar("SELECT count(*) FROM sos_alerts s WHERE ($1 = '' OR s.status = $1)")
            .bind(status)
            .fetch_one(&mut **tx)
            .await?;

    let items: Vec<Value> = rows.iter().map(sos_json).collect();
    Ok(Json(json!({ "data": items, "total": total })))
}

async fn sos_detail(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let row: Option<SosRow> = sqlx::query_as(&format!(
        "SELECT {SOS_SELECT} FROM {SOS_FROM} WHERE s.id = $1 LIMIT 1"
    ))
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(Json(sos_json(&row.ok_or(ApiError::NotFound)?)))
}

#[derive(Debug, Deserialize)]
struct CreateSosBody {
    #[serde(rename = "driverId", default)]
    driver_id: String,
    #[serde(rename = "tripId", default)]
    trip_id: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

async fn create_sos(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<CreateSosBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::MobileSos)?;
    if body.driver_id.trim().is_empty() {
        return Err(ApiError::BadRequest("driverId là bắt buộc.".to_string()));
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let driver: Option<(String,)> = sqlx::query_as("SELECT id FROM drivers WHERE id = $1")
        .bind(body.driver_id.trim())
        .fetch_optional(&mut **tx)
        .await?;
    if driver.is_none() {
        return Err(ApiError::NotFound);
    }

    if let Some(trip_id) = body.trip_id.as_deref().filter(|value| !value.is_empty()) {
        let trip: Option<(Option<String>,)> =
            sqlx::query_as("SELECT driver_id FROM trips WHERE id = $1")
                .bind(trip_id)
                .fetch_optional(&mut **tx)
                .await?;
        let (trip_driver,) = trip.ok_or(ApiError::NotFound)?;
        // Cảnh báo gắn sai tài xế thì người nhận hỗ trợ sẽ gọi nhầm người.
        if trip_driver.as_deref() != Some(body.driver_id.trim()) {
            return Err(ApiError::BadRequest(
                "Chuyến không thuộc tài xế gửi SOS.".to_string(),
            ));
        }
    }

    let row: Option<SosRow> = sqlx::query_as(&format!(
        "WITH inserted AS ( \
           INSERT INTO sos_alerts (driver_id, trip_id, message, status, id, updated_at) \
           VALUES ($1, $2, $3, 'OPEN', gen_random_uuid(), now()) RETURNING * \
         ) SELECT {SOS_SELECT} FROM inserted s \
         LEFT JOIN drivers d ON d.id = s.driver_id \
         LEFT JOIN tenant_users u ON u.id = d.user_id \
         LEFT JOIN trips t ON t.id = s.trip_id"
    ))
    .bind(body.driver_id.trim())
    .bind(body.trip_id.filter(|value| !value.is_empty()))
    .bind(body.message.as_deref())
    .fetch_optional(&mut **tx)
    .await?;

    Ok(Json(sos_json(&row.ok_or_else(|| {
        ApiError::Internal("không tạo được SOS".to_string())
    })?)))
}

/// `(status,)` của một SOS; 404 khi không có.
async fn sos_status(tx: &mut Transaction<'static, Postgres>, id: &str) -> Result<String, ApiError> {
    sqlx::query_scalar::<_, String>("SELECT status FROM sos_alerts WHERE id = $1")
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(ApiError::NotFound)
}

async fn sos_acknowledge(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let status = sos_status(tx, &id).await?;
    // SOS đã xử lý xong thì không quay lại ACKNOWLEDGED — thứ tự xử lý phải
    // đơn điệu để log điều tra không bị đảo.
    if status != "OPEN" {
        return Err(ApiError::BadRequest(format!(
            "SOS đang ở trạng thái {status}, không xác nhận lại được."
        )));
    }

    sqlx::query("UPDATE sos_alerts SET status = 'ACKNOWLEDGED', updated_at = now() WHERE id = $1")
        .bind(&id)
        .execute(&mut **tx)
        .await?;

    let row: Option<SosRow> = sqlx::query_as(&format!(
        "SELECT {SOS_SELECT} FROM {SOS_FROM} WHERE s.id = $1 LIMIT 1"
    ))
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(Json(sos_json(&row.ok_or(ApiError::NotFound)?)))
}

async fn resolve_sos_inner(
    tx: &mut Transaction<'static, Postgres>,
    id: &str,
) -> Result<Value, ApiError> {
    let status = sos_status(tx, id).await?;
    if status == "RESOLVED" {
        return Err(ApiError::BadRequest("SOS đã được xử lý xong.".to_string()));
    }

    sqlx::query("UPDATE sos_alerts SET status = 'RESOLVED', updated_at = now() WHERE id = $1")
        .bind(id)
        .execute(&mut **tx)
        .await?;

    let row: Option<SosRow> = sqlx::query_as(&format!(
        "SELECT {SOS_SELECT} FROM {SOS_FROM} WHERE s.id = $1 LIMIT 1"
    ))
    .bind(id)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(sos_json(&row.ok_or(ApiError::NotFound)?))
}

async fn sos_resolve(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    Ok(Json(resolve_sos_inner(tx, &id).await?))
}

async fn sos_resolve_patch(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsDispatch)?;
    let next = body
        .get("status")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("RESOLVED");

    if next != "RESOLVED" {
        return Err(ApiError::BadRequest(
            "Route này chỉ đặt trạng thái RESOLVED.".to_string(),
        ));
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    Ok(Json(resolve_sos_inner(tx, &id).await?))
}

// ---------------------------------------------------------------------------
// Trả hàng (góc nhìn vận tải: nhận hàng hoàn, tạo chuyến lấy)
// ---------------------------------------------------------------------------

/// Một dòng `return_requests` đầy đủ + các quan hệ Nest `include`.
///
/// Nest `returnRequest.findMany` không `select`, nên trả **toàn bộ** cột; kèm
/// `order` (chỉ `trackingCode`/`recipientName`), `reason` (full), `items` (full)
/// và `pickupDriver` (full `drivers` + `user.fullName`). Dùng `to_jsonb` để
/// không phải liệt kê tay từng cột khi schema thêm cột.
const LOGISTICS_RETURN_SELECT: &str = r#"
    SELECT to_jsonb(r) AS request,
           CASE WHEN o.id IS NULL THEN NULL ELSE jsonb_build_object(
             'trackingCode', o.tracking_code, 'recipientName', o.recipient_name
           ) END AS order_json,
           (SELECT to_jsonb(rr) FROM return_reasons rr WHERE rr.id = r.reason_id) AS reason_json,
           COALESCE((SELECT jsonb_agg(to_jsonb(i))
                     FROM return_items i WHERE i.return_request_id = r.id),
                    '[]'::jsonb) AS items_json,
           CASE WHEN pd.id IS NULL THEN NULL ELSE
             to_jsonb(pd) || jsonb_build_object(
               'user', (SELECT jsonb_build_object('fullName', u.full_name)
                        FROM tenant_users u WHERE u.id = pd.user_id))
           END AS pickup_driver_json
    FROM return_requests r
    LEFT JOIN orders o ON o.id = r.order_id
    LEFT JOIN drivers pd ON pd.id = r.pickup_driver_id
"#;

type ReturnJoinRow = (Value, Option<Value>, Option<Value>, Value, Option<Value>);

fn logistics_return_json(row: &ReturnJoinRow) -> Value {
    let (request, order, reason, items, pickup_driver) = row;
    let mut value = camelize(request.clone());
    if let Some(object) = value.as_object_mut() {
        object.insert(
            "order".to_string(),
            order.clone().map_or(Value::Null, camelize),
        );
        object.insert(
            "reason".to_string(),
            reason.clone().map_or(Value::Null, camelize),
        );
        object.insert("items".to_string(), camelize(items.clone()));
        object.insert(
            "pickupDriver".to_string(),
            pickup_driver.clone().map_or(Value::Null, camelize),
        );
    }
    value
}

async fn list_logistics_returns(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::ReturnsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    // Nest `take = Number(limit || 20)` không clamp — tựa `list_sos`:
    // dùng field limit trực tiếp, offset tính tay.
    let page_query = query.page_query();
    let status = query.status.trim();

    let rows: Vec<ReturnJoinRow> = sqlx::query_as(&format!(
        "{LOGISTICS_RETURN_SELECT} \
         WHERE ($1 = '' OR r.status = $1) \
         ORDER BY r.created_at DESC LIMIT $2 OFFSET $3"
    ))
    .bind(status)
    .bind(page_query.limit)
    .bind((page_query.page - 1) * page_query.limit)
    .fetch_all(&mut **tx)
    .await?;

    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM return_requests r WHERE ($1 = '' OR r.status = $1)",
    )
    .bind(status)
    .fetch_one(&mut **tx)
    .await?;

    let items: Vec<Value> = rows.iter().map(logistics_return_json).collect();
    // `meta()` dùng field limit không clamp — tựa `list_sos`.
    Ok(Json(json!({
        "data": items,
        "meta": meta(page_query.page, page_query.limit, total),
    })))
}

async fn logistics_return_row(
    tx: &mut Transaction<'static, Postgres>,
    id: &str,
) -> Result<ReturnJoinRow, ApiError> {
    sqlx::query_as(&format!(
        "{LOGISTICS_RETURN_SELECT} WHERE r.id = $1 LIMIT 1"
    ))
    .bind(id)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(ApiError::NotFound)
}

async fn logistics_return_detail(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::ReturnsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    Ok(Json(logistics_return_json(
        &logistics_return_row(tx, &id).await?,
    )))
}

/// Trạng thái hiện tại của một dòng `return_requests` đã join.
fn return_status(row: &ReturnJoinRow) -> String {
    row.0
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// `order_id` của dòng `return_requests` đã join.
fn return_order_id(row: &ReturnJoinRow) -> String {
    row.0
        .get("order_id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

async fn confirm_pickup(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::ReturnsApprove)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row = logistics_return_row(tx, &id).await?;
    let status = return_status(&row);
    if !matches!(status.as_str(), "PICKUP_SCHEDULED" | "APPROVED") {
        return Err(ApiError::BadRequest(format!(
            "Không xác nhận lấy hàng ở trạng thái {status}."
        )));
    }

    sqlx::query(
        "UPDATE return_requests SET status = 'PICKED_UP', picked_up_at = now(), \
         updated_at = now() WHERE id = $1",
    )
    .bind(&id)
    .execute(&mut **tx)
    .await?;

    Ok(Json(logistics_return_json(
        &logistics_return_row(tx, &id).await?,
    )))
}

/// Trạng thái phiếu hoàn được phép đóng. `INSPECTED` là bước ngay trước khi
/// đóng: Nest nhận cả hai, chỉ nhận `PICKED_UP` làm phiếu đã kiểm hàng kẹt.
const RETURN_COMPLETE_STATUSES: &[&str] = &["PICKED_UP", "INSPECTED"];

async fn complete_return(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
    body: Option<Json<Value>>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::ReturnsApprove)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row = logistics_return_row(tx, &id).await?;
    let status = return_status(&row);
    if !RETURN_COMPLETE_STATUSES.contains(&status.as_str()) {
        return Err(ApiError::BadRequest(format!(
            "Chỉ nhận hàng hoàn đã lấy, hiện là {status}."
        )));
    }

    let order_id = return_order_id(&row);
    // `warehouseId` chỉ dùng cho mô tả timeline; client cũ không gửi body nên
    // không được biến nó thành bắt buộc (trước đây route còn không nhận body).
    let warehouse_id = body
        .as_ref()
        .and_then(|Json(value)| value.get("warehouseId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("không xác định");
    let return_code = row
        .0
        .get("return_code")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    sqlx::query("UPDATE return_requests SET status = 'CLOSED', updated_at = now() WHERE id = $1")
        .bind(&id)
        .execute(&mut **tx)
        .await?;

    // Số lượng đã trả phải vào `order_items.returned_quantity`, không thì phiếu
    // CLOSED mà dòng hàng vẫn 0: báo cáo tồn/hoàn trả sai và lần trả sau lại
    // cộng từ 0. Cộng dồn (không gán) vì một đơn có thể trả nhiều đợt.
    //
    // `order_items` **không có** cột `updated_at` (xem model OrderItem trong
    // schema.prisma), nên câu UPDATE chỉ chạm `returned_quantity`.
    let approved: Vec<(String, i32)> = sqlx::query_as(
        "SELECT product_id, quantity_approved FROM return_items \
         WHERE return_request_id = $1 AND COALESCE(quantity_approved, 0) > 0",
    )
    .bind(&id)
    .fetch_all(&mut **tx)
    .await?;
    for (product_id, quantity) in &approved {
        sqlx::query(
            "UPDATE order_items SET returned_quantity = returned_quantity + $2 \
             WHERE order_id = $1 AND product_id = $3",
        )
        .bind(&order_id)
        .bind(quantity)
        .bind(product_id)
        .execute(&mut **tx)
        .await?;
    }

    // Đơn gốc cũng phải phản ánh việc đã trả, nếu không báo cáo doanh thu vẫn
    // tính đơn này là đã giao.
    sqlx::query("UPDATE orders SET return_status = 'RETURNED', updated_at = now() WHERE id = $1")
        .bind(&order_id)
        .execute(&mut **tx)
        .await?;

    // Timeline của đơn trống nếu không ghi sự kiện; khách tra mã vận đơn sẽ
    // không thấy hàng đã về kho.
    sqlx::query(
        "INSERT INTO order_tracking_events (order_id, status, location, description, id) \
         VALUES ($1, 'RETURNED', $2, $3, gen_random_uuid())",
    )
    .bind(&order_id)
    .bind(warehouse_id)
    .bind(format!(
        "Return {return_code} completed at warehouse {warehouse_id}"
    ))
    .execute(&mut **tx)
    .await?;

    Ok(Json(logistics_return_json(
        &logistics_return_row(tx, &id).await?,
    )))
}

#[derive(Debug, Deserialize)]
struct PickupTripBody {
    #[serde(rename = "driverId", default)]
    driver_id: String,
    #[serde(rename = "vehicleId", default)]
    vehicle_id: Option<String>,
    #[serde(rename = "scheduledAt", default)]
    scheduled_at: Option<String>,
}

async fn create_pickup_trip(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
    Json(body): Json<PickupTripBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsDispatch)?;

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row = logistics_return_row(tx, &id).await?;
    let status = return_status(&row);
    if !matches!(status.as_str(), "APPROVED" | "PICKUP_SCHEDULED") {
        return Err(ApiError::BadRequest(format!(
            "Không tạo chuyến lấy hàng ở trạng thái {status}."
        )));
    }

    let driver_id = body.driver_id.trim();
    if !driver_id.is_empty() {
        let driver: Option<(String, DbTime)> =
            sqlx::query_as("SELECT status, license_expiry FROM drivers WHERE id = $1")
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
            return Err(ApiError::BadRequest(
                "Bằng lái tài xế đã hết hạn.".to_string(),
            ));
        }
    }

    let code = format!("TRP-{}", DbTime::now().timestamp_millis() % 100_000_000_i64);
    let trip: (String, String, String) = sqlx::query_as(
        "INSERT INTO trips (trip_code, driver_id, vehicle_id, status, id, updated_at) \
         VALUES ($1, $2, $3, 'PLANNED', gen_random_uuid(), now()) RETURNING id, trip_code, status",
    )
    .bind(&code)
    .bind((!driver_id.is_empty()).then_some(driver_id))
    .bind(body.vehicle_id.as_deref().filter(|value| !value.is_empty()))
    .fetch_one(&mut **tx)
    .await?;

    // Phải chuyển sang PICKUP_SCHEDULED và lưu lịch hẹn: nếu chỉ ghi
    // `pickup_trip_id` thì phiếu vẫn APPROVED, menu "Tạo chuyến lấy" vẫn hiện và
    // lần bấm thứ hai tạo thêm chuyến mới, ghi đè `pickup_trip_id` (chuyến cũ mồ
    // côi). Nest đặt cả `status` và `pickupScheduledAt`.
    let scheduled_at = match body.scheduled_at.as_deref().map(str::trim) {
        Some(raw) if !raw.is_empty() => Some(
            chrono::DateTime::parse_from_rfc3339(raw)
                .map_err(|_| ApiError::BadRequest("scheduledAt không hợp lệ.".to_string()))?
                .with_timezone(&Utc),
        ),
        _ => None,
    };
    sqlx::query(
        "UPDATE return_requests SET pickup_trip_id = $2, pickup_driver_id = $3, \
           pickup_scheduled_at = COALESCE($4, pickup_scheduled_at), \
           status = 'PICKUP_SCHEDULED', updated_at = now() \
         WHERE id = $1",
    )
    .bind(&id)
    .bind(&trip.0)
    .bind((!driver_id.is_empty()).then_some(driver_id))
    .bind(scheduled_at)
    .execute(&mut **tx)
    .await?;

    Ok(Json(json!({
        "ok": true,
        "tripId": trip.0,
        "tripCode": trip.1,
        "status": trip.2,
    })))
}

// ---------------------------------------------------------------------------
// Geofence (Polygon PostGIS)
// ---------------------------------------------------------------------------

/// `(id, name, zone_type, is_active, geojson, created_at, updated_at)`.
type GeofenceRow = (String, String, String, bool, Option<String>, DbTime, DbTime);

fn geofence_json(row: &GeofenceRow) -> Value {
    // `polygon` là GeoJSON (đọc bằng `ST_AsGeoJSON`), không phải lat/lng —
    // portal render vùng bằng polygon.
    let polygon: Value = row
        .4
        .as_deref()
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or(Value::Null);

    json!({
        "id": row.0,
        "name": row.1,
        "zoneType": row.2,
        "isActive": row.3,
        "polygon": polygon,
        "createdAt": iso(row.5),
        "updatedAt": iso(row.6),
    })
}

const GEOFENCE_SELECT: &str = "id, name, zone_type, is_active, \
     ST_AsGeoJSON(polygon) AS geojson, created_at, updated_at";

async fn list_geofences(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let rows: Vec<GeofenceRow> = sqlx::query_as(&format!(
        "SELECT {GEOFENCE_SELECT} FROM geofences WHERE deleted_at IS NULL ORDER BY name"
    ))
    .fetch_all(&mut **tx)
    .await?;

    Ok(Json(Value::Array(rows.iter().map(geofence_json).collect())))
}

#[derive(Debug, Deserialize)]
struct CreateGeofenceBody {
    name: String,
    #[serde(rename = "polygonWkt")]
    polygon_wkt: String,
    #[serde(rename = "zoneType")]
    zone_type: String,
}

async fn create_geofence(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<CreateGeofenceBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsDispatch)?;

    let name = body.name.trim();
    let zone_type = body.zone_type.trim();
    if name.is_empty() || zone_type.is_empty() || body.polygon_wkt.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "name, polygonWkt và zoneType là bắt buộc.".to_string(),
        ));
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    // `ST_GeomFromText` từ chối WKT hỏng nên không cần tự parse; lỗi được
    // map thành 400 để biết dữ liệu vào sai.
    let row: Option<GeofenceRow> = sqlx::query_as(&format!(
        "INSERT INTO geofences (name, polygon, zone_type, is_active, id, updated_at) \
         VALUES ($1, ST_GeomFromText($2, 4326), $3, true, gen_random_uuid(), now()) \
         RETURNING {GEOFENCE_SELECT}"
    ))
    .bind(name)
    .bind(body.polygon_wkt.trim())
    .bind(zone_type)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| match &error {
        sqlx::Error::Database(database) if database.code().as_deref() == Some("XX000") => {
            ApiError::BadRequest("polygonWkt không phải WKT hợp lệ.".to_string())
        }
        _ => ApiError::Database(error),
    })?;

    Ok(Json(geofence_json(&row.ok_or_else(|| {
        ApiError::Internal("không tạo được geofence".to_string())
    })?)))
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
    let zone_type = body
        .get("zoneType")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let is_active = body.get("isActive").and_then(Value::as_bool);

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: Option<GeofenceRow> = sqlx::query_as(&format!(
        "UPDATE geofences SET name = COALESCE($2, name), \
           zone_type = COALESCE($3, zone_type), is_active = COALESCE($4, is_active), \
           updated_at = now() \
         WHERE id = $1 AND deleted_at IS NULL RETURNING {GEOFENCE_SELECT}"
    ))
    .bind(&id)
    .bind(name)
    .bind(zone_type)
    .bind(is_active)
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

    let row: Option<GeofenceRow> = sqlx::query_as(&format!(
        "UPDATE geofences SET deleted_at = now(), updated_at = now() \
         WHERE id = $1 AND deleted_at IS NULL RETURNING {GEOFENCE_SELECT}"
    ))
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    match row {
        Some(row) => Ok(Json(geofence_json(&row))),
        None => Err(ApiError::NotFound),
    }
}

// ---------------------------------------------------------------------------
// GPS
// ---------------------------------------------------------------------------

/// `(trip_id, trip_code, driver, plate, lat, lng, last_seen_at)`.
#[allow(clippy::type_complexity)]
type ActiveFleetRow = (
    String,
    String,
    Option<String>,
    Option<String>,
    Option<f64>,
    Option<f64>,
    Option<DbTime>,
);

async fn active_fleet(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let rows: Vec<ActiveFleetRow> = sqlx::query_as(
        "SELECT t.id, t.trip_code, COALESCE(u.full_name, ''), v.plate_number, \
                g.lat::float8, g.lng::float8, g.\"timestamp\" \
         FROM trips t \
         LEFT JOIN drivers d ON d.id = t.driver_id \
         LEFT JOIN tenant_users u ON u.id = d.user_id \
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
    if body
        .points
        .iter()
        .any(|point| !(-90.0..=90.0).contains(&point.lat) || !(-180.0..=180.0).contains(&point.lng))
    {
        return Err(ApiError::BadRequest(
            "Toạ độ GPS nằm ngoài phạm vi hợp lệ.".to_string(),
        ));
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let mut accepted = 0_i64;
    for point in &body.points {
        let trip: Option<(Option<String>,)> =
            sqlx::query_as("SELECT driver_id FROM trips WHERE id = $1")
                .bind(&point.trip_id)
                .fetch_optional(&mut **tx)
                .await?;
        // Điểm mồ côi (chuyến không tồn tại) bị bỏ, không ghi rác vào bảng log.
        let Some((trip_driver,)) = trip else {
            continue;
        };

        let at = point
            .timestamp
            .as_deref()
            .and_then(|raw| chrono::DateTime::parse_from_rfc3339(raw).ok())
            .map(|value| value.with_timezone(&Utc))
            .unwrap_or_else(Utc::now);

        sqlx::query(
            "INSERT INTO gps_tracking_logs (trip_id, driver_id, lat, lng, speed, heading, \"timestamp\", id) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, gen_random_uuid())",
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

#[derive(Debug, Deserialize)]
struct ScanLogBody {
    #[serde(rename = "warehouseId", default)]
    warehouse_id: String,
    #[serde(default)]
    barcode: String,
    #[serde(default)]
    result: Option<String>,
    #[serde(rename = "deviceId", default)]
    device_id: Option<String>,
    #[serde(rename = "taskId", default)]
    task_id: Option<String>,
}

async fn create_scan_log(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<ScanLogBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::MobileUploads)?;
    if body.barcode.trim().is_empty() || body.warehouse_id.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "barcode và warehouseId là bắt buộc.".to_string(),
        ));
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: (String, String, String, Option<String>, DbTime) = sqlx::query_as(
        "INSERT INTO scan_logs (warehouse_id, barcode, result, device_id, task_id, actor_id, id) \
         VALUES ($1, $2, COALESCE($3, 'OK'), $4, $5, $6, gen_random_uuid()) \
         RETURNING id, barcode, result, device_id, created_at",
    )
    .bind(body.warehouse_id.trim())
    .bind(body.barcode.trim())
    .bind(body.result.as_deref())
    .bind(body.device_id.as_deref())
    .bind(body.task_id.as_deref())
    .bind(&user.0.sub)
    .fetch_one(&mut **tx)
    .await?;

    Ok(Json(json!({
        "id": row.0,
        "barcode": row.1,
        "result": row.2,
        "deviceId": row.3,
        "createdAt": iso(row.4),
    })))
}

async fn mobile_sync(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::MobileSyncPull)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    // App tài xế cần danh sách chuyến đang chạy + điểm dừng để làm việc offline.
    let driver: Option<(String,)> =
        sqlx::query_scalar("SELECT id FROM drivers WHERE user_id = $1 LIMIT 1")
            .bind(&user.0.sub)
            .fetch_optional(&mut **tx)
            .await?;
    let driver_id = driver.ok_or(ApiError::Forbidden)?.0;

    let trips: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT id, trip_code, status FROM trips \
         WHERE driver_id = $1 AND status IN ('DISPATCHED','IN_PROGRESS') \
         ORDER BY created_at DESC",
    )
    .bind(&driver_id)
    .fetch_all(&mut **tx)
    .await?;

    let mut payload = Vec::with_capacity(trips.len());
    for (trip_id, code, status) in trips {
        let stops: Vec<(String, i32, Option<String>, String)> = sqlx::query_as(
            "SELECT id, sequence, address, status FROM trip_stops \
             WHERE trip_id = $1 ORDER BY sequence ASC",
        )
        .bind(&trip_id)
        .fetch_all(&mut **tx)
        .await?;

        payload.push(json!({
            "tripId": trip_id,
            "tripCode": code,
            "status": status,
            "stops": stops.into_iter().map(|(id, sequence, address, stop_status)| json!({
                "id": id,
                "sequence": sequence,
                "address": address,
                "status": stop_status,
            })).collect::<Vec<_>>(),
        }));
    }

    Ok(Json(json!({
        "serverTime": crate::routes::support::iso(DbTime::now()),
        "trips": payload,
    })))
}

/// Trạng thái phiếu mà tiền đã thực sự về quỹ. Nest `mobile-wallet` cũng chỉ
/// cộng `amountRemitted` cho đúng ba trạng thái này (mobile-wallet.controller.ts).
const REMITTED_STATUSES: &[&str] = &["APPROVED", "COMPLETED", "SETTLED"];

/// Số phải thu còn lại không được âm trên app.
///
/// Mỗi phiếu đóng góp `COD thu - chi phí bị trừ` (>= 0 trong dữ liệu thật), nên
/// tổng âm chỉ có thể do sai số dấu phẩy động; cắt về 0 để tài xế không thấy
/// "phải thu -x ₫". Không cắt từng phiếu vì như vậy sẽ nuốt mất phần lệch giữa
/// các phiếu.
fn clamp_outstanding(value: f64) -> f64 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

async fn mobile_wallet(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::MobileSyncPull)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let driver_id: Option<String> =
        sqlx::query_scalar("SELECT id FROM drivers WHERE user_id = $1 LIMIT 1")
            .bind(&user.0.sub)
            .fetch_optional(&mut **tx)
            .await?;
    let driver_id = driver_id.ok_or(ApiError::Forbidden)?;

    // `codRemitted` chỉ cộng phiếu đã duyệt/đã tất toán: phiếu `REJECTED` (kế
    // toán từ chối vì thiếu tiền) hay `PENDING`/`SUBMITTED`/`DISPUTED` **chưa**
    // phải tiền đã nộp, cộng vào sẽ làm `codOutstanding` về 0 và tài xế thoát nợ
    // sai trên app.
    let remitted_filter = format!("status IN ({})", sql_list(REMITTED_STATUSES));
    let (collected, remitted, outstanding, pending): (f64, f64, f64, i64) =
        sqlx::query_as(&format!(
            "SELECT COALESCE(sum(cod_amount_collected), 0)::float8, \
                COALESCE((SELECT sum(amount_remitted) FROM cod_remittances \
                          WHERE driver_id = $1 AND {remitted_filter}), 0)::float8, \
                COALESCE((SELECT sum(total_cod_collected - total_expenses_deducted) \
                          FROM cod_remittances \
                          WHERE driver_id = $1 AND NOT ({remitted_filter})), 0)::float8, \
                (SELECT count(*)::int8 FROM cod_remittances \
                 WHERE driver_id = $1 AND status = 'PENDING') \
         FROM deliveries WHERE driver_id = $1 AND status = 'DELIVERED'"
        ))
        .bind(&driver_id)
        .fetch_one(&mut **tx)
        .await?;

    Ok(Json(json!({
        "driverId": driver_id,
        "codCollected": collected,
        "codRemitted": remitted,
        "codOutstanding": clamp_outstanding(outstanding),
        "pendingRemittances": pending,
    })))
}

async fn upload_pod(
    _state: State<AppState>,
    user: AuthUser,
    tenant_tx: TenantTx,
    Path(delivery_id): Path<String>,
    mut multipart: Multipart,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::MobileUploads)?;

    // Cùng thứ tự kiểm tra với Nest `UploadController.uploadPOD`:
    //   1. đọc file (bắt buộc, đúng MIME ảnh, ≤10MB)
    //   2. xác nhận delivery thuộc tenant đang đăng nhập
    //   3. tài xế chỉ được upload cho delivery của chính mình
    //   4. PUT S3
    //   5. ghi URL + trạng thái DELIVERED cùng transaction tenant
    let mut file: Option<(String, String, Vec<u8>)> = None;
    let mut kind = "IMAGE".to_string();
    let mut cod_collected: Option<f64> = None;

    while let Some(part) = multipart
        .next_field()
        .await
        .map_err(|_| ApiError::BadRequest("multipart không hợp lệ.".to_string()))?
    {
        match part.name() {
            Some("file") => {
                let file_name = part.file_name().unwrap_or_default().to_string();
                let content_type = part
                    .content_type()
                    .unwrap_or("application/octet-stream")
                    .to_string();
                let bytes = part
                    .bytes()
                    .await
                    .map_err(|_| ApiError::BadRequest("không đọc được file.".to_string()))?;

                if !storage::ALLOWED_IMAGE_MIMES.contains(&content_type.as_str()) {
                    return Err(ApiError::BadRequest(
                        "Chỉ nhận ảnh JPEG, PNG hoặc WebP.".to_string(),
                    ));
                }
                if bytes.len() > storage::MAX_FILE_SIZE {
                    return Err(ApiError::BadRequest(format!(
                        "File vượt quá {}MB.",
                        storage::MAX_FILE_SIZE / 1024 / 1024
                    )));
                }
                if bytes.is_empty() {
                    return Err(ApiError::BadRequest("File rỗng.".to_string()));
                }
                file = Some((file_name, content_type, bytes.to_vec()));
            }
            Some("type") => {
                let value = part
                    .text()
                    .await
                    .map_err(|_| ApiError::BadRequest("type không hợp lệ.".to_string()))?;
                kind = value.trim().to_string();
            }
            Some("codCollected") => {
                let value = part
                    .text()
                    .await
                    .map_err(|_| ApiError::BadRequest("codCollected không hợp lệ.".to_string()))?;
                let value = value.trim();
                if !value.is_empty() {
                    // `parse::<f64>` từ chối `12abc` (khác `parseFloat` của JS là
                    // cắt ngang); số âm/NaN đều không phải tiền hợp lệ.
                    let parsed = value.parse::<f64>().map_err(|_| {
                        ApiError::BadRequest("codCollected không hợp lệ.".to_string())
                    })?;
                    if !parsed.is_finite() || parsed < 0.0 {
                        return Err(ApiError::BadRequest(
                            "codCollected không hợp lệ.".to_string(),
                        ));
                    }
                    cod_collected = Some(parsed);
                }
            }
            _ => {}
        }
    }

    let (file_name, content_type, bytes) =
        file.ok_or_else(|| ApiError::BadRequest("Thiếu tệp chứng từ (file).".to_string()))?;

    if kind != "IMAGE" && kind != "SIGNATURE" {
        return Err(ApiError::BadRequest(
            "type phải là 'IMAGE' hoặc 'SIGNATURE'.".to_string(),
        ));
    }

    let s3 = storage::S3Config::from_config(&_state.config).ok_or_else(|| {
        ApiError::Unavailable(
            "Chưa cấu hình S3_ACCESS_KEY/S3_SECRET_KEY nên không lưu được ảnh POD.".to_string(),
        )
    })?;

    let mut guard = ctx(&tenant_tx).await?;
    let tx = tx_of(&mut guard)?;

    // 1. Delivery phải thuộc tenant hiện tại (RLS đã lọc theo search_path, nhưng
    //    vẫn kiểm tường minh để cùng hành vi với `updateMany + where tenantId`).
    let delivery: Option<(String, Option<String>)> =
        sqlx::query_as("SELECT id, driver_id FROM deliveries WHERE id = $1 LIMIT 1")
            .bind(&delivery_id)
            .fetch_optional(&mut **tx)
            .await?;
    let (delivery_id, delivery_driver) = delivery.ok_or(ApiError::NotFound)?;

    // 2. Tài xế chỉ upload cho delivery của chính mình.
    if user.0.role == "DRIVER" {
        let driver: Option<(String,)> =
            sqlx::query_as("SELECT id FROM drivers WHERE user_id = $1 LIMIT 1")
                .bind(&user.0.sub)
                .fetch_optional(&mut **tx)
                .await?;
        let driver_id = driver.ok_or(ApiError::Forbidden)?.0;
        if delivery_driver.as_deref() != Some(driver_id.as_str()) {
            return Err(ApiError::Forbidden);
        }
    }

    // 3. Upload S3 ngoài transaction: transaction giữ connection DB, không được
    //    chờ HTTP ra ngoài (Nest cũng bỏ transaction tenant cho route này).
    //
    //    `drop(guard)` chỉ nhả MutexGuard, **không** nhả Transaction — connection
    //    vẫn bị ghim suốt 30 s chờ S3. `rollback` rồi `take()` mới thật sự trả
    //    connection về pool: 10 tài xế upload đồng thời từng chiếm hết pool của
    //    mọi tenant. Không còn gì để commit ở bước đọc này nên rollback là đúng.
    if let Some(tx) = guard.take() {
        let _ = tx.rollback().await;
    }
    drop(guard);
    let folder = if kind == "SIGNATURE" {
        "signatures"
    } else {
        "pod"
    };
    let uploaded = storage::upload(&s3, folder, &file_name, &content_type, &bytes).await?;

    // 4. Ghi URL + trạng thái trên **transaction mới**.
    //
    //    KHÔNG dùng lại `tenant_tx` của middleware: ở bước 3 đã `take()` và
    //    rollback transaction đó, nên `Option` giờ là `None` và
    //    `tx_of(&mut guard)` trả "thiếu transaction tenant" ⇒ 500 sau khi file
    //    đã nằm trên S3. Mở transaction riêng, ghim đúng schema + tenant như
    //    `open_tenant_tx` để RLS vẫn giới hạn đúng tenant.
    let schema = infra::safe_schema_name(&user.0.schema_name)
        .or_else(|_| infra::safe_schema_name(&user.0.tenant_slug))
        .map_err(|_| ApiError::Unauthorized)?;
    let mut tx = _state.db.begin().await.map_err(ApiError::Database)?;
    sqlx::query(&format!("SET LOCAL search_path TO \"{schema}\", public"))
        .execute(&mut *tx)
        .await
        .map_err(ApiError::Database)?;
    sqlx::query("SELECT set_config('app.tenant_id', $1, true)")
        .bind(&user.0.tenant_id)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::Database)?;

    // Chỉ đánh dấu DELIVERED khi delivery còn ở trạng thái trước khi giao.
    //
    // Nest đặt `status = 'DELIVERED'` vô điều kiện: upload ảnh cho một delivery
    // đã CANCELLED/FAILED (hoặc retry muộn của app) sẽ **lật** nó về DELIVERED
    // ⇒ sai sổ, sai đối soát COD. Ảnh vẫn được lưu làm bằng chứng, nhưng trạng
    // thái chỉ đổi từ PENDING/ARRIVED/IN_TRANSIT/OUT_FOR_DELIVERY.
    const PRE_DELIVERY_STATUSES: &[&str] = &[
        "PENDING",
        "ARRIVED",
        "IN_TRANSIT",
        "OUT_FOR_DELIVERY",
        "ASSIGNED",
    ];
    let affected = if kind == "SIGNATURE" {
        sqlx::query(&format!(
            "UPDATE deliveries SET pod_signature_url = $2, \
               status = CASE WHEN status IN ({}) THEN 'DELIVERED' ELSE status END, \
               updated_at = now() \
             WHERE id = $1",
            sql_list(PRE_DELIVERY_STATUSES)
        ))
        .bind(&delivery_id)
        .bind(&uploaded.url)
        .execute(&mut *tx)
        .await?
    } else {
        sqlx::query(&format!(
            "UPDATE deliveries SET pod_image_url = $2, \
               status = CASE WHEN status IN ({}) THEN 'DELIVERED' ELSE status END, \
               updated_at = now() \
             WHERE id = $1",
            sql_list(PRE_DELIVERY_STATUSES)
        ))
        .bind(&delivery_id)
        .bind(&uploaded.url)
        .execute(&mut *tx)
        .await?
    };
    if affected.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }

    if let Some(cod) = cod_collected {
        sqlx::query("UPDATE deliveries SET cod_amount_collected = $2 WHERE id = $1")
            .bind(&delivery_id)
            .bind(cod)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await.map_err(ApiError::Database)?;

    Ok(Json(json!({ "ok": true, "url": uploaded.url })))
}

#[derive(Debug, Deserialize)]
struct CheckInBody {
    lat: f64,
    lng: f64,
}

async fn delivery_check_in(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
    Json(body): Json<CheckInBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::MobileUploads)?;
    if !(-90.0..=90.0).contains(&body.lat) || !(-180.0..=180.0).contains(&body.lng) {
        return Err(ApiError::BadRequest(
            "Toạ độ check-in không hợp lệ.".to_string(),
        ));
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    // Chỉ delivery thuộc tài xế đang đăng nhập mới được check-in, và **không
    // lùi trạng thái**: app retry check-in sau khi đơn đã DELIVERED từng kéo về
    // ARRIVED, khiến đơn bị tính doanh thu/COD lần hai. Toạ độ check-in vẫn được
    // ghi (bằng chứng), chỉ trạng thái là giữ nguyên khi đã qua ARRIVED.
    let row: Option<(String,)> = sqlx::query_scalar(
        "UPDATE deliveries d SET checkin_lat = $2, checkin_lng = $3, \
           status = CASE WHEN d.status IN ('PENDING','ASSIGNED','IN_TRANSIT','OUT_FOR_DELIVERY') \
                         THEN 'ARRIVED' ELSE d.status END, \
           updated_at = now() \
         WHERE d.id = $1 \
           AND d.driver_id = (SELECT id FROM drivers WHERE user_id = $4 LIMIT 1) \
         RETURNING d.id",
    )
    .bind(&id)
    .bind(body.lat)
    .bind(body.lng)
    .bind(&user.0.sub)
    .fetch_optional(&mut **tx)
    .await?;

    if row.is_none() {
        return Err(ApiError::NotFound);
    }

    Ok(Json(
        json!({ "ok": true, "deliveryId": id, "status": "ARRIVED" }),
    ))
}

#[derive(Debug, Deserialize)]
struct CompleteDeliveryBody {
    #[serde(rename = "codCollected", default)]
    cod_collected: Option<f64>,
    #[serde(rename = "podUrl", default)]
    pod_url: Option<String>,
    #[serde(rename = "syncVersion", default)]
    sync_version: Option<i64>,
}

async fn delivery_complete(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
    Json(body): Json<CompleteDeliveryBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::MobileUploads)?;

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    // `(id, sync_version, cod_amount_expected, order_id)` của delivery thuộc
    // tài xế đang đăng nhập.
    let row: Option<(String, i64, f64, String)> = sqlx::query_as(
        "SELECT d.id, d.sync_version, d.cod_amount_expected::float8, d.order_id \
         FROM deliveries d \
         WHERE d.id = $1 AND d.driver_id = (SELECT id FROM drivers WHERE user_id = $2 LIMIT 1) \
         LIMIT 1",
    )
    .bind(&id)
    .bind(&user.0.sub)
    .fetch_optional(&mut **tx)
    .await?;
    let (delivery_id, server_version, expected_cod, order_id) = row.ok_or(ApiError::NotFound)?;

    // Optimistic locking: app gửi version cũ hơn server là dữ liệu đã lệch.
    if let Some(client_version) = body.sync_version {
        if client_version < server_version {
            return Err(ApiError::Conflict(format!(
                "Dữ liệu đã cũ (bản {client_version}, máy chủ {server_version}). Tải lại rồi thử lại."
            )));
        }
    }

    let collected = body.cod_collected.unwrap_or(0.0);
    if !collected.is_finite() || collected < 0.0 {
        return Err(ApiError::BadRequest(
            "codCollected không hợp lệ.".to_string(),
        ));
    }
    // Thu COD vượt số phải thu là dấu hiệu nhập nhầm — chặn để không lệch quỹ.
    if collected > expected_cod + 0.01 {
        return Err(ApiError::BadRequest(format!(
            "Thu {collected} vượt quá số phải thu {expected_cod}."
        )));
    }

    sqlx::query(
        "UPDATE deliveries SET status = 'DELIVERED', cod_amount_collected = $2, \
           pod_image_url = COALESCE($3, pod_image_url), sync_version = sync_version + 1, \
           updated_at = now() WHERE id = $1",
    )
    .bind(&delivery_id)
    .bind(collected)
    .bind(body.pod_url.as_deref())
    .execute(&mut **tx)
    .await?;

    // Đơn gốc phải chuyển DELIVERED cùng lúc, không thì portal vẫn hiện đang giao.
    sqlx::query(
        "UPDATE orders SET status = 'DELIVERED', actual_delivery_time = now(), \
           pod_image_url = COALESCE($2, pod_image_url), updated_at = now() WHERE id = $1",
    )
    .bind(&order_id)
    .bind(body.pod_url.as_deref())
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "INSERT INTO order_tracking_events (order_id, status, location, description, id) \
         VALUES ($1, 'DELIVERED', 'Driver app', 'Giao hàng thành công', gen_random_uuid())",
    )
    .bind(&order_id)
    .execute(&mut **tx)
    .await?;

    Ok(Json(json!({
        "ok": true,
        "deliveryId": delivery_id,
        "status": "DELIVERED",
        "syncVersion": server_version + 1,
    })))
}

#[derive(Debug, Deserialize)]
struct TrackingEventBody {
    #[serde(rename = "trackingCode", default)]
    tracking_code: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    location: Option<String>,
    #[serde(default)]
    description: Option<String>,
}

async fn create_tracking_event(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<TrackingEventBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::OrdersCreate)?;
    if body.tracking_code.trim().is_empty() || body.status.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "trackingCode và status là bắt buộc.".to_string(),
        ));
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let order: Option<(String,)> =
        sqlx::query_scalar("SELECT id FROM orders WHERE tracking_code = $1 LIMIT 1")
            .bind(body.tracking_code.trim())
            .fetch_optional(&mut **tx)
            .await?;
    let order_id = order.ok_or(ApiError::NotFound)?.0;

    let row: (String, Option<DbTime>) = sqlx::query_as(
        "INSERT INTO order_tracking_events (order_id, status, location, description, id) \
         VALUES ($1, $2, $3, $4, gen_random_uuid()) RETURNING id, \"timestamp\"",
    )
    .bind(&order_id)
    .bind(body.status.trim())
    .bind(body.location.as_deref())
    .bind(
        body.description
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or_default(),
    )
    .fetch_one(&mut **tx)
    .await?;

    Ok(Json(json!({
        "ok": true,
        "id": row.0,
        "orderId": order_id,
        "timestamp": opt_iso(row.1),
    })))
}

// ---------------------------------------------------------------------------
// Tra cứu công khai
// ---------------------------------------------------------------------------

fn public_payload(
    code: &str,
    status: &str,
    recipient: &str,
    address: &str,
    eta: Option<DbTime>,
    delivered_at: Option<DbTime>,
) -> Value {
    // Che tên và địa chỉ: người tra cứu chỉ cần biết đơn đang ở đâu, không cần
    // biết đầy đủ người nhận.
    let masked_name = recipient.chars().next().map_or_else(String::new, |first| {
        format!(
            "{first}{}",
            "*".repeat(recipient.chars().count().saturating_sub(1))
        )
    });
    let masked_address = address
        .split(',')
        .next_back()
        .map(str::trim)
        .unwrap_or_default()
        .to_string();

    json!({
        "trackingCode": code,
        "status": status,
        "recipientName": masked_name,
        "destination": masked_address,
        "estimatedDeliveryDate": opt_iso(eta),
        "deliveredAt": opt_iso(delivered_at),
    })
}

async fn public_track(
    State(state): State<AppState>,
    Path(code): Path<String>,
) -> Result<Json<Value>, ApiError> {
    // Tra công khai là tra xuyên tenant: người xem chỉ có mã vận đơn, không có
    // tenant. Route này nằm ngoài transaction tenant nên phải tự tìm schema
    // chứa đơn — không thể dựa vào `search_path` như các route có JWT.
    let row = lookup_public_order(&state, &code)
        .await?
        .ok_or(ApiError::NotFound)?;

    Ok(Json(public_payload(
        &row.0, &row.1, &row.2, &row.3, row.4, row.5,
    )))
}

/// Tìm đơn công khai trong các schema tenant đang hoạt động.
async fn lookup_public_order(
    state: &AppState,
    code: &str,
) -> Result<
    Option<(
        String,
        String,
        String,
        String,
        Option<DbTime>,
        Option<DbTime>,
    )>,
    ApiError,
> {
    let code = code.trim();
    if code.is_empty() {
        return Ok(None);
    }

    let schemas: Vec<(String,)> = sqlx::query_as(
        r#"SELECT "db_schema_name" FROM "Tenant" WHERE "deleted_at" IS NULL ORDER BY "created_at""#,
    )
    .fetch_all(&state.db)
    .await
    .map_err(ApiError::Database)?;

    for (schema,) in schemas {
        let Ok(schema) = infra::safe_schema_name(&schema) else {
            tracing::warn!(raw = %schema, "public: bỏ qua schema không hợp lệ");
            continue;
        };

        let query = format!(
            "SELECT tracking_code, status, recipient_name, recipient_address, \
                    estimated_delivery_date, actual_delivery_time \
             FROM \"{schema}\".orders WHERE tracking_code = $1 AND deleted_at IS NULL LIMIT 1"
        );
        match sqlx::query_as(&query)
            .bind(code)
            .fetch_optional(&state.db)
            .await
        {
            Ok(Some(row)) => return Ok(Some(row)),
            Ok(None) => continue,
            Err(error) => {
                tracing::debug!(%schema, error = %error, "public: bỏ qua schema không đọc được");
                continue;
            }
        }
    }

    Ok(None)
}

async fn public_track_short(
    state: State<AppState>,
    Path(code): Path<String>,
) -> Result<Json<Value>, ApiError> {
    public_track(state, Path(code)).await
}

async fn public_verify(
    State(state): State<AppState>,
    Path(code): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let tracked = public_track(State(state), Path(code)).await?;
    let exists = tracked.0.get("status").is_some();

    Ok(Json(
        json!({ "exists": exists, "trackingCode": tracked.0.get("trackingCode") }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;

    #[test]
    fn cod_flow_is_monotonic() {
        assert!(cod_transition("PENDING", "SUBMITTED"));
        assert!(cod_transition("SUBMITTED", "RECONCILED"));
        assert!(cod_transition("RECONCILED", "APPROVED"));
        // Đã chốt thì không lùi.
        assert!(!cod_transition("APPROVED", "PENDING"));
        assert!(!cod_transition("REJECTED", "SUBMITTED"));
        assert!(!cod_transition("SETTLED", "APPROVED"));
    }

    #[test]
    fn cod_rejects_unknown_status() {
        assert!(is_cod_status("APPROVED"));
        assert!(is_cod_status("DISPUTED"));
        assert!(!is_cod_status("PAID"));
        assert!(!is_cod_status(""));
    }

    /// Hồi quy: `DISPUTED` từng không có trong máy trạng thái nên phiếu nộp lệch
    /// không được duyệt/đối soát tiếp và kẹt vĩnh viễn.
    #[test]
    fn cod_disputed_can_still_be_processed() {
        assert!(cod_transition("PENDING", "DISPUTED"));
        assert!(cod_transition("DISPUTED", "APPROVED"));
        assert!(cod_transition("DISPUTED", "RECONCILED"));
        assert!(!cod_transition("APPROVED", "DISPUTED"));
    }

    /// Hồi quy `cod_submit` từng bỏ hẳn body: `amount_remitted` luôn 0 nên
    /// mapper portal tính lệch bằng đúng số phải nộp và tài xế "nợ" mãi.
    #[test]
    fn cod_submission_records_amount_and_variances() {
        // Thu 5.000.000, chi phí 1.000.000 ⇒ phải nộp 4.000.000.
        let exact = cod_submission(4_000_000.0, 5_000_000.0, 1_000_000.0).expect("số nộp hợp lệ");
        assert_eq!(exact.expected, 4_000_000.0);
        assert_eq!(exact.variance, 0.0);
        assert_eq!(exact.status, "SUBMITTED");

        // Lệch 500 ₫ nằm trong ngưỡng làm tròn.
        let round = cod_submission(3_999_500.0, 5_000_000.0, 1_000_000.0).expect("số nộp hợp lệ");
        assert!(round.variance <= 1000.0);
        assert_eq!(round.status, "SUBMITTED");

        // Lệch 1.500 ₫ là thiếu tiền thật ⇒ DISPUTED, không được coi là đã nộp.
        let short = cod_submission(3_998_500.0, 5_000_000.0, 1_000_000.0).expect("số nộp hợp lệ");
        assert!((short.variance - 1_500.0).abs() < f64::EPSILON);
        assert_eq!(short.status, "DISPUTED");

        // Nộp thừa cũng là lệch, không chỉ nộp thiếu.
        let over = cod_submission(4_100_000.0, 5_000_000.0, 1_000_000.0).expect("số nộp hợp lệ");
        assert_eq!(over.status, "DISPUTED");
    }

    /// Trả nhiều đợt: mỗi đợt chỉ tính trên số còn lại của chính nó, không âm.
    #[test]
    fn cod_submission_handles_partial_rounds() {
        // Đợt 1: nộp 1/3 số phải nộp ⇒ lệch lớn, phải DISPUTED chứ không im lặng.
        let expected = 1_500_000.0;
        let first = cod_submission(500_000.0, expected, 0.0).expect("số nộp hợp lệ");
        assert_eq!(first.expected, expected);
        assert_eq!(first.status, "DISPUTED");

        // Đợt sau nộp đúng phần còn lại ⇒ khớp.
        let rest = cod_submission(1_000_000.0, 1_000_000.0, 0.0).expect("số nộp hợp lệ");
        assert_eq!(rest.variance, 0.0);
        assert_eq!(rest.status, "SUBMITTED");
    }

    /// Chặn số nộp vô lý: 0, âm, NaN, Infinity đều phải là 400.
    #[test]
    fn cod_submission_rejects_non_positive_amount() {
        for bad in [0.0, -1.0, -0.5, f64::NAN, f64::INFINITY] {
            let error = cod_submission(bad, 5_000_000.0, 0.0).expect_err("phải bị từ chối");
            assert!(
                matches!(error, ApiError::BadRequest(_)),
                "{bad} phải trả BadRequest"
            );
        }
    }

    /// Body của app: số, chuỗi số (FormData cũ) đều đọc được; thiếu/không phải
    /// số thì 400 — trước đây handler bỏ qua body nên mọi giá trị đều "hợp lệ".
    #[test]
    fn submitted_amount_reads_number_and_numeric_string() {
        assert_eq!(
            submitted_amount(Some(&json!({ "submittedAmount": 250_000 }))).expect("số"),
            250_000.0
        );
        assert_eq!(
            submitted_amount(Some(&json!({ "submittedAmount": " 250000 " }))).expect("chuỗi số"),
            250_000.0
        );
        // Không gửi body (client cũ) hoặc gửi rác đều phải 400, không được lặng
        // lẽ ghi 0 vào `amount_remitted` như bản trước.
        for bad in [
            None,
            Some(&json!({})),
            Some(&json!({ "submittedAmount": "abc" })),
            Some(&json!({ "submittedAmount": null })),
        ] {
            assert!(
                matches!(submitted_amount(bad), Err(ApiError::BadRequest(_))),
                "{bad:?} phải trả BadRequest"
            );
        }
    }

    /// Hồi quy `cod_submit`: chỉ phiếu chưa chốt mới được khai lại số nộp.
    #[test]
    fn cod_submit_blocks_settled_remittances() {
        for open in ["PENDING", "SUBMITTED", "DISPUTED"] {
            assert!(
                COD_SUBMITTABLE_STATUSES.contains(&open),
                "{open} phải nộp lại được"
            );
        }
        // `APPROVED`/`REJECTED` Nest cũng chặn; `RECONCILED`/`SETTLED` là số đã
        // được kế toán xác nhận, nộp đè sẽ làm sai sổ.
        for closed in ["APPROVED", "REJECTED", "RECONCILED", "SETTLED"] {
            assert!(
                !COD_SUBMITTABLE_STATUSES.contains(&closed),
                "{closed} không được khai lại"
            );
        }
    }

    /// Hồi quy `mobile_wallet`: `codOutstanding` là tiền phải thu của phiếu
    /// **chưa chốt**, không phải `collected - remitted` trên mọi phiếu.
    #[test]
    fn wallet_outstanding_only_counts_open_remittances() {
        assert!(REMITTED_STATUSES.contains(&"APPROVED"));
        assert!(REMITTED_STATUSES.contains(&"COMPLETED"));
        assert!(REMITTED_STATUSES.contains(&"SETTLED"));
        // Phiếu bị từ chối / chưa duyệt không được coi là đã nộp.
        for open in ["PENDING", "SUBMITTED", "DISPUTED", "REJECTED", "RECONCILED"] {
            assert!(
                !REMITTED_STATUSES.contains(&open),
                "{open} chưa phải tiền đã về quỹ"
            );
        }

        // 1 phiếu đã duyệt 4.000.000 + 1 phiếu bị từ chối phải thu 2.000.000
        // ⇒ còn nợ 2.000.000, không phải 0.
        let outstanding = clamp_outstanding(2_000_000.0);
        assert_eq!(outstanding, 2_000_000.0);
        // Âm chỉ do dấu phẩy động thì cắt về 0, không hiện số âm trên app.
        assert_eq!(clamp_outstanding(-0.000_001), 0.0);
        assert_eq!(clamp_outstanding(f64::NAN), 0.0);
    }

    /// Hồi quy `complete_return`: `INSPECTED` là trạng thái ngay trước khi đóng.
    #[test]
    fn complete_return_accepts_inspected_and_picked_up() {
        assert!(RETURN_COMPLETE_STATUSES.contains(&"PICKED_UP"));
        assert!(RETURN_COMPLETE_STATUSES.contains(&"INSPECTED"));
        for blocked in ["PENDING", "APPROVED", "CLOSED", "REJECTED"] {
            assert!(
                !RETURN_COMPLETE_STATUSES.contains(&blocked),
                "{blocked} không được đóng phiếu hoàn"
            );
        }
    }

    #[test]
    fn public_payload_masks_recipient_and_address() {
        let value = public_payload(
            "SLG-20261205-000101",
            "IN_TRANSIT",
            "Nguyễn Thị Lan",
            "12 Lê Lợi, Quận 1, TP.HCM",
            None,
            None,
        );
        assert_eq!(value["trackingCode"], "SLG-20261205-000101");
        // Chỉ lộ chữ đầu, phần còn lại là dấu * (đếm theo ký tự, không byte).
        assert_eq!(value["recipientName"], "N*************");
        // Địa chỉ chỉ giữ phần cuối (thành phố), không lộ số nhà.
        assert_eq!(value["destination"], "TP.HCM");
        // Không được có COD hay số điện thoại trong payload công khai.
        assert!(value.get("codAmount").is_none());
        assert!(value.get("recipientPhone").is_none());
    }

    #[test]
    fn geofence_json_decodes_geojson_polygon() {
        let row: GeofenceRow = (
            "g1".to_string(),
            "Vùng kho".to_string(),
            "WAREHOUSE".to_string(),
            true,
            Some(r#"{"type":"Polygon","coordinates":[[[106.6,10.8],[106.7,10.8],[106.7,10.9],[106.6,10.8]]]}"#.to_string()),
            DbTime::from(DateTime::from_timestamp(0, 0).expect("epoch")),
            DbTime::from(DateTime::from_timestamp(0, 0).expect("epoch")),
        );
        let value = geofence_json(&row);
        assert_eq!(value["polygon"]["type"], "Polygon");
        assert_eq!(value["zoneType"], "WAREHOUSE");
        assert!(value["isActive"].as_bool().unwrap_or(false));
    }

    #[test]
    fn geofence_without_polygon_is_null_not_empty_object() {
        let row: GeofenceRow = (
            "g1".to_string(),
            "Vùng".to_string(),
            "ZONE".to_string(),
            true,
            None,
            DbTime::from(DateTime::from_timestamp(0, 0).expect("epoch")),
            DbTime::from(DateTime::from_timestamp(0, 0).expect("epoch")),
        );
        assert!(geofence_json(&row)["polygon"].is_null());
    }
}
