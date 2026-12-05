//! WMS: sản phẩm, kho, vị trí (zone/rack/bin), tồn kho.
//!
//! Chỉ khai route **có trong hợp đồng Nest** (xem `contract.rs`). Route phức tạp
//! chưa port (`/products/import`, `/inventory/adjust`, `/inventory/receive`,
//! `/inventory/transfer`, `/inventory/cycle-counts`, `/inventory/ops/*`) vẫn rơi
//! vào stub 501 của contract router — gói B9 xử lý.
//!
//! Bảng phẳng dùng `crud::Table`; zone/rack có lọc theo parent nên viết riêng.

use axum::{
    extract::{Path, Query, State},
    routing::get,
    Json, Router,
};
use chrono::{DateTime, Utc};
use domain::Permission;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlx::{Postgres, Transaction};

use crate::{
    auth::AuthUser,
    crud::{self, Deletion, Field, Payload, Table},
    error::ApiError,
    state::AppState,
};

use infra::TenantTx;

pub const PUBLIC_PATHS: &[&str] = &[];

pub const PROTECTED_PATHS: &[&str] = &[
    "GET /api/v1/products",
    "POST /api/v1/products",
    "GET /api/v1/products/{id}",
    "PATCH /api/v1/products/{id}",
    "DELETE /api/v1/products/{id}",
    "PATCH /api/v1/products/{id}/soft-delete",
    "GET /api/v1/warehouses",
    "POST /api/v1/warehouses",
    "GET /api/v1/warehouses/{id}",
    "PATCH /api/v1/warehouses/{id}",
    "PATCH /api/v1/warehouses/{id}/soft-delete",
    "GET /api/v1/locations/zones",
    "POST /api/v1/locations/zones",
    "GET /api/v1/locations/racks",
    "POST /api/v1/locations/racks",
    "GET /api/v1/locations/bins",
    "POST /api/v1/locations/bins",
    "GET /api/v1/bins",
    "POST /api/v1/bins",
    "GET /api/v1/bins/{id}",
    "PATCH /api/v1/bins/{id}",
    "GET /api/v1/inventory",
    "GET /api/v1/inventory/{id}",
];

pub fn public_router() -> Router<AppState> {
    Router::new()
}

pub fn protected_router() -> Router<AppState> {
    Router::new()
        .route("/products", get(list_products).post(create_product))
        .route(
            "/products/{id}",
            get(product_detail)
                .patch(update_product)
                .delete(remove_product),
        )
        .route(
            "/products/{id}/soft-delete",
            axum::routing::patch(soft_delete_product),
        )
        .route("/warehouses", get(list_warehouses).post(create_warehouse))
        .route(
            "/warehouses/{id}",
            get(warehouse_detail).patch(update_warehouse),
        )
        .route(
            "/warehouses/{id}/soft-delete",
            axum::routing::patch(soft_delete_warehouse),
        )
        .route("/locations/zones", get(list_zones).post(create_zone))
        .route("/locations/racks", get(list_racks).post(create_rack))
        .route(
            "/locations/bins",
            get(list_location_bins).post(create_location_bin),
        )
        .route("/bins", get(list_bins).post(create_bin))
        .route("/bins/{id}", get(bin_detail).patch(update_bin))
        .route("/inventory", get(list_inventory))
        .route("/inventory/{id}", get(inventory_detail))
}

#[derive(Debug, Deserialize)]
struct ListQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    search: String,
    #[serde(default)]
    warehouse_id: String,
    #[serde(default)]
    zone_id: String,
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

    fn term(&self) -> &str {
        if self.q.trim().is_empty() {
            self.search.trim()
        } else {
            self.q.trim()
        }
    }
}

fn page_meta(query: &ListQuery, total: i64) -> Value {
    let limit = query.limit.clamp(1, 500);
    json!({
        "total": total,
        "page": query.page.max(1),
        "limit": limit,
        "totalPages": if total == 0 { 0 } else { (total + limit - 1) / limit },
    })
}

