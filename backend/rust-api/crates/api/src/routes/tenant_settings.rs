//! IAM tenant (phần cấu hình + báo cáo): settings, feature flags, audit log,
//! dashboard, báo cáo vận hành, billing đọc.
//!
//! Số liệu lấy trực tiếp từ bảng nghiệp vụ; thiếu dữ liệu trả 0 hoặc mảng rỗng,
//! không sinh số giả. Shape bám đúng controller Nest mà portal đang đọc.
//!
//! `POST /tenant/billing/payment-intent` gọi Stripe nên **chưa port**, trả 501
//! qua contract router — cần Stripe key và SDK, nằm ngoài phạm vi B4.

use axum::{
    extract::{Path, Query, State},
    routing::{get, patch, post},
    Json, Router,
};
use domain::Permission;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlx::Postgres;

use chrono::{Datelike, TimeZone, Utc};

use crate::{auth::AuthUser, error::ApiError, routes::support::sql_list, state::AppState};

use infra::{DbTime, TenantTx};

pub const PUBLIC_PATHS: &[&str] = &[];

pub const PROTECTED_PATHS: &[&str] = &[
    "GET /api/v1/tenant/settings",
    "PATCH /api/v1/tenant/settings",
    "GET /api/v1/tenant/feature-flags",
    "POST /api/v1/tenant/feature-flags",
    "PATCH /api/v1/tenant/feature-flags/{id}",
    "DELETE /api/v1/tenant/feature-flags/{id}",
    "POST /api/v1/tenant/feature-flags/bulk",
    "GET /api/v1/tenant/feature-flags/check/{key}",
    "GET /api/v1/tenant/audit-logs",
    "GET /api/v1/tenant/audit-logs/actions",
    "GET /api/v1/tenant/dashboard/stats",
    "GET /api/v1/tenant/reports/summary",
    "GET /api/v1/tenant/reports/on-time",
    "GET /api/v1/tenant/reports/costs",
    "GET /api/v1/tenant/reports/fleet",
    "GET /api/v1/tenant/billing/plan",
    "GET /api/v1/tenant/billing/invoices",
    "POST /api/v1/tenant/billing/payments",
];

pub fn public_router() -> Router<AppState> {
    Router::new()
}

pub fn protected_router() -> Router<AppState> {
    Router::new()
        .route("/tenant/settings", get(get_settings).patch(update_settings))
        .route("/tenant/feature-flags", get(list_flags).post(create_flag))
        .route(
            "/tenant/feature-flags/{id}",
            patch(update_flag).delete(remove_flag),
        )
        .route("/tenant/feature-flags/bulk", post(bulk_flags))
        .route("/tenant/feature-flags/check/{key}", get(check_flag))
        .route("/tenant/audit-logs", get(list_audit_logs))
        .route("/tenant/audit-logs/actions", get(audit_actions))
        .route("/tenant/dashboard/stats", get(dashboard_stats))
        .route("/tenant/reports/summary", get(report_summary))
        .route("/tenant/reports/on-time", get(report_on_time))
        .route("/tenant/reports/costs", get(report_costs))
        .route("/tenant/reports/fleet", get(report_fleet))
        .route("/tenant/billing/plan", get(billing_plan))
        .route("/tenant/billing/invoices", get(billing_invoices))
        .route("/tenant/billing/payments", post(record_payment))
}

async fn guard(
    tx: &TenantTx,
) -> Result<tokio::sync::MutexGuard<'_, Option<sqlx::Transaction<'static, Postgres>>>, ApiError> {
    Ok(tx.0.lock().await)
}

