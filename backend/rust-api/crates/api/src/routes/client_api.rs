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

//! Quản lý API key cho Customer Portal (`/client/api-keys`).
//!
//! Bảng `client_api_keys` không có `tenant_id` và không bật RLS; ranh giới
//! tenant được giữ bằng cách luôn quy client hiện tại từ `client_users` (hoặc
//! từ chính key client đã xác thực) trong transaction tenant đã đặt
//! `app.tenant_id`, rồi lọc/ghi theo `client_id` đó. Không tin `client_id` từ
//! body.

use axum::{
    extract::{Path, State},
    routing::{delete, get},
    Json, Router,
};
use domain::Role;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{Postgres, Transaction};

use crate::{
    auth::{hash_api_key, AuthUser},
    error::ApiError,
    routes::{
        audit::{self, Entry},
        net::ClientIp,
        support::{guard, iso, opt_iso, tx_of},
    },
    state::AppState,
};

use infra::{DbTime, TenantTx};

pub const PUBLIC_PATHS: &[&str] = &[];

pub const PROTECTED_PATHS: &[&str] = &[
    "GET /api/v1/client/api-keys",
    "POST /api/v1/client/api-keys",
    "DELETE /api/v1/client/api-keys/{id}",
];

pub fn public_router() -> Router<AppState> {
    Router::new()
}

pub fn protected_router() -> Router<AppState> {
    Router::new()
        .route("/client/api-keys", get(list_keys).post(create_key))
        .route("/client/api-keys/{id}", delete(revoke_key))
}

async fn current_client_id(
    tx: &mut Transaction<'static, Postgres>,
    user: &AuthUser,
) -> Result<String, ApiError> {
    let email = user.0.email.trim();
    if !email.is_empty() {
        let id: Option<String> = sqlx::query_scalar(
            "SELECT client_id FROM client_users WHERE lower(email) = lower($1) LIMIT 1",
        )
        .bind(email)
        .fetch_optional(&mut **tx)
        .await?;
        if let Some(id) = id {
            return Ok(id);
        }
    }

    if let Some(key_id) = user.0.sub.strip_prefix("client-api-key:") {
        let id: Option<String> = sqlx::query_scalar(
            "SELECT k.client_id FROM client_api_keys k \
             JOIN clients c ON c.id = k.client_id \
             WHERE k.id = $1 AND k.deleted_at IS NULL LIMIT 1",
        )
        .bind(key_id)
        .fetch_optional(&mut **tx)
        .await?;
        if let Some(id) = id {
            return Ok(id);
        }
    }

    Err(ApiError::NotFound)
}

fn allowed_scopes() -> &'static [&'static str] {
    Role::CustomerClient.default_permissions()
}

/// Lọc scope client gửi lên: chỉ chấp nhận quyền của vai trò khách hàng, bỏ
/// trùng và không bao giờ nhận wildcard `*`.
fn normalize_scopes(scopes: &[String]) -> Result<Vec<String>, ApiError> {
    let allowed = allowed_scopes();
    let mut result: Vec<String> = Vec::new();
    for raw in scopes {
        let scope = raw.trim();
        if scope.is_empty() {
            continue;
        }
        if scope == "*" || !allowed.contains(&scope) {
            return Err(ApiError::BadRequest(format!(
                "Scope không hợp lệ cho API key khách hàng: {scope}"
            )));
        }
        if !result.iter().any(|existing| existing == scope) {
            result.push(scope.to_string());
        }
    }
    if result.is_empty() {
        result.push("orders:read".to_string());
    }
    Ok(result)
}

type ClientKeyRow = (
    String,
    Option<String>,
    Option<Vec<String>>,
    DbTime,
    Option<DbTime>,
);

fn key_json(row: &ClientKeyRow) -> Value {
    json!({
        "id": row.0,
        "name": row.1,
        "prefix": row.0.chars().take(8).collect::<String>(),
        "scopes": row.2.clone().unwrap_or_default(),
        "createdAt": iso(row.3),
        "revokedAt": opt_iso(row.4),
    })
}

async fn list_keys(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require_app("customer")?;
    user.require(domain::Permission::ClientsManage)?;

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let client_id = current_client_id(tx, &user).await?;

    let rows: Vec<ClientKeyRow> = sqlx::query_as(
        "SELECT id, name, scopes, created_at, revoked_at FROM client_api_keys \
         WHERE client_id = $1 AND deleted_at IS NULL ORDER BY created_at DESC",
    )
    .bind(&client_id)
    .fetch_all(&mut **tx)
    .await?;

    Ok(Json(Value::Array(rows.iter().map(key_json).collect())))
}