async fn guard(
    tx: &TenantTx,
) -> Result<tokio::sync::MutexGuard<'_, Option<Transaction<'static, Postgres>>>, ApiError> {
    Ok(tx.0.lock().await)
}

/// Phần dùng chung: list / detail / create / update. Tách khỏi phần xoá vì
/// không phải bảng nào cũng có route DELETE trong hợp đồng Nest.
macro_rules! crud_base {
    (
        list: $list:ident, detail: $detail:ident, create: $create:ident,
        update: $update:ident,
        table: $table:path, read: $read:expr, write: $write:expr,
        required: [$($required:literal),*] $(,)?
    ) => {
        async fn $list(
            _state: State<AppState>,
            user: AuthUser,
            tx: TenantTx,
            Query(query): Query<ListQuery>,
        ) -> Result<Json<Value>, ApiError> {
            user.require($read)?;
            let mut guard = guard(&tx).await?;
            let tx = guard
                .as_mut()
                .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

            let (items, total) = crud::list(
                tx,
                &$table,
                Some(query.term()),
                Some(query.status.as_str()),
                query.limit,
                query.offset(),
            )
            .await?;

            Ok(Json(json!({ "data": items, "meta": page_meta(&query, total) })))
        }

        async fn $detail(
            _state: State<AppState>,
            user: AuthUser,
            tx: TenantTx,
            Path(id): Path<String>,
        ) -> Result<Json<Value>, ApiError> {
            user.require($read)?;
            let mut guard = guard(&tx).await?;
            let tx = guard
                .as_mut()
                .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

            crud::find(tx, &$table, &id)
                .await?
                .ok_or(ApiError::NotFound)
                .map(Json)
        }

        async fn $create(
            _state: State<AppState>,
            user: AuthUser,
            tx: TenantTx,
            Json(body): Json<Value>,
        ) -> Result<Json<Value>, ApiError> {
            user.require($write)?;
            let payload = payload_of(&$table, body, &[$($required),*])?;

            let mut guard = guard(&tx).await?;
            let tx = guard
                .as_mut()
                .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

            crud::create(tx, &$table, &payload).await.map(Json)
        }

        async fn $update(
            _state: State<AppState>,
            user: AuthUser,
            tx: TenantTx,
            Path(id): Path<String>,
            Json(body): Json<Value>,
        ) -> Result<Json<Value>, ApiError> {
            user.require($write)?;
            let payload = payload_of(&$table, body, &[])?;

            let mut guard = guard(&tx).await?;
            let tx = guard
                .as_mut()
                .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

            crud::update(tx, &$table, &id, &payload)
                .await?
                .ok_or(ApiError::NotFound)
                .map(Json)
        }
    };
}

/// Bảng có route DELETE.
macro_rules! crud_routes {
    (
        list: $list:ident, detail: $detail:ident, create: $create:ident,
        update: $update:ident, delete: $remove:ident,
        table: $table:path, read: $read:expr, write: $write:expr,
        required: [$($required:literal),*] $(,)?
    ) => {
        crud_base!(
            list: $list, detail: $detail, create: $create, update: $update,
            table: $table, read: $read, write: $write,
            required: [$($required),*],
        );

        async fn $remove(
            _state: State<AppState>,
            user: AuthUser,
            tx: TenantTx,
            Path(id): Path<String>,
        ) -> Result<Json<Value>, ApiError> {
            user.require($write)?;
            let mut guard = guard(&tx).await?;
            let tx = guard
                .as_mut()
                .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

            crud::delete(tx, &$table, &id)
                .await?
                .ok_or(ApiError::NotFound)
                .map(Json)
        }
    };
}

/// Bảng không có route DELETE trong hợp đồng Nest.
macro_rules! crud_routes_read_write {
    (
        list: $list:ident, detail: $detail:ident, create: $create:ident,
        update: $update:ident,
        table: $table:path, read: $read:expr, write: $write:expr,
        required: [$($required:literal),*] $(,)?
    ) => {
        crud_base!(
            list: $list, detail: $detail, create: $create, update: $update,
            table: $table, read: $read, write: $write,
            required: [$($required),*],
        );
    };
}

