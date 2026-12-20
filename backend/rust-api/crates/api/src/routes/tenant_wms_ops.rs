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

//! WMS operations: adjustments, cycle-counts, warehouse ops (equipment,
//! pack-log, shifts), tasks, waves, putaway suggestion, product import.
//!
//! Đã port các route nghiệp vụ WMS của gói B9a + B9b trong hợp đồng
//! `contract.rs` (bao gồm điều chỉnh, kiểm kê, ca/thiết bị, task, wave,
//! putaway suggestion và import sản phẩm). Hành vi map 1:1 controller/service
//! NestJS của bản cũ, bao gồm optimistic locking bằng `version` và ghi
//! `stock_movements`.

use axum::{
    extract::{Path, Query, State},
    routing::{get, patch, post},
    Json, Router,
};
use domain::Permission;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlx::{Postgres, Row, Transaction};

use crate::{
    auth::AuthUser,
    error::ApiError,
    routes::{
        audit::{self, Entry},
        net::ClientIp,
        support::camelize,
    },
    state::AppState,
};

use infra::{DbInt, DbTime, TenantTx};

pub const PUBLIC_PATHS: &[&str] = &[];

pub const PROTECTED_PATHS: &[&str] = &[
    "POST /api/v1/inventory/adjust",
    "GET /api/v1/inventory/adjustments",
    "GET /api/v1/inventory/cycle-counts",
    "POST /api/v1/inventory/cycle-counts",
    "PATCH /api/v1/inventory/cycle-counts/{id}/status",
    "GET /api/v1/inventory/ledger",
    "PATCH /api/v1/inventory/ops/equipment/{id}/return",
    "POST /api/v1/inventory/ops/equipment/checkout",
    "GET /api/v1/inventory/ops/equipment/logs",
    "GET /api/v1/inventory/ops/pack-log",
    "POST /api/v1/inventory/ops/pack-log",
    "GET /api/v1/inventory/ops/shift/current",
    "PATCH /api/v1/inventory/ops/shift/{id}/end",
    "POST /api/v1/inventory/ops/shift/start",
    "POST /api/v1/inventory/putaway-suggestion",
    "POST /api/v1/inventory/receive",
    "GET /api/v1/inventory/summary",
    "GET /api/v1/inventory/putaway",
    "GET /api/v1/inventory/stock-alerts",
    "POST /api/v1/inventory/transfer",
    "GET /api/v1/tasks",
    "POST /api/v1/tasks",
    "GET /api/v1/tasks/{id}",
    "POST /api/v1/tasks/{id}/assign",
    "POST /api/v1/tasks/{id}/complete",
    "GET /api/v1/waves",
    "GET /api/v1/waves/{id}",
    "POST /api/v1/waves/generate",
    "POST /api/v1/products/import",
];

pub fn public_router() -> Router<AppState> {
    Router::new()
}

pub fn protected_router() -> Router<AppState> {
    Router::new()
        .route("/inventory/adjust", post(adjust_stock))
        .route("/inventory/adjustments", get(list_adjustments))
        .route(
            "/inventory/cycle-counts",
            get(list_cycle_counts).post(create_cycle_count),
        )
        .route(
            "/inventory/cycle-counts/{id}/status",
            patch(cycle_count_status),
        )
        .route("/inventory/ledger", get(list_ledger))
        .route("/inventory/putaway", get(list_putaway_bins))
        .route("/inventory/stock-alerts", get(list_stock_alerts))
        .route("/inventory/putaway-suggestion", post(putaway_suggestion))
        .route("/inventory/receive", post(receive_stock))
        .route("/inventory/summary", get(inventory_summary))
        .route("/inventory/transfer", post(transfer_stock))
        .route(
            "/inventory/ops/equipment/checkout",
            post(equipment_checkout),
        )
        .route(
            "/inventory/ops/equipment/{id}/return",
            patch(equipment_return),
        )
        .route("/inventory/ops/equipment/logs", get(equipment_logs))
        .route(
            "/inventory/ops/pack-log",
            get(list_pack_logs).post(create_pack_log),
        )
        .route("/inventory/ops/shift/current", get(current_shift))
        .route("/inventory/ops/shift/start", post(start_shift))
        .route("/inventory/ops/shift/{id}/end", patch(end_shift))
        .route("/tasks", get(list_tasks).post(create_task))
        .route("/tasks/{id}", get(task_detail))
        .route("/tasks/{id}/assign", post(assign_task))
        .route("/tasks/{id}/complete", post(complete_task))
        .route("/waves", get(list_waves))
        .route("/waves/{id}", get(wave_detail))
        .route("/waves/generate", post(generate_wave))
        .route("/products/import", post(import_products))
}

async fn guard(
    tx: &TenantTx,
) -> Result<tokio::sync::MutexGuard<'_, Option<Transaction<'static, Postgres>>>, ApiError> {
    Ok(tx.0.lock().await)
}

fn tx_of<'a>(
    guard: &'a mut tokio::sync::MutexGuard<'_, Option<Transaction<'static, Postgres>>>,
) -> Result<&'a mut Transaction<'static, Postgres>, ApiError> {
    guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))
}

fn actor(user: &AuthUser) -> &str {
    user.0.sub.as_str()
}

fn meta_json(page: i64, limit: i64, total: i64) -> Value {
    let limit = limit.clamp(1, 500);
    let page = page.max(1);
    json!({
        "total": total,
        "page": page,
        "limit": limit,
        "totalPages": if total == 0 { 0 } else { (total + limit - 1) / limit },
    })
}

#[derive(Debug, Deserialize)]
struct PageQuery {
    #[serde(default = "default_page")]
    page: i64,
    #[serde(default = "default_limit_20")]
    limit: i64,
}

fn default_page() -> i64 {
    1
}

fn default_limit_20() -> i64 {
    20
}

impl PageQuery {
    fn offset(&self) -> i64 {
        (self.page.max(1) - 1) * self.limit.clamp(1, 500)
    }

    fn limit(&self) -> i64 {
        self.limit.clamp(1, 500)
    }
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

#[derive(Debug, Deserialize)]
struct AdjustBody {
    #[serde(default, rename = "inventoryId")]
    inventory_id: Option<String>,
    #[serde(default)]
    sku: Option<String>,
    #[serde(default, rename = "qtyChange")]
    qty_change: Option<i64>,
    #[serde(default)]
    reason: Option<String>,
}

async fn adjust_stock(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<AdjustBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::InventoryAdjust)?;
    user.require_app("wms")?;
    let qty_change = body
        .qty_change
        .ok_or_else(|| ApiError::BadRequest("Thiếu `qtyChange`.".to_string()))?;
    if qty_change == 0 {
        return Err(ApiError::BadRequest("`qtyChange` phải khác 0.".to_string()));
    }

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let inventory_id = match (body.inventory_id, body.sku) {
        (Some(id), _) if !id.trim().is_empty() => id.trim().to_string(),
        (None, Some(sku)) if !sku.trim().is_empty() => {
            let product_id: Option<String> =
                sqlx::query_scalar("SELECT id FROM products WHERE sku = $1")
                    .bind(sku.trim())
                    .fetch_optional(&mut **tx)
                    .await?;
            let product_id = match product_id {
                Some(id) => id,
                None => return Err(ApiError::NotFound),
            };
            match sqlx::query_scalar(
                "SELECT id FROM inventory WHERE product_id = $1 ORDER BY created_at ASC LIMIT 1",
            )
            .bind(&product_id)
            .fetch_optional(&mut **tx)
            .await?
            {
                Some(id) => id,
                None => return Err(ApiError::NotFound),
            }
        }
        _ => {
            return Err(ApiError::BadRequest(
                "Cần `inventoryId` hoặc `sku`.".to_string(),
            ));
        }
    };

    // INT4 trong schema: khai i64 làm sqlx từ chối decode -> 500.
    let row: Option<(String, i32, i32)> =
        sqlx::query_as("SELECT id, quantity_on_hand, version FROM inventory WHERE id = $1")
            .bind(&inventory_id)
            .fetch_optional(&mut **tx)
            .await?;
    let (inv_id, quantity_on_hand, version) = match row {
        Some(row) => row,
        None => return Err(ApiError::NotFound),
    };

    let new_balance = i64::from(quantity_on_hand) + qty_change;
    if new_balance < 0 {
        return Err(ApiError::BadRequest(
            "Số lượng kho không đủ để điều chỉnh.".to_string(),
        ));
    }

    let updated = sqlx::query(
        "UPDATE inventory SET quantity_on_hand = quantity_on_hand + $1, version = version + 1 \
         WHERE id = $2 AND version = $3",
    )
    .bind(qty_change)
    .bind(&inv_id)
    .bind(version)
    .execute(&mut **tx)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(ApiError::Conflict(
            "Inventory was modified by another transaction. Please reload.".to_string(),
        ));
    }

    let warehouse_id: String =
        sqlx::query_scalar("SELECT warehouse_id FROM inventory WHERE id = $1")
            .bind(&inv_id)
            .fetch_one(&mut **tx)
            .await?;
    let reason = body.reason.filter(|text| !text.trim().is_empty());

    sqlx::query(
        "INSERT INTO stock_movements (inventory_id, warehouse_id, transaction_type, \
         quantity_change, balance_after, reason_code, actor_id, id, updated_at) \
         VALUES ($1, $2, 'ADJUSTMENT', $3, $4, $5, $6, gen_random_uuid(), now())",
    )
    .bind(&inv_id)
    .bind(&warehouse_id)
    .bind(qty_change)
    .bind(new_balance)
    .bind(reason.as_deref())
    .bind(actor(&user))
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "INSERT INTO adjustments (inventory_id, warehouse_id, reason_code, quantity_change, created_by, id, updated_at) \
         VALUES ($1, $2, $3, $4, $5, gen_random_uuid(), now())",
    )
    .bind(&inv_id)
    .bind(&warehouse_id)
    .bind(reason.as_deref())
    .bind(qty_change)
    .bind(actor(&user))
    .execute(&mut **tx)
    .await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "INVENTORY_ADJUSTED", "Inventory")
            .with_resource(&inv_id)
            .with_old(json!({ "quantityOnHand": quantity_on_hand }))
            .with_new(json!({
                "quantityOnHand": new_balance,
                "qtyChange": qty_change,
                "reason": &reason,
                "warehouseId": &warehouse_id,
            })),
    )
    .await?;

    Ok(Json(json!({ "ok": true, "newBalance": new_balance })))
}

async fn list_adjustments(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<PageQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::InventoryRead)?;
    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM adjustments")
        .fetch_one(&mut **tx)
        .await?;

    let rows: Vec<AdjustmentRow> = sqlx::query_as(
        "SELECT a.id, a.inventory_id, a.warehouse_id, a.reason_code, a.quantity_change, \
         a.created_by, a.created_at, p.sku, p.name \
         FROM adjustments a \
         JOIN inventory i ON i.id = a.inventory_id \
         JOIN products p ON p.id = i.product_id \
         ORDER BY a.created_at DESC LIMIT $1 OFFSET $2",
    )
    .bind(query.limit())
    .bind(query.offset())
    .fetch_all(&mut **tx)
    .await?;

    let items: Vec<Value> = rows
        .into_iter()
        .map(
            |(
                id,
                inventory_id,
                warehouse_id,
                reason_code,
                quantity_change,
                created_by,
                created_at,
                sku,
                product_name,
            )| {
                json!({
                    "id": id,
                    "inventoryId": inventory_id,
                    "warehouseId": warehouse_id,
                    "reasonCode": reason_code,
                    "quantityChange": i64::from(quantity_change),
                    "createdBy": created_by,
                    "createdAt": created_at.to_rfc3339(),
                    "sku": sku,
                    "productName": product_name,
                })
            },
        )
        .collect();

    Ok(Json(
        json!({ "data": items, "meta": meta_json(query.page, query.limit(), total) }),
    ))
}

