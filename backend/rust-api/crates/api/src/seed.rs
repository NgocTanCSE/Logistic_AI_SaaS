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

//! Seed dữ liệu mẫu (thay bộ seed TypeScript/Prisma trước đây).
//!
//! Chạy bằng chính binary: `smartlogi-api --seed` (hoặc `--migrate` khi
//! `SEED_ON_START=true`). Không còn Node/Prisma/ts-node trên đường tạo DB.
//!
//! Nguyên tắc giữ nguyên của bản TS:
//! - **Idempotent**: DB đã có tenant thì bỏ qua, trừ `FORCE_RESEED=true`.
//! - Không hardcode mật khẩu: đọc `SEED_TENANT_PASSWORD` /
//!   `SEED_SUPER_ADMIN_PASSWORD`; thiếu thì sinh mật khẩu tạm và in một lần.
//! - Dữ liệu Việt Nam thực tế (tên, mã đơn, địa chỉ TP.HCM).
//!
//! Seed chạy dưới role `root` (migrator) nên bỏ qua RLS; bật `app.bypass_rls`
//! tường minh để không phụ thuộc việc role có phải superuser hay không.

use anyhow::{Context, Result};
use sqlx::{PgPool, Postgres, Transaction};

pub const DEMO_TENANT_ID: &str = "11111111-1111-4111-8111-111111111111";
pub const DEMO_TENANT_SLUG: &str = "demo-logistics-vn";

/// Năm geofence demo quanh TP.HCM — đa giác khép kín, **không chồng nhau** và
/// không phải các hình chữ nhật trùng lưới như bản seed cũ. Tọa độ lấy vùng
/// trung tâm Quận 1/3/10, Phú Nhuận và Quận 7 để bản đồ đội xe nhìn rõ từng
/// vùng riêng. Test `demo_geofences_are_valid_and_non_overlapping` kiểm lại
/// tính hợp lệ/không chồng lấn khi sửa dữ liệu.
const DEMO_GEOFENCES: &[(&str, &str)] = &[
    (
        "Geofence kho Quận 1",
        r#"{"type":"Polygon","coordinates":[[[106.6905,10.7780],[106.7010,10.7775],[106.7060,10.7820],[106.7045,10.7875],[106.6940,10.7880],[106.6895,10.7830],[106.6905,10.7780]]]}"#,
    ),
    (
        "Geofence kho Quận 3",
        r#"{"type":"Polygon","coordinates":[[[106.6720,10.7765],[106.6820,10.7760],[106.6865,10.7805],[106.6850,10.7860],[106.6750,10.7865],[106.6705,10.7810],[106.6720,10.7765]]]}"#,
    ),
    (
        "Geofence kho Quận 10",
        r#"{"type":"Polygon","coordinates":[[[106.6550,10.7640],[106.6650,10.7635],[106.6695,10.7680],[106.6680,10.7735],[106.6580,10.7740],[106.6535,10.7685],[106.6550,10.7640]]]}"#,
    ),
    (
        "Geofence kho Phú Nhuận",
        r#"{"type":"Polygon","coordinates":[[[106.6740,10.7905],[106.6840,10.7900],[106.6885,10.7945],[106.6870,10.8000],[106.6770,10.8005],[106.6725,10.7950],[106.6740,10.7905]]]}"#,
    ),
    (
        "Geofence kho Quận 7",
        r#"{"type":"Polygon","coordinates":[[[106.7180,10.7310],[106.7290,10.7305],[106.7345,10.7350],[106.7330,10.7415],[106.7220,10.7420],[106.7175,10.7360],[106.7180,10.7310]]]}"#,
    ),
];

/// GUC transaction-local ghim tenant demo khi seed; test đối chiếu hằng này.
pub(crate) const SEED_TENANT_CONTEXT_SQL: &str = "SELECT set_config('app.tenant_id', $1, true)";

/// Raw key demo chỉ dùng cho môi trường dev/test. Production không seed key.
fn seed_api_key(env_key: &str, label: &str) -> Option<String> {
    if std::env::var("APP_ENV").as_deref() == Ok("production") {
        println!("[seed] APP_ENV=production — bỏ qua seed {label} demo");
        return None;
    }
    if let Some(value) = env_opt(env_key) {
        return Some(value);
    }
    let generated = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    println!(
        "[seed] {env_key} chưa được đặt — dùng {label} tạm: {generated} (gửi qua X-API-Key, chỉ hiện một lần)"
    );
    Some(generated)
}

const WIPE_ORDER: &[&str] = &[
    "webhook_deliveries",
    "outbox_events",
    "file_attachments",
    "user_roles",
    "role_permissions",
    "custom_roles",
    "ai_feedbacks",
    "ai_models",
    "demand_forecasts",
    "scan_logs",
    "adjustments",
    "cycle_counts",
    "cod_remittances",
    "driver_expenses",
    "gps_tracking_logs",
    "geofences",
    "route_optimization_jobs",
    "return_inspections",
    "refunds",
    "return_items",
    "return_requests",
    "return_reasons",
    "payment_transactions",
    "invoice_line_items",
    "invoices",
    "order_tracking_events",
    "deliveries",
    "task_items",
    "tasks",
    "wave_picking",
    "pack_station_logs",
    "trip_stops",
    "trips",
    "sos_alerts",
    "client_webhooks",
    "client_api_keys",
    "client_users",
    "orders",
    "order_items",
    "clients",
    "equipment_checkout",
    "staff_shifts",
    "shipping_rates",
    "notification_templates",
    "system_audit_logs",
    "drivers",
    "vehicles",
    "inventory",
    "stock_movements",
    "bins",
    "racks",
    "zones",
    "warehouses",
    "branches",
    "products",
    "categories",
    "notifications",
    "tenant_ui_configs",
    "feature_flags",
    "tenant_settings",
    "tenant_api_keys",
    "api_usage_daily",
    "tenant_users",
    "system_admins",
    "Tenant",
    "subscription_plans",
    "system_settings",
];

