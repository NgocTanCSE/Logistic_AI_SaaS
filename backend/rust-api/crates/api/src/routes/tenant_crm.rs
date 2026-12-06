//! Khách hàng (CRM), chi nhánh mức tenant, mô hình AI và điều phối tuyến.
//!
//! Các route này còn 501 sau B12. Hành vi bám controller Nest:
//! - `branches` (không có tiền tố `tenant/`) dùng cho quản lý kho;
//! - `clients` + `clients/:id/users` cho CRM;
//! - `ai/models` CRUD: khi đặt `isCurrent` thì hạ cờ mô hình cũ cùng `type`;
//! - `logistics/routing/optimize-async` tạo job, `jobs/:id` đọc, `apply` ghi
//!   thứ tự dừng vào `trip_stops` — không gọi model ngoài.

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
    routes::support::{guard, iso, opt_iso, tx_of},
    state::AppState,
};

use infra::TenantTx;

pub const PUBLIC_PATHS: &[&str] = &[];

pub const PROTECTED_PATHS: &[&str] = &[
    "GET /api/v1/branches",
    "POST /api/v1/branches",
    "GET /api/v1/branches/{id}",
    "PATCH /api/v1/branches/{id}",
    "DELETE /api/v1/branches/{id}",
    "GET /api/v1/clients",
    "POST /api/v1/clients",
    "POST /api/v1/clients/{id}/users",
    "GET /api/v1/ai/models",
    "POST /api/v1/ai/models",
    "GET /api/v1/ai/models/{id}",
    "PATCH /api/v1/ai/models/{id}",
    "GET /api/v1/logistics/ai/models",
    "POST /api/v1/logistics/ai/models",
    "PATCH /api/v1/logistics/ai/models/{id}",
    "POST /api/v1/logistics/ai/feedback",
    "GET /api/v1/logistics/ai/feedbacks",
    "PATCH /api/v1/logistics/ai/feedback/{id}/used",
    "POST /api/v1/logistics/finance/ai/feedback",
    "GET /api/v1/logistics/drivers/ranking",
    "POST /api/v1/logistics/routing/optimize-async",
    "GET /api/v1/logistics/routing/jobs/{jobId}",
    "POST /api/v1/logistics/routing/jobs/{jobId}/apply",
];

pub fn public_router() -> Router<AppState> {
    Router::new()
}

pub fn protected_router() -> Router<AppState> {
    Router::new()
        .route("/branches", get(list_branches).post(create_branch))
        .route(
            "/branches/{id}",
            get(branch_detail)
                .patch(update_branch)
                .delete(remove_branch),
        )
        .route("/clients", get(list_clients).post(create_client))
        .route("/clients/{id}/users", post(create_client_user))
        .route("/ai/models", get(list_ai_models).post(create_ai_model))
        .route(
            "/ai/models/{id}",
            get(ai_model_detail).patch(update_ai_model),
        )
        .route(
            "/logistics/ai/models",
            get(list_ai_models).post(create_ai_model),
        )
        .route("/logistics/ai/models/{id}", patch(update_ai_model))
        .route("/logistics/ai/feedback", post(create_ai_feedback))
        .route("/logistics/ai/feedbacks", get(list_ai_feedbacks))
        .route(
            "/logistics/ai/feedback/{id}/used",
            patch(mark_feedback_used),
        )
        .route("/logistics/finance/ai/feedback", post(create_ai_feedback))
        .route("/logistics/drivers/ranking", get(driver_ranking))
        .route(
            "/logistics/routing/optimize-async",
            post(create_routing_job),
        )
        .route("/logistics/routing/jobs/{job_id}", get(routing_job))
        .route(
            "/logistics/routing/jobs/{job_id}/apply",
            post(apply_routing_job),
        )
}

async fn ctx(
    tx: &TenantTx,
) -> Result<tokio::sync::MutexGuard<'_, Option<Transaction<'static, Postgres>>>, ApiError> {
    guard(tx).await
}

#[derive(Debug, Deserialize)]
struct ListQuery {
    #[serde(default)]
    period: String,
    #[serde(default)]
    model_id: String,
    #[serde(default)]
    is_used: String,
    #[serde(default, rename = "type")]
    model_type: String,
}

// ---------------------------------------------------------------------------
// Chi nhánh (branches, không phải tenant/branches)
// ---------------------------------------------------------------------------

/// `(id, code, name, type, address, status, manager_id, created_at, updated_at)`.
#[allow(clippy::type_complexity)]
type BranchRow = (
    String,
    String,
    String,
    String,
    String,
    String,
    Option<String>,
    DateTime<Utc>,
    DateTime<Utc>,
);

