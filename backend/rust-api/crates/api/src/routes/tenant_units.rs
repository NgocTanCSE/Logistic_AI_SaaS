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

//! WMS: sản phẩm, kho, vị trí (zone/rack/bin), tồn kho.
//!
//! Gói B9 đã chuyển các nghiệp vụ tồn kho nâng cao (`/inventory/adjust`,
//! `/inventory/receive`, `/inventory/transfer`, `/inventory/cycle-counts`,
//! `/inventory/ops/*`, `/products/import`) sang `tenant_wms_ops.rs`. File này
//! giữ master data (sản phẩm, kho, zone/rack/bin) và đọc tồn kho; mọi thao tác
//! ghi đều ghi audit trong cùng transaction tenant.
//!
//! Bảng phẳng dùng `crud::Table`; zone/rack có lọc theo parent nên viết riêng.

use axum::{
    extract::{Path, Query, State},
    routing::get,
    Json, Router,
};
use domain::Permission;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlx::{Postgres, Transaction};

use crate::{
    auth::AuthUser,
    crud::{self, Deletion, Field, Payload, Table},
    error::ApiError,
    routes::{
        audit::{self, Entry},
        net::ClientIp,
        support::{camel_key, camelize},
    },
    state::AppState,
};

use infra::{DbTime, TenantTx};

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
    #[serde(default, rename = "warehouseId")]
    warehouse_id: String,
    #[serde(default, rename = "rackId")]
    rack_id: String,
    #[serde(default, rename = "zoneId")]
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
        resource: $resource:literal, created_action: $created_action:literal,
        updated_action: $updated_action:literal,
        required: [$($required:literal),*] $(,)?
    ) => {
        crud_base!(
            list: $list, detail: $detail, create: $create, update: $update,
            table: $table, read: $read, write: $write,
            resource: $resource, created_action: $created_action,
            updated_action: $updated_action,
            required: [$($required),*], envelope: false,
        );
    };
    (
        list: $list:ident, detail: $detail:ident, create: $create:ident,
        update: $update:ident,
        table: $table:path, read: $read:expr, write: $write:expr,
        resource: $resource:literal, created_action: $created_action:literal,
        updated_action: $updated_action:literal,
        required: [$($required:literal),*], envelope: $envelope:literal,
        include: $include:expr $(,)?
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

            // `include` là danh sách cột jsonb lồng (vd `product`, `bin`,
            // `warehouse`) giống Prisma `include`. Trả bằng `to_jsonb` để đúng
            // mọi cột hiện có, không phải liệt kê tay từng field.
            let (mut items, total) = crud::list(
                tx,
                &$table,
                Some(query.term()),
                Some(query.status.as_str()),
                query.limit,
                query.offset(),
            )
            .await?;

            if let Some(extra) = $include {
                let extra = extra.as_object().cloned().unwrap_or_default();
                for item in items.iter_mut() {
                    if let Some(object) = item.as_object_mut() {
                        for (key, value) in &extra {
                            object.insert(key.clone(), camelize(value.clone()));
                        }
                    }
                }
            }

            if $envelope {
                return Ok(Json(json!({ "data": items, "meta": page_meta(&query, total) })));
            }
            let _ = total;
            Ok(Json(Value::Array(items)))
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
            let value = crud::find(tx, &$table, &id)
                .await?
                .ok_or(ApiError::NotFound)?;
            Ok(Json(value))
        }

        async fn $create(
            _state: State<AppState>,
            user: AuthUser,
            tx: TenantTx,
            ip: ClientIp,
            Json(body): Json<Value>,
        ) -> Result<Json<Value>, ApiError> {
            user.require($write)?;
            user.require_app("wms")?;
            let payload = payload_of(&$table, body, &[$($required),*])?;
            let mut guard = guard(&tx).await?;
            let tx = guard
                .as_mut()
                .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;
            let value = crud::create(tx, &$table, &payload).await?;
            audit::record(
                tx,
                Entry::new(&user, &ip, $created_action, $resource)
                    .with_resource(resource_id(&value))
                    .with_new(value.clone()),
            )
            .await?;
            Ok(Json(value))
        }

        async fn $update(
            _state: State<AppState>,
            user: AuthUser,
            tx: TenantTx,
            ip: ClientIp,
            Path(id): Path<String>,
            Json(body): Json<Value>,
        ) -> Result<Json<Value>, ApiError> {
            user.require($write)?;
            user.require_app("wms")?;
            let payload = payload_of(&$table, body, &[])?;
            let mut guard = guard(&tx).await?;
            let tx = guard
                .as_mut()
                .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;
            let old = crud::find(tx, &$table, &id)
                .await?
                .ok_or(ApiError::NotFound)?;
            let value = crud::update(tx, &$table, &id, &payload)
                .await?
                .ok_or(ApiError::NotFound)?;
            audit::record(
                tx,
                Entry::new(&user, &ip, $updated_action, $resource)
                    .with_resource(&id)
                    .with_old(old)
                    .with_new(value.clone()),
            )
            .await?;
            Ok(Json(value))
        }
    };
    (
        list: $list:ident, detail: $detail:ident, create: $create:ident,
        update: $update:ident,
        table: $table:path, read: $read:expr, write: $write:expr,
        resource: $resource:literal, created_action: $created_action:literal,
        updated_action: $updated_action:literal,
        required: [$($required:literal),*], envelope: $envelope:literal $(,)?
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

            // Nest dùng envelope `{data, meta}` cho vài bảng (products,
            // inventory) nhưng trả **mảng trần** cho bảng master data
            // (warehouses, branches, zones, racks, bins). Cờ `envelope` giữ
            // đúng từng bảng để portal Next và bản Leptos đọc cùng shape.
            if $envelope {
                return Ok(Json(json!({ "data": items, "meta": page_meta(&query, total) })));
            }
            let _ = total;
            Ok(Json(Value::Array(items)))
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
            ip: ClientIp,
            Json(body): Json<Value>,
        ) -> Result<Json<Value>, ApiError> {
            user.require($write)?;
            user.require_app("wms")?;
            let payload = payload_of(&$table, body, &[$($required),*])?;

            let mut guard = guard(&tx).await?;
            let tx = guard
                .as_mut()
                .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

            let value = crud::create(tx, &$table, &payload).await?;
            audit::record(
                tx,
                Entry::new(&user, &ip, $created_action, $resource)
                    .with_resource(resource_id(&value))
                    .with_new(value.clone()),
            )
            .await?;
            Ok(Json(value))
        }

        async fn $update(
            _state: State<AppState>,
            user: AuthUser,
            tx: TenantTx,
            ip: ClientIp,
            Path(id): Path<String>,
            Json(body): Json<Value>,
        ) -> Result<Json<Value>, ApiError> {
            user.require($write)?;
            user.require_app("wms")?;
            let payload = payload_of(&$table, body, &[])?;

            let mut guard = guard(&tx).await?;
            let tx = guard
                .as_mut()
                .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

            let old = crud::find(tx, &$table, &id)
                .await?
                .ok_or(ApiError::NotFound)?;
            let value = crud::update(tx, &$table, &id, &payload)
                .await?
                .ok_or(ApiError::NotFound)?;
            audit::record(
                tx,
                Entry::new(&user, &ip, $updated_action, $resource)
                    .with_resource(&id)
                    .with_old(old)
                    .with_new(value.clone()),
            )
            .await?;
            Ok(Json(value))
        }
    };
}

