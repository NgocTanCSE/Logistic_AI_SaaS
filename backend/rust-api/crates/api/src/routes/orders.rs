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

//! Đơn hàng + trả hàng.
//!
//! Bám controller `orders` + `returns` của bản Nest cũ:
//! - chỉ cho chuyển trạng thái tiến, không lùi, dừng ở trạng thái kết thúc;
//! - mỗi lần đổi trạng thái ghi một `order_tracking_events` để timeline có dữ liệu thật;
//! - ghi outbox **trong cùng transaction** (bảng platform `public.outbox_events`)
//!   để không có event cho thay đổi đã rollback.
//!
//! `POST /orders/bulk/upload` (CSV/Excel multipart) được xử lý ở
//! `tenant_upload.rs` cùng luồng kiểm cột và ghi đơn.

use axum::{
    extract::{Path, Query, State},
    routing::{get, patch, post},
    Json, Router,
};
use chrono::Utc;
use domain::Permission;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{postgres::PgRow, Postgres, Row};

use crate::{
    auth::AuthUser,
    error::ApiError,
    routes::{
        audit::{self, Entry},
        net::ClientIp,
        support::cell,
    },
    state::AppState,
};

use infra::{DbTime, TenantTx};

pub const PUBLIC_PATHS: &[&str] = &[];

pub const PROTECTED_PATHS: &[&str] = &[
    "GET /api/v1/orders",
    "POST /api/v1/orders",
    "GET /api/v1/orders/{id}",
    "PATCH /api/v1/orders/{id}",
    "POST /api/v1/orders/{id}/cancel",
    "GET /api/v1/orders/{id}/tracking",
    "POST /api/v1/orders/{id}/status",
    "POST /api/v1/orders/{id}/partial",
    "PATCH /api/v1/orders/{id}/reschedule",
    "GET /api/v1/orders/{code}/live",
    "GET /api/v1/orders/{code}/sla",
    "GET /api/v1/orders/track/{code}",
    "POST /api/v1/orders/assign-trip",
    "GET /api/v1/orders/{orderId}/return-requests",
    "POST /api/v1/orders/{orderId}/return-requests",
    "GET /api/v1/return-requests/{id}",
    "PATCH /api/v1/return-requests/{id}/approve",
    "PATCH /api/v1/return-requests/{id}/reject",
    "POST /api/v1/return-requests/{id}/pickup",
    "POST /api/v1/return-requests/{id}/inspect",
    "POST /api/v1/return-requests/{id}/refund",
    "GET /api/v1/return-reasons",
];

pub fn public_router() -> Router<AppState> {
    Router::new()
}

pub fn protected_router() -> Router<AppState> {
    Router::new()
        .route("/orders", get(list_orders).post(create_order))
        .route("/orders/{id}", get(order_detail).patch(update_order))
        .route("/orders/{id}/cancel", post(cancel_order))
        .route("/orders/{id}/tracking", get(order_tracking))
        .route("/orders/{id}/status", post(advance_status))
        .route("/orders/{id}/partial", post(partial_shipment))
        .route("/orders/{id}/reschedule", patch(reschedule))
        .route("/orders/{code}/live", get(order_live))
        .route("/orders/{code}/sla", get(order_sla))
        .route("/orders/track/{code}", get(order_by_code))
        .route("/orders/assign-trip", post(assign_trip))
        .route(
            "/orders/{order_id}/return-requests",
            get(list_returns).post(create_return),
        )
        .route("/return-requests/{id}", get(return_detail))
        .route("/return-requests/{id}/approve", patch(approve_return))
        .route("/return-requests/{id}/reject", patch(reject_return))
        .route("/return-requests/{id}/pickup", post(schedule_pickup))
        .route("/return-requests/{id}/inspect", post(inspect_return))
        .route("/return-requests/{id}/refund", post(process_refund))
        .route("/return-reasons", get(list_return_reasons))
}

async fn guard(
    tx: &TenantTx,
) -> Result<tokio::sync::MutexGuard<'_, Option<sqlx::Transaction<'static, Postgres>>>, ApiError> {
    Ok(tx.0.lock().await)
}

fn tx_of<'a>(
    guard: &'a mut Option<sqlx::Transaction<'static, Postgres>>,
) -> Result<&'a mut sqlx::Transaction<'static, Postgres>, ApiError> {
    guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))
}

fn iso(value: Option<DbTime>) -> Value {
    value.map_or(Value::Null, |value| Value::String(value.to_rfc3339()))
}

fn iso_at(value: DbTime) -> Value {
    Value::String(value.to_rfc3339())
}

type ItemRow = (
    String,
    String,
    String,
    String,
    String,
    i32,
    i32,
    String,
    f64,
    f64,
    DbTime,
);

type EventRow = (String, String, Option<String>, String, DbTime);

type LiveOrderRow = (
    String,
    String,
    String,
    String,
    Option<f64>,
    Option<f64>,
    Option<DbTime>,
    Option<String>,
    Option<String>,
    Option<String>,
);

type SlaRow = (String, String, Option<DbTime>, Option<DbTime>);

type ReturnItemRow = (
    String,
    String,
    i32,
    Option<i32>,
    Option<String>,
    Option<f64>,
    Option<String>,
);

type InspectionRow = (
    String,
    String,
    Option<String>,
    Option<String>,
    Option<f64>,
    DbTime,
);

type RefundRow = (
    String,
    f64,
    String,
    String,
    Option<String>,
    Option<DbTime>,
    DbTime,
);

type ReasonRow = (
    String,
    String,
    String,
    Option<String>,
    bool,
    String,
    DbTime,
    DbTime,
    Option<DbTime>,
);

const ORDER_SELECT: &str = "o.id, o.tracking_code, o.client_id, o.client_order_ref, o.status, \
     o.recipient_name, o.recipient_phone, o.recipient_address, \
     o.lat::float8 AS lat, o.lng::float8 AS lng, \
     o.cod_amount::float8 AS cod_amount, o.shipping_fee::float8 AS shipping_fee, \
     o.notes, o.cancelled_reason, o.return_status, o.return_policy, \
     o.return_eligible_until, o.pod_image_url, o.driver_id, \
     o.estimated_delivery_date, o.actual_delivery_time, o.tenant_id, \
     o.created_at, o.updated_at, o.deleted_at";

fn order_json(row: &PgRow) -> Result<Value, ApiError> {
    let read = |column: &str| -> Result<Value, ApiError> { cell(row, column) };

    let value = json!({
        "id": read("id")?,
        "trackingCode": read("tracking_code")?,
        "clientId": read("client_id")?,
        "clientOrderRef": read("client_order_ref")?,
        "status": read("status")?,
        "recipientName": read("recipient_name")?,
        "recipientPhone": read("recipient_phone")?,
        "recipientAddress": read("recipient_address")?,
        "lat": read("lat")?,
        "lng": read("lng")?,
        "codAmount": read("cod_amount")?,
        "shippingFee": read("shipping_fee")?,
        "notes": read("notes")?,
        "cancelledReason": read("cancelled_reason")?,
        "returnStatus": read("return_status")?,
        "returnPolicy": read("return_policy")?,
        "returnEligibleUntil": read("return_eligible_until")?,
        "podImageUrl": read("pod_image_url")?,
        "driverId": read("driver_id")?,
        "estimatedDeliveryDate": read("estimated_delivery_date")?,
        "actualDeliveryTime": read("actual_delivery_time")?,
        "tenantId": read("tenant_id")?,
        "createdAt": read("created_at")?,
        "updatedAt": read("updated_at")?,
        "deletedAt": read("deleted_at")?,
    });

    Ok(value)
}

fn order_items_json(items: Vec<ItemRow>) -> Value {
    Value::Array(
        items
            .into_iter()
            .map(
                |(
                    id,
                    order_id,
                    product_id,
                    sku,
                    name,
                    quantity,
                    returned,
                    tenant_id,
                    weight,
                    volume,
                    created_at,
                )| {
                    json!({
                        "id": id,
                        "tenantId": tenant_id,
                        "orderId": order_id,
                        "productId": product_id,
                        "quantity": quantity,
                        "returnedQuantity": returned,
                        "createdAt": crate::routes::support::iso(created_at),
                        "product": {
                            "sku": sku,
                            "name": name,
                            "weightKg": weight,
                            "volumeCbm": volume,
                        },
                    })
                },
            )
            .collect(),
    )
}