fn env_opt(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn seed_password(key: &str) -> Result<String> {
    if let Some(value) = env_opt(key) {
        return Ok(value);
    }
    if std::env::var("APP_ENV").as_deref() == Ok("production") {
        anyhow::bail!("{key} is required in production");
    }

    let generated = format!(
        "{}-{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
    .chars()
    .take(18)
    .collect::<String>();
    println!("[seed] {key} chưa được đặt — dùng mật khẩu tạm: {generated} (đổi ngay)");
    Ok(generated)
}

pub async fn run(pool: &PgPool, force: bool) -> Result<()> {
    println!("[seed] bắt đầu");

    let mut tx = pool.begin().await.context("mở transaction seed")?;
    sqlx::query("SELECT set_config('app.bypass_rls', 'on', true)")
        .execute(&mut *tx)
        .await?;
    // Ghim rõ tenant demo cho mọi cột `tenant_id` dùng default
    // `app_current_tenant_id()` (mặc định cũ rơi về tenant cũ nhất trong DB).
    sqlx::query(SEED_TENANT_CONTEXT_SQL)
        .bind(DEMO_TENANT_ID)
        .execute(&mut *tx)
        .await
        .context("ghim app.tenant_id cho seed")?;

    let (tenants,): (i64,) = sqlx::query_as(r#"SELECT count(*) FROM "Tenant""#)
        .fetch_one(&mut *tx)
        .await
        .context("đếm tenant")?;

    if tenants > 0 && !force {
        println!("[seed] DB đã có dữ liệu — bỏ qua (đặt FORCE_RESEED=true để xoá và seed lại)");
        tx.commit().await?;
        return Ok(());
    }

    if force && tenants > 0 {
        println!("[seed] FORCE_RESEED=true — xoá dữ liệu cũ");
        wipe(&mut tx).await?;
    }

    let tenant_password = seed_password("SEED_TENANT_PASSWORD")?;
    let hash = tokio::task::spawn_blocking(move || bcrypt::hash(tenant_password, 10))
        .await
        .context("bcrypt task")??;

    tenant(&mut tx).await?;
    let role_ids = roles(&mut tx).await?;
    users(&mut tx, &hash, &role_ids).await?;
    warehouses(&mut tx).await?;
    catalog_inventory(&mut tx).await?;
    fleet(&mut tx).await?;
    clients_orders(&mut tx).await?;
    trips_tasks(&mut tx).await?;
    tracking_ai(&mut tx).await?;
    finance_returns(&mut tx).await?;
    advanced_fleet(&mut tx).await?;
    advanced_warehouse(&mut tx).await?;
    demo_extras(&mut tx).await?;
    system_and_tenant(&mut tx).await?;

    tx.commit().await.context("commit seed")?;
    println!("[seed] xong");
    Ok(())
}

async fn wipe(tx: &mut Transaction<'static, Postgres>) -> Result<()> {
    for table in WIPE_ORDER {
        let ident = if *table == "Tenant" {
            "\"Tenant\"".to_string()
        } else {
            table.to_string()
        };
        let sql = format!("DELETE FROM public.{ident}");
        if let Err(error) = sqlx::query(&sql).execute(&mut **tx).await {
            tracing::warn!(%table, %error, "seed: bỏ qua bảng khi xoá");
        }
    }
    Ok(())
}

async fn tenant(tx: &mut Transaction<'static, Postgres>) -> Result<()> {
    sqlx::query(
        r#"INSERT INTO "Tenant"
             ("id", "name", "slug", "db_schema_name", "status", "updated_at")
           VALUES ($1, 'Demo Logistics VN', $2, 'public', 'ACTIVE', now())
           ON CONFLICT ("id") DO UPDATE
             SET "status" = 'ACTIVE', "updated_at" = now()"#,
    )
    .bind(DEMO_TENANT_ID)
    .bind(DEMO_TENANT_SLUG)
    .execute(&mut **tx)
    .await
    .context("tạo tenant demo")?;
    println!("[seed] tenant {DEMO_TENANT_SLUG}");
    Ok(())
}

async fn roles(
    tx: &mut Transaction<'static, Postgres>,
) -> Result<std::collections::HashMap<&'static str, String>> {
    use domain::Role;

    let mut ids = std::collections::HashMap::new();
    for role in Role::ALL {
        if role == Role::SuperAdmin {
            continue;
        }
        let name = role.as_str();

        let existing: Option<String> =
            sqlx::query_scalar("SELECT id FROM custom_roles WHERE name = $1 LIMIT 1")
                .bind(name)
                .fetch_optional(&mut **tx)
                .await?;
        let id: String = match existing {
            Some(id) => {
                sqlx::query("UPDATE custom_roles SET updated_at = now() WHERE id = $1")
                    .bind(&id)
                    .execute(&mut **tx)
                    .await?;
                id
            }
            None => sqlx::query_scalar(
                r#"INSERT INTO custom_roles (id, name, is_system_default, updated_at)
                   VALUES (gen_random_uuid(), $1, true, now())
                   RETURNING id"#,
            )
            .bind(name)
            .fetch_one(&mut **tx)
            .await
            .with_context(|| format!("tạo role {name}"))?,
        };

        for permission in role.default_permissions() {
            let (resource, action) = permission.split_once(':').unwrap_or((permission, ""));
            sqlx::query(
                r#"INSERT INTO role_permissions (role_id, resource, action)
                   VALUES ($1, $2, $3)
                   ON CONFLICT (role_id, resource, action) DO NOTHING"#,
            )
            .bind(&id)
            .bind(resource)
            .bind(action)
            .execute(&mut **tx)
            .await?;
        }
        ids.insert(name, id);
    }

    println!("[seed] {} role hệ thống", ids.len());
    Ok(ids)
}

async fn users(
    tx: &mut Transaction<'static, Postgres>,
    password_hash: &str,
    role_ids: &std::collections::HashMap<&'static str, String>,
) -> Result<()> {
    // Mỗi dòng là một tài khoản demo + **danh sách** vai trò: tài khoản nhiều
    // vai trò cần thiết để thử app switcher (một lần đăng nhập, nhiều app).
    let demo: [(&str, &str, &[&str]); 9] = [
        (
            "tenant.admin@smartlogi.vn",
            "Tenant Admin",
            &["TENANT_ADMIN"],
        ),
        ("manager@warehouse.vn", "WH Manager", &["WAREHOUSE_MANAGER"]),
        ("staff@warehouse.vn", "WH Staff", &["WAREHOUSE_STAFF"]),
        (
            "dispatch@logistics.vn",
            "Log Manager",
            &["LOGISTICS_MANAGER"],
        ),
        ("driver@smartlogi.vn", "Driver User", &["DRIVER"]),
        ("client@customer.vn", "Client User", &["CUSTOMER_CLIENT"]),
        ("user@smartlogi.vn", "Basic User", &["TENANT_USER"]),
        ("accountant@smartlogi.vn", "Accountant", &["ACCOUNTANT"]),
        // Quản lý kho kiêm điều phối: đăng nhập một lần, thấy app Kho, Đóng gói
        // và Điều phối. Dùng để kiểm tra `apps[]` trong token và app switcher.
        (
            "ops.multi@smartlogi.vn",
            "Ops Multi",
            &["WAREHOUSE_MANAGER", "LOGISTICS_MANAGER"],
        ),
    ];

    for (email, full_name, role_names) in demo {
        let id: String = sqlx::query_scalar(
            r#"INSERT INTO tenant_users (id, email, password_hash, full_name, status, updated_at)
               VALUES (gen_random_uuid(), $1, $2, $3, 'ACTIVE', now())
               ON CONFLICT ("tenant_id", "email") DO UPDATE
                 SET password_hash = $2, full_name = $3, status = 'ACTIVE', updated_at = now()
               RETURNING id"#,
        )
        .bind(email)
        .bind(password_hash)
        .bind(full_name)
        .fetch_one(&mut **tx)
        .await
        .with_context(|| format!("tạo user {email}"))?;

        for role in role_names {
            let Some(role_id) = role_ids.get(role) else {
                continue;
            };
            sqlx::query(
                r#"INSERT INTO user_roles (user_id, role_id) VALUES ($1, $2)
                   ON CONFLICT (user_id, role_id) DO NOTHING"#,
            )
            .bind(&id)
            .bind(role_id)
            .execute(&mut **tx)
            .await?;
        }
    }

    sqlx::query(
        r#"INSERT INTO tenant_users (id, email, password_hash, full_name, status, updated_at)
           SELECT gen_random_uuid(),
                  'nv' || lpad(i::text, 3, '0') || '@demo.smartlogi.vn',
                  $1,
                  (ARRAY['Nguyễn','Trần','Lê','Phạm','Hoàng','Huỳnh','Vũ','Võ','Đặng','Bùi'])[1 + (i - 1) % 10]
                    || ' ' || (ARRAY['Văn','Thị','Minh','Hồng','Quang','Thanh','Ngọc','Đức'])[1 + (i - 1) % 8]
                    || ' ' || (ARRAY['An','Bình','Châu','Dũng','Giang','Hà','Hải','Hạnh','Hiếu','Hoa',
                                     'Hùng','Hương','Khang','Lan','Linh','Long','Mai','Nam','Nga','Nhung',
                                     'Phúc','Quân','Sơn','Tâm','Thảo','Thắng','Trang','Trung','Tú','Vy'])[1 + (i - 1) % 30]
                    || ' ' || i::text,
                  'ACTIVE',
                  now()
             FROM generate_series(1, 400) AS i"#,
    )
    .bind(password_hash)
    .execute(&mut **tx)
    .await
    .context("tạo 400 nhân viên")?;

    sqlx::query(
        r#"INSERT INTO user_roles (user_id, role_id)
           SELECT u.id, r.id
             FROM tenant_users u
             JOIN LATERAL (
               SELECT CASE
                 WHEN substring(u.email from 3 for 3)::int BETWEEN 1 AND 10 THEN 'TENANT_ADMIN'
                 WHEN substring(u.email from 3 for 3)::int BETWEEN 11 AND 50 THEN 'WAREHOUSE_MANAGER'
                 WHEN substring(u.email from 3 for 3)::int BETWEEN 51 AND 150 THEN 'WAREHOUSE_STAFF'
                 WHEN substring(u.email from 3 for 3)::int BETWEEN 151 AND 170 THEN 'LOGISTICS_MANAGER'
                 WHEN substring(u.email from 3 for 3)::int BETWEEN 171 AND 370 THEN 'DRIVER'
                 ELSE 'TENANT_USER'
               END AS role_name
             ) AS mapped ON true
             JOIN custom_roles r ON r.name = mapped.role_name
            WHERE u.email LIKE 'nv%@demo.smartlogi.vn'
           ON CONFLICT (user_id, role_id) DO NOTHING"#,
    )
    .execute(&mut **tx)
    .await
    .context("gán vai trò cho nhân viên")?;

    println!("[seed] 9 tài khoản demo + 400 nhân viên");
    Ok(())
}

async fn warehouses(tx: &mut Transaction<'static, Postgres>) -> Result<()> {
    sqlx::query(
        r#"INSERT INTO branches (id, type, code, name, address, lat, lng, capacity_cbm, manager_id, status, updated_at)
           SELECT gen_random_uuid(),
                  'REGIONAL_HUB',
                  'BR-0' || i,
                  'Regional Hub 0' || i || ' - TP. Hồ Chí Minh',
                  (ARRAY['12 Nguyễn Huệ, Quận 1','45 Lê Lợi, Quận 3','88 Cách Mạng Tháng 8, Quận 10',
                         '21 Phan Xích Long, Phú Nhuận','167 Nguyễn Văn Linh, Quận 7'])[i],
                  10.762622 + (i - 3) * 0.01,
                  106.660172 + (i - 3) * 0.01,
                  50000,
                  (SELECT u.id FROM tenant_users u JOIN user_roles ur ON ur.user_id = u.id
                     JOIN custom_roles r ON r.id = ur.role_id
                    WHERE r.name = 'WAREHOUSE_MANAGER' ORDER BY u.email LIMIT 1 OFFSET (i - 1)),
                  'ACTIVE',
                  now()
             FROM generate_series(1, 5) AS i"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo chi nhánh")?;

    sqlx::query(
        r#"INSERT INTO warehouses (id, name, code, address, manager_id, status, updated_at)
           SELECT gen_random_uuid(),
                  'Kho trung tâm 0' || i,
                  'WH-0' || i,
                  (ARRAY['12 Nguyễn Huệ, Quận 1','45 Lê Lợi, Quận 3','88 Cách Mạng Tháng 8, Quận 10',
                         '21 Phan Xích Long, Phú Nhuận','167 Nguyễn Văn Linh, Quận 7'])[i],
                  (SELECT u.id FROM tenant_users u JOIN user_roles ur ON ur.user_id = u.id
                     JOIN custom_roles r ON r.id = ur.role_id
                    WHERE r.name = 'WAREHOUSE_MANAGER' ORDER BY u.email LIMIT 1 OFFSET (4 + i)),
                  'ACTIVE',
                  now()
             FROM generate_series(1, 5) AS i"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo kho")?;

    sqlx::query(
        r#"INSERT INTO zones (id, warehouse_id, code, type, updated_at)
           SELECT gen_random_uuid(), w.id, w.code || '-Z' || z.ord,
                  (ARRAY['INBOUND','OUTBOUND','STORAGE_A','STORAGE_B','COLD_STORE'])[z.ord],
                  now()
             FROM warehouses w
             CROSS JOIN generate_series(1, 5) AS z(ord)"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo zone")?;

    sqlx::query(
        r#"INSERT INTO racks (id, zone_id, code, aisle, rows, levels, updated_at)
           SELECT gen_random_uuid(), z.id, z.code || '-R' || r,
                  'A' || ceil(r / 2.0)::int, 5, 4, now()
             FROM zones z
             CROSS JOIN generate_series(1, 10) AS r
            WHERE z.type LIKE 'STORAGE%'"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo rack")?;

    sqlx::query(
        r#"INSERT INTO bins (id, rack_id, warehouse_id, barcode, row_index, level_index,
                             max_weight_kg, max_volume_cbm, pos_x, pos_y, pos_z, updated_at)
           SELECT gen_random_uuid(), r.id, z.warehouse_id,
                  'BIN-' || r.code || '-' || row || '-' || level,
                  row, level, 1000, 1.5, row * 2, level * 2, 0, now()
             FROM racks r
             JOIN zones z ON z.id = r.zone_id
             CROSS JOIN generate_series(1, 5) AS row
             CROSS JOIN generate_series(1, 4) AS level"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo bin")?;

    let (bins,): (i64,) = sqlx::query_as("SELECT count(*) FROM bins")
        .fetch_one(&mut **tx)
        .await?;
    println!("[seed] 5 kho, {} bin", bins);
    Ok(())
}

async fn catalog_inventory(tx: &mut Transaction<'static, Postgres>) -> Result<()> {
    sqlx::query(
        r#"INSERT INTO categories (id, name, slug, sort_order, is_active, updated_at)
           SELECT gen_random_uuid(),
                  (ARRAY['Điện tử','Gia dụng','Thực phẩm khô','Đồ uống','Mỹ phẩm','Văn phòng phẩm',
                         'May mặc','Thể thao','Đồ chơi','Nội thất','Vật tư y tế','Phụ tùng xe',
                         'Nông sản','Hải sản','Bánh kẹo','Sữa','Cà phê','Trà','Gia vị','Bao bì'])[i],
                  (ARRAY['dien-tu','gia-dung','thuc-pham-kho','do-uong','my-pham','van-phong-pham',
                         'may-mac','the-thao','do-choi','noi-that','vat-tu-y-te','phu-tung-xe',
                         'nong-san','hai-san','banh-keo','sua','ca-phe','tra','gia-vi','bao-bi'])[i],
                  0, true, now()
             FROM generate_series(1, 20) AS i"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo danh mục")?;

    sqlx::query(
        r#"INSERT INTO products (id, sku, name, weight_kg, volume_cbm, category_id, status, updated_at)
           SELECT gen_random_uuid(),
                  'SP-' || lpad(i::text, 5, '0'),
                  (ARRAY['Máy lọc nước','Nồi cơm điện','Bột giặt','Nước mắm','Kem dưỡng da',
                         'Bút bi','Áo sơ mi','Bóng đá','Xe đồ chơi','Ghế văn phòng',
                         'Khẩu trang y tế','Má phanh','Gạo ST25','Cá hồi','Bánh quy',
                         'Sữa tươi','Cà phê rang','Trà xanh','Hạt tiêu','Thùng carton'])[1 + (i - 1) % 20]
                    || ' ' || i::text,
                  round((0.5 + (i % 40) * 0.45)::numeric, 2),
                  round((0.01 + (i % 20) * 0.09)::numeric, 2),
                  (SELECT c.id FROM categories c ORDER BY c.slug LIMIT 1 OFFSET ((i - 1) % 20)),
                  'ACTIVE',
                  now()
             FROM generate_series(1, 500) AS i"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo sản phẩm")?;

    sqlx::query(
        r#"INSERT INTO inventory (id, warehouse_id, bin_id, product_id, quantity_on_hand,
                                  quantity_allocated, status, updated_at)
           SELECT gen_random_uuid(), b.warehouse_id, b.id, p.id,
                  100 + (row_number() OVER (ORDER BY p.id, b.id))::int % 900,
                  (row_number() OVER (ORDER BY p.id, b.id))::int % 11,
                  'AVAILABLE', now()
             FROM products p
             CROSS JOIN LATERAL (
               SELECT b.id, b.warehouse_id FROM bins b ORDER BY b.barcode
                OFFSET ((abs(hashtext(p.id)) % 1970)) LIMIT 3
             ) AS b"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo tồn kho")?;

    sqlx::query(
        r#"INSERT INTO stock_movements (id, inventory_id, warehouse_id, transaction_type,
                                        quantity_change, balance_after, reference_document,
                                        actor_id, updated_at)
           SELECT gen_random_uuid(), inv.id, inv.warehouse_id,
                  (ARRAY['INBOUND','OUTBOUND','ADJUSTMENT','TRANSFER'])[1 + (i - 1) % 4],
                  (i % 101) - 50,
                  100 + (i * 7) % 800,
                  'REF-' || lpad(i::text, 6, '0'),
                  (SELECT u.id FROM tenant_users u ORDER BY u.email LIMIT 1),
                  now()
             FROM generate_series(1, 500) AS i
             JOIN LATERAL (SELECT id, warehouse_id FROM inventory ORDER BY id LIMIT 1 OFFSET (i % 400)) AS inv ON true"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo stock movement")?;

    let (products,): (i64,) = sqlx::query_as("SELECT count(*) FROM products")
        .fetch_one(&mut **tx)
        .await?;
    let (inventory,): (i64,) = sqlx::query_as("SELECT count(*) FROM inventory")
        .fetch_one(&mut **tx)
        .await?;
    println!("[seed] {products} sản phẩm, {inventory} dòng tồn");
    Ok(())
}

