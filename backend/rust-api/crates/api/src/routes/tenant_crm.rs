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

use axum::{
    extract::{Path, Query, State},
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
    routes::{
        audit::{self, Entry},
        net::ClientIp,
        support::{camelize, guard, iso, opt_iso, tx_of},
    },
    state::AppState,
};

use chrono::Utc;
use infra::{DbTime, TenantTx};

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
    "GET /api/v1/logistics/routing/jobs",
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
        .route("/logistics/routing/jobs", get(list_routing_jobs))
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

#[allow(clippy::type_complexity)]
type BranchRow = (Value, Option<Value>);

fn branch_json(row: &BranchRow) -> Value {
    camelize(row.0.clone())
}

const BRANCH_SELECT: &str = r#"to_jsonb(b) AS branch_json,
     (SELECT (to_jsonb(u) - 'password_hash' - 'reset_token' - 'reset_token_expiry')
      FROM tenant_users u WHERE u.id = b.manager_id) AS manager_json
     FROM branches b"#;

async fn fetch_branch(
    tx: &mut Transaction<'static, Postgres>,
    id: &str,
) -> Result<Option<BranchRow>, ApiError> {
    sqlx::query_as::<_, BranchRow>(&format!(
        "SELECT {BRANCH_SELECT} WHERE b.id = $1 AND b.deleted_at IS NULL LIMIT 1"
    ))
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::Database)
}

async fn list_branches(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::WarehousesManage)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let rows: Vec<BranchRow> = sqlx::query_as(&format!(
        "SELECT {BRANCH_SELECT} WHERE b.deleted_at IS NULL ORDER BY b.name ASC"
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
        "SELECT {BRANCH_SELECT} WHERE b.id = $1 AND b.deleted_at IS NULL LIMIT 1"
    ))
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    let row = row.ok_or(ApiError::NotFound)?;

    let mut value = branch_json(&row);
    if let Some(object) = value.as_object_mut() {
        object.insert(
            "manager".to_string(),
            row.1.clone().map_or(Value::Null, camelize),
        );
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
    ip: ClientIp,
    Json(body): Json<BranchBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["oms", "wms"])?;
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

    let (new_id,): (String,) = sqlx::query_as(
        "INSERT INTO branches (code, name, \"type\", address, manager_id, status, id, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, gen_random_uuid(), now()) RETURNING id",
    )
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

    let row = fetch_branch(tx, &new_id).await?.ok_or(ApiError::NotFound)?;
    audit::record(
        tx,
        Entry::new(&user, &ip, "BRANCH_CREATED", "Branch")
            .with_resource(&new_id)
            .with_new(branch_json(&row)),
    )
    .await?;
    Ok(Json(branch_json(&row)))
}

async fn update_branch(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<BranchBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["oms", "wms"])?;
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

    let before = fetch_branch(tx, &id).await?.ok_or(ApiError::NotFound)?;
    let row: Option<(String,)> = sqlx::query_as(
        "UPDATE branches SET code = COALESCE($2, code), name = COALESCE($3, name), \
           \"type\" = COALESCE($4, \"type\"), address = COALESCE($5, address), \
           manager_id = COALESCE($6, manager_id), status = COALESCE($7, status), \
           updated_at = now() \
         WHERE id = $1 AND deleted_at IS NULL RETURNING id",
    )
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

    if row.is_none() {
        return Err(ApiError::NotFound);
    }
    let row = fetch_branch(tx, &id).await?.ok_or(ApiError::NotFound)?;
    audit::record(
        tx,
        Entry::new(&user, &ip, "BRANCH_UPDATED", "Branch")
            .with_resource(&id)
            .with_old(branch_json(&before))
            .with_new(branch_json(&row)),
    )
    .await?;
    Ok(Json(branch_json(&row)))
}

async fn remove_branch(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["oms", "wms"])?;
    user.require(Permission::WarehousesManage)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row = fetch_branch(tx, &id).await?.ok_or(ApiError::NotFound)?;
    sqlx::query(
        "UPDATE branches SET status = 'INACTIVE', deleted_at = now(), updated_at = now() \
         WHERE id = $1 AND deleted_at IS NULL",
    )
    .bind(&id)
    .execute(&mut **tx)
    .await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "BRANCH_DELETED", "Branch")
            .with_resource(&id)
            .with_old(branch_json(&row))
            .with_new(json!({ "status": "INACTIVE", "deleted": true })),
    )
    .await?;

    Ok(Json(branch_json(&row)))
}