type AdjustmentRow = (
    String,
    String,
    String,
    Option<String>,
    DbInt,
    String,
    DbTime,
    String,
    String,
);

#[derive(Debug, Deserialize)]
struct CycleCountQuery {
    #[serde(default, rename = "warehouseId")]
    warehouse_id: String,
    #[serde(default = "default_page")]
    page: i64,
    #[serde(default = "default_limit_20")]
    limit: i64,
}

impl CycleCountQuery {
    fn offset(&self) -> i64 {
        (self.page.max(1) - 1) * self.limit.clamp(1, 500)
    }

    fn limit(&self) -> i64 {
        self.limit.clamp(1, 500)
    }
}

async fn list_cycle_counts(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<CycleCountQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::InventoryRead)?;
    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM cycle_counts WHERE deleted_at IS NULL \
         AND ($1 = '' OR warehouse_id = $1)",
    )
    .bind(query.warehouse_id.trim())
    .fetch_one(&mut **tx)
    .await?;

    let rows: Vec<CycleCountRow> = sqlx::query_as(
        "SELECT c.id, c.warehouse_id, c.status, c.scheduled_at, c.created_by, c.created_at, \
         c.updated_at, w.code, u.full_name \
         FROM cycle_counts c \
         JOIN warehouses w ON w.id = c.warehouse_id \
         LEFT JOIN tenant_users u ON u.id = c.created_by \
         WHERE c.deleted_at IS NULL AND ($1 = '' OR c.warehouse_id = $1) \
         ORDER BY c.created_at DESC LIMIT $2 OFFSET $3",
    )
    .bind(query.warehouse_id.trim())
    .bind(query.limit())
    .bind(query.offset())
    .fetch_all(&mut **tx)
    .await?;

    let items: Vec<Value> = rows
        .into_iter()
        .map(
            |(
                id,
                warehouse_id,
                status,
                scheduled_at,
                created_by,
                created_at,
                updated_at,
                warehouse_code,
                creator_name,
            )| {
                json!({
                    "id": id,
                    "warehouseId": warehouse_id,
                    "status": status,
                    "scheduledAt": scheduled_at.map(|time| time.to_rfc3339()),
                    "createdBy": created_by,
                    "createdAt": created_at.to_rfc3339(),
                    "updatedAt": updated_at.to_rfc3339(),
                    "warehouse": { "code": warehouse_code },
                    "creator": { "fullName": creator_name },
                })
            },
        )
        .collect();

    Ok(Json(
        json!({ "data": items, "meta": meta_json(query.page, query.limit(), total) }),
    ))
}

type CycleCountRow = (
    String,
    String,
    String,
    Option<DbTime>,
    String,
    DbTime,
    DbTime,
    String,
    Option<String>,
);

type CycleCountBaseRow = (
    String,
    String,
    String,
    Option<DbTime>,
    String,
    DbTime,
    DbTime,
);

fn cycle_count_json(
    (id, warehouse_id, status, scheduled_at, created_by, created_at, updated_at): CycleCountBaseRow,
) -> Value {
    json!({
        "id": id,
        "warehouseId": warehouse_id,
        "status": status,
        "scheduledAt": scheduled_at.map(|time| time.to_rfc3339()),
        "createdBy": created_by,
        "createdAt": created_at.to_rfc3339(),
        "updatedAt": updated_at.to_rfc3339(),
    })
}

#[derive(Debug, Deserialize)]
struct CreateCycleCountBody {
    #[serde(default, rename = "warehouseId")]
    warehouse_id: String,
    #[serde(default, rename = "scheduledAt")]
    scheduled_at: Option<DbTime>,
}

async fn create_cycle_count(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<CreateCycleCountBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("wms")?;
    if user.require(Permission::InventoryReceive).is_err()
        && user.require(Permission::InventoryAdjust).is_err()
    {
        return Err(ApiError::Forbidden);
    }
    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let warehouse_id = if body.warehouse_id.trim().is_empty() {
        let first: Option<String> =
            sqlx::query_scalar("SELECT id FROM warehouses ORDER BY created_at ASC LIMIT 1")
                .fetch_optional(&mut **tx)
                .await?;
        match first {
            Some(id) => id,
            None => return Err(ApiError::NotFound),
        }
    } else {
        body.warehouse_id.trim().to_string()
    };

    let row: CycleCountBaseRow = sqlx::query_as(
        "INSERT INTO cycle_counts (warehouse_id, status, scheduled_at, created_by, id, updated_at) \
         VALUES ($1, 'PENDING', $2, $3, gen_random_uuid(), now()) \
         RETURNING id, warehouse_id, status, scheduled_at, created_by, created_at, updated_at",
    )
    .bind(&warehouse_id)
    .bind(body.scheduled_at)
    .bind(actor(&user))
    .fetch_one(&mut **tx)
    .await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "CYCLE_COUNT_CREATED", "CycleCount")
            .with_resource(&row.0)
            .with_new(json!({
                "warehouseId": &row.1,
                "status": &row.2,
                "scheduledAt": row.3,
            })),
    )
    .await?;

    Ok(Json(cycle_count_json(row)))
}

fn cycle_count_transition(current: &str, next: &str) -> bool {
    match current {
        "PENDING" => next == "IN_PROGRESS",
        "IN_PROGRESS" => next == "COMPLETED",
        _ => false,
    }
}

#[derive(Debug, Deserialize)]
struct CycleCountStatusBody {
    status: String,
}

async fn cycle_count_status(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<CycleCountStatusBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("wms")?;
    if user.require(Permission::InventoryReceive).is_err()
        && user.require(Permission::InventoryAdjust).is_err()
    {
        return Err(ApiError::Forbidden);
    }
    if body.status.trim().is_empty() {
        return Err(ApiError::BadRequest("Thiếu `status`.".to_string()));
    }

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let current: Option<String> =
        sqlx::query_scalar("SELECT status FROM cycle_counts WHERE id = $1 AND deleted_at IS NULL")
            .bind(&id)
            .fetch_optional(&mut **tx)
            .await?;
    let current = match current {
        Some(status) => status,
        None => return Err(ApiError::NotFound),
    };

    if !cycle_count_transition(current.as_str(), body.status.trim()) {
        return Err(ApiError::BadRequest(
            "Chỉ chuyển tiến PENDING → IN_PROGRESS → COMPLETED.".to_string(),
        ));
    }

    let row: CycleCountBaseRow = sqlx::query_as(
        "UPDATE cycle_counts SET status = $1, updated_at = now() \
         WHERE id = $2 AND deleted_at IS NULL \
         RETURNING id, warehouse_id, status, scheduled_at, created_by, created_at, updated_at",
    )
    .bind(body.status.trim())
    .bind(&id)
    .fetch_one(&mut **tx)
    .await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "CYCLE_COUNT_UPDATED", "CycleCount")
            .with_resource(&id)
            .with_old(json!({ "status": current }))
            .with_new(json!({ "status": body.status.trim() })),
    )
    .await?;

    Ok(Json(cycle_count_json(row)))
}

#[derive(Debug, Deserialize)]
struct LedgerQuery {
    #[serde(default, rename = "warehouseId")]
    warehouse_id: String,
    #[serde(default, rename = "productId")]
    product_id: String,
    #[serde(default = "default_page")]
    page: i64,
    #[serde(default = "default_limit_20")]
    limit: i64,
}

impl LedgerQuery {
    fn offset(&self) -> i64 {
        (self.page.max(1) - 1) * self.limit.clamp(1, 500)
    }

    fn limit(&self) -> i64 {
        self.limit.clamp(1, 500)
    }
}

async fn list_ledger(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<LedgerQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::InventoryRead)?;
    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let filters = "JOIN inventory i ON i.id = m.inventory_id \
                   JOIN products p ON p.id = i.product_id \
                   JOIN bins b ON b.id = i.bin_id \
                   JOIN warehouses w ON w.id = m.warehouse_id \
                   WHERE ($1 = '' OR m.warehouse_id = $1) AND ($2 = '' OR i.product_id = $2)";

    let total: i64 =
        sqlx::query_scalar(&format!("SELECT count(*) FROM stock_movements m {filters}"))
            .bind(query.warehouse_id.trim())
            .bind(query.product_id.trim())
            .fetch_one(&mut **tx)
            .await?;

    let rows: Vec<LedgerRow> = sqlx::query_as(
        "SELECT m.id, m.inventory_id, m.warehouse_id, m.transaction_type, m.quantity_change, \
         m.balance_after, m.reference_document, m.reason_code, m.actor_id, m.created_at, \
         m.tenant_id, m.updated_at, \
         (to_jsonb(i) || jsonb_build_object( \
           'product', to_jsonb(p), 'bin', to_jsonb(b) \
         )) AS inventory_json, \
         to_jsonb(w) AS warehouse_json \
         FROM stock_movements m \
         JOIN inventory i ON i.id = m.inventory_id \
         JOIN products p ON p.id = i.product_id \
         JOIN bins b ON b.id = i.bin_id \
         JOIN warehouses w ON w.id = m.warehouse_id \
         WHERE ($1 = '' OR m.warehouse_id = $1) AND ($2 = '' OR i.product_id = $2) \
         ORDER BY m.created_at DESC LIMIT $3 OFFSET $4",
    )
    .bind(query.warehouse_id.trim())
    .bind(query.product_id.trim())
    .bind(query.limit())
    .bind(query.offset())
    .fetch_all(&mut **tx)
    .await?;

    let items: Vec<Value> = rows
        .into_iter()
        .map(
            |(
                id,
                inventory_id,
                warehouse_id,
                transaction_type,
                quantity_change,
                balance_after,
                reference_document,
                reason_code,
                actor_id,
                created_at,
                tenant_id,
                updated_at,
                inventory_json,
                warehouse_json,
            )| {
                let inventory = camelize(inventory_json);
                let warehouse = camelize(warehouse_json);

                json!({
                    "id": id,
                    "inventoryId": inventory_id,
                    "warehouseId": warehouse_id,
                    "transactionType": transaction_type,
                    "quantityChange": i64::from(quantity_change),
                    "balanceAfter": i64::from(balance_after),
                    "referenceDocument": reference_document,
                    "reasonCode": reason_code,
                    "actorId": actor_id,
                    "createdAt": created_at.to_rfc3339(),
                    "tenantId": tenant_id,
                    "updatedAt": updated_at.map_or(Value::Null, crate::routes::support::iso),

                    "inventory": inventory,
                    "warehouse": warehouse,
                })
            },
        )
        .collect();

    Ok(Json(
        json!({ "data": items, "meta": meta_json(query.page, query.limit(), total) }),
    ))
}

type LedgerRow = (
    String,
    String,
    String,
    String,
    DbInt,
    DbInt,
    Option<String>,
    Option<String>,
    String,
    DbTime,
    String,
    Option<DbTime>,
    Value,
    Value,
);

#[derive(Debug, Deserialize)]
struct PutawayBody {
    sku: String,
    quantity: i64,
}

struct BinCandidate {
    id: String,
    barcode: String,
    warehouse_id: String,
    warehouse_code: String,
    warehouse_name: String,
    zone_code: String,
    max_weight_kg: f64,
    max_volume_cbm: f64,
    on_hand: i64,
}

type BinRow = (String, String, String, String, String, String, f64, f64);

/// Danh sách bin còn chỗ để cất hàng — dữ liệu cho trang "Cất hàng thông minh".
///
/// Trước đây portal gọi `GET /inventory/putaway` nhưng backend chỉ có bản POST
/// `putaway-suggestion`, nên trang luôn 404.
#[derive(Debug, Deserialize)]
struct BinListQuery {
    #[serde(default)]
    limit: Option<i64>,
    #[serde(default)]
    page: Option<i64>,
}