/// Kiểm trường bắt buộc rồi lọc body theo whitelist. Nhận cả `camelCase` và
/// `snake_case` để không vỡ khi client cũ gửi tên cột.
fn payload_of(table: &Table, body: Value, required: &[&str]) -> Result<Payload, ApiError> {
    let object: Map<String, Value> = body
        .as_object()
        .cloned()
        .ok_or_else(|| ApiError::BadRequest("Body phải là JSON object.".to_string()))?;

    if !required.is_empty() {
        for name in required {
            let present = table
                .field(name)
                .and_then(|field| object.get(field.json).or_else(|| object.get(field.db)))
                .map(|value| match value {
                    Value::Null => false,
                    Value::String(text) => !text.trim().is_empty(),
                    _ => true,
                })
                .unwrap_or(false);
            if !present {
                return Err(ApiError::BadRequest(format!(
                    "Thiếu trường bắt buộc: {name}"
                )));
            }
        }
    }

    Payload::from_body(table, &object)
}

static PRODUCTS: Table = Table {
    name: "products",
    select: "id, sku, name, barcode, category_id, weight_kg::float8 AS weight_kg, \
             volume_cbm::float8 AS volume_cbm, description, image_url, status, \
             created_at, updated_at",
    order: "created_at DESC",
    fields: &[
        Field::text("id", "id"),
        Field::text("sku", "sku"),
        Field::text("name", "name"),
        Field::opt_text("barcode", "barcode"),
        Field::opt_text("category_id", "categoryId"),
        Field::float("weight_kg", "weightKg"),
        Field::float("volume_cbm", "volumeCbm"),
        Field::opt_text("description", "description"),
        Field::opt_text("image_url", "imageUrl"),
        Field::text("status", "status"),
        Field::timestamp("created_at", "createdAt"),
        Field::timestamp("updated_at", "updatedAt"),
    ],
    writable: &[
        "sku",
        "name",
        "barcode",
        "category_id",
        "weight_kg",
        "volume_cbm",
        "description",
        "image_url",
        "status",
    ],
    search: &["sku", "name", "barcode"],
    deleted_at: true,
    deletion: Deletion::Timestamp,
    updated_at: true,
};

static WAREHOUSES: Table = Table {
    name: "warehouses",
    select: "id, name, code, address, status, manager_id, created_at, updated_at",
    order: "name ASC",
    fields: &[
        Field::text("id", "id"),
        Field::text("name", "name"),
        Field::text("code", "code"),
        Field::text("address", "address"),
        Field::text("status", "status"),
        Field::opt_text("manager_id", "managerId"),
        Field::timestamp("created_at", "createdAt"),
        Field::timestamp("updated_at", "updatedAt"),
    ],
    writable: &["name", "code", "address", "status", "manager_id"],
    search: &["name", "code", "address"],
    deleted_at: true,
    deletion: Deletion::Timestamp,
    updated_at: true,
};

static BINS: Table = Table {
    name: "bins",
    select: "id, barcode, rack_id, warehouse_id, row_index, level_index, \
             max_weight_kg::float8 AS max_weight_kg, max_volume_cbm::float8 AS max_volume_cbm, \
             pos_x, pos_y, pos_z, created_at, updated_at",
    order: "warehouse_id ASC, rack_id ASC, row_index ASC, level_index ASC",
    fields: &[
        Field::text("id", "id"),
        Field::text("barcode", "barcode"),
        Field::text("rack_id", "rackId"),
        Field::text("warehouse_id", "warehouseId"),
        Field::int("row_index", "rowIndex"),
        Field::int("level_index", "levelIndex"),
        Field::float("max_weight_kg", "maxWeightKg"),
        Field::float("max_volume_cbm", "maxVolumeCbm"),
        Field::opt_int("pos_x", "posX"),
        Field::opt_int("pos_y", "posY"),
        Field::opt_int("pos_z", "posZ"),
        Field::timestamp("created_at", "createdAt"),
        Field::timestamp("updated_at", "updatedAt"),
    ],
    writable: &[
        "barcode",
        "rack_id",
        "warehouse_id",
        "row_index",
        "level_index",
        "max_weight_kg",
        "max_volume_cbm",
        "pos_x",
        "pos_y",
        "pos_z",
    ],
    search: &["barcode"],
    deleted_at: false,
    deletion: Deletion::Hard,
    updated_at: true,
};