async fn load_items(
    tx: &mut sqlx::Transaction<'static, Postgres>,
    order_id: &str,
) -> Result<Value, ApiError> {
    let rows: Vec<ItemRow> = sqlx::query_as(
        "SELECT oi.id, oi.order_id, oi.product_id, p.sku, p.name, oi.quantity, \
                oi.returned_quantity, oi.tenant_id, p.weight_kg::float8, \
                p.volume_cbm::float8, oi.created_at \
         FROM order_items oi JOIN products p ON p.id = oi.product_id \
         WHERE oi.order_id = $1 ORDER BY oi.created_at",
    )
    .bind(order_id)
    .fetch_all(&mut **tx)
    .await?;

    Ok(order_items_json(rows))
}

async fn load_client(
    tx: &mut sqlx::Transaction<'static, Postgres>,
    client_id: Option<String>,
) -> Result<Value, ApiError> {
    let Some(client_id) = client_id else {
        return Ok(Value::Null);
    };
    let row: Option<(String, String)> =
        sqlx::query_as("SELECT id, name FROM clients WHERE id = $1 LIMIT 1")
            .bind(client_id)
            .fetch_optional(&mut **tx)
            .await?;

    Ok(row.map_or(Value::Null, |(id, name)| json!({ "id": id, "name": name })))
}

async fn load_events(
    tx: &mut sqlx::Transaction<'static, Postgres>,
    order_id: &str,
) -> Result<Value, ApiError> {
    let rows: Vec<EventRow> = sqlx::query_as(
        "SELECT id, status, location, description, \"timestamp\" \
         FROM order_tracking_events WHERE order_id = $1 ORDER BY \"timestamp\" DESC",
    )
    .bind(order_id)
    .fetch_all(&mut **tx)
    .await?;

    Ok(Value::Array(
        rows.into_iter()
            .map(|(id, status, location, description, timestamp)| {
                json!({
                    "id": id,
                    "orderId": order_id,
                    "status": status,
                    "location": location,
                    "description": description,
                    "timestamp": iso_at(timestamp),
                })
            })
            .collect(),
    ))
}

pub(crate) async fn enqueue_outbox(
    tx: &mut sqlx::Transaction<'static, Postgres>,
    tenant_id: &str,
    topic: &str,
    payload: &Value,
) -> Result<(), ApiError> {
    let tenant = if tenant_id.trim().is_empty() {
        None
    } else {
        Some(tenant_id)
    };

    sqlx::query(
        r#"INSERT INTO public."outbox_events"
             ("id", "tenant_id", "channel", "topic", "payload", "status", "attempts", "created_at", "updated_at")
           VALUES ($1, $2, 'EVENT', $3, $4, 'PENDING', 0, now(), now())"#,
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(tenant)
    .bind(topic)
    .bind(payload)
    .execute(&mut **tx)
    .await?;

    Ok(())
}

async fn write_event(
    tx: &mut sqlx::Transaction<'static, Postgres>,
    order_id: &str,
    status: &str,
    description: &str,
) -> Result<(), ApiError> {
    sqlx::query(
        "INSERT INTO order_tracking_events (order_id, status, location, description, id) \
         VALUES ($1, $2, 'Tenant portal', $3, gen_random_uuid())",
    )
    .bind(order_id)
    .bind(status)
    .bind(description)
    .execute(&mut **tx)
    .await?;

    Ok(())
}

fn generate_tracking_code() -> String {
    const ALPHABET: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let bytes = uuid::Uuid::new_v4().into_bytes();
    let suffix: String = bytes
        .iter()
        .take(6)
        .map(|byte| ALPHABET[*byte as usize % ALPHABET.len()] as char)
        .collect();

    format!("SLG-{}-{suffix}", DbTime::now().format("%Y%m%d"))
}

fn generate_return_code() -> String {
    let hex = uuid::Uuid::new_v4().simple().to_string();
    format!("RET-{}", &hex[..8])
}

#[derive(Debug, Deserialize)]
struct ListQuery {
    #[serde(default)]
    status: String,
    #[serde(default)]
    search: String,
    #[serde(default)]
    q: String,
    #[serde(default = "default_page")]
    page: i64,
    #[serde(default = "default_limit")]
    limit: i64,
}

fn default_page() -> i64 {
    1
}

fn default_limit() -> i64 {
    20
}

impl ListQuery {
    fn term(&self) -> &str {
        if self.search.trim().is_empty() {
            self.q.trim()
        } else {
            self.search.trim()
        }
    }

    fn limit(&self) -> i64 {
        self.limit.clamp(1, 200)
    }

    fn offset(&self) -> i64 {
        (self.page.max(1) - 1) * self.limit()
    }
}

fn page_meta(query: &ListQuery, total: i64) -> Value {
    let limit = query.limit();
    json!({
        "total": total,
        "page": query.page.max(1),
        "limit": limit,
        "totalPages": if total == 0 { 0 } else { (total + limit - 1) / limit },
    })
}

async fn list_orders(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::OrdersRead)?;

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let term = query.term();
    let status = query.status.trim();
    let pattern = format!("%{term}%");

    let rows: Vec<PgRow> = sqlx::query(&format!(
        "SELECT {ORDER_SELECT}, \
                c.name AS client_name \
         FROM orders o LEFT JOIN clients c ON c.id = o.client_id \
         WHERE o.deleted_at IS NULL \
           AND ($1 = '' OR o.status = $1) \
           AND ($2 = '' OR o.tracking_code ILIKE $2 OR o.recipient_name ILIKE $2 \
                OR o.recipient_phone ILIKE $2) \
         ORDER BY o.created_at DESC LIMIT $3 OFFSET $4"
    ))
    .bind(status)
    .bind(&pattern)
    .bind(query.limit())
    .bind(query.offset())
    .fetch_all(&mut **tx)
    .await?;

    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM orders o WHERE o.deleted_at IS NULL \
           AND ($1 = '' OR o.status = $1) \
           AND ($2 = '' OR o.tracking_code ILIKE $2 OR o.recipient_name ILIKE $2 \
                OR o.recipient_phone ILIKE $2)",
    )
    .bind(status)
    .bind(&pattern)
    .fetch_one(&mut **tx)
    .await?;

    let mut items = Vec::with_capacity(rows.len());
    for row in &rows {
        let mut value = order_json(row)?;
        let order_id = value
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let client_id = value
            .get("clientId")
            .and_then(Value::as_str)
            .map(str::to_string);

        if let Some(object) = value.as_object_mut() {
            object.insert("items".to_string(), load_items(tx, &order_id).await?);
            object.insert("client".to_string(), load_client(tx, client_id).await?);
        }
        items.push(value);
    }

    Ok(Json(
        json!({ "data": items, "meta": page_meta(&query, total) }),
    ))
}

async fn order_detail(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::OrdersRead)?;

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: Option<PgRow> = sqlx::query(&format!(
        "SELECT {ORDER_SELECT} FROM orders o WHERE o.id = $1 AND o.deleted_at IS NULL LIMIT 1"
    ))
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    let row = row.ok_or(ApiError::NotFound)?;
    let mut value = order_json(&row)?;
    let client_id = value
        .get("clientId")
        .and_then(Value::as_str)
        .map(str::to_string);

    if let Some(object) = value.as_object_mut() {
        object.insert("items".to_string(), load_items(tx, &id).await?);
        object.insert("client".to_string(), load_client(tx, client_id).await?);
        object.insert("events".to_string(), load_events(tx, &id).await?);
    }

    Ok(Json(value))
}

#[derive(Debug, Deserialize)]
struct CreateOrderItem {
    #[serde(rename = "productId")]
    product_id: String,
    quantity: i32,
}

#[derive(Debug, Deserialize)]
struct CreateOrderBody {
    #[serde(rename = "clientId", default)]
    client_id: Option<String>,
    #[serde(rename = "clientOrderRef", default)]
    client_order_ref: Option<String>,
    #[serde(rename = "recipientName")]
    recipient_name: String,
    #[serde(rename = "recipientPhone")]
    recipient_phone: String,
    #[serde(rename = "recipientAddress")]
    recipient_address: String,
    #[serde(rename = "codAmount", default)]
    cod_amount: Option<f64>,
    #[serde(rename = "shippingFee", default)]
    shipping_fee: Option<f64>,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    items: Vec<CreateOrderItem>,
}