/// Bảng có route DELETE.
macro_rules! crud_routes {
    (
        list: $list:ident, detail: $detail:ident, create: $create:ident,
        update: $update:ident, delete: $remove:ident,
        table: $table:path, read: $read:expr, write: $write:expr,
        resource: $resource:literal, created_action: $created_action:literal,
        updated_action: $updated_action:literal, deleted_action: $deleted_action:literal,
        required: [$($required:literal),*], envelope: $envelope:literal $(,)?
    ) => {
        crud_base!(
            list: $list, detail: $detail, create: $create, update: $update,
            table: $table, read: $read, write: $write,
            resource: $resource, created_action: $created_action,
            updated_action: $updated_action,
            required: [$($required),*], envelope: $envelope,
        );

        async fn $remove(
            _state: State<AppState>,
            user: AuthUser,
            tx: TenantTx,
            ip: ClientIp,
            Path(id): Path<String>,
        ) -> Result<Json<Value>, ApiError> {
            user.require($write)?;
            user.require_app("wms")?;
            let mut guard = guard(&tx).await?;
            let tx = guard
                .as_mut()
                .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

            let old = crud::find(tx, &$table, &id)
                .await?
                .ok_or(ApiError::NotFound)?;
            let value = crud::delete(tx, &$table, &id)
                .await?
                .ok_or(ApiError::NotFound)?;
            audit::record(
                tx,
                Entry::new(&user, &ip, $deleted_action, $resource)
                    .with_resource(&id)
                    .with_old(old)
                    .with_new(json!({ "deleted": true })),
            )
            .await?;
            Ok(Json(value))
        }
    };
}