fn branch_json(row: &BranchRow) -> Value {
    json!({
        "id": row.0,
        "code": row.1,
        "name": row.2,
        "type": row.3,
        "address": row.4,
        "status": row.5,
        "managerId": row.6,
        "createdAt": iso(row.7),
        "updatedAt": iso(row.8),
    })
}

const BRANCH_SELECT: &str = "id, code, name, \"type\", address, status, manager_id, \
     created_at, updated_at";

async fn list_branches(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::WarehousesManage)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let rows: Vec<BranchRow> = sqlx::query_as(&format!(
        "SELECT {BRANCH_SELECT} FROM branches WHERE deleted_at IS NULL ORDER BY name ASC"
    ))
    .fetch_all(&mut **tx)
    .await?;

    Ok(Json(Value::Array(rows.iter().map(branch_json).collect())))
}

async fn branch_detail(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::WarehousesManage)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: Option<BranchRow> = sqlx::query_as(&format!(
        "SELECT {BRANCH_SELECT} FROM branches WHERE id = $1 AND deleted_at IS NULL LIMIT 1"
    ))
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    let row = row.ok_or(ApiError::NotFound)?;
    let mut value = branch_json(&row);

    // Nest include manager; trả `null` để shape ổn định.
    let manager = match row.6.clone() {
        Some(manager_id) => sqlx::query_as::<_, (String, String, String)>(
            "SELECT id, full_name, email FROM tenant_users WHERE id = $1 LIMIT 1",
        )
        .bind(&manager_id)
        .fetch_optional(&mut **tx)
        .await?
        .map(|(id, name, email)| json!({ "id": id, "fullName": name, "email": email })),
        None => None,
    };

    if let Some(object) = value.as_object_mut() {
        object.insert("manager".to_string(), manager.unwrap_or(Value::Null));
    }

    Ok(Json(value))
}

#[derive(Debug, Deserialize)]
struct BranchBody {
    #[serde(rename = "type", default)]
    branch_type: Option<String>,
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    address: Option<String>,
    #[serde(rename = "managerId", default)]
    manager_id: Option<String>,
    #[serde(default)]
    status: Option<String>,
}

async fn create_branch(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<BranchBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::WarehousesManage)?;

    let required = [
        body.branch_type.as_deref(),
        body.code.as_deref(),
        body.name.as_deref(),
        body.address.as_deref(),
    ];
    if required
        .iter()
        .any(|value| value.map(str::trim).unwrap_or_default().is_empty())
    {
        return Err(ApiError::BadRequest(
            "type, code, name và address là bắt buộc.".to_string(),
        ));
    }

    let status = body.status.as_deref().unwrap_or("ACTIVE");
    if !matches!(status, "ACTIVE" | "INACTIVE") {
        return Err(ApiError::BadRequest(
            "Trạng thái chi nhánh phải là ACTIVE hoặc INACTIVE.".to_string(),
        ));
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: BranchRow = sqlx::query_as(&format!(
        "INSERT INTO branches (code, name, \"type\", address, manager_id, status) \
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING {BRANCH_SELECT}"
    ))
    .bind(body.code.as_deref().map(str::trim).unwrap_or_default())
    .bind(body.name.as_deref().map(str::trim).unwrap_or_default())
    .bind(
        body.branch_type
            .as_deref()
            .map(str::trim)
            .unwrap_or_default(),
    )
    .bind(body.address.as_deref().map(str::trim).unwrap_or_default())
    .bind(body.manager_id.as_deref().filter(|value| !value.is_empty()))
    .bind(status)
    .fetch_one(&mut **tx)
    .await
    .map_err(|error| match &error {
        sqlx::Error::Database(database) if database.code().as_deref() == Some("23505") => {
            ApiError::Conflict("Mã chi nhánh đã tồn tại.".to_string())
        }
        _ => ApiError::Database(error),
    })?;

    Ok(Json(branch_json(&row)))
}

async fn update_branch(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
    Json(body): Json<BranchBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::WarehousesManage)?;

    if let Some(status) = body.status.as_deref() {
        if !matches!(status, "ACTIVE" | "INACTIVE") {
            return Err(ApiError::BadRequest(
                "Trạng thái chi nhánh phải là ACTIVE hoặc INACTIVE.".to_string(),
            ));
        }
    }

    let name = body
        .name
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty());
    let code = body
        .code
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty());
    let branch_type = body
        .branch_type
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty());
    let address = body
        .address
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty());

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: Option<BranchRow> = sqlx::query_as(&format!(
        "UPDATE branches SET code = COALESCE($2, code), name = COALESCE($3, name), \
           \"type\" = COALESCE($4, \"type\"), address = COALESCE($5, address), \
           manager_id = COALESCE($6, manager_id), status = COALESCE($7, status), \
           updated_at = now() \
         WHERE id = $1 AND deleted_at IS NULL RETURNING {BRANCH_SELECT}"
    ))
    .bind(&id)
    .bind(code)
    .bind(name)
    .bind(branch_type)
    .bind(address)
    .bind(body.manager_id.as_deref().filter(|value| !value.is_empty()))
    .bind(body.status.as_deref())
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| match &error {
        sqlx::Error::Database(database) if database.code().as_deref() == Some("23505") => {
            ApiError::Conflict("Mã chi nhánh đã tồn tại.".to_string())
        }
        _ => ApiError::Database(error),
    })?;

    match row {
        Some(row) => Ok(Json(branch_json(&row))),
        None => Err(ApiError::NotFound),
    }
}