async fn create_order(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<CreateOrderBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("oms")?;
    user.require(Permission::OrdersCreate)?;
    if body.items.is_empty() {
        return Err(ApiError::BadRequest(
            "Đơn phải có ít nhất một sản phẩm.".to_string(),
        ));
    }
    if body.recipient_name.trim().is_empty()
        || body.recipient_phone.trim().is_empty()
        || body.recipient_address.trim().is_empty()
    {
        return Err(ApiError::BadRequest(
            "Người nhận, số điện thoại và địa chỉ là bắt buộc.".to_string(),
        ));
    }
    if body.items.iter().any(|item| item.quantity < 1) {
        return Err(ApiError::BadRequest(
            "Số lượng mỗi sản phẩm phải từ 1 trở lên.".to_string(),
        ));
    }

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    for item in &body.items {
        let exists: Option<String> =
            sqlx::query_scalar("SELECT id FROM products WHERE id = $1 AND deleted_at IS NULL")
                .bind(&item.product_id)
                .fetch_optional(&mut **tx)
                .await?;
        if exists.is_none() {
            return Err(ApiError::BadRequest(format!(
                "Sản phẩm {} không tồn tại trong tenant này.",
                item.product_id
            )));
        }
    }

    let tracking_code = generate_tracking_code();
    let row: Option<PgRow> = sqlx::query(&format!(
        "INSERT INTO orders AS o (tracking_code, client_id, client_order_ref, status, \
             recipient_name, recipient_phone, recipient_address, cod_amount, shipping_fee, notes, id, updated_at) \
         VALUES ($1, $2, $3, 'NEW', $4, $5, $6, $7, $8, $9, gen_random_uuid(), now()) RETURNING {ORDER_SELECT}, \
         (SELECT name FROM clients WHERE id = $2) AS client_name"
    ))
    .bind(&tracking_code)
    .bind(body.client_id.as_deref())
    .bind(body.client_order_ref.as_deref())
    .bind(body.recipient_name.trim())
    .bind(body.recipient_phone.trim())
    .bind(body.recipient_address.trim())
    .bind(body.cod_amount.unwrap_or(0.0).max(0.0))
    .bind(body.shipping_fee.unwrap_or(0.0).max(0.0))
    .bind(body.notes.as_deref())
    .fetch_optional(&mut **tx)
    .await?;

    let row = row.ok_or_else(|| ApiError::Internal("không tạo được đơn".to_string()))?;
    let order_id: String = row.try_get("id")?;

    for item in &body.items {
        sqlx::query("INSERT INTO order_items (order_id, product_id, quantity, id) VALUES ($1, $2, $3, gen_random_uuid())")
            .bind(&order_id)
            .bind(&item.product_id)
            .bind(item.quantity)
            .execute(&mut **tx)
            .await?;
    }

    write_event(tx, &order_id, "NEW", "Order created via API").await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "ORDER_CREATED", "Order")
            .with_resource(&order_id)
            .with_new(json!({
                "trackingCode": &tracking_code,
                "status": "NEW",
                "clientId": &body.client_id,
                "recipientName": body.recipient_name.trim(),
                "codAmount": body.cod_amount.unwrap_or(0.0).max(0.0),
            })),
    )
    .await?;

    let mut value = order_json(&row)?;
    enqueue_outbox(
        tx,
        &user.0.tenant_id,
        "order.created",
        &json!({
            "id": order_id,
            "trackingCode": tracking_code,
            "clientId": body.client_id,
            "status": "NEW",
            "recipientName": body.recipient_name,
            "shippingFee": body.shipping_fee.unwrap_or(0.0),
        }),
    )
    .await?;

    if let Some(object) = value.as_object_mut() {
        object.insert("items".to_string(), load_items(tx, &order_id).await?);
        object.insert(
            "client".to_string(),
            load_client(tx, body.client_id.clone()).await?,
        );
    }

    Ok(Json(value))
}

#[derive(Debug, Deserialize)]
struct UpdateOrderBody {
    #[serde(rename = "recipientName", default)]
    recipient_name: Option<String>,
    #[serde(rename = "recipientPhone", default)]
    recipient_phone: Option<String>,
    #[serde(rename = "recipientAddress", default)]
    recipient_address: Option<String>,
    #[serde(rename = "codAmount", default)]
    cod_amount: Option<f64>,
    #[serde(rename = "shippingFee", default)]
    shipping_fee: Option<f64>,
    #[serde(default)]
    notes: Option<String>,
}

async fn update_order(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<UpdateOrderBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("oms")?;
    user.require(Permission::OrdersCreate)?;

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: Option<PgRow> = sqlx::query(&format!(
        "UPDATE orders o SET \
           recipient_name = COALESCE($2, recipient_name), \
           recipient_phone = COALESCE($3, recipient_phone), \
           recipient_address = COALESCE($4, recipient_address), \
           cod_amount = COALESCE($5, cod_amount), \
           shipping_fee = COALESCE($6, shipping_fee), \
           notes = COALESCE($7, notes), updated_at = now() \
         WHERE o.id = $1 AND o.deleted_at IS NULL RETURNING {ORDER_SELECT}"
    ))
    .bind(&id)
    .bind(body.recipient_name.as_deref().map(str::trim))
    .bind(body.recipient_phone.as_deref().map(str::trim))
    .bind(body.recipient_address.as_deref().map(str::trim))
    .bind(body.cod_amount)
    .bind(body.shipping_fee)
    .bind(body.notes.as_deref())
    .fetch_optional(&mut **tx)
    .await?;

    let row = row.ok_or(ApiError::NotFound)?;
    let value = order_json(&row)?;
    audit::record(
        tx,
        Entry::new(&user, &ip, "ORDER_UPDATED", "Order")
            .with_resource(&id)
            .with_new(json!({
                "recipientName": value.get("recipientName"),
                "recipientPhone": value.get("recipientPhone"),
                "recipientAddress": value.get("recipientAddress"),
                "codAmount": value.get("codAmount"),
                "shippingFee": value.get("shippingFee"),
                "notes": value.get("notes"),
            })),
    )
    .await?;
    enqueue_outbox(tx, &user.0.tenant_id, "order.updated", &value).await?;
    Ok(Json(value))
}

async fn cancel_order(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("oms")?;
    user.require(Permission::OrdersCreate)?;

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let previous: Option<String> =
        sqlx::query_scalar("SELECT status FROM orders WHERE id = $1 AND deleted_at IS NULL")
            .bind(&id)
            .fetch_optional(&mut **tx)
            .await?;
    let previous = previous.ok_or(ApiError::NotFound)?;

    let row: Option<PgRow> = sqlx::query(&format!(
        "UPDATE orders o SET status = 'CANCELLED', updated_at = now() \
         WHERE o.id = $1 AND o.deleted_at IS NULL RETURNING {ORDER_SELECT}"
    ))
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    let row = row.ok_or(ApiError::NotFound)?;
    let value = order_json(&row)?;
    audit::record(
        tx,
        Entry::new(&user, &ip, "ORDER_CANCELLED", "Order")
            .with_resource(&id)
            .with_old(json!({ "status": previous }))
            .with_new(json!({ "status": "CANCELLED" })),
    )
    .await?;
    enqueue_outbox(tx, &user.0.tenant_id, "order.cancelled", &value).await?;
    Ok(Json(value))
}

async fn order_tracking(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::OrdersRead)?;

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let exists: Option<String> =
        sqlx::query_scalar("SELECT id FROM orders WHERE id = $1 AND deleted_at IS NULL")
            .bind(&id)
            .fetch_optional(&mut **tx)
            .await?;
    if exists.is_none() {
        return Err(ApiError::NotFound);
    }

    let events = load_events(tx, &id).await?;
    Ok(Json(events))
}

async fn order_by_code(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(code): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::OrdersRead)?;
    find_full_order(&tx, "o.tracking_code = $1", &code).await
}

async fn find_full_order(
    tx: &TenantTx,
    predicate: &str,
    value: &str,
) -> Result<Json<Value>, ApiError> {
    let mut guard = guard(tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: Option<PgRow> = sqlx::query(&format!(
        "SELECT {ORDER_SELECT} FROM orders o WHERE {predicate} AND o.deleted_at IS NULL LIMIT 1"
    ))
    .bind(value)
    .fetch_optional(&mut **tx)
    .await?;

    let row = row.ok_or(ApiError::NotFound)?;
    let mut value = order_json(&row)?;
    let order_id = row.try_get::<String, _>("id")?;
    let client_id = value
        .get("clientId")
        .and_then(Value::as_str)
        .map(str::to_string);

    if let Some(object) = value.as_object_mut() {
        object.insert("items".to_string(), load_items(tx, &order_id).await?);
        object.insert("client".to_string(), load_client(tx, client_id).await?);
        object.insert("events".to_string(), load_events(tx, &order_id).await?);
    }

    Ok(Json(value))
}

fn next_statuses(status: &str) -> &'static [&'static str] {
    match status {
        "NEW" => &["UNASSIGNED", "CANCELLED"],
        "UNASSIGNED" => &["PENDING_PICKUP", "CANCELLED"],
        "PENDING_PICKUP" => &["PICKING", "CANCELLED"],
        "PICKING" => &["PACKED"],
        "PACKED" => &["IN_TRANSIT"],
        "IN_TRANSIT" => &["OUT_FOR_DELIVERY", "FAILED"],
        "OUT_FOR_DELIVERY" => &["DELIVERED", "FAILED"],
        "FAILED" => &["RETURN_REQUESTED"],
        "RETURN_REQUESTED" => &["RETURNED"],
        _ => &[],
    }
}