/// Lấy `id` từ object trả về của CRUD để gắn vào audit.
fn resource_id(value: &Value) -> String {
    value
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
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
    // Trả đủ cột như Prisma `findMany` (Nest không `select`): portal Next đọc
    // `tenantId`/`deletedAt`, thiếu là lệch shape dù dữ liệu giống.
    select: "id, sku, name, barcode, category_id, weight_kg::float8 AS weight_kg, \
             volume_cbm::float8 AS volume_cbm, description, image_url, status, \
             tenant_id, created_at, updated_at, deleted_at",
    // Nest `products.controller` sắp `orderBy: { name: 'asc' }`; sắp theo
    // `created_at` làm hai backend trả thứ tự khác nhau trên cùng dữ liệu.
    order: "name ASC",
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
        Field::text("tenant_id", "tenantId"),
        Field::timestamp("created_at", "createdAt"),
        Field::timestamp("updated_at", "updatedAt"),
        Field::opt_timestamp("deleted_at", "deletedAt"),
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

/// Trần số dòng cho bảng mà Nest **không** phân trang: đủ rộng cho dữ liệu thật
/// nhưng vẫn có chặn trên, khớp trần `crud::list` (500).
const MAX_UNPAGED_ROWS: i64 = 500;

static WAREHOUSES: Table = Table {
    name: "warehouses",
    select: "id, name, code, address, status, manager_id, tenant_id, \
             created_at, updated_at, deleted_at",
    order: "name ASC",
    fields: &[
        Field::text("id", "id"),
        Field::text("name", "name"),
        Field::text("code", "code"),
        Field::text("address", "address"),
        Field::text("status", "status"),
        Field::opt_text("manager_id", "managerId"),
        Field::text("tenant_id", "tenantId"),
        Field::timestamp("created_at", "createdAt"),
        Field::timestamp("updated_at", "updatedAt"),
        Field::opt_timestamp("deleted_at", "deletedAt"),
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
             pos_x, pos_y, pos_z, tenant_id, created_at, updated_at",
    // Nest `locations.listBins` trả mảng trần; `tenantId` cũng có trong row.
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
        Field::text("tenant_id", "tenantId"),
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
    // Nest `inventory.findMany({ include: { product, bin, warehouse } })` trả
    // **full row** của ba bảng liên quan. `product_sku` là field phẳng Rust tự
    // thêm trước đây — giữ để FE cũ không vỡ, nhưng portal Next đọc `product.sku`.
    select: "id, warehouse_id, bin_id, product_id, batch_number, expiry_date, lpn, \
             quantity_on_hand, quantity_allocated, status, version, tenant_id, \
             created_at, updated_at",
    // Nest `inventory.controller.list` sắp `[{warehouseId: asc}, {productId: asc}]`;
    // sắp theo `updated_at` khiến hai backend trả trang 20 dòng khác nhau.
    order: "warehouse_id ASC, product_id ASC",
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
        Field::text("tenant_id", "tenantId"),
        Field::timestamp("created_at", "createdAt"),
        Field::timestamp("updated_at", "updatedAt"),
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
    resource: "Product",
    created_action: "PRODUCT_CREATED",
    updated_action: "PRODUCT_UPDATED",
    deleted_action: "PRODUCT_DELETED",
    required: ["sku", "name"],
    // Nest `products.controller` trả `{data, meta}` (có phân trang).
    envelope: true,
);

// Hợp đồng Nest không có `DELETE /warehouses/:id` — xoá mềm chỉ qua
// `PATCH /warehouses/:id/soft-delete`.
// Nest `warehouses.list` trả mảng trần và mỗi dòng kèm `manager` (full
// `tenant_users`), còn detail include `zones.racks.bins` — viết tay cả hai thay
// vì dùng macro.
const WAREHOUSE_RELATIONS: Relations = Relations {
    items: &[relation("manager", "tenant_users", "manager_id")],
};

async fn create_warehouse(
    _state: State<AppState>,
    user: AuthUser,
    tenant_tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("wms")?;
    user.require(Permission::WarehousesManage)?;
    let payload = payload_of(&WAREHOUSES, body, &["name", "code", "address"])?;

    let mut guard = guard(&tenant_tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;
    let value = crud::create(tx, &WAREHOUSES, &payload).await?;
    audit::record(
        tx,
        Entry::new(&user, &ip, "WAREHOUSE_CREATED", "Warehouse")
            .with_resource(resource_id(&value))
            .with_new(value.clone()),
    )
    .await?;
    Ok(Json(value))
}

async fn update_warehouse(
    _state: State<AppState>,
    user: AuthUser,
    tenant_tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("wms")?;
    user.require(Permission::WarehousesManage)?;
    let payload = payload_of(&WAREHOUSES, body, &[])?;

    let mut guard = guard(&tenant_tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;
    let old = crud::find(tx, &WAREHOUSES, &id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let value = crud::update(tx, &WAREHOUSES, &id, &payload)
        .await?
        .ok_or(ApiError::NotFound)?;
    audit::record(
        tx,
        Entry::new(&user, &ip, "WAREHOUSE_UPDATED", "Warehouse")
            .with_resource(&id)
            .with_old(old)
            .with_new(value.clone()),
    )
    .await?;
    Ok(Json(value))
}

async fn list_warehouses(
    _state: State<AppState>,
    user: AuthUser,
    tenant_tx: TenantTx,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::WarehousesRead)?;
    let mut guard = guard(&tenant_tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    // Nest `warehouse.findMany({ include: { manager: true }, orderBy })` **không**
    // phân trang ⇒ trả mọi kho của tenant. Áp `limit` của query (mặc định 20) làm
    // hai backend lệch ngay khi tenant có hơn 20 kho — chỉ lộ sau khi thêm kho
    // thứ 21. Dùng trần của `crud::list` (500) thay vì `query.limit`.
    let (mut items, _total) = crud::list(
        tx,
        &WAREHOUSES,
        Some(query.term()),
        Some(query.status.as_str()),
        MAX_UNPAGED_ROWS,
        0,
    )
    .await?;
    enrich_relations(tx, &mut items, WAREHOUSE_RELATIONS).await?;

    Ok(Json(Value::Array(items)))
}

async fn warehouse_detail(
    _state: State<AppState>,
    user: AuthUser,
    tenant_tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::WarehousesRead)?;
    let mut guard = guard(&tenant_tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let value = crud::find(tx, &WAREHOUSES, &id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let mut items = vec![value];
    enrich_relations(tx, &mut items, WAREHOUSE_RELATIONS).await?;
    let mut value = items.remove(0);
    attach_warehouse_tree(tx, &mut value, &id).await?;
    Ok(Json(value))
}

/// `zones → racks → bins` như `include` lồng của Nest ở `warehouses.detail`.
async fn attach_warehouse_tree(
    tx: &mut Transaction<'static, Postgres>,
    value: &mut Value,
    warehouse_id: &str,
) -> Result<(), ApiError> {
    let zones: Vec<(Value,)> =
        sqlx::query_as("SELECT to_jsonb(z) FROM zones z WHERE z.warehouse_id = $1 ORDER BY z.code")
            .bind(warehouse_id)
            .fetch_all(&mut **tx)
            .await?;

    let mut zone_rows: Vec<Value> = zones.into_iter().map(|(zone,)| camelize(zone)).collect();

    for zone in zone_rows.iter_mut() {
        let Some(zone_id) = zone.get("id").and_then(Value::as_str).map(str::to_string) else {
            continue;
        };
        let racks: Vec<(Value,)> =
            sqlx::query_as("SELECT to_jsonb(r) FROM racks r WHERE r.zone_id = $1 ORDER BY r.code")
                .bind(&zone_id)
                .fetch_all(&mut **tx)
                .await?;

        let mut rack_rows: Vec<Value> = racks.into_iter().map(|(rack,)| camelize(rack)).collect();
        for rack in rack_rows.iter_mut() {
            let Some(rack_id) = rack.get("id").and_then(Value::as_str).map(str::to_string) else {
                continue;
            };
            let bins: Vec<(Value,)> = sqlx::query_as(
                "SELECT to_jsonb(b) FROM bins b WHERE b.rack_id = $1 \
                 ORDER BY b.row_index, b.level_index",
            )
            .bind(&rack_id)
            .fetch_all(&mut **tx)
            .await?;
            if let Some(object) = rack.as_object_mut() {
                object.insert(
                    "bins".to_string(),
                    Value::Array(bins.into_iter().map(|(bin,)| camelize(bin)).collect()),
                );
            }
        }

        if let Some(object) = zone.as_object_mut() {
            object.insert("racks".to_string(), Value::Array(rack_rows));
        }
    }

    if let Some(object) = value.as_object_mut() {
        object.insert("zones".to_string(), Value::Array(zone_rows));
    }
    Ok(())
}

// `GET /bins` trả kèm `rack`/`warehouse` như `include` của Prisma nên viết
// tay thay vì dùng macro; hợp đồng Nest không có `DELETE /bins/:id`.
async fn list_bins(
    _state: State<AppState>,
    user: AuthUser,
    tenant_tx: TenantTx,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::InventoryRead)?;

    let mut guard = guard(&tenant_tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let (mut items, total) = crud::list(
        tx,
        &BINS,
        Some(query.term()),
        Some(query.status.as_str()),
        query.limit,
        query.offset(),
    )
    .await?;

    enrich_relations(tx, &mut items, BIN_RELATIONS).await?;

    Ok(Json(
        json!({ "data": items, "meta": page_meta(&query, total) }),
    ))
}

async fn bin_detail(
    _state: State<AppState>,
    user: AuthUser,
    tenant_tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::InventoryRead)?;

    let mut guard = guard(&tenant_tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let value = crud::find(tx, &BINS, &id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let mut items = vec![value];
    enrich_relations(tx, &mut items, BIN_RELATIONS).await?;
    Ok(Json(items.remove(0)))
}

async fn create_bin(
    _state: State<AppState>,
    user: AuthUser,
    tenant_tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("wms")?;
    user.require(Permission::WarehousesManage)?;
    let payload = payload_of(&BINS, body, &["barcode", "rack_id", "warehouse_id"])?;

    let mut guard = guard(&tenant_tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;
    let value = crud::create(tx, &BINS, &payload).await?;
    audit::record(
        tx,
        Entry::new(&user, &ip, "BIN_CREATED", "Bin")
            .with_resource(resource_id(&value))
            .with_new(value.clone()),
    )
    .await?;
    Ok(Json(value))
}

async fn update_bin(
    _state: State<AppState>,
    user: AuthUser,
    tenant_tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("wms")?;
    user.require(Permission::WarehousesManage)?;
    let payload = payload_of(&BINS, body, &[])?;

    let mut guard = guard(&tenant_tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;
    let old = crud::find(tx, &BINS, &id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let value = crud::update(tx, &BINS, &id, &payload)
        .await?
        .ok_or(ApiError::NotFound)?;
    audit::record(
        tx,
        Entry::new(&user, &ip, "BIN_UPDATED", "Bin")
            .with_resource(&id)
            .with_old(old)
            .with_new(value.clone()),
    )
    .await?;
    Ok(Json(value))
}

/// Một quan hệ cần gắn vào bản ghi: lấy id ở cột `fk` của bản ghi rồi đọc
/// full row của bảng `table` để gắn vào khoá `json_key`. `nested` cho trường
/// hợp Prisma include lồng hai cấp (`rack: { include: { zone: true } }`).
struct Relation {
    json_key: &'static str,
    table: &'static str,
    fk: &'static str,
    nested: Option<(&'static str, &'static str, &'static str)>,
}

/// Danh sách quan hệ của một bảng.
struct Relations {
    items: &'static [Relation],
}

const fn relation(json_key: &'static str, table: &'static str, fk: &'static str) -> Relation {
    Relation {
        json_key,
        table,
        fk,
        nested: None,
    }
}

/// Relations cho `GET /locations/bins`: Nest `locations.listBins` là
/// `include: { rack: true, warehouse: true }` — **không** lồng `zone` vào rack
/// (khác `/bins` của inventory controller dùng `BIN_RELATIONS`).
const LOCATION_BIN_RELATIONS: Relations = Relations {
    items: &[
        relation("rack", "racks", "rack_id"),
        relation("warehouse", "warehouses", "warehouse_id"),
    ],
};

const BIN_RELATIONS: Relations = Relations {
    items: &[
        // Nest `bins.controller.list` include `rack: { include: { zone: true } }`.
        Relation {
            json_key: "rack",
            table: "racks",
            fk: "rack_id",
            nested: Some(("zone", "zones", "zone_id")),
        },
        relation("warehouse", "warehouses", "warehouse_id"),
    ],
};

const INVENTORY_RELATIONS: Relations = Relations {
    items: &[
        relation("product", "products", "product_id"),
        relation("bin", "bins", "bin_id"),
        relation("warehouse", "warehouses", "warehouse_id"),
    ],
};

/// Đọc full row của `table` theo tập id; trả map id → JSON camelCase.
async fn load_by_ids(
    tx: &mut Transaction<'static, Postgres>,
    table: &str,
    ids: &[String],
) -> Result<std::collections::HashMap<String, Value>, ApiError> {
    let mut related = std::collections::HashMap::new();
    if ids.is_empty() || !sql_ident_ok(table) {
        return Ok(related);
    }

    let sql = format!("SELECT r.id, to_jsonb(r) FROM {table} r WHERE r.id = ANY($1)");
    let rows: Vec<(String, Value)> = sqlx::query_as(&sql).bind(ids).fetch_all(&mut **tx).await?;
    for (id, value) in rows {
        related.insert(id, camelize(value));
    }
    Ok(related)
}

/// Chỉ cho tên bảng/cột `[a-z0-9_]` — mọi tên đều là hằng trong code, đây là
/// chốt chặn thứ hai để không bao giờ nối chuỗi SQL từ input.
fn sql_ident_ok(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
}

/// Gắn quan hệ vào từng bản ghi (một query mỗi quan hệ cho cả lô — không N+1).
async fn enrich_relations(
    tx: &mut Transaction<'static, Postgres>,
    items: &mut [Value],
    relations: Relations,
) -> Result<(), ApiError> {
    if items.is_empty() {
        return Ok(());
    }

    for relation in relations.items {
        if !sql_ident_ok(relation.table) || !sql_ident_ok(relation.fk) {
            continue;
        }

        // Bản ghi đã ở dạng camelCase (`productId`), còn `fk` là tên cột DB
        // (`product_id`) — phải quy đổi trước khi đọc.
        let fk_key = &camel_key(relation.fk);

        let ids: Vec<String> = items
            .iter()
            .filter_map(|item| item.get(fk_key).and_then(Value::as_str).map(str::to_string))
            .collect();

        let mut related = load_by_ids(tx, relation.table, &ids).await?;

        // Include lồng: gắn bảng cấp hai vào từng row cấp một.
        if let Some((nested_key, nested_table, nested_fk)) = relation.nested {
            if sql_ident_ok(nested_table) && sql_ident_ok(nested_fk) {
                let nested_key_src = camel_key(nested_fk);
                let nested_ids: Vec<String> = related
                    .values()
                    .filter_map(|row| {
                        row.get(&nested_key_src)
                            .and_then(Value::as_str)
                            .map(str::to_string)
                    })
                    .collect();
                let nested_rows = load_by_ids(tx, nested_table, &nested_ids).await?;
                for row in related.values_mut() {
                    let Some(object) = row.as_object_mut() else {
                        continue;
                    };
                    let key = object
                        .get(&nested_key_src)
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let value = key
                        .and_then(|key| nested_rows.get(&key).cloned())
                        .unwrap_or(Value::Null);
                    object.insert(nested_key.to_string(), value);
                }
            }
        }

        for item in items.iter_mut() {
            let Some(object) = item.as_object_mut() else {
                continue;
            };
            let key = object
                .get(fk_key)
                .and_then(Value::as_str)
                .map(str::to_string);
            match key.and_then(|key| related.get(&key).cloned()) {
                Some(value) => {
                    object.insert(relation.json_key.to_string(), value);
                }
                None => {
                    object.insert(relation.json_key.to_string(), Value::Null);
                }
            }
        }
    }

    Ok(())
}

/// `PATCH /products/:id/soft-delete` — Nest dùng đúng route này để đặt
/// `deleted_at`; `DELETE /products/:id` gọi cùng logic.
async fn soft_delete_product(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("wms")?;
    user.require(Permission::InventoryAdjust)?;
    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let old = crud::find(tx, &PRODUCTS, &id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let value = crud::delete(tx, &PRODUCTS, &id)
        .await?
        .ok_or(ApiError::NotFound)?;
    audit::record(
        tx,
        Entry::new(&user, &ip, "PRODUCT_SOFT_DELETED", "Product")
            .with_resource(&id)
            .with_old(old)
            .with_new(json!({ "deleted": true, "soft": true })),
    )
    .await?;
    Ok(Json(value))
}

async fn soft_delete_warehouse(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("wms")?;
    user.require(Permission::WarehousesManage)?;
    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let old = crud::find(tx, &WAREHOUSES, &id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let value = crud::delete(tx, &WAREHOUSES, &id)
        .await?
        .ok_or(ApiError::NotFound)?;
    audit::record(
        tx,
        Entry::new(&user, &ip, "WAREHOUSE_SOFT_DELETED", "Warehouse")
            .with_resource(&id)
            .with_old(old)
            .with_new(json!({ "deleted": true, "soft": true })),
    )
    .await?;
    Ok(Json(value))
}

/// `(id, code, type, created_at, updated_at)`.
/// `(zone_json, warehouse_json)` — Nest `zone.findMany({ include: { warehouse: true } })`
/// trả **toàn bộ** cột `zones` (có `tenantId`) kèm `warehouse` full row; liệt kê
/// tay từng cột làm thiếu field mỗi khi schema thêm cột.
type ZoneRow = (Value, Option<Value>);

fn zone_json(tx_warehouse: Option<Value>, row: ZoneRow) -> Value {
    let (zone, _) = row;
    let mut value = camelize(zone);
    if let Some(object) = value.as_object_mut() {
        object.insert(
            "warehouse".to_string(),
            tx_warehouse.map_or(Value::Null, camelize),
        );
    }
    value
}

/// Quan hệ lồng của zone (Nest `include: { warehouse: true }`).
const ZONE_RELATIONS: Relations = Relations {
    items: &[relation("warehouse", "warehouses", "warehouse_id")],
};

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

    // Nest `zone.findMany({ include: { warehouse: true } })` **không** phân trang.
    // Áp `query.limit` (mặc định 20) làm Rust chỉ trả 20/25 zone — chỉ lộ khi
    // tenant có hơn 20 zone. Dùng trần chung `MAX_UNPAGED_ROWS`.
    let rows: Vec<(Value,)> = sqlx::query_as(
        "SELECT to_jsonb(z) FROM zones z \
         WHERE ($1 = '' OR z.warehouse_id = $1) ORDER BY z.code ASC LIMIT $2",
    )
    .bind(query.warehouse_id.trim())
    .bind(MAX_UNPAGED_ROWS)
    .fetch_all(&mut **tx)
    .await?;

    let mut items: Vec<Value> = rows.into_iter().map(|(zone,)| camelize(zone)).collect();
    enrich_relations(tx, &mut items, ZONE_RELATIONS).await?;
    // Nest trả **mảng trần** (`zone.findMany` không bọc `{data, meta}`), nên
    // bọc envelope ở đây làm hai backend lệch shape ngay khi client xin nhiều
    // dòng — harness chỉ so được khi hai bên cùng dạng.
    Ok(Json(Value::Array(items)))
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
    ip: ClientIp,
    Json(body): Json<CreateZoneBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("wms")?;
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

    let row: (Value,) = sqlx::query_as(
        "INSERT INTO zones (warehouse_id, code, \"type\", id, updated_at) \
         VALUES ($1, $2, $3, gen_random_uuid(), now()) RETURNING to_jsonb(zones)",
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

    let value = zone_json(None, (row.0, None));
    audit::record(
        tx,
        Entry::new(&user, &ip, "ZONE_CREATED", "Zone")
            .with_resource(resource_id(&value))
            .with_new(value.clone()),
    )
    .await?;
    Ok(Json(value))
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
    DbTime,
    DbTime,
);

/// `(id, zone_id, code, aisle, rows, levels, created_at, updated_at)`.
/// `(rack_json, zone_json)` — Nest `rack.findMany({ include: { zone: true } })`.
///
/// `rows`/`levels` được giữ nguyên tên vì chúng là cột, không phải method.
fn rack_json(row: (Value,)) -> Value {
    camelize(row.0)
}

const RACK_RELATIONS: Relations = Relations {
    items: &[relation("zone", "zones", "zone_id")],
};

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

    // Nest `rack.findMany({ include: { zone: true } })` không phân trang: trả
    // đủ 100 rack, không phải 20 của trang đầu.
    let rows: Vec<(Value,)> = sqlx::query_as(
        "SELECT to_jsonb(r) FROM racks r \
         WHERE ($1 = '' OR r.zone_id = $1) ORDER BY r.code ASC LIMIT $2",
    )
    .bind(query.zone_id.trim())
    .bind(MAX_UNPAGED_ROWS)
    .fetch_all(&mut **tx)
    .await?;

    let mut items: Vec<Value> = rows.into_iter().map(rack_json).collect();
    enrich_relations(tx, &mut items, RACK_RELATIONS).await?;
    // Nest trả mảng trần (`rack.findMany`), không envelope.
    Ok(Json(Value::Array(items)))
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
    ip: ClientIp,
    Json(body): Json<CreateRackBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("wms")?;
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

    let row: (Value,) = sqlx::query_as(
        "INSERT INTO racks (zone_id, code, aisle, rows, levels, id, updated_at) \
         VALUES ($1, $2, $3, $4, $5, gen_random_uuid(), now()) RETURNING to_jsonb(racks)",
    )
    .bind(&zone_id)
    .bind(body.code.trim())
    .bind(body.aisle.trim())
    .bind(body.rows.unwrap_or(1).max(1))
    .bind(body.levels.unwrap_or(1).max(1))
    .fetch_one(&mut **tx)
    .await
    .map_err(map_fk_violation)?;

    let value = rack_json(row);
    audit::record(
        tx,
        Entry::new(&user, &ip, "RACK_CREATED", "Rack")
            .with_resource(resource_id(&value))
            .with_new(value.clone()),
    )
    .await?;
    Ok(Json(value))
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

    // Nest `locations.listBins` là `bin.findMany({ where, include })` — **không**
    // phân trang (trả hết 2000+ bin, `crud::list` clamp cứng 500 thì không đủ)
    // và trả **mảng trần**. Filter theo `warehouseId`/`rackId` như Nest; `q`/`search`
    // không phải filter của endpoint này nhưng giữ cho không hụt term.
    let rows: Vec<(Value,)> = sqlx::query_as(
        "SELECT to_jsonb(b) FROM bins b \
         WHERE ($1 = '' OR b.warehouse_id = $1) AND ($2 = '' OR b.rack_id = $2) \
         ORDER BY b.id",
    )
    .bind(query.warehouse_id.trim())
    .bind(query.rack_id.trim())
    .fetch_all(&mut **tx)
    .await?;

    let mut items: Vec<Value> = rows.into_iter().map(|(bin,)| camelize(bin)).collect();
    enrich_relations(tx, &mut items, LOCATION_BIN_RELATIONS).await?;
    Ok(Json(Value::Array(items)))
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
    ip: ClientIp,
    Json(body): Json<CreateLocationBinBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("wms")?;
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
        "INSERT INTO bins (barcode, rack_id, warehouse_id, row_index, level_index, id, updated_at) \
         VALUES ($1, $2, $3, $4, $5, gen_random_uuid(), now()) \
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

    let value = json!({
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
    });
    audit::record(
        tx,
        Entry::new(&user, &ip, "BIN_CREATED", "Bin")
            .with_resource(resource_id(&value))
            .with_new(value.clone()),
    )
    .await?;
    Ok(Json(value))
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

    let (mut items, total) = crud::list(
        tx,
        &INVENTORY,
        Some(query.term()),
        Some(query.status.as_str()),
        query.limit,
        query.offset(),
    )
    .await?;

    // Nest `include: { product, bin, warehouse }` — full row cả ba.
    enrich_relations(tx, &mut items, INVENTORY_RELATIONS).await?;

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

    let value = crud::find(tx, &INVENTORY, &id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let mut items = vec![value];
    enrich_relations(tx, &mut items, INVENTORY_RELATIONS).await?;
    Ok(Json(items.remove(0)))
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