async fn remove_branch(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::WarehousesManage)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    // Nest đặt status "DELETED"; schema không có trạng thái đó trong bộ
    // ACTIVE|INACTIVE nên dùng INACTIVE + deleted_at để không tạo giá trị lạ.
    let row: Option<BranchRow> = sqlx::query_as(&format!(
        "UPDATE branches SET status = 'INACTIVE', deleted_at = now(), updated_at = now() \
         WHERE id = $1 AND deleted_at IS NULL RETURNING {BRANCH_SELECT}"
    ))
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    match row {
        Some(row) => Ok(Json(branch_json(&row))),
        None => Err(ApiError::NotFound),
    }
}

// ---------------------------------------------------------------------------
// Clients
// ---------------------------------------------------------------------------

/// `(id, name, created_at, updated_at)`.
type ClientRow = (String, String, DateTime<Utc>, DateTime<Utc>);

fn client_json(row: &ClientRow, users: Vec<Value>) -> Value {
    json!({
        "id": row.0,
        "name": row.1,
        "createdAt": iso(row.2),
        "updatedAt": iso(row.3),
        "users": users,
    })
}

async fn load_client_users(
    tx: &mut Transaction<'static, Postgres>,
    client_id: &str,
) -> Result<Vec<Value>, ApiError> {
    let rows: Vec<(String, String, String, Option<String>, String)> = sqlx::query_as(
        "SELECT id, email, full_name, phone, status FROM client_users \
         WHERE client_id = $1 ORDER BY full_name",
    )
    .bind(client_id)
    .fetch_all(&mut **tx)
    .await?;

    Ok(rows
        .into_iter()
        .map(|(id, email, full_name, phone, status)| {
            json!({
                "id": id,
                "email": email,
                "fullName": full_name,
                "phone": phone,
                "status": status,
            })
        })
        .collect())
}

async fn list_clients(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::ClientsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let rows: Vec<ClientRow> = sqlx::query_as(
        "SELECT id, name, created_at, updated_at FROM clients \
         WHERE deleted_at IS NULL ORDER BY name LIMIT 500",
    )
    .fetch_all(&mut **tx)
    .await?;

    let mut items = Vec::with_capacity(rows.len());
    for row in &rows {
        items.push(client_json(row, load_client_users(tx, &row.0).await?));
    }

    Ok(Json(Value::Array(items)))
}

#[derive(Debug, Deserialize)]
struct CreateClientBody {
    #[serde(default)]
    name: String,
}

async fn create_client(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<CreateClientBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::ClientsManage)?;
    let name = body.name.trim();
    if name.is_empty() {
        return Err(ApiError::BadRequest(
            "Tên khách hàng là bắt buộc.".to_string(),
        ));
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: ClientRow = sqlx::query_as(
        "INSERT INTO clients (name) VALUES ($1) RETURNING id, name, created_at, updated_at",
    )
    .bind(name)
    .fetch_one(&mut **tx)
    .await?;

    Ok(Json(client_json(&row, Vec::new())))
}

#[derive(Debug, Deserialize)]
struct CreateClientUserBody {
    #[serde(default)]
    email: String,
    #[serde(rename = "fullName", default)]
    full_name: String,
    #[serde(default)]
    phone: Option<String>,
}

async fn create_client_user(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(client_id): Path<String>,
    Json(body): Json<CreateClientUserBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::ClientsManage)?;

    let email = body.email.trim().to_lowercase();
    if !email.contains('@') || body.full_name.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "email và fullName là bắt buộc.".to_string(),
        ));
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let exists: Option<String> =
        sqlx::query_scalar("SELECT id FROM clients WHERE id = $1 AND deleted_at IS NULL")
            .bind(&client_id)
            .fetch_optional(&mut **tx)
            .await?;
    if exists.is_none() {
        return Err(ApiError::NotFound);
    }

    let row: (String, String, String, Option<String>, String) = sqlx::query_as(
        "INSERT INTO client_users (client_id, email, full_name, phone) \
         VALUES ($1, $2, $3, $4) RETURNING id, email, full_name, phone, status",
    )
    .bind(&client_id)
    .bind(&email)
    .bind(body.full_name.trim())
    .bind(
        body.phone
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty()),
    )
    .fetch_one(&mut **tx)
    .await
    .map_err(|error| match &error {
        sqlx::Error::Database(database) if database.code().as_deref() == Some("23505") => {
            ApiError::Conflict(format!("Email {email} đã có tài khoản khách."))
        }
        _ => ApiError::Database(error),
    })?;

    Ok(Json(json!({
        "id": row.0,
        "email": row.1,
        "fullName": row.2,
        "phone": row.3,
        "status": row.4,
        "clientId": client_id,
    })))
}

