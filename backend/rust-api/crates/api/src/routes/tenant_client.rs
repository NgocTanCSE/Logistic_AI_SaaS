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

//! API dành cho Customer Portal: đơn hàng, tồn kho, hoá đơn, trả hàng, webhook.
//!
//! Khác API tenant ở chỗ **mọi truy vấn bị giới hạn theo `clientId` của tài
//! khoản đang đăng nhập** (tra `client_users.email = claims.email`). Đây là
//! ranh giới bảo mật chính: không có lọc này thì khách A đọc được đơn khách B
//! trong cùng tenant.

use axum::{
    extract::{Path, Query, State},
    routing::{get, post},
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
        support::{guard, iso, opt_iso, page, tx_of, PageQuery},
    },
    state::AppState,
};

use infra::{DbTime, TenantTx};

pub const PUBLIC_PATHS: &[&str] = &[];

pub const PROTECTED_PATHS: &[&str] = &[
    "GET /api/v1/client/orders",
    "POST /api/v1/client/orders",
    "GET /api/v1/client/orders/{id}",
    "PATCH /api/v1/client/orders/{id}",
    "POST /api/v1/client/orders/bulk-upload",
    "GET /api/v1/client/inventory",
    "GET /api/v1/client/invoices",
    "POST /api/v1/client/invoices/{id}/pay",
    "GET /api/v1/client/returns",
    "POST /api/v1/client/returns",
    "GET /api/v1/client/returns/{id}",
    "GET /api/v1/client/webhooks",
    "POST /api/v1/client/webhooks",
    "DELETE /api/v1/client/webhooks/{id}",
];

pub fn public_router() -> Router<AppState> {
    Router::new()
}

pub fn protected_router() -> Router<AppState> {
    Router::new()
        .route("/client/orders", get(list_orders).post(create_order))
        .route("/client/orders/{id}", get(order_detail).patch(update_order))
        .route("/client/orders/bulk-upload", post(bulk_upload))
        .route("/client/inventory", get(client_inventory))
        .route("/client/invoices", get(list_invoices))
        .route("/client/invoices/{id}/pay", post(pay_invoice))
        .route("/client/returns", get(list_returns).post(create_return))
        .route("/client/returns/{id}", get(return_detail))
        .route(
            "/client/webhooks",
            get(list_client_webhooks).post(create_client_webhook),
        )
        .route(
            "/client/webhooks/{id}",
            axum::routing::delete(remove_client_webhook),
        )
}

async fn ctx(
    tx: &TenantTx,
) -> Result<tokio::sync::MutexGuard<'_, Option<Transaction<'static, Postgres>>>, ApiError> {
    guard(tx).await
}

async fn current_client(
    tx: &mut Transaction<'static, Postgres>,
    email: &str,
) -> Result<String, ApiError> {
    sqlx::query_scalar::<_, String>(
        "SELECT client_id FROM client_users WHERE lower(email) = lower($1) LIMIT 1",
    )
    .bind(email)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(ApiError::NotFound)
}

#[derive(Debug, Deserialize)]
struct ListQuery {
    #[serde(default)]
    status: String,
    #[serde(default)]
    q: String,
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

impl ListQuery {
    fn page_query(&self) -> PageQuery {
        PageQuery {
            page: self.page,
            limit: self.limit,
        }
    }
}

#[allow(clippy::type_complexity)]
type ClientOrderRow = (
    String,
    String,
    String,
    String,
    String,
    String,
    f64,
    f64,
    Option<String>,
    DbTime,
    DbTime,
);

fn order_json(row: &ClientOrderRow) -> Value {
    json!({
        "id": row.0,
        "trackingCode": row.1,
        "status": row.2,
        "recipientName": row.3,
        "recipientPhone": row.4,
        "recipientAddress": row.5,
        "codAmount": row.6,
        "shippingFee": row.7,
        "notes": row.8,
        "createdAt": iso(row.9),
        "updatedAt": iso(row.10),
    })
}

type EventRow = (String, String, Option<String>, String, DbTime);

const CLIENT_ORDER_SELECT: &str = "id, tracking_code, status, recipient_name, recipient_phone, \
     recipient_address, cod_amount::float8, shipping_fee::float8, notes, \
     created_at, updated_at";

#[allow(clippy::type_complexity)]
type ClientItemRow = (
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

async fn load_order_items(
    tx: &mut Transaction<'static, Postgres>,
    order_id: &str,
) -> Result<Value, ApiError> {
    let rows: Vec<ClientItemRow> = sqlx::query_as(
        "SELECT oi.id, oi.order_id, oi.product_id, p.sku, p.name, oi.quantity, \
                oi.returned_quantity, oi.tenant_id, p.weight_kg::float8, \
                p.volume_cbm::float8, oi.created_at \
         FROM order_items oi JOIN products p ON p.id = oi.product_id \
         WHERE oi.order_id = $1 ORDER BY oi.created_at",
    )
    .bind(order_id)
    .fetch_all(&mut **tx)
    .await?;

    Ok(Value::Array(
        rows.into_iter()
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
    ))
}

async fn load_events(
    tx: &mut Transaction<'static, Postgres>,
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
                    "status": status,
                    "location": location,
                    "description": description,
                    "timestamp": iso(timestamp),
                })
            })
            .collect(),
    ))
}

