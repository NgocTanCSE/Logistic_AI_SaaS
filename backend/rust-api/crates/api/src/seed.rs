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

/// Tenant demo dùng chung schema `public` (khớp seed TS cũ).
pub const DEMO_TENANT_ID: &str = "11111111-1111-4111-8111-111111111111";
pub const DEMO_TENANT_SLUG: &str = "demo-logistics-vn";

/// Bảng nghiệp vụ theo thứ tự xoá an toàn (con trước, cha sau).
const WIPE_ORDER: &[&str] = &[
    "user_roles",
    "role_permissions",
    "custom_roles",
    "scan_logs",
    "adjustments",
    "cycle_counts",
    "cod_remittances",
    "driver_expenses",
    "gps_tracking_logs",
    "geofences",
    "return_items",
    "return_inspections",
    "refunds",
    "return_requests",
    "return_reasons",
    "payment_transactions",
    "invoice_line_items",
    "invoices",
    "order_tracking_events",
    "deliveries",
    "tasks",
    "task_items",
    "trips",
    "orders",
    "order_items",
    "sos_alerts",
    "client_webhooks",
    "client_api_keys",
    "client_users",
    "clients",
    "drivers",
    "vehicles",
    "inventory",
    "stock_movements",
    "wave_picking",
    "pack_station_logs",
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
    "subscription_plans",
    "system_settings",
    "Tenant",
];