// ---------------------------------------------------------------------------
// AI models
// ---------------------------------------------------------------------------

/// `(id, name, version, type, accuracy, model_path, is_current, trained_at,
/// metadata, created_at, updated_at)`.
#[allow(clippy::type_complexity)]
type AiModelRow = (
    String,
    String,
    String,
    String,
    Option<f64>,
    String,
    bool,
    DateTime<Utc>,
    Option<String>,
    DateTime<Utc>,
    DateTime<Utc>,
);

fn ai_model_json(row: &AiModelRow) -> Value {
    json!({
        "id": row.0,
        "name": row.1,
        "version": row.2,
        "type": row.3,
        "accuracy": row.4,
        "modelPath": row.5,
        "isCurrent": row.6,
        "trainedAt": iso(row.7),
        "metadata": row.8,
        "createdAt": iso(row.9),
        "updatedAt": iso(row.10),
    })
}

const AI_MODEL_SELECT: &str = "id, name, version, \"type\", accuracy::float8, model_path, \
     is_current, trained_at, metadata, created_at, updated_at";

async fn list_ai_models(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    // `/ai/models` yêu cầu TripsRead, `/logistics/ai/models` yêu cầu
    // InventoryRead. Cho qua nếu có một trong hai — đúng người dùng của cả hai
    // portal.
    let allowed = user.require(Permission::TripsRead).is_ok()
        || user.require(Permission::InventoryRead).is_ok();
    if !allowed {
        return Err(ApiError::Forbidden);
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let rows: Vec<AiModelRow> = sqlx::query_as(&format!(
        "SELECT {AI_MODEL_SELECT} FROM ai_models \
         WHERE deleted_at IS NULL AND ($1 = '' OR \"type\" = $1) \
         ORDER BY trained_at DESC",
    ))
    .bind(query.model_type.trim())
    .fetch_all(&mut **tx)
    .await
    .map_err(|_| ApiError::Internal("không đọc được ai_models".to_string()))?;

    Ok(Json(Value::Array(rows.iter().map(ai_model_json).collect())))
}

async fn ai_model_detail(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: Option<AiModelRow> = sqlx::query_as(&format!(
        "SELECT {AI_MODEL_SELECT} FROM ai_models WHERE id = $1 AND deleted_at IS NULL LIMIT 1"
    ))
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    Ok(Json(ai_model_json(&row.ok_or(ApiError::NotFound)?)))
}

#[derive(Debug, Deserialize)]
struct AiModelBody {
    #[serde(default)]
    name: String,
    #[serde(default)]
    version: String,
    #[serde(rename = "type", default)]
    model_type: String,
    #[serde(default)]
    accuracy: Option<f64>,
    #[serde(rename = "modelPath", default)]
    model_path: String,
    #[serde(default)]
    metadata: Option<String>,
    #[serde(rename = "isCurrent", default)]
    is_current: Option<bool>,
}

async fn create_ai_model(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<AiModelBody>,
) -> Result<Json<Value>, ApiError> {
    let allowed = user.require(Permission::TripsDispatch).is_ok()
        || user.require(Permission::InventoryAdjust).is_ok();
    if !allowed {
        return Err(ApiError::Forbidden);
    }

    if body.name.trim().is_empty()
        || body.version.trim().is_empty()
        || body.model_type.trim().is_empty()
        || body.model_path.trim().is_empty()
    {
        return Err(ApiError::BadRequest(
            "name, version, type và modelPath là bắt buộc.".to_string(),
        ));
    }
    if let Some(accuracy) = body.accuracy {
        if !accuracy.is_finite() || !(0.0..=1.0).contains(&accuracy) {
            return Err(ApiError::BadRequest(
                "accuracy phải trong khoảng 0..1.".to_string(),
            ));
        }
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let make_current = body.is_current.unwrap_or(false);
    if make_current {
        // Chỉ một mô hình hiện hành cho mỗi loại.
        sqlx::query(
            "UPDATE ai_models SET is_current = false, updated_at = now() \
             WHERE \"type\" = $1 AND is_current",
        )
        .bind(body.model_type.trim())
        .execute(&mut **tx)
        .await?;
    }

    let row: AiModelRow = sqlx::query_as(&format!(
        "INSERT INTO ai_models (name, version, \"type\", accuracy, model_path, is_current, metadata) \
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING {AI_MODEL_SELECT}"
    ))
    .bind(body.name.trim())
    .bind(body.version.trim())
    .bind(body.model_type.trim())
    .bind(body.accuracy)
    .bind(body.model_path.trim())
    .bind(make_current)
    .bind(body.metadata.as_deref())
    .fetch_one(&mut **tx)
    .await?;

    Ok(Json(ai_model_json(&row)))
}

async fn update_ai_model(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
    Json(body): Json<AiModelBody>,
) -> Result<Json<Value>, ApiError> {
    let allowed = user.require(Permission::TripsDispatch).is_ok()
        || user.require(Permission::InventoryAdjust).is_ok();
    if !allowed {
        return Err(ApiError::Forbidden);
    }

    if let Some(accuracy) = body.accuracy {
        if !accuracy.is_finite() || !(0.0..=1.0).contains(&accuracy) {
            return Err(ApiError::BadRequest(
                "accuracy phải trong khoảng 0..1.".to_string(),
            ));
        }
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let current: Option<(String,)> =
        sqlx::query_as("SELECT \"type\" FROM ai_models WHERE id = $1 AND deleted_at IS NULL")
            .bind(&id)
            .fetch_optional(&mut **tx)
            .await?;
    let (model_type,) = current.ok_or(ApiError::NotFound)?;

    if body.is_current == Some(true) {
        sqlx::query(
            "UPDATE ai_models SET is_current = false, updated_at = now() \
             WHERE \"type\" = $1 AND is_current AND id <> $2",
        )
        .bind(&model_type)
        .bind(&id)
        .execute(&mut **tx)
        .await?;
    }

    let name = Some(body.name.trim()).filter(|v| !v.is_empty());
    let version = Some(body.version.trim()).filter(|v| !v.is_empty());
    let model_path = Some(body.model_path.trim()).filter(|v| !v.is_empty());

    let row: Option<AiModelRow> = sqlx::query_as(&format!(
        "UPDATE ai_models SET name = COALESCE($2, name), version = COALESCE($3, version), \
           model_path = COALESCE($4, model_path), accuracy = COALESCE($5, accuracy), \
           is_current = COALESCE($6, is_current), metadata = COALESCE($7, metadata), \
           updated_at = now() \
         WHERE id = $1 AND deleted_at IS NULL RETURNING {AI_MODEL_SELECT}"
    ))
    .bind(&id)
    .bind(name)
    .bind(version)
    .bind(model_path)
    .bind(body.accuracy)
    .bind(body.is_current)
    .bind(body.metadata.as_deref())
    .fetch_optional(&mut **tx)
    .await?;

    match row {
        Some(row) => Ok(Json(ai_model_json(&row))),
        None => Err(ApiError::NotFound),
    }
}

// ---------------------------------------------------------------------------
// AI feedback
// ---------------------------------------------------------------------------

/// `(id, model_id, resource_type, resource_id, ai_prediction, human_corrected,
/// confidence, is_used_for_train, created_at)`.
#[allow(clippy::type_complexity)]
type FeedbackRow = (
    String,
    String,
    String,
    String,
    String,
    String,
    Option<f64>,
    bool,
    DateTime<Utc>,
);

fn feedback_json(row: &FeedbackRow) -> Value {
    json!({
        "id": row.0,
        "modelId": row.1,
        "resourceType": row.2,
        "resourceId": row.3,
        "aiPrediction": row.4,
        "humanCorrected": row.5,
        "confidence": row.6,
        "isUsedForTrain": row.7,
        "createdAt": iso(row.8),
    })
}

const FEEDBACK_SELECT: &str = "id, model_id, resource_type, resource_id, ai_prediction, \
     human_corrected, confidence::float8, is_used_for_train, created_at";

async fn create_ai_feedback(
    State(state): State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::InventoryAdjust)?;

    let model_id = body
        .get("modelId")
        .and_then(Value::as_str)
        .unwrap_or("demand-v1")
        .to_string();
    let resource_type = body
        .get("resourceType")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let resource_id = body
        .get("resourceId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let prediction = body
        .get("aiPrediction")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let corrected = body
        .get("humanCorrected")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    if resource_type.is_empty() || resource_id.is_empty() {
        return Err(ApiError::BadRequest(
            "resourceType và resourceId là bắt buộc.".to_string(),
        ));
    }
    if prediction.is_empty() || corrected.is_empty() {
        return Err(ApiError::BadRequest(
            "aiPrediction và humanCorrected là bắt buộc.".to_string(),
        ));
    }

    let confidence = body
        .get("confidence")
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite() && (0.0..=1.0).contains(value))
        .unwrap_or(1.0);

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: FeedbackRow = sqlx::query_as(&format!(
        "INSERT INTO ai_feedbacks (model_id, resource_type, resource_id, ai_prediction, \
             human_corrected, confidence) \
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING {FEEDBACK_SELECT}"
    ))
    .bind(&model_id)
    .bind(&resource_type)
    .bind(&resource_id)
    .bind(&prediction)
    .bind(&corrected)
    .bind(confidence)
    .fetch_one(&mut **tx)
    .await?;

    // Đẩy cùng nội dung sang AI Worker. Lưu DB là phần bắt buộc và đã xong;
    // nếu Worker chưa cấu hình hoặc lỗi thì nói rõ `workerSynced: false` thay
    // vì trả `{ok:true}` khiến người vận hành tưởng mô hình đã nhận phản hồi.
    let payload = crate::ai_worker::feedback_payload(&feedback_json(&row));
    let sync = crate::ai_worker::push_feedback(&state.config, &payload).await;

    Ok(Json(json!({
        "ok": true,
        "localId": row.0,
        "workerSynced": sync.synced,
        "workerDetail": sync.detail,
    })))
}

async fn list_ai_feedbacks(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::InventoryRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let used = match query.is_used.as_str() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    };

    let rows: Vec<FeedbackRow> = sqlx::query_as(&format!(
        "SELECT {FEEDBACK_SELECT} FROM ai_feedbacks \
         WHERE ($1 = '' OR model_id = $1) AND ($2::boolean IS NULL OR is_used_for_train = $2) \
         ORDER BY created_at DESC LIMIT 200"
    ))
    .bind(query.model_id.trim())
    .bind(used)
    .fetch_all(&mut **tx)
    .await?;

    Ok(Json(Value::Array(rows.iter().map(feedback_json).collect())))
}

async fn mark_feedback_used(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::InventoryAdjust)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: Option<FeedbackRow> = sqlx::query_as(&format!(
        "UPDATE ai_feedbacks SET is_used_for_train = true, updated_at = now() \
         WHERE id = $1 RETURNING {FEEDBACK_SELECT}"
    ))
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    Ok(Json(feedback_json(&row.ok_or(ApiError::NotFound)?)))
}