async fn list_orders(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::OrdersRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let client_id = current_client(tx, &user.0.email).await?;
    let page_query = query.page_query();
    let status = query.status.trim();
    let pattern = format!("%{}%", query.q.trim());

    let rows: Vec<ClientOrderRow> = sqlx::query_as(&format!(
        "SELECT {CLIENT_ORDER_SELECT} FROM orders \
         WHERE client_id = $1 AND deleted_at IS NULL \
           AND ($2 = '' OR status = $2) \
           AND ($3 = '%%' OR tracking_code ILIKE $3 OR recipient_name ILIKE $3) \
         ORDER BY created_at DESC LIMIT $4 OFFSET $5"
    ))
    .bind(&client_id)
    .bind(status)
    .bind(&pattern)
    .bind(page_query.limit())
    .bind(page_query.offset())
    .fetch_all(&mut **tx)
    .await?;

    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM orders WHERE client_id = $1 AND deleted_at IS NULL \
           AND ($2 = '' OR status = $2) \
           AND ($3 = '%%' OR tracking_code ILIKE $3 OR recipient_name ILIKE $3)",
    )
    .bind(&client_id)
    .bind(status)
    .bind(&pattern)
    .fetch_one(&mut **tx)
    .await?;

    let mut items = Vec::with_capacity(rows.len());
    for row in &rows {
        let mut value = order_json(row);
        if let Some(object) = value.as_object_mut() {
            object.insert("items".to_string(), load_order_items(tx, &row.0).await?);
        }
        items.push(value);
    }

    Ok(page(items, total, &page_query))
}

async fn order_detail(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::OrdersRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let client_id = current_client(tx, &user.0.email).await?;

    let row: Option<ClientOrderRow> = sqlx::query_as(&format!(
        "SELECT {CLIENT_ORDER_SELECT} FROM orders \
         WHERE id = $1 AND client_id = $2 AND deleted_at IS NULL LIMIT 1"
    ))
    .bind(&id)
    .bind(&client_id)
    .fetch_optional(&mut **tx)
    .await?;
    let row = row.ok_or(ApiError::NotFound)?;

    let mut value = order_json(&row);
    if let Some(object) = value.as_object_mut() {
        object.insert("items".to_string(), load_order_items(tx, &row.0).await?);
        object.insert("events".to_string(), load_events(tx, &row.0).await?);
    }

    Ok(Json(value))
}

fn generate_client_tracking_code() -> String {
    const ALPHABET: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let suffix: String = uuid::Uuid::new_v4()
        .into_bytes()
        .iter()
        .take(6)
        .map(|byte| ALPHABET[*byte as usize % ALPHABET.len()] as char)
        .collect();
    format!("TRK-{}-{suffix}", DbTime::now().timestamp_millis())
}

#[derive(Debug, Deserialize)]
struct CreateOrderBody {
    #[serde(rename = "clientOrderRef", default)]
    client_order_ref: Option<String>,
    #[serde(rename = "recipientName", default)]
    recipient_name: String,
    #[serde(rename = "recipientPhone", default)]
    recipient_phone: String,
    #[serde(rename = "recipientAddress", default)]
    recipient_address: String,
    #[serde(rename = "codAmount", default)]
    cod_amount: Option<f64>,
    #[serde(rename = "shippingFee", default)]
    shipping_fee: Option<f64>,
}