fn is_terminal(status: &str) -> bool {
    matches!(status, "DELIVERED" | "RETURNED" | "CANCELLED")
}

#[derive(Debug, Deserialize)]
struct AdvanceStatusBody {
    status: String,
    #[serde(default)]
    label: Option<String>,
}

async fn advance_status(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<AdvanceStatusBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("oms")?;
    user.require(Permission::OrdersCreate)?;

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let current: Option<(String,)> =
        sqlx::query_as("SELECT status FROM orders WHERE id = $1 AND deleted_at IS NULL")
            .bind(&id)
            .fetch_optional(&mut **tx)
            .await?;
    let (current,) = current.ok_or(ApiError::NotFound)?;

    if is_terminal(&current) {
        return Err(ApiError::BadRequest(
            "Đơn đã ở trạng thái kết thúc.".to_string(),
        ));
    }
    if !next_statuses(&current).contains(&body.status.as_str()) {
        return Err(ApiError::BadRequest(format!(
            "Không chuyển được đơn từ {current} sang {}.",
            body.status
        )));
    }

    let row: Option<PgRow> = sqlx::query(&format!(
        "UPDATE orders o SET status = $2, \
           actual_delivery_time = CASE WHEN $2 = 'DELIVERED' THEN now() ELSE actual_delivery_time END, \
           updated_at = now() \
         WHERE o.id = $1 RETURNING {ORDER_SELECT}"
    ))
    .bind(&id)
    .bind(&body.status)
    .fetch_optional(&mut **tx)
    .await?;
    let row = row.ok_or(ApiError::NotFound)?;

    let description = body
        .label
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("Order moved to {}", body.status));
    write_event(tx, &id, &body.status, &description).await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "ORDER_STATUS_CHANGED", "Order")
            .with_resource(&id)
            .with_old(json!({ "status": current }))
            .with_new(json!({ "status": body.status, "description": description })),
    )
    .await?;

    let value = order_json(&row)?;
    enqueue_outbox(
        tx,
        &user.0.tenant_id,
        "order.status_changed",
        &json!({
            "id": id,
            "trackingCode": value.get("trackingCode"),
            "status": body.status,
        }),
    )
    .await?;

    Ok(Json(value))
}

#[derive(Debug, Deserialize)]
struct AssignTripBody {
    #[serde(rename = "tripId")]
    trip_id: String,
    #[serde(rename = "orderIds", default)]
    order_ids: Vec<String>,
}

async fn assign_trip(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<AssignTripBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["oms", "tms"])?;
    user.require(Permission::TripsDispatch)?;
    if body.order_ids.is_empty() {
        return Err(ApiError::BadRequest(
            "Danh sách đơn là bắt buộc.".to_string(),
        ));
    }

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let trip: Option<(String, Option<String>)> =
        sqlx::query_as("SELECT id, driver_id FROM trips WHERE id = $1")
            .bind(&body.trip_id)
            .fetch_optional(&mut **tx)
            .await?;
    let (_, driver_id) = trip.ok_or(ApiError::NotFound)?;

    let found: Vec<(String,)> =
        sqlx::query_as("SELECT id FROM orders WHERE id = ANY($1) AND deleted_at IS NULL")
            .bind(&body.order_ids)
            .fetch_all(&mut **tx)
            .await?;
    if found.len() != body.order_ids.len() {
        return Err(ApiError::BadRequest(
            "Một số đơn không tồn tại trong tenant này.".to_string(),
        ));
    }

    let updated = sqlx::query(
        "UPDATE orders o SET driver_id = $2, status = 'UNASSIGNED', updated_at = now() \
         WHERE id = ANY($1) AND status IN ('NEW','UNASSIGNED')",
    )
    .bind(&body.order_ids)
    .bind(driver_id.as_deref())
    .execute(&mut **tx)
    .await?;

    let stops = sqlx::query(
        "INSERT INTO trip_stops (trip_id, order_id, stop_type, sequence, address, id, updated_at) \
         SELECT $1, o.id, 'DELIVERY', \
                COALESCE((SELECT max(sequence) FROM trip_stops WHERE trip_id = $1), 0) \
                  + row_number() OVER (ORDER BY o.created_at, o.id), \
                COALESCE(o.recipient_address, ''), gen_random_uuid(), now() \
         FROM orders o \
         WHERE o.id = ANY($2) \
           AND o.status = 'UNASSIGNED' \
           AND NOT EXISTS ( \
             SELECT 1 FROM trip_stops s WHERE s.trip_id = $1 AND s.order_id = o.id \
           )",
    )
    .bind(&body.trip_id)
    .bind(&body.order_ids)
    .execute(&mut **tx)
    .await?;

    let assigned = updated.rows_affected();
    let stops = stops.rows_affected();
    audit::record(
        tx,
        Entry::new(&user, &ip, "ORDERS_ASSIGNED_TO_TRIP", "Trip")
            .with_resource(&body.trip_id)
            .with_new(json!({
                "orderIds": &body.order_ids,
                "assigned": assigned,
                "stops": stops,
                "skipped": body.order_ids.len() as u64 - assigned,
            })),
    )
    .await?;

    Ok(Json(json!({
        "ok": true,
        "assigned": assigned,
        "stops": stops,
        "skipped": body.order_ids.len() as u64 - assigned,
    })))
}

#[derive(Debug, Deserialize)]
struct PartialBody {
    #[serde(default)]
    note: Option<String>,
}

async fn partial_shipment(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<PartialBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("oms")?;
    user.require(Permission::OrdersCreate)?;

    let note = body
        .note
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ApiError::BadRequest("Ghi chú giao một phần là bắt buộc.".to_string()))?
        .to_string();

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let current: Option<(String,)> =
        sqlx::query_as("SELECT status FROM orders WHERE id = $1 AND deleted_at IS NULL")
            .bind(&id)
            .fetch_optional(&mut **tx)
            .await?;
    let (status,) = current.ok_or(ApiError::NotFound)?;

    write_event(tx, &id, &status, &format!("Giao một phần: {note}")).await?;

    let event_id: String = sqlx::query_scalar(
        "SELECT id FROM order_tracking_events WHERE order_id = $1 ORDER BY \"timestamp\" DESC LIMIT 1",
    )
    .bind(&id)
    .fetch_one(&mut **tx)
    .await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "ORDER_PARTIAL_SHIPMENT", "Order")
            .with_resource(&id)
            .with_new(json!({ "status": &status, "note": &note, "eventId": &event_id })),
    )
    .await?;

    Ok(Json(
        json!({ "ok": true, "orderId": id, "note": note, "eventId": event_id }),
    ))
}

#[derive(Debug, Deserialize)]
struct RescheduleBody {
    #[serde(rename = "promisedAt")]
    promised_at: String,
    #[serde(default)]
    reason: Option<String>,
}

async fn reschedule(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<RescheduleBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("oms")?;
    user.require(Permission::OrdersCreate)?;

    let promised_at = chrono::DateTime::parse_from_rfc3339(body.promised_at.trim())
        .map_err(|_| ApiError::BadRequest("promisedAt không phải ngày hợp lệ.".to_string()))?
        .with_timezone(&Utc);

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let current: Option<(String,)> =
        sqlx::query_as("SELECT status FROM orders WHERE id = $1 AND deleted_at IS NULL")
            .bind(&id)
            .fetch_optional(&mut **tx)
            .await?;
    let (status,) = current.ok_or(ApiError::NotFound)?;

    let row: Option<PgRow> = sqlx::query(&format!(
        "UPDATE orders o SET estimated_delivery_date = $2, updated_at = now() \
         WHERE o.id = $1 RETURNING {ORDER_SELECT}"
    ))
    .bind(&id)
    .bind(promised_at)
    .fetch_optional(&mut **tx)
    .await?;
    let row = row.ok_or(ApiError::NotFound)?;

    let description = match body
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        Some(reason) => format!("Đổi hẹn giao sang {promised_at} — {reason}"),
        None => format!("Đổi hẹn giao sang {promised_at}"),
    };
    write_event(tx, &id, &status, &description).await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "ORDER_RESCHEDULED", "Order")
            .with_resource(&id)
            .with_new(json!({
                "promisedAt": promised_at,
                "reason": body.reason,
                "description": description,
            })),
    )
    .await?;

    Ok(Json(order_json(&row)?))
}

