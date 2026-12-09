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

/// Tạo/đồng bộ role ứng dụng bằng mật khẩu từ `POSTGRES_PASSWORD`.
///
/// Không nội suy mật khẩu vào chuỗi SQL: Postgres tự sinh câu lệnh bằng
/// `format('%I', ...)`/`%L`, rồi Rust chạy đúng câu đó. Cùng cách
/// `docker-entrypoint.sh` cũ làm bằng `\gexec`.
async fn ensure_app_role(pool: &PgPool) -> anyhow::Result<()> {
    let user = std::env::var("APP_DB_USER").unwrap_or_else(|_| "smartlogi_app".to_string());
    let Some(password) = std::env::var("POSTGRES_PASSWORD")
        .ok()
        .filter(|value| !value.is_empty())
    else {
        tracing::warn!("POSTGRES_PASSWORD trống — bỏ qua tạo role ứng dụng");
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

/// Tạo bảng/index còn thiếu. Lỗi được trả về để `main` quyết định dừng hay
/// chạy tiếp (DDL lỗi ở production thường là thiếu quyền).
pub async fn ensure_platform_tables(pool: &PgPool) -> Result<(), sqlx::Error> {
    // `webhook_deliveries` thuộc lớp platform (worker ghi xuyên tenant), không
    // bật RLS — cùng thiết kế với bảng Go tạo ra.
    sqlx::query(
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
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_webhook_deliveries_status \
         ON webhook_deliveries(status)",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_webhook_deliveries_created_at \
         ON webhook_deliveries(created_at DESC)",
    )
    .execute(pool)
    .await?;

    tracing::debug!("platform tables ready");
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
            1,
            "phải có đúng một CREATE TABLE IF NOT EXISTS"
        );
        assert_eq!(
            ddl.matches("CREATE INDEX IF NOT EXISTS").count(),
            2,
            "phải có hai CREATE INDEX IF NOT EXISTS"
        );
        assert!(
            !ddl.contains("CREATE TABLE webhook_deliveries"),
            "thiếu IF NOT EXISTS sẽ hỏng lần khởi động thứ hai"
        );
    }
}