static INVENTORY: Table = Table {
    name: "inventory",
    select: "id, warehouse_id, bin_id, product_id, batch_number, expiry_date, lpn, \
             quantity_on_hand, quantity_allocated, status, version, created_at, updated_at, \
             (SELECT p.sku FROM products p WHERE p.id = inventory.product_id) \
               AS product_sku",
    order: "updated_at DESC",
    fields: &[
        Field::text("id", "id"),
        Field::text("warehouse_id", "warehouseId"),
        Field::text("bin_id", "binId"),
        Field::text("product_id", "productId"),
        Field::opt_text("batch_number", "batchNumber"),
        Field::opt_timestamp("expiry_date", "expiryDate"),
        Field::opt_text("lpn", "lpn"),
        Field::int("quantity_on_hand", "quantityOnHand"),
        Field::int("quantity_allocated", "quantityAllocated"),
        Field::text("status", "status"),
        Field::int("version", "version"),
        Field::timestamp("created_at", "createdAt"),
        Field::timestamp("updated_at", "updatedAt"),
        Field::opt_text("product_sku", "productSku"),
    ],
    writable: &[],
    search: &["lpn", "batch_number"],
    deleted_at: false,
    deletion: Deletion::Hard,
    updated_at: true,
};

crud_routes!(
    list: list_products,
    detail: product_detail,
    create: create_product,
    update: update_product,
    delete: remove_product,
    table: PRODUCTS,
    read: Permission::InventoryRead,
    write: Permission::InventoryAdjust,
    required: ["sku", "name"],
);

// Hợp đồng Nest không có `DELETE /warehouses/:id` — xoá mềm chỉ qua
// `PATCH /warehouses/:id/soft-delete`.
crud_routes_read_write!(
    list: list_warehouses,
    detail: warehouse_detail,
    create: create_warehouse,
    update: update_warehouse,
    table: WAREHOUSES,
    read: Permission::WarehousesRead,
    write: Permission::WarehousesManage,
    required: ["name", "code", "address"],
);

// Hợp đồng Nest không có `DELETE /bins/:id`.
crud_routes_read_write!(
    list: list_bins,
    detail: bin_detail,
    create: create_bin,
    update: update_bin,
    table: BINS,
    read: Permission::InventoryRead,
    write: Permission::InventoryAdjust,
    required: ["barcode", "rack_id", "warehouse_id"],
);

/// `PATCH /products/:id/soft-delete` — Nest dùng đúng route này để đặt
/// `deleted_at`; `DELETE /products/:id` gọi cùng logic.
async fn soft_delete_product(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::InventoryAdjust)?;
    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    crud::delete(tx, &PRODUCTS, &id)
        .await?
        .ok_or(ApiError::NotFound)
        .map(Json)
}

async fn soft_delete_warehouse(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::WarehousesManage)?;
    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    crud::delete(tx, &WAREHOUSES, &id)
        .await?
        .ok_or(ApiError::NotFound)
        .map(Json)
}

/// `(id, code, type, created_at, updated_at)`.
type ZoneRow = (String, String, String, DateTime<Utc>, DateTime<Utc>);

fn zone_json(row: ZoneRow) -> Value {
    let (id, code, zone_type, created_at, updated_at) = row;
    json!({
        "id": id,
        "code": code,
        "type": zone_type,
        "createdAt": created_at.to_rfc3339(),
        "updatedAt": updated_at.to_rfc3339(),
    })
}