async fn fleet(tx: &mut Transaction<'static, Postgres>) -> Result<()> {
    sqlx::query(
        r#"INSERT INTO drivers (id, user_id, license_class, license_expiry, status, updated_at)
           SELECT gen_random_uuid(), u.id,
                  (ARRAY['B2','C','D','E'])[1 + (row_number() OVER (ORDER BY u.email)::int - 1) % 4],
                  now() + ((row_number() OVER (ORDER BY u.email))::int % 900 + 365) * interval '1 day',
                  'AVAILABLE', now()
             FROM tenant_users u
             JOIN user_roles ur ON ur.user_id = u.id
             JOIN custom_roles r ON r.id = ur.role_id
            WHERE r.name = 'DRIVER'"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo tài xế")?;

    sqlx::query(
        r#"INSERT INTO vehicles (id, plate_number, type, capacity_kg, capacity_cbm, status, updated_at)
           SELECT gen_random_uuid(),
                  lpad((10 + i % 90)::text, 2, '0') || 'A-' || lpad((10000 + i)::text, 5, '0'),
                  (ARRAY['TRUCK_LIGHT','TRUCK_MEDIUM','TRUCK_HEAVY','VAN','MOTORBIKE'])[1 + (i - 1) % 5],
                  (ARRAY[1500,5000,15000,800,150])[1 + (i - 1) % 5],
                  (ARRAY[5,15,40,3,0.5])[1 + (i - 1) % 5],
                  'AVAILABLE', now()
             FROM generate_series(1, 150) AS i"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo phương tiện")?;

    let (drivers,): (i64,) = sqlx::query_as("SELECT count(*) FROM drivers")
        .fetch_one(&mut **tx)
        .await?;
    println!("[seed] {drivers} tài xế, 150 phương tiện");
    Ok(())
}

async fn clients_orders(tx: &mut Transaction<'static, Postgres>) -> Result<()> {
    sqlx::query(
        r#"INSERT INTO clients (id, name, status, updated_at)
           SELECT gen_random_uuid(),
                  (ARRAY['Công ty TNHH An Phát','Công ty CP Thực phẩm Vina','Công ty TNHH Đại Long',
                         'Công ty CP Bách Hoá Xanh','Công ty TNHH Minh Phú','Công ty CP Dược Hậu Giang',
                         'Công ty TNHH Thép Nam Việt','Công ty CP Cà phê Trung Nguyên','Công ty TNHH Hải Sản Biển Đông',
                         'Công ty CP Sữa Việt Nam'])[1 + (i - 1) % 10] || ' - CN ' || i,
                  'ACTIVE', now()
             FROM generate_series(1, 50) AS i"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo khách hàng")?;

    sqlx::query(
        r#"INSERT INTO client_users (id, client_id, email, full_name, status, updated_at)
           SELECT gen_random_uuid(), (SELECT id FROM clients ORDER BY name LIMIT 1),
                  'client@customer.vn', 'Client User', 'ACTIVE', now()
           ON CONFLICT (id) DO NOTHING"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo client user")?;

    sqlx::query(
        r#"INSERT INTO orders (id, tracking_code, client_id, status, recipient_name, recipient_phone,
                               recipient_address, lat, lng, cod_amount, shipping_fee, created_at, updated_at)
           WITH slots AS (
             SELECT d.day_offset, n,
                    row_number() OVER (ORDER BY d.day_offset, n) AS i,
                    now() - d.day_offset * interval '1 day'
                        - (n % 3) * interval '1 hour'
                        - ((n * 17) % 60) * interval '1 minute' AS created_at
               FROM generate_series(0, 29) AS d(day_offset)
               CROSS JOIN LATERAL generate_series(
                 1,
                 (ARRAY[22,26,28,24,34,40,30])[1 + d.day_offset % 7]
               ) AS n
           )
           SELECT gen_random_uuid(),
                  'TRK-' || lpad(i::text, 8, '0'),
                  (SELECT id FROM clients ORDER BY name LIMIT 1 OFFSET (i % 50)),
                  CASE
                    WHEN day_offset = 0 THEN
                      (ARRAY['UNASSIGNED','PENDING_PICKUP','IN_TRANSIT','DELIVERED'])[1 + (n % 4)::int]
                    WHEN day_offset <= 2 THEN
                      (ARRAY['PENDING_PICKUP','IN_TRANSIT','DELIVERED','DELIVERED'])[1 + (n % 4)::int]
                    WHEN day_offset <= 6 THEN
                      (ARRAY['IN_TRANSIT','DELIVERED','DELIVERED','RETURNED'])[1 + (n % 4)::int]
                    ELSE
                      (ARRAY['DELIVERED','DELIVERED','DELIVERED','RETURNED'])[1 + (n % 4)::int]
                  END,
                  (ARRAY['Nguyễn Văn An','Trần Thị Bình','Lê Minh Châu','Phạm Quốc Dũng','Hoàng Thu Hà',
                         'Huỳnh Gia Hân','Vũ Đức Hải','Võ Thị Hạnh','Đặng Trung Hiếu','Bùi Thanh Hoa'])[1 + ((i - 1) % 10)::int],
                  '09' || lpad((10000000 + i * 137)::text, 8, '0'),
                  (ARRAY['12 Nguyễn Huệ, Quận 1','45 Lê Lợi, Quận 3','88 Cách Mạng Tháng 8, Quận 10',
                         '21 Phan Xích Long, Phú Nhuận','167 Nguyễn Văn Linh, Quận 7'])[1 + ((i - 1) % 5)::int]
                    || ', TP. Hồ Chí Minh',
                  10.762622 + (((i % 30) - 15) * 0.003),
                  106.660172 + (((i % 30) - 15) * 0.003),
                  (100000 + i * 7919) % 4900000 + 100000,
                  (15000 + i * 1031) % 135000 + 15000,
                  created_at,
                  created_at
             FROM slots"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo đơn hàng")?;

    sqlx::query(
        r#"INSERT INTO order_items (id, order_id, product_id, quantity)
           SELECT gen_random_uuid(), o.id, p.id, 1 + (row_number() OVER (ORDER BY o.id, p.id))::int % 5
             FROM orders o
             JOIN LATERAL (
               SELECT id FROM products ORDER BY sku
                OFFSET (abs(hashtext(o.id)) % 490) LIMIT 3
             ) AS p ON true"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo dòng đơn")?;

    let (orders,): (i64,) = sqlx::query_as("SELECT count(*) FROM orders")
        .fetch_one(&mut **tx)
        .await?;
    println!("[seed] 50 khách hàng, {orders} đơn");
    Ok(())
}