async fn order_live(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(code): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::OrdersRead)?;

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let order: Option<LiveOrderRow> = sqlx::query_as(
        "SELECT o.tracking_code, o.status, o.recipient_name, o.recipient_address, \
                o.lat::float8, o.lng::float8, o.estimated_delivery_date, \
                o.driver_id, u.full_name, u.phone \
         FROM orders o \
         LEFT JOIN drivers d ON d.id = o.driver_id \
         LEFT JOIN tenant_users u ON u.id = d.user_id \
         WHERE o.tracking_code = $1 AND o.deleted_at IS NULL LIMIT 1",
    )
    .bind(&code)
    .fetch_optional(&mut **tx)
    .await?;

    let (
        tracking_code,
        status,
        recipient_name,
        recipient_address,
        lat,
        lng,
        eta,
        driver_id,
        driver_name,
        driver_phone,
    ) = order.ok_or(ApiError::NotFound)?;

    let last_point: Option<(f64, f64, DbTime)> = sqlx::query_as(
        "SELECT g.lat::float8, g.lng::float8, g.\"timestamp\" \
         FROM gps_tracking_logs g \
         JOIN deliveries dl ON dl.trip_id = g.trip_id \
         WHERE dl.order_id = (SELECT id FROM orders WHERE tracking_code = $1 LIMIT 1) \
         ORDER BY g.\"timestamp\" DESC LIMIT 1",
    )
    .bind(&code)
    .fetch_optional(&mut **tx)
    .await?;

    let plate: Option<String> = sqlx::query_scalar(
        "SELECT v.plate_number FROM deliveries dl \
         JOIN trips t ON t.id = dl.trip_id JOIN vehicles v ON v.id = t.vehicle_id \
         WHERE dl.order_id = (SELECT id FROM orders WHERE tracking_code = $1 LIMIT 1) \
           AND v.deleted_at IS NULL LIMIT 1",
    )
    .bind(&code)
    .fetch_optional(&mut **tx)
    .await?;

    let from_lat = last_point.map(|point| point.0).or(lat).unwrap_or(0.0);
    let from_lng = last_point.map(|point| point.1).or(lng).unwrap_or(0.0);

    Ok(Json(json!({
        "trackingCode": tracking_code,
        "status": status,
        "from": { "name": "Kho", "address": "", "lat": from_lat, "lng": from_lng },
        "to": {
            "name": recipient_name,
            "address": recipient_address,
            "lat": lat.unwrap_or(0.0),
            "lng": lng.unwrap_or(0.0),
        },
        "current": {
            "name": driver_name.clone().unwrap_or_default(),
            "address": recipient_address,
            "lat": from_lat,
            "lng": from_lng,
        },
        "eta": iso(eta),
        "driver": {
            "id": driver_id.unwrap_or_default(),
            "name": driver_name.unwrap_or_default(),
            "phone": driver_phone.unwrap_or_default(),
            "plate": plate.unwrap_or_default(),
        },
        "service": "STANDARD",
        "promotionalAt": iso(eta),
    })))
}

async fn order_sla(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(code): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::OrdersRead)?;

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: Option<SlaRow> = sqlx::query_as(
        "SELECT tracking_code, status, estimated_delivery_date, actual_delivery_time \
         FROM orders WHERE tracking_code = $1 AND deleted_at IS NULL LIMIT 1",
    )
    .bind(&code)
    .fetch_optional(&mut **tx)
    .await?;

    let (tracking_code, status, promised, actual) = row.ok_or(ApiError::NotFound)?;
    let delivered = status == "DELIVERED" && actual.is_some();

    let satisfied = match (promised, actual) {
        (Some(promised), Some(actual)) => Some(actual <= promised),
        _ => None,
    };

    Ok(Json(json!({
        "trackingCode": tracking_code,
        "status": status,
        "sla": "STANDARD",
        "promisedAt": iso(promised),
        "actualAt": iso(actual),
        "satisfied": satisfied,
        "reason": match satisfied {
            None => "Chưa đủ dữ liệu hẹn giao/thực tế để kết luận SLA",
            Some(true) => "Giao trong hạn",
            Some(false) => "Giao trễ hạn",
        },
        "delivered": delivered,
    })))
}

const RETURN_SELECT: &str = "r.id, r.return_code, r.order_id, r.client_id, r.status, \
     r.reason_id, r.reason_note, r.pickup_address, r.pickup_lat::float8 AS pickup_lat, \
     r.pickup_lng::float8 AS pickup_lng, r.pickup_driver_id, r.pickup_scheduled_at, \
     r.picked_up_at, r.\"returnType\", r.notes, r.approved_at, r.rejection_reason, \
     r.created_at, r.updated_at";

fn return_json(row: &PgRow) -> Result<Value, ApiError> {
    let read = |column: &str| -> Result<Value, ApiError> { cell(row, column) };

    Ok(json!({
        "id": read("id")?,
        "returnCode": read("return_code")?,
        "orderId": read("order_id")?,
        "clientId": read("client_id")?,
        "status": read("status")?,
        "reasonId": read("reason_id")?,
        "reasonNote": read("reason_note")?,
        "pickupAddress": read("pickup_address")?,
        "pickupLat": read("pickup_lat")?,
        "pickupLng": read("pickup_lng")?,
        "pickupDriverId": read("pickup_driver_id")?,
        "pickupScheduledAt": read("pickup_scheduled_at")?,
        "pickedUpAt": read("picked_up_at")?,
        "returnType": read("returnType")?,
        "notes": read("notes")?,
        "approvedAt": read("approved_at")?,
        "rejectionReason": read("rejection_reason")?,
        "createdAt": read("created_at")?,
        "updatedAt": read("updated_at")?,
    }))
}

async fn load_return_items(
    tx: &mut sqlx::Transaction<'static, Postgres>,
    return_id: &str,
) -> Result<Value, ApiError> {
    let rows: Vec<ReturnItemRow> = sqlx::query_as(
        "SELECT id, product_id, quantity_requested, quantity_approved, condition, \
                unit_refund_amount::float8, notes \
         FROM return_items WHERE return_request_id = $1 ORDER BY created_at",
    )
    .bind(return_id)
    .fetch_all(&mut **tx)
    .await?;

    Ok(Value::Array(
        rows.into_iter()
            .map(
                |(id, product_id, requested, approved, condition, unit_refund, notes)| {
                    json!({
                        "id": id,
                        "productId": product_id,
                        "quantityRequested": requested,
                        "quantityApproved": approved,
                        "condition": condition,
                        "unitRefundAmount": unit_refund,
                        "notes": notes,
                    })
                },
            )
            .collect(),
    ))
}

async fn load_inspections(
    tx: &mut sqlx::Transaction<'static, Postgres>,
    return_id: &str,
) -> Result<Value, ApiError> {
    let rows: Vec<InspectionRow> = sqlx::query_as(
        "SELECT id, condition, damage_notes, images_json, \
                    approved_refund::float8, created_at \
             FROM return_inspections WHERE return_request_id = $1 ORDER BY created_at",
    )
    .bind(return_id)
    .fetch_all(&mut **tx)
    .await?;

    Ok(Value::Array(
        rows.into_iter()
            .map(
                |(id, condition, damage_notes, images, approved_refund, created_at)| {
                    json!({
                        "id": id,
                        "condition": condition,
                        "damageNotes": damage_notes,
                        "imagesJson": images,
                        "approvedRefund": approved_refund,
                        "createdAt": iso_at(created_at),
                    })
                },
            )
            .collect(),
    ))
}

async fn load_refunds(
    tx: &mut sqlx::Transaction<'static, Postgres>,
    return_id: &str,
) -> Result<Value, ApiError> {
    let rows: Vec<RefundRow> = sqlx::query_as(
        "SELECT id, amount::float8, method, status, transaction_id, processed_at, created_at \
         FROM refunds WHERE return_request_id = $1 ORDER BY created_at",
    )
    .bind(return_id)
    .fetch_all(&mut **tx)
    .await?;

    Ok(Value::Array(
        rows.into_iter()
            .map(
                |(id, amount, method, status, transaction_id, processed_at, created_at)| {
                    json!({
                        "id": id,
                        "amount": amount,
                        "method": method,
                        "status": status,
                        "transactionId": transaction_id,
                        "processedAt": iso(processed_at),
                        "createdAt": iso_at(created_at),
                    })
                },
            )
            .collect(),
    ))
}