impl BinListQuery {
    fn limit(&self) -> i64 {
        self.limit.unwrap_or(200).clamp(1, 500)
    }

    fn offset(&self) -> i64 {
        let page = self.page.unwrap_or(1).max(1);
        (page - 1) * self.limit()
    }
}

async fn list_putaway_bins(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<BinListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::InventoryRead)?;
    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let rows: Vec<BinRow> = sqlx::query_as(
        "SELECT b.id, b.barcode, b.warehouse_id, w.code, w.name, z.code, \
         b.max_weight_kg::float8, b.max_volume_cbm::float8 \
         FROM bins b \
         JOIN warehouses w ON w.id = b.warehouse_id AND w.status = 'ACTIVE' AND w.deleted_at IS NULL \
         JOIN racks r ON r.id = b.rack_id \
         JOIN zones z ON z.id = r.zone_id \
         ORDER BY b.barcode LIMIT $1 OFFSET $2",
    )
    .bind(query.limit())
    .bind(query.offset())
    .fetch_all(&mut **tx)
    .await?;

    let items: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            let used: (f64,) = (0.0,);
            let _ = used;
            json!({
                "id": row.0,
                "binCode": row.1,
                "warehouseId": row.2,
                "warehouseCode": row.3,
                "warehouseName": row.4,
                "zone": row.5,
                "maxWeightKg": row.6,
                "maxVolumeCbm": row.7,
            })
        })
        .collect();

    Ok(Json(Value::Array(items)))
}

/// SKU dưới định mức tồn — dữ liệu cho trang "Cảnh báo tồn kho".
///
/// Trước đây portal gọi `GET /inventory/stock-alerts` và nhận 404, nên trang
/// "Cảnh báo" thực chất hiển thị toàn bộ tồn kho.
async fn list_stock_alerts(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::InventoryRead)?;
    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    // `products` không có cột định mức tồn, nên dùng cùng ngưỡng 10 mà
    // dashboard platform đang dùng (`inventoryAlerts`). Đổi ngưỡng thì đổi cả
    // hai nơi để hai màn hình không lệch nhau.
    const MIN_QUANTITY: i64 = 10;

    let rows: Vec<(String, String, String, i32, String, String)> = sqlx::query_as(
        "SELECT p.sku, p.name, i.warehouse_id, i.quantity_on_hand, w.code, i.id \
         FROM inventory i \
         JOIN products p ON p.id = i.product_id AND p.deleted_at IS NULL \
         JOIN warehouses w ON w.id = i.warehouse_id AND w.deleted_at IS NULL \
         WHERE i.quantity_on_hand < $1 \
         ORDER BY i.quantity_on_hand ASC LIMIT 200",
    )
    .bind(MIN_QUANTITY)
    .fetch_all(&mut **tx)
    .await?;

    let items: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            json!({
                "id": row.5,
                "sku": row.0,
                "name": row.1,
                "warehouseId": row.2,
                "quantityOnHand": row.3,
                "minQuantity": MIN_QUANTITY,
                "warehouseCode": row.4,
                "shortage": (MIN_QUANTITY - i64::from(row.3)).max(0),
            })
        })
        .collect();

    Ok(Json(Value::Array(items)))
}

async fn putaway_suggestion(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<PutawayBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("wms")?;
    user.require(Permission::InventoryRead)?;
    if body.sku.trim().is_empty() {
        return Err(ApiError::BadRequest("Thiếu `sku`.".to_string()));
    }
    if body.quantity < 1 {
        return Err(ApiError::BadRequest("`quantity` phải >= 1.".to_string()));
    }

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let product: Option<(String, f64, f64)> = sqlx::query_as(
        "SELECT id, weight_kg::float8, volume_cbm::float8 FROM products WHERE sku = $1",
    )
    .bind(body.sku.trim())
    .fetch_optional(&mut **tx)
    .await?;
    let (product_id, unit_weight_kg, unit_volume_cbm) = match product {
        Some(row) => row,
        None => return Err(ApiError::NotFound),
    };

    let bins: Vec<BinRow> = sqlx::query_as(
        "SELECT b.id, b.barcode, b.warehouse_id, w.code, w.name, z.code, \
         b.max_weight_kg::float8, b.max_volume_cbm::float8 \
         FROM bins b \
         JOIN warehouses w ON w.id = b.warehouse_id AND w.status = 'ACTIVE' AND w.deleted_at IS NULL \
         JOIN racks r ON r.id = b.rack_id \
         JOIN zones z ON z.id = r.zone_id",
    )
    .fetch_all(&mut **tx)
    .await?;

    if bins.is_empty() {
        return Ok(Json(json!({
            "bin": Value::Null,
            "warehouse": Value::Null,
            "binCode": "",
            "warehouseCode": "",
            "zone": "",
            "remainingVolume": 0,
            "availableWeightKg": 0,
            "sufficient": false,
            "requestedQuantity": body.quantity,
            "reason": "Không có kho ACTIVE nào có bin để cất hàng",
        })));
    }

    // `sum(integer)` trả `bigint`, nhưng `coalesce(sum(...), 0)` bị suy về
    // `integer` vì hằng `0` là int4 -> phải cast rõ để không lệch kiểu.
    let stock_rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT bin_id, coalesce(sum(quantity_on_hand), 0)::int8 FROM inventory \
         WHERE product_id = $1 GROUP BY bin_id",
    )
    .bind(&product_id)
    .fetch_all(&mut **tx)
    .await?;
    let stock_by_bin: std::collections::HashMap<String, i64> = stock_rows.into_iter().collect();

    let mut candidates: Vec<BinCandidate> = bins
        .into_iter()
        .map(
            |(
                id,
                barcode,
                warehouse_id,
                warehouse_code,
                warehouse_name,
                zone_code,
                max_weight_kg,
                max_volume_cbm,
            )| {
                let on_hand = stock_by_bin.get(&id).copied().unwrap_or(0);
                BinCandidate {
                    id,
                    barcode,
                    warehouse_id,
                    warehouse_code,
                    warehouse_name,
                    zone_code,
                    max_weight_kg,
                    max_volume_cbm,
                    on_hand,
                }
            },
        )
        .collect();

    candidates.sort_by(|a, b| {
        let remaining = |candidate: &BinCandidate| {
            candidate.max_weight_kg - candidate.on_hand as f64 * unit_weight_kg
        };
        remaining(b)
            .partial_cmp(&remaining(a))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.barcode.cmp(&b.barcode))
    });

    let best = &candidates[0];
    let current_weight_kg = best.on_hand as f64 * unit_weight_kg;
    let current_volume_cbm = best.on_hand as f64 * unit_volume_cbm;
    let remaining_weight_kg = (best.max_weight_kg - current_weight_kg).max(0.0);
    let remaining_volume_cbm = (best.max_volume_cbm - current_volume_cbm).max(0.0);
    let available_weight_kg = round3(remaining_weight_kg);
    let requested_weight_kg = unit_weight_kg * body.quantity as f64;
    let sufficient = if requested_weight_kg > 0.0 {
        remaining_weight_kg >= requested_weight_kg
    } else {
        available_weight_kg > 0.0
    };

    Ok(Json(json!({
        "bin": {
            "id": best.id,
            "code": best.barcode,
            "warehouseId": best.warehouse_id,
            "zone": best.zone_code,
        },
        "warehouse": {
            "id": best.warehouse_id,
            "code": best.warehouse_code,
            "name": best.warehouse_name,
        },
        "binCode": best.barcode,
        "warehouseCode": best.warehouse_code,
        "zone": best.zone_code,
        "remainingVolume": round3(remaining_volume_cbm),
        "availableWeightKg": available_weight_kg,
        "sufficient": sufficient,
        "requestedQuantity": body.quantity,
    })))
}

#[derive(Debug, Deserialize)]
struct ReceiveBody {
    #[serde(default)]
    sku: String,
    #[serde(default, rename = "binBarcode")]
    bin_barcode: String,
    #[serde(default, rename = "warehouseId")]
    warehouse_id: String,
    #[serde(default, rename = "binId")]
    bin_id: String,
    #[serde(default, rename = "productId")]
    product_id: String,
    #[serde(default)]
    quantity: Option<i64>,
    #[serde(default)]
    reason: String,
}

async fn receive_stock(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<ReceiveBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("wms")?;
    if user.require(Permission::InventoryReceive).is_err()
        && user.require(Permission::InventoryAdjust).is_err()
    {
        return Err(ApiError::Forbidden);
    }
    let quantity = body
        .quantity
        .ok_or_else(|| ApiError::BadRequest("Thiếu `quantity`.".to_string()))?;
    if quantity <= 0 {
        return Err(ApiError::Conflict(
            "Receive quantity must be > 0".to_string(),
        ));
    }

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let mut warehouse_id = body.warehouse_id.trim().to_string();
    let mut bin_id = body.bin_id.trim().to_string();
    let mut product_id = body.product_id.trim().to_string();

    if !body.sku.trim().is_empty() && product_id.is_empty() {
        let found: Option<String> = sqlx::query_scalar("SELECT id FROM products WHERE sku = $1")
            .bind(body.sku.trim())
            .fetch_optional(&mut **tx)
            .await?;
        match found {
            Some(id) => product_id = id,
            None => return Err(ApiError::NotFound),
        }
    }

    if !body.bin_barcode.trim().is_empty() && bin_id.is_empty() {
        let found: Option<(String, String)> =
            sqlx::query_as("SELECT id, warehouse_id FROM bins WHERE barcode = $1")
                .bind(body.bin_barcode.trim())
                .fetch_optional(&mut **tx)
                .await?;
        match found {
            Some((id, warehouse)) => {
                bin_id = id;
                warehouse_id = warehouse;
            }
            None => return Err(ApiError::NotFound),
        }
    }

    if warehouse_id.is_empty() || bin_id.is_empty() || product_id.is_empty() {
        return Err(ApiError::NotFound);
    }

    // `quantity_on_hand` và `version` là INT4 trong schema; khai i64 làm sqlx
    // từ chối decode và route trả 500 ngay khi đã có dòng tồn cho SKU đó.
    let existing: Option<(String, i32, i32)> = sqlx::query_as(
        "SELECT id, quantity_on_hand, version FROM inventory \
         WHERE warehouse_id = $1 AND bin_id = $2 AND product_id = $3 \
         AND batch_number IS NULL AND lpn IS NULL",
    )
    .bind(&warehouse_id)
    .bind(&bin_id)
    .bind(&product_id)
    .fetch_optional(&mut **tx)
    .await?;

    let (inv_id, new_balance) = match existing {
        Some((id, on_hand, version)) => {
            let updated = sqlx::query(
                "UPDATE inventory SET quantity_on_hand = quantity_on_hand + $1, version = version + 1 \
                 WHERE id = $2 AND version = $3",
            )
            .bind(quantity)
            .bind(&id)
            .bind(version)
            .execute(&mut **tx)
            .await?;
            if updated.rows_affected() == 0 {
                return Err(ApiError::Conflict(
                    "Inventory was modified by another transaction. Please reload.".to_string(),
                ));
            }
            (id, i64::from(on_hand) + quantity)
        }
        None => {
            let id: String = sqlx::query_scalar(
                "INSERT INTO inventory (warehouse_id, bin_id, product_id, quantity_on_hand, version, id, updated_at) \
                 VALUES ($1, $2, $3, $4, 1, gen_random_uuid(), now()) RETURNING id",
            )
            .bind(&warehouse_id)
            .bind(&bin_id)
            .bind(&product_id)
            .bind(quantity)
            .fetch_one(&mut **tx)
            .await?;
            (id, quantity)
        }
    };

    sqlx::query(
        "INSERT INTO stock_movements (inventory_id, warehouse_id, transaction_type, \
         quantity_change, balance_after, reason_code, actor_id, id, updated_at) \
         VALUES ($1, $2, 'RECEIPT', $3, $4, $5, $6, gen_random_uuid(), now())",
    )
    .bind(&inv_id)
    .bind(&warehouse_id)
    .bind(quantity)
    .bind(new_balance)
    .bind(if body.reason.trim().is_empty() {
        "RECEIVE"
    } else {
        body.reason.trim()
    })
    .bind(actor(&user))
    .execute(&mut **tx)
    .await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "INVENTORY_RECEIVED", "Inventory")
            .with_resource(&inv_id)
            .with_new(json!({
                "quantity": quantity,
                "newBalance": new_balance,
                "warehouseId": &warehouse_id,
                "binId": &bin_id,
                "productId": &product_id,
                "reason": body.reason.trim(),
            })),
    )
    .await?;

    Ok(Json(
        json!({ "ok": true, "inventoryId": inv_id, "newBalance": new_balance }),
    ))
}