#[derive(Debug, Deserialize)]
struct Query0 {
    #[serde(default)]
    period: String,
    // Nest đọc `@Query("groupBy")`; thiếu `rename` thì serde tìm `group_by` và
    // tham số `?groupBy=vehicle` rơi mất ⇒ mọi request âm thầm gom theo kho.
    #[serde(default, rename = "groupBy", alias = "group_by")]
    group_by: String,
    #[serde(default)]
    action: String,
    #[serde(default, rename = "actorEmail", alias = "actor_email")]
    actor_email: String,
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

/// `period=YYYY-MM` → (nhãn, start, end, số ngày), theo UTC như Nest.
fn resolve_period(period: &str) -> Result<(String, DbTime, DbTime, i64), ApiError> {
    let now = DbTime::now();
    let raw = period.trim();

    let (year, month) = if raw.is_empty() {
        (now.inner().year(), now.inner().month())
    } else {
        let bytes = raw.as_bytes();
        let format_ok = raw.len() == 7
            && bytes[4] == b'-'
            && bytes[..4].iter().all(u8::is_ascii_digit)
            && bytes[5..].iter().all(u8::is_ascii_digit);
        if !format_ok {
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

    let start = Utc
        .with_ymd_and_hms(year, month, 1, 0, 0, 0)
        .single()
        .ok_or_else(|| ApiError::BadRequest("period không hợp lệ".to_string()))?;
    let (next_year, next_month) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    let end = Utc
        .with_ymd_and_hms(next_year, next_month, 1, 0, 0, 0)
        .single()
        .ok_or_else(|| ApiError::BadRequest("period không hợp lệ".to_string()))?;

    Ok((
        format!("{year}-{month:02}"),
        DbTime::from(start),
        DbTime::from(end),
        (end - start).num_days(),
    ))
}

fn iso(value: DbTime) -> String {
    value.to_rfc3339()
}

/// Timezone dùng khi tenant chưa cấu hình (hoặc cấu hình hỏng).
///
/// VN không có DST nên một hằng số là đủ; mọi mốc "hôm nay" phải neo theo đây,
/// không theo UTC của session Postgres.
const DEFAULT_TIMEZONE: &str = "Asia/Ho_Chi_Minh";

/// Cấu hình mặc định, khớp `DEFAULT_SETTINGS` trong Nest.
fn default_settings() -> Map<String, Value> {
    json!({
        "timezone": DEFAULT_TIMEZONE,
        "currency": "VND",
        "locale": "vi-VN",
        "address": "",
        "contactName": "",
        "contactEmail": "",
        "autoAllocateStrategy": "FEFO",
        "codCutoffHour": 17,
        "lowStockThreshold": 20,
        "notifyChannels": ["email"],
    })
    .as_object()
    .cloned()
    .unwrap_or_default()
}

/// Đọc `settings_json` và điền mặc định cho field thiếu/sai kiểu. JSON hỏng
/// cũng trả mặc định thay vì lỗi — Nest làm vậy để trang cấu hình vẫn mở được.
fn parse_settings(raw: Option<&str>) -> Map<String, Value> {
    let mut settings = default_settings();
    let Some(raw) = raw else {
        return settings;
    };
    let Ok(parsed) = serde_json::from_str::<Value>(raw) else {
        return settings;
    };
    let Some(object) = parsed.as_object() else {
        return settings;
    };

    for (key, default) in default_settings() {
        let Some(value) = object.get(&key) else {
            continue;
        };
        let same_kind = match (&default, value) {
            (Value::String(_), Value::String(_)) => true,
            (Value::Number(_), Value::Number(_)) => true,
            (Value::Array(_), Value::Array(items)) => items.iter().all(|item| item.is_string()),
            _ => false,
        };
        if same_kind {
            settings.insert(key, value.clone());
        }
    }

    settings
}

/// Timezone chỉ được chứa ký tự của tên IANA (`Asia/Ho_Chi_Minh`,
/// `Etc/GMT+7`) và dấu `UTC`. Bind tham số vốn đã chống injection, nhưng chặn
/// sớm để thông điệp lỗi rõ ràng thay vì lỗi SQL khó hiểu ở tầng driver.
fn valid_timezone(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '/' || c == '+' || c == '-')
}

/// Mốc bắt đầu "hôm nay" **theo timezone của tenant**, bind vào `$1`.
///
/// `date_trunc('day', now())` cắt ngày theo timezone của session Postgres
/// (UTC), nên từ 00:00–07:00 giờ VN nó vẫn trả ngày hôm qua ⇒ KPI "hôm nay"
/// sai suốt 7 tiếng mỗi ngày. `now() AT TIME ZONE $1` đổi sang giờ tường (không
/// kèm offset) tại tz tenant, `date_trunc` cắt ngày theo giờ tường đó, rồi
/// `AT TIME ZONE $1` lần nữa quy về `timestamptz` để so với cột lưu UTC.
const DAY_START_SQL: &str = "(date_trunc('day', now() AT TIME ZONE $1) AT TIME ZONE $1)";

/// Timezone của tenant, đã kiểm để bind được vào `DAY_START_SQL`.
///
/// Thiếu tenant/thiếu cấu hình hay giá trị rác đều rơi về mặc định thay vì
/// làm hỏng cả dashboard — người dùng vẫn cần thấy số liệu.
async fn tenant_timezone(
    tx: &mut sqlx::Transaction<'static, Postgres>,
    tenant_id: &str,
) -> Result<String, ApiError> {
    let row: Option<(Option<String>,)> =
        sqlx::query_as(r#"SELECT settings_json FROM "Tenant" WHERE id = $1 LIMIT 1"#)
            .bind(tenant_id)
            .fetch_optional(&mut **tx)
            .await?;
    let settings = parse_settings(row.and_then(|(settings_json,)| settings_json).as_deref());
    let candidate = settings
        .get("timezone")
        .and_then(Value::as_str)
        .unwrap_or(DEFAULT_TIMEZONE);

    if !valid_timezone(candidate) {
        return Ok(DEFAULT_TIMEZONE.to_string());
    }

    // Đúng bộ ký tự vẫn có thể là tên tz không tồn tại (`Asia/Ho_Chi_Minhh`);
    // Postgres sẽ ném lỗi ở **mọi** câu count. Dò một lần để rơi về mặc định
    // thay vì biến cả dashboard thành 500.
    let known: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_timezone_names WHERE name = $1)")
            .bind(candidate)
            .fetch_one(&mut **tx)
            .await?;

    Ok(if known {
        candidate.to_string()
    } else {
        DEFAULT_TIMEZONE.to_string()
    })
}

fn settings_response(
    name: &str,
    slug: &str,
    settings_json: Option<&str>,
    updated_at: DbTime,
) -> Value {
    let mut value = json!({
        "id": "tenant-settings",
        "name": name,
        "slug": slug,
        "updatedAt": iso(updated_at),
    });
    if let (Some(object), Some(settings)) =
        (value.as_object_mut(), Some(parse_settings(settings_json)))
    {
        for (key, setting) in settings {
            object.insert(key, setting);
        }
    }
    value
}

async fn get_settings(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::SettingsManage)?;

    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let row: Option<(String, String, Option<String>, DbTime)> = sqlx::query_as(
        r#"SELECT name, slug, settings_json, updated_at FROM "Tenant" WHERE id = $1 LIMIT 1"#,
    )
    .bind(&user.0.tenant_id)
    .fetch_optional(&mut **tx)
    .await?;

    let (name, slug, settings_json, updated_at) = row.ok_or(ApiError::NotFound)?;
    Ok(Json(settings_response(
        &name,
        &slug,
        settings_json.as_deref(),
        updated_at,
    )))
}

async fn update_settings(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::SettingsManage)?;
    let body = body
        .as_object()
        .cloned()
        .ok_or_else(|| ApiError::BadRequest("Body phải là JSON object.".to_string()))?;

    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let current: Option<(Option<String>,)> =
        sqlx::query_as(r#"SELECT settings_json FROM "Tenant" WHERE id = $1 LIMIT 1"#)
            .bind(&user.0.tenant_id)
            .fetch_optional(&mut **tx)
            .await?;
    let current = current.ok_or(ApiError::NotFound)?.0;

    let mut merged = parse_settings(current.as_deref());
    for (key, value) in &body {
        let acceptable = match key.as_str() {
            "timezone"
            | "currency"
            | "locale"
            | "address"
            | "contactName"
            | "contactEmail"
            | "autoAllocateStrategy" => value.is_string(),
            "codCutoffHour" | "lowStockThreshold" => value.is_number(),
            "notifyChannels" => value
                .as_array()
                .map(|items| items.iter().all(Value::is_string))
                .unwrap_or(false),
            _ => false,
        };
        if acceptable {
            merged.insert(key.clone(), value.clone());
        }
    }

    let name = body
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let settings_json = Value::Object(merged).to_string();

    let row: (String, String, Option<String>, DbTime) = sqlx::query_as(
        r#"UPDATE "Tenant" SET name = COALESCE($2, name), settings_json = $3, updated_at = now()
           WHERE id = $1 RETURNING name, slug, settings_json, updated_at"#,
    )
    .bind(&user.0.tenant_id)
    .bind(name)
    .bind(&settings_json)
    .fetch_one(&mut **tx)
    .await?;

    Ok(Json(settings_response(
        &row.0,
        &row.1,
        row.2.as_deref(),
        row.3,
    )))
}

/// `(id, key, enabled, description, created_at, updated_at)`.
type FlagRow = (String, String, bool, Option<String>, DbTime, DbTime);

fn flag_json(row: FlagRow) -> Value {
    let (id, key, enabled, description, created_at, updated_at) = row;
    json!({
        "id": id,
        "key": key,
        "enabled": enabled,
        "description": description,
        "createdAt": iso(created_at),
        "updatedAt": iso(updated_at),
        // Metadata không có cột trong DB; trả mặc định để shape ổn định như Nest.
        "metadata": { "rolloutPercentage": 100, "allowedUserIds": [], "allowedRoles": [] },
    })
}

async fn list_flags(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::FeatureFlagsManage)?;

    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let rows: Vec<FlagRow> = sqlx::query_as(
        "SELECT id, key, enabled, description, created_at, updated_at FROM feature_flags \
         WHERE tenant_id = $1 ORDER BY created_at DESC",
    )
    .bind(&user.0.tenant_id)
    .fetch_all(&mut **tx)
    .await?;

    let items: Vec<Value> = rows.into_iter().map(flag_json).collect();
    Ok(Json(Value::Array(items)))
}

async fn check_flag(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(key): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::FeatureFlagsRead)?;

    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let row: Option<(bool, Option<String>)> = sqlx::query_as(
        "SELECT enabled, description FROM feature_flags WHERE tenant_id = $1 AND key = $2 LIMIT 1",
    )
    .bind(&user.0.tenant_id)
    .bind(&key)
    .fetch_optional(&mut **tx)
    .await?;

    Ok(Json(match row {
        Some((true, description)) => {
            json!({ "enabled": true, "key": key, "description": description })
        }
        _ => json!({ "enabled": false, "key": key }),
    }))
}

#[derive(Debug, Deserialize)]
struct CreateFlagBody {
    key: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    enabled: Option<bool>,
}

fn valid_flag_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

async fn create_flag(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<CreateFlagBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::FeatureFlagsManage)?;
    if !valid_flag_key(body.key.trim()) {
        return Err(ApiError::BadRequest(
            "Key chỉ gồm chữ, số, gạch ngang hoặc gạch dưới.".to_string(),
        ));
    }

    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let exists: Option<String> =
        sqlx::query_scalar("SELECT id FROM feature_flags WHERE tenant_id = $1 AND key = $2")
            .bind(&user.0.tenant_id)
            .bind(body.key.trim())
            .fetch_optional(&mut **tx)
            .await?;
    if exists.is_some() {
        return Err(ApiError::Conflict(format!(
            "Feature flag \"{}\" đã tồn tại.",
            body.key.trim()
        )));
    }

    let row: FlagRow = sqlx::query_as(
        "INSERT INTO feature_flags (tenant_id, key, description, enabled, id, updated_at) VALUES ($1, $2, $3, $4, gen_random_uuid(), now()) \
         RETURNING id, key, enabled, description, created_at, updated_at",
    )
    .bind(&user.0.tenant_id)
    .bind(body.key.trim())
    .bind(body.description.as_deref())
    .bind(body.enabled.unwrap_or(false))
    .fetch_one(&mut **tx)
    .await?;

    Ok(Json(flag_json(row)))
}

#[derive(Debug, Deserialize)]
struct UpdateFlagBody {
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    description: Option<String>,
}