async fn list_zones(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::WarehousesManage)?;
    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let rows: Vec<ZoneRow> = sqlx::query_as(
        "SELECT id, code, \"type\", created_at, updated_at FROM zones \
         WHERE ($1 = '' OR warehouse_id = $1) ORDER BY code ASC LIMIT $2 OFFSET $3",
    )
    .bind(query.warehouse_id.trim())
    .bind(query.limit.clamp(1, 500))
    .bind(query.offset())
    .fetch_all(&mut **tx)
    .await?;

    let items: Vec<Value> = rows.into_iter().map(zone_json).collect();
    let total = items.len() as i64;

    Ok(Json(
        json!({ "data": items, "meta": page_meta(&query, total) }),
    ))
}

#[derive(Debug, Deserialize)]
struct CreateZoneBody {
    code: String,
    #[serde(rename = "type", default)]
    zone_type: String,
    #[serde(rename = "warehouseId", default)]
    warehouse_id: String,
}

async fn create_zone(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<CreateZoneBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::WarehousesManage)?;
    if body.code.trim().is_empty() || body.warehouse_id.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "Zone cần `code` và `warehouseId`.".to_string(),
        ));
    }

    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let row: ZoneRow = sqlx::query_as(
        "INSERT INTO zones (warehouse_id, code, \"type\") VALUES ($1, $2, $3) \
         RETURNING id, code, \"type\", created_at, updated_at",
    )
    .bind(body.warehouse_id.trim())
    .bind(body.code.trim())
    .bind(if body.zone_type.trim().is_empty() {
        "STORAGE"
    } else {
        body.zone_type.trim()
    })
    .fetch_one(&mut **tx)
    .await
    .map_err(map_fk_violation)?;

    Ok(Json(zone_json(row)))
}

/// `(id, barcode, rack_id, warehouse_id, row_index, level_index, max_weight_kg,
/// max_volume_cbm, pos_x, pos_y, pos_z, created_at, updated_at)`.
type BinRow = (
    String,
    String,
    String,
    String,
    i32,
    i32,
    f64,
    f64,
    Option<i32>,
    Option<i32>,
    Option<i32>,
    DateTime<Utc>,
    DateTime<Utc>,
);

/// `(id, zone_id, code, aisle, rows, levels, created_at, updated_at)`.
type RackRow = (
    String,
    String,
    String,
    String,
    i32,
    i32,
    DateTime<Utc>,
    DateTime<Utc>,
);

fn rack_json(row: RackRow) -> Value {
    let (id, zone_id, code, aisle, rows, levels, created_at, updated_at) = row;
    json!({
        "id": id,
        "zoneId": zone_id,
        "code": code,
        "aisle": aisle,
        "rows": rows,
        "levels": levels,
        "createdAt": created_at.to_rfc3339(),
        "updatedAt": updated_at.to_rfc3339(),
    })
}

async fn list_racks(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::WarehousesManage)?;
    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let rows: Vec<RackRow> = sqlx::query_as(
        "SELECT id, zone_id, code, aisle, rows, levels, created_at, updated_at FROM racks \
         WHERE ($1 = '' OR zone_id = $1) ORDER BY code ASC LIMIT $2 OFFSET $3",
    )
    .bind(query.zone_id.trim())
    .bind(query.limit.clamp(1, 500))
    .bind(query.offset())
    .fetch_all(&mut **tx)
    .await?;

    let items: Vec<Value> = rows.into_iter().map(rack_json).collect();
    let total = items.len() as i64;

    Ok(Json(
        json!({ "data": items, "meta": page_meta(&query, total) }),
    ))
}

#[derive(Debug, Deserialize)]
struct CreateRackBody {
    #[serde(rename = "zoneId", default)]
    zone_id: String,
    code: String,
    #[serde(default)]
    aisle: String,
    #[serde(default)]
    rows: Option<i32>,
    #[serde(default)]
    levels: Option<i32>,
}

