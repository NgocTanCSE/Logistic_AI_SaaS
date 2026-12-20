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

//! IAM tenant: người dùng, vai trò, chi nhánh.
//!
//! Ba nhóm này có quan hệ lồng nhau (`user.roles[].role`, `role.permissions`),
//! nên không dùng `crud::Table` chung cho users/roles — trả đúng shape mà portal
//! Leptos đang đọc. Branches là bảng phẳng nên dùng CRUD chung.
//!
//! Mọi truy vấn chạy trong transaction của `TenantTx` do middleware mở, nên
//! `search_path` đã trỏ schema tenant và `app.tenant_id` đã đặt cho RLS.

use axum::{
    extract::{Path, Query, State},
    routing::{get, patch},
    Json, Router,
};
use domain::Permission;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlx::{FromRow, Postgres, Transaction};

use crate::{
    auth::AuthUser,
    crud::{self, Deletion, Field, Payload, Table},
    error::ApiError,
    routes::{
        audit::{self, Entry},
        net::ClientIp,
    },
    state::AppState,
};

use infra::{DbTime, TenantTx};

pub const PUBLIC_PATHS: &[&str] = &[];
pub const PROTECTED_PATHS: &[&str] = &[
    "GET /api/v1/tenant/users",
    "POST /api/v1/tenant/users",
    "GET /api/v1/tenant/users/{id}",
    "PATCH /api/v1/tenant/users/{id}",
    "DELETE /api/v1/tenant/users/{id}",
    "PATCH /api/v1/tenant/users/{id}/roles",
    "GET /api/v1/tenant/roles",
    "POST /api/v1/tenant/roles",
    "GET /api/v1/tenant/roles/{id}",
    "PATCH /api/v1/tenant/roles/{id}",
    "DELETE /api/v1/tenant/roles/{id}",
    "GET /api/v1/tenant/branches",
    "POST /api/v1/tenant/branches",
    "GET /api/v1/tenant/branches/{id}",
    "PATCH /api/v1/tenant/branches/{id}",
    "DELETE /api/v1/tenant/branches/{id}",
];

pub fn public_router() -> Router<AppState> {
    Router::new()
}

pub fn protected_router() -> Router<AppState> {
    Router::new()
        .route("/tenant/users", get(list_users).post(create_user))
        .route(
            "/tenant/users/{id}",
            get(user_detail).patch(update_user).delete(deactivate_user),
        )
        .route("/tenant/users/{id}/roles", patch(set_user_roles))
        .route("/tenant/roles", get(list_roles).post(create_role))
        .route(
            "/tenant/roles/{id}",
            get(role_detail).patch(update_role).delete(remove_role),
        )
        .route("/tenant/branches", get(list_branches).post(create_branch))
        .route(
            "/tenant/branches/{id}",
            get(branch_detail)
                .patch(update_branch)
                .delete(remove_branch),
        )
}

static BRANCHES: Table = Table {
    name: "branches",
    select: "id, \"type\", code, name, address, lat::float8 AS lat, lng::float8 AS lng, \
             capacity_cbm::float8 AS capacity_cbm, manager_id, status, tenant_id, \
             created_at, updated_at, deleted_at",
    order: "name ASC",
    fields: &[
        Field::text("id", "id"),
        Field::text("type", "type"),
        Field::text("code", "code"),
        Field::text("name", "name"),
        Field::text("address", "address"),
        Field::opt_float("lat", "lat"),
        Field::opt_float("lng", "lng"),
        Field::opt_float("capacity_cbm", "capacityCbm"),
        Field::opt_text("manager_id", "managerId"),
        Field::text("status", "status"),
        Field::text("tenant_id", "tenantId"),
        Field::timestamp("created_at", "createdAt"),
        Field::timestamp("updated_at", "updatedAt"),
        Field::opt_timestamp("deleted_at", "deletedAt"),
    ],
    writable: &[
        "type",
        "code",
        "name",
        "address",
        "lat",
        "lng",
        "capacity_cbm",
        "manager_id",
        "status",
    ],
    search: &["name", "code", "address"],
    deleted_at: true,
    deletion: Deletion::Status,
    updated_at: true,
};