async fn inventory_summary(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::InventoryRead)?;
    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let (total_skus, inventory_records, warehouses, in_stock): (i64, i64, i64, i64) =
        sqlx::query_as(
            "SELECT \
               (SELECT count(*) FROM products WHERE deleted_at IS NULL), \
               (SELECT count(*) FROM inventory), \
               (SELECT count(*) FROM warehouses WHERE deleted_at IS NULL), \
               (SELECT count(DISTINCT product_id) FROM inventory WHERE quantity_on_hand > 0)",
        )
        .fetch_one(&mut **tx)
        .await?;

    Ok(Json(json!({
        "totalSkus": total_skus,
        "outOfStockSkus": (total_skus - in_stock).max(0),
        "inventoryRecords": inventory_records,
        "warehouses": warehouses,
    })))
}

#[derive(Debug, Deserialize)]
struct TransferBody {
    #[serde(default)]
    barcode: String,
    #[serde(default, rename = "sourceBin")]
    source_bin: String,
    #[serde(default, rename = "destBin")]
    dest_bin: String,
    #[serde(default, rename = "sourceInventoryId")]
    source_inventory_id: String,
    #[serde(default, rename = "targetBinId")]
    target_bin_id: String,
    #[serde(default)]
    quantity: Option<i64>,
    #[serde(default)]
    reason: String,
}

type SourceInvRow = (
    String,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    i32,
    i32,
);

async fn transfer_stock(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<TransferBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::InventoryAdjust)?;
    user.require_app("wms")?;
    let quantity = body
        .quantity
        .ok_or_else(|| ApiError::BadRequest("Thiếu `quantity`.".to_string()))?;
    if quantity <= 0 {
        return Err(ApiError::Conflict(
            "Transfer quantity must be > 0".to_string(),
        ));
    }

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let mut source_inventory_id = body.source_inventory_id.trim().to_string();
    if !body.barcode.trim().is_empty() && !body.source_bin.trim().is_empty() {
        let product_id: Option<String> =
            sqlx::query_scalar("SELECT id FROM products WHERE barcode = $1 OR sku = $1")
                .bind(body.barcode.trim())
                .fetch_optional(&mut **tx)
                .await?;
        let product_id = match product_id {
            Some(id) => id,
            None => return Err(ApiError::NotFound),
        };
        let src_bin_id: Option<String> =
            sqlx::query_scalar("SELECT id FROM bins WHERE barcode = $1")
                .bind(body.source_bin.trim())
                .fetch_optional(&mut **tx)
                .await?;
        let src_bin_id = match src_bin_id {
            Some(id) => id,
            None => return Err(ApiError::NotFound),
        };
        let inv_id: Option<String> =
            sqlx::query_scalar("SELECT id FROM inventory WHERE product_id = $1 AND bin_id = $2")
                .bind(&product_id)
                .bind(&src_bin_id)
                .fetch_optional(&mut **tx)
                .await?;
        match inv_id {
            Some(id) => source_inventory_id = id,
            None => return Err(ApiError::NotFound),
        }
    }

    let mut target_bin_id = body.target_bin_id.trim().to_string();
    if !body.dest_bin.trim().is_empty() {
        let dst_bin_id: Option<String> =
            sqlx::query_scalar("SELECT id FROM bins WHERE barcode = $1")
                .bind(body.dest_bin.trim())
                .fetch_optional(&mut **tx)
                .await?;
        match dst_bin_id {
            Some(id) => target_bin_id = id,
            None => return Err(ApiError::NotFound),
        }
    }

    if source_inventory_id.is_empty() || target_bin_id.is_empty() {
        return Err(ApiError::NotFound);
    }

    let source: Option<SourceInvRow> = sqlx::query_as(
        "SELECT id, warehouse_id, product_id, bin_id, batch_number, lpn, \
         quantity_on_hand, version FROM inventory WHERE id = $1",
    )
    .bind(&source_inventory_id)
    .fetch_optional(&mut **tx)
    .await?;
    let (
        source_id,
        source_warehouse_id,
        product_id,
        _source_bin_id,
        batch_number,
        lpn,
        source_on_hand,
        source_version,
    ) = match source {
        Some(row) => row,
        None => return Err(ApiError::NotFound),
    };

    if i64::from(source_on_hand) < quantity {
        return Err(ApiError::Conflict(
            "Insufficient stock in source bin".to_string(),
        ));
    }

    let deducted = sqlx::query(
        "UPDATE inventory SET quantity_on_hand = quantity_on_hand - $1, version = version + 1 \
         WHERE id = $2 AND version = $3",
    )
    .bind(quantity)
    .bind(&source_id)
    .bind(source_version)
    .execute(&mut **tx)
    .await?;
    if deducted.rows_affected() == 0 {
        return Err(ApiError::Conflict(
            "Source inventory was modified by another transaction. Please reload.".to_string(),
        ));
    }
    let source_balance = i64::from(source_on_hand) - quantity;

    let target: Option<(String, i32, i32)> = sqlx::query_as(
        "SELECT id, quantity_on_hand, version FROM inventory \
         WHERE warehouse_id = $1 AND bin_id = $2 AND product_id = $3 \
         AND batch_number IS NOT DISTINCT FROM $4 AND lpn IS NOT DISTINCT FROM $5",
    )
    .bind(&source_warehouse_id)
    .bind(&target_bin_id)
    .bind(&product_id)
    .bind(&batch_number)
    .bind(&lpn)
    .fetch_optional(&mut **tx)
    .await?;

    let (target_id, target_balance) = match target {
        Some((id, on_hand, version)) => {
            let updated = sqlx::query(
                "UPDATE inventory SET quantity_on_hand = quantity_on_hand + $1, version = version + 1 \
                 WHERE id = $2 AND version = $3",
            )
            .bind(quantity)
            .bind(&id)
            .bind(version)
            .execute(&mut **tx)
            .await?;
            if updated.rows_affected() == 0 {
                return Err(ApiError::Conflict(
                    "Target inventory was modified by another transaction. Please reload."
                        .to_string(),
                ));
            }
            (id, i64::from(on_hand) + quantity)
        }
        None => {
            let id: String = sqlx::query_scalar(
                "INSERT INTO inventory (warehouse_id, bin_id, product_id, batch_number, lpn, \
                 quantity_on_hand, version, id, updated_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, 1, gen_random_uuid(), now()) RETURNING id",
            )
            .bind(&source_warehouse_id)
            .bind(&target_bin_id)
            .bind(&product_id)
            .bind(&batch_number)
            .bind(&lpn)
            .bind(quantity)
            .fetch_one(&mut **tx)
            .await?;
            (id, quantity)
        }
    };

    let reason = if body.reason.trim().is_empty() {
        "TRANSFER"
    } else {
        body.reason.trim()
    };
    sqlx::query(
        "INSERT INTO stock_movements (inventory_id, warehouse_id, transaction_type, \
         quantity_change, balance_after, reason_code, actor_id, id, updated_at) \
         VALUES ($1, $2, 'TRANSFER_OUT', -$3, $4, $5, $6, gen_random_uuid(), now())",
    )
    .bind(&source_id)
    .bind(&source_warehouse_id)
    .bind(quantity)
    .bind(source_balance)
    .bind(reason)
    .bind(actor(&user))
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "INSERT INTO stock_movements (inventory_id, warehouse_id, transaction_type, \
         quantity_change, balance_after, reason_code, actor_id, id, updated_at) \
         VALUES ($1, $2, 'TRANSFER_IN', $3, $4, $5, $6, gen_random_uuid(), now())",
    )
    .bind(&target_id)
    .bind(&source_warehouse_id)
    .bind(quantity)
    .bind(target_balance)
    .bind(reason)
    .bind(actor(&user))
    .execute(&mut **tx)
    .await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "INVENTORY_TRANSFERRED", "Inventory")
            .with_resource(&source_id)
            .with_new(json!({
                "sourceInventoryId": &source_id,
                "targetInventoryId": &target_id,
                "productId": &product_id,
                "quantity": quantity,
                "sourceBalance": source_balance,
                "targetBalance": target_balance,
                "reason": reason,
            })),
    )
    .await?;

    Ok(Json(json!({
        "ok": true,
        "sourceBalance": source_balance,
        "targetBalance": target_balance,
    })))
}

#[derive(Debug, Deserialize)]
struct EquipmentCheckoutBody {
    #[serde(default, rename = "warehouseId")]
    warehouse_id: String,
    #[serde(default, rename = "equipmentCode")]
    equipment_code: String,
}

type EquipmentRow = (
    String,
    String,
    String,
    String,
    DbTime,
    Option<DbTime>,
    String,
    DbTime,
    DbTime,
);

fn equipment_json(
    (
        id,
        warehouse_id,
        equipment_code,
        staff_id,
        checked_out_at,
        returned_at,
        status,
        created_at,
        updated_at,
    ): EquipmentRow,
) -> Value {
    json!({
        "id": id,
        "warehouseId": warehouse_id,
        "equipmentCode": equipment_code,
        "staffId": staff_id,
        "checkedOutAt": checked_out_at.to_rfc3339(),
        "returnedAt": returned_at.map(|time| time.to_rfc3339()),
        "status": status,
        "createdAt": created_at.to_rfc3339(),
        "updatedAt": updated_at.to_rfc3339(),
    })
}

async fn equipment_checkout(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<EquipmentCheckoutBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::OpsEquipment)?;
    user.require_app("wms")?;
    if body.equipment_code.trim().is_empty() {
        return Err(ApiError::BadRequest("Thiếu `equipmentCode`.".to_string()));
    }

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let warehouse_id = resolve_warehouse(tx, body.warehouse_id.trim()).await?;

    let row: EquipmentRow = sqlx::query_as(
        "INSERT INTO equipment_checkout (warehouse_id, equipment_code, staff_id, status, id, updated_at) \
         VALUES ($1, $2, $3, 'OUT', gen_random_uuid(), now()) \
         RETURNING id, warehouse_id, equipment_code, staff_id, checked_out_at, returned_at, \
                   status, created_at, updated_at",
    )
    .bind(&warehouse_id)
    .bind(body.equipment_code.trim())
    .bind(actor(&user))
    .fetch_one(&mut **tx)
    .await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "EQUIPMENT_CHECKED_OUT", "Equipment")
            .with_resource(&row.0)
            .with_new(json!({
                "equipmentCode": &row.2,
                "warehouseId": &row.1,
                "status": "OUT",
            })),
    )
    .await?;

    Ok(Json(equipment_json(row)))
}

async fn equipment_return(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::OpsEquipment)?;
    user.require_app("wms")?;
    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: Option<EquipmentRow> = sqlx::query_as(
        "UPDATE equipment_checkout SET returned_at = now(), status = 'RETURNED', updated_at = now() \
         WHERE id = $1 \
         RETURNING id, warehouse_id, equipment_code, staff_id, checked_out_at, returned_at, \
                   status, created_at, updated_at",
    )
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    match row {
        Some(row) => {
            audit::record(
                tx,
                Entry::new(&user, &ip, "EQUIPMENT_RETURNED", "Equipment")
                    .with_resource(&row.0)
                    .with_old(json!({ "status": "OUT" }))
                    .with_new(json!({ "status": "RETURNED", "equipmentCode": &row.2 })),
            )
            .await?;
            Ok(Json(equipment_json(row)))
        }
        None => Err(ApiError::NotFound),
    }
}