// ---------------------------------------------------------------------------
// Xếp hạng tài xế
// ---------------------------------------------------------------------------

/// Tháng `YYYY-MM` → (nhãn, start, end), UTC.
fn month_range(period: &str) -> Result<(String, DateTime<Utc>, DateTime<Utc>), ApiError> {
    let raw = period.trim();
    let now = Utc::now();

    let (year, month) = if raw.is_empty() {
        (
            now.format("%Y").to_string().parse::<i32>().unwrap_or(2026),
            now.format("%m").to_string().parse::<u32>().unwrap_or(12),
        )
    } else {
        let bytes = raw.as_bytes();
        if raw.len() != 7 || bytes[4] != b'-' {
            return Err(ApiError::BadRequest(
                "period phải có dạng YYYY-MM".to_string(),
            ));
        }
        let year = raw[..4]
            .parse::<i32>()
            .map_err(|_| ApiError::BadRequest("period phải có dạng YYYY-MM".to_string()))?;
        let month = raw[5..]
            .parse::<u32>()
            .map_err(|_| ApiError::BadRequest("period phải có dạng YYYY-MM".to_string()))?;
        (year, month)
    };

    if !(1..=12).contains(&month) {
        return Err(ApiError::BadRequest(
            "period phải có dạng YYYY-MM".to_string(),
        ));
    }

    let start = chrono::TimeZone::with_ymd_and_hms(&Utc, year, month, 1, 0, 0, 0)
        .single()
        .ok_or_else(|| ApiError::BadRequest("period không hợp lệ".to_string()))?;
    let (next_year, next_month) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    let end = chrono::TimeZone::with_ymd_and_hms(&Utc, next_year, next_month, 1, 0, 0, 0)
        .single()
        .ok_or_else(|| ApiError::BadRequest("period không hợp lệ".to_string()))?;

    Ok((format!("{year}-{month:02}"), start, end))
}

