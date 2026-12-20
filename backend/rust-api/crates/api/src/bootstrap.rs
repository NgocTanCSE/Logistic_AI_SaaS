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

//! Bảng phụ thuộc lớp platform mà binary Rust cần có lúc khởi động.
//!
//! `webhook-service` (Go) trước đây tự tạo `webhook_deliveries` bằng
//! `CREATE TABLE IF NOT EXISTS` trong `initDB()`. Khi gộp vào rust-api, phần
//! đó phải chạy lại ở đây — nếu không, webhook gửi được nhưng không ghi được
//! trạng thái và `/status` trả 404.
//!
//! Tất cả lệnh là idempotent: chạy lại nhiều lần không đổi dữ liệu. Không tạo
//! bảng nghiệp vụ ở đây — những bảng đó do `migrations/*.sql` quản lý.

use sqlx::PgPool;

/// Migration nhúng vào binary. Đường dẫn tính từ `crates/api/Cargo.toml`.
static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations");

/// Tạo role ứng dụng (`smartlogi_app`) nếu chưa có, rồi áp migration.
///
/// Vì sao phải tạo role **trước** migration: migration RLS cấp `GRANT` cho
/// `smartlogi_app`; role chưa tồn tại thì khối `IF EXISTS` bỏ qua, DB mới sẽ
/// không có quyền đọc/ghi và API trả 500 ngay request đầu.
pub async fn run_migrations(pool: &PgPool) -> anyhow::Result<()> {
    ensure_app_role(pool).await?;
    adopt_prisma_history(pool).await?;
    MIGRATOR.run(pool).await?;
    tracing::info!("migrations applied");
    Ok(())
}

/// Tạo/đồng bộ role ứng dụng bằng `APP_DB_PASSWORD` (fallback
/// `POSTGRES_PASSWORD` cho môi trường dev cũ).
///
/// Không nội suy mật khẩu vào chuỗi SQL: Postgres tự sinh câu lệnh bằng
/// `format('%I', ...)`/`%L`, rồi Rust chạy đúng câu đó. Cùng cách
/// `docker-entrypoint.sh` cũ làm bằng `\gexec`. Không log mật khẩu.
async fn ensure_app_role(pool: &PgPool) -> anyhow::Result<()> {
    let user = std::env::var("APP_DB_USER").unwrap_or_else(|_| "smartlogi_app".to_string());
    let app_password = std::env::var("APP_DB_PASSWORD")
        .ok()
        .filter(|value| !value.is_empty());
    let Some(password) = app_password.or_else(|| {
        std::env::var("POSTGRES_PASSWORD")
            .ok()
            .filter(|value| !value.is_empty())
    }) else {
        tracing::warn!("APP_DB_PASSWORD/POSTGRES_PASSWORD trống — bỏ qua tạo role ứng dụng");
        return Ok(());
    };

    let create: Option<String> = sqlx::query_scalar(
        r#"SELECT format('CREATE ROLE %I LOGIN PASSWORD %L NOSUPERUSER NOCREATEDB NOCREATEROLE NOBYPASSRLS', $1, $2)
           WHERE NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = $1)"#,
    )
    .bind(&user)
    .bind(&password)
    .fetch_optional(pool)
    .await?;
    if let Some(sql) = create {
        sqlx::query(&sql).execute(pool).await?;
        tracing::info!(role = %user, "đã tạo role ứng dụng (RLS enforced)");
    }

    let alter: Option<String> = sqlx::query_scalar(
        r#"SELECT format('ALTER ROLE %I WITH LOGIN PASSWORD %L NOSUPERUSER NOCREATEDB NOCREATEROLE NOBYPASSRLS', $1, $2)
           WHERE EXISTS (SELECT 1 FROM pg_roles WHERE rolname = $1)"#,
    )
    .bind(&user)
    .bind(&password)
    .fetch_optional(pool)
    .await?;
    if let Some(sql) = alter {
        sqlx::query(&sql).execute(pool).await?;
    }
    Ok(())
}