async fn update_flag(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
    Json(body): Json<UpdateFlagBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::FeatureFlagsManage)?;

    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let row: Option<FlagRow> = sqlx::query_as(
        "UPDATE feature_flags SET enabled = COALESCE($3, enabled), \
         description = COALESCE($4, description), updated_at = now() \
         WHERE id = $1 AND tenant_id = $2 \
         RETURNING id, key, enabled, description, created_at, updated_at",
    )
    .bind(&id)
    .bind(&user.0.tenant_id)
    .bind(body.enabled)
    .bind(body.description.as_deref())
    .fetch_optional(&mut **tx)
    .await?;

    Ok(Json(flag_json(row.ok_or(ApiError::NotFound)?)))
}

async fn remove_flag(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::FeatureFlagsManage)?;

    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let row: Option<FlagRow> = sqlx::query_as(
        "DELETE FROM feature_flags WHERE id = $1 AND tenant_id = $2 \
         RETURNING id, key, enabled, description, created_at, updated_at",
    )
    .bind(&id)
    .bind(&user.0.tenant_id)
    .fetch_optional(&mut **tx)
    .await?;
    row.ok_or(ApiError::NotFound)?;

    Ok(Json(json!({ "ok": true })))
}

#[derive(Debug, Deserialize)]
struct BulkFlagBody {
    #[serde(default)]
    flags: Vec<CreateFlagBody>,
}

async fn bulk_flags(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<BulkFlagBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::FeatureFlagsManage)?;
    if body.flags.len() > 100 {
        return Err(ApiError::BadRequest(
            "Tối đa 100 feature flag mỗi lần.".to_string(),
        ));
    }
    for flag in &body.flags {
        if !valid_flag_key(flag.key.trim()) {
            return Err(ApiError::BadRequest(format!(
                "Key không hợp lệ: {}",
                flag.key
            )));
        }
    }

    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let mut items = Vec::with_capacity(body.flags.len());
    for flag in body.flags {
        let row: FlagRow = sqlx::query_as(
            "INSERT INTO feature_flags (tenant_id, key, description, enabled, id, updated_at) VALUES ($1, $2, $3, $4, gen_random_uuid(), now()) \
             ON CONFLICT (tenant_id, key) DO UPDATE SET \
               description = COALESCE(EXCLUDED.description, feature_flags.description), \
               enabled = EXCLUDED.enabled, updated_at = now() \
             RETURNING id, key, enabled, description, created_at, updated_at",
        )
        .bind(&user.0.tenant_id)
        .bind(flag.key.trim())
        .bind(flag.description.as_deref())
        .bind(flag.enabled.unwrap_or(false))
        .fetch_one(&mut **tx)
        .await?;
        items.push(flag_json(row));
    }

    Ok(Json(Value::Array(items)))
}

/// `(id, actor_id, actor_email, action, resource_type, resource_id, ip_address, created_at)`.
type AuditRow = (
    String,
    String,
    String,
    String,
    String,
    Option<String>,
    String,
    DbTime,
);

fn audit_json(row: Option<&str>) -> Value {
    // `SystemAuditLog` có thêm oldValues/newValues; hiện chưa đọc vì bảng
    // audit trong schema tenant không đảm bảo có hai cột này ở mọi bản.
    match row {
        Some(raw) => serde_json::from_str(raw).unwrap_or(Value::Null),
        None => Value::Null,
    }
}

async fn list_audit_logs(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<Query0>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::AuditLogsRead)?;
    if user.0.tenant_id.trim().is_empty() {
        return Err(ApiError::Forbidden);
    }

    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    // Nest `take = Number(limit || 20)` không clamp — tựa audit platform.
    let limit = query.limit.max(1);
    let offset = (query.page.max(1) - 1) * limit;

    let rows: Vec<AuditRow> = sqlx::query_as(
        "SELECT id, actor_id, actor_email, action, resource_type, resource_id, \
                ip_address, created_at \
         FROM system_audit_logs \
         WHERE tenant_id = $1 \
           AND ($2 = '' OR action = $2) \
           AND ($3 = '' OR actor_email ILIKE '%' || $3 || '%') \
         ORDER BY created_at DESC LIMIT $4 OFFSET $5",
    )
    .bind(&user.0.tenant_id)
    .bind(query.action.trim())
    .bind(query.actor_email.trim())
    .bind(limit)
    .bind(offset)
    .fetch_all(&mut **tx)
    .await?;

    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM system_audit_logs WHERE tenant_id = $1 \
           AND ($2 = '' OR action = $2) \
           AND ($3 = '' OR actor_email ILIKE '%' || $3 || '%')",
    )
    .bind(&user.0.tenant_id)
    .bind(query.action.trim())
    .bind(query.actor_email.trim())
    .fetch_one(&mut **tx)
    .await?;

    let data: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            let (
                id,
                actor_id,
                actor_email,
                action,
                resource_type,
                resource_id,
                ip_address,
                created_at,
            ) = row;
            json!({
                "id": id,
                "actorId": actor_id,
                "actorEmail": actor_email,
                "action": action,
                "resourceType": resource_type,
                "resourceId": resource_id,
                "ipAddress": ip_address,
                "createdAt": iso(created_at),
                "oldValues": audit_json(None),
                "newValues": audit_json(None),
            })
        })
        .collect();

    Ok(Json(json!({
        "data": data,
        "meta": {
            "total": total,
            "page": query.page.max(1),
            "limit": limit,
            "totalPages": if total == 0 { 0 } else { (total + limit - 1) / limit },
        },
    })))
}

async fn audit_actions(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::AuditLogsRead)?;
    if user.0.tenant_id.trim().is_empty() {
        return Err(ApiError::Forbidden);
    }

    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    // Nest `distinctActions` chạy raw SQL **không** lọc `tenant_id`, nên trả
    // hành động của mọi tenant. Giữ đúng hành vi đó.
    let rows: Vec<(String,)> =
        sqlx::query_as("SELECT DISTINCT action FROM system_audit_logs ORDER BY action")
            .fetch_all(&mut **tx)
            .await?;

    Ok(Json(Value::Array(
        rows.into_iter()
            .map(|(action,)| Value::String(action))
            .collect(),
    )))
}

/// Đếm một nhóm cho dashboard. Danh sách trạng thái viết thẳng trong SQL:
/// bind chuỗi vào `= ANY($1)` sai kiểu (tham số là `text[]`, không phải `text`).
async fn count(tx: &mut sqlx::Transaction<'static, Postgres>, sql: &str) -> Result<i64, ApiError> {
    Ok(sqlx::query_scalar::<_, i64>(sql)
        .fetch_one(&mut **tx)
        .await?)
}

/// Như `count` nhưng bind timezone tenant vào `$1` — dùng cho câu có
/// `DAY_START_SQL`.
async fn count_tz(
    tx: &mut sqlx::Transaction<'static, Postgres>,
    sql: &str,
    timezone: &str,
) -> Result<i64, ApiError> {
    Ok(sqlx::query_scalar::<_, i64>(sql)
        .bind(timezone)
        .fetch_one(&mut **tx)
        .await?)
}

/// Trạng thái xe được tính là "đang hoạt động" trong dashboard.
///
/// Bảng `vehicles` chỉ có `AVAILABLE|IN_USE|MAINTENANCE`; **không** có `ACTIVE`.
/// Nest (và bản Rust cũ) lọc `status = 'ACTIVE'` nên con số luôn bằng 0. Danh
/// sách đặt ở đây để test và SQL dùng cùng một nguồn.
const ACTIVE_VEHICLE_STATUSES: &[&str] = &["AVAILABLE", "IN_USE"];

/// Trạng thái wave đang mở. `wave_picking` chỉ có `ALLOCATING|READY` (wave tạo ở
/// `ALLOCATING`, cấp phát xong đổi `READY` — xem `tenant_wms_ops.rs`), **không**
/// có `ALLOCATED`/`PICKING`. Đặt ở đây để test và SQL dùng cùng một nguồn.
const ACTIVE_WAVE_STATUSES: &[&str] = &["ALLOCATING", "READY"];