/// `(driver_id, full_name, status, phone, trips, completed, distance_km)`.
type RankingRow = (String, String, String, Option<String>, i64, i64, f64);

async fn driver_ranking(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let (period, start, end) = month_range(&query.period)?;

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    // Đếm chuyến hoàn thành + tổng quãng đường trong tháng. Không bịa điểm
    // số; tài xế không có chuyến vẫn xuất hiện với 0 để bảng xếp hạng đủ người.
    let rows: Vec<RankingRow> = sqlx::query_as(
        "SELECT d.id, d.full_name, d.status, u.phone, \
                count(t.id)::int8 AS trips, \
                count(t.id) FILTER (WHERE t.status = 'COMPLETED')::int8 AS completed, \
                COALESCE(sum(t.actual_distance_km) FILTER (WHERE t.status = 'COMPLETED'), 0)::float8 \
         FROM drivers d \
         LEFT JOIN tenant_users u ON u.id = d.user_id \
         LEFT JOIN trips t ON t.driver_id = d.id \
              AND COALESCE(t.departure_time, t.created_at) >= $1 \
              AND COALESCE(t.departure_time, t.created_at) < $2 \
         GROUP BY d.id, u.phone \
         ORDER BY completed DESC, trips DESC, d.full_name ASC",
    )
    .bind(start)
    .bind(end)
    .fetch_all(&mut **tx)
    .await?;

    let items: Vec<Value> = rows
        .into_iter()
        .enumerate()
        .map(
            |(index, (id, name, status, phone, trips, completed, distance))| {
                json!({
                    "rank": index + 1,
                    "driverId": id,
                    "driverName": name,
                    "phone": phone,
                    "status": status,
                    "trips": trips,
                    "completedTrips": completed,
                    "distanceKm": distance,
                    "period": period,
                })
            },
        )
        .collect();

    Ok(Json(Value::Array(items)))
}