async fn create_rack(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<CreateRackBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::WarehousesManage)?;
    if body.code.trim().is_empty() {
        return Err(ApiError::BadRequest("Rack cần `code`.".to_string()));
    }

    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    // Nest cho phép bỏ `zoneId` và tự gán zone đầu tiên; giữ hành vi đó.
    let zone_id = if body.zone_id.trim().is_empty() {
        sqlx::query_scalar("SELECT id FROM zones ORDER BY code ASC LIMIT 1")
            .fetch_optional(&mut **tx)
            .await?
            .ok_or_else(|| ApiError::BadRequest("Chưa có zone để gán rack.".to_string()))?
    } else {
        body.zone_id.trim().to_string()
    };

    let row: RackRow = sqlx::query_as(
        "INSERT INTO racks (zone_id, code, aisle, rows, levels) VALUES ($1, $2, $3, $4, $5) \
         RETURNING id, zone_id, code, aisle, rows, levels, created_at, updated_at",
    )
    .bind(&zone_id)
    .bind(body.code.trim())
    .bind(body.aisle.trim())
    .bind(body.rows.unwrap_or(1).max(1))
    .bind(body.levels.unwrap_or(1).max(1))
    .fetch_one(&mut **tx)
    .await
    .map_err(map_fk_violation)?;

    Ok(Json(rack_json(row)))
}

async fn list_location_bins(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::WarehousesManage)?;
    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant.".to_string()))?;

    let (items, total) = crud::list(
        tx,
        &BINS,
        Some(query.term()),
        None,
        query.limit,
        query.offset(),
    )
    .await?;

    Ok(Json(
        json!({ "data": items, "meta": page_meta(&query, total) }),
    ))
}

#[derive(Debug, Deserialize)]
struct CreateLocationBinBody {
    barcode: String,
    #[serde(rename = "rackId", default)]
    rack_id: String,
    #[serde(rename = "warehouseId", default)]
    warehouse_id: String,
    #[serde(rename = "rowIndex", default)]
    row_index: Option<i32>,
    #[serde(rename = "levelIndex", default)]
    level_index: Option<i32>,
}

async fn create_location_bin(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<CreateLocationBinBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::WarehousesManage)?;
    if body.barcode.trim().is_empty() {
        return Err(ApiError::BadRequest("Bin cần `barcode`.".to_string()));
    }

    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    // Nest tự chọn rack/warehouse đầu tiên khi thiếu; giữ để import hàng loạt
    // không cần truyền cả cây vị trí.
    let (rack_id, warehouse_id) = if body.rack_id.trim().is_empty() {
        let row: Option<(String, String)> =
            sqlx::query_as("SELECT r.id, z.warehouse_id FROM racks r JOIN zones z ON z.id = r.zone_id ORDER BY r.code ASC LIMIT 1")
                .fetch_optional(&mut **tx)
                .await?;
        row.ok_or_else(|| ApiError::BadRequest("Chưa có rack để gán bin.".to_string()))?
    } else {
        let warehouse: Option<String> = if body.warehouse_id.trim().is_empty() {
            sqlx::query_scalar(
                "SELECT z.warehouse_id FROM racks r JOIN zones z ON z.id = r.zone_id WHERE r.id = $1",
            )
            .bind(body.rack_id.trim())
            .fetch_optional(&mut **tx)
            .await?
        } else {
            Some(body.warehouse_id.trim().to_string())
        };
        let warehouse =
            warehouse.ok_or_else(|| ApiError::BadRequest("Rack không tồn tại.".to_string()))?;
        (body.rack_id.trim().to_string(), warehouse)
    };

    let row: BinRow = sqlx::query_as(
        "INSERT INTO bins (barcode, rack_id, warehouse_id, row_index, level_index) \
         VALUES ($1, $2, $3, $4, $5) \
         RETURNING id, barcode, rack_id, warehouse_id, row_index, level_index, \
                   max_weight_kg::float8, max_volume_cbm::float8, pos_x, pos_y, pos_z, \
                   created_at, updated_at",
    )
    .bind(body.barcode.trim())
    .bind(&rack_id)
    .bind(&warehouse_id)
    .bind(body.row_index.unwrap_or(1).max(1))
    .bind(body.level_index.unwrap_or(1).max(1))
    .fetch_one(&mut **tx)
    .await
    .map_err(map_fk_violation)?;

    Ok(Json(json!({
        "id": row.0,
        "barcode": row.1,
        "rackId": row.2,
        "warehouseId": row.3,
        "rowIndex": row.4,
        "levelIndex": row.5,
        "maxWeightKg": row.6,
        "maxVolumeCbm": row.7,
        "posX": row.8,
        "posY": row.9,
        "posZ": row.10,
        "createdAt": row.11.to_rfc3339(),
        "updatedAt": row.12.to_rfc3339(),
    })))
}