async fn equipment_logs(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::InventoryRead)?;
    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    // sqlx không decode được tuple lồng (`(EquipmentRow, String)`), nên liệt kê
    // phẳng 10 cột rồi tự ghép lại. Tuple lồng từng làm route này luôn 500.
    type EquipmentLogRow = (
        String,
        String,
        String,
        String,
        DbTime,
        Option<DbTime>,
        String,
        DbTime,
        DbTime,
        String,
    );

    let rows: Vec<EquipmentLogRow> = sqlx::query_as(
        "SELECT e.id, e.warehouse_id, e.equipment_code, e.staff_id, e.checked_out_at, e.returned_at, \
         e.status, e.created_at, e.updated_at, w.code \
         FROM equipment_checkout e JOIN warehouses w ON w.id = e.warehouse_id \
         ORDER BY e.checked_out_at DESC LIMIT 50",
    )
    .fetch_all(&mut **tx)
    .await?;

    let items: Vec<Value> = rows
        .into_iter()
        .map(
            |(
                id,
                warehouse_id,
                equipment_code,
                staff_id,
                checked_out_at,
                returned_at,
                status,
                created_at,
                updated_at,
                warehouse_code,
            )| {
                let base = equipment_json((
                    id,
                    warehouse_id,
                    equipment_code,
                    staff_id,
                    checked_out_at,
                    returned_at,
                    status,
                    created_at,
                    updated_at,
                ));
                let mut map = base.as_object().cloned().unwrap_or_default();
                map.insert("warehouse".to_string(), json!({ "code": warehouse_code }));
                Value::Object(map)
            },
        )
        .collect();

    Ok(Json(Value::Array(items)))
}

#[derive(Debug, Deserialize)]
struct PackLogBody {
    #[serde(default)]
    barcode: String,
    #[serde(default, rename = "warehouseId")]
    warehouse_id: String,
    #[serde(default, rename = "orderId")]
    order_id: Option<String>,
    #[serde(default, rename = "weightGrams")]
    weight_grams: Option<i64>,
    #[serde(default, rename = "dimensionCm")]
    dimension_cm: Option<String>,
    #[serde(default, rename = "deviceId")]
    device_id: Option<String>,
}

type PackLogRow = (
    String,
    String,
    Option<String>,
    Option<i32>,
    Option<String>,
    Option<String>,
    DbTime,
);

async fn create_pack_log(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<PackLogBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::PackStationScan)?;
    user.require_app("pack")?;
    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let mut order_id = body.order_id.filter(|id| !id.trim().is_empty());
    if order_id.is_none() && !body.barcode.trim().is_empty() {
        let found: Option<String> = sqlx::query_scalar(
            "SELECT id FROM orders WHERE tracking_code = $1 OR client_order_ref = $1 \
             ORDER BY created_at DESC LIMIT 1",
        )
        .bind(body.barcode.trim())
        .fetch_optional(&mut **tx)
        .await?;
        order_id = found;
    }

    let warehouse_id = resolve_warehouse(tx, body.warehouse_id.trim()).await?;

    let row: PackLogRow = sqlx::query_as(
        "INSERT INTO pack_station_logs (warehouse_id, order_id, weight_grams, dimension_cm, device_id, id) \
         VALUES ($1, $2, $3, $4, $5, gen_random_uuid()) \
         RETURNING id, warehouse_id, order_id, weight_grams, dimension_cm, device_id, created_at",
    )
    .bind(&warehouse_id)
    .bind(order_id.as_deref())
    .bind(body.weight_grams)
    .bind(body.dimension_cm.filter(|text| !text.trim().is_empty()))
    .bind(body.device_id.filter(|text| !text.trim().is_empty()))
    .fetch_one(&mut **tx)
    .await?;

    let (id, warehouse_row_id, order_row_id, weight_grams, dimension_cm, device_id, created_at) =
        row;

    let order_info: Option<(String, String)> = match &order_row_id {
        Some(order_id) => {
            sqlx::query_as("SELECT tracking_code, status FROM orders WHERE id = $1")
                .bind(order_id)
                .fetch_optional(&mut **tx)
                .await?
        }
        None => None,
    };
    let warehouse_info: Option<(String, String)> =
        sqlx::query_as("SELECT name, code FROM warehouses WHERE id = $1")
            .bind(&warehouse_row_id)
            .fetch_optional(&mut **tx)
            .await?;

    Ok(Json(json!({
        "id": id,
        "warehouseId": warehouse_row_id,
        "orderId": order_row_id,
        "weightGrams": weight_grams,
        "dimensionCm": dimension_cm,
        "deviceId": device_id,
        "createdAt": created_at.to_rfc3339(),
        "order": order_info.map(|(tracking_code, status)| json!({
            "trackingCode": tracking_code,
            "status": status,
        })),
        "warehouse": warehouse_info.map(|(name, code)| json!({
            "name": name,
            "code": code,
        })),
    })))
}

#[derive(Debug, Deserialize)]
struct PackLogQuery {
    #[serde(default)]
    limit: Option<i64>,
}

async fn list_pack_logs(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<PackLogQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::InventoryRead)?;
    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let limit = query.limit.unwrap_or(100).clamp(1, 200);

    let rows: Vec<PackLogListItemRow> = sqlx::query_as(
        "SELECT p.id, p.warehouse_id, p.order_id, p.weight_grams, p.dimension_cm, p.device_id, \
         p.created_at, o.tracking_code, o.status, w.name, w.code \
         FROM pack_station_logs p \
         LEFT JOIN orders o ON o.id = p.order_id \
         JOIN warehouses w ON w.id = p.warehouse_id \
         ORDER BY p.created_at DESC LIMIT $1",
    )
    .bind(limit)
    .fetch_all(&mut **tx)
    .await?;

    let items: Vec<Value> = rows
        .into_iter()
        .map(
            |(
                id,
                warehouse_id,
                order_id,
                weight_grams,
                dimension_cm,
                device_id,
                created_at,
                tracking_code,
                order_status,
                warehouse_name,
                warehouse_code,
            )| {
                json!({
                    "id": id,
                    "warehouseId": warehouse_id,
                    "orderId": order_id,
                    "weightGrams": weight_grams,
                    "dimensionCm": dimension_cm,
                    "deviceId": device_id,
                    "createdAt": created_at.to_rfc3339(),
                    "order": tracking_code.map(|code| json!({
                        "trackingCode": code,
                        "status": order_status,
                    })),
                    "warehouse": json!({
                        "name": warehouse_name,
                        "code": warehouse_code,
                    }),
                })
            },
        )
        .collect();

    Ok(Json(Value::Array(items)))
}

type PackLogListItemRow = (
    String,
    String,
    Option<String>,
    Option<i32>,
    Option<String>,
    Option<String>,
    DbTime,
    Option<String>,
    Option<String>,
    String,
    String,
);

#[derive(Debug, Deserialize)]
struct ShiftStartBody {
    #[serde(default, rename = "warehouseId")]
    warehouse_id: String,
}

type ShiftRow = (
    String,
    String,
    String,
    DbTime,
    Option<DbTime>,
    String,
    DbTime,
    DbTime,
);

fn shift_json(
    (id, warehouse_id, staff_id, shift_start, shift_end, status, created_at, updated_at): ShiftRow,
) -> Value {
    json!({
        "id": id,
        "warehouseId": warehouse_id,
        "staffId": staff_id,
        "shiftStart": shift_start.to_rfc3339(),
        "shiftEnd": shift_end.map(|time| time.to_rfc3339()),
        "status": status,
        "createdAt": created_at.to_rfc3339(),
        "updatedAt": updated_at.to_rfc3339(),
    })
}

/// Ca đang mở của chính người dùng trong tenant.
///
/// Trang `/warehouse/ops/shift` cần biết ca nào đang mở để bật nút "Đóng ca";
/// không có endpoint này thì FE luôn hiện "Chưa có ca nào đang mở" và cho mở
/// trùng ca dù DB đã có ca OPEN.
async fn current_shift(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::OpsShift)?;
    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: Option<ShiftRow> = sqlx::query_as(
        "SELECT id, warehouse_id, staff_id, shift_start, shift_end, status, created_at, updated_at \
         FROM staff_shifts \
         WHERE staff_id = $1 AND status = 'OPEN' \
         ORDER BY shift_start DESC LIMIT 1",
    )
    .bind(actor(&user))
    .fetch_optional(&mut **tx)
    .await?;

    Ok(Json(match row {
        Some(row) => shift_json(row),
        None => Value::Null,
    }))
}

async fn start_shift(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<ShiftStartBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("wms")?;
    user.require(Permission::OpsShift)?;
    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let warehouse_id = resolve_warehouse(tx, body.warehouse_id.trim()).await?;

    // Một người chỉ mở một ca: mở ca thứ hai sẽ làm "Đóng ca" đóng nhầm ca cũ.
    let open: Option<String> = sqlx::query_scalar(
        "SELECT id FROM staff_shifts WHERE staff_id = $1 AND status = 'OPEN' LIMIT 1",
    )
    .bind(actor(&user))
    .fetch_optional(&mut **tx)
    .await?;
    if open.is_some() {
        return Err(ApiError::Conflict(
            "Bạn đang có ca mở. Đóng ca đó trước khi mở ca mới.".to_string(),
        ));
    }

    let row: ShiftRow = sqlx::query_as(
        "INSERT INTO staff_shifts (warehouse_id, staff_id, shift_start, status, id, updated_at) \
         VALUES ($1, $2, now(), 'OPEN', gen_random_uuid(), now()) \
         RETURNING id, warehouse_id, staff_id, shift_start, shift_end, status, created_at, updated_at",
    )
    .bind(&warehouse_id)
    .bind(actor(&user))
    .fetch_one(&mut **tx)
    .await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "SHIFT_STARTED", "Shift")
            .with_resource(&row.0)
            .with_new(json!({
                "warehouseId": &row.1,
                "status": &row.5,
            })),
    )
    .await?;

    Ok(Json(shift_json(row)))
}

async fn end_shift(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("wms")?;
    user.require(Permission::OpsShift)?;
    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: Option<ShiftRow> = sqlx::query_as(
        "UPDATE staff_shifts SET shift_end = now(), status = 'CLOSED', updated_at = now() \
         WHERE id = $1 \
         RETURNING id, warehouse_id, staff_id, shift_start, shift_end, status, created_at, updated_at",
    )
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    match row {
        Some(row) => {
            audit::record(
                tx,
                Entry::new(&user, &ip, "SHIFT_ENDED", "Shift")
                    .with_resource(&row.0)
                    .with_old(json!({ "status": "OPEN" }))
                    .with_new(json!({ "status": "CLOSED", "warehouseId": &row.1 })),
            )
            .await?;
            Ok(Json(shift_json(row)))
        }
        None => Err(ApiError::NotFound),
    }
}

async fn resolve_warehouse(
    tx: &mut Transaction<'static, Postgres>,
    warehouse_id: &str,
) -> Result<String, ApiError> {
    if !warehouse_id.is_empty() {
        return Ok(warehouse_id.to_string());
    }
    let first: Option<String> =
        sqlx::query_scalar("SELECT id FROM warehouses ORDER BY created_at ASC LIMIT 1")
            .fetch_optional(&mut **tx)
            .await?;
    match first {
        Some(id) => Ok(id),
        None => Err(ApiError::BadRequest("No warehouse available.".to_string())),
    }
}