async fn trips_tasks(tx: &mut Transaction<'static, Postgres>) -> Result<()> {
    sqlx::query(
        r#"INSERT INTO trips (id, trip_code, driver_id, vehicle_id, status, total_weight_kg,
                              total_volume_cbm, estimated_distance_km, ai_optimized, departure_time, updated_at)
           SELECT gen_random_uuid(),
                  'TRP-' || lpad(i::text, 4, '0'),
                  d.id, v.id,
                  (ARRAY['DRAFT','SCHEDULED','IN_PROGRESS','COMPLETED','PLANNED'])[1 + (i - 1) % 5],
                  200 + i * 17, 2 + (i % 9), 15 + i * 3, (i % 2 = 0),
                  now() - (i % 72) * interval '1 hour', now()
             FROM generate_series(1, 40) AS i
             JOIN LATERAL (SELECT id FROM drivers ORDER BY id LIMIT 1 OFFSET (i % 200)) AS d ON true
             JOIN LATERAL (SELECT id FROM vehicles ORDER BY id LIMIT 1 OFFSET (i % 150)) AS v ON true"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo chuyến")?;

    sqlx::query(
        r#"INSERT INTO deliveries (id, trip_id, order_id, stop_sequence, stop_type, status,
                                   customer_name, customer_phone, delivery_address, lat, lng,
                                   cod_amount_expected, driver_id, updated_at)
           SELECT gen_random_uuid(), t.id, o.id, 1 + (row_number() OVER (ORDER BY o.id))::int % 10,
                  'DELIVERY',
                  (ARRAY['PENDING','DELIVERED','FAILED'])[1 + (row_number() OVER (ORDER BY o.id))::int % 3],
                  o.recipient_name, o.recipient_phone, o.recipient_address,
                  coalesce(o.lat, 10.762622), coalesce(o.lng, 106.660172), o.cod_amount,
                  t.driver_id, now()
             FROM orders o
             JOIN LATERAL (
               SELECT id, driver_id FROM trips ORDER BY id LIMIT 1 OFFSET (abs(hashtext(o.id)) % 40)
             ) AS t ON true
            WHERE o.status = 'IN_TRANSIT'"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo delivery")?;

    sqlx::query(
        r#"INSERT INTO tasks (id, warehouse_id, task_type, status, priority, assignee_id, product_id,
                              quantity_requested, updated_at)
           SELECT gen_random_uuid(), w.id,
                  (ARRAY['PICKING','PUTAWAY','REPLENISHMENT'])[1 + (i - 1) % 3],
                  (ARRAY['PENDING','IN_PROGRESS','COMPLETED'])[1 + (i - 1) % 3],
                  (i - 1) % 3,
                  (SELECT u.id FROM tenant_users u JOIN user_roles ur ON ur.user_id = u.id
                     JOIN custom_roles r ON r.id = ur.role_id
                    WHERE r.name = 'WAREHOUSE_STAFF' ORDER BY u.email LIMIT 1 OFFSET (i % 100)),
                  (SELECT id FROM products ORDER BY sku LIMIT 1 OFFSET (i % 500)),
                  1 + (i * 13) % 100, now()
             FROM generate_series(1, 200) AS i
             JOIN LATERAL (SELECT id FROM warehouses ORDER BY code LIMIT 1 OFFSET (i % 5)) AS w ON true"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo tác vụ")?;

    let (trips,): (i64,) = sqlx::query_as("SELECT count(*) FROM trips")
        .fetch_one(&mut **tx)
        .await?;
    println!("[seed] {trips} chuyến, 200 tác vụ");
    Ok(())
}

async fn tracking_ai(tx: &mut Transaction<'static, Postgres>) -> Result<()> {
    sqlx::query(
        r#"INSERT INTO order_tracking_events (id, order_id, status, location, description, timestamp)
           SELECT gen_random_uuid(), o.id,
                  (ARRAY['UNASSIGNED','PENDING_PICKUP','IN_TRANSIT','DELIVERED','RETURNED'])[1 + (ev - 1) % 5],
                  (ARRAY['Kho trung tâm 01','Kho trung tâm 02','Bưu cục Quận 1','Bưu cục Quận 7'])[1 + (ev - 1) % 4],
                  (ARRAY['Đã tiếp nhận đơn','Đang lấy hàng','Đang vận chuyển','Đã giao thành công','Đã hoàn về kho'])[1 + (ev - 1) % 5],
                  now() - ((ev * 7) % 720) * interval '1 hour'
             FROM orders o
             CROSS JOIN generate_series(1, 3) AS ev
            WHERE o.id IN (SELECT id FROM orders ORDER BY tracking_code LIMIT 150)"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo tracking event")?;

    sqlx::query(
        r#"INSERT INTO ai_models (id, name, version, type, accuracy, model_path, is_current, updated_at)
           VALUES
             (gen_random_uuid(), 'Demand Forecast Model (v1)', '1.0.0', 'DEMAND_FORECAST', 85.5,
              's3://models/demand_forecast_v1.bin', false, now()),
             (gen_random_uuid(), 'Demand Forecast Model (v2)', '2.1.0', 'DEMAND_FORECAST', 94.2,
              's3://models/demand_forecast_v2.bin', true, now()),
             (gen_random_uuid(), 'Route Optimization AI', '1.5.0', 'ROUTE_OPTIMIZATION', 92.1,
              's3://models/route_opt_v1.5.bin', true, now())"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo AI model")?;

    sqlx::query(
        r#"INSERT INTO demand_forecasts (id, product_id, forecast_date, demand_quantity, model_version, updated_at)
           SELECT gen_random_uuid(), p.id, (current_date + d)::timestamp,
                  10 + (abs(hashtext(p.id)) + d * 31) % 490, '2.1.0', now()
             FROM (SELECT id FROM products ORDER BY sku LIMIT 50) p
             CROSS JOIN generate_series(1, 7) AS d"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo dự báo nhu cầu")?;

    println!("[seed] tracking event, 3 AI model, dự báo nhu cầu");
    Ok(())
}