#[derive(Debug, Deserialize)]
struct ListQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    status: String,
    #[serde(default = "default_page")]
    page: i64,
    #[serde(default = "default_limit")]
    limit: i64,
}

fn default_page() -> i64 {
    1
}

fn default_limit() -> i64 {
    50
}

impl ListQuery {
    fn offset(&self) -> i64 {
        (self.page.max(1) - 1) * self.limit.clamp(1, 500)
    }
}

async fn tx_guard(
    tx: &TenantTx,
) -> Result<tokio::sync::MutexGuard<'_, Option<Transaction<'static, Postgres>>>, ApiError> {
    Ok(tx.0.lock().await)
}

type UserRow = (
    String,
    String,
    String,
    Option<String>,
    String,
    Option<DbTime>,
    DbTime,
);

#[derive(Debug, FromRow)]
struct UserWithState {
    id: String,
    email: String,
    full_name: String,
    phone: Option<String>,
    status: String,
    last_login: Option<DbTime>,
    created_at: DbTime,
}

fn user_row(row: UserRow) -> UserWithState {
    UserWithState {
        id: row.0,
        email: row.1,
        full_name: row.2,
        phone: row.3,
        status: row.4,
        last_login: row.5,
        created_at: row.6,
    }
}

fn iso(value: DbTime) -> String {
    value.to_rfc3339()
}

async fn role_permissions(
    tx: &mut Transaction<'static, Postgres>,
    role_id: &str,
) -> Result<Vec<Value>, ApiError> {
    let rows: Vec<(String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT role_id, resource, action, tenant_id FROM role_permissions \
         WHERE role_id = $1 ORDER BY ctid",
    )
    .bind(role_id)
    .fetch_all(&mut **tx)
    .await?;

    Ok(rows
        .into_iter()
        .map(|(role_id, resource, action, tenant_id)| {
            json!({
                "roleId": role_id,
                "resource": resource,
                "action": action,
                "tenantId": tenant_id,
            })
        })
        .collect())
}

#[allow(clippy::type_complexity)]
type UserRoleRow = (
    String,
    String,
    String,
    bool,
    String,
    Option<String>,
    DbTime,
    DbTime,
    Option<DbTime>,
);

struct RoleEntry {
    role_id: String,
    name: String,
    is_system_default: bool,
    user_id: String,
    tenant_id: Option<String>,
    created_at: DbTime,
    updated_at: DbTime,
    deleted_at: Option<DbTime>,
}

fn user_role_json(entry: RoleEntry, permissions: Value) -> Value {
    let RoleEntry {
        role_id,
        name,
        is_system_default,
        user_id,
        tenant_id,
        created_at,
        updated_at,
        deleted_at,
    } = entry;

    json!({
        "userId": user_id,
        "roleId": role_id,
        "tenantId": tenant_id,
        "role": {
            "id": role_id,
            "name": name,
            "isSystemDefault": is_system_default,
            "tenantId": tenant_id,
            "createdAt": iso(created_at),
            "updatedAt": iso(updated_at),
            "deletedAt": deleted_at.map_or(Value::Null, crate::routes::support::iso),
            "permissions": permissions,
        },
    })
}