type TaskBaseRow = (
    String,
    String,
    String,
    String,
    DbInt,
    Option<String>,
    Option<String>,
    Option<String>,
    String,
    DbInt,
    Option<DbInt>,
    Option<String>,
    DbTime,
    DbTime,
    String,
    Option<DbTime>,
);

type TaskEnrichRow = (String, Option<String>, Option<Value>, Option<Value>);

async fn load_task_enrich(
    tx: &mut Transaction<'static, Postgres>,
    task_ids: &[String],
) -> Result<std::collections::HashMap<String, TaskEnrichRow>, ApiError> {
    let mut map: std::collections::HashMap<String, TaskEnrichRow> =
        std::collections::HashMap::new();
    if task_ids.is_empty() {
        return Ok(map);
    }

    let rows: Vec<TaskEnrichRow> = sqlx::query_as(
        "SELECT t.id, w.wave_number, to_jsonb(p) - 'password_hash' AS product_json, \
                (to_jsonb(u) - 'password_hash' - 'reset_token' - 'reset_token_expiry') \
                  AS assignee_json \
         FROM tasks t \
         LEFT JOIN products p ON p.id = t.product_id \
         LEFT JOIN wave_picking w ON w.id = t.wave_id \
         LEFT JOIN tenant_users u ON u.id = t.assignee_id \
         WHERE t.id = ANY($1)",
    )
    .bind(task_ids)
    .fetch_all(&mut **tx)
    .await?;
    for row in rows {
        map.insert(row.0.clone(), row);
    }
    Ok(map)
}

const TASK_STATUSES: [&str; 4] = ["PENDING", "ASSIGNED", "IN_PROGRESS", "COMPLETED"];

fn task_json_base(
    (
        id,
        warehouse_id,
        task_type,
        status,
        priority,
        assignee_id,
        source_bin_id,
        target_bin_id,
        product_id,
        quantity_requested,
        quantity_actual,
        wave_id,
        created_at,
        updated_at,
        tenant_id,
        deleted_at,
    ): TaskBaseRow,
) -> Value {
    json!({
        "id": id,
        "warehouseId": warehouse_id,
        "taskType": task_type,
        "status": status,
        "priority": i64::from(priority),
        "assigneeId": assignee_id,
        "sourceBinId": source_bin_id,
        "targetBinId": target_bin_id,
        "productId": product_id,
        "quantityRequested": i64::from(quantity_requested),
        "quantityActual": quantity_actual.map(i64::from),
        "waveId": wave_id,
        "createdAt": created_at.to_rfc3339(),
        "updatedAt": updated_at.to_rfc3339(),

        "tenantId": tenant_id,
        "deletedAt": deleted_at.map_or(Value::Null, crate::routes::support::iso),
    })
}

fn task_json(row: TaskBaseRow, enrich: Option<&TaskEnrichRow>) -> Value {
    let mut map = task_json_base(row).as_object().cloned().unwrap_or_default();
    if let Some((_, wave_number, product_json, assignee_json)) = enrich {
        if let Some(product) = product_json {
            map.insert("product".to_string(), camelize(product.clone()));
        }
        if let Some(assignee) = assignee_json {
            map.insert("assignee".to_string(), camelize(assignee.clone()));
        }

        let _ = wave_number;
    }
    Value::Object(map)
}

#[derive(Debug, Deserialize)]
struct TaskListQuery {
    #[serde(default)]
    status: String,
    #[serde(default, rename = "waveId")]
    wave_id: String,
    #[serde(default)]
    limit: Option<i64>,
}

impl TaskListQuery {
    /// Mặc định 200, chặn trên 500: danh sách tác vụ có thể rất dài và trang
    /// chỉ hiển thị một cửa sổ, nạp hết mọi dòng làm chậm cả API lẫn browser.
    fn limit(&self) -> i64 {
        self.limit.unwrap_or(200).clamp(1, 500)
    }
}

async fn list_tasks(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<TaskListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TasksRead)?;
    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let rows: Vec<TaskBaseRow> = sqlx::query_as(
        "SELECT id, warehouse_id, task_type, status, priority, assignee_id, source_bin_id, \
         target_bin_id, product_id, quantity_requested, quantity_actual, wave_id, \
         created_at, updated_at, tenant_id, deleted_at \
         FROM tasks WHERE deleted_at IS NULL \
           AND ($1 = '' OR status = $1) \
           AND ($2 = '' OR wave_id = $2) \
         ORDER BY created_at DESC LIMIT $3",
    )
    .bind(query.status.trim())
    .bind(query.wave_id.trim())
    .bind(query.limit())
    .fetch_all(&mut **tx)
    .await?;

    let task_ids: Vec<String> = rows.iter().map(|row| row.0.clone()).collect();
    let enrich = load_task_enrich(&mut *tx, &task_ids).await?;
    let items: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            let id = row.0.clone();
            task_json(row, enrich.get(&id))
        })
        .collect();

    Ok(Json(Value::Array(items)))
}

async fn task_detail(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TasksRead)?;
    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: Option<TaskBaseRow> = sqlx::query_as(
        "SELECT id, warehouse_id, task_type, status, priority, assignee_id, source_bin_id, \
         target_bin_id, product_id, quantity_requested, quantity_actual, wave_id, \
         created_at, updated_at, tenant_id, deleted_at \
         FROM tasks WHERE id = $1 AND deleted_at IS NULL",
    )
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    let row = match row {
        Some(row) => row,
        None => return Err(ApiError::NotFound),
    };

    let enrich = load_task_enrich(&mut *tx, std::slice::from_ref(&id)).await?;
    Ok(Json(task_json(row, enrich.get(&id))))
}

#[derive(Debug, Deserialize)]
struct TaskCreateBody {
    #[serde(default, rename = "warehouseId")]
    warehouse_id: String,
    #[serde(default, rename = "taskType")]
    task_type: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    priority: Option<i64>,
    #[serde(default, rename = "assigneeId")]
    assignee_id: Option<String>,
    #[serde(default, rename = "sourceBinId")]
    source_bin_id: Option<String>,
    #[serde(default, rename = "targetBinId")]
    target_bin_id: Option<String>,
    #[serde(default, rename = "productId")]
    product_id: String,
    #[serde(default, rename = "quantityRequested")]
    quantity_requested: Option<i64>,
    #[serde(default, rename = "waveId")]
    wave_id: Option<String>,
}

async fn create_task(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<TaskCreateBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TasksCreate)?;
    user.require_app("wms")?;
    if body.warehouse_id.trim().is_empty() {
        return Err(ApiError::BadRequest("Thiếu `warehouseId`.".to_string()));
    }
    if body.task_type.trim().is_empty() {
        return Err(ApiError::BadRequest("Thiếu `taskType`.".to_string()));
    }
    if body.product_id.trim().is_empty() {
        return Err(ApiError::BadRequest("Thiếu `productId`.".to_string()));
    }
    let quantity_requested = body
        .quantity_requested
        .ok_or_else(|| ApiError::BadRequest("Thiếu `quantityRequested`.".to_string()))?;
    let status = if body.status.is_empty() {
        "PENDING"
    } else if !TASK_STATUSES.contains(&body.status.trim()) {
        return Err(ApiError::BadRequest(format!(
            "Trạng thái task không hợp lệ: {}",
            body.status.trim()
        )));
    } else {
        body.status.trim()
    };

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: TaskBaseRow = sqlx::query_as(
        "INSERT INTO tasks (warehouse_id, task_type, status, priority, assignee_id, \
         source_bin_id, target_bin_id, product_id, quantity_requested, wave_id, id, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, gen_random_uuid(), now()) \
         RETURNING id, warehouse_id, task_type, status, priority, assignee_id, source_bin_id, \
                   target_bin_id, product_id, quantity_requested, quantity_actual, wave_id, \
                   created_at, updated_at, tenant_id, deleted_at",
    )
    .bind(body.warehouse_id.trim())
    .bind(body.task_type.trim())
    .bind(status)
    .bind(body.priority.unwrap_or(0))
    .bind(empty_none(&body.assignee_id))
    .bind(empty_none(&body.source_bin_id))
    .bind(empty_none(&body.target_bin_id))
    .bind(body.product_id.trim())
    .bind(quantity_requested)
    .bind(empty_none(&body.wave_id))
    .fetch_one(&mut **tx)
    .await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "TASK_CREATED", "Task")
            .with_resource(&row.0)
            .with_new(json!({
                "taskType": &row.2,
                "status": &row.3,
                "warehouseId": &row.1,
                "productId": &row.8,
                "quantityRequested": quantity_requested,
            })),
    )
    .await?;

    Ok(Json(task_json_base(row)))
}

fn empty_none(value: &Option<String>) -> Option<&str> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

#[derive(Debug, Deserialize)]
struct AssignTaskBody {
    #[serde(default, rename = "assigneeId")]
    assignee_id: String,
}

async fn assign_task(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<AssignTaskBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TasksUpdate)?;
    user.require_app("wms")?;
    if body.assignee_id.trim().is_empty() {
        return Err(ApiError::BadRequest("Thiếu `assigneeId`.".to_string()));
    }

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: Option<TaskBaseRow> = sqlx::query_as(
        "UPDATE tasks SET assignee_id = $1, status = 'ASSIGNED', updated_at = now() \
         WHERE id = $2 AND deleted_at IS NULL \
         RETURNING id, warehouse_id, task_type, status, priority, assignee_id, source_bin_id, \
                   target_bin_id, product_id, quantity_requested, quantity_actual, wave_id, \
                   created_at, updated_at, tenant_id, deleted_at",
    )
    .bind(body.assignee_id.trim())
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    match row {
        Some(row) => {
            audit::record(
                tx,
                Entry::new(&user, &ip, "TASK_ASSIGNED", "Task")
                    .with_resource(&row.0)
                    .with_new(json!({
                        "assigneeId": &row.5,
                        "status": "ASSIGNED",
                    })),
            )
            .await?;
            Ok(Json(task_json_base(row)))
        }
        None => Err(ApiError::NotFound),
    }
}

#[derive(Debug, Deserialize)]
struct CompleteTaskBody {
    #[serde(default, rename = "actualQty")]
    actual_qty: Option<i64>,
}

type TaskForCompleteRow = (
    String,
    String,
    String,
    Option<String>,
    String,
    i32,
    Option<String>,
    Option<String>,
    String,
);