type ClientRow = (
    String,
    String,
    DbTime,
    DbTime,
    String,
    String,
    Option<DbTime>,
);

fn client_json(row: &ClientRow, users: Vec<Value>) -> Value {
    json!({
        "id": row.0,
        "name": row.1,
        "createdAt": iso(row.2),
        "updatedAt": iso(row.3),

        "tenantId": row.4,
        "status": row.5,
        "deletedAt": opt_iso(row.6),
        "users": users,
    })
}

type ClientUserRow = (
    String,
    String,
    String,
    Option<String>,
    String,
    String,
    String,
    DbTime,
);

async fn load_client_users(
    tx: &mut Transaction<'static, Postgres>,
    client_id: &str,
) -> Result<Vec<Value>, ApiError> {
    let rows: Vec<ClientUserRow> = sqlx::query_as(
        "SELECT id, email, full_name, phone, status, client_id, tenant_id, created_at \
         FROM client_users WHERE client_id = $1 ORDER BY full_name",
    )
    .bind(client_id)
    .fetch_all(&mut **tx)
    .await?;

    Ok(rows
        .into_iter()
        .map(
            |(id, email, full_name, phone, status, client_id, tenant_id, created_at)| {
                json!({
                    "id": id,
                    "email": email,
                    "fullName": full_name,
                    "phone": phone,
                    "status": status,
                    "clientId": client_id,
                    "tenantId": tenant_id,
                    "createdAt": iso(created_at),
                })
            },
        )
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
        "SELECT id, name, created_at, updated_at, tenant_id, status, deleted_at \
         FROM clients WHERE deleted_at IS NULL ORDER BY name LIMIT 500",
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
    ip: ClientIp,
    Json(body): Json<CreateClientBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("oms")?;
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
        "INSERT INTO clients (name, id, updated_at) VALUES ($1, gen_random_uuid(), now()) \
         RETURNING id, name, created_at, updated_at, tenant_id, status, deleted_at",
    )
    .bind(name)
    .fetch_one(&mut **tx)
    .await?;

    let value = client_json(&row, Vec::new());
    audit::record(
        tx,
        Entry::new(&user, &ip, "CLIENT_CREATED", "Client")
            .with_resource(&row.0)
            .with_new(value.clone()),
    )
    .await?;

    Ok(Json(value))
}

#[derive(Debug, Deserialize)]
struct CreateClientUserBody {
    #[serde(default)]
    email: String,
    #[serde(rename = "fullName", default)]
    full_name: String,
    #[serde(default)]
    phone: Option<String>,
    #[serde(default)]
    password: Option<String>,
}

async fn create_client_user(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(client_id): Path<String>,
    Json(body): Json<CreateClientUserBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("oms")?;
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
        "INSERT INTO client_users (client_id, email, full_name, phone, id, updated_at) \
         VALUES ($1, $2, $3, $4, gen_random_uuid(), now()) RETURNING id, email, full_name, phone, status",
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

    let plain = body
        .password
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let temporary = plain
        .is_none()
        .then(crate::routes::tenant_iam::temporary_password);
    let secret = plain
        .or_else(|| temporary.clone())
        .unwrap_or_else(crate::routes::tenant_iam::temporary_password);
    let hash = crate::routes::auth::hash_password(secret).await?;

    let tenant_user: (String,) = sqlx::query_as(
        "INSERT INTO tenant_users (email, password_hash, full_name, phone, id, updated_at) \
         VALUES ($1, $2, $3, $4, gen_random_uuid(), now()) \
         ON CONFLICT (\"tenant_id\", email) DO UPDATE \
           SET password_hash = $2, full_name = $3, phone = $4, status = 'ACTIVE', updated_at = now() \
         RETURNING id",
    )
    .bind(&email)
    .bind(&hash)
    .bind(body.full_name.trim())
    .bind(
        body.phone
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty()),
    )
    .fetch_one(&mut **tx)
    .await?;

    let role_id: Option<String> =
        sqlx::query_scalar("SELECT id FROM custom_roles WHERE name = 'CUSTOMER_CLIENT' LIMIT 1")
            .fetch_optional(&mut **tx)
            .await?;
    if let Some(role_id) = role_id {
        sqlx::query(
            "INSERT INTO user_roles (user_id, role_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        )
        .bind(&tenant_user.0)
        .bind(&role_id)
        .execute(&mut **tx)
        .await?;
    }

    audit::record(
        tx,
        Entry::new(&user, &ip, "CLIENT_USER_CREATED", "ClientUser")
            .with_resource(&row.0)
            .with_new(json!({
                "clientId": &client_id,
                "email": &row.1,
                "fullName": &row.2,
                "phone": &row.3,
                "status": &row.4,
                "tenantUserId": &tenant_user.0,
            })),
    )
    .await?;

    let mut value = json!({
        "id": row.0,
        "email": row.1,
        "fullName": row.2,
        "phone": row.3,
        "status": row.4,
        "clientId": client_id,
    });
    if let (Some(password), Some(object)) = (temporary, value.as_object_mut()) {
        object.insert("temporaryPassword".to_string(), Value::String(password));
    }

    Ok(Json(value))
}