// ---------------------------------------------------------------------------
// Routing job
// ---------------------------------------------------------------------------

/// `(id, status, payload, result, created_at, completed_at)`.
type RoutingJobRow = (
    String,
    String,
    Option<String>,
    Option<String>,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
);

fn routing_job_json(row: &RoutingJobRow) -> Value {
    json!({
        "id": row.0,
        "status": row.1,
        "payload": row.2,
        "result": row.3,
        "createdAt": iso(row.4),
        "completedAt": opt_iso(row.5),
    })
}

/// Greedy nearest-neighbour theo toạ độ thật của điểm dừng; không gọi model.
/// Trả `None` khi thiếu toạ độ — không bịa vị trí.
fn greedy_route(points: &[(String, Option<f64>, Option<f64>)]) -> Option<Vec<(String, f64)>> {
    if points.is_empty() {
        return Some(Vec::new());
    }
    if points
        .iter()
        .any(|(_, lat, lng)| lat.is_none() || lng.is_none())
    {
        return None;
    }

    let mut remaining: Vec<usize> = (0..points.len()).collect();
    let mut ordered = Vec::with_capacity(points.len());
    let mut current = (points[0].1.unwrap_or(0.0), points[0].2.unwrap_or(0.0));
    let mut total = 0.0;

    while !remaining.is_empty() {
        let (best_position, best_distance) = remaining
            .iter()
            .enumerate()
            .map(|(position, index)| {
                let lat = points[*index].1.unwrap_or(0.0);
                let lng = points[*index].2.unwrap_or(0.0);
                (position, haversine_km(current, (lat, lng)))
            })
            .min_by(|left, right| left.1.total_cmp(&right.1))?;

        let index = remaining.remove(best_position);
        let point = &points[index];
        total += best_distance;
        current = (point.1.unwrap_or(0.0), point.2.unwrap_or(0.0));
        ordered.push((point.0.clone(), round3(best_distance)));
    }

    let _ = total;
    Some(ordered)
}