async fn finance_returns(tx: &mut Transaction<'static, Postgres>) -> Result<()> {
    sqlx::query(
        r#"INSERT INTO invoices (id, tenant_id, client_id, invoice_number, total_amount,
                                 status, issued_at, due_at, updated_at)
           SELECT gen_random_uuid(), $1, o.client_id,
                  'INV-' || lpad((row_number() OVER (ORDER BY o.id))::text, 6, '0'),
                  100000 + (row_number() OVER (ORDER BY o.id))::int * 9173 % 1900000,
                  (ARRAY['PAID','PAID','PENDING','OVERDUE'])[1 + (row_number() OVER (ORDER BY o.id))::int % 4],
                  now() - (row_number() OVER (ORDER BY o.id))::int % 15 * interval '1 day',
                  now() + (row_number() OVER (ORDER BY o.id))::int % 15 * interval '1 day',
                  now()
             FROM (SELECT id, client_id FROM orders WHERE status = 'DELIVERED' ORDER BY tracking_code LIMIT 100) o"#,
    )
    .bind(DEMO_TENANT_ID)
    .execute(&mut **tx)
    .await
    .context("tạo hoá đơn")?;

    sqlx::query(
        r#"INSERT INTO invoice_line_items (id, invoice_id, description, quantity, unit_price, line_total)
           SELECT gen_random_uuid(), i.id, 'Cước vận chuyển', 1, i.total_amount, i.total_amount
             FROM invoices i"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo dòng hoá đơn")?;

    sqlx::query(
        r#"INSERT INTO payment_transactions (id, tenant_id, invoice_id, amount, method, status,
                                             transaction_id, updated_at)
           SELECT gen_random_uuid(), $1, i.id, i.total_amount,
                  (ARRAY['CASH','BANK_TRANSFER','CREDIT'])[1 + (row_number() OVER (ORDER BY i.id))::int % 3],
                  'COMPLETED',
                  'TXN-' || lpad((row_number() OVER (ORDER BY i.id))::text, 8, '0'),
                  now()
             FROM invoices i"#,
    )
    .bind(DEMO_TENANT_ID)
    .execute(&mut **tx)
    .await
    .context("tạo thanh toán")?;

    sqlx::query(
        r#"INSERT INTO return_reasons (id, code, name, description, updated_at)
           VALUES
             (gen_random_uuid(), 'DAMAGED', 'Hàng bị hỏng', 'Hàng bị hỏng trong quá trình vận chuyển', now()),
             (gen_random_uuid(), 'WRONG_ITEM', 'Giao nhầm hàng', 'Giao sai sản phẩm hoặc số lượng', now()),
             (gen_random_uuid(), 'CUSTOMER_REFUSE', 'Khách đổi ý', 'Khách từ chối nhận hàng', now())"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo lý do trả hàng")?;

    sqlx::query(
        r#"INSERT INTO return_requests (id, return_code, order_id, client_id, reason_id, status,
                                       reason_note, updated_at)
           SELECT gen_random_uuid(),
                  'RET-' || lpad(n::text, 6, '0'),
                  o.id, o.client_id,
                  (SELECT id FROM return_reasons ORDER BY code LIMIT 1 OFFSET (n % 3)),
                  (ARRAY['PENDING','APPROVED','RECEIVED','INSPECTED'])[1 + n % 4],
                  'Kiểm tra lại hàng hoá', now()
             FROM (
               SELECT id, client_id,
                      row_number() OVER (ORDER BY id)::int AS n
                 FROM orders WHERE status = 'DELIVERED'
                ORDER BY id LIMIT 10
             ) o"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo yêu cầu trả hàng")?;

    sqlx::query(
        r#"INSERT INTO return_items (id, return_request_id, product_id, quantity_requested, condition, updated_at)
           SELECT gen_random_uuid(), rr.id,
                  (SELECT id FROM products ORDER BY sku LIMIT 1 OFFSET (rr.n % 20)),
                  1 + rr.n % 3,
                  (ARRAY['GOOD','DAMAGED'])[1 + rr.n % 2],
                  now()
             FROM (
               SELECT id, row_number() OVER (ORDER BY id)::int AS n FROM return_requests
             ) rr"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo dòng trả hàng")?;

    println!("[seed] hoá đơn, thanh toán, trả hàng");
    Ok(())
}

async fn advanced_fleet(tx: &mut Transaction<'static, Postgres>) -> Result<()> {
    sqlx::query(
        r#"INSERT INTO gps_tracking_logs (id, driver_id, trip_id, lat, lng, speed, heading, timestamp)
           SELECT gen_random_uuid(), t.driver_id, t.id,
                  10.762622 + ((g % 20) - 10) * 0.002,
                  106.660172 + ((g % 20) - 10) * 0.002,
                  (g * 7) % 60, (g * 13) % 360,
                  now() - (g % 240) * interval '5 minutes'
             FROM (SELECT id, driver_id FROM trips WHERE driver_id IS NOT NULL ORDER BY trip_code LIMIT 10) t
             CROSS JOIN generate_series(1, 12) AS g"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo GPS log")?;

    for (name, geojson) in DEMO_GEOFENCES {
        sqlx::query(
            r#"INSERT INTO geofences (id, name, polygon, zone_type, is_active, updated_at)
               VALUES (gen_random_uuid(), $1,
                       ST_SetSRID(ST_GeomFromGeoJSON($2), 4326), 'WAREHOUSE', true, now())"#,
        )
        .bind(name)
        .bind(geojson)
        .execute(&mut **tx)
        .await
        .context("tạo geofence")?;
    }

    sqlx::query(
        r#"INSERT INTO driver_expenses (id, driver_id, trip_id, category, amount, status, updated_at)
           SELECT gen_random_uuid(), t.driver_id, t.id,
                  (ARRAY['FUEL','TOLL','PARKING'])[1 + (row_number() OVER (ORDER BY t.id))::int % 3],
                  50000 + (row_number() OVER (ORDER BY t.id))::int * 7919 % 450000,
                  'APPROVED', now()
             FROM (SELECT id, driver_id FROM trips WHERE driver_id IS NOT NULL ORDER BY trip_code LIMIT 10) t"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo chi phí chuyến")?;

    sqlx::query(
        r#"INSERT INTO cod_remittances (id, driver_id, total_cod_collected, amount_remitted, status, updated_at)
           SELECT gen_random_uuid(), t.driver_id,
                  100000 + (row_number() OVER (ORDER BY t.id))::int * 17389 % 1900000,
                  0, 'PENDING', now()
             FROM (SELECT id, driver_id FROM trips WHERE driver_id IS NOT NULL ORDER BY trip_code LIMIT 10) t"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo phiếu COD")?;

    println!("[seed] GPS, geofence, chi phí, COD");
    Ok(())
}

async fn advanced_warehouse(tx: &mut Transaction<'static, Postgres>) -> Result<()> {
    sqlx::query(
        r#"INSERT INTO cycle_counts (id, warehouse_id, status, scheduled_at, created_by, updated_at)
           SELECT gen_random_uuid(), w.id,
                  (ARRAY['PLANNED','IN_PROGRESS','COMPLETED'])[1 + i % 3],
                  now() + (i * 5) * interval '1 day',
                  (SELECT u.id FROM tenant_users u ORDER BY u.email LIMIT 1),
                  now()
             FROM generate_series(1, 5) AS i
             JOIN LATERAL (SELECT id FROM warehouses ORDER BY code LIMIT 1) AS w ON true"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo kiểm kê")?;

    sqlx::query(
        r#"INSERT INTO adjustments (id, inventory_id, warehouse_id, reason_code, quantity_change,
                                   created_by, updated_at)
           SELECT gen_random_uuid(), inv.id, inv.warehouse_id,
                  (ARRAY['DAMAGED','LOST','FOUND'])[1 + (row_number() OVER (ORDER BY inv.id))::int % 3],
                  (row_number() OVER (ORDER BY inv.id))::int % 11 - 5,
                  (SELECT u.id FROM tenant_users u ORDER BY u.email LIMIT 1),
                  now()
             FROM (SELECT id, warehouse_id FROM inventory ORDER BY id LIMIT 20) inv"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo điều chỉnh tồn")?;

    sqlx::query(
        r#"INSERT INTO scan_logs (id, warehouse_id, barcode, result, actor_id)
           SELECT gen_random_uuid(), inv.warehouse_id,
                  '893' || lpad((row_number() OVER (ORDER BY inv.id))::text, 9, '0'),
                  'SUCCESS',
                  (SELECT u.id FROM tenant_users u ORDER BY u.email LIMIT 1)
             FROM (SELECT id, warehouse_id FROM inventory ORDER BY id LIMIT 20) inv"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo scan log")?;

    println!("[seed] kiểm kê, điều chỉnh, scan log");
    Ok(())
}