#[allow(clippy::type_complexity)]
type AiModelRow = (
    String,
    String,
    String,
    String,
    Option<f64>,
    String,
    bool,
    DbTime,
    Option<String>,
    DbTime,
    DbTime,
    String,
    Option<DbTime>,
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

        "tenantId": row.11,
        "deletedAt": opt_iso(row.12),
    })
}

const AI_MODEL_SELECT: &str = "id, name, version, \"type\", accuracy::float8, model_path, \
     is_current, trained_at, metadata, created_at, updated_at, tenant_id, deleted_at";

async fn list_ai_models(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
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
    ip: ClientIp,
    Json(body): Json<AiModelBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["tms", "wms"])?;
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
        sqlx::query(
            "UPDATE ai_models SET is_current = false, updated_at = now() \
             WHERE \"type\" = $1 AND is_current",
        )
        .bind(body.model_type.trim())
        .execute(&mut **tx)
        .await?;
    }

    let row: AiModelRow = sqlx::query_as(&format!(
        "INSERT INTO ai_models (name, version, \"type\", accuracy, model_path, is_current, metadata, id, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, gen_random_uuid(), now()) RETURNING {AI_MODEL_SELECT}"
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

    let value = ai_model_json(&row);
    audit::record(
        tx,
        Entry::new(&user, &ip, "AI_MODEL_CREATED", "AiModel")
            .with_resource(&row.0)
            .with_new(value.clone()),
    )
    .await?;

    Ok(Json(value))
}

async fn update_ai_model(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<AiModelBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["tms", "wms"])?;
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

    let before: Option<AiModelRow> = sqlx::query_as(&format!(
        "SELECT {AI_MODEL_SELECT} FROM ai_models WHERE id = $1 AND deleted_at IS NULL LIMIT 1"
    ))
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;
    let before = before.ok_or(ApiError::NotFound)?;
    let model_type = before.3.clone();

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
        Some(row) => {
            audit::record(
                tx,
                Entry::new(&user, &ip, "AI_MODEL_UPDATED", "AiModel")
                    .with_resource(&id)
                    .with_old(ai_model_json(&before))
                    .with_new(ai_model_json(&row)),
            )
            .await?;
            Ok(Json(ai_model_json(&row)))
        }
        None => Err(ApiError::NotFound),
    }
}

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
    DbTime,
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
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["wms", "tms"])?;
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
             human_corrected, confidence, id, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, gen_random_uuid(), now()) RETURNING {FEEDBACK_SELECT}"
    ))
    .bind(&model_id)
    .bind(&resource_type)
    .bind(&resource_id)
    .bind(&prediction)
    .bind(&corrected)
    .bind(confidence)
    .fetch_one(&mut **tx)
    .await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "AI_FEEDBACK_CREATED", "AiFeedback")
            .with_resource(&row.0)
            .with_new(feedback_json(&row)),
    )
    .await?;

    Ok(Json(json!({
        "ok": true,
        "localId": row.0,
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
         ORDER BY created_at DESC"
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
    ip: ClientIp,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["wms", "tms"])?;
    user.require(Permission::InventoryAdjust)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let before: Option<FeedbackRow> = sqlx::query_as(&format!(
        "SELECT {FEEDBACK_SELECT} FROM ai_feedbacks WHERE id = $1 LIMIT 1"
    ))
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;
    let before = before.ok_or(ApiError::NotFound)?;

    let row: Option<FeedbackRow> = sqlx::query_as(&format!(
        "UPDATE ai_feedbacks SET is_used_for_train = true, updated_at = now() \
         WHERE id = $1 RETURNING {FEEDBACK_SELECT}"
    ))
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    let row = row.ok_or(ApiError::NotFound)?;
    audit::record(
        tx,
        Entry::new(&user, &ip, "AI_FEEDBACK_USED", "AiFeedback")
            .with_resource(&id)
            .with_old(feedback_json(&before))
            .with_new(feedback_json(&row)),
    )
    .await?;

    Ok(Json(feedback_json(&row)))
}

fn month_range(period: &str) -> Result<(String, DbTime, DbTime), ApiError> {
    let raw = period.trim();
    let now = DbTime::now();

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

    Ok((
        format!("{year}-{month:02}"),
        DbTime::from(start),
        DbTime::from(end),
    ))
}

#[allow(clippy::type_complexity)]
type RankingRow = (
    String,
    String,
    String,
    Option<String>,
    i64,
    i64,
    f64,
    i64,
    f64,
    i64,
    i64,
    i64,
);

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

    let rows: Vec<RankingRow> = sqlx::query_as(
        "SELECT d.id, COALESCE(u.full_name, ''), d.status, u.phone, \
                COALESCE(t.trips, 0)::int8 AS trips, \
                COALESCE(t.completed, 0)::int8 AS completed, \
                COALESCE(t.distance, 0)::float8 AS distance, \
                COALESCE(dl.orders, 0)::int8 AS orders, \
                COALESCE(fe.fuel_cost, 0)::float8 AS fuel_cost, \
                COALESCE(dl.on_time, 0)::int8 AS on_time, \
                COALESCE(dl.on_time_total, 0)::int8 AS on_time_total, \
                COALESCE(fi.incidents, 0)::int8 AS incidents \
         FROM drivers d \
         LEFT JOIN tenant_users u ON u.id = d.user_id \
         LEFT JOIN ( \
           SELECT t.driver_id, \
                  count(*) AS trips, \
                  count(*) FILTER (WHERE t.status = 'COMPLETED') AS completed, \
                  sum(COALESCE(t.actual_distance_km, t.estimated_distance_km, 0)) AS distance \
           FROM trips t \
           WHERE COALESCE(t.departure_time, t.created_at) >= $1 \
             AND COALESCE(t.departure_time, t.created_at) < $2 \
           GROUP BY t.driver_id \
         ) t ON t.driver_id = d.id \
         LEFT JOIN ( \
           SELECT tr.driver_id, \
                  count(*) AS orders, \
                  count(*) FILTER ( \
                    WHERE de.status = 'DELIVERED' AND ts.planned_eta IS NOT NULL \
                      AND de.updated_at <= ts.planned_eta \
                  ) AS on_time, \
                  count(*) FILTER (WHERE ts.planned_eta IS NOT NULL) AS on_time_total \
           FROM deliveries de \
           JOIN trips tr ON tr.id = de.trip_id \
           LEFT JOIN trip_stops ts ON ts.trip_id = de.trip_id AND ts.order_id = de.order_id \
           WHERE de.deleted_at IS NULL \
             AND COALESCE(tr.departure_time, tr.created_at) >= $1 \
             AND COALESCE(tr.departure_time, tr.created_at) < $2 \
           GROUP BY tr.driver_id \
         ) dl ON dl.driver_id = d.id \
         LEFT JOIN ( \
           SELECT e.driver_id, sum(e.amount) AS fuel_cost \
           FROM driver_expenses e \
           JOIN trips tr ON tr.id = e.trip_id \
           WHERE e.category = 'FUEL' \
             AND COALESCE(tr.departure_time, tr.created_at) >= $1 \
             AND COALESCE(tr.departure_time, tr.created_at) < $2 \
           GROUP BY e.driver_id \
         ) fe ON fe.driver_id = d.id \
         LEFT JOIN ( \
           SELECT e.driver_id, count(*) AS incidents \
           FROM driver_expenses e \
           WHERE e.category = 'FINE' AND e.created_at >= $1 AND e.created_at < $2 \
           GROUP BY e.driver_id \
         ) fi ON fi.driver_id = d.id \
         ORDER BY trips DESC, distance DESC, d.created_at DESC",
    )
    .bind(start)
    .bind(end)
    .fetch_all(&mut **tx)
    .await?;

    let items: Vec<Value> = rows
        .into_iter()
        .map(
            |(
                id,
                name,
                status,
                phone,
                trips,
                completed,
                distance,
                orders,
                fuel_cost,
                on_time,
                on_time_total,
                incidents,
            )| {
                let on_time_rate = if on_time_total > 0 {
                    ((on_time as f64 / on_time_total as f64) * 100.0).round() as i64
                } else {
                    0
                };
                let rounded_distance = (distance * 100.0).round() / 100.0;
                json!({
                    "driverId": id,
                    "driverName": name,
                    "status": status,
                    "phone": phone.unwrap_or_default(),
                    "month": period,
                    "trips": trips,
                    "completed": completed,
                    "orders": orders,
                    "distanceKm": rounded_distance,
                    "fuelCost": fuel_cost,
                    "onTimeRate": on_time_rate,
                    "incidents": incidents,
                })
            },
        )
        .collect();

    Ok(Json(Value::Array(items)))
}

type RoutingJobRow = (
    String,
    String,
    Option<String>,
    Option<String>,
    DbTime,
    Option<DbTime>,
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

#[derive(Debug, Deserialize, Default)]
struct OptimizeBody {
    #[serde(rename = "tripId", default)]
    trip_id: Option<String>,
    #[serde(rename = "orderIds", default)]
    order_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RoutingPlan {
    trip_id: Option<String>,
    order_ids: Vec<String>,
}

fn normalise_ids(raw: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    raw.iter()
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .filter(|value| seen.insert(value.to_string()))
        .map(str::to_string)
        .collect()
}

fn parse_routing_plan(raw: &str) -> Result<RoutingPlan, ApiError> {
    let value: Value = serde_json::from_str(raw.trim())
        .map_err(|_| ApiError::BadRequest("Job có payload không phải JSON hợp lệ.".to_string()))?;

    let trip_id = value
        .get("tripId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);

    let order_ids = value
        .get("orderIds")
        .and_then(Value::as_array)
        .map(|items| {
            let raw_ids: Vec<String> = items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect();
            normalise_ids(&raw_ids)
        })
        .unwrap_or_default();

    if trip_id.is_none() && order_ids.is_empty() {
        return Err(ApiError::BadRequest(
            "Job thiếu tripId và orderIds.".to_string(),
        ));
    }

    Ok(RoutingPlan { trip_id, order_ids })
}

type StopPoint = (String, Option<f64>, Option<f64>);

async fn trip_stop_points(
    tx: &mut Transaction<'static, Postgres>,
    trip_id: &str,
) -> Result<Vec<StopPoint>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT s.id, o.lat::float8, o.lng::float8 \
         FROM trip_stops s LEFT JOIN orders o ON o.id = s.order_id \
         WHERE s.trip_id = $1 ORDER BY s.sequence ASC",
    )
    .bind(trip_id)
    .fetch_all(&mut **tx)
    .await?)
}

async fn order_points_from_db(
    tx: &mut Transaction<'static, Postgres>,
    order_ids: &[String],
) -> Result<Vec<StopPoint>, ApiError> {
    let rows: Vec<StopPoint> = sqlx::query_as(
        "SELECT id, lat::float8, lng::float8 FROM orders WHERE id = ANY($1) AND deleted_at IS NULL",
    )
    .bind(order_ids.to_vec())
    .fetch_all(&mut **tx)
    .await?;

    let mut points = Vec::with_capacity(order_ids.len());
    let mut missing = Vec::new();
    let mut without_coords = Vec::new();
    for id in order_ids {
        match rows.iter().find(|(row_id, _, _)| row_id == id) {
            None => missing.push(id.clone()),
            Some((_, lat, lng)) => {
                if lat.is_none() || lng.is_none() {
                    without_coords.push(id.clone());
                }
                points.push((id.clone(), *lat, *lng));
            }
        }
    }

    if !missing.is_empty() {
        return Err(ApiError::BadRequest(format!(
            "Đơn không tồn tại trong tenant này: {}.",
            missing.join(", ")
        )));
    }
    if points.len() == without_coords.len() {
        return Err(ApiError::BadRequest(format!(
            "Các đơn sau thiếu toạ độ giao hàng (lat/lng): {}. Cập nhật toạ độ trước khi tối ưu.",
            without_coords.join(", ")
        )));
    }

    Ok(points)
}

fn order_points(points: &[StopPoint]) -> Option<Vec<(String, f64)>> {
    let located: Vec<StopPoint> = points
        .iter()
        .filter(|(_, lat, lng)| lat.is_some() && lng.is_some())
        .cloned()
        .collect();
    if located.is_empty() {
        return None;
    }

    let ordered = greedy_route(&located)?;
    let mut legs = ordered.into_iter();
    Some(
        points
            .iter()
            .map(|(id, lat, lng)| {
                if lat.is_some() && lng.is_some() {
                    legs.next().unwrap_or_else(|| (id.clone(), 0.0))
                } else {
                    (id.clone(), 0.0)
                }
            })
            .collect(),
    )
}

async fn optimize_trip(
    tx: &mut Transaction<'static, Postgres>,
    trip_id: &str,
) -> Result<Option<Value>, ApiError> {
    let stops = trip_stop_points(tx, trip_id).await?;
    if stops.is_empty() {
        return Ok(None);
    }

    let ordered = order_points(&stops).ok_or_else(|| {
        ApiError::BadRequest(format!(
            "Chuyến {trip_id} thiếu toạ độ (orders.lat/lng), không xếp tuyến được."
        ))
    })?;

    for (index, (stop_id, _)) in ordered.iter().enumerate() {
        sqlx::query("UPDATE trip_stops SET sequence = $2, updated_at = now() WHERE id = $1")
            .bind(stop_id)
            .bind(-(index as i32) - 1)
            .execute(&mut **tx)
            .await?;
    }
    for (index, (stop_id, _)) in ordered.iter().enumerate() {
        sqlx::query("UPDATE trip_stops SET sequence = $2, updated_at = now() WHERE id = $1")
            .bind(stop_id)
            .bind(index as i32 + 1)
            .execute(&mut **tx)
            .await?;
    }

    sqlx::query("UPDATE trips SET ai_optimized = true, updated_at = now() WHERE id = $1")
        .bind(trip_id)
        .execute(&mut **tx)
        .await?;

    Ok(Some(json!({
        "tripId": trip_id,
        "stops": ordered.iter()
            .map(|(id, km)| json!({ "stopId": id, "legKm": km }))
            .collect::<Vec<_>>(),
    })))
}

async fn apply_plan(
    tx: &mut Transaction<'static, Postgres>,
    plan: &RoutingPlan,
) -> Result<Vec<Value>, ApiError> {
    let mut trip_ids: Vec<String> = Vec::new();

    match &plan.trip_id {
        Some(trip_id) => {
            let exists: Option<String> = sqlx::query_scalar("SELECT id FROM trips WHERE id = $1")
                .bind(trip_id)
                .fetch_optional(&mut **tx)
                .await?;
            if exists.is_none() {
                return Err(ApiError::NotFound);
            }
            trip_ids.push(trip_id.clone());
        }
        None => {
            let existing: Vec<(String, String)> = sqlx::query_as(
                "SELECT DISTINCT s.trip_id, s.order_id FROM trip_stops s \
                 WHERE s.order_id = ANY($1)",
            )
            .bind(plan.order_ids.clone())
            .fetch_all(&mut **tx)
            .await?;

            for (trip_id, _) in &existing {
                if !trip_ids.contains(trip_id) {
                    trip_ids.push(trip_id.clone());
                }
            }

            let unassigned: Vec<String> = plan
                .order_ids
                .iter()
                .filter(|order_id| !existing.iter().any(|(_, placed)| placed == *order_id))
                .cloned()
                .collect();
            if !unassigned.is_empty() {
                trip_ids.push(create_route_trip(tx, &unassigned).await?);
            }
        }
    }

    let mut applied: Vec<Value> = Vec::with_capacity(trip_ids.len());
    for trip_id in &trip_ids {
        if let Some(entry) = optimize_trip(tx, trip_id).await? {
            applied.push(entry);
        }
    }
    Ok(applied)
}

async fn create_routing_job(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<OptimizeBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("tms")?;
    user.require(Permission::TripsDispatch)?;

    let plan = RoutingPlan {
        trip_id: body
            .trip_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string),
        order_ids: normalise_ids(&body.order_ids),
    };
    if plan.trip_id.is_none() && plan.order_ids.is_empty() {
        return Err(ApiError::BadRequest(
            "Cần tripId hoặc orderIds để tối ưu tuyến.".to_string(),
        ));
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    if plan.trip_id.is_none() {
        order_points_from_db(tx, &plan.order_ids).await?;
    }

    let applied = apply_plan(tx, &plan).await?;
    if applied.is_empty() {
        return Err(ApiError::BadRequest(
            "Không có điểm dừng nào để tối ưu.".to_string(),
        ));
    }

    let routes: Vec<Value> = applied
        .iter()
        .map(|entry| {
            json!({
                "tripId": entry["tripId"],
                "route": entry["stops"],
            })
        })
        .collect();
    let result = json!({ "tripId": plan.trip_id, "routes": routes }).to_string();
    let payload = json!({
        "tripId": plan.trip_id,
        "orderIds": plan.order_ids,
    })
    .to_string();

    let row: RoutingJobRow = sqlx::query_as(
        "INSERT INTO route_optimization_jobs (status, payload, result, completed_at, id, updated_at) \
         VALUES ('COMPLETED', $1, $2, now(), gen_random_uuid(), now()) \
         RETURNING id, status, payload, result, created_at, completed_at",
    )
    .bind(&payload)
    .bind(&result)
    .fetch_one(&mut **tx)
    .await?;

    let first = &applied[0];

    audit::record(
        tx,
        Entry::new(&user, &ip, "ROUTING_JOB_CREATED", "RoutingJob")
            .with_resource(&row.0)
            .with_new(json!({
                "tripId": &plan.trip_id,
                "orderIds": &plan.order_ids,
                "status": &row.1,
                "routes": applied.len(),
                "resultTripId": first["tripId"],
            })),
    )
    .await?;

    Ok(Json(json!({
        "id": row.0,
        "jobId": row.0,
        "status": row.1,
        "payload": row.2,
        "result": row.3,
        "createdAt": iso(row.4),
        "completedAt": opt_iso(row.5),
        "tripId": first["tripId"],
        "stops": first["stops"],
        "routes": applied,
    })))
}

/// Lịch sử lần tối ưu tuyến. Màn `/logistics/optimize` cần danh sách này;
/// trước đây nó gọi `GET /logistics/routing/jobs` — route chỉ có bản `/{jobId}`
/// nên trang luôn 404.
async fn list_routing_jobs(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<RoutingJobListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let limit = query.limit.clamp(1, 200);
    let offset = (query.page.max(1) - 1) * limit;
    let status = query.status.trim();

    let rows: Vec<RoutingJobRow> = sqlx::query_as(
        "SELECT id, status, payload, result, created_at, completed_at \
         FROM route_optimization_jobs \
         WHERE ($1 = '' OR status = $1) \
         ORDER BY created_at DESC, id DESC LIMIT $2 OFFSET $3",
    )
    .bind(status)
    .bind(limit)
    .bind(offset)
    .fetch_all(&mut **tx)
    .await?;

    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM route_optimization_jobs WHERE ($1 = '' OR status = $1)",
    )
    .bind(status)
    .fetch_one(&mut **tx)
    .await?;

    Ok(Json(json!({
        "data": rows.iter().map(routing_job_json).collect::<Vec<_>>(),
        "meta": {
            "total": total,
            "page": query.page.max(1),
            "limit": limit,
            "totalPages": if total == 0 { 0 } else { (total + limit - 1) / limit },
        },
    })))
}

