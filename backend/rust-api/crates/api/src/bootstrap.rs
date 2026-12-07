//! Bảng phụ thuộc lớp platform mà binary Rust cần có lúc khởi động.
//!
//! `webhook-service` (Go) trước đây tự tạo `webhook_deliveries` bằng
//! `CREATE TABLE IF NOT EXISTS` trong `initDB()`. Khi gộp vào rust-api, phần
//! đó phải chạy lại ở đây — nếu không, webhook gửi được nhưng không ghi được
//! trạng thái và `/status` trả 404.
//!
//! Tất cả lệnh là idempotent: chạy lại nhiều lần không đổi dữ liệu. Không tạo
//! bảng nghiệp vụ ở đây — những bảng đó do migration Prisma/sqlx quản lý.

use sqlx::PgPool;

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