async fn demo_extras(tx: &mut Transaction<'static, Postgres>) -> Result<()> {
    // Gói dịch vụ + cấu hình tenant để trang /admin/billing, /admin/pricing và
    // /settings có dữ liệu thật thay vì trạng thái rỗng.
    sqlx::query(
        r#"INSERT INTO subscription_plans
             (id, name, code, price_monthly, max_users, max_warehouses, max_vehicles,
              features_json, price_currency, description, is_active, updated_at)
           VALUES
             (gen_random_uuid(), 'Khởi nghiệp', 'STARTER', 990000, 30, 2, 10,
              '{"apiKeys":true,"webhooks":false,"aiForecast":false}', 'VND',
              'Gói cho doanh nghiệp mới bắt đầu số hoá kho vận.', true, now()),
             (gen_random_uuid(), 'Chuyên nghiệp', 'BUSINESS', 2990000, 500, 20, 200,
              '{"apiKeys":true,"webhooks":true,"aiForecast":true}', 'VND',
              'Gói tăng trưởng cho nhà bán hàng đa kho, đa tuyến.', true, now()),
             (gen_random_uuid(), 'Doanh nghiệp', 'ENTERPRISE', 7900000, 5000, 100, 1000,
              '{"apiKeys":true,"webhooks":true,"aiForecast":true,"sso":true}', 'VND',
              'Gói mở rộng cho tập đoàn và đối tác tích hợp riêng.', true, now())"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo gói dịch vụ")?;

    let plan_id: Option<String> =
        sqlx::query_scalar("SELECT id FROM subscription_plans WHERE code = 'BUSINESS' LIMIT 1")
            .fetch_optional(&mut **tx)
            .await?;
    if let Some(plan_id) = plan_id {
        sqlx::query(
            r#"UPDATE "Tenant"
                  SET plan_id = $2,
                      max_users = 500,
                      max_warehouses = 20,
                      max_vehicles = 200,
                      settings_json = $3,
                      updated_at = now()
                WHERE id = $1"#,
        )
        .bind(DEMO_TENANT_ID)
        .bind(plan_id)
        .bind(
            r#"{"timezone":"Asia/Ho_Chi_Minh","currency":"VND","locale":"vi-VN","address":"12 Nguyễn Huệ, Quận 1, TP. Hồ Chí Minh","contactName":"Nguyễn Minh Anh","contactEmail":"admin@smartlogi.vn","autoAllocateStrategy":"FIFO","codCutoffHour":17,"lowStockThreshold":20,"notifyChannels":["email","sms"]}"#,
        )
        .execute(&mut **tx)
        .await
        .context("cập nhật cấu hình tenant")?;
    }

    sqlx::query(
        r#"INSERT INTO feature_flags (id, tenant_id, key, enabled, description, updated_at)
           VALUES
             (gen_random_uuid(), $1, 'ai_forecast', true, 'Bật dự báo nhu cầu từ dữ liệu đơn hàng', now()),
             (gen_random_uuid(), $1, 'auto_dispatch', true, 'Gợi ý điều phối chuyến tự động', now()),
             (gen_random_uuid(), $1, 'cod_reconciliation', true, 'Bật đối soát COD theo ngày', now()),
             (gen_random_uuid(), $1, 'customer_portal', true, 'Cho phép khách hàng tự tra cứu đơn', now()),
             (gen_random_uuid(), $1, 'webhook_v2', false, 'Phiên bản webhook mới đang thử nghiệm', now()),
             (gen_random_uuid(), $1, 'sms_reminder', true, 'Nhắc lịch giao hàng qua SMS', now())"#,
    )
    .bind(DEMO_TENANT_ID)
    .execute(&mut **tx)
    .await
    .context("tạo feature flag")?;

    sqlx::query(
        r#"INSERT INTO tenant_settings (id, tenant_id, key, value, description, updated_at)
           VALUES
             (gen_random_uuid(), $1, 'timezone', 'Asia/Ho_Chi_Minh', 'Múi giờ vận hành', now()),
             (gen_random_uuid(), $1, 'currency', 'VND', 'Đơn vị tiền tệ', now()),
             (gen_random_uuid(), $1, 'locale', 'vi-VN', 'Ngôn ngữ hiển thị', now()),
             (gen_random_uuid(), $1, 'lowStockThreshold', '20', 'Ngưỡng cảnh báo tồn thấp', now()),
             (gen_random_uuid(), $1, 'codCutoffHour', '17', 'Giờ chốt đối soát COD', now())"#,
    )
    .bind(DEMO_TENANT_ID)
    .execute(&mut **tx)
    .await
    .context("tạo tenant settings")?;

    sqlx::query(
        r#"INSERT INTO shipping_rates
             (id, name, base_fee, per_km_rate, per_kg_rate, min_fee, service_type, is_active, tenant_id, updated_at)
           VALUES
             (gen_random_uuid(), 'Tiêu chuẩn', 24000, 1800, 3500, 30000, 'STANDARD', true, $1, now()),
             (gen_random_uuid(), 'Nhanh', 48000, 3600, 5000, 60000, 'EXPRESS', true, $1, now()),
             (gen_random_uuid(), 'Trong ngày', 96000, 6000, 9000, 120000, 'SAME_DAY', true, $1, now())"#,
    )
    .bind(DEMO_TENANT_ID)
    .execute(&mut **tx)
    .await
    .context("tạo bảng giá vận chuyển")?;

    sqlx::query(
        r#"INSERT INTO notification_templates
             (id, code, name, channel, subject, body, variables, is_active, updated_at)
           VALUES
             (gen_random_uuid(), 'ORDER_CREATED', 'Đơn mới', 'EMAIL', 'Đơn {{trackingCode}} đã được tạo',
              'Xin chào {{recipientName}}, đơn {{trackingCode}} đang được chuẩn bị.', '["trackingCode","recipientName"]', true, now()),
             (gen_random_uuid(), 'ORDER_DELIVERED', 'Giao thành công', 'SMS', NULL,
              'Đơn {{trackingCode}} đã giao thành công. Cảm ơn bạn đã sử dụng SmartLogi.', '["trackingCode"]', true, now()),
             (gen_random_uuid(), 'SOS_ALERT', 'Cảnh báo SOS', 'PUSH', 'Cảnh báo khẩn từ tài xế',
              'Tài xế {{driverName}} gửi cảnh báo trên chuyến {{tripCode}}.', '["driverName","tripCode"]', true, now())"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo mẫu thông báo")?;

    sqlx::query(
        r#"INSERT INTO system_settings (id, key, value, description, updated_at)
           VALUES
             (gen_random_uuid(), 'platform_name', 'SmartLogi', 'Tên nền tảng', now()),
             (gen_random_uuid(), 'support_email', 'support@smartlogi.vn', 'Email hỗ trợ khách hàng', now()),
             (gen_random_uuid(), 'default_currency', 'VND', 'Tiền tệ mặc định', now())"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo system settings")?;

    // Ca làm việc: một ca đang mở của tenant admin + lịch sử ca đã đóng.
    sqlx::query(
        r#"INSERT INTO staff_shifts
             (id, warehouse_id, staff_id, shift_start, shift_end, status, created_at, updated_at, tenant_id)
           SELECT gen_random_uuid(), w.id, u.id, now() - interval '2 hours', NULL, 'OPEN',
                  now() - interval '2 hours', now(), $1
             FROM (SELECT id FROM warehouses ORDER BY code LIMIT 1) w
             JOIN (SELECT id FROM tenant_users WHERE email = 'tenant.admin@smartlogi.vn' LIMIT 1) u ON true"#,
    )
    .bind(DEMO_TENANT_ID)
    .execute(&mut **tx)
    .await
    .context("tạo ca đang mở")?;

    sqlx::query(
        r#"INSERT INTO staff_shifts
             (id, warehouse_id, staff_id, shift_start, shift_end, status, created_at, updated_at, tenant_id)
           SELECT gen_random_uuid(), w.id, u.id,
                  now() - (g.n * interval '1 day') - interval '8 hours',
                  now() - (g.n * interval '1 day') - interval '1 hour',
                  'CLOSED', now() - (g.n * interval '1 day') - interval '8 hours', now(), $1
             FROM generate_series(1, 12) AS g(n)
             JOIN LATERAL (
               SELECT id FROM warehouses ORDER BY code LIMIT 1 OFFSET (g.n % 5)
             ) w ON true
             JOIN LATERAL (
               SELECT id FROM tenant_users
                WHERE email IN ('manager@warehouse.vn','staff@warehouse.vn','ops.multi@smartlogi.vn')
                ORDER BY email LIMIT 1 OFFSET (g.n % 3)
             ) u ON true"#,
    )
    .bind(DEMO_TENANT_ID)
    .execute(&mut **tx)
    .await
    .context("tạo lịch sử ca")?;

    sqlx::query(
        r#"INSERT INTO equipment_checkout
             (id, warehouse_id, equipment_code, staff_id, checked_out_at, returned_at, status,
              created_at, updated_at, tenant_id)
           SELECT gen_random_uuid(), w.id, 'SCAN-' || lpad((10 + g.n)::text, 3, '0'), u.id,
                  now() - (g.n % 4) * interval '1 day' - interval '2 hours',
                  CASE WHEN g.n % 3 = 0 THEN NULL ELSE now() - (g.n % 4) * interval '1 day' END,
                  CASE WHEN g.n % 3 = 0 THEN 'OUT' ELSE 'RETURNED' END,
                  now() - (g.n % 4) * interval '1 day' - interval '2 hours', now(), $1
             FROM generate_series(1, 15) AS g(n)
             JOIN LATERAL (
               SELECT id FROM warehouses ORDER BY code LIMIT 1 OFFSET (g.n % 5)
             ) w ON true
             JOIN LATERAL (
               SELECT id FROM tenant_users
                WHERE email IN ('manager@warehouse.vn','staff@warehouse.vn','tenant.admin@smartlogi.vn')
                ORDER BY email LIMIT 1 OFFSET (g.n % 3)
             ) u ON true"#,
    )
    .bind(DEMO_TENANT_ID)
    .execute(&mut **tx)
    .await
    .context("tạo phiếu thiết bị")?;

    // Wave picking + gắn tác vụ vào wave để màn Soạn hàng có dữ liệu.
    sqlx::query(
        r#"INSERT INTO wave_picking
             (id, warehouse_id, wave_number, status, total_orders, total_items, created_by,
              created_at, updated_at, tenant_id)
           SELECT gen_random_uuid(), w.id, 'WAV-' || lpad(g.n::text, 4, '0'),
                  CASE WHEN g.n % 2 = 0 THEN 'READY' ELSE 'ALLOCATING' END,
                  3 + g.n % 6, 8 + g.n * 3, u.id,
                  now() - (9 - g.n) * interval '6 hours', now(), $1
             FROM generate_series(1, 8) AS g(n)
             JOIN LATERAL (
               SELECT id FROM warehouses ORDER BY code LIMIT 1 OFFSET (g.n % 5)
             ) w ON true
             JOIN LATERAL (
               SELECT id FROM tenant_users WHERE email = 'tenant.admin@smartlogi.vn' LIMIT 1
             ) u ON true"#,
    )
    .bind(DEMO_TENANT_ID)
    .execute(&mut **tx)
    .await
    .context("tạo wave")?;

    sqlx::query(
        r#"UPDATE tasks
              SET wave_id = (
                    SELECT w.id FROM wave_picking w
                     ORDER BY w.wave_number
                    OFFSET (abs(hashtext(tasks.id)) % 8) LIMIT 1
                  ),
                  updated_at = now()
            WHERE wave_id IS NULL AND abs(hashtext(tasks.id)) % 4 <> 0"#,
    )
    .execute(&mut **tx)
    .await
    .context("gắn tác vụ vào wave")?;

    sqlx::query(
        r#"INSERT INTO task_items (id, task_id, product_id, quantity, tenant_id, updated_at)
           SELECT gen_random_uuid(), t.id, t.product_id, t.quantity_requested, $1, now()
             FROM tasks t WHERE t.product_id IS NOT NULL"#,
    )
    .bind(DEMO_TENANT_ID)
    .execute(&mut **tx)
    .await
    .context("tạo dòng tác vụ")?;

    sqlx::query(
        r#"WITH picked AS (
             SELECT id, row_number() OVER (ORDER BY created_at DESC)::int AS n
               FROM orders
              WHERE status IN ('IN_TRANSIT','DELIVERED')
              ORDER BY created_at DESC
              LIMIT 30
           )
           INSERT INTO pack_station_logs
             (id, warehouse_id, order_id, weight_grams, dimension_cm, device_id, created_at, tenant_id)
           SELECT gen_random_uuid(), w.id, p.id,
                  500 + (p.n * 137) % 9000,
                  (15 + p.n % 20) || 'x' || (10 + p.n % 15) || 'x' || (8 + p.n % 10) || ' cm',
                  'PACK-DEV-0' || (1 + p.n % 3),
                  now() - (p.n % 12) * interval '1 hour' - ((p.n * 7) % 60) * interval '1 minute',
                  $1
             FROM picked p
             JOIN LATERAL (
               SELECT id FROM warehouses ORDER BY code LIMIT 1 OFFSET (p.n % 5)
             ) w ON true"#,
    )
    .bind(DEMO_TENANT_ID)
    .execute(&mut **tx)
    .await
    .context("tạo nhật ký đóng gói")?;

    sqlx::query(
        r#"INSERT INTO sos_alerts
             (id, driver_id, trip_id, message, status, created_at, updated_at, tenant_id)
           SELECT gen_random_uuid(), t.driver_id, t.id,
                  (ARRAY['Xe gặp sự cố lốp','Khách từ chối nhận hàng','Tắc đường kéo dài',
                         'Hỏng động cơ','Cần hỗ trợ giao lại'])[1 + (t.n % 5)::int],
                  (ARRAY['OPEN','ACKNOWLEDGED','RESOLVED'])[1 + (t.n % 3)::int],
                  now() - t.n * interval '7 hours', now() - t.n * interval '7 hours', $1
             FROM (
               SELECT id, driver_id, row_number() OVER (ORDER BY trip_code)::int AS n
                 FROM trips WHERE driver_id IS NOT NULL ORDER BY trip_code LIMIT 6
             ) t"#,
    )
    .bind(DEMO_TENANT_ID)
    .execute(&mut **tx)
    .await
    .context("tạo cảnh báo SOS")?;

    sqlx::query(
        r#"WITH trip_list AS (
             SELECT id, row_number() OVER (ORDER BY trip_code)::int AS n
               FROM trips ORDER BY trip_code LIMIT 20
           ), stop_orders AS (
             SELECT id, recipient_address, row_number() OVER (ORDER BY tracking_code)::int AS n
               FROM orders WHERE recipient_address IS NOT NULL
               ORDER BY tracking_code LIMIT 60
           )
           INSERT INTO trip_stops
             (id, trip_id, order_id, stop_type, sequence, location, address, status,
              planned_eta, actual_arrival_time, created_at, updated_at, tenant_id)
           SELECT gen_random_uuid(), t.id, o.id, 'DELIVERY', s.seq,
                  'Điểm giao ' || s.seq, o.recipient_address,
                  CASE WHEN s.seq = 1 AND t.n % 3 = 0 THEN 'ARRIVED' ELSE 'PENDING' END,
                  now() + (t.n + s.seq) * interval '1 hour',
                  CASE WHEN s.seq = 1 AND t.n % 3 = 0 THEN now() - interval '20 minutes' END,
                  now(), now(), $1
             FROM trip_list t
             CROSS JOIN generate_series(1, 3) AS s(seq)
             JOIN stop_orders o ON o.n = ((t.n - 1) * 3 + s.seq - 1) % 60 + 1"#,
    )
    .bind(DEMO_TENANT_ID)
    .execute(&mut **tx)
    .await
    .context("tạo điểm dừng chuyến")?;

    sqlx::query(
        r#"INSERT INTO route_optimization_jobs
             (id, status, payload, result, created_at, completed_at, updated_at, tenant_id)
           SELECT gen_random_uuid(),
                  CASE WHEN g.n % 4 = 0 THEN 'FAILED' WHEN g.n % 5 = 0 THEN 'PENDING' ELSE 'COMPLETED' END,
                  '{"tripId":null,"orderIds":[]}',
                  CASE WHEN g.n % 4 = 0 THEN NULL ELSE '{"tripId":null,"routes":[]}' END,
                  now() - g.n * interval '1 day',
                  CASE WHEN g.n % 4 = 0 THEN NULL
                       ELSE now() - g.n * interval '1 day' + interval '2 minutes' END,
                  now(), $1
             FROM generate_series(1, 8) AS g(n)"#,
    )
    .bind(DEMO_TENANT_ID)
    .execute(&mut **tx)
    .await
    .context("tạo job tối ưu tuyến")?;

    sqlx::query(
        r#"INSERT INTO return_inspections
             (id, return_request_id, inspector_id, condition, damage_notes, images_json,
              approved_refund, warehouse_id, bin_id, created_at, tenant_id)
           SELECT gen_random_uuid(), rr.id, u.id,
                  CASE WHEN rr.n % 2 = 0 THEN 'GOOD' ELSE 'DAMAGED' END,
                  CASE WHEN rr.n % 2 = 0 THEN NULL ELSE 'Móp góc kiện hàng' END,
                  '[]',
                  CASE WHEN rr.n % 2 = 0 THEN 120000 ELSE 45000 END,
                  w.id, b.id,
                  now() - (rr.n % 3) * interval '1 day', $1
             FROM (
               SELECT id, row_number() OVER (ORDER BY id)::int AS n
                 FROM return_requests
                WHERE status IN ('RECEIVED','INSPECTED')
                LIMIT 5
             ) rr
             JOIN LATERAL (
               SELECT id FROM tenant_users WHERE email = 'manager@warehouse.vn' LIMIT 1
             ) u ON true
             JOIN LATERAL (
               SELECT id FROM warehouses ORDER BY code LIMIT 1 OFFSET (rr.n % 5)
             ) w ON true
             JOIN LATERAL (
               SELECT id FROM bins WHERE warehouse_id = w.id ORDER BY barcode LIMIT 1
             ) b ON true"#,
    )
    .bind(DEMO_TENANT_ID)
    .execute(&mut **tx)
    .await
    .context("tạo kết quả kiểm hàng trả")?;

    sqlx::query(
        r#"INSERT INTO refunds
             (id, return_request_id, invoice_id, amount, method, status, transaction_id,
              processed_at, created_at, updated_at, tenant_id)
           SELECT gen_random_uuid(), rr.id, NULL, 50000 + rr.n * 10000, 'ORIGINAL', 'PROCESSED',
                  'RFD-' || lpad(rr.n::text, 6, '0'),
                  now() - interval '1 day', now() - interval '2 day', now(), $1
             FROM (
               SELECT id, row_number() OVER (ORDER BY id)::int AS n
                 FROM return_requests WHERE status = 'INSPECTED' LIMIT 2
             ) rr"#,
    )
    .bind(DEMO_TENANT_ID)
    .execute(&mut **tx)
    .await
    .context("tạo hoàn tiền")?;

    sqlx::query(
        r#"INSERT INTO client_webhooks
             (id, client_id, url, events, secret_token, is_active, created_at, updated_at, tenant_id)
           SELECT gen_random_uuid(), (SELECT id FROM clients ORDER BY name LIMIT 1),
                  'https://hooks.demo.smartlogi.vn/orders',
                  '["order.created","order.updated","return.requested"]',
                  'whsec_demo_order_events', true,
                  now() - interval '5 days', now(), $1"#,
    )
    .bind(DEMO_TENANT_ID)
    .execute(&mut **tx)
    .await
    .context("tạo webhook mẫu")?;

    if let Some(client_raw) = seed_api_key("SEED_CLIENT_API_KEY", "client API key") {
        let client_hash = crate::auth::hash_api_key(&client_raw);
        sqlx::query(
            r#"INSERT INTO client_api_keys
                 (id, client_id, key_hash, name, scopes, created_at, updated_at)
               SELECT gen_random_uuid(), (SELECT id FROM clients ORDER BY name LIMIT 1),
                      $1, 'Tích hợp ERP khách hàng', ARRAY['orders:read','returns:read'],
                      now() - interval '10 days', now()
               ON CONFLICT (key_hash) DO NOTHING"#,
        )
        .bind(&client_hash)
        .execute(&mut **tx)
        .await
        .context("tạo client api key")?;
    }

    if let Some(tenant_raw) = seed_api_key("SEED_TENANT_API_KEY", "tenant API key") {
        let tenant_hash = crate::auth::hash_api_key(&tenant_raw);
        sqlx::query(
            r#"INSERT INTO tenant_api_keys
                 (id, tenant_id, key_hash, name, scopes, created_at, updated_at)
               VALUES (gen_random_uuid(), $1, $2,
                       'Tích hợp ERP nội bộ',
                       ARRAY['orders:read','orders:create','inventory:read','trips:read'],
                       now() - interval '12 days', now())
               ON CONFLICT (key_hash) DO NOTHING"#,
        )
        .bind(DEMO_TENANT_ID)
        .bind(&tenant_hash)
        .execute(&mut **tx)
        .await
        .context("tạo tenant api key")?;
    }

    sqlx::query(
        r#"INSERT INTO ai_feedbacks
             (id, model_id, resource_type, resource_id, ai_prediction, human_corrected,
              confidence, is_used_for_train, created_at, updated_at, tenant_id)
           SELECT gen_random_uuid(),
                  (SELECT id FROM ai_models WHERE type = 'DEMAND_FORECAST' ORDER BY updated_at DESC LIMIT 1),
                  'ORDER', o.tracking_code, '18 đơn', '20 đơn', 0.86, g.n % 4 = 0,
                  now() - g.n * interval '1 day', now(), $1
             FROM generate_series(1, 12) AS g(n)
             JOIN LATERAL (
               SELECT tracking_code FROM orders ORDER BY tracking_code LIMIT 1 OFFSET g.n
             ) o ON true"#,
    )
    .bind(DEMO_TENANT_ID)
    .execute(&mut **tx)
    .await
    .context("tạo phản hồi AI")?;

    sqlx::query(
        r#"INSERT INTO api_usage_daily (id, tenant_id, date, endpoint, method, count)
           SELECT gen_random_uuid(), $1, (current_date - d)::timestamp,
                  (ARRAY['/api/v1/orders','/api/v1/inventory','/api/v1/trips'])[1 + e],
                  (ARRAY['GET','POST','GET'])[1 + e],
                  80 + d * 17 + e * 11
             FROM generate_series(0, 6) AS d
             CROSS JOIN generate_series(0, 2) AS e"#,
    )
    .bind(DEMO_TENANT_ID)
    .execute(&mut **tx)
    .await
    .context("tạo thống kê API")?;

    sqlx::query(
        r#"INSERT INTO system_audit_logs
             (id, tenant_id, actor_id, actor_email, action, resource_type, resource_id,
              old_values, new_values, ip_address, created_at)
           SELECT gen_random_uuid(), $1, a.id, a.email,
                  (ARRAY['TENANT_UPDATED','PLAN_UPDATED','API_KEY_CREATED','ORDER_STATUS_CHANGED','USER_ROLE_UPDATED'])[1 + (g.n % 5)],
                  (ARRAY['Tenant','SubscriptionPlan','ApiKey','Order','TenantUser'])[1 + (g.n % 5)],
                  (ARRAY['demo-logistics-vn','BUSINESS','Tích hợp ERP nội bộ','TRK-00000001','tenant.admin@smartlogi.vn'])[1 + (g.n % 5)],
                  '{"status":"before"}', '{"status":"after"}', '127.0.0.1',
                  now() - g.n * interval '7 hours'
             FROM generate_series(1, 30) AS g(n)
             JOIN LATERAL (
               SELECT id, email FROM tenant_users WHERE email = 'tenant.admin@smartlogi.vn' LIMIT 1
             ) a ON true"#,
    )
    .bind(DEMO_TENANT_ID)
    .execute(&mut **tx)
    .await
    .context("tạo audit log")?;

    println!(
        "[seed] gói dịch vụ, cấu hình, ca, thiết bị, wave, đóng gói, SOS, trả hàng, webhook, audit"
    );
    Ok(())
}