async fn full_return(
    tx: &mut sqlx::Transaction<'static, Postgres>,
    row: &PgRow,
    with_reason: bool,
) -> Result<Value, ApiError> {
    let mut value = return_json(row)?;
    let id: String = row.try_get("id")?;

    let items = load_return_items(tx, &id).await?;
    let inspections = load_inspections(tx, &id).await?;
    let refunds = load_refunds(tx, &id).await?;

    let reason = if with_reason {
        let reason_id: Option<String> = row.try_get("reason_id")?;
        match reason_id {
            Some(reason_id) => {
                let row: Option<(String, String, String)> = sqlx::query_as(
                    "SELECT id, code, name FROM return_reasons WHERE id = $1 LIMIT 1",
                )
                .bind(reason_id)
                .fetch_optional(&mut **tx)
                .await?;
                row.map_or(
                    Value::Null,
                    |(id, code, name)| json!({ "id": id, "code": code, "name": name }),
                )
            }
            None => Value::Null,
        }
    } else {
        Value::Null
    };

    if let Some(object) = value.as_object_mut() {
        object.insert("items".to_string(), items);
        object.insert("inspections".to_string(), inspections);
        object.insert("refunds".to_string(), refunds);
        if with_reason {
            object.insert("reason".to_string(), reason);
        }
    }

    Ok(value)
}

async fn list_returns(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(order_id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::ReturnsRead)?;

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let exists: Option<String> =
        sqlx::query_scalar("SELECT id FROM orders WHERE id = $1 AND deleted_at IS NULL")
            .bind(&order_id)
            .fetch_optional(&mut **tx)
            .await?;
    if exists.is_none() {
        return Err(ApiError::NotFound);
    }

    let rows: Vec<PgRow> = sqlx::query(&format!(
        "SELECT {RETURN_SELECT} FROM return_requests r \
         WHERE r.order_id = $1 ORDER BY r.created_at DESC"
    ))
    .bind(&order_id)
    .fetch_all(&mut **tx)
    .await?;

    let mut items = Vec::with_capacity(rows.len());
    for row in &rows {
        items.push(full_return(tx, row, false).await?);
    }

    Ok(Json(Value::Array(items)))
}

async fn return_detail(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::ReturnsRead)?;

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let row: Option<PgRow> = sqlx::query(&format!(
        "SELECT {RETURN_SELECT} FROM return_requests r WHERE r.id = $1 LIMIT 1"
    ))
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;

    let row = row.ok_or(ApiError::NotFound)?;
    Ok(Json(full_return(tx, &row, true).await?))
}

#[derive(Debug, Deserialize)]
struct ReturnItemBody {
    #[serde(rename = "productId")]
    product_id: String,
    quantity: i32,
}

#[derive(Debug, Deserialize)]
struct CreateReturnBody {
    #[serde(rename = "reasonId", default)]
    reason_id: Option<String>,
    #[serde(rename = "reasonNote", default)]
    reason_note: Option<String>,
    #[serde(rename = "returnType", default)]
    return_type: Option<String>,
    #[serde(default)]
    items: Vec<ReturnItemBody>,
}

async fn create_return(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(order_id): Path<String>,
    Json(body): Json<CreateReturnBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["oms", "tms"])?;
    user.require(Permission::ReturnsCreate)?;
    if body.items.is_empty() {
        return Err(ApiError::BadRequest(
            "Yêu cầu trả hàng phải có ít nhất một sản phẩm.".to_string(),
        ));
    }
    if body.items.iter().any(|item| item.quantity < 1) {
        return Err(ApiError::BadRequest(
            "Số lượng trả phải từ 1 trở lên.".to_string(),
        ));
    }

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let order: Option<(String, Option<String>)> =
        sqlx::query_as("SELECT status, client_id FROM orders WHERE id = $1 AND deleted_at IS NULL")
            .bind(&order_id)
            .fetch_optional(&mut **tx)
            .await?;
    let (status, client_id) = order.ok_or(ApiError::NotFound)?;
    if matches!(status.as_str(), "CANCELLED" | "RETURNED") {
        return Err(ApiError::BadRequest(format!(
            "Đơn ở trạng thái {status} không tạo được yêu cầu trả hàng."
        )));
    }

    for item in &body.items {
        let found: Option<String> = sqlx::query_scalar(
            "SELECT id FROM order_items WHERE order_id = $1 AND product_id = $2 LIMIT 1",
        )
        .bind(&order_id)
        .bind(&item.product_id)
        .fetch_optional(&mut **tx)
        .await?;
        if found.is_none() {
            return Err(ApiError::BadRequest(format!(
                "Sản phẩm {} không có trong đơn {order_id}.",
                item.product_id
            )));
        }
    }

    let code = generate_return_code();
    let row: Option<PgRow> = sqlx::query(&format!(
        // Khai `AS r` để `RETURN_SELECT` (đầy alias `r.`) dùng được trong
        // RETURNING; thiếu alias thì Postgres báo `undefined_table`.
        "INSERT INTO return_requests AS r (return_code, order_id, client_id, reason_id, reason_note, \
             \"returnType\", status, id, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, 'PENDING', gen_random_uuid(), now()) RETURNING {RETURN_SELECT}"
    ))
    .bind(&code)
    .bind(&order_id)
    .bind(client_id)
    .bind(body.reason_id.as_deref())
    .bind(body.reason_note.as_deref())
    .bind(
        body.return_type
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("REFUND"),
    )
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| match &error {
        sqlx::Error::Database(database) if database.code().as_deref() == Some("23505") => {
            ApiError::Conflict("Không cấp được mã trả hàng duy nhất, thử lại.".to_string())
        }
        _ => map_db(error),
    })?;

    let row =
        row.ok_or_else(|| ApiError::Internal("không tạo được yêu cầu trả hàng".to_string()))?;
    let return_id: String = row.try_get("id")?;

    for item in &body.items {
        sqlx::query(
            "INSERT INTO return_items (return_request_id, product_id, quantity_requested, id, updated_at) \
             VALUES ($1, $2, $3, gen_random_uuid(), now())",
        )
        .bind(&return_id)
        .bind(&item.product_id)
        .bind(item.quantity)
        .execute(&mut **tx)
        .await?;
    }

    write_event(
        tx,
        &order_id,
        "RETURN_REQUESTED",
        &format!("Return request {code} created"),
    )
    .await?;

    let value = full_return(tx, &row, true).await?;
    audit::record(
        tx,
        Entry::new(&user, &ip, "RETURN_REQUESTED", "ReturnRequest")
            .with_resource(&return_id)
            .with_new(json!({
                "returnCode": code,
                "orderId": order_id,
                "status": "PENDING",
                "reasonNote": body.reason_note,
                "items": body.items.len(),
            })),
    )
    .await?;
    enqueue_outbox(tx, &user.0.tenant_id, "return.requested", &value).await?;
    Ok(Json(value))
}

fn map_db(error: sqlx::Error) -> ApiError {
    ApiError::Database(error)
}