/// DB tạo bởi Prisma đã có schema nhưng chưa có `_sqlx_migrations`. Chạy lại
/// baseline sẽ lỗi `relation already exists`, nên ghi nhận các version Prisma
/// đã áp là đã áp với sqlx (checksum lấy từ chính file SQL nhúng trong binary).
async fn adopt_prisma_history(pool: &PgPool) -> anyhow::Result<()> {
    let has_prisma: Option<String> =
        sqlx::query_scalar("SELECT to_regclass('public._prisma_migrations')::text")
            .fetch_one(pool)
            .await?;
    if has_prisma.is_none() {
        return Ok(());
    }

    // Bảng của sqlx phải tồn tại trước khi ghi; tạo đúng DDL sqlx dùng để
    // `Migrator::run` không phải tạo lại (nó dùng IF NOT EXISTS).
    sqlx::query(
        r#"CREATE TABLE IF NOT EXISTS _sqlx_migrations (
             version BIGINT PRIMARY KEY,
             description TEXT NOT NULL,
             installed_on TIMESTAMPTZ NOT NULL DEFAULT now(),
             success BOOLEAN NOT NULL,
             checksum BYTEA NOT NULL,
             execution_time BIGINT NOT NULL
           )"#,
    )
    .execute(pool)
    .await?;

    let applied: Vec<String> = sqlx::query_scalar(
        r#"SELECT migration_name FROM public._prisma_migrations
            WHERE finished_at IS NOT NULL AND rolled_back_at IS NULL"#,
    )
    .fetch_all(pool)
    .await?;

    let mut adopted = 0_usize;
    for name in applied {
        let Some((version_raw, _rest)) = name.split_once('_') else {
            continue;
        };
        let Ok(version) = version_raw.parse::<i64>() else {
            continue;
        };
        let Some(migration) = MIGRATOR.iter().find(|item| item.version == version) else {
            continue;
        };

        let result = sqlx::query(
            r#"INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
               VALUES ($1, $2, true, $3, -1)
               ON CONFLICT (version) DO NOTHING"#,
        )
        .bind(version)
        .bind(migration.description.as_ref())
        .bind(migration.checksum.as_ref())
        .execute(pool)
        .await?;
        adopted += result.rows_affected() as usize;
    }

    if adopted > 0 {
        tracing::info!(adopted, "đã adopt lịch sử migration Prisma");
    }
    Ok(())
}

async fn relation_exists(pool: &PgPool, relation: &str) -> Result<bool, sqlx::Error> {
    let exists: Option<String> = sqlx::query_scalar("SELECT to_regclass($1)::text")
        .bind(relation)
        .fetch_one(pool)
        .await?;
    Ok(exists.is_some())
}

async fn ensure_relation(
    pool: &PgPool,
    relation: &str,
    ddl: &str,
    created: &mut bool,
) -> Result<(), sqlx::Error> {
    if relation_exists(pool, relation).await? {
        return Ok(());
    }
    sqlx::query(ddl).execute(pool).await?;
    *created = true;
    Ok(())
}

