//! API dành cho Super Admin (Admin Portal): tenant, billing, dashboard, audit log.
//!
//! Các route này chạy ở schema `public` (platform), không phải schema tenant:
//! super admin đọc `"Tenant"`, `system_admins`, `subscription_plans`,
//! `system_audit_logs`. Người gọi **phải** là `SUPER_ADMIN`; kiểm bằng
//! `is_super_admin` chứ không chỉ dựa vào quyền `tenants:manage`, vì quyền đó
//! cũng cấp cho TENANT_ADMIN trong `domain::Role::default_permissions`.

use axum::{
    extract::{Path, Query, State},
    routing::{delete, get, post, put},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};

use domain::Permission;

use infra::DbTime;

use crate::{
    auth::AuthUser,
    error::ApiError,
    routes::support::{camelize, iso, opt_iso, page, PageQuery},
    state::AppState,
};

pub const PUBLIC_PATHS: &[&str] = &[];

pub const PROTECTED_PATHS: &[&str] = &[
    "GET /api/v1/admin/tenants",
    "POST /api/v1/admin/tenants",
    "GET /api/v1/admin/tenants/{id}",
    "PATCH /api/v1/admin/tenants/{id}",
    "DELETE /api/v1/admin/tenants/{id}",
    "GET /api/v1/admin/billing",
    "GET /api/v1/admin/billing/plans",
    "POST /api/v1/admin/billing/plans",
    "PUT /api/v1/admin/billing/plans/{id}",
    "DELETE /api/v1/admin/billing/plans/{id}",
    "GET /api/v1/admin/billing/invoices",
    "POST /api/v1/admin/billing/invoices",
    "POST /api/v1/admin/billing/payments",
    "GET /api/v1/admin/dashboard/stats",
    "GET /api/v1/admin/dashboard/logistics",
    "GET /api/v1/admin/audit-logs",
    "GET /api/v1/admin/audit-logs/actions",
    // API key của chính tenant: dùng chung route với tenant portal.
    "GET /api/v1/api-keys",
    "POST /api/v1/api-keys",
    "DELETE /api/v1/api-keys/{id}",
];

pub fn public_router() -> Router<AppState> {
    Router::new()
}

pub fn protected_router() -> Router<AppState> {
    Router::new()
        .route("/admin/tenants", get(list_tenants).post(create_tenant))
        .route(
            "/admin/tenants/{id}",
            get(tenant_detail)
                .patch(update_tenant)
                .delete(remove_tenant),
        )
        .route("/admin/billing", get(billing_overview))
        .route("/admin/billing/plans", get(list_plans).post(create_plan))
        .route(
            "/admin/billing/plans/{id}",
            put(update_plan).delete(remove_plan),
        )
        .route(
            "/admin/billing/invoices",
            get(list_platform_invoices).post(create_platform_invoice),
        )
        .route("/admin/billing/payments", post(record_platform_payment))
        .route("/admin/dashboard/stats", get(dashboard_stats))
        .route("/admin/dashboard/logistics", get(dashboard_logistics))
        .route("/admin/audit-logs", get(list_audit_logs))
        .route("/admin/audit-logs/actions", get(audit_actions))
        // `api-keys` của tenant: giữ ở đây vì admin portal cũng quản lý khoá
        // của tenant đang chọn. Nhưng token super admin không có `tenant_id`
        // nên các route này **bắt buộc** truyền `?tenantId=`.
        .route("/api-keys", get(list_api_keys).post(create_api_key))
        .route("/api-keys/{id}", delete(revoke_api_key))
}