async fn dashboard_stats(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TenantDashboardRead)?;

    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    // Mọi mốc "hôm nay" neo theo timezone tenant, không theo UTC của session.
    let timezone = tenant_timezone(tx, &user.0.tenant_id).await?;

    let total_orders = count(tx, "SELECT count(*) FROM orders WHERE deleted_at IS NULL").await?;

    let open_orders = count(
        tx,
        r#"SELECT count(*) FROM orders WHERE deleted_at IS NULL AND status IN
           ('NEW','UNASSIGNED','PENDING_PICKUP','PICKING','PACKED','IN_TRANSIT','OUT_FOR_DELIVERY')"#,
    )
    .await?;
    let orders_today = count_tz(
        tx,
        &format!("SELECT count(*) FROM orders WHERE created_at >= {DAY_START_SQL} AND deleted_at IS NULL"),
        &timezone,
    )
    .await?;
    let delivered_today = count_tz(
        tx,
        &format!(
            r#"SELECT count(*) FROM orders WHERE status = 'DELIVERED'
           AND updated_at >= {DAY_START_SQL} AND deleted_at IS NULL"#
        ),
        &timezone,
    )
    .await?;
    let active_trips = count(
        tx,
        r#"SELECT count(*) FROM trips WHERE status IN ('DISPATCHED','IN_PROGRESS')"#,
    )
    .await?;
    let unassigned = count(
        tx,
        r#"SELECT count(*) FROM orders WHERE deleted_at IS NULL AND status IN ('NEW','UNASSIGNED')"#,
    )
    .await?;
    // "Đang hoạt động" của xe = AVAILABLE hoặc IN_USE. `vehicles` **không** có
    // trạng thái `ACTIVE` (chỉ `AVAILABLE|IN_USE|MAINTENANCE`, xem
    // `valid_vehicle_status` ở `tenant_fleet.rs`); Nest lọc `status = 'ACTIVE'`
    // nên luôn trả 0 và dashboard hiện "0/150 xe hoạt động". Đây là lỗi nghiệp
    // vụ của Nest, Rust cố ý trả số đúng — harness parity đánh dấu route này đã
    // biết lệch (xem `NEST_DEFECTS` trong `scripts/rust/parity.mjs`).
    let active_vehicles = count(
        tx,
        &format!(
            "SELECT count(*) FROM vehicles WHERE status IN ({}) AND deleted_at IS NULL",
            sql_list(ACTIVE_VEHICLE_STATUSES)
        ),
    )
    .await?;
    let total_vehicles =
        count(tx, "SELECT count(*) FROM vehicles WHERE deleted_at IS NULL").await?;
    // `wave_picking` chỉ có `ALLOCATING|READY` (`tenant_wms_ops.rs`: wave tạo ở
    // `ALLOCATING`, cấp phát xong đổi `READY`). Lọc `ALLOCATED`/`PICKING` — hai
    // trạng thái không tồn tại — khiến bộ lọc trông như đang đếm thêm nhóm
    // nhưng thực tế không bao giờ khớp; bỏ đi để SQL nói đúng sự thật.
    let active_waves = count(
        tx,
        &format!(
            "SELECT count(*) FROM wave_picking WHERE status IN ({})",
            sql_list(ACTIVE_WAVE_STATUSES)
        ),
    )
    .await?;
    let sos_open = count(
        tx,
        r#"SELECT count(*) FROM sos_alerts WHERE status <> 'RESOLVED'"#,
    )
    .await?;
    let returns_open = count(
        tx,
        r#"SELECT count(*) FROM return_requests
           WHERE status NOT IN ('REFUNDED','REJECTED','CLOSED')"#,
    )
    .await?;
    let product_count = count(tx, "SELECT count(*) FROM products WHERE deleted_at IS NULL").await?;
    let in_stock = count(
        tx,
        "SELECT count(DISTINCT product_id) FROM inventory WHERE quantity_on_hand > 0",
    )
    .await?;
    let delivered_total = count(
        tx,
        "SELECT count(*) FROM orders WHERE status = 'DELIVERED' AND deleted_at IS NULL",
    )
    .await?;
    let late_orders = count(
        tx,
        r#"SELECT count(*) FROM orders WHERE status = 'DELIVERED'
           AND actual_delivery_time IS NOT NULL AND estimated_delivery_date IS NOT NULL
           AND actual_delivery_time > estimated_delivery_date AND deleted_at IS NULL"#,
    )
    .await?;

    // "COD đang chờ" = tiền **phải thu** còn giữ, không phải tiền **đã nộp**.
    //
    // Nest cộng `amount_remitted` (tiền đã nộp) cho các phiếu PENDING/SUBMITTED/
    // DISPUTED, nên phiếu chưa nộp (amount_remitted = 0) đóng góp 0 dù tài xế
    // đang giữ tiền, còn phiếu đã nộp lại bị tính là "đang chờ" ⇒ con số ngược
    // nghĩa. Đúng phải là `total_cod_collected - total_expenses_deducted` của các
    // phiếu **chưa** chốt (APPROVED/SETTLED). Lỗi của Nest; parity bỏ field này
    // (`NEST_FIELD_DEFECTS`).
    let cod_pending: f64 = sqlx::query_scalar(
        r#"SELECT COALESCE(sum(total_cod_collected - total_expenses_deducted), 0)::float8
           FROM cod_remittances
           WHERE status NOT IN ('APPROVED','SETTLED','RECONCILED')"#,
    )
    .fetch_one(&mut **tx)
    .await?;

    let revenue_month: f64 = sqlx::query_scalar(
        r#"SELECT COALESCE(sum(total_amount), 0)::float8 FROM invoices
           WHERE status NOT IN ('PAID','VOID') AND deleted_at IS NULL"#,
    )
    .fetch_one(&mut **tx)
    .await?;

    // Nest lọc chi phí **trong ngày** (`createdAt >= startOfDay`), không phải
    // trong tháng; `revenueMonth` mới là tổng hoá đơn chưa PAID/VOID. Tên
    // `costMonth` giữ nguyên để không phá consumer, nhưng mốc ngày phải theo
    // timezone tenant như các KPI "hôm nay" khác (Nest dùng `setHours`, tức giờ
    // của process — Rust chọn tz tenant cho nhất quán).
    let cost_month: f64 = sqlx::query_scalar(&format!(
        "SELECT COALESCE(sum(amount), 0)::float8 FROM driver_expenses \
         WHERE created_at >= {DAY_START_SQL}"
    ))
    .bind(&timezone)
    .fetch_one(&mut **tx)
    .await?;

    let fleet_utilization = if total_vehicles > 0 {
        ((active_vehicles as f64 / total_vehicles as f64) * 100.0).round() as i64
    } else {
        0
    };
    let on_time_rate = if delivered_total > 0 {
        (((delivered_total - late_orders) as f64 / delivered_total as f64) * 1000.0).round() / 10.0
    } else {
        0.0
    };
    let avg_optimization = if delivered_total > 0 {
        format!(
            "{}%",
            ((delivered_total as f64 / total_orders.max(1) as f64) * 100.0).round() as i64
        )
    } else {
        "—".to_string()
    };

    Ok(Json(json!({
        "openOrders": open_orders,
        "ordersToday": orders_today,
        "deliveredToday": delivered_today,
        "lateOrders": late_orders,
        "inventoryAccuracy": 0,
        "outOfStockSkus": (product_count - in_stock).max(0),
        "activeWaves": active_waves,
        "activeTrips": active_trips,
        "unassignedOrders": unassigned,
        "codPending": cod_pending,
        "fleetUtilization": fleet_utilization,
        "onTimeRate": on_time_rate,
        "sosOpen": sos_open,
        "returnsOpen": returns_open,
        "revenueMonth": revenue_month,
        "costMonth": cost_month,
        // Field cũ, giữ để không phá consumer khác.
        // Nest: `totalDeliveries` = **tổng đơn** (không phải số đã giao), và
        // `avgOptimization` = tỉ lệ đã giao / tổng đơn.
        "totalDeliveries": total_orders,
        "activeVehicles": active_vehicles,
        "delayedTrips": late_orders,
        "avgOptimization": avg_optimization,
    })))
}