async fn user_roles_bulk(
    tx: &mut Transaction<'static, Postgres>,
    user_ids: &[String],
) -> Result<std::collections::HashMap<String, Vec<Value>>, ApiError> {
    let mut grouped: std::collections::HashMap<String, Vec<Value>> =
        std::collections::HashMap::new();
    if user_ids.is_empty() {
        return Ok(grouped);
    }

    let rows: Vec<UserRoleRow> = sqlx::query_as(
        "SELECT r.id, r.name, ur.role_id, r.is_system_default, ur.user_id, ur.tenant_id, \
                r.created_at, r.updated_at, r.deleted_at \
         FROM user_roles ur \
         JOIN custom_roles r ON r.id = ur.role_id \
         WHERE ur.user_id = ANY($1) ORDER BY ur.user_id, r.name",
    )
    .bind(user_ids)
    .fetch_all(&mut **tx)
    .await?;

    for (
        role_id,
        name,
        _,
        is_system_default,
        user_id,
        tenant_id,
        created_at,
        updated_at,
        deleted_at,
    ) in rows
    {
        grouped
            .entry(user_id.clone())
            .or_default()
            .push(user_role_json(
                RoleEntry {
                    role_id,
                    name,
                    is_system_default,
                    user_id,
                    tenant_id,
                    created_at,
                    updated_at,
                    deleted_at,
                },
                Value::Null,
            ));
    }

    Ok(grouped)
}

async fn user_roles(
    tx: &mut Transaction<'static, Postgres>,
    user_id: &str,
    with_permissions: bool,
) -> Result<Vec<Value>, ApiError> {
    let rows: Vec<UserRoleRow> = sqlx::query_as(
        "SELECT r.id, r.name, ur.role_id, r.is_system_default, ur.user_id, ur.tenant_id, \
                r.created_at, r.updated_at, r.deleted_at \
         FROM user_roles ur \
         JOIN custom_roles r ON r.id = ur.role_id WHERE ur.user_id = $1 ORDER BY r.name",
    )
    .bind(user_id)
    .fetch_all(&mut **tx)
    .await?;

    let mut output = Vec::new();
    for (
        role_id,
        name,
        _,
        is_system_default,
        user_id,
        tenant_id,
        created_at,
        updated_at,
        deleted_at,
    ) in rows
    {
        let permissions = if with_permissions {
            Value::Array(role_permissions(tx, &role_id).await?)
        } else {
            Value::Null
        };

        output.push(json!({
            "userId": user_id,
            "roleId": role_id,
            "tenantId": tenant_id,
            "role": {
                "id": role_id,
                "name": name,
                "isSystemDefault": is_system_default,
                "tenantId": tenant_id,
                "createdAt": iso(created_at),
                "updatedAt": iso(updated_at),
                "deletedAt": deleted_at.map_or(Value::Null, crate::routes::support::iso),
                "permissions": permissions,
            },
        }));
    }

    Ok(output)
}

fn user_json(user: &UserWithState, roles: Vec<Value>) -> Value {
    json!({
        "id": user.id,
        "email": user.email,
        "fullName": user.full_name,
        "phone": user.phone,
        "status": user.status,
        "lastLogin": user.last_login.map(iso),
        "createdAt": iso(user.created_at),
        "roles": roles,
    })
}

async fn list_users(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::UsersRead)?;

    let mut guard = tx_guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let term = query.q.trim();
    let status = query.status.trim();

    let rows: Vec<UserRow> = sqlx::query_as(
        "SELECT id, email, full_name, phone, status, last_login, created_at \
         FROM tenant_users \
         WHERE deleted_at IS NULL \
           AND ($1 = '' OR full_name ILIKE '%' || $1 || '%' OR email ILIKE '%' || $1 || '%') \
           AND ($2 = '' OR status = $2) \
         ORDER BY full_name ASC",
    )
    .bind(term)
    .bind(status)
    .fetch_all(&mut **tx)
    .await?;

    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM tenant_users WHERE deleted_at IS NULL \
           AND ($1 = '' OR full_name ILIKE '%' || $1 || '%' OR email ILIKE '%' || $1 || '%') \
           AND ($2 = '' OR status = $2)",
    )
    .bind(term)
    .bind(status)
    .fetch_one(&mut **tx)
    .await?;

    let users: Vec<UserWithState> = rows.into_iter().map(user_row).collect();
    let ids: Vec<String> = users.iter().map(|user| user.id.clone()).collect();
    let mut roles_by_user = user_roles_bulk(tx, &ids).await?;

    let items: Vec<Value> = users
        .iter()
        .map(|user| {
            let roles = roles_by_user.remove(&user.id).unwrap_or_default();
            user_json(user, roles)
        })
        .collect();

    let _ = total;
    Ok(Json(Value::Array(items)))
}