async fn approve_return(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["oms", "tms"])?;
    user.require(Permission::ReturnsApprove)?;

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let current: Option<(String, String, String)> =
        sqlx::query_as("SELECT status, order_id, return_code FROM return_requests WHERE id = $1")
            .bind(&id)
            .fetch_optional(&mut **tx)
            .await?;
    let (status, order_id, return_code) = current.ok_or(ApiError::NotFound)?;
    if status != "PENDING" {
        return Err(ApiError::BadRequest(format!(
            "Không duyệt được yêu cầu ở trạng thái {status}."
        )));
    }

    let approved = body
        .get("approvedItems")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    for item in &approved {
        let item_id = item
            .get("itemId")
            .and_then(Value::as_str)
            .ok_or_else(|| ApiError::BadRequest("approvedItems thiếu itemId.".to_string()))?;
        let quantity = item
            .get("quantityApproved")
            .and_then(Value::as_i64)
            .ok_or_else(|| {
                ApiError::BadRequest("approvedItems thiếu quantityApproved.".to_string())
            })?;
        let unit = item
            .get("unitRefundAmount")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);

        if quantity < 0 || !unit.is_finite() || unit < 0.0 {
            return Err(ApiError::BadRequest(
                "Số lượng/giá hoàn không hợp lệ.".to_string(),
            ));
        }

        let requested: Option<i32> = sqlx::query_scalar(
            "SELECT quantity_requested FROM return_items \
             WHERE id = $1 AND return_request_id = $2",
        )
        .bind(item_id)
        .bind(&id)
        .fetch_optional(&mut **tx)
        .await?;
        let requested = requested.ok_or_else(|| {
            ApiError::BadRequest(format!("Dòng trả hàng {item_id} không thuộc yêu cầu này."))
        })?;
        if quantity > i64::from(requested) {
            return Err(ApiError::BadRequest(format!(
                "Duyệt {quantity} vượt quá số lượng yêu cầu {requested}."
            )));
        }

        sqlx::query(
            "UPDATE return_items SET quantity_approved = $2, unit_refund_amount = $3, \
             updated_at = now() WHERE id = $1",
        )
        .bind(item_id)
        .bind(quantity as i32)
        .bind(unit)
        .execute(&mut **tx)
        .await?;
    }

    let row: Option<PgRow> = sqlx::query(&format!(
        "UPDATE return_requests r SET status = 'APPROVED', approved_at = now(), updated_at = now() \
         WHERE r.id = $1 RETURNING {RETURN_SELECT}"
    ))
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;
    let row = row.ok_or(ApiError::NotFound)?;

    write_event(
        tx,
        &order_id,
        "RETURN_APPROVED",
        &format!("Return request {return_code} approved"),
    )
    .await?;

    let value = full_return(tx, &row, true).await?;
    audit::record(
        tx,
        Entry::new(&user, &ip, "RETURN_APPROVED", "ReturnRequest")
            .with_resource(&id)
            .with_old(json!({ "status": status }))
            .with_new(json!({
                "returnCode": return_code,
                "orderId": order_id,
                "status": "APPROVED",
            })),
    )
    .await?;
    enqueue_outbox(tx, &user.0.tenant_id, "return.approved", &value).await?;
    Ok(Json(value))
}

#[derive(Debug, Deserialize)]
struct RejectBody {
    #[serde(rename = "rejectionReason", default)]
    rejection_reason: String,
}

async fn reject_return(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<RejectBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["oms", "tms"])?;
    user.require(Permission::ReturnsApprove)?;
    let reason = body.rejection_reason.trim();
    if reason.is_empty() {
        return Err(ApiError::BadRequest(
            "Lý do từ chối là bắt buộc.".to_string(),
        ));
    }

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let current: Option<(String, String, String)> =
        sqlx::query_as("SELECT status, order_id, return_code FROM return_requests WHERE id = $1")
            .bind(&id)
            .fetch_optional(&mut **tx)
            .await?;
    let (status, order_id, return_code) = current.ok_or(ApiError::NotFound)?;
    if status != "PENDING" {
        return Err(ApiError::BadRequest(format!(
            "Không từ chối được yêu cầu ở trạng thái {status}."
        )));
    }

    let row: Option<PgRow> = sqlx::query(&format!(
        "UPDATE return_requests r SET status = 'REJECTED', rejection_reason = $2, updated_at = now() \
         WHERE r.id = $1 RETURNING {RETURN_SELECT}"
    ))
    .bind(&id)
    .bind(reason)
    .fetch_optional(&mut **tx)
    .await?;
    let row = row.ok_or(ApiError::NotFound)?;

    write_event(
        tx,
        &order_id,
        "RETURN_REJECTED",
        &format!("Return request {return_code} rejected: {reason}"),
    )
    .await?;

    let value = full_return(tx, &row, true).await?;
    audit::record(
        tx,
        Entry::new(&user, &ip, "RETURN_REJECTED", "ReturnRequest")
            .with_resource(&id)
            .with_old(json!({ "status": status }))
            .with_new(json!({
                "returnCode": return_code,
                "orderId": order_id,
                "status": "REJECTED",
                "rejectionReason": reason,
            })),
    )
    .await?;
    enqueue_outbox(tx, &user.0.tenant_id, "return.rejected", &value).await?;
    Ok(Json(value))
}

#[derive(Debug, Deserialize)]
struct PickupBody {
    #[serde(rename = "pickupAddress", default)]
    pickup_address: String,
    #[serde(rename = "pickupLat", default)]
    pickup_lat: Option<f64>,
    #[serde(rename = "pickupLng", default)]
    pickup_lng: Option<f64>,
    #[serde(rename = "pickupDriverId", default)]
    pickup_driver_id: String,
    #[serde(rename = "pickupScheduledAt", default)]
    pickup_scheduled_at: String,
}

async fn schedule_pickup(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<PickupBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["oms", "tms"])?;
    user.require(Permission::ReturnsApprove)?;
    if body.pickup_address.trim().is_empty() || body.pickup_driver_id.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "Địa chỉ và tài xế lấy hàng là bắt buộc.".to_string(),
        ));
    }
    let scheduled = chrono::DateTime::parse_from_rfc3339(body.pickup_scheduled_at.trim())
        .map_err(|_| ApiError::BadRequest("pickupScheduledAt không phải ngày hợp lệ.".to_string()))?
        .with_timezone(&Utc);

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let current: Option<(String,)> =
        sqlx::query_as("SELECT status FROM return_requests WHERE id = $1")
            .bind(&id)
            .fetch_optional(&mut **tx)
            .await?;
    let (status,) = current.ok_or(ApiError::NotFound)?;
    if status != "APPROVED" {
        return Err(ApiError::BadRequest(format!(
            "Chỉ hẹn lấy hàng cho yêu cầu đã duyệt, hiện là {status}."
        )));
    }

    let driver: Option<String> = sqlx::query_scalar("SELECT id FROM drivers WHERE id = $1")
        .bind(&body.pickup_driver_id)
        .fetch_optional(&mut **tx)
        .await?;
    if driver.is_none() {
        return Err(ApiError::BadRequest(
            "Tài xế không tồn tại trong tenant này.".to_string(),
        ));
    }

    let row: Option<PgRow> = sqlx::query(&format!(
        "UPDATE return_requests r SET status = 'PICKUP_SCHEDULED', pickup_address = $2, \
           pickup_lat = $3, pickup_lng = $4, pickup_driver_id = $5, pickup_scheduled_at = $6, \
           updated_at = now() \
         WHERE r.id = $1 RETURNING {RETURN_SELECT}"
    ))
    .bind(&id)
    .bind(body.pickup_address.trim())
    .bind(body.pickup_lat)
    .bind(body.pickup_lng)
    .bind(body.pickup_driver_id.trim())
    .bind(scheduled)
    .fetch_optional(&mut **tx)
    .await?;
    let row = row.ok_or(ApiError::NotFound)?;

    let value = full_return(tx, &row, true).await?;
    audit::record(
        tx,
        Entry::new(&user, &ip, "RETURN_PICKUP_SCHEDULED", "ReturnRequest")
            .with_resource(&id)
            .with_old(json!({ "status": status }))
            .with_new(json!({
                "status": "PICKUP_SCHEDULED",
                "pickupAddress": body.pickup_address.trim(),
                "pickupDriverId": body.pickup_driver_id.trim(),
                "pickupScheduledAt": scheduled,
            })),
    )
    .await?;
    enqueue_outbox(tx, &user.0.tenant_id, "return.pickup_scheduled", &value).await?;
    Ok(Json(value))
}

#[derive(Debug, Deserialize)]
struct InspectBody {
    #[serde(default)]
    condition: String,
    #[serde(rename = "damageNotes", default)]
    damage_notes: Option<String>,
    #[serde(rename = "imagesJson", default)]
    images_json: Option<String>,
    #[serde(rename = "approvedRefund", default)]
    approved_refund: Option<f64>,
    #[serde(rename = "warehouseId", default)]
    warehouse_id: Option<String>,
    #[serde(rename = "binId", default)]
    bin_id: Option<String>,
}