async fn report_summary(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<Query0>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TenantDashboardRead)?;
    let (period, start, end, _) = resolve_period(&query.period)?;

    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let (total, delivered, late): (i64, i64, i64) = sqlx::query_as(
        r#"SELECT count(*),
                  count(*) FILTER (WHERE status = 'DELIVERED'),
                  count(*) FILTER (WHERE status = 'DELIVERED'
                     AND actual_delivery_time IS NOT NULL
                     AND estimated_delivery_date IS NOT NULL
                     AND actual_delivery_time > estimated_delivery_date)
           FROM orders WHERE created_at >= $1 AND created_at < $2 AND deleted_at IS NULL"#,
    )
    .bind(start)
    .bind(end)
    .fetch_one(&mut **tx)
    .await?;

    let revenue: f64 = sqlx::query_scalar(
        "SELECT COALESCE(sum(shipping_fee), 0)::float8 FROM orders \
         WHERE created_at >= $1 AND created_at < $2 AND deleted_at IS NULL",
    )
    .bind(start)
    .bind(end)
    .fetch_one(&mut **tx)
    .await
    .unwrap_or(0.0);

    let cost: f64 = sqlx::query_scalar(
        "SELECT COALESCE(sum(amount), 0)::float8 FROM driver_expenses \
         WHERE created_at >= $1 AND created_at < $2",
    )
    .bind(start)
    .bind(end)
    .fetch_one(&mut **tx)
    .await
    .unwrap_or(0.0);

    // "COD đang chờ" = tiền **phải thu** còn giữ, không phải tiền **đã nộp**.
    //
    // Nest cộng `amount_remitted` (tiền đã nộp) cho các phiếu PENDING/SUBMITTED/
    // DISPUTED, nên phiếu chưa nộp (amount_remitted = 0) đóng góp 0 dù tài xế
    // đang giữ tiền, còn phiếu đã nộp lại bị tính là "đang chờ" ⇒ con số ngược
    // nghĩa. Đúng phải là `total_cod_collected - total_expenses_deducted` của các
    // phiếu **chưa** chốt (APPROVED/SETTLED). Lỗi của Nest; parity bỏ field này
    // (`NEST_FIELD_DEFECTS`).
    let cod_pending: f64 = sqlx::query_scalar(
        r#"SELECT COALESCE(sum(total_cod_collected - total_expenses_deducted), 0)::float8
           FROM cod_remittances
           WHERE status NOT IN ('APPROVED','SETTLED','RECONCILED')"#,
    )
    .fetch_one(&mut **tx)
    .await
    .unwrap_or(0.0);

    let (total_vehicles, in_use): (i64, i64) = sqlx::query_as(
        r#"SELECT count(*), count(*) FILTER (WHERE status = 'IN_USE')
           FROM vehicles WHERE deleted_at IS NULL"#,
    )
    .fetch_one(&mut **tx)
    .await?;

    let on_time = delivered - late;
    let fleet_utilization = if total_vehicles > 0 {
        ((in_use as f64 / total_vehicles as f64) * 1000.0).round() / 10.0
    } else {
        0.0
    };
    let on_time_rate = if delivered > 0 {
        ((on_time as f64 / delivered as f64) * 1000.0).round() / 10.0
    } else {
        0.0
    };

    Ok(Json(json!({
        "period": period,
        "orders": { "total": total, "delivered": delivered, "late": late, "onTime": on_time },
        "revenue": revenue,
        "cost": cost,
        "profit": revenue - cost,
        "codPending": cod_pending,
        "fleetUtilization": fleet_utilization,
        "onTimeRate": on_time_rate,
    })))
}

/// Gom `(order_id, vehicle_id, late)` của nhóm `groupBy=vehicle` thành các dòng
/// `(vehicle_id, late, count)`.
///
/// Tách khỏi SQL để test được: `deliveries` không unique trên `order_id`, và
/// Nest (`TenantReportsController.onTime`) gom **theo đơn** — một đơn đi qua hai
/// xe được tính ở cả hai nhóm (tổng nhóm có thể > số đơn, đúng ý đồ), còn đơn
/// không chuyến nào có xe mới rơi vào nhóm "Chưa gán xe".
fn bucket_vehicle_rows(
    pairs: Vec<(String, Option<String>, bool)>,
) -> Vec<(Option<String>, bool, i64)> {
    let mut per_order: std::collections::BTreeMap<
        String,
        (bool, std::collections::BTreeSet<String>),
    > = std::collections::BTreeMap::new();
    for (order_id, vehicle_id, late) in pairs {
        let entry = per_order
            .entry(order_id)
            .or_insert((late, Default::default()));
        // Mọi dòng của cùng một đơn mang cùng cờ `late` (cùng hai cột thời gian),
        // gán lại chỉ để kết quả không phụ thuộc thứ tự dòng trả về.
        entry.0 = late;
        if let Some(vehicle_id) = vehicle_id {
            entry.1.insert(vehicle_id);
        }
    }

    let mut rows: Vec<(Option<String>, bool, i64)> = Vec::new();
    for (_, (late, vehicles)) in per_order {
        if vehicles.is_empty() {
            rows.push((None, late, 1));
        } else {
            for vehicle_id in vehicles {
                rows.push((Some(vehicle_id), late, 1));
            }
        }
    }
    rows
}

async fn report_on_time(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<Query0>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TenantDashboardRead)?;
    let (period, start, end, _) = resolve_period(&query.period)?;
    let group = match query.group_by.as_str() {
        "driver" => "driver",
        "vehicle" => "vehicle",
        _ => "warehouse",
    };

    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let rows: Vec<(Option<String>, bool, i64)> = if group == "driver" {
        sqlx::query_as(
            r#"SELECT o.driver_id,
                      (o.actual_delivery_time IS NOT NULL AND o.estimated_delivery_date IS NOT NULL
                       AND o.actual_delivery_time > o.estimated_delivery_date) AS late,
                      count(*)::int8
               FROM orders o
               WHERE o.status = 'DELIVERED' AND o.created_at >= $1 AND o.created_at < $2
                 AND o.deleted_at IS NULL
               GROUP BY 1, 2"#,
        )
        .bind(start)
        .bind(end)
        .fetch_all(&mut **tx)
        .await?
    } else if group == "vehicle" {
        // `deliveries` không unique trên `order_id`: đơn giao lại ở hai chuyến có
        // hai bản ghi, nên `count(*)` trên JOIN thường đếm đơn đó hai lần (tổng
        // nhóm > số đơn). Ở đây lấy cặp (đơn, xe) **distinct** rồi gom theo đơn
        // trong Rust: mỗi đơn vào nhóm xe của mọi chuyến nó đi qua, và chỉ vào
        // "Chưa gán xe" khi **không** chuyến nào có xe — đúng `onTime()` của Nest.
        //
        // `LEFT JOIN` là bắt buộc: đơn `DELIVERED` không có bản ghi `deliveries`
        // (hoặc chuyến chưa gán xe) vẫn phải xuất hiện, trước đây bị loại hẳn.
        let pairs: Vec<(String, Option<String>, bool)> = sqlx::query_as(
            r#"SELECT DISTINCT o.id, t.vehicle_id,
                      (o.actual_delivery_time IS NOT NULL AND o.estimated_delivery_date IS NOT NULL
                       AND o.actual_delivery_time > o.estimated_delivery_date) AS late
               FROM orders o
               LEFT JOIN deliveries d ON d.order_id = o.id
               LEFT JOIN trips t ON t.id = d.trip_id
               WHERE o.status = 'DELIVERED' AND o.created_at >= $1 AND o.created_at < $2
                 AND o.deleted_at IS NULL"#,
        )
        .bind(start)
        .bind(end)
        .fetch_all(&mut **tx)
        .await?;

        bucket_vehicle_rows(pairs)
    } else {
        // Schema không có đường order → warehouse; gom một nhóm như Nest.
        let (total, late): (i64, i64) = sqlx::query_as(
            r#"SELECT count(*),
                      count(*) FILTER (WHERE actual_delivery_time IS NOT NULL
                        AND estimated_delivery_date IS NOT NULL
                        AND actual_delivery_time > estimated_delivery_date)
               FROM orders WHERE status = 'DELIVERED'
                 AND created_at >= $1 AND created_at < $2 AND deleted_at IS NULL"#,
        )
        .bind(start)
        .bind(end)
        .fetch_one(&mut **tx)
        .await?;
        vec![
            (Some("all".to_string()), false, total - late),
            (Some("all".to_string()), true, late),
        ]
    };

    // Tên hiển thị: tra bảng tương ứng để FE không phải tự map id.
    let mut buckets: std::collections::BTreeMap<String, (String, i64, i64)> =
        std::collections::BTreeMap::new();

    for (id, late, value) in rows {
        let key = id.unwrap_or_else(|| "unassigned".to_string());
        let name = match group {
            "driver" => {
                if key == "unassigned" {
                    "Chưa gán tài xế".to_string()
                } else {
                    sqlx::query_scalar::<_, String>(
                        "SELECT u.full_name FROM drivers d JOIN tenant_users u ON u.id = d.user_id \
                         WHERE d.id = $1 LIMIT 1",
                    )
                    .bind(&key)
                    .fetch_optional(&mut **tx)
                    .await?
                    .unwrap_or_else(|| key.clone())
                }
            }
            "vehicle" => {
                if key == "unassigned" {
                    "Chưa gán xe".to_string()
                } else {
                    sqlx::query_scalar::<_, String>(
                        "SELECT plate_number FROM vehicles WHERE id = $1 LIMIT 1",
                    )
                    .bind(&key)
                    .fetch_optional(&mut **tx)
                    .await?
                    .unwrap_or_else(|| key.clone())
                }
            }
            _ => "Tất cả kho".to_string(),
        };

        let entry = buckets.entry(key).or_insert((name, 0, 0));
        if late {
            entry.2 += value;
        } else {
            entry.1 += value;
        }
    }

    let mut groups: Vec<Value> = buckets
        .into_iter()
        .map(|(id, (name, on_time, late))| {
            let total = on_time + late;
            let rate = if total > 0 {
                ((on_time as f64 / total as f64) * 1000.0).round() / 10.0
            } else {
                0.0
            };
            json!({ "id": id, "name": name, "onTime": on_time, "late": late, "total": total, "rate": rate })
        })
        .collect();
    groups.sort_by_key(|value| {
        std::cmp::Reverse(value.get("total").and_then(Value::as_i64).unwrap_or(0))
    });

    Ok(Json(
        json!({ "period": period, "groupBy": group, "groups": groups }),
    ))
}