/// Super admin thật: `role == SUPER_ADMIN`. Kiểm riêng vì `tenants:manage` được
/// cấp cho cả TENANT_ADMIN.
fn require_super_admin(user: &AuthUser) -> Result<(), ApiError> {
    if user.0.role == "SUPER_ADMIN" {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}

/// Super admin hoặc người có quyền tương ứng.
///
/// Nest dùng `PermissionsGuard` cho `admin/dashboard`, `admin/billing`,
/// `admin/audit-logs` (quyền `billing:read` / `audit-logs:read`), nên
/// TENANT_ADMIN cũng đọc được. Chỉ `admin/tenants` và các thao tác ghi platform
/// mới bắt buộc SUPER_ADMIN. Trước đây mọi route admin đòi SUPER_ADMIN, làm
/// tenant admin nhận 403 khác Nest.
fn require_admin_or(user: &AuthUser, permission: Permission) -> Result<(), ApiError> {
    if user.0.role == "SUPER_ADMIN" || user.require(permission).is_ok() {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}

/// Route platform ghi vào schema `public`, nên không dùng transaction tenant
/// (transaction đó chỉ tồn tại khi token có tenant).
/// Transaction cho nhánh platform (super admin đọc xuyên tenant).
///
/// Nest dùng `runAsPlatform` để set `app.bypass_rls = 'on'`; khớp đúng như vậy,
/// nếu không RLS (FORCE ROW LEVEL SECURITY trên mọi bảng tenant) trả 0 dòng cho
/// mọi đếm xuyên tenant và dashboard admin hiện toàn số 0. Cờ được set
/// transaction-local nên không rò sang request khác qua pool.
async fn public_tx(state: &AppState) -> Result<Transaction<'static, Postgres>, ApiError> {
    let mut tx = state.db.begin().await?;
    sqlx::query("SELECT set_config('app.bypass_rls', 'on', true)")
        .execute(&mut *tx)
        .await?;
    Ok(tx)
}

#[derive(Debug, Deserialize)]
struct ListQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    action: String,
    #[serde(default)]
    actor_email: String,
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

// ---------------------------------------------------------------------------
// Tenant
// ---------------------------------------------------------------------------

/// `(id, name, slug, db_schema_name, status, plan_name, max_users, max_warehouses,
/// max_vehicles, created_at, updated_at, deleted_at)`.
#[allow(clippy::type_complexity)]
type TenantRow = (
    String,
    String,
    String,
    String,
    String,
    Option<String>,
    i32,
    i32,
    i32,
    DbTime,
    DbTime,
    Option<DbTime>,
);

fn tenant_json(row: &TenantRow) -> Value {
    json!({
        "id": row.0,
        "name": row.1,
        "slug": row.2,
        "dbSchemaName": row.3,
        "status": row.4,
        "planName": row.5,
        "maxUsers": row.6,
        "maxWarehouses": row.7,
        "maxVehicles": row.8,
        "createdAt": iso(row.9),
        "updatedAt": iso(row.10),
        "deletedAt": opt_iso(row.11),
    })
}

const TENANT_SELECT: &str = r#"t.id, t.name, t.slug, t.db_schema_name, t.status,
     p.name, t.max_users, t.max_warehouses, t.max_vehicles,
     t.created_at, t.updated_at, t.deleted_at"#;

const TENANT_FROM: &str = r#""Tenant" t LEFT JOIN subscription_plans p ON p.id = t.plan_id"#;

async fn list_tenants(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    require_super_admin(&user)?;

    let mut tx = public_tx(&state).await?;
    let page_query = query.page_query();
    let pattern = format!("%{}%", query.q.trim());
    let status = query.status.trim();

    let rows: Vec<TenantRow> = sqlx::query_as(&format!(
        "SELECT {TENANT_SELECT} FROM {TENANT_FROM} \
         WHERE t.deleted_at IS NULL \
           AND ($1 = '' OR t.status = $1) \
           AND ($2 = '%%' OR t.name ILIKE $2 OR t.slug ILIKE $2) \
         ORDER BY t.created_at DESC LIMIT $3 OFFSET $4"
    ))
    .bind(status)
    .bind(&pattern)
    .bind(page_query.limit())
    .bind(page_query.offset())
    .fetch_all(&mut *tx)
    .await?;

    let total: i64 = sqlx::query_scalar(
        r#"SELECT count(*) FROM "Tenant" t WHERE t.deleted_at IS NULL
           AND ($1 = '' OR t.status = $1)
           AND ($2 = '%%' OR t.name ILIKE $2 OR t.slug ILIKE $2)"#,
    )
    .bind(status)
    .bind(&pattern)
    .fetch_one(&mut *tx)
    .await?;

    let items: Vec<Value> = rows.iter().map(tenant_json).collect();
    Ok(page(items, total, &page_query))
}

async fn tenant_detail(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    require_super_admin(&user)?;

    let mut tx = public_tx(&state).await?;
    let row: Option<TenantRow> = sqlx::query_as(&format!(
        "SELECT {TENANT_SELECT} FROM {TENANT_FROM} WHERE t.id = $1 LIMIT 1"
    ))
    .bind(&id)
    .fetch_optional(&mut *tx)
    .await?;

    Ok(Json(tenant_json(&row.ok_or(ApiError::NotFound)?)))
}

/// Slug và schema phải cùng một giá trị an toàn; schema được nội suy vào SQL
/// DDL khi tạo tenant nên **không** nhận ký tự lạ.
fn validate_slug(slug: &str) -> Result<(), ApiError> {
    let valid = !slug.is_empty()
        && slug.len() <= 63
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    if valid {
        Ok(())
    } else {
        Err(ApiError::BadRequest(
            "slug chỉ gồm chữ thường, số, gạch ngang/underscore, tối đa 63 ký tự.".to_string(),
        ))
    }
}

fn slug_to_schema(slug: &str) -> String {
    let mut schema: String = slug
        .chars()
        .map(|c| if c == '-' { '_' } else { c })
        .collect();
    if !schema.starts_with(|c: char| c.is_ascii_lowercase()) {
        schema.insert(0, 't');
    }
    schema
}

#[derive(Debug, Deserialize)]
struct CreateTenantBody {
    name: String,
    slug: String,
    #[serde(rename = "planId", default)]
    plan_id: Option<String>,
    #[serde(rename = "maxUsers", default)]
    max_users: Option<i32>,
}

async fn create_tenant(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreateTenantBody>,
) -> Result<Json<Value>, ApiError> {
    require_super_admin(&user)?;

    let name = body.name.trim();
    let slug = body.slug.trim();
    if name.is_empty() {
        return Err(ApiError::BadRequest("Tên tenant là bắt buộc.".to_string()));
    }
    validate_slug(slug)?;

    let schema = slug_to_schema(slug);
    let mut tx = public_tx(&state).await?;

    let duplicate: Option<String> = sqlx::query_scalar(
        r#"SELECT id FROM "Tenant" WHERE slug = $1 OR db_schema_name = $2 LIMIT 1"#,
    )
    .bind(slug)
    .bind(&schema)
    .fetch_optional(&mut *tx)
    .await?;
    if duplicate.is_some() {
        return Err(ApiError::Conflict(format!("Tenant {slug} đã tồn tại.")));
    }

    // `planId` phải trỏ tới gói đang bán; id lạ sẽ tạo tenant không có giới hạn.
    if let Some(plan_id) = body.plan_id.as_deref().filter(|value| !value.is_empty()) {
        let plan: Option<(bool,)> =
            sqlx::query_as("SELECT is_active FROM subscription_plans WHERE id = $1 LIMIT 1")
                .bind(plan_id)
                .fetch_optional(&mut *tx)
                .await?;
        match plan {
            Some((true,)) => {}
            Some((false,)) => {
                return Err(ApiError::BadRequest(
                    "Gói đã ngừng bán, không gán được.".to_string(),
                ))
            }
            None => return Err(ApiError::NotFound),
        }
    }

    let row: TenantRow = sqlx::query_as(&format!(
        r#"INSERT INTO "Tenant" (name, slug, db_schema_name, plan_id, status, max_users, id, updated_at)
           VALUES ($1, $2, $3, $4, 'PENDING', $5, gen_random_uuid(), now())
           RETURNING {TENANT_SELECT}"#
    ))
    .bind(name)
    .bind(slug)
    .bind(&schema)
    .bind(body.plan_id.as_deref().filter(|value| !value.is_empty()))
    .bind(body.max_users.unwrap_or(10).clamp(1, 10_000))
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| match &error {
        sqlx::Error::Database(database) if database.code().as_deref() == Some("23505") => {
            ApiError::Conflict("Slug hoặc schema đã tồn tại.".to_string())
        }
        _ => ApiError::Database(error),
    })?;

    tx.commit().await?;
    Ok(Json(tenant_json(&row)))
}