async fn user_detail(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::UsersRead)?;

    let mut guard = tx_guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let row: Option<UserRow> = sqlx::query_as(
        "SELECT id, email, full_name, phone, status, last_login, created_at \
         FROM tenant_users WHERE id = $1 AND deleted_at IS NULL LIMIT 1",
    )
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    let row = row.map(user_row).ok_or(ApiError::NotFound)?;
    let roles = user_roles(tx, &row.id, true).await?;

    Ok(Json(user_json(&row, roles)))
}

#[derive(Debug, Deserialize)]
struct CreateUserBody {
    email: String,
    #[serde(rename = "fullName")]
    full_name: String,
    #[serde(rename = "roleId", default)]
    role_id: Option<String>,
    #[serde(default)]
    password: Option<String>,
}

pub(crate) fn temporary_password() -> String {
    let raw = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    raw.chars().take(24).collect()
}

async fn create_user(
    State(state): State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<CreateUserBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("oms")?;
    user.require(Permission::UsersInvite)?;
    if !body.email.contains('@') || body.full_name.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "Email và họ tên là bắt buộc.".to_string(),
        ));
    }

    let mut guard = tx_guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let max_users: Option<i32> =
        sqlx::query_scalar(r#"SELECT max_users FROM "Tenant" WHERE id = $1"#)
            .bind(&user.0.tenant_id)
            .fetch_optional(&state.db)
            .await?;
    let max_users = max_users.ok_or(ApiError::Forbidden)?;

    let current: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM tenant_users WHERE status = 'ACTIVE' AND deleted_at IS NULL",
    )
    .fetch_one(&mut **tx)
    .await?;

    if current >= i64::from(max_users) {
        return Err(ApiError::Forbidden);
    }

    let role_id: Option<String> = match body.role_id.as_deref().filter(|value| !value.is_empty()) {
        Some(id) => {
            sqlx::query_scalar("SELECT id FROM custom_roles WHERE id = $1 AND deleted_at IS NULL")
                .bind(id)
                .fetch_optional(&mut **tx)
                .await?
        }
        None => None,
    };
    let role_id = match role_id {
        Some(id) => id,
        None => sqlx::query_scalar(
            "SELECT id FROM custom_roles WHERE deleted_at IS NULL ORDER BY is_system_default DESC, name ASC LIMIT 1",
        )
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(ApiError::Forbidden)?,
    };

    let plain = body
        .password
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let temporary = plain.is_none().then(temporary_password);
    let secret = plain.or_else(|| temporary.clone()).unwrap_or_default();
    let hash = crate::routes::auth::hash_password(secret).await?;

    let row: UserRow = sqlx::query_as(
        "INSERT INTO tenant_users (email, password_hash, full_name, id, updated_at) VALUES ($1, $2, $3, gen_random_uuid(), now()) \
         RETURNING id, email, full_name, phone, status, last_login, created_at",
    )
    .bind(body.email.trim().to_lowercase())
    .bind(&hash)
    .bind(body.full_name.trim())
    .fetch_one(&mut **tx)
    .await?;

    sqlx::query("INSERT INTO user_roles (user_id, role_id) VALUES ($1, $2) ON CONFLICT DO NOTHING")
        .bind(&row.0)
        .bind(&role_id)
        .execute(&mut **tx)
        .await?;

    let row = user_row(row);
    let roles = user_roles(tx, &row.id, false).await?;
    audit::record(
        tx,
        Entry::new(&user, &ip, "USER_CREATED", "TenantUser")
            .with_resource(&row.id)
            .with_new(json!({
                "email": &row.email,
                "fullName": &row.full_name,
                "status": &row.status,
                "roleId": &role_id,
            })),
    )
    .await?;
    let mut value = user_json(&row, roles);
    if let (Some(password), Some(object)) = (temporary, value.as_object_mut()) {
        object.insert("temporaryPassword".to_string(), Value::String(password));
    }

    Ok(Json(value))
}