async fn report_costs(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<Query0>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TenantDashboardRead)?;
    let (period, start, end, _) = resolve_period(&query.period)?;

    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let rows: Vec<(String, f64)> = sqlx::query_as(
        "SELECT upper(category), COALESCE(sum(amount), 0)::float8 FROM driver_expenses \
         WHERE created_at >= $1 AND created_at < $2 GROUP BY upper(category)",
    )
    .bind(start)
    .bind(end)
    .fetch_all(&mut **tx)
    .await?;

    let allowed = [
        "FUEL",
        "TOLL",
        "PARKING",
        "MAINTENANCE",
        "ALLOWANCE",
        "OTHER",
    ];
    let mut totals: std::collections::BTreeMap<&str, f64> =
        allowed.iter().map(|category| (*category, 0.0)).collect();
    let mut total = 0.0;

    for (category, amount) in rows {
        let key = allowed
            .iter()
            .find(|allowed| **allowed == category)
            .copied()
            .unwrap_or("OTHER");
        *totals.entry(key).or_insert(0.0) += amount;
        total += amount;
    }

    Ok(Json(json!({
        "period": period,
        "total": total,
        "byCategory": allowed
            .iter()
            .map(|category| json!({
                "category": category,
                "amount": totals.get(category).copied().unwrap_or(0.0),
            }))
            .collect::<Vec<_>>(),
    })))
}

/// `(id, vehicle_id, actual_distance_km, estimated_distance_km, created_at)`.
type TripRow = (String, Option<String>, Option<f64>, Option<f64>, DbTime);

/// `(id, name, code, price_monthly, max_users, max_warehouses, max_vehicles,
/// features_json, is_active)`.
type PlanRow = (String, String, String, f64, i32, i32, i32, String, bool);

/// `(id, invoice_number, client_name, total_amount, issued_at, due_at, status)`.
type InvoiceRow = (
    String,
    String,
    Option<String>,
    f64,
    DbTime,
    Option<DbTime>,
    String,
);

async fn report_fleet(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Query(query): Query<Query0>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TenantDashboardRead)?;
    let (period, start, end, days) = resolve_period(&query.period)?;

    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let vehicles: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT id, plate_number, \"type\" FROM vehicles WHERE deleted_at IS NULL ORDER BY plate_number",
    )
    .fetch_all(&mut **tx)
    .await?;

    let trips: Vec<TripRow> = sqlx::query_as(
        "SELECT id, vehicle_id, actual_distance_km::float8, estimated_distance_km::float8, created_at \
         FROM trips WHERE created_at >= $1 AND created_at < $2",
    )
    .bind(start)
    .bind(end)
    .fetch_all(&mut **tx)
    .await?;

    let expenses: Vec<(Option<String>, f64, String)> = sqlx::query_as(
        "SELECT trip_id, COALESCE(amount, 0)::float8, upper(category) FROM driver_expenses \
         WHERE created_at >= $1 AND created_at < $2",
    )
    .bind(start)
    .bind(end)
    .fetch_all(&mut **tx)
    .await?;

    let deliveries: Vec<(String, f64)> = sqlx::query_as(
        r#"SELECT d.trip_id, COALESCE(sum(o.shipping_fee + o.cod_amount), 0)::float8
           FROM deliveries d JOIN orders o ON o.id = d.order_id
           WHERE d.created_at >= $1 AND d.created_at < $2 GROUP BY d.trip_id"#,
    )
    .bind(start)
    .bind(end)
    .fetch_all(&mut **tx)
    .await?;

    struct Bucket {
        trips: i64,
        distance_km: f64,
        fuel_cost: f64,
        maintenance_cost: f64,
        revenue: f64,
        days: std::collections::HashSet<String>,
    }

    let mut per_vehicle: std::collections::BTreeMap<String, Bucket> =
        std::collections::BTreeMap::new();
    let mut trip_vehicle: std::collections::BTreeMap<String, String> =
        std::collections::BTreeMap::new();

    for (id, vehicle_id, actual, estimated, created_at) in &trips {
        if let Some(vehicle_id) = vehicle_id {
            trip_vehicle.insert(id.clone(), vehicle_id.clone());
            let bucket = per_vehicle
                .entry(vehicle_id.clone())
                .or_insert_with(|| Bucket {
                    trips: 0,
                    distance_km: 0.0,
                    fuel_cost: 0.0,
                    maintenance_cost: 0.0,
                    revenue: 0.0,
                    days: std::collections::HashSet::new(),
                });
            bucket.trips += 1;
            bucket.distance_km += actual.or(*estimated).unwrap_or(0.0);
            bucket
                .days
                .insert(created_at.format("%Y-%m-%d").to_string());
        }
    }

    for (trip_id, amount, category) in &expenses {
        let Some(vehicle_id) = trip_id.as_ref().and_then(|id| trip_vehicle.get(id)) else {
            continue;
        };
        let bucket = per_vehicle
            .entry(vehicle_id.clone())
            .or_insert_with(|| Bucket {
                trips: 0,
                distance_km: 0.0,
                fuel_cost: 0.0,
                maintenance_cost: 0.0,
                revenue: 0.0,
                days: std::collections::HashSet::new(),
            });
        if category == "FUEL" {
            bucket.fuel_cost += amount;
        } else if category == "MAINTENANCE" {
            bucket.maintenance_cost += amount;
        }
    }

    for (trip_id, revenue) in &deliveries {
        let Some(vehicle_id) = trip_vehicle.get(trip_id) else {
            continue;
        };
        per_vehicle
            .entry(vehicle_id.clone())
            .or_insert_with(|| Bucket {
                trips: 0,
                distance_km: 0.0,
                fuel_cost: 0.0,
                maintenance_cost: 0.0,
                revenue: 0.0,
                days: std::collections::HashSet::new(),
            })
            .revenue += revenue;
    }

    let by_vehicle: Vec<Value> = vehicles
        .into_iter()
        .map(|(id, plate, vehicle_type)| {
            let bucket = per_vehicle.get(&id);
            let days_with_trip = bucket.map(|bucket| bucket.days.len()).unwrap_or(0) as i64;
            let rate = if days > 0 {
                ((days_with_trip as f64 / days as f64) * 1000.0).round() / 10.0
            } else {
                0.0
            };
            json!({
                "id": id,
                "plate": plate,
                "type": vehicle_type,
                "trips": bucket.map(|bucket| bucket.trips).unwrap_or(0),
                "distanceKm": bucket.map(|bucket| bucket.distance_km).unwrap_or(0.0),
                "fuelCost": bucket.map(|bucket| bucket.fuel_cost).unwrap_or(0.0),
                "maintenanceCost": bucket.map(|bucket| bucket.maintenance_cost).unwrap_or(0.0),
                "revenue": bucket.map(|bucket| bucket.revenue).unwrap_or(0.0),
                "utilizableDays": days,
                "downtimeDays": 0,
                "rate": rate,
            })
        })
        .collect();

    Ok(Json(json!({ "period": period, "byVehicle": by_vehicle })))
}