async fn inspect_return(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<InspectBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["oms", "tms"])?;
    user.require(Permission::ReturnsInspect)?;
    if body.condition.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "Tình trạng hàng là bắt buộc.".to_string(),
        ));
    }

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let current: Option<(String, String, String)> =
        sqlx::query_as("SELECT status, order_id, return_code FROM return_requests WHERE id = $1")
            .bind(&id)
            .fetch_optional(&mut **tx)
            .await?;
    let (status, order_id, return_code) = current.ok_or(ApiError::NotFound)?;

    if !matches!(
        status.as_str(),
        "PICKED_UP" | "RECEIVED" | "IN_TRANSIT" | "PICKUP_SCHEDULED"
    ) {
        return Err(ApiError::BadRequest(format!(
            "Không kiểm hàng được ở trạng thái {status}."
        )));
    }

    sqlx::query(
        "INSERT INTO return_inspections (return_request_id, condition, damage_notes, images_json, \
             approved_refund, warehouse_id, bin_id, id) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, gen_random_uuid())",
    )
    .bind(&id)
    .bind(body.condition.trim())
    .bind(body.damage_notes.as_deref())
    .bind(body.images_json.as_deref())
    .bind(body.approved_refund)
    .bind(body.warehouse_id.as_deref())
    .bind(body.bin_id.as_deref())
    .execute(&mut **tx)
    .await?;

    let row: Option<PgRow> = sqlx::query(&format!(
        "UPDATE return_requests r SET status = 'INSPECTED', updated_at = now() \
         WHERE r.id = $1 RETURNING {RETURN_SELECT}"
    ))
    .bind(&id)
    .fetch_optional(&mut **tx)
    .await?;
    let row = row.ok_or(ApiError::NotFound)?;

    write_event(
        tx,
        &order_id,
        "RETURN_INSPECTED",
        &format!("Return {return_code} inspected: {}", body.condition.trim()),
    )
    .await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "RETURN_INSPECTED", "ReturnRequest")
            .with_resource(&id)
            .with_old(json!({ "status": status }))
            .with_new(json!({
                "returnCode": return_code,
                "status": "INSPECTED",
                "condition": body.condition.trim(),
                "approvedRefund": body.approved_refund,
            })),
    )
    .await?;

    Ok(Json(full_return(tx, &row, true).await?))
}

#[derive(Debug, Deserialize)]
struct RefundBody {
    amount: f64,
    #[serde(default)]
    method: Option<String>,
    #[serde(rename = "invoiceId", default)]
    invoice_id: Option<String>,
    #[serde(rename = "transactionId", default)]
    transaction_id: Option<String>,
}

async fn process_refund(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<RefundBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["oms", "tms"])?;
    user.require(Permission::ReturnsRefund)?;
    if !body.amount.is_finite() || body.amount <= 0.0 {
        return Err(ApiError::BadRequest(
            "Số tiền hoàn phải lớn hơn 0.".to_string(),
        ));
    }

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let current: Option<(String, String, String)> =
        sqlx::query_as("SELECT status, order_id, return_code FROM return_requests WHERE id = $1")
            .bind(&id)
            .fetch_optional(&mut **tx)
            .await?;
    let (status, order_id, return_code) = current.ok_or(ApiError::NotFound)?;
    if !matches!(status.as_str(), "INSPECTED" | "APPROVED") {
        return Err(ApiError::BadRequest(format!(
            "Không hoàn tiền được ở trạng thái {status}."
        )));
    }

    let eligible: f64 = sqlx::query_scalar(
        "SELECT COALESCE(sum(COALESCE(unit_refund_amount, 0) \
             * COALESCE(quantity_approved, quantity_requested)), 0)::float8 \
         FROM return_items WHERE return_request_id = $1",
    )
    .bind(&id)
    .fetch_one(&mut **tx)
    .await?;

    let refunded: f64 = sqlx::query_scalar(
        "SELECT COALESCE(sum(amount), 0)::float8 FROM refunds WHERE return_request_id = $1",
    )
    .bind(&id)
    .fetch_one(&mut **tx)
    .await?;

    if refunded + body.amount > eligible {
        return Err(ApiError::BadRequest(
            "Tổng tiền hoàn vượt quá hạn mức được hoàn.".to_string(),
        ));
    }

    let row: RefundRow = sqlx::query_as(
            "INSERT INTO refunds (return_request_id, invoice_id, amount, method, status, \
                 transaction_id, processed_at, id, updated_at) \
             VALUES ($1, $2, $3, $4, 'PROCESSED', $5, now(), gen_random_uuid(), now()) \
             RETURNING id, amount::float8, method, status, transaction_id, processed_at, created_at",
        )
        .bind(&id)
        .bind(body.invoice_id.as_deref())
        .bind(body.amount)
        .bind(
            body.method
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or("ORIGINAL"),
        )
        .bind(body.transaction_id.as_deref())
        .fetch_one(&mut **tx)
        .await?;

    if refunded + body.amount >= eligible {
        sqlx::query(
            "UPDATE return_requests r SET status = 'REFUNDED', updated_at = now() WHERE id = $1",
        )
        .bind(&id)
        .execute(&mut **tx)
        .await?;
    }

    write_event(
        tx,
        &order_id,
        "REFUND_PROCESSED",
        &format!(
            "Refund of {} processed for return {return_code}",
            body.amount
        ),
    )
    .await?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "RETURN_REFUNDED", "ReturnRequest")
            .with_resource(&id)
            .with_old(json!({ "status": status, "refunded": refunded }))
            .with_new(json!({
                "returnCode": &return_code,
                "orderId": &order_id,
                "refundId": &row.0,
                "amount": body.amount,
                "method": &row.2,
                "status": "PROCESSED",
            })),
    )
    .await?;

    Ok(Json(json!({
        "id": row.0,
        "amount": row.1,
        "method": row.2,
        "status": row.3,
        "transactionId": row.4,
        "processedAt": iso(row.5),
        "createdAt": iso_at(row.6),
    })))
}

async fn list_return_reasons(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::ReturnsRead)?;

    let mut guard = guard(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let rows: Vec<ReasonRow> = sqlx::query_as(
        "SELECT id, code, name, description, is_active, tenant_id, created_at, updated_at, \
                deleted_at FROM return_reasons \
         WHERE is_active AND deleted_at IS NULL ORDER BY name",
    )
    .fetch_all(&mut **tx)
    .await?;

    Ok(Json(Value::Array(
        rows.into_iter()
            .map(
                |(
                    id,
                    code,
                    name,
                    description,
                    is_active,
                    tenant_id,
                    created_at,
                    updated_at,
                    deleted_at,
                )| {
                    json!({
                        "id": id,
                        "code": code,
                        "name": name,
                        "description": description,
                        "isActive": is_active,
                        "tenantId": tenant_id,
                        "createdAt": iso_at(created_at),
                        "updatedAt": iso_at(updated_at),
                        "deletedAt": deleted_at.map_or(Value::Null, crate::routes::support::iso),
                    })
                },
            )
            .collect(),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_machine_matches_nest() {
        assert_eq!(next_statuses("NEW"), &["UNASSIGNED", "CANCELLED"]);
        assert_eq!(next_statuses("IN_TRANSIT"), &["OUT_FOR_DELIVERY", "FAILED"]);
        assert_eq!(next_statuses("OUT_FOR_DELIVERY"), &["DELIVERED", "FAILED"]);
        assert_eq!(next_statuses("RETURN_REQUESTED"), &["RETURNED"]);

        for terminal in ["DELIVERED", "RETURNED", "CANCELLED"] {
            assert!(is_terminal(terminal));
            assert!(next_statuses(terminal).is_empty());
        }
    }

    #[test]
    fn inspect_accepts_every_pre_inspection_status() {
        const ACCEPTED: &[&str] = &["PICKED_UP", "RECEIVED", "IN_TRANSIT", "PICKUP_SCHEDULED"];
        for status in ["PICKED_UP", "RECEIVED"] {
            assert!(ACCEPTED.contains(&status), "{status} phải kiểm hàng được");
        }

        for done in ["INSPECTED", "REFUNDED", "CLOSED"] {
            assert!(!ACCEPTED.contains(&done), "{done} không được kiểm lại");
        }
    }

    #[test]
    fn status_machine_has_no_backwards_edge() {
        assert!(!next_statuses("PACKED").contains(&"PICKING"));
        assert!(!next_statuses("DELIVERED").contains(&"OUT_FOR_DELIVERY"));
        assert!(!next_statuses("PICKING").contains(&"NEW"));
    }

    #[test]
    fn tracking_code_format() {
        let code = generate_tracking_code();
        assert!(code.starts_with("SLG-"));
        let parts: Vec<&str> = code.split('-').collect();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[1].len(), 8);
        assert_eq!(parts[2].len(), 6);
        assert!(parts[2]
            .chars()
            .all(|c| "0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(c)));
    }

    #[test]
    fn return_code_format() {
        let code = generate_return_code();
        assert!(code.starts_with("RET-"));
        assert_eq!(code.len(), 4 + 8);
    }

    #[test]
    fn tracking_codes_do_not_repeat_in_a_small_batch() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..200 {
            assert!(seen.insert(generate_tracking_code()), "mã tracking trùng");
        }
    }
}