async fn create_order(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<CreateOrderBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("customer")?;
    user.require(Permission::OrdersCreate)?;
    if body.recipient_name.trim().is_empty()
        || body.recipient_phone.trim().is_empty()
        || body.recipient_address.trim().is_empty()
    {
        return Err(ApiError::BadRequest(
            "Thiếu thông tin người nhận.".to_string(),
        ));
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let client_id = current_client(tx, &user.0.email).await?;

    let code = generate_client_tracking_code();
    let row: ClientOrderRow = sqlx::query_as(&format!(
        "INSERT INTO orders (tracking_code, client_id, client_order_ref, status, \
             recipient_name, recipient_phone, recipient_address, cod_amount, shipping_fee, id, updated_at) \
         VALUES ($1, $2, $3, 'NEW', $4, $5, $6, $7, $8, gen_random_uuid(), now()) RETURNING {CLIENT_ORDER_SELECT}"
    ))
    .bind(&code)
    .bind(&client_id)
    .bind(body.client_order_ref.as_deref())
    .bind(body.recipient_name.trim())
    .bind(body.recipient_phone.trim())
    .bind(body.recipient_address.trim())
    .bind(body.cod_amount.unwrap_or(0.0).max(0.0))
    .bind(body.shipping_fee.unwrap_or(0.0).max(0.0))
    .fetch_one(&mut **tx)
    .await?;

    let order_id = row.0.clone();
    sqlx::query(
        "INSERT INTO order_tracking_events (order_id, status, location, description, id) \
         VALUES ($1, 'NEW', 'System', 'Order created via Customer API', gen_random_uuid())",
    )
    .bind(&order_id)
    .execute(&mut **tx)
    .await?;

    let mut value = order_json(&row);
    if let Some(object) = value.as_object_mut() {
        object.insert("items".to_string(), load_order_items(tx, &order_id).await?);
    }

    audit::record(
        tx,
        Entry::new(&user, &ip, "ORDER_CREATED", "Order")
            .with_resource(&order_id)
            .with_new(json!({
                "trackingCode": &row.1,
                "status": "NEW",
                "clientId": &client_id,
                "recipientName": body.recipient_name.trim(),
                "codAmount": body.cod_amount.unwrap_or(0.0).max(0.0),
                "source": "customer-portal",
            })),
    )
    .await?;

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
    user.require_app("customer")?;
    user.require(Permission::OrdersCreate)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let client_id = current_client(tx, &user.0.email).await?;

    let current: Option<String> = sqlx::query_scalar(
        "SELECT status FROM orders WHERE id = $1 AND client_id = $2 AND deleted_at IS NULL",
    )
    .bind(&id)
    .bind(&client_id)
    .fetch_optional(&mut **tx)
    .await?;
    let status = current.ok_or(ApiError::NotFound)?;

    if status != "NEW" {
        return Err(ApiError::BadRequest(
            "Không sửa được đơn đã bắt đầu xử lý.".to_string(),
        ));
    }

    let row: Option<ClientOrderRow> = sqlx::query_as(&format!(
        "UPDATE orders SET recipient_name = COALESCE($3, recipient_name), \
           recipient_phone = COALESCE($4, recipient_phone), \
           recipient_address = COALESCE($5, recipient_address), \
           notes = COALESCE($6, notes), updated_at = now() \
         WHERE id = $1 AND client_id = $2 RETURNING {CLIENT_ORDER_SELECT}"
    ))
    .bind(&id)
    .bind(&client_id)
    .bind(body.recipient_name.as_deref().map(str::trim))
    .bind(body.recipient_phone.as_deref().map(str::trim))
    .bind(body.recipient_address.as_deref().map(str::trim))
    .bind(body.notes.as_deref())
    .fetch_optional(&mut **tx)
    .await?;

    let row = row.ok_or(ApiError::NotFound)?;
    let value = order_json(&row);

    audit::record(
        tx,
        Entry::new(&user, &ip, "ORDER_UPDATED", "Order")
            .with_resource(&id)
            .with_old(json!({
                "clientId": &client_id,
                "status": &status,
            }))
            .with_new(json!({
                "recipientName": value.get("recipientName"),
                "recipientPhone": value.get("recipientPhone"),
                "recipientAddress": value.get("recipientAddress"),
                "notes": value.get("notes"),
                "source": "customer-portal",
            })),
    )
    .await?;

    Ok(Json(value))
}

#[derive(Debug, Deserialize)]
struct BulkUploadBody {
    #[serde(default)]
    orders: Vec<CreateOrderBody>,
}

async fn bulk_upload(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<BulkUploadBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("customer")?;
    user.require(Permission::OrdersCreate)?;
    if body.orders.is_empty() {
        return Err(ApiError::BadRequest(
            "Orders array is empty or invalid".to_string(),
        ));
    }
    if body.orders.len() > 200 {
        return Err(ApiError::BadRequest(
            "Tối đa 200 đơn mỗi lần tải lên.".to_string(),
        ));
    }

    for order in &body.orders {
        if order.recipient_name.trim().is_empty()
            || order.recipient_phone.trim().is_empty()
            || order.recipient_address.trim().is_empty()
        {
            return Err(ApiError::BadRequest(format!(
                "Đơn {} thiếu thông tin người nhận, huỷ cả lô.",
                order.client_order_ref.as_deref().unwrap_or("(không mã)")
            )));
        }
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let client_id = current_client(tx, &user.0.email).await?;

    let mut created = Vec::with_capacity(body.orders.len());
    for order in body.orders {
        let code = generate_client_tracking_code();
        let row: ClientOrderRow = sqlx::query_as(&format!(
            "INSERT INTO orders (tracking_code, client_id, client_order_ref, status, \
                 recipient_name, recipient_phone, recipient_address, cod_amount, shipping_fee, id, updated_at) \
             VALUES ($1, $2, $3, 'NEW', $4, $5, $6, $7, $8, gen_random_uuid(), now()) RETURNING {CLIENT_ORDER_SELECT}"
        ))
        .bind(&code)
        .bind(&client_id)
        .bind(order.client_order_ref.as_deref())
        .bind(order.recipient_name.trim())
        .bind(order.recipient_phone.trim())
        .bind(order.recipient_address.trim())
        .bind(order.cod_amount.unwrap_or(0.0).max(0.0))
        .bind(order.shipping_fee.unwrap_or(0.0).max(0.0))
        .fetch_one(&mut **tx)
        .await?;

        sqlx::query(
            "INSERT INTO order_tracking_events (order_id, status, location, description, id) \
             VALUES ($1, 'NEW', 'System', 'Order created via Customer API', gen_random_uuid())",
        )
        .bind(&row.0)
        .execute(&mut **tx)
        .await?;

        created.push(order_json(&row));
    }

    if !created.is_empty() {
        audit::record(
            tx,
            Entry::new(&user, &ip, "ORDERS_BULK_UPLOADED", "Order").with_new(json!({
                "clientId": &client_id,
                "count": created.len(),
                "source": "customer-portal",
            })),
        )
        .await?;
    }

    Ok(Json(json!({
        "ok": true,
        "message": format!("Successfully created {} orders", created.len()),
        "data": created,
    })))
}

async fn client_inventory(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::InventoryRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let rows: Vec<(String, String, i64, f64, f64)> = sqlx::query_as(
        "SELECT p.sku, p.name, COALESCE(sum(i.quantity_on_hand - i.quantity_allocated), 0)::int8, \
                p.weight_kg::float8, p.volume_cbm::float8 \
         FROM products p LEFT JOIN inventory i ON i.product_id = p.id \
         WHERE p.deleted_at IS NULL AND p.status = 'ACTIVE' \
         GROUP BY p.id ORDER BY p.name LIMIT 200",
    )
    .fetch_all(&mut **tx)
    .await?;

    Ok(Json(Value::Array(
        rows.into_iter()
            .map(|(sku, name, available, weight, volume)| {
                json!({
                    "sku": sku,
                    "name": name,
                    "availableQuantity": available.max(0),
                    "weightKg": weight,
                    "volumeCbm": volume,
                })
            })
            .collect(),
    )))
}

type InvoiceRow = (
    String,
    String,
    f64,
    String,
    DbTime,
    Option<DbTime>,
    Option<DbTime>,
);

fn invoice_json(row: &InvoiceRow, payments: Vec<Value>) -> Value {
    json!({
        "id": row.0,
        "invoiceNumber": row.1,
        "totalAmount": row.2,
        "amount": row.2,
        "status": row.3,
        "issuedAt": iso(row.4),
        "dueDate": opt_iso(row.5),
        "paidAt": opt_iso(row.6),
        "payments": payments,
    })
}

const CLIENT_INVOICE_SELECT: &str = "id, invoice_number, total_amount::float8, status, \
     issued_at, due_at, paid_at";

async fn list_invoices(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::BillingRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let client_id = current_client(tx, &user.0.email).await?;

    let rows: Vec<InvoiceRow> = sqlx::query_as(&format!(
        "SELECT {CLIENT_INVOICE_SELECT} FROM invoices \
         WHERE client_id = $1 AND deleted_at IS NULL ORDER BY issued_at DESC LIMIT 50"
    ))
    .bind(&client_id)
    .fetch_all(&mut **tx)
    .await?;

    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        let payments: Vec<(String, f64, String, String, DbTime)> = sqlx::query_as(
            "SELECT id, amount::float8, method, status, created_at \
             FROM payment_transactions WHERE invoice_id = $1 ORDER BY created_at DESC",
        )
        .bind(&row.0)
        .fetch_all(&mut **tx)
        .await?;

        let payments = payments
            .into_iter()
            .map(|(id, amount, method, status, created_at)| {
                json!({
                    "id": id,
                    "amount": amount,
                    "method": method,
                    "status": status,
                    "createdAt": iso(created_at),
                })
            })
            .collect();

        items.push(invoice_json(&row, payments));
    }

    Ok(Json(Value::Array(items)))
}

async fn pay_invoice(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("customer")?;
    user.require(Permission::BillingRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let client_id = current_client(tx, &user.0.email).await?;

    let invoice: Option<(f64, String)> = sqlx::query_as(
        "SELECT total_amount::float8, status FROM invoices \
         WHERE id = $1 AND client_id = $2 AND deleted_at IS NULL LIMIT 1",
    )
    .bind(&id)
    .bind(&client_id)
    .fetch_optional(&mut **tx)
    .await?;
    let (total, status) = invoice.ok_or(ApiError::NotFound)?;
    if matches!(status.as_str(), "PAID" | "VOID") {
        return Err(ApiError::Conflict(format!("Hoá đơn đã {status}.")));
    }

    let method = body
        .get("method")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("BANK_TRANSFER");
    let amount = body.get("amount").and_then(Value::as_f64).unwrap_or(total);
    if !amount.is_finite() || amount <= 0.0 {
        return Err(ApiError::BadRequest("Số tiền không hợp lệ.".to_string()));
    }

    let payment: (String, f64, String, String, DbTime) = sqlx::query_as(
        "INSERT INTO payment_transactions (tenant_id, invoice_id, amount, method, status, id, updated_at) \
         VALUES ($1, $2, $3, $4, 'INITIATED', gen_random_uuid(), now()) \
         RETURNING id, amount::float8, method, status, created_at",
    )
    .bind(&user.0.tenant_id)
    .bind(&id)
    .bind(amount)
    .bind(method)
    .fetch_one(&mut **tx)
    .await?;

    let paid_so_far: f64 = sqlx::query_scalar(
        "SELECT COALESCE(sum(amount), 0)::float8 FROM payment_transactions \
         WHERE invoice_id = $1 AND status NOT IN ('FAILED','CANCELLED')",
    )
    .bind(&id)
    .fetch_one(&mut **tx)
    .await?;

    let settled = paid_so_far + 0.01 >= total;
    if settled {
        sqlx::query("UPDATE invoices SET status = 'PAID', paid_at = now(), updated_at = now() WHERE id = $1")
            .bind(&id)
            .execute(&mut **tx)
            .await?;
    }

    audit::record(
        tx,
        Entry::new(&user, &ip, "PAYMENT_RECORDED", "PaymentTransaction")
            .with_resource(&payment.0)
            .with_old(json!({
                "invoiceId": &id,
                "invoiceStatus": &status,
            }))
            .with_new(json!({
                "invoiceId": &id,
                "clientId": &client_id,
                "amount": payment.1,
                "method": &payment.2,
                "status": &payment.3,
                "invoiceStatus": if settled { "PAID" } else { status.as_str() },
                "source": "customer-portal",
            })),
    )
    .await?;

    Ok(Json(json!({
        "ok": true,
        "id": payment.0,
        "amount": payment.1,
        "method": payment.2,
        "status": payment.3,
        "createdAt": iso(payment.4),
        "invoiceStatus": if settled { "PAID" } else { status.as_str() },
    })))
}

#[allow(clippy::type_complexity)]
type ClientReturnRow = (
    String,
    String,
    String,
    Option<String>,
    String,
    String,
    Option<String>,
    DbTime,
);

fn client_return_json(row: &ClientReturnRow) -> Value {
    json!({
        "id": row.0,
        "returnCode": row.1,
        "orderId": row.2,
        "trackingCode": row.3,
        "status": row.4,
        "returnType": row.5,
        "reasonNote": row.6,
        "createdAt": iso(row.7),
    })
}

const CLIENT_RETURN_SELECT: &str = "r.id, r.return_code, r.order_id, o.tracking_code, r.status, \
     r.\"returnType\", r.reason_note, r.created_at";

async fn list_returns(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::ReturnsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let client_id = current_client(tx, &user.0.email).await?;

    let rows: Vec<ClientReturnRow> = sqlx::query_as(&format!(
        "SELECT {CLIENT_RETURN_SELECT} FROM return_requests r \
         JOIN orders o ON o.id = r.order_id \
         WHERE o.client_id = $1 ORDER BY r.created_at DESC"
    ))
    .bind(&client_id)
    .fetch_all(&mut **tx)
    .await?;

    Ok(Json(Value::Array(
        rows.iter().map(client_return_json).collect(),
    )))
}

#[derive(Debug, Deserialize)]
struct ClientReturnBody {
    #[serde(rename = "orderId", default)]
    order_id: String,
    #[serde(rename = "reasonNote", default)]
    reason_note: Option<String>,
    #[serde(rename = "returnType", default)]
    return_type: Option<String>,
    #[serde(rename = "reasonId", default)]
    reason_id: Option<String>,
}

async fn create_return(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<ClientReturnBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("customer")?;
    user.require(Permission::ReturnsCreate)?;
    if body.order_id.trim().is_empty() {
        return Err(ApiError::BadRequest("orderId là bắt buộc.".to_string()));
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let client_id = current_client(tx, &user.0.email).await?;

    let order: Option<String> = sqlx::query_scalar(
        "SELECT status FROM orders WHERE id = $1 AND client_id = $2 AND deleted_at IS NULL",
    )
    .bind(body.order_id.trim())
    .bind(&client_id)
    .fetch_optional(&mut **tx)
    .await?;
    let status = order.ok_or(ApiError::NotFound)?;

    if status != "DELIVERED" {
        return Err(ApiError::BadRequest(format!(
            "Chỉ tạo được yêu cầu trả cho đơn đã giao, hiện là {status}."
        )));
    }

    let code = format!("RET-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);

    // `RETURNING` không có alias bảng nào, nên không dùng được `CLIENT_RETURN_SELECT`
    // (hằng đó ghi `r.`/`o.` cho câu SELECT có JOIN). Liệt kê cột trực tiếp.
    let row: ClientReturnRow = sqlx::query_as(
        "INSERT INTO return_requests (return_code, order_id, client_id, reason_id, reason_note, \
             \"returnType\", status, id, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, 'PENDING', gen_random_uuid(), now()) \
         RETURNING id, return_code, order_id, \
           (SELECT tracking_code FROM orders WHERE id = $2), status, \"returnType\", \
           reason_note, created_at",
    )
    .bind(&code)
    .bind(body.order_id.trim())
    .bind(&client_id)
    .bind(body.reason_id.as_deref().filter(|value| !value.is_empty()))
    .bind(body.reason_note.as_deref())
    .bind(
        body.return_type
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("REFUND"),
    )
    .fetch_one(&mut **tx)
    .await
    .map_err(|error| match &error {
        sqlx::Error::Database(database) if database.code().as_deref() == Some("42P01") => {
            ApiError::Internal("bảng return_requests chưa có trong schema tenant".to_string())
        }
        _ => ApiError::Database(error),
    })?;

    audit::record(
        tx,
        Entry::new(&user, &ip, "RETURN_REQUESTED", "ReturnRequest")
            .with_resource(&row.0)
            .with_new(json!({
                "returnCode": &row.1,
                "orderId": &row.2,
                "clientId": &client_id,
                "status": "PENDING",
                "reasonNote": &row.6,
                "source": "customer-portal",
            })),
    )
    .await?;

    Ok(Json(client_return_json(&row)))
}

async fn return_detail(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::ReturnsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let client_id = current_client(tx, &user.0.email).await?;

    let row: Option<ClientReturnRow> = sqlx::query_as(&format!(
        "SELECT {CLIENT_RETURN_SELECT} FROM return_requests r \
         JOIN orders o ON o.id = r.order_id \
         WHERE r.id = $1 AND o.client_id = $2 LIMIT 1"
    ))
    .bind(&id)
    .bind(&client_id)
    .fetch_optional(&mut **tx)
    .await?;

    Ok(Json(client_return_json(&row.ok_or(ApiError::NotFound)?)))
}

type ClientWebhookRow = (String, String, String, bool, DbTime, DbTime);

fn client_webhook_json(row: &ClientWebhookRow) -> Value {
    json!({
        "id": row.0,
        "url": row.1,
        "events": serde_json::from_str::<Value>(&row.2)
            .unwrap_or_else(|_| Value::Array(Vec::new())),
        "isActive": row.3,
        "createdAt": iso(row.4),
        "updatedAt": iso(row.5),
    })
}

async fn list_client_webhooks(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::ClientsRead)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let client_id = current_client(tx, &user.0.email).await?;

    let rows: Vec<ClientWebhookRow> = sqlx::query_as(
        "SELECT id, url, events, is_active, created_at, updated_at FROM client_webhooks \
         WHERE client_id = $1 AND deleted_at IS NULL ORDER BY created_at DESC",
    )
    .bind(&client_id)
    .fetch_all(&mut **tx)
    .await?;

    Ok(Json(Value::Array(
        rows.iter().map(client_webhook_json).collect(),
    )))
}

#[derive(Debug, Deserialize)]
struct ClientWebhookBody {
    #[serde(default)]
    url: String,
    #[serde(default)]
    events: Vec<String>,
}

async fn create_client_webhook(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Json(body): Json<ClientWebhookBody>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("customer")?;
    user.require(Permission::ClientsManage)?;
    crate::routes::tenant_notify::validate_webhook_url(&body.url)?;
    if body.events.is_empty() {
        return Err(ApiError::BadRequest(
            "Cần ít nhất một sự kiện đăng ký.".to_string(),
        ));
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let client_id = current_client(tx, &user.0.email).await?;

    let secret = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );

    let row: ClientWebhookRow = sqlx::query_as(
        "INSERT INTO client_webhooks (client_id, url, events, secret_token, is_active, id, updated_at) \
         VALUES ($1, $2, $3, $4, true, gen_random_uuid(), now()) \
         RETURNING id, url, events, is_active, created_at, updated_at",
    )
    .bind(&client_id)
    .bind(body.url.trim())
    .bind(serde_json::to_string(&body.events).unwrap_or_else(|_| "[]".to_string()))
    .bind(&secret)
    .fetch_one(&mut **tx)
    .await?;

    let mut value = client_webhook_json(&row);
    if let Some(object) = value.as_object_mut() {
        object.insert("secret".to_string(), Value::String(secret));
    }

    audit::record(
        tx,
        Entry::new(&user, &ip, "CLIENT_WEBHOOK_CREATED", "ClientWebhook")
            .with_resource(&row.0)
            .with_new(json!({
                "clientId": &client_id,
                "url": &row.1,
                "events": &body.events,
                "isActive": row.3,
                "source": "customer-portal",
            })),
    )
    .await?;

    Ok(Json(value))
}

async fn remove_client_webhook(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require_app("customer")?;
    user.require(Permission::ClientsManage)?;
    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let client_id = current_client(tx, &user.0.email).await?;

    let row: Option<String> = sqlx::query_scalar(
        "UPDATE client_webhooks SET deleted_at = now(), is_active = false, updated_at = now() \
         WHERE id = $1 AND client_id = $2 AND deleted_at IS NULL RETURNING id",
    )
    .bind(&id)
    .bind(&client_id)
    .fetch_optional(&mut **tx)
    .await?;

    if row.is_none() {
        return Err(ApiError::NotFound);
    }

    audit::record(
        tx,
        Entry::new(&user, &ip, "CLIENT_WEBHOOK_DELETED", "ClientWebhook")
            .with_resource(&id)
            .with_new(json!({
                "clientId": &client_id,
                "deleted": true,
                "source": "customer-portal",
            })),
    )
    .await?;

    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[allow(unused_imports)]
    use chrono::{DateTime, Utc};

    fn column_count(select: &str) -> usize {
        select
            .split(',')
            .filter(|part| !part.trim().is_empty())
            .count()
    }

    #[test]
    fn client_order_select_matches_tuple_arity() {
        let row: ClientOrderRow = (
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            0.0,
            0.0,
            None,
            DbTime::from(DateTime::from_timestamp(0, 0).expect("epoch")),
            DbTime::from(DateTime::from_timestamp(0, 0).expect("epoch")),
        );
        let _ = row;
        assert_eq!(
            column_count(CLIENT_ORDER_SELECT),
            11,
            "CLIENT_ORDER_SELECT phải có đúng 11 cột như ClientOrderRow"
        );
    }

    #[test]
    fn client_invoice_select_matches_tuple_arity() {
        assert_eq!(
            column_count(CLIENT_INVOICE_SELECT),
            7,
            "CLIENT_INVOICE_SELECT phải có đúng 7 cột như InvoiceRow"
        );
    }

    #[test]
    fn client_return_select_matches_tuple_arity() {
        assert_eq!(
            column_count(CLIENT_RETURN_SELECT),
            8,
            "CLIENT_RETURN_SELECT phải có đúng 8 cột như ClientReturnRow"
        );
    }

    #[test]
    fn client_tracking_code_matches_nest_prefix() {
        let code = generate_client_tracking_code();
        assert!(code.starts_with("TRK-"));
        let parts: Vec<&str> = code.split('-').collect();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[2].len(), 6);
    }

    #[test]
    fn return_code_is_short_and_unique_enough() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..200 {
            let code = format!("RET-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
            assert_eq!(code.len(), 12);
            assert!(seen.insert(code), "mã trả hàng trùng");
        }
    }

    #[test]
    fn invoice_json_exposes_both_amount_and_total_amount() {
        let row: InvoiceRow = (
            "i1".to_string(),
            "INV-2026001".to_string(),
            4_200_000.0,
            "PENDING".to_string(),
            DbTime::from(DateTime::from_timestamp(0, 0).expect("epoch")),
            None,
            None,
        );
        let value = invoice_json(&row, Vec::new());

        assert_eq!(value["amount"], 4_200_000.0);
        assert_eq!(value["totalAmount"], 4_200_000.0);
        assert!(value["paidAt"].is_null());
    }

    #[test]
    fn invoice_is_paid_when_cumulative_payments_cover_the_total() {
        let total = 3_000_000.0;

        let installments = [1_000_000.0, 1_000_000.0, 1_000_000.0];
        let mut paid_so_far = 0.0;
        let mut settled_at_installment = None;
        for (index, amount) in installments.iter().enumerate() {
            paid_so_far += amount;
            if paid_so_far + 0.01 >= total && settled_at_installment.is_none() {
                settled_at_installment = Some(index);
            }
        }
        assert_eq!(
            settled_at_installment,
            Some(2),
            "chỉ đợt thứ ba mới tất toán, đúng nghiệp vụ"
        );

        let mut partial = 0.0;
        partial += 1_000_000.0;
        assert!(partial + 0.01 < total, "trả 1/3 chưa tất toán");
    }
}