fn env_opt(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// Mật khẩu seed: bắt buộc ở production, sinh tạm ở dev và in một lần.
fn seed_password(key: &str) -> Result<String> {
    if let Some(value) = env_opt(key) {
        return Ok(value);
    }
    if std::env::var("APP_ENV").as_deref() == Ok("production") {
        anyhow::bail!("{key} is required in production");
    }
    // 12 byte hex — đủ mạnh cho mật khẩu tạm, không cần crate `rand`.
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

/// Chạy seed. `force` = xoá dữ liệu trước khi seed (`FORCE_RESEED=true`).
pub async fn run(pool: &PgPool, force: bool) -> Result<()> {
    println!("[seed] bắt đầu");

    let mut tx = pool.begin().await.context("mở transaction seed")?;
    sqlx::query("SELECT set_config('app.bypass_rls', 'on', true)")
        .execute(&mut *tx)
        .await?;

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
    system_and_tenant(&mut tx).await?;

    tx.commit().await.context("commit seed")?;
    println!("[seed] xong");
    Ok(())
}

async fn wipe(tx: &mut Transaction<'static, Postgres>) -> Result<()> {
    // Bảng nào không tồn tại thì bỏ qua: DB cũ có thể thiếu vài bảng phụ.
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
        // SUPER_ADMIN là bảng `system_admins`, không phải vai trò tenant.
        if role == Role::SuperAdmin {
            continue;
        }
        let name = role.as_str();
        // `custom_roles` không có unique (tenant_id, name) — Prisma cũng
        // findFirst rồi create. Không dùng ON CONFLICT: Postgres không suy ra
        // được arbiter index và câu lệnh sẽ lỗi.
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
    // 7 tài khoản đăng nhập nhanh, mỗi vai trò một tài khoản.
    let demo = [
        ("tenant.admin@smartlogi.vn", "Tenant Admin", "TENANT_ADMIN"),
        ("manager@warehouse.vn", "WH Manager", "WAREHOUSE_MANAGER"),
        ("staff@warehouse.vn", "WH Staff", "WAREHOUSE_STAFF"),
        ("dispatch@logistics.vn", "Log Manager", "LOGISTICS_MANAGER"),
        ("driver@smartlogi.vn", "Driver User", "DRIVER"),
        ("client@customer.vn", "Client User", "CUSTOMER_CLIENT"),
        ("user@smartlogi.vn", "Basic User", "TENANT_USER"),
    ];

    for (email, full_name, role) in demo {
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

        if let Some(role_id) = role_ids.get(role) {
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

    // ~400 nhân viên: 10 admin, 40 quản lý kho, 100 nhân viên kho,
    // 20 điều phối, 200 tài xế, 30 người dùng cơ bản.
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

    // Gán vai trò theo dải số thứ tự (`nv001`..`nv400`).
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

    println!("[seed] 7 tài khoản demo + 400 nhân viên");
    Ok(())
}

async fn warehouses(tx: &mut Transaction<'static, Postgres>) -> Result<()> {
    // 5 chi nhánh + 5 kho, quản lý lấy từ nhóm WAREHOUSE_MANAGER.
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

    // 5 khu mỗi kho.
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

    // 10 rack cho mỗi khu STORAGE (2 khu × 5 kho × 10 = 100 rack).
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

    // 5 hàng × 4 tầng = 20 bin mỗi rack.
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

    // ~1500 dòng tồn: mỗi sản phẩm 3 bin khác nhau.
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
    // Mỗi user DRIVER có một bản ghi drivers.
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

    // Tài khoản customer portal phải trỏ tới một client thật.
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
                               recipient_address, lat, lng, cod_amount, shipping_fee, updated_at)
           SELECT gen_random_uuid(),
                  'TRK-' || lpad(i::text, 8, '0'),
                  (SELECT id FROM clients ORDER BY name LIMIT 1 OFFSET (i % 50)),
                  (ARRAY['UNASSIGNED','UNASSIGNED','PENDING_PICKUP','IN_TRANSIT','DELIVERED','RETURNED'])[1 + (i - 1) % 6],
                  (ARRAY['Nguyễn Văn An','Trần Thị Bình','Lê Minh Châu','Phạm Quốc Dũng','Hoàng Thu Hà',
                         'Huỳnh Gia Hân','Vũ Đức Hải','Võ Thị Hạnh','Đặng Trung Hiếu','Bùi Thanh Hoa'])[1 + (i - 1) % 10],
                  '09' || lpad((10000000 + i * 137)::text, 8, '0'),
                  (ARRAY['12 Nguyễn Huệ, Quận 1','45 Lê Lợi, Quận 3','88 Cách Mạng Tháng 8, Quận 10',
                         '21 Phan Xích Long, Phú Nhuận','167 Nguyễn Văn Linh, Quận 7'])[1 + (i - 1) % 5]
                    || ', TP. Hồ Chí Minh',
                  10.762622 + ((i % 30) - 15) * 0.003,
                  106.660172 + ((i % 30) - 15) * 0.003,
                  (100000 + i * 7919) % 4900000 + 100000,
                  (15000 + i * 1031) % 135000 + 15000,
                  now()
             FROM generate_series(1, 600) AS i"#,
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

    // Tính `row_number()` trong subquery trước: Postgres không cho dùng window
    // function ngay trong biểu thức `OFFSET`.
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

    // `polygon` là PostGIS geometry nên phải dùng ST_SetSRID/ST_GeomFromGeoJSON.
    for (index, name) in [
        "Geofence kho Quận 1",
        "Geofence kho Quận 3",
        "Geofence kho Quận 10",
        "Geofence kho Phú Nhuận",
        "Geofence kho Quận 7",
    ]
    .iter()
    .enumerate()
    {
        sqlx::query(
            r#"INSERT INTO geofences (id, name, polygon, zone_type, is_active, updated_at)
               VALUES (gen_random_uuid(), $1,
                       ST_SetSRID(ST_GeomFromGeoJSON($2), 4326), 'WAREHOUSE', true, now())"#,
        )
        .bind(name)
        .bind(format!(
            r#"{{"type":"Polygon","coordinates":[[[{x},10.70],[{x2},10.70],[{x2},10.80],[{x},10.80],[{x},10.70]]]}}"#,
            x = 106.60 + index as f64 * 0.01,
            x2 = 106.65 + index as f64 * 0.01
        ))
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

    // Gắn vào 7 tài khoản demo để badge trên nav có số ngay khi đăng nhập thử
    // (tài khoản seed ngẫu nhiên thì không ai đăng nhập để thấy).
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

/// Tập bảng seed đã ghi — dùng trong test để bắt lỗi gõ sai tên bảng.
#[cfg(test)]
fn seeded_tables() -> std::collections::HashSet<&'static str> {
    WIPE_ORDER.iter().copied().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_is_never_hardcoded() {
        // Ghép chuỗi để chính test không chứa mật khẩu literal (nếu không,
        // `contains` luôn đúng và test vô nghĩa).
        let banned = [
            ["Tenant", "@", "12345"].concat(),
            ["SuperAdmin", "@", "12345"].concat(),
        ];
        // Chỉ soi phần code (bỏ khối test này).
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
}