/// Tạo bảng/index còn thiếu. Lỗi được trả về để `main` quyết định dừng hay
/// chạy tiếp (DDL lỗi ở production thường là thiếu quyền).
///
/// `db-migrator` chạy bằng role owner nên tạo được cả bảng cũ lẫn bảng mới;
/// runtime API dùng role app (không sở hữu bảng, sau Task 16 còn bị thu hồi
/// `CREATE`) nên chỉ cần kiểm tra tồn tại, không chạy lại DDL khi bảng đã có.
pub async fn ensure_platform_tables(pool: &PgPool) -> Result<(), sqlx::Error> {
    let mut created = false;

    // `webhook_deliveries` thuộc lớp platform (worker ghi xuyên tenant), không
    // bật RLS — cùng thiết kế với bảng Go tạo ra.
    ensure_relation(
        pool,
        "public.webhook_deliveries",
        r#"CREATE TABLE IF NOT EXISTS webhook_deliveries (
             id UUID PRIMARY KEY,
             webhook_id UUID NOT NULL,
             url TEXT NOT NULL,
             event VARCHAR(100) NOT NULL,
             status VARCHAR(20) NOT NULL DEFAULT 'PENDING',
             attempts INT NOT NULL DEFAULT 0,
             max_retries INT NOT NULL DEFAULT 5,
             last_status_code INT,
             last_error TEXT,
             idempotency_key VARCHAR(255),
             created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
             last_attempted_at TIMESTAMPTZ,
             completed_at TIMESTAMPTZ
           )"#,
        &mut created,
    )
    .await?;

    ensure_relation(
        pool,
        "public.idx_webhook_deliveries_status",
        "CREATE INDEX IF NOT EXISTS idx_webhook_deliveries_status \
         ON webhook_deliveries(status)",
        &mut created,
    )
    .await?;

    ensure_relation(
        pool,
        "public.idx_webhook_deliveries_created_at",
        "CREATE INDEX IF NOT EXISTS idx_webhook_deliveries_created_at \
         ON webhook_deliveries(created_at DESC)",
        &mut created,
    )
    .await?;

    // Fixed-window rate limit dùng chung giữa các replica. `expires_at` cho
    // phép dọn entry hết hạn bằng index mà không cần lưu window trong client.
    ensure_relation(
        pool,
        "public.rate_limit_buckets",
        r#"CREATE TABLE IF NOT EXISTS rate_limit_buckets (
             key TEXT PRIMARY KEY,
             window_start TIMESTAMPTZ NOT NULL,
             count INT NOT NULL DEFAULT 0,
             expires_at TIMESTAMPTZ NOT NULL,
             updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
           )"#,
        &mut created,
    )
    .await?;

    ensure_relation(
        pool,
        "public.idx_rate_limit_buckets_expires_at",
        "CREATE INDEX IF NOT EXISTS idx_rate_limit_buckets_expires_at \
         ON rate_limit_buckets(expires_at)",
        &mut created,
    )
    .await?;

    // Khoá idempotency của webhook dùng chung giữa các replica. `scope` hiện
    // là URL đích (khoá chỉ có hiệu lực trong cùng đích gửi); TTL 24 giờ khớp
    // bản in-memory cũ.
    ensure_relation(
        pool,
        "public.webhook_idempotency",
        r#"CREATE TABLE IF NOT EXISTS webhook_idempotency (
             scope TEXT NOT NULL,
             idempotency_key TEXT NOT NULL,
             reserved_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
             completed_at TIMESTAMPTZ,
             expires_at TIMESTAMPTZ NOT NULL,
             PRIMARY KEY (scope, idempotency_key)
           )"#,
        &mut created,
    )
    .await?;

    ensure_relation(
        pool,
        "public.idx_webhook_idempotency_expires_at",
        "CREATE INDEX IF NOT EXISTS idx_webhook_idempotency_expires_at \
         ON webhook_idempotency(expires_at)",
        &mut created,
    )
    .await?;

    // Bảng mới tạo sau khi migration cấp quyền đã chạy: cấp DML cho role app
    // (không cấp CREATE). Bỏ qua lặng lẽ nếu role chưa tồn tại (DB mới sẽ được
    // migration cấp quyền sau khi `ensure_app_role` tạo role).
    if created {
        let app_user = std::env::var("APP_DB_USER").unwrap_or_else(|_| "smartlogi_app".to_string());
        let grant: Option<String> = sqlx::query_scalar(
            r#"SELECT format(
                 'GRANT SELECT, INSERT, UPDATE, DELETE ON webhook_deliveries, rate_limit_buckets, webhook_idempotency TO %I',
                 $1
               )
               WHERE EXISTS (SELECT 1 FROM pg_roles WHERE rolname = $1)"#,
        )
        .bind(&app_user)
        .fetch_optional(pool)
        .await?;
        if let Some(sql) = grant {
            sqlx::query(&sql).execute(pool).await?;
        }
    }

    tracing::debug!(created, "platform tables ready");
    Ok(())
}

#[cfg(test)]
mod tests {
    /// Câu DDL phải idempotent — nếu thiếu `IF NOT EXISTS`, lần khởi động thứ
    /// hai sẽ lỗi `relation already exists` và service không lên được.
    #[test]
    fn statements_are_idempotent() {
        // Chỉ đếm trong thân hàm: doc comment và test nhắc lại chuỗi DDL nên
        // đếm cả file sẽ ra số sai.
        let source = include_str!("bootstrap.rs");
        let ddl = source
            .split_once("pub async fn ensure_platform_tables")
            .map(|(_, rest)| rest)
            .map(|rest| rest.split("#[cfg(test)]").next().unwrap_or(rest))
            .unwrap_or_default();
        assert_eq!(
            ddl.matches("CREATE TABLE IF NOT EXISTS").count(),
            3,
            "phải có đúng ba CREATE TABLE IF NOT EXISTS (webhook + rate limit + idempotency)"
        );
        assert_eq!(
            ddl.matches("CREATE INDEX IF NOT EXISTS").count(),
            4,
            "phải có bốn CREATE INDEX IF NOT EXISTS"
        );
        assert!(
            !ddl.contains("CREATE TABLE webhook_deliveries"),
            "thiếu IF NOT EXISTS sẽ hỏng lần khởi động thứ hai"
        );
    }
}