async fn system_and_tenant(tx: &mut Transaction<'static, Postgres>) -> Result<()> {
    let super_password = seed_password("SEED_SUPER_ADMIN_PASSWORD")?;
    let super_hash = tokio::task::spawn_blocking(move || bcrypt::hash(super_password, 10))
        .await
        .context("bcrypt task")??;

    sqlx::query(
        r#"INSERT INTO system_admins (id, email, password_hash, full_name, status, updated_at)
           VALUES (gen_random_uuid(), $1, $2, 'Super Admin', 'ACTIVE', now())
           ON CONFLICT (email) DO UPDATE
             SET password_hash = $2, status = 'ACTIVE', updated_at = now()"#,
    )
    .bind(env_opt("SEED_SUPER_ADMIN_EMAIL").unwrap_or_else(|| "admin@smartlogi.vn".to_string()))
    .bind(&super_hash)
    .execute(&mut **tx)
    .await
    .context("tạo super admin")?;

    sqlx::query(
        r#"INSERT INTO notifications (id, user_id, type, title, body, is_read, created_at)
           SELECT gen_random_uuid(), u.id,
                  (ARRAY['INFO','WARNING','ALERT'])[1 + i % 3],
                  (ARRAY['Đơn hàng mới','Cảnh báo kho','Hoàn tất chuyến xe'])[1 + i % 3],
                  (ARRAY['Có đơn mới cần điều phối.','Tồn kho dưới định mức.','Chuyến xe đã hoàn thành.'])[1 + i % 3],
                  (i % 4 = 0),
                  now() - (i % 240) * interval '1 hour'
             FROM generate_series(1, 200) AS i
             JOIN LATERAL (
               SELECT id FROM tenant_users
                WHERE email IN ('tenant.admin@smartlogi.vn','manager@warehouse.vn',
                                'staff@warehouse.vn','dispatch@logistics.vn',
                                'driver@smartlogi.vn','client@customer.vn','user@smartlogi.vn')
                ORDER BY email LIMIT 1 OFFSET (i % 7)
             ) AS u ON true"#,
    )
    .execute(&mut **tx)
    .await
    .context("tạo thông báo")?;

    sqlx::query(
        r#"INSERT INTO tenant_ui_configs (id, tenant_id, primary_color, secondary_color, accent_color, updated_at)
           VALUES (gen_random_uuid(), $1, '#0c0f0e', '#3f6f63', '#dfe3df', now())
           ON CONFLICT ("tenant_id") DO UPDATE SET updated_at = now()"#,
    )
    .bind(DEMO_TENANT_ID)
    .execute(&mut **tx)
    .await
    .context("tạo UI config")?;

    println!("[seed] super admin, 200 thông báo, UI config");
    Ok(())
}