fn map_fk_violation(error: sqlx::Error) -> ApiError {
    match &error {
        sqlx::Error::Database(database)
            if matches!(database.code().as_deref(), Some("23503") | Some("23505")) =>
        {
            ApiError::BadRequest("Dữ liệu tham chiếu không tồn tại hoặc bị trùng.".to_string())
        }
        _ => ApiError::Database(error),
    }
}

async fn list_inventory(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::InventoryRead)?;
    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let (items, total) = crud::list(
        tx,
        &INVENTORY,
        Some(query.term()),
        Some(query.status.as_str()),
        query.limit,
        query.offset(),
    )
    .await?;

    Ok(Json(
        json!({ "data": items, "meta": page_meta(&query, total) }),
    ))
}

async fn inventory_detail(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::InventoryRead)?;
    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    crud::find(tx, &INVENTORY, &id)
        .await?
        .ok_or(ApiError::NotFound)
        .map(Json)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(name: &str) -> &'static Table {
        if name == "products" {
            &PRODUCTS
        } else if name == "warehouses" {
            &WAREHOUSES
        } else {
            &BINS
        }
    }

    #[test]
    fn every_writable_column_exists_in_fields() {
        // Nếu `writable` có cột không nằm trong `select`, UPDATE/INSERT vẫn chạy
        // nhưng response thiếu field — lỗi im lặng. Test này chặn nó.
        for name in ["products", "warehouses", "bins"] {
            let definition = table(name);
            for column in definition.writable {
                assert!(
                    definition.field(column).is_some(),
                    "{name}: writable {column} chưa khai trong fields"
                );
            }
        }
    }

    #[test]
    fn search_columns_are_declared() {
        for name in ["products", "warehouses", "bins"] {
            let definition = table(name);
            for column in definition.search {
                assert!(
                    definition.field(column).is_some(),
                    "{name}: search {column} chưa khai trong fields"
                );
            }
        }
    }

    #[test]
    fn bin_table_has_no_deleted_at() {
        // bins không có cột deleted_at; khai sai sẽ làm mọi SELECT lỗi.
        assert!(!BINS.deleted_at);
        assert!(matches!(BINS.deletion, Deletion::Hard));
    }

    #[test]
    fn inventory_is_read_only_through_generic_crud() {
        // Ghi tồn kho phải qua /inventory/adjust (transaction riêng, cộng trừ
        // có kiểm soát) — không cho UPDATE trực tiếp qua whitelist.
        assert!(INVENTORY.writable.is_empty());
    }

    #[test]
    fn required_fields_are_rejected_when_missing() {
        let body: Value = serde_json::from_str(r#"{"sku":"SP-1"}"#).expect("json");
        assert!(payload_of(&PRODUCTS, body, &["sku", "name"]).is_err());
    }

    #[test]
    fn payload_accepts_camel_and_snake_case() {
        let camel: Value =
            serde_json::from_str(r#"{"sku":"SP-1","name":"Áo","weightKg":0.4}"#).expect("json");
        let payload = payload_of(&PRODUCTS, camel, &["sku", "name"]).expect("payload");
        assert!(payload.columns.contains(&"weight_kg"));

        let snake: Value =
            serde_json::from_str(r#"{"sku":"SP-2","name":"Quần","weight_kg":0.5}"#).expect("json");
        let payload = payload_of(&PRODUCTS, snake, &["sku", "name"]).expect("payload");
        assert!(payload.columns.contains(&"weight_kg"));
    }
}