#[derive(Debug, Deserialize)]
struct UpdateUserBody {
    #[serde(rename = "fullName", default)]
    full_name: Option<String>,
    #[serde(default)]
    phone: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    password: Option<String>,
}

async fn update_user(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<UpdateUserBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("oms")?;
    user.require(Permission::UsersInvite)?;

    let mut guard = tx_guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let hash = match body
        .password
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        Some(password) => Some(crate::routes::auth::hash_password(password.to_string()).await?),
        None => None,
    };

    let full_name = body
        .full_name
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let status = body
        .status
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());

    let row: Option<UserRow> = sqlx::query_as(
        "UPDATE tenant_users SET \
           full_name = COALESCE($2, full_name), \
           phone = CASE WHEN $3::boolean THEN $4 ELSE phone END, \
           status = COALESCE($5, status), \
           password_hash = COALESCE($6, password_hash), \
           updated_at = now() \
         WHERE id = $1 AND deleted_at IS NULL \
         RETURNING id, email, full_name, phone, status, last_login, created_at",
    )
    .bind(&id)
    .bind(full_name)
    .bind(body.phone.is_some())
    .bind(body.phone.as_deref().map(str::trim).unwrap_or_default())
    .bind(status)
    .bind(hash)
    .fetch_optional(&mut **tx)
    .await?;

    let row = row.map(user_row).ok_or(ApiError::NotFound)?;
    let roles = user_roles(tx, &row.id, false).await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "USER_UPDATED", "TenantUser")
            .with_resource(&row.id)
            .with_new(json!({
                "email": &row.email,
                "fullName": &row.full_name,
                "phone": &row.phone,
                "status": &row.status,
                "passwordChanged": body.password.is_some(),
            })),
    )
    .await?;

    Ok(Json(user_json(&row, roles)))
}

async fn deactivate_user(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("oms")?;
    user.require(Permission::UsersInvite)?;

    let mut guard = tx_guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let row: Option<UserRow> = sqlx::query_as(
        "UPDATE tenant_users SET status = 'INACTIVE', updated_at = now() \
         WHERE id = $1 AND deleted_at IS NULL \
         RETURNING id, email, full_name, phone, status, last_login, created_at",
    )
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    let row = row.map(user_row).ok_or(ApiError::NotFound)?;
    let roles = user_roles(tx, &row.id, false).await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "USER_DEACTIVATED", "TenantUser")
            .with_resource(&row.id)
            .with_old(json!({ "status": "ACTIVE", "email": &row.email }))
            .with_new(json!({ "status": &row.status, "email": &row.email })),
    )
    .await?;

    Ok(Json(user_json(&row, roles)))
}

#[derive(Debug, Deserialize)]
struct RolesBody {
    #[serde(rename = "roleIds", default)]
    role_ids: Vec<String>,
}