fn haversine_km(from: (f64, f64), to: (f64, f64)) -> f64 {
    const EARTH_RADIUS_KM: f64 = 6371.0;
    let lat1 = from.0.to_radians();
    let lat2 = to.0.to_radians();
    let dlat = (to.0 - from.0).to_radians();
    let dlng = (to.1 - from.1).to_radians();
    let a = (dlat / 2.0).sin().powi(2) + lat1.cos() * lat2.cos() * (dlng / 2.0).sin().powi(2);
    2.0 * EARTH_RADIUS_KM * a.sqrt().asin()
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

#[derive(Debug, Deserialize)]
struct OptimizeBody {
    #[serde(rename = "tripId", default)]
    trip_id: String,
}

async fn create_routing_job(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<OptimizeBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsDispatch)?;
    if body.trip_id.trim().is_empty() {
        return Err(ApiError::BadRequest("tripId là bắt buộc.".to_string()));
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let exists: Option<String> = sqlx::query_scalar("SELECT id FROM trips WHERE id = $1")
        .bind(body.trip_id.trim())
        .fetch_optional(&mut **tx)
        .await?;
    if exists.is_none() {
        return Err(ApiError::NotFound);
    }

    let payload = json!({ "tripId": body.trip_id.trim() }).to_string();
    let row: RoutingJobRow = sqlx::query_as(
        "INSERT INTO route_optimization_jobs (status, payload) VALUES ('PENDING', $1) \
         RETURNING id, status, payload, result, created_at, completed_at",
    )
    .bind(&payload)
    .fetch_one(&mut **tx)
    .await?;

    Ok(Json(routing_job_json(&row)))
}

async fn routing_job(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(job_id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: Option<RoutingJobRow> = sqlx::query_as(
        "SELECT id, status, payload, result, created_at, completed_at \
         FROM route_optimization_jobs WHERE id = $1 LIMIT 1",
    )
    .bind(&job_id)
    .fetch_optional(&mut **tx)
    .await?;

    Ok(Json(routing_job_json(&row.ok_or(ApiError::NotFound)?)))
}

async fn apply_routing_job(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(job_id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsDispatch)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let job: Option<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT status, payload, result FROM route_optimization_jobs WHERE id = $1 LIMIT 1",
    )
    .bind(&job_id)
    .fetch_optional(&mut **tx)
    .await?;
    let (status, payload, _) = job.ok_or(ApiError::NotFound)?;
    if status != "COMPLETED" {
        return Err(ApiError::BadRequest(format!(
            "Job đang ở trạng thái {status}, chưa áp dụng được."
        )));
    }

    let trip_id = Some(payload.trim())
        .filter(|raw| !raw.is_empty())
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .and_then(|value| {
            value
                .get("tripId")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .ok_or_else(|| ApiError::BadRequest("Job thiếu tripId.".to_string()))?;

    // Đọc điểm dừng thật của chuyến, xếp lại theo khoảng cách, rồi cập nhật
    // `sequence` trong cùng transaction.
    let stops: Vec<(String, Option<f64>, Option<f64>)> = sqlx::query_as(
        "SELECT s.id, ST_Y(s.location::geometry)::float8, ST_X(s.location::geometry)::float8 \
         FROM trip_stops s WHERE s.trip_id = $1",
    )
    .bind(&trip_id)
    .fetch_all(&mut **tx)
    .await?;

    let ordered = greedy_route(&stops).ok_or_else(|| {
        ApiError::BadRequest("Điểm dừng thiếu toạ độ, không xếp tuyến được.".to_string())
    })?;

    for (index, (stop_id, _distance)) in ordered.iter().enumerate() {
        sqlx::query("UPDATE trip_stops SET sequence = $2, updated_at = now() WHERE id = $1")
            .bind(stop_id)
            .bind(index as i32 + 1)
            .execute(&mut **tx)
            .await?;
    }

    sqlx::query("UPDATE trips SET ai_optimized = true, updated_at = now() WHERE id = $1")
        .bind(&trip_id)
        .execute(&mut **tx)
        .await?;

    Ok(Json(json!({
        "ok": true,
        "tripId": trip_id,
        "stops": ordered.iter().map(|(id, km)| json!({ "stopId": id, "legKm": km })).collect::<Vec<_>>(),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn month_range_defaults_to_current_month() {
        let (label, start, end) = month_range("").expect("period");
        assert_eq!(label.len(), 7);
        assert!(end > start);
    }

    #[test]
    fn month_range_rejects_bad_formats() {
        for period in ["2026-13", "2026-1", "26-01", "2026/01", "abc"] {
            assert!(month_range(period).is_err(), "phải từ chối: {period}");
        }
    }

    #[test]
    fn month_range_handles_december_rollover() {
        let (label, start, end) = month_range("2026-12").expect("period");
        assert_eq!(label, "2026-12");
        assert_eq!(start.format("%Y-%m-%d").to_string(), "2026-12-01");
        assert_eq!(end.format("%Y-%m-%d").to_string(), "2027-01-01");
    }

    #[test]
    fn greedy_route_needs_coordinates() {
        let points = vec![
            ("a".to_string(), None, Some(106.7)),
            ("b".to_string(), Some(10.8), Some(106.7)),
        ];
        assert!(greedy_route(&points).is_none());
    }

    #[test]
    fn greedy_route_orders_by_distance() {
        // Ba điểm trên một đường thẳng: 0 → 1 → 10 (độ). Bắt đầu từ điểm 0,
        // thứ tự tối ưu phải là gần nhất trước.
        let points = vec![
            ("far".to_string(), Some(0.0), Some(10.0)),
            ("near".to_string(), Some(0.0), Some(1.0)),
            ("mid".to_string(), Some(0.0), Some(5.0)),
        ];
        let ordered = greedy_route(&points).expect("route");
        assert_eq!(ordered.len(), 3);
        // Điểm đầu tiên là điểm xuất phát, sau đó gần nhất.
        assert_eq!(ordered[0].0, "far");
        assert_eq!(ordered[1].0, "mid");
        assert_eq!(ordered[2].0, "near");
    }

    #[test]
    fn empty_route_is_fine() {
        assert_eq!(greedy_route(&[]).expect("route").len(), 0);
    }

    #[test]
    fn haversine_is_plausible() {
        // TP.HCM → Hà Nội xấp xỉ 1.140 km đường chim bay.
        let distance = haversine_km((10.7769, 106.7009), (21.0278, 105.8342));
        assert!((1_050.0..=1_250.0).contains(&distance), "km = {distance}");
    }
}