async fn complete_task(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<CompleteTaskBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TasksUpdate)?;
    user.require_app("wms")?;
    let actual_qty = body
        .actual_qty
        .ok_or_else(|| ApiError::BadRequest("Thiếu `actualQty`.".to_string()))?;

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let task: Option<TaskForCompleteRow> = sqlx::query_as(
        "SELECT id, warehouse_id, product_id, source_bin_id, task_type, quantity_requested, \
         assignee_id, wave_id, status \
         FROM tasks WHERE id = $1 AND deleted_at IS NULL",
    )
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;
    let (
        task_id,
        warehouse_id,
        product_id,
        source_bin_id,
        task_type,
        quantity_requested,
        _assignee_id,
        _wave_id,
        current_status,
    ) = match task {
        Some(row) => row,
        None => return Err(ApiError::NotFound),
    };

    if current_status == "COMPLETED" {
        return Err(ApiError::BadRequest("Task already completed".to_string()));
    }

    let source_bin = match source_bin_id {
        Some(bin) => bin,
        None => return Err(ApiError::NotFound),
    };

    let inv: Option<(String, i32, i32)> = sqlx::query_as(
        "SELECT id, quantity_on_hand, version FROM inventory \
         WHERE warehouse_id = $1 AND product_id = $2 AND bin_id = $3 \
         ORDER BY created_at ASC LIMIT 1",
    )
    .bind(&warehouse_id)
    .bind(&product_id)
    .bind(&source_bin)
    .fetch_optional(&mut **tx)
    .await?;
    let (inv_id, inv_on_hand, inv_version) = match inv {
        Some(row) => row,
        None => return Err(ApiError::NotFound),
    };

    sqlx::query(
        "UPDATE tasks SET status = 'COMPLETED', quantity_actual = $1, \
         assignee_id = COALESCE(assignee_id, $2), updated_at = now() WHERE id = $3",
    )
    .bind(actual_qty)
    .bind(actor(&user))
    .bind(&task_id)
    .execute(&mut **tx)
    .await?;

    let updated = sqlx::query(
        "UPDATE inventory SET quantity_on_hand = quantity_on_hand - $1, \
         quantity_allocated = quantity_allocated - $2, version = version + 1 \
         WHERE id = $3 AND version = $4",
    )
    .bind(actual_qty)
    .bind(quantity_requested)
    .bind(&inv_id)
    .bind(inv_version)
    .execute(&mut **tx)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(ApiError::Conflict(
            "Inventory concurrent update detected".to_string(),
        ));
    }

    sqlx::query(
        "INSERT INTO stock_movements (inventory_id, warehouse_id, transaction_type, \
         quantity_change, balance_after, reason_code, actor_id, id, updated_at) \
         VALUES ($1, $2, $3, -$4, $5, $6, $7, gen_random_uuid(), now())",
    )
    .bind(&inv_id)
    .bind(&warehouse_id)
    .bind(&task_type)
    .bind(actual_qty)
    .bind(i64::from(inv_on_hand) - actual_qty)
    .bind(format!("TASK_COMPLETE_{task_id}"))
    .bind(actor(&user))
    .execute(&mut **tx)
    .await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "TASK_COMPLETED", "Task")
            .with_resource(&task_id)
            .with_old(json!({ "status": current_status }))
            .with_new(json!({
                "status": "COMPLETED",
                "actualQty": actual_qty,
                "inventoryId": &inv_id,
                "warehouseId": &warehouse_id,
            })),
    )
    .await?;

    Ok(Json(json!({ "ok": true, "taskId": task_id })))
}

type WaveRow = (
    String,
    String,
    String,
    String,
    i32,
    i32,
    String,
    DbTime,
    DbTime,
    Option<DbTime>,
    String,
    String,
);

type WaveTaskRow = (
    String,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    String,
    i32,
    Option<i32>,
    DbTime,
);

fn wave_task_json(
    (
        _wave_id,
        id,
        task_type,
        status,
        source_bin_id,
        target_bin_id,
        product_id,
        quantity_requested,
        quantity_actual,
        created_at,
    ): WaveTaskRow,
) -> Value {
    json!({
        "id": id,
        "taskType": task_type,
        "status": status,
        "sourceBinId": source_bin_id,
        "targetBinId": target_bin_id,
        "productId": product_id,
        "quantityRequested": quantity_requested,
        "quantityActual": quantity_actual,
        "createdAt": created_at.to_rfc3339(),
    })
}

fn wave_json(
    (
        id,
        warehouse_id,
        wave_number,
        status,
        total_orders,
        total_items,
        created_by,
        created_at,
        updated_at,
        deleted_at,
        warehouse_code,
        warehouse_name,
    ): WaveRow,
    tasks: Vec<Value>,
) -> Value {
    json!({
        "id": id,
        "warehouseId": warehouse_id,
        "waveNumber": wave_number,
        "status": status,
        "totalOrders": total_orders,
        "totalItems": total_items,
        "createdBy": created_by,
        "createdAt": created_at.to_rfc3339(),
        "updatedAt": updated_at.to_rfc3339(),
        "deletedAt": deleted_at.map(|time| time.to_rfc3339()),
        "warehouse": { "id": warehouse_id, "code": warehouse_code, "name": warehouse_name },
        "tasks": tasks,
    })
}

#[derive(Debug, Deserialize)]
struct WaveListQuery {
    #[serde(default)]
    status: String,
    #[serde(default)]
    limit: Option<i64>,
}

impl WaveListQuery {
    fn limit(&self) -> i64 {
        self.limit.unwrap_or(200).clamp(1, 500)
    }
}

async fn list_waves(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<WaveListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TasksRead)?;
    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let waves: Vec<WaveRow> = sqlx::query_as(
        "SELECT w.id, w.warehouse_id, w.wave_number, w.status, w.total_orders, w.total_items, \
         w.created_by, w.created_at, w.updated_at, w.deleted_at, wh.code, wh.name \
         FROM wave_picking w JOIN warehouses wh ON wh.id = w.warehouse_id \
         WHERE w.deleted_at IS NULL AND ($1 = '' OR w.status = $1) \
         ORDER BY w.created_at DESC LIMIT $2",
    )
    .bind(query.status.trim())
    .bind(query.limit())
    .fetch_all(&mut **tx)
    .await?;

    let tasks = load_wave_tasks(tx, &waves).await?;

    let items: Vec<Value> = waves
        .into_iter()
        .map(|row| {
            let id = row.0.clone();
            wave_json(row, tasks.get(&id).cloned().unwrap_or_default())
        })
        .collect();

    Ok(Json(Value::Array(items)))
}

async fn wave_detail(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TasksRead)?;
    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let wave: Option<WaveRow> = sqlx::query_as(
        "SELECT w.id, w.warehouse_id, w.wave_number, w.status, w.total_orders, w.total_items, \
         w.created_by, w.created_at, w.updated_at, w.deleted_at, wh.code, wh.name \
         FROM wave_picking w JOIN warehouses wh ON wh.id = w.warehouse_id \
         WHERE w.id = $1",
    )
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    let wave = match wave {
        Some(wave) => wave,
        None => return Err(ApiError::NotFound),
    };

    let tasks = load_wave_tasks(tx, std::slice::from_ref(&wave)).await?;
    Ok(Json(wave_json(
        wave,
        tasks.get(&id).cloned().unwrap_or_default(),
    )))
}

async fn load_wave_tasks(
    tx: &mut Transaction<'static, Postgres>,
    waves: &[WaveRow],
) -> Result<std::collections::HashMap<String, Vec<Value>>, ApiError> {
    let mut tasks_by_wave: std::collections::HashMap<String, Vec<Value>> =
        std::collections::HashMap::new();
    if waves.is_empty() {
        return Ok(tasks_by_wave);
    }
    let wave_ids: Vec<String> = waves.iter().map(|wave| wave.0.clone()).collect();
    let rows: Vec<WaveTaskRow> = sqlx::query_as(
        "SELECT wave_id, id, task_type, status, source_bin_id, target_bin_id, product_id, \
         quantity_requested, quantity_actual, created_at FROM tasks \
         WHERE wave_id = ANY($1) ORDER BY created_at ASC",
    )
    .bind(&wave_ids)
    .fetch_all(&mut **tx)
    .await?;
    for row in rows {
        let wave_id = row.0.clone();
        tasks_by_wave
            .entry(wave_id)
            .or_default()
            .push(wave_task_json(row));
    }
    Ok(tasks_by_wave)
}

#[derive(Debug, Deserialize)]
struct GenerateWaveBody {
    #[serde(default, rename = "warehouseId")]
    warehouse_id: String,
    #[serde(default, rename = "orderIds")]
    order_ids: Vec<String>,
    #[serde(default)]
    strategy: String,
}

type StockRow = (String, String, i32, i32, i32, DbTime, Option<DbTime>);

async fn generate_wave(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<GenerateWaveBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("wms")?;
    user.require(Permission::TasksCreate)?;

    let strategy = body.strategy.trim().to_uppercase();
    let strategy = match strategy.as_str() {
        "LIFO" | "FEFO" => strategy,
        "" | "FIFO" => "FIFO".to_string(),
        other => {
            return Err(ApiError::BadRequest(format!(
                "Allocation strategy không hợp lệ: {other}"
            )));
        }
    };

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let order_ids = if body.order_ids.is_empty() {
        let pending: Vec<String> = sqlx::query_scalar(
            "SELECT id FROM orders \
             WHERE status IN ('NEW', 'UNASSIGNED', 'PENDING_PICKUP') \
             ORDER BY created_at ASC LIMIT 10",
        )
        .fetch_all(&mut **tx)
        .await?;
        if pending.is_empty() {
            return Err(ApiError::BadRequest(
                "No pending orders available to generate wave.".to_string(),
            ));
        }
        pending
    } else {
        body.order_ids
    };

    let demands: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT oi.product_id, p.sku, sum(oi.quantity) \
         FROM order_items oi JOIN products p ON p.id = oi.product_id \
         WHERE oi.order_id = ANY($1) \
         GROUP BY oi.product_id, p.sku ORDER BY p.sku ASC",
    )
    .bind(&order_ids)
    .fetch_all(&mut **tx)
    .await?;

    // Chọn kho **sau** khi biết SKU của đơn: kho phải có đủ tồn khả dụng cho
    // mọi SKU trong đơn, nếu không wave sẽ fail dù hàng còn ở kho khác.
    let warehouse_id = resolve_wave_warehouse(tx, body.warehouse_id.trim(), &demands).await?;

    let wave_number = format!("WAVE-{}", DbTime::now().timestamp_millis());
    let wave_id: String = sqlx::query_scalar(
        "INSERT INTO wave_picking (warehouse_id, wave_number, status, total_orders, created_by, id, updated_at) \
         VALUES ($1, $2, 'ALLOCATING', $3, $4, gen_random_uuid(), now()) RETURNING id",
    )
    .bind(&warehouse_id)
    .bind(&wave_number)
    .bind(order_ids.len() as i64)
    .bind(actor(&user))
    .fetch_one(&mut **tx)
    .await?;

    for (product_id, sku, required_qty) in &demands {
        let mut stocks: Vec<StockRow> = sqlx::query_as(
            "SELECT id, bin_id, quantity_on_hand, quantity_allocated, version, created_at, \
             expiry_date FROM inventory \
             WHERE warehouse_id = $1 AND product_id = $2 AND quantity_on_hand > 0",
        )
        .bind(&warehouse_id)
        .bind(product_id)
        .fetch_all(&mut **tx)
        .await?;

        match strategy.as_str() {
            "LIFO" => stocks.sort_by_key(|stock| std::cmp::Reverse(stock.5)),

            "FEFO" => stocks.sort_by_key(|stock| stock.6),
            _ => stocks.sort_by_key(|stock| stock.5),
        }

        let available: Vec<i64> = stocks
            .iter()
            .map(|stock| i64::from((stock.2 - stock.3).max(0)))
            .collect();
        let allocations = match greedy_allocate(*required_qty, &available) {
            Ok(allocations) => allocations,
            Err(_) => {
                return Err(ApiError::BadRequest(format!(
                    "Cấp phát thất bại cho SP {sku}: không đủ tồn kho"
                )));
            }
        };

        for (stock_index, take) in allocations {
            let stock = &stocks[stock_index];

            sqlx::query(
                "INSERT INTO tasks (warehouse_id, wave_id, task_type, status, product_id, \
                 source_bin_id, quantity_requested, id, updated_at) \
                 VALUES ($1, $2, 'PICK', 'PENDING', $3, $4, $5, gen_random_uuid(), now())",
            )
            .bind(&warehouse_id)
            .bind(&wave_id)
            .bind(product_id)
            .bind(&stock.1)
            .bind(take)
            .execute(&mut **tx)
            .await?;

            let updated = sqlx::query(
                "UPDATE inventory SET quantity_allocated = quantity_allocated + $1, \
                 version = version + 1 WHERE id = $2 AND version = $3",
            )
            .bind(take)
            .bind(&stock.0)
            .bind(stock.4)
            .execute(&mut **tx)
            .await?;
            if updated.rows_affected() == 0 {
                return Err(ApiError::BadRequest(format!(
                    "Cấp phát thất bại cho SP {sku}: Inventory {} was modified. Retry required.",
                    stock.0
                )));
            }
        }
    }

    sqlx::query("UPDATE wave_picking SET status = 'READY', updated_at = now() WHERE id = $1")
        .bind(&wave_id)
        .execute(&mut **tx)
        .await?;

    let wave: Option<WaveRow> = sqlx::query_as(
        "SELECT w.id, w.warehouse_id, w.wave_number, w.status, w.total_orders, w.total_items, \
         w.created_by, w.created_at, w.updated_at, w.deleted_at, wh.code, wh.name \
         FROM wave_picking w JOIN warehouses wh ON wh.id = w.warehouse_id \
         WHERE w.id = $1",
    )
    .bind(&wave_id)
    .fetch_optional(&mut **tx)
    .await?;
    let wave = match wave {
        Some(wave) => wave,
        None => {
            return Err(ApiError::Internal(
                "wave vừa tạo không tìm thấy".to_string(),
            ))
        }
    };

    let tasks = load_wave_tasks(tx, std::slice::from_ref(&wave)).await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "WAVE_GENERATED", "Wave")
            .with_resource(&wave_id)
            .with_new(json!({
                "waveNumber": &wave.2,
                "status": "READY",
                "totalOrders": &wave.4,
                "warehouseId": &wave.1,
                "strategy": &strategy,
            })),
    )
    .await?;

    Ok(Json(wave_json(
        wave,
        tasks.get(&wave_id).cloned().unwrap_or_default(),
    )))
}