async fn set_user_roles(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<RolesBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("oms")?;
    user.require(Permission::RolesManage)?;

    let mut guard = tx_guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let exists: Option<String> =
        sqlx::query_scalar("SELECT id FROM tenant_users WHERE id = $1 AND deleted_at IS NULL")
            .bind(&id)
            .fetch_optional(&mut **tx)
            .await?;
    if exists.is_none() {
        return Err(ApiError::NotFound);
    }

    for role_id in &body.role_ids {
        let valid: Option<String> =
            sqlx::query_scalar("SELECT id FROM custom_roles WHERE id = $1 AND deleted_at IS NULL")
                .bind(role_id)
                .fetch_optional(&mut **tx)
                .await?;
        if valid.is_none() {
            return Err(ApiError::BadRequest(format!(
                "Vai trò {role_id} không tồn tại trong tenant này."
            )));
        }
    }

    sqlx::query("DELETE FROM user_roles WHERE user_id = $1")
        .bind(&id)
        .execute(&mut **tx)
        .await?;

    for role_id in &body.role_ids {
        sqlx::query(
            "INSERT INTO user_roles (user_id, role_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        )
        .bind(&id)
        .bind(role_id)
        .execute(&mut **tx)
        .await?;
    }

    let row: Option<UserRow> = sqlx::query_as(
        "SELECT id, email, full_name, phone, status, last_login, created_at \
         FROM tenant_users WHERE id = $1 LIMIT 1",
    )
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    let row = row.map(user_row).ok_or(ApiError::NotFound)?;
    let roles = user_roles(tx, &row.id, false).await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "USER_ROLES_UPDATED", "TenantUser")
            .with_resource(&row.id)
            .with_new(json!({
                "email": &row.email,
                "roleIds": &body.role_ids,
            })),
    )
    .await?;

    Ok(Json(user_json(&row, roles)))
}

type RoleRow = (
    String,
    String,
    bool,
    DbTime,
    DbTime,
    i64,
    String,
    Option<DbTime>,
);

fn role_json(tx_permissions: Vec<Value>, row: RoleRow) -> Value {
    let (id, name, is_system_default, created_at, updated_at, member_count, tenant_id, deleted_at) =
        row;

    json!({
        "id": id,
        "name": name,
        "isSystemDefault": is_system_default,
        "tenantId": tenant_id,
        "createdAt": iso(created_at),
        "updatedAt": iso(updated_at),
        "deletedAt": deleted_at.map_or(Value::Null, crate::routes::support::iso),
        "permissions": tx_permissions,
        "_count": { "users": member_count },
    })
}

async fn list_roles(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::RolesManage)?;

    let mut guard = tx_guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let rows: Vec<RoleRow> = sqlx::query_as(
        "SELECT r.id, r.name, r.is_system_default, r.created_at, r.updated_at, \
                count(ur.user_id)::int8 AS member_count, r.tenant_id, r.deleted_at \
         FROM custom_roles r LEFT JOIN user_roles ur ON ur.role_id = r.id \
         WHERE r.deleted_at IS NULL \
           AND ($1 = '' OR r.name ILIKE '%' || $1 || '%') \
         GROUP BY r.id, r.tenant_id ORDER BY r.name ASC LIMIT $2 OFFSET $3",
    )
    .bind(query.q.trim())
    .bind(query.limit.clamp(1, 500))
    .bind(query.offset())
    .fetch_all(&mut **tx)
    .await?;

    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        let permissions = role_permissions(tx, &row.0).await?;
        items.push(role_json(permissions, row));
    }

    Ok(Json(Value::Array(items)))
}

async fn role_detail(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::RolesManage)?;

    let mut guard = tx_guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let row: Option<RoleRow> = sqlx::query_as(
        "SELECT r.id, r.name, r.is_system_default, r.created_at, r.updated_at, \
                count(ur.user_id)::int8 AS member_count, r.tenant_id, r.deleted_at \
         FROM custom_roles r LEFT JOIN user_roles ur ON ur.role_id = r.id \
         WHERE r.id = $1 AND r.deleted_at IS NULL GROUP BY r.id, r.tenant_id LIMIT 1",
    )
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    let row = row.ok_or(ApiError::NotFound)?;
    let permissions = role_permissions(tx, &id).await?;

    Ok(Json(role_json(permissions, row)))
}

#[derive(Debug, Deserialize)]
struct PermissionBody {
    resource: String,
    action: String,
}

#[derive(Debug, Deserialize)]
struct CreateRoleBody {
    name: String,
    #[serde(default)]
    permissions: Vec<PermissionBody>,
}

#[derive(Debug, Deserialize)]
struct UpdateRoleBody {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    permissions: Option<Vec<PermissionBody>>,
}