async fn billing_plan(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::BillingRead)?;

    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let plan: Option<PlanRow> = sqlx::query_as(
        r#"SELECT p.id, p.name, p.code, p.price_monthly::float8, p.max_users,
                  p.max_warehouses, p.max_vehicles, p.features_json, p.is_active
           FROM "Tenant" t JOIN subscription_plans p ON p.id = t.plan_id
           WHERE t.id = $1 LIMIT 1"#,
    )
    .bind(&user.0.tenant_id)
    .fetch_optional(&mut **tx)
    .await?;

    Ok(Json(json!({
        "plan": plan.map(|(id, name, code, price, max_users, max_warehouses, max_vehicles, features, is_active)| json!({
            "id": id,
            "name": name,
            "code": code,
            "priceMonthly": price,
            "maxUsers": max_users,
            "maxWarehouses": max_warehouses,
            "maxVehicles": max_vehicles,
            "featuresJson": features,
            "isActive": is_active,
        })),
    })))
}

async fn billing_invoices(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::BillingRead)?;
    if user.0.tenant_id.trim().is_empty() {
        return Err(ApiError::NotFound);
    }

    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let plan_name: Option<String> = sqlx::query_scalar(
        r#"SELECT p.name FROM "Tenant" t JOIN subscription_plans p ON p.id = t.plan_id
           WHERE t.id = $1 LIMIT 1"#,
    )
    .bind(&user.0.tenant_id)
    .fetch_optional(&mut **tx)
    .await?;

    let rows: Vec<InvoiceRow> =
        sqlx::query_as(
            "SELECT i.id, i.invoice_number, c.name, i.total_amount::float8, i.issued_at, i.due_at, i.status \
             FROM invoices i LEFT JOIN clients c ON c.id = i.client_id \
             WHERE i.tenant_id = $1 AND i.deleted_at IS NULL ORDER BY i.issued_at DESC",
        )
        .bind(&user.0.tenant_id)
        .fetch_all(&mut **tx)
        .await?;

    let items: Vec<Value> = rows
        .into_iter()
        .map(
            |(id, number, client_name, amount, issued_at, due_at, status)| {
                json!({
                    "id": id,
                    "invoiceNumber": number,
                    "planName": plan_name,
                    "clientName": client_name,
                    "amount": amount,
                    "issuedAt": iso(issued_at),
                    "dueDate": due_at.map(iso),
                    "status": status,
                })
            },
        )
        .collect();

    Ok(Json(Value::Array(items)))
}

#[derive(Debug, Deserialize)]
struct PaymentBody {
    #[serde(rename = "invoiceId")]
    invoice_id: String,
    amount: f64,
    method: String,
    #[serde(rename = "transactionId", default)]
    transaction_id: Option<String>,
}