#[cfg(test)]
fn seeded_tables() -> std::collections::HashSet<&'static str> {
    WIPE_ORDER.iter().copied().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_is_never_hardcoded() {
        let banned = [
            ["Tenant", "@", "12345"].concat(),
            ["SuperAdmin", "@", "12345"].concat(),
        ];

        let source = include_str!("seed.rs");
        let code = source
            .split_once("#[cfg(test)]")
            .map(|(code, _)| code)
            .unwrap_or(source);
        for value in banned {
            assert!(!code.contains(&value), "mật khẩu bị hardcode: {value}");
        }
    }

    #[test]
    fn demo_tenant_matches_the_rest_of_the_code() {
        assert_eq!(DEMO_TENANT_SLUG, "demo-logistics-vn");
        assert_eq!(DEMO_TENANT_ID.len(), 36);
    }

    #[test]
    fn wipe_list_has_no_duplicates() {
        let tables = seeded_tables();
        assert_eq!(tables.len(), WIPE_ORDER.len());
    }

    #[test]
    fn api_keys_are_seeded_as_sha256_not_md5() {
        let source = include_str!("seed.rs");
        let code = source
            .split_once("#[cfg(test)]")
            .map(|(code, _)| code)
            .unwrap_or(source);
        assert!(!code.contains("md5("), "seed không được tạo hash md5 nữa");
        assert!(code.contains("hash_api_key"));
        assert!(code.contains("SEED_TENANT_API_KEY"));
        assert!(code.contains("SEED_CLIENT_API_KEY"));
        assert!(code.contains("APP_ENV"));
    }

    #[test]
    fn seed_pins_demo_tenant_instead_of_relying_on_default() {
        let source = include_str!("seed.rs");
        let code = source
            .split_once("#[cfg(test)]")
            .map(|(code, _)| code)
            .unwrap_or(source);
        assert!(SEED_TENANT_CONTEXT_SQL.contains("app.tenant_id"));
        assert!(
            code.contains("SEED_TENANT_CONTEXT_SQL"),
            "run() phải ghim app.tenant_id = DEMO_TENANT_ID"
        );
        assert!(
            code.contains(".bind(DEMO_TENANT_ID)\n        .execute(&mut *tx)"),
            "UDF ghim tenant phải bind đúng DEMO_TENANT_ID"
        );
        assert!(
            code.contains("ARRAY['orders:read','orders:create','inventory:read','trips:read']"),
            "tenant key seed có scope dùng được route đơn/tồn/chuyến"
        );
    }

    #[test]
    fn demo_geofences_are_valid_and_non_overlapping() {
        let mut bounds: Vec<(String, f64, f64, f64, f64)> = Vec::new();
        for (name, raw) in DEMO_GEOFENCES {
            let value: serde_json::Value =
                serde_json::from_str(raw).expect("geofence seed phải là JSON hợp lệ");
            assert_eq!(value["type"], "Polygon", "{name}: phải là Polygon");
            let ring = value["coordinates"][0]
                .as_array()
                .expect("polygon phải có ring");
            assert!(ring.len() >= 4, "{name}: ring phải có ít nhất 4 điểm");
            let first = &ring[0];
            let last = ring.last().expect("ring có phần tử");
            assert_eq!(first, last, "{name}: ring phải khép kín");

            let (mut min_lng, mut max_lng, mut min_lat, mut max_lat) =
                (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
            for point in ring {
                let lng = point[0].as_f64().expect("lng");
                let lat = point[1].as_f64().expect("lat");
                min_lng = min_lng.min(lng);
                max_lng = max_lng.max(lng);
                min_lat = min_lat.min(lat);
                max_lat = max_lat.max(lat);
            }
            bounds.push(((*name).to_string(), min_lng, max_lng, min_lat, max_lat));
        }

        for i in 0..bounds.len() {
            for j in (i + 1)..bounds.len() {
                let (_, a_min_lng, a_max_lng, a_min_lat, a_max_lat) = &bounds[i];
                let (_, b_min_lng, b_max_lng, b_min_lat, b_max_lat) = &bounds[j];
                let overlaps_lng = a_min_lng < b_max_lng && b_min_lng < a_max_lng;
                let overlaps_lat = a_min_lat < b_max_lat && b_min_lat < a_max_lat;
                assert!(
                    !(overlaps_lng && overlaps_lat),
                    "geofence seed {} và {} chồng lấn nhau",
                    bounds[i].0,
                    bounds[j].0
                );
            }
        }
    }
}