#[derive(Debug, Deserialize)]
struct RoutingJobListQuery {
    #[serde(default)]
    status: String,
    #[serde(default = "one_i64")]
    page: i64,
    #[serde(default = "fifty_i64")]
    limit: i64,
}

fn one_i64() -> i64 {
    1
}

fn fifty_i64() -> i64 {
    50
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
    ip: ClientIp,
    Path(job_id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("tms")?;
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

    let plan = parse_routing_plan(&payload)?;
    let applied = apply_plan(tx, &plan).await?;
    if applied.is_empty() {
        return Err(ApiError::BadRequest(
            "Không có điểm dừng nào để áp dụng tuyến.".to_string(),
        ));
    }

    let first = &applied[0];

    audit::record(
        tx,
        Entry::new(&user, &ip, "ROUTING_PLAN_APPLIED", "RoutingJob")
            .with_resource(&job_id)
            .with_old(json!({ "status": &status }))
            .with_new(json!({
                "status": "COMPLETED",
                "tripId": first["tripId"],
                "routes": applied.len(),
                "orderIds": &plan.order_ids,
            })),
    )
    .await?;

    Ok(Json(json!({
        "ok": true,
        "tripId": first["tripId"],
        "stops": first["stops"],
        "routes": applied,
    })))
}

async fn create_route_trip(
    tx: &mut Transaction<'static, Postgres>,
    order_ids: &[String],
) -> Result<String, ApiError> {
    let orders: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, recipient_address FROM orders WHERE id = ANY($1) AND deleted_at IS NULL",
    )
    .bind(order_ids.to_vec())
    .fetch_all(&mut **tx)
    .await?;

    if orders.len() != order_ids.len() {
        return Err(ApiError::BadRequest(
            "Có đơn trong orderIds không tồn tại trong tenant này.".to_string(),
        ));
    }

    let code = format!("TRP-{}", DbTime::now().timestamp_millis() % 100_000_000_i64);
    let trip_id: String = sqlx::query_scalar(
        "INSERT INTO trips (trip_code, status, id, updated_at) \
         VALUES ($1, 'PLANNED', gen_random_uuid(), now()) RETURNING id",
    )
    .bind(&code)
    .fetch_one(&mut **tx)
    .await
    .map_err(|error| match &error {
        sqlx::Error::Database(database) if database.code().as_deref() == Some("23505") => {
            ApiError::Conflict("Mã chuyến vừa sinh đã tồn tại, thử lại.".to_string())
        }
        _ => ApiError::Database(error),
    })?;

    for (index, order_id) in order_ids.iter().enumerate() {
        let address = orders
            .iter()
            .find(|(id, _)| id == order_id)
            .map(|(_, address)| address.clone())
            .unwrap_or_default();
        sqlx::query(
            "INSERT INTO trip_stops (trip_id, order_id, stop_type, sequence, address, id, updated_at) \
             VALUES ($1, $2, 'DELIVERY', $3, $4, gen_random_uuid(), now())",
        )
        .bind(&trip_id)
        .bind(order_id)
        .bind(index as i32 + 1)
        .bind(address)
        .execute(&mut **tx)
        .await?;
    }

    Ok(trip_id)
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
        let points = vec![
            ("far".to_string(), Some(0.0), Some(10.0)),
            ("near".to_string(), Some(0.0), Some(1.0)),
            ("mid".to_string(), Some(0.0), Some(5.0)),
        ];
        let ordered = greedy_route(&points).expect("route");
        assert_eq!(ordered.len(), 3);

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
        let distance = haversine_km((10.7769, 106.7009), (21.0278, 105.8342));
        assert!((1_050.0..=1_250.0).contains(&distance), "km = {distance}");
    }

    #[test]
    fn parse_plan_accepts_portal_order_ids() {
        let plan = parse_routing_plan(r#"{"orderIds":["o1","o2"]}"#).expect("plan");
        assert_eq!(plan.trip_id, None);
        assert_eq!(plan.order_ids, vec!["o1".to_string(), "o2".to_string()]);
    }

    #[test]
    fn parse_plan_accepts_legacy_trip_id() {
        let plan = parse_routing_plan(r#"{"tripId":"t1"}"#).expect("plan");
        assert_eq!(plan.trip_id.as_deref(), Some("t1"));
        assert!(plan.order_ids.is_empty());
    }

    #[test]
    fn parse_plan_trims_and_dedupes_order_ids() {
        let plan = parse_routing_plan(r#"{"orderIds":[" o1 ","", "o1", "o2"]}"#).expect("plan");
        assert_eq!(plan.order_ids, vec!["o1".to_string(), "o2".to_string()]);
    }

    #[test]
    fn parse_plan_rejects_empty_or_broken_payload() {
        assert!(parse_routing_plan("").is_err());
        assert!(parse_routing_plan("không phải json").is_err());
        assert!(parse_routing_plan("{}").is_err());
        assert!(parse_routing_plan(r#"{"orderIds":[]}"#).is_err());
    }

    #[test]
    fn order_points_keeps_unlocated_stops_in_place() {
        let points = vec![
            ("depot".to_string(), None, None),
            ("far".to_string(), Some(0.0), Some(10.0)),
            ("near".to_string(), Some(0.0), Some(1.0)),
        ];
        let ordered = order_points(&points).expect("route");
        assert_eq!(ordered.len(), 3);

        assert_eq!(ordered[0].0, "depot");
        assert_eq!(ordered[1].0, "far");
        assert_eq!(ordered[2].0, "near");
    }

    #[test]
    fn order_points_needs_at_least_one_coordinate() {
        let points = vec![
            ("a".to_string(), None, None),
            ("b".to_string(), Some(10.0), None),
        ];
        assert!(order_points(&points).is_none());
    }
}