async fn record_payment(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<PaymentBody>,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::BillingRead)?;
    if body.invoice_id.trim().is_empty() || body.method.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "invoiceId và method là bắt buộc.".to_string(),
        ));
    }
    if !body.amount.is_finite() || body.amount <= 0.0 {
        return Err(ApiError::BadRequest("amount phải lớn hơn 0.".to_string()));
    }

    let mut guard = guard(&tx).await?;
    let tx = guard
        .as_mut()
        .ok_or_else(|| ApiError::Internal("thiếu transaction tenant".to_string()))?;

    let invoice: Option<(f64, i64)> = sqlx::query_as(
        "SELECT total_amount::float8, count(*)::int8 FROM invoices \
         WHERE id = $1 AND tenant_id = $2 AND deleted_at IS NULL GROUP BY total_amount",
    )
    .bind(&body.invoice_id)
    .bind(&user.0.tenant_id)
    .fetch_optional(&mut **tx)
    .await?;
    let (total_amount, _) = invoice.ok_or(ApiError::NotFound)?;

    let row: (String, String, String, f64, String, Option<String>, DbTime) = sqlx::query_as(
        "INSERT INTO payment_transactions (tenant_id, invoice_id, amount, method, transaction_id, status, id, updated_at) \
         VALUES ($1, $2, $3, $4, $5, 'INITIATED', gen_random_uuid(), now()) \
         RETURNING id, tenant_id, invoice_id, amount::float8, method, transaction_id, created_at",
    )
    .bind(&user.0.tenant_id)
    .bind(&body.invoice_id)
    .bind(body.amount)
    .bind(body.method.trim())
    .bind(body.transaction_id.as_deref())
    .fetch_one(&mut **tx)
    .await?;

    // Tất toán theo **tổng các giao dịch** đã nhận, không phải riêng lần này.
    //
    // So riêng lần trả với tổng hoá đơn (như Nest) khiến khách trả nhiều đợt nhỏ
    // không bao giờ tất toán, và `revenueMonth` (lọc `NOT IN ('PAID','VOID')`)
    // tiếp tục cộng hoá đơn đã trả hết. Đồng thời chặn trả vượt phần còn nợ.
    let paid_so_far: f64 = sqlx::query_scalar(
        "SELECT COALESCE(sum(amount), 0)::float8 FROM payment_transactions \
         WHERE invoice_id = $1 AND status NOT IN ('FAILED','CANCELLED')",
    )
    .bind(&body.invoice_id)
    .fetch_one(&mut **tx)
    .await?;

    if body.amount + paid_so_far > total_amount + 0.01 {
        return Err(ApiError::BadRequest(format!(
            "Số tiền vượt phần còn nợ ({} ₫).",
            (total_amount - paid_so_far).max(0.0)
        )));
    }

    if paid_so_far + 0.01 >= total_amount {
        sqlx::query("UPDATE invoices SET status = 'PAID', paid_at = now(), updated_at = now() WHERE id = $1")
            .bind(&body.invoice_id)
            .execute(&mut **tx)
            .await?;
    }

    Ok(Json(json!({
        "id": row.0,
        "tenantId": row.1,
        "invoiceId": row.2,
        "amount": row.3,
        "method": row.4,
        "transactionId": row.5,
        "status": "INITIATED",
        "createdAt": iso(row.6),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[allow(unused_imports)]
    use chrono::{DateTime, Utc};

    #[test]
    fn default_settings_match_nest() {
        let settings = default_settings();
        assert_eq!(
            settings.get("timezone").and_then(Value::as_str),
            Some("Asia/Ho_Chi_Minh")
        );
        assert_eq!(
            settings.get("currency").and_then(Value::as_str),
            Some("VND")
        );
        assert_eq!(
            settings.get("codCutoffHour").and_then(Value::as_i64),
            Some(17)
        );
        assert_eq!(
            settings.get("lowStockThreshold").and_then(Value::as_i64),
            Some(20)
        );
    }

    #[test]
    fn broken_settings_json_falls_back_to_defaults() {
        let settings = parse_settings(Some("{not json"));
        assert_eq!(
            settings.get("locale").and_then(Value::as_str),
            Some("vi-VN")
        );
    }

    #[test]
    fn settings_of_wrong_type_are_ignored() {
        let settings = parse_settings(Some(r#"{"currency":42,"notifyChannels":["sms",7]}"#));
        assert_eq!(
            settings.get("currency").and_then(Value::as_str),
            Some("VND")
        );
        // Mảng có phần tử không phải chuỗi bị bỏ toàn bộ.
        assert_eq!(
            settings
                .get("notifyChannels")
                .and_then(Value::as_array)
                .map(Vec::len),
            Some(1)
        );
    }

    #[test]
    fn settings_response_has_flat_shape_portal_reads() {
        let value = settings_response(
            "Demo",
            "demo",
            None,
            DbTime::from(DateTime::from_timestamp(0, 0).expect("epoch")),
        );
        assert_eq!(
            value.get("id").and_then(Value::as_str),
            Some("tenant-settings")
        );
        assert_eq!(value.get("name").and_then(Value::as_str), Some("Demo"));
        assert_eq!(value.get("slug").and_then(Value::as_str), Some("demo"));
        assert!(value.get("timezone").is_some());
        assert!(value.get("updatedAt").is_some());
    }

    #[test]
    fn flag_key_validation_rejects_unsafe_characters() {
        assert!(valid_flag_key("new-checkout"));
        assert!(valid_flag_key("a_b1"));
        assert!(!valid_flag_key(""));
        assert!(!valid_flag_key("has space"));
        assert!(!valid_flag_key("drop';--"));
    }

    #[test]
    fn period_defaults_to_current_month() {
        let (label, start, end, days) = resolve_period("").expect("period");
        let now = DbTime::now();
        assert_eq!(
            label,
            format!("{}-{:02}", now.inner().year(), now.inner().month())
        );
        assert!(end > start);
        assert!((28..=31).contains(&days));
    }

    #[test]
    fn period_rejects_bad_format() {
        assert!(resolve_period("2026-13").is_err());
        assert!(resolve_period("2026-1").is_err());
        assert!(resolve_period("26-01").is_err());
        assert!(resolve_period("2026/01").is_err());
    }

    #[test]
    fn period_handles_december_rollover() {
        let (label, start, end, days) = resolve_period("2026-12").expect("period");
        assert_eq!(label, "2026-12");
        assert_eq!(start.format("%Y-%m-%d").to_string(), "2026-12-01");
        assert_eq!(end.format("%Y-%m-%d").to_string(), "2027-01-01");
        assert_eq!(days, 31);
    }

    /// Hồi quy: `activeVehicles` từng lọc `status = 'ACTIVE'`, giá trị **không
    /// tồn tại** trong `vehicles` (`AVAILABLE|IN_USE|MAINTENANCE`), nên dashboard
    /// luôn hiện 0/150 xe hoạt động dù dữ liệu đúng. Parity không bắt được vì
    /// Nest cũng sai y hệt; đây là điểm mù "cùng sai = khớp".
    #[test]
    fn active_vehicle_statuses_exist_and_exclude_active() {
        // Mọi trạng thái dùng trong SQL phải là trạng thái thật của `vehicles`.
        for status in ACTIVE_VEHICLE_STATUSES {
            assert!(
                crate::routes::tenant_fleet::valid_vehicle_status(status),
                "{status} không phải trạng thái hợp lệ của bảng vehicles"
            );
        }
        // `ACTIVE` không phải trạng thái xe — trấn an rằng nó không quay lại.
        assert!(!ACTIVE_VEHICLE_STATUSES.contains(&"ACTIVE"));
        assert!(!crate::routes::tenant_fleet::valid_vehicle_status("ACTIVE"));
    }

    /// `sql_status_list` chỉ dựng literal từ hằng; trích dấu nháy để không vỡ SQL
    /// nếu một ngày có trạng thái chứa `'`.
    #[test]
    fn sql_status_list_quotes_values() {
        assert_eq!(sql_list(&["AVAILABLE", "IN_USE"]), "'AVAILABLE','IN_USE'");
        assert_eq!(sql_list(&["a'b"]), "'a''b'");
    }

    /// `wave_picking` chỉ có hai trạng thái (`ALLOCATING` khi tạo, `READY` sau khi
    /// cấp phát). Hồi quy: bộ lọc từng chứa `ALLOCATED`/`PICKING` — không tồn tại
    /// nên không bao giờ khớp, chỉ gây hiểu nhầm là đang đếm thêm nhóm.
    #[test]
    fn active_wave_statuses_are_the_ones_wms_ops_writes() {
        assert_eq!(ACTIVE_WAVE_STATUSES, &["ALLOCATING", "READY"]);
        for missing in ["ALLOCATED", "PICKING", "COMPLETED", "CANCELLED"] {
            assert!(
                !ACTIVE_WAVE_STATUSES.contains(&missing),
                "{missing} không phải trạng thái wave_picking đang mở"
            );
        }
        assert_eq!(sql_list(ACTIVE_WAVE_STATUSES), "'ALLOCATING','READY'",);
    }

    /// Timezone bind vào `DAY_START_SQL` phải là tên IANA hợp lệ; giá trị rác
    /// hoặc chuỗi có ký tự lạ rơi về mặc định thay vì làm hỏng câu SQL.
    #[test]
    fn valid_timezone_accepts_iana_names_only() {
        assert!(valid_timezone("Asia/Ho_Chi_Minh"));
        assert!(valid_timezone("Etc/GMT+7"));
        assert!(valid_timezone("UTC"));
        assert!(!valid_timezone(""));
        assert!(!valid_timezone("Asia/Ho Chi Minh"));
        assert!(!valid_timezone("Asia/Ho_Chi_Minh'; DROP TABLE orders; --"));
        assert!(!valid_timezone("Asia/../etc"));
        assert!(!valid_timezone(&"a".repeat(65)));
    }

    /// Mốc "hôm nay" phải cắt ngày theo tz tenant, không theo UTC của session:
    /// `now() AT TIME ZONE $1` → `date_trunc` → `AT TIME ZONE $1` quy lại
    /// `timestamptz` để so được với cột lưu UTC.
    #[test]
    fn day_start_sql_anchors_on_tenant_timezone() {
        assert_eq!(
            DAY_START_SQL,
            "(date_trunc('day', now() AT TIME ZONE $1) AT TIME ZONE $1)"
        );
        // Timezone là **tham số** `$1`, không nhúng literal vào SQL — bind an toàn
        // và Postgres còn kiểm được tên tz.
        assert!(DAY_START_SQL.contains("now() AT TIME ZONE $1"));
        // Không phải dạng cắt ngày theo UTC của session (lỗi cũ).
        assert!(!DAY_START_SQL.contains("date_trunc('day', now())"));
    }

    /// Hồi quy `groupBy=vehicle`: đơn có hai bản ghi `deliveries` (giao lại hai
    /// chuyến cùng xe) chỉ đếm **một** lần, đơn không có chuyến vẫn vào nhóm
    /// "Chưa gán xe" thay vì biến mất, và đơn đi hai xe khác nhau được tính ở cả
    /// hai nhóm như Nest.
    #[test]
    fn vehicle_buckets_dedupe_orders_and_keep_unassigned() {
        let rows = bucket_vehicle_rows(vec![
            // Cùng đơn, cùng xe, hai chuyến → đếm 1.
            ("o1".into(), Some("v1".into()), false),
            ("o1".into(), Some("v1".into()), false),
            // Đơn không có bản ghi deliveries / chuyến chưa gán xe.
            ("o2".into(), None, true),
            // Đơn đi hai xe → có mặt ở cả hai nhóm.
            ("o3".into(), Some("v1".into()), false),
            ("o3".into(), Some("v2".into()), false),
        ]);

        let count = |rows: &[(Option<String>, bool, i64)], vehicle: Option<&str>, late: bool| {
            rows.iter()
                .filter(|(id, row_late, _)| id.as_deref() == vehicle && *row_late == late)
                .map(|(_, _, value)| *value)
                .sum::<i64>()
        };

        assert_eq!(count(&rows, Some("v1"), false), 2); // o1 + o3, không phải 3
        assert_eq!(count(&rows, Some("v2"), false), 1);
        assert_eq!(count(&rows, None, true), 1);
        assert_eq!(count(&rows, None, false), 0);
        // 3 đơn × (số xe của đơn) = 4 dòng, và không đơn nào bị mất.
        assert_eq!(rows.len(), 4);
    }

    /// `?groupBy=` (camelCase, như Nest) phải được serde đọc — từng bị rơi vì
    /// field khai `group_by` mà không có `rename`.
    #[test]
    fn query_reads_camel_case_params() {
        let query: Query0 = serde_json::from_str(r#"{"groupBy":"vehicle","actorEmail":"a@b.vn"}"#)
            .expect("query parse");
        assert_eq!(query.group_by, "vehicle");
        assert_eq!(query.actor_email, "a@b.vn");

        let snake: Query0 = serde_json::from_str(r#"{"group_by":"driver"}"#).expect("query parse");
        assert_eq!(snake.group_by, "driver");
    }
}