async fn write_permissions(
    tx: &mut Transaction<'static, Postgres>,
    role_id: &str,
    permissions: &[PermissionBody],
) -> Result<(), ApiError> {
    sqlx::query("DELETE FROM role_permissions WHERE role_id = $1")
        .bind(role_id)
        .execute(&mut **tx)
        .await?;

    for permission in permissions {
        sqlx::query(
            "INSERT INTO role_permissions (role_id, resource, action) VALUES ($1, $2, $3) \
             ON CONFLICT DO NOTHING",
        )
        .bind(role_id)
        .bind(&permission.resource)
        .bind(&permission.action)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

async fn create_role(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<CreateRoleBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("oms")?;
    user.require(Permission::RolesManage)?;
    let name = body.name.trim();
    if name.is_empty() {
        return Err(ApiError::BadRequest("Tên vai trò là bắt buộc.".to_string()));
    }

    let mut guard = tx_guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let row: RoleRow = sqlx::query_as(
        "INSERT INTO custom_roles (name, id, updated_at) VALUES ($1, gen_random_uuid(), now()) \
         RETURNING id, name, is_system_default, created_at, updated_at, 0::int8, \
                   tenant_id, deleted_at",
    )
    .bind(name)
    .fetch_one(&mut **tx)
    .await?;

    write_permissions(tx, &row.0, &body.permissions).await?;
    let permissions = role_permissions(tx, &row.0).await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "ROLE_CREATED", "CustomRole")
            .with_resource(&row.0)
            .with_new(json!({
                "name": &row.1,
                "permissions": body.permissions.iter().map(|item| json!({
                    "resource": item.resource,
                    "action": item.action,
                })).collect::<Vec<_>>(),
            })),
    )
    .await?;

    Ok(Json(role_json(permissions, row)))
}

async fn update_role(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<UpdateRoleBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("oms")?;
    user.require(Permission::RolesManage)?;

    let mut guard = tx_guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let exists: Option<String> =
        sqlx::query_scalar("SELECT id FROM custom_roles WHERE id = $1 AND deleted_at IS NULL")
            .bind(&id)
            .fetch_optional(&mut **tx)
            .await?;
    if exists.is_none() {
        return Err(ApiError::NotFound);
    }

    if let Some(permissions) = &body.permissions {
        write_permissions(tx, &id, permissions).await?;
    }

    if let Some(name) = body
        .name
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        sqlx::query("UPDATE custom_roles SET name = $2, updated_at = now() WHERE id = $1")
            .bind(&id)
            .bind(name)
            .execute(&mut **tx)
            .await?;
    }

    let row: Option<RoleRow> = sqlx::query_as(
        "SELECT r.id, r.name, r.is_system_default, r.created_at, r.updated_at, \
                count(ur.user_id)::int8 AS member_count, r.tenant_id, r.deleted_at \
         FROM custom_roles r LEFT JOIN user_roles ur ON ur.role_id = r.id \
         WHERE r.id = $1 GROUP BY r.id, r.tenant_id LIMIT 1",
    )
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    let row = row.ok_or(ApiError::NotFound)?;
    let permissions = role_permissions(tx, &id).await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "ROLE_UPDATED", "CustomRole")
            .with_resource(&id)
            .with_new(json!({
                "name": &row.1,
                "permissions": &permissions,
            })),
    )
    .await?;

    Ok(Json(role_json(permissions, row)))
}

async fn remove_role(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("oms")?;
    user.require(Permission::RolesManage)?;

    let mut guard = tx_guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let row: Option<(bool,)> = sqlx::query_as(
        "SELECT is_system_default FROM custom_roles WHERE id = $1 AND deleted_at IS NULL",
    )
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    let (is_system_default,) = row.ok_or(ApiError::NotFound)?;
    if is_system_default {
        return Ok(Json(
            json!({ "ok": false, "message": "Cannot delete system default role" }),
        ));
    }

    sqlx::query("DELETE FROM custom_roles WHERE id = $1")
        .bind(&id)
        .execute(&mut **tx)
        .await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "ROLE_DELETED", "CustomRole")
            .with_resource(&id)
            .with_old(json!({ "isSystemDefault": false }))
            .with_new(json!({ "deleted": true })),
    )
    .await?;

    Ok(Json(json!({ "ok": true })))
}