async fn resolve_wave_warehouse(
    tx: &mut Transaction<'static, Postgres>,
    warehouse_id: &str,
    demands: &[(String, String, i64)],
) -> Result<String, ApiError> {
    if !warehouse_id.is_empty() {
        let exists: Option<String> = sqlx::query_scalar("SELECT id FROM warehouses WHERE id = $1")
            .bind(warehouse_id)
            .fetch_optional(&mut **tx)
            .await?;
        if let Some(id) = exists {
            return Ok(id);
        }
    }

    // Ưu tiên kho phủ được **toàn bộ** SKU của đơn; chỉ khi không kho nào phủ
    // hết mới rơi về kho còn tồn bất kỳ (để báo lỗi đúng SKU thiếu).
    let product_ids: Vec<String> = demands.iter().map(|(id, _, _)| id.clone()).collect();
    if !product_ids.is_empty() {
        let covered: Option<String> = sqlx::query_scalar(
            "SELECT w.id FROM warehouses w \
             WHERE w.deleted_at IS NULL AND w.status = 'ACTIVE' \
               AND NOT EXISTS ( \
                 SELECT 1 FROM unnest($1::text[]) AS needed(product_id) \
                 WHERE COALESCE(( \
                   SELECT sum(i.quantity_on_hand - i.quantity_allocated) \
                   FROM inventory i \
                   WHERE i.warehouse_id = w.id AND i.product_id = needed.product_id \
                 ), 0) <= 0 \
               ) \
             ORDER BY w.created_at ASC LIMIT 1",
        )
        .bind(&product_ids)
        .fetch_optional(&mut **tx)
        .await?;
        if let Some(id) = covered {
            return Ok(id);
        }
    }
    // Kho mặc định phải là kho **có tồn cho các SKU của đơn**, không phải kho
    // tạo sớm nhất: chọn kho đầu tiên làm wave luôn báo "không đủ tồn kho" dù
    // SKU còn hàng ở kho khác.
    let candidates: Vec<String> = sqlx::query_scalar(
        "SELECT w.id FROM warehouses w \
         WHERE w.deleted_at IS NULL AND w.status = 'ACTIVE' \
           AND EXISTS ( \
             SELECT 1 FROM inventory i \
             WHERE i.warehouse_id = w.id AND i.quantity_on_hand > 0 \
           ) \
         ORDER BY w.created_at ASC",
    )
    .fetch_all(&mut **tx)
    .await?;

    match candidates.into_iter().next() {
        Some(id) => Ok(id),
        None => Err(ApiError::BadRequest(
            "Không có kho nào còn tồn để soạn hàng.".to_string(),
        )),
    }
}

fn greedy_allocate(required: i64, available: &[i64]) -> Result<Vec<(usize, i64)>, String> {
    let mut remaining = required;
    let mut out = Vec::new();
    for (index, &stock) in available.iter().enumerate() {
        if remaining == 0 {
            break;
        }
        let take = stock.min(remaining);
        if take > 0 {
            out.push((index, take));
        }
        remaining -= take;
    }
    if remaining > 0 {
        Err("không đủ tồn kho".to_string())
    } else {
        Ok(out)
    }
}

#[derive(Debug, Deserialize)]
struct ImportProductsBody {
    #[serde(default)]
    items: Vec<Value>,
}

struct ImportItem {
    sku: String,
    name: String,
    barcode: Option<String>,
    category_id: Option<String>,
    weight_kg: f64,
    volume_cbm: f64,
    description: Option<String>,
}

fn parse_import_item(item: &Value, row: usize) -> Result<ImportItem, String> {
    let object: &Map<String, Value> = item
        .as_object()
        .ok_or_else(|| format!("Row {row}: phải là JSON object"))?;
    let sku =
        opt_text(object, "sku").ok_or_else(|| format!("Row {row}: SKU and Name are required"))?;
    let name =
        opt_text(object, "name").ok_or_else(|| format!("Row {row}: SKU and Name are required"))?;
    Ok(ImportItem {
        sku,
        name,
        barcode: opt_text(object, "barcode"),
        category_id: opt_text(object, "categoryId").or_else(|| opt_text(object, "category_id")),
        weight_kg: opt_number(object, "weightKg"),
        volume_cbm: opt_number(object, "volumeCbm"),
        description: opt_text(object, "description"),
    })
}

fn opt_text(object: &Map<String, Value>, key: &str) -> Option<String> {
    match object.get(key) {
        Some(Value::String(text)) if !text.trim().is_empty() => Some(text.trim().to_string()),
        _ => None,
    }
}

fn opt_number(object: &Map<String, Value>, key: &str) -> f64 {
    match object.get(key) {
        Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0),
        Some(Value::String(text)) => text.trim().parse::<f64>().unwrap_or(0.0),
        _ => 0.0,
    }
}

async fn upsert_product(
    tx: &mut Transaction<'static, Postgres>,
    item: &ImportItem,
) -> Result<bool, String> {
    let row = sqlx::query(
        "INSERT INTO products (sku, name, barcode, category_id, weight_kg, volume_cbm, \
         description, status, id, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, 'ACTIVE', gen_random_uuid(), now()) \
         ON CONFLICT (tenant_id, sku) DO UPDATE SET \
         name = EXCLUDED.name, barcode = EXCLUDED.barcode, category_id = EXCLUDED.category_id, \
         weight_kg = EXCLUDED.weight_kg, volume_cbm = EXCLUDED.volume_cbm, \
         description = EXCLUDED.description, updated_at = now() \
         RETURNING (xmax = 0) AS inserted",
    )
    .bind(&item.sku)
    .bind(&item.name)
    .bind(&item.barcode)
    .bind(&item.category_id)
    .bind(item.weight_kg)
    .bind(item.volume_cbm)
    .bind(&item.description)
    .fetch_one(&mut **tx)
    .await;

    match row {
        Ok(row) => row
            .try_get::<bool, _>("inserted")
            .map_err(|error| error.to_string()),
        Err(error) => Err(map_db_error(&error)),
    }
}

fn map_db_error(error: &sqlx::Error) -> String {
    match error {
        sqlx::Error::Database(database) => database.message().to_string(),
        other => other.to_string(),
    }
}

async fn import_products(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<ImportProductsBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::InventoryAdjust)?;
    user.require_app("wms")?;
    if body.items.is_empty() {
        return Err(ApiError::BadRequest("Thiếu `items`.".to_string()));
    }

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let mut created: i64 = 0;
    let mut updated: i64 = 0;
    let mut failed: Vec<Value> = Vec::new();

    for (index, item) in body.items.iter().enumerate() {
        let row_number = index + 1;
        match parse_import_item(item, row_number) {
            Ok(parsed) => match upsert_product(tx, &parsed).await {
                Ok(true) => created += 1,
                Ok(false) => updated += 1,
                Err(message) => failed.push(json!({ "row": row_number, "message": message })),
            },
            Err(message) => failed.push(json!({ "row": row_number, "message": message })),
        }
    }

    if created > 0 || updated > 0 {
        audit::record(
            tx,
            Entry::new(&user, &ip, "PRODUCTS_IMPORTED", "Product").with_new(json!({
                "created": created,
                "updated": updated,
                "failed": failed.len(),
            })),
        )
        .await?;
    }

    Ok(Json(
        json!({ "created": created, "updated": updated, "failed": failed }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycle_count_only_moves_forward() {
        assert!(cycle_count_transition("PENDING", "IN_PROGRESS"));
        assert!(cycle_count_transition("IN_PROGRESS", "COMPLETED"));
        assert!(!cycle_count_transition("PENDING", "COMPLETED"));
        assert!(!cycle_count_transition("IN_PROGRESS", "PENDING"));
        assert!(!cycle_count_transition("COMPLETED", "COMPLETED"));

        assert!(!cycle_count_transition("PENDING", "COUNTING"));
        assert!(!cycle_count_transition("COUNTING", "APPROVED"));
    }

    #[test]
    fn greedy_allocate_splits_across_bins() {
        assert_eq!(greedy_allocate(5, &[3, 4]).unwrap(), vec![(0, 3), (1, 2)]);
        assert_eq!(greedy_allocate(3, &[3, 4]).unwrap(), vec![(0, 3)]);
        assert!(greedy_allocate(8, &[3, 4]).is_err());
        assert_eq!(greedy_allocate(4, &[0, 4]).unwrap(), vec![(1, 4)]);
        assert!(greedy_allocate(1, &[]).is_err());
    }

    #[test]
    fn round3_matches_nest_tofixed() {
        assert_eq!(round3(1.23456), 1.235);
        assert_eq!(round3(0.0001), 0.0);
        assert_eq!(round3(999.9999), 1000.0);
        assert_eq!(round3(2.0), 2.0);
    }

    #[test]
    fn import_item_validation() {
        let ok: Value =
            serde_json::from_str(r#"{"sku":"SP-1","name":"Áo","weightKg":0.4}"#).expect("json");
        let parsed = parse_import_item(&ok, 1).expect("valid");
        assert_eq!(parsed.sku, "SP-1");
        assert_eq!(parsed.name, "Áo");
        assert_eq!(parsed.weight_kg, 0.4);
        assert_eq!(parsed.volume_cbm, 0.0);

        let no_sku: Value = serde_json::from_str(r#"{"name":"Áo"}"#).expect("json");
        assert!(parse_import_item(&no_sku, 2).is_err());

        let empty_name: Value =
            serde_json::from_str(r#"{"sku":"SP-2","name":"  "}"#).expect("json");
        assert!(parse_import_item(&empty_name, 3).is_err());

        let not_object: Value = serde_json::from_str("42").expect("json");
        assert!(parse_import_item(&not_object, 4).is_err());

        let string_weight: Value =
            serde_json::from_str(r#"{"sku":"SP-3","name":"Quần","weightKg":"1.5"}"#).expect("json");
        assert_eq!(
            parse_import_item(&string_weight, 5)
                .expect("valid")
                .weight_kg,
            1.5
        );

        let camel_category: Value =
            serde_json::from_str(r#"{"sku":"SP-4","name":"Túi","categoryId":"CAT-1"}"#)
                .expect("json");
        assert_eq!(
            parse_import_item(&camel_category, 6)
                .expect("valid")
                .category_id
                .as_deref(),
            Some("CAT-1")
        );
    }

    #[test]
    fn empty_string_ids_become_none() {
        assert_eq!(empty_none(&None), None);
        assert_eq!(empty_none(&Some("  ".to_string())), None);
        assert_eq!(empty_none(&Some("bin-1".to_string())), Some("bin-1"));
    }
}