#[derive(Debug, Deserialize)]
struct UpdateTenantBody {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(rename = "planId", default)]
    plan_id: Option<String>,
    #[serde(rename = "maxUsers", default)]
    max_users: Option<i32>,
}

fn valid_tenant_status(status: &str) -> bool {
    matches!(status, "PENDING" | "ACTIVE" | "SUSPENDED" | "INACTIVE")
}

async fn update_tenant(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    Json(body): Json<UpdateTenantBody>,
) -> Result<Json<Value>, ApiError> {
    require_super_admin(&user)?;

    if let Some(status) = body.status.as_deref() {
        if !valid_tenant_status(status) {
            return Err(ApiError::BadRequest(format!(
                "Trạng thái tenant {status} không hợp lệ."
            )));
        }
    }

    let mut tx = public_tx(&state).await?;

    let row: Option<TenantRow> = sqlx::query_as(&format!(
        r#"UPDATE "Tenant" t SET name = COALESCE($2, t.name),
             status = COALESCE($3, t.status), plan_id = COALESCE($4, t.plan_id),
             max_users = COALESCE($5, t.max_users), updated_at = now()
           WHERE t.id = $1
           RETURNING {TENANT_SELECT}"#
    ))
    .bind(&id)
    .bind(
        body.name
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty()),
    )
    .bind(body.status.as_deref())
    .bind(body.plan_id.as_deref().filter(|value| !value.is_empty()))
    .bind(body.max_users.map(|value| value.clamp(1, 10_000)))
    .fetch_optional(&mut *tx)
    .await?;

    let row = row.ok_or(ApiError::NotFound)?;
    tx.commit().await?;
    Ok(Json(tenant_json(&row)))
}

async fn remove_tenant(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    require_super_admin(&user)?;

    let mut tx = public_tx(&state).await?;
    let row: Option<TenantRow> = sqlx::query_as(&format!(
        r#"UPDATE "Tenant" t SET deleted_at = now(), status = 'INACTIVE', updated_at = now()
           WHERE t.id = $1 AND t.deleted_at IS NULL
           RETURNING {TENANT_SELECT}"#
    ))
    .bind(&id)
    .fetch_optional(&mut *tx)
    .await?;

    let row = row.ok_or(ApiError::NotFound)?;
    tx.commit().await?;
    Ok(Json(tenant_json(&row)))
}

// ---------------------------------------------------------------------------
// Billing
// ---------------------------------------------------------------------------

/// `(id, name, code, price_monthly, max_users, max_warehouses, max_vehicles,
/// features_json, is_active, tenant_count)`.
#[allow(clippy::type_complexity)]
type PlanRow = (
    String,
    String,
    String,
    f64,
    i32,
    i32,
    i32,
    String,
    bool,
    i64,
);

fn plan_json(row: &PlanRow) -> Value {
    json!({
        "id": row.0,
        "name": row.1,
        "code": row.2,
        "priceMonthly": row.3,
        "maxUsers": row.4,
        "maxWarehouses": row.5,
        "maxVehicles": row.6,
        "featuresJson": row.7,
        "isActive": row.8,
        "tenantCount": row.9,
    })
}

const PLAN_SELECT: &str = "p.id, p.name, p.code, p.price_monthly::float8, p.max_users, \
     p.max_warehouses, p.max_vehicles, p.features_json, p.is_active, \
     (SELECT count(*) FROM \"Tenant\" t WHERE t.plan_id = p.id AND t.deleted_at IS NULL)";

/// `GET /admin/billing` — Nest `listInvoicesPaginated`: trả **hoá đơn đã map**
/// trong `{data, meta}`, không phải tổng hợp tenant/plan như bản Rust trước.
async fn billing_overview(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    require_admin_or(&user, Permission::BillingRead)?;
    let mut tx = public_tx(&state).await?;

    // Super admin xem toàn bộ; role khác chỉ thấy hoá đơn của tenant mình.
    let (filter, tenant_id) = if user.0.role == "SUPER_ADMIN" {
        ("TRUE", None)
    } else {
        if user.0.tenant_id.is_empty() {
            return Err(ApiError::Forbidden);
        }
        ("i.tenant_id = $1", Some(user.0.tenant_id.clone()))
    };

    // Nest `take = Number(limit || 20)` không clamp — clamp 200 lệch khi
    // system_audit_logs > 200.
    let limit = query.limit.max(1);
    let offset = (query.page.max(1) - 1) * limit;

    let total: i64 = sqlx::query_scalar(&format!(
        "SELECT count(*) FROM invoices i WHERE i.deleted_at IS NULL AND {filter}"
    ))
    .bind(tenant_id.as_deref())
    .fetch_one(&mut *tx)
    .await?;

    let rows: Vec<(String, String, f64, Option<DbTime>, String)> = sqlx::query_as(&format!(
        "SELECT i.id, COALESCE(t.name, 'N/A'), i.total_amount::float8, i.issued_at, i.status \
         FROM invoices i LEFT JOIN public.\"Tenant\" t ON t.id = i.tenant_id \
         WHERE i.deleted_at IS NULL AND {filter} \
         ORDER BY i.issued_at DESC, i.id DESC LIMIT $2 OFFSET $3"
    ))
    .bind(tenant_id.as_deref())
    .bind(limit)
    .bind(offset)
    .fetch_all(&mut *tx)
    .await?;

    let mut total_amount = 0.0_f64;
    let items: Vec<Value> = rows
        .into_iter()
        .map(|(id, tenant, amount, issued_at, status)| {
            total_amount += amount;
            // Nest map shape này cho admin portal (amount là chuỗi `$...`).
            json!({
                "id": id,
                "tenant": tenant,
                // Nest trả đúng chuỗi này (mojibake của em dash trong source Nest).
                "plan": "â€”",
                "amount": format!("${amount:.2}"),
                "issuedAt": issued_at.map_or("—".to_string(), |at| {
                    at.format("%Y-%m-%d")
                }),
                "status": status,
            })
        })
        .collect();

    Ok(Json(json!({
        "data": items,
        "meta": {
            "total": total,
            "page": query.page.max(1),
            "limit": limit,
            "totalPages": if total == 0 { 0 } else { (total + limit - 1) / limit },
            "mrr": total_amount,
        },
    })))
}