async fn list_branches(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::SettingsManage)?;

    let mut guard = tx_guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let (items, total) = crud::list(
        tx,
        &BRANCHES,
        Some(query.q.as_str()),
        Some(query.status.as_str()),
        query.limit,
        query.offset(),
    )
    .await?;

    let _ = total;
    Ok(Json(Value::Array(items)))
}

async fn branch_detail(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::SettingsManage)?;

    let mut guard = tx_guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let branch = crud::find(tx, &BRANCHES, &id)
        .await?
        .ok_or(ApiError::NotFound)?;

    let manager_id = branch
        .get("managerId")
        .and_then(Value::as_str)
        .map(str::to_string);

    let manager = match manager_id {
        Some(manager_id) => sqlx::query_as::<_, (String, String, String)>(
            "SELECT id, full_name, email FROM tenant_users WHERE id = $1 LIMIT 1",
        )
        .bind(&manager_id)
        .fetch_optional(&mut **tx)
        .await?
        .map(|(id, full_name, email)| json!({ "id": id, "fullName": full_name, "email": email })),
        None => None,
    };

    let mut value = branch;
    if let Some(object) = value.as_object_mut() {
        object.insert("manager".to_string(), manager.unwrap_or(Value::Null));
    }

    Ok(Json(value))
}

fn branch_payload(body: Value) -> Result<Payload, ApiError> {
    let object: Map<String, Value> = match body {
        Value::Object(object) => object,
        _ => {
            return Err(ApiError::BadRequest(
                "Body phải là JSON object.".to_string(),
            ))
        }
    };
    Payload::from_body(&BRANCHES, &object)
}

fn require_branch_fields(object: &Map<String, Value>) -> Result<(), ApiError> {
    for required in ["type", "code", "name", "address"] {
        let present = object
            .get(required)
            .and_then(Value::as_str)
            .map(|value| !value.trim().is_empty())
            .unwrap_or(false);
        if !present {
            return Err(ApiError::BadRequest(format!(
                "Thiếu trường bắt buộc: {required}"
            )));
        }
    }
    Ok(())
}

async fn create_branch(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["oms", "wms"])?;
    user.require(Permission::SettingsManage)?;
    let object = body
        .as_object()
        .cloned()
        .ok_or_else(|| ApiError::BadRequest("Body phải là JSON object.".to_string()))?;
    require_branch_fields(&object)?;
    let payload = branch_payload(Value::Object(object))?;

    let mut guard = tx_guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let created = crud::create(tx, &BRANCHES, &payload).await?;
    let branch_id = created
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    audit::record(
        tx,
        Entry::new(&user, &ip, "BRANCH_CREATED", "Branch")
            .with_resource(&branch_id)
            .with_new(created.clone()),
    )
    .await?;

    Ok(Json(created))
}

async fn update_branch(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["oms", "wms"])?;
    user.require(Permission::SettingsManage)?;
    let payload = branch_payload(body)?;

    let mut guard = tx_guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let updated = crud::update(tx, &BRANCHES, &id, &payload)
        .await?
        .ok_or(ApiError::NotFound)?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "BRANCH_UPDATED", "Branch")
            .with_resource(&id)
            .with_new(updated.clone()),
    )
    .await?;

    Ok(Json(updated))
}

async fn remove_branch(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["oms", "wms"])?;
    user.require(Permission::SettingsManage)?;

    let mut guard = tx_guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let removed = crud::delete(tx, &BRANCHES, &id)
        .await?
        .ok_or(ApiError::NotFound)?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "BRANCH_DELETED", "Branch")
            .with_resource(&id)
            .with_new(removed.clone()),
    )
    .await?;

    Ok(Json(removed))
}