#[derive(Debug, Default, Deserialize)]
struct CreateKeyBody {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    scopes: Vec<String>,
}

async fn create_key(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<CreateKeyBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("customer")?;
    user.require(domain::Permission::ClientsManage)?;

    let scopes = normalize_scopes(&body.scopes)?;
    let name = body
        .name
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("API key khách hàng")
        .to_string();
    if name.chars().count() > 120 {
        return Err(ApiError::BadRequest(
            "Tên API key tối đa 120 ký tự.".to_string(),
        ));
    }

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let client_id = current_client_id(tx, &user).await?;

    let raw = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let key_hash = hash_api_key(&raw);

    let row: (String, Option<String>, Option<Vec<String>>, DbTime) = sqlx::query_as(
        "INSERT INTO client_api_keys (client_id, key_hash, name, scopes, id, updated_at) \
         VALUES ($1, $2, $3, $4, gen_random_uuid(), now()) \
         RETURNING id, name, scopes, created_at",
    )
    .bind(&client_id)
    .bind(&key_hash)
    .bind(&name)
    .bind(&scopes)
    .fetch_one(&mut **tx)
    .await?;

    let key_id = row.0.clone();
    let new_values = audit::merge_metadata(
        Some(&json!({
            "clientId": &client_id,
            "name": &row.1,
            "scopes": &scopes,
        })),
        &json!({
            "prefix": key_id.chars().take(8).collect::<String>(),
        }),
    );
    audit::record(
        tx,
        Entry::new(&user, &ip, "CLIENT_API_KEY_CREATED", "ClientApiKey")
            .with_resource(&key_id)
            .with_new(new_values),
    )
    .await?;

    Ok(Json(json!({
        "key": raw,
        "id": row.0,
        "name": row.1,
        "scopes": row.2.unwrap_or_default(),
        "createdAt": iso(row.3),
    })))
}

async fn revoke_key(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("customer")?;
    user.require(domain::Permission::ClientsManage)?;

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let client_id = current_client_id(tx, &user).await?;

    let row: Option<(String, Option<String>, Option<Vec<String>>)> = sqlx::query_as(
        "UPDATE client_api_keys SET revoked_at = now(), updated_at = now() \
         WHERE id = $1 AND client_id = $2 AND revoked_at IS NULL AND deleted_at IS NULL \
         RETURNING id, name, scopes",
    )
    .bind(&id)
    .bind(&client_id)
    .fetch_optional(&mut **tx)
    .await?;

    let Some((key_id, name, scopes)) = row else {
        return Err(ApiError::NotFound);
    };

    audit::record(
        tx,
        Entry::new(&user, &ip, "CLIENT_API_KEY_REVOKED", "ClientApiKey")
            .with_resource(&key_id)
            .with_old(json!({
                "clientId": &client_id,
                "name": &name,
                "scopes": scopes.clone().unwrap_or_default(),
                "revoked": false,
            }))
            .with_new(json!({
                "clientId": &client_id,
                "name": &name,
                "scopes": scopes.unwrap_or_default(),
                "revoked": true,
            })),
    )
    .await?;

    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_scopes_rejects_wildcard_and_unknown_permission() {
        assert!(normalize_scopes(&["*".to_string()]).is_err());
        assert!(normalize_scopes(&["users:invite".to_string()]).is_err());
        assert!(normalize_scopes(&["orders:write".to_string()]).is_err());
    }

    #[test]
    fn normalize_scopes_trims_dedupes_and_defaults() {
        let scopes = normalize_scopes(&[
            " orders:read ".to_string(),
            "orders:read".to_string(),
            String::new(),
            "returns:read".to_string(),
        ])
        .expect("scopes hợp lệ");
        assert_eq!(scopes, vec!["orders:read", "returns:read"]);

        let default = normalize_scopes(&[]).expect("default");
        assert_eq!(default, vec!["orders:read"]);
    }

    #[test]
    fn key_json_matches_contract_shape() {
        let epoch = DbTime::from(chrono::DateTime::from_timestamp(0, 0).expect("epoch"));
        let row: ClientKeyRow = (
            "abcdef12-3456-7890-abcd-ef1234567890".to_string(),
            Some("ERP".to_string()),
            Some(vec!["orders:read".to_string()]),
            epoch,
            None,
        );
        let value = key_json(&row);
        assert_eq!(value["id"], row.0);
        assert_eq!(value["prefix"], "abcdef12");
        assert_eq!(value["name"], "ERP");
        assert_eq!(value["scopes"], json!(["orders:read"]));
        assert!(value["revokedAt"].is_null());
        assert!(value["createdAt"].is_string());
        assert!(value.get("key").is_none());
    }
}