async fn list_plans(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<Value>, ApiError> {
    require_admin_or(&user, Permission::BillingRead)?;
    let mut tx = public_tx(&state).await?;

    let rows: Vec<PlanRow> = sqlx::query_as(&format!(
        "SELECT {PLAN_SELECT} FROM subscription_plans p ORDER BY p.price_monthly"
    ))
    .fetch_all(&mut *tx)
    .await?;

    Ok(Json(Value::Array(rows.iter().map(plan_json).collect())))
}

#[derive(Debug, Deserialize)]
struct PlanBody {
    name: String,
    code: String,
    #[serde(rename = "priceMonthly", default)]
    price_monthly: Option<f64>,
    #[serde(rename = "maxUsers", default)]
    max_users: Option<i32>,
    #[serde(rename = "maxWarehouses", default)]
    max_warehouses: Option<i32>,
    #[serde(rename = "maxVehicles", default)]
    max_vehicles: Option<i32>,
    #[serde(rename = "featuresJson", default)]
    features_json: Option<String>,
}

fn valid_plan_code(code: &str) -> bool {
    !code.is_empty()
        && code.len() <= 32
        && code
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

async fn create_plan(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<PlanBody>,
) -> Result<Json<Value>, ApiError> {
    require_super_admin(&user)?;

    let name = body.name.trim();
    let code = body.code.trim().to_ascii_uppercase();
    if name.is_empty() {
        return Err(ApiError::BadRequest("Tên gói là bắt buộc.".to_string()));
    }
    if !valid_plan_code(&code) {
        return Err(ApiError::BadRequest(
            "Mã gói chỉ gồm chữ in hoa, số và underscore.".to_string(),
        ));
    }

    let mut tx = public_tx(&state).await?;
    let row: PlanRow = sqlx::query_as(
        "INSERT INTO subscription_plans (name, code, price_monthly, max_users, max_warehouses, \
             max_vehicles, features_json, id, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, gen_random_uuid(), now()) \
         RETURNING id, name, code, price_monthly::float8, max_users, max_warehouses, \
                   max_vehicles, features_json, is_active, 0::int8",
    )
    .bind(name)
    .bind(&code)
    .bind(body.price_monthly.unwrap_or(0.0).max(0.0))
    .bind(body.max_users.unwrap_or(10).clamp(1, 100_000))
    .bind(body.max_warehouses.unwrap_or(3).clamp(1, 10_000))
    .bind(body.max_vehicles.unwrap_or(10).clamp(1, 10_000))
    .bind(body.features_json.as_deref().unwrap_or("{}"))
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| match &error {
        sqlx::Error::Database(database) if database.code().as_deref() == Some("23505") => {
            ApiError::Conflict(format!("Mã gói {code} đã tồn tại."))
        }
        _ => ApiError::Database(error),
    })?;

    tx.commit().await?;
    Ok(Json(plan_json(&row)))
}

async fn update_plan(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    Json(body): Json<PlanBody>,
) -> Result<Json<Value>, ApiError> {
    require_super_admin(&user)?;

    let name = body.name.trim();
    let code = body.code.trim().to_ascii_uppercase();
    if name.is_empty() || !valid_plan_code(&code) {
        return Err(ApiError::BadRequest(
            "Tên và mã gói là bắt buộc; mã chỉ gồm chữ in hoa, số, underscore.".to_string(),
        ));
    }

    let mut tx = public_tx(&state).await?;
    let row: Option<PlanRow> = sqlx::query_as(&format!(
        "UPDATE subscription_plans p SET name = $2, code = $3, price_monthly = $4, \
           max_users = $5, max_warehouses = $6, max_vehicles = $7, features_json = $8 \
         WHERE p.id = $1 RETURNING {PLAN_SELECT}"
    ))
    .bind(&id)
    .bind(name)
    .bind(&code)
    .bind(body.price_monthly.unwrap_or(0.0).max(0.0))
    .bind(body.max_users.unwrap_or(10).clamp(1, 100_000))
    .bind(body.max_warehouses.unwrap_or(3).clamp(1, 10_000))
    .bind(body.max_vehicles.unwrap_or(10).clamp(1, 10_000))
    .bind(body.features_json.as_deref().unwrap_or("{}"))
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| match &error {
        sqlx::Error::Database(database) if database.code().as_deref() == Some("23505") => {
            ApiError::Conflict(format!("Mã gói {code} đã bị dùng."))
        }
        _ => ApiError::Database(error),
    })?;

    let row = row.ok_or(ApiError::NotFound)?;
    tx.commit().await?;
    Ok(Json(plan_json(&row)))
}

async fn remove_plan(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    require_super_admin(&user)?;
    let mut tx = public_tx(&state).await?;

    // Gói còn tenant đang dùng thì không xoá: tenant mất gói sẽ mất giới hạn.
    let in_use: i64 = sqlx::query_scalar(
        r#"SELECT count(*) FROM "Tenant" WHERE plan_id = $1 AND deleted_at IS NULL"#,
    )
    .bind(&id)
    .fetch_one(&mut *tx)
    .await?;
    if in_use > 0 {
        return Err(ApiError::Conflict(format!(
            "Còn {in_use} tenant dùng gói này, không xoá được."
        )));
    }

    sqlx::query("DELETE FROM subscription_plans WHERE id = $1")
        .bind(&id)
        .execute(&mut *tx)
        .await?;

    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

/// `(id, invoice_number, tenant_id, tenant_name, total_amount, status,
/// issued_at, due_at, paid_at)`.
#[allow(clippy::type_complexity)]
type PlatformInvoiceRow = (
    String,
    String,
    String,
    Option<String>,
    f64,
    String,
    DbTime,
    Option<DbTime>,
    Option<DbTime>,
);

fn platform_invoice_json(row: &PlatformInvoiceRow) -> Value {
    json!({
        "id": row.0,
        "invoiceNumber": row.1,
        "tenantId": row.2,
        "tenantName": row.3,
        "amount": row.4,
        "totalAmount": row.4,
        "status": row.5,
        "issuedAt": iso(row.6),
        "dueDate": opt_iso(row.7),
        "paidAt": opt_iso(row.8),
    })
}

/// `GET /admin/billing/invoices` — Nest `listInvoices` trả **mảng trần** full row
/// (không `select`, không phân trang).
async fn list_platform_invoices(
    State(state): State<AppState>,
    user: AuthUser,
    Query(_query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    require_admin_or(&user, Permission::BillingRead)?;
    let mut tx = public_tx(&state).await?;

    // Nest đọc hoá đơn ở nhánh platform (không set `app.tenant_id`), nên
    // `invoice_line_items` bật RLS trả **mảng rỗng** và `client` là `null`.
    // Ở đây giữ đúng hành vi đó: `items` luôn `[]` khi không có tenant GUC.
    let rows: Vec<(String, Value, Value)> = sqlx::query_as(
        r#"SELECT i.id, to_jsonb(i) AS invoice,
                  COALESCE((SELECT to_jsonb(t) FROM public."Tenant" t
                             WHERE t.id = i.tenant_id), 'null'::jsonb) AS tenant
           FROM invoices i
           WHERE i.deleted_at IS NULL
           ORDER BY i.issued_at DESC, i.id DESC"#,
    )
    .fetch_all(&mut *tx)
    .await?;

    let items: Vec<Value> = rows
        .into_iter()
        .map(|(_, invoice, tenant)| {
            let mut value = crate::routes::support::camelize(invoice);
            if let Some(object) = value.as_object_mut() {
                object.insert("items".to_string(), Value::Array(Vec::new()));
                object.insert("tenant".to_string(), camelize(tenant));
                object.insert("client".to_string(), Value::Null);
            }
            value
        })
        .collect();

    Ok(Json(Value::Array(items)))
}

#[derive(Debug, Deserialize)]
struct CreateInvoiceBody {
    #[serde(rename = "tenantId")]
    tenant_id: String,
    #[serde(rename = "totalAmount", default)]
    total_amount: f64,
    #[serde(default)]
    status: Option<String>,
}

async fn create_platform_invoice(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreateInvoiceBody>,
) -> Result<Json<Value>, ApiError> {
    require_super_admin(&user)?;
    if !body.total_amount.is_finite() || body.total_amount <= 0.0 {
        return Err(ApiError::BadRequest(
            "totalAmount phải lớn hơn 0.".to_string(),
        ));
    }
    let status = body.status.as_deref().unwrap_or("PENDING");
    if !matches!(status, "PENDING" | "PAID" | "VOID" | "OVERDUE") {
        return Err(ApiError::BadRequest(
            "Trạng thái hoá đơn không hợp lệ.".to_string(),
        ));
    }

    let mut tx = public_tx(&state).await?;

    let exists: Option<String> =
        sqlx::query_scalar(r#"SELECT id FROM "Tenant" WHERE id = $1 AND deleted_at IS NULL"#)
            .bind(body.tenant_id.trim())
            .fetch_optional(&mut *tx)
            .await?;
    if exists.is_none() {
        return Err(ApiError::NotFound);
    }

    // Số hoá đơn theo tenant; lấy max để không trùng khi có hoá đơn bị xoá.
    let seq: i64 = sqlx::query_scalar(
        "SELECT COALESCE(max(substring(invoice_number from 5)::bigint), 0) + 1 \
         FROM invoices WHERE tenant_id = $1 AND invoice_number ~ '^INV-[0-9]+$'",
    )
    .bind(body.tenant_id.trim())
    .fetch_one(&mut *tx)
    .await?;
    let number = format!("INV-{seq:06}");

    let row: PlatformInvoiceRow = sqlx::query_as(
        "INSERT INTO invoices (tenant_id, invoice_number, total_amount, status, id, updated_at) \
         VALUES ($1, $2, $3, $4, gen_random_uuid(), now()) \
         RETURNING id, invoice_number, tenant_id, \
                   (SELECT name FROM \"Tenant\" WHERE id = $1), total_amount::float8, \
                   status, issued_at, due_at, paid_at",
    )
    .bind(body.tenant_id.trim())
    .bind(&number)
    .bind(body.total_amount)
    .bind(status)
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| match &error {
        sqlx::Error::Database(database) if database.code().as_deref() == Some("23505") => {
            ApiError::Conflict("Số hoá đơn bị trùng, thử lại.".to_string())
        }
        _ => ApiError::Database(error),
    })?;

    tx.commit().await?;
    Ok(Json(platform_invoice_json(&row)))
}

#[derive(Debug, Deserialize)]
struct PaymentBody {
    #[serde(rename = "invoiceId")]
    invoice_id: String,
    amount: f64,
    #[serde(default)]
    method: Option<String>,
}

async fn record_platform_payment(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<PaymentBody>,
) -> Result<Json<Value>, ApiError> {
    require_super_admin(&user)?;
    if !body.amount.is_finite() || body.amount <= 0.0 {
        return Err(ApiError::BadRequest("amount phải lớn hơn 0.".to_string()));
    }

    let mut tx = public_tx(&state).await?;

    let invoice: Option<(String, f64, String)> = sqlx::query_as(
        "SELECT tenant_id, total_amount::float8, status FROM invoices \
         WHERE id = $1 AND deleted_at IS NULL LIMIT 1",
    )
    .bind(&body.invoice_id)
    .fetch_optional(&mut *tx)
    .await?;
    let (tenant_id, total, status) = invoice.ok_or(ApiError::NotFound)?;
    if matches!(status.as_str(), "PAID" | "VOID") {
        return Err(ApiError::Conflict(format!("Hoá đơn đã {status}.")));
    }

    let method = body
        .method
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("BANK_TRANSFER");

    let payment: (String, f64, String, String, DbTime) = sqlx::query_as(
        "INSERT INTO payment_transactions (tenant_id, invoice_id, amount, method, status, id, updated_at) \
         VALUES ($1, $2, $3, $4, 'COMPLETED', gen_random_uuid(), now()) \
         RETURNING id, amount::float8, method, status, created_at",
    )
    .bind(&tenant_id)
    .bind(&body.invoice_id)
    .bind(body.amount)
    .bind(method)
    .fetch_one(&mut *tx)
    .await?;

    if body.amount + 0.01 >= total {
        sqlx::query("UPDATE invoices SET status = 'PAID', paid_at = now(), updated_at = now() WHERE id = $1")
            .bind(&body.invoice_id)
            .execute(&mut *tx)
            .await?;
    }

    tx.commit().await?;
    Ok(Json(json!({
        "ok": true,
        "id": payment.0,
        "amount": payment.1,
        "method": payment.2,
        "status": payment.3,
        "createdAt": iso(payment.4),
    })))
}

// ---------------------------------------------------------------------------
// Dashboard + audit
// ---------------------------------------------------------------------------

/// `GET /admin/dashboard/stats` — shape đúng `admin-dashboard.controller.ts`:
/// `mrr`, `totalMrr`, `activeTenants`, `totalTenants`, `totalUsers`, `apiCalls`,
/// `alerts`, `growthData`, `revenueData`.
async fn dashboard_stats(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<Value>, ApiError> {
    require_admin_or(&user, Permission::BillingRead)?;
    let mut tx = public_tx(&state).await?;

    let (total_tenants, active_tenants, pending_tenants): (i64, i64, i64) = sqlx::query_as(
        r#"SELECT count(*), count(*) FILTER (WHERE status = 'ACTIVE'),
                  count(*) FILTER (WHERE status = 'PENDING')
           FROM "Tenant" WHERE deleted_at IS NULL"#,
    )
    .fetch_one(&mut *tx)
    .await?;

    // `usersCount` của Nest đếm `tenant_users` xuyên tenant (không có RLS trên
    // bảng platform? — đọc qua platform path).
    let total_users: i64 = sqlx::query_scalar("SELECT count(*) FROM tenant_users")
        .fetch_one(&mut *tx)
        .await
        .unwrap_or(0);

    let plans: Vec<(f64, i64)> = sqlx::query_as(
        r#"SELECT COALESCE(p.price_monthly, 0)::float8,
                  count(t.id) FILTER (WHERE t.status = 'ACTIVE' AND t.deleted_at IS NULL)::int8
           FROM subscription_plans p
           LEFT JOIN "Tenant" t ON t.plan_id = p.id
           GROUP BY p.id"#,
    )
    .fetch_all(&mut *tx)
    .await
    .unwrap_or_default();

    let total_mrr: f64 = plans
        .iter()
        .map(|(price, count)| price * *count as f64)
        .sum();

    // `growthData`/`revenueData`: 6 tháng gần nhất. Nest lấy `endOfMonth` =
    // ngày cuối của tháng `now - i` rồi đếm tenant ACTIVE tạo trước mốc đó.
    // Tính bằng generate_series để Postgres tự lo phần lùi tháng (không tự
    // cộng trừ ngày ở Rust — tháng 31/30 ngày sẽ lệch).
    let months: Vec<(String, i64, f64)> = sqlx::query_as(
        r#"WITH months AS (
             SELECT (date_trunc('month', now())
                     - make_interval(months => i)) AS month_start
             FROM generate_series(5, 0, -1) AS i
           )
           SELECT to_char(m.month_start, 'Mon') AS label,
                  (SELECT count(*) FROM "Tenant" t
                    WHERE t.status = 'ACTIVE'
                      AND t.created_at < m.month_start + interval '1 month')::int8,
                  (SELECT COALESCE(sum(p.price_monthly), 0)::float8
                     FROM "Tenant" t JOIN subscription_plans p ON p.id = t.plan_id
                    WHERE t.status = 'ACTIVE'
                      AND t.created_at < m.month_start + interval '1 month')
           FROM months m
           ORDER BY m.month_start"#,
    )
    .fetch_all(&mut *tx)
    .await?;

    let growth: Vec<Value> = months
        .iter()
        .map(|(label, count, _)| json!({ "month": label, "tenants": count }))
        .collect();
    let revenue: Vec<Value> = months
        .iter()
        .map(|(label, _, amount)| json!({ "month": label, "amount": amount }))
        .collect();

    Ok(Json(json!({
        "mrr": total_mrr,
        "totalMrr": total_mrr,
        "activeTenants": active_tenants,
        "totalTenants": total_tenants,
        "totalUsers": total_users,
        "apiCalls": 0,
        "alerts": pending_tenants,
        "growthData": growth,
        "revenueData": revenue,
    })))
}

/// `(id, actor_id, actor_email, action, resource_type, resource_id, ip_address,
/// created_at, tenant_id, old_values, new_values)`.
#[allow(clippy::type_complexity)]
type AuditRow = (
    String,
    Option<String>,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    DbTime,
    Option<String>,
    Option<String>,
    Option<String>,
);

fn audit_json(row: &AuditRow) -> Value {
    json!({
        "id": row.0,
        "actorId": row.1,
        "actorEmail": row.2,
        "action": row.3,
        "resourceType": row.4,
        "resourceId": row.5,
        "ipAddress": row.6,
        "createdAt": iso(row.7),
        // Nest `systemAuditLog.findMany` không `select` → trả đủ cột.
        "tenantId": row.8,
        "oldValues": row.9,
        "newValues": row.10,
    })
}

/// `GET /admin/audit-logs` — Nest `systemAuditLog.findMany` xuyên tenant, có
/// phân trang `{data, meta}`.
async fn list_audit_logs(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    require_admin_or(&user, Permission::AuditLogsRead)?;
    let mut tx = public_tx(&state).await?;

    // Nest `take = Number(limit || 20)` không clamp — clamp 200 lệch khi
    // system_audit_logs > 200.
    let limit = query.limit.max(1);
    let offset = (query.page.max(1) - 1) * limit;

    let rows: Vec<AuditRow> = sqlx::query_as(
        "SELECT id, actor_id, actor_email, action, resource_type, resource_id, \
                ip_address, created_at, tenant_id, old_values, new_values \
         FROM system_audit_logs \
         WHERE ($1 = '' OR action = $1) AND ($2 = '' OR actor_email ILIKE '%' || $2 || '%') \
         ORDER BY created_at DESC, id DESC LIMIT $3 OFFSET $4",
    )
    .bind(query.action.trim())
    .bind(query.actor_email.trim())
    .bind(limit)
    .bind(offset)
    .fetch_all(&mut *tx)
    .await?;

    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM system_audit_logs \
         WHERE ($1 = '' OR action = $1) AND ($2 = '' OR actor_email ILIKE '%' || $2 || '%')",
    )
    .bind(query.action.trim())
    .bind(query.actor_email.trim())
    .fetch_one(&mut *tx)
    .await?;

    let items: Vec<Value> = rows.iter().map(audit_json).collect();
    // `meta` dùng limit không clamp cho khớp Nest.
    Ok(Json(json!({
        "data": items,
        "meta": {
            "total": total,
            "page": query.page.max(1),
            "limit": limit,
            "totalPages": if total == 0 { 0 } else { (total + limit - 1) / limit },
        },
    })))
}

/// `GET /admin/audit-logs/actions`.
async fn audit_actions(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<Value>, ApiError> {
    require_admin_or(&user, Permission::AuditLogsRead)?;
    let mut tx = public_tx(&state).await?;

    let rows: Vec<(String,)> =
        sqlx::query_as("SELECT DISTINCT action FROM system_audit_logs ORDER BY action")
            .fetch_all(&mut *tx)
            .await?;

    Ok(Json(Value::Array(
        rows.into_iter()
            .map(|(action,)| Value::String(action))
            .collect(),
    )))
}

async fn dashboard_logistics(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<Value>, ApiError> {
    require_admin_or(&user, Permission::BillingRead)?;
    let mut tx = public_tx(&state).await?;

    // Nest `runAsPlatform` đếm xuyên tenant trên `orders`/`trips`/`vehicles`/
    // `drivers`/`inventory`. Đọc ở `public` là đúng (dữ liệu multi-tenant nằm ở
    // đó trong mô hình schema-per-tenant hiện tại).
    let (total_orders,): (i64,) = sqlx::query_as("SELECT count(*) FROM orders")
        .fetch_one(&mut *tx)
        .await?;
    let (active_shipments,): (i64,) = sqlx::query_as(
        "SELECT count(*) FROM orders WHERE status IN ('IN_TRANSIT','OUT_FOR_DELIVERY','PENDING_PICKUP')",
    )
    .fetch_one(&mut *tx)
    .await?;
    let (in_transit,): (i64,) = sqlx::query_as(
        "SELECT count(*) FROM orders WHERE status IN ('IN_TRANSIT','OUT_FOR_DELIVERY')",
    )
    .fetch_one(&mut *tx)
    .await?;
    let (delivered_today,): (i64,) = sqlx::query_as(
        "SELECT count(*) FROM orders WHERE status = 'DELIVERED' \
           AND updated_at >= date_trunc('day', now())",
    )
    .fetch_one(&mut *tx)
    .await?;
    let (delayed_shipments,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM trips WHERE status = 'CANCELLED'")
            .fetch_one(&mut *tx)
            .await?;
    let (active_vehicles,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM vehicles WHERE status IN ('AVAILABLE','IN_USE')")
            .fetch_one(&mut *tx)
            .await?;
    let (active_drivers,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM drivers WHERE status = 'AVAILABLE'")
            .fetch_one(&mut *tx)
            .await?;
    let (inventory_alerts,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM inventory WHERE quantity_on_hand < 10")
            .fetch_one(&mut *tx)
            .await?;

    Ok(Json(json!({
        "totalOrders": total_orders,
        "activeShipments": active_shipments,
        "inTransit": in_transit,
        "deliveredToday": delivered_today,
        "delayedShipments": delayed_shipments,
        "activeVehicles": active_vehicles,
        "activeDrivers": active_drivers,
        "inventoryAlerts": inventory_alerts,
        "avgOptimization": "—",
        "onTimeDelivery": "—",
        "predictedShipments": [],
    })))
}

#[derive(Debug, Deserialize)]
struct ApiKeyQuery {
    #[serde(rename = "tenantId", default)]
    tenant_id: String,
}

async fn list_api_keys(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<ApiKeyQuery>,
) -> Result<Json<Value>, ApiError> {
    let tenant_id = target_tenant(&user, &query)?;

    let mut tx = public_tx(&state).await?;
    let rows: Vec<ApiKeyRow> = sqlx::query_as(
        "SELECT id, name, scopes, created_at, revoked_at FROM tenant_api_keys \
         WHERE tenant_id = $1 AND deleted_at IS NULL ORDER BY created_at DESC",
    )
    .bind(&tenant_id)
    .fetch_all(&mut *tx)
    .await?;

    Ok(Json(Value::Array(rows.iter().map(api_key_json).collect())))
}

#[derive(Debug, Deserialize)]
struct CreateApiKeyBody {
    #[serde(rename = "tenantId", default)]
    tenant_id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    scopes: Vec<String>,
}

async fn create_api_key(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreateApiKeyBody>,
) -> Result<Json<Value>, ApiError> {
    let query = ApiKeyQuery {
        tenant_id: body.tenant_id.clone(),
    };
    let tenant_id = target_tenant(&user, &query)?;

    let mut tx = public_tx(&state).await?;
    let exists: Option<String> =
        sqlx::query_scalar(r#"SELECT id FROM "Tenant" WHERE id = $1 AND deleted_at IS NULL"#)
            .bind(&tenant_id)
            .fetch_optional(&mut *tx)
            .await?;
    if exists.is_none() {
        return Err(ApiError::NotFound);
    }

    // 32 byte ngẫu nhiên hoặc hơn; DB chỉ giữ SHA-256 để tra cứu bằng index.
    let raw = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let mut hasher = Sha256::new();
    hasher.update(raw.as_bytes());
    let key_hash = format!("{:x}", hasher.finalize());

    let row: (String, Option<String>, Vec<String>, DbTime) = sqlx::query_as(
        "INSERT INTO tenant_api_keys (tenant_id, key_hash, name, scopes, id, updated_at) \
         VALUES ($1, $2, $3, $4, gen_random_uuid(), now()) RETURNING id, name, scopes, created_at",
    )
    .bind(&tenant_id)
    .bind(&key_hash)
    .bind(
        body.name
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty()),
    )
    .bind(&body.scopes)
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;

    // Secret trả đúng một lần; kèm id thật để UI thu hồi ngay.
    Ok(Json(json!({
        "key": raw,
        "id": row.0,
        "name": row.1,
        "scopes": row.2,
        "createdAt": iso(row.3),
    })))
}

async fn revoke_api_key(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let query = ApiKeyQuery::default();
    let tenant_id = target_tenant(&user, &query)?;

    let mut tx = public_tx(&state).await?;
    // Lọc tenant để không thu hồi hộ khoá của tenant khác.
    let row: Option<(String,)> = sqlx::query_scalar(
        "UPDATE tenant_api_keys SET revoked_at = now(), updated_at = now() \
         WHERE id = $1 AND tenant_id = $2 AND revoked_at IS NULL RETURNING id",
    )
    .bind(&id)
    .bind(&tenant_id)
    .fetch_optional(&mut *tx)
    .await?;

    if row.is_none() {
        return Err(ApiError::NotFound);
    }
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

/// Query mặc định cho route không nhận query (DELETE).
impl Default for ApiKeyQuery {
    fn default() -> Self {
        Self {
            tenant_id: String::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// API key (của tenant)
// ---------------------------------------------------------------------------

/// `(id, name, scopes, created_at, revoked_at)`.
type ApiKeyRow = (String, Option<String>, Vec<String>, DbTime, Option<DbTime>);

/// List trả shape rút gọn như Nest: `prefix` + `isActive`, không lộ hash.
fn api_key_json(row: &ApiKeyRow) -> Value {
    json!({
        "id": row.0,
        "name": row.1,
        "prefix": row.0.chars().take(8).collect::<String>(),
        "createdAt": iso(row.3),
        "isActive": row.4.is_none(),
    })
}

/// Tenant của người gọi. Token tenant lấy từ claims; super admin **phải**
/// truyền `?tenantId=` vì token platform không có tenant.
fn target_tenant(user: &AuthUser, query: &ApiKeyQuery) -> Result<String, ApiError> {
    let claim_tenant = user.0.tenant_id.trim();
    if !claim_tenant.is_empty() {
        user.require(Permission::ApiKeysManage)?;
        return Ok(claim_tenant.to_string());
    }

    require_super_admin(user)?;
    let tenant = query.tenant_id.trim();
    if tenant.is_empty() {
        return Err(ApiError::BadRequest(
            "Super admin cần truyền tenantId.".to_string(),
        ));
    }
    Ok(tenant.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn admin(role: &str) -> AuthUser {
        AuthUser(domain::Claims {
            sub: "u1".into(),
            email: "a@b.c".into(),
            role: role.into(),
            tenant_id: String::new(),
            tenant_slug: String::new(),
            schema_name: "public".into(),
            roles: vec![role.into()],
            permissions: Vec::new(),
            iat: 0,
            exp: 0,
        })
    }

    #[test]
    fn only_super_admin_reaches_platform_routes() {
        assert!(require_super_admin(&admin("SUPER_ADMIN")).is_ok());
        // TENANT_ADMIN có `tenants:manage` nhưng không phải super admin.
        assert!(require_super_admin(&admin("TENANT_ADMIN")).is_err());
        assert!(require_super_admin(&admin("TENANT_USER")).is_err());
    }

    #[test]
    fn slug_validation_blocks_injection() {
        assert!(validate_slug("demo-logistics").is_ok());
        assert!(validate_slug("demo_logistics_vn").is_ok());
        assert!(validate_slug("Demo").is_err());
        assert!(validate_slug("demo\"; DROP SCHEMA public; --").is_err());
        assert!(validate_slug("").is_err());
    }

    #[test]
    fn schema_name_is_safe_postgres_identifier() {
        assert_eq!(slug_to_schema("demo-logistics"), "demo_logistics");
        assert_eq!(slug_to_schema("demo_logistics_vn"), "demo_logistics_vn");
        // Slug bắt đầu bằng số sẽ sinh schema không hợp lệ; thêm tiền tố.
        assert_eq!(slug_to_schema("1tenant"), "t1tenant");
    }

    #[test]
    fn plan_code_must_be_upper_snake() {
        assert!(valid_plan_code("OPS"));
        assert!(valid_plan_code("PRO_2026"));
        assert!(!valid_plan_code("ops"));
        assert!(!valid_plan_code("OPS-1"));
        assert!(!valid_plan_code(""));
    }

    #[test]
    fn tenant_status_set_matches_schema() {
        for status in ["PENDING", "ACTIVE", "SUSPENDED", "INACTIVE"] {
            assert!(valid_tenant_status(status));
        }
        assert!(!valid_tenant_status("DELETED"));
    }
}
