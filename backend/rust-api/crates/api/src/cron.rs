//! Cron nền — thay `TasksService` của Nest (`@nestjs/schedule`).
//!
//! Nest có 2 job và Rust chưa có scheduler nào, nên hai việc này âm thầm mất:
//! - **00:00 mỗi ngày**: xoá `notifications` cũ hơn 30 ngày.
//! - **06:00 mỗi ngày**: tổng hợp giao hàng của ngày hôm trước và ghi log.
//!
//! Cả hai chạy trong tiến trình `smartlogi-api` (không cần cron ngoài, không
//! cần Node). Mốc giờ neo theo **timezone tenant** như các KPI "hôm nay" —
//! nếu dùng UTC thì job 06:00 sẽ chạy lúc 13:00 giờ Việt Nam.
//!
//! Job ở đây chỉ đọc/ghi DB nên chạy dưới `app.bypass_rls` (đọc xuyên tenant),
//! giống `runAsPlatform` của Nest.

use std::time::Duration;

use sqlx::{PgPool, Row};

use crate::state::AppState;

/// Giờ chạy job dọn thông báo (giờ tenant, mặc định Asia/Ho_Chi_Minh).
const CLEANUP_AT: (u32, u32) = (0, 0);
/// Giờ chạy job tổng hợp ngày.
const SUMMARY_AT: (u32, u32) = (6, 0);
/// Thông báo cũ hơn số ngày này thì xoá — khớp `setDate(-30)` của Nest.
const RETENTION_DAYS: i64 = 30;

/// Chạy scheduler nền. Lỗi từng job chỉ log, không làm chết tiến trình.
pub fn spawn(state: AppState) {
    tokio::spawn(async move {
        tracing::info!(
            cleanup = %format!("{:02}:{:02}", CLEANUP_AT.0, CLEANUP_AT.1),
            summary = %format!("{:02}:{:02}", SUMMARY_AT.0, SUMMARY_AT.1),
            "cron nền đã bật"
        );

        let mut last_cleanup: Option<String> = None;
        let mut last_summary: Option<String> = None;

        loop {
            // Kiểm tra mỗi phút: rẻ, và tự bắt kịp nếu tiến trình ngủ/restart.
            tokio::time::sleep(Duration::from_secs(60)).await;

            // Giờ đọc từ Postgres theo timezone tenant, không theo TZ của
            // container: container mặc định UTC, job 06:00 sẽ chạy lúc 13:00 VN.
            let Ok((today, clock)) = tenant_clock(&state.db).await else {
                continue;
            };

            if last_cleanup.as_deref() != Some(today.as_str())
                && clock.as_str() >= time_of(CLEANUP_AT).as_str()
            {
                last_cleanup = Some(today.clone());
                match cleanup_notifications(&state.db).await {
                    Ok(removed) => tracing::info!(removed, "cron: dọn thông báo cũ"),
                    Err(error) => tracing::error!(error = %error, "cron: dọn thông báo lỗi"),
                }
            }

            if last_summary.as_deref() != Some(today.as_str())
                && clock.as_str() >= time_of(SUMMARY_AT).as_str()
            {
                last_summary = Some(today.clone());
                match daily_summary(&state.db, &today).await {
                    Ok((total, delivered, failed, cod)) => tracing::info!(
                        total,
                        delivered,
                        failed,
                        cod,
                        "cron: tổng hợp giao hàng hôm qua"
                    ),
                    Err(error) => tracing::error!(error = %error, "cron: tổng hợp lỗi"),
                }
            }
        }
    });
}

fn time_of((hour, minute): (u32, u32)) -> String {
    format!("{hour:02}:{minute:02}")
}

/// Ngày + giờ hiện tại theo timezone của tenant.
///
/// Lấy `settings_json.timezone` của tenant đầu tiên (một schema `public` dùng
/// chung), mặc định `Asia/Ho_Chi_Minh`. Postgres đã kiểm tên tz hợp lệ; tên
/// sai sẽ lỗi và vòng lặp bỏ qua một nhịp.
async fn tenant_clock(pool: &PgPool) -> Result<(String, String), sqlx::Error> {
    let timezone: Option<String> = sqlx::query_scalar(
        r#"SELECT COALESCE(
             NULLIF(settings_json::jsonb ->> 'timezone', ''),
             'Asia/Ho_Chi_Minh'
           )
           FROM public."Tenant" WHERE deleted_at IS NULL ORDER BY created_at LIMIT 1"#,
    )
    .fetch_optional(pool)
    .await?;
    let timezone = timezone.unwrap_or_else(|| "Asia/Ho_Chi_Minh".to_string());

    let (today, clock): (String, String) = sqlx::query_as(
        "SELECT to_char(now() AT TIME ZONE $1, 'YYYY-MM-DD'), \
                to_char(now() AT TIME ZONE $1, 'HH24:MI')",
    )
    .bind(&timezone)
    .fetch_one(pool)
    .await?;

    Ok((today, clock))
}

/// Xoá thông báo cũ hơn `RETENTION_DAYS`. Trả số dòng đã xoá.
async fn cleanup_notifications(pool: &PgPool) -> Result<u64, sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT set_config('app.bypass_rls', 'on', true)")
        .execute(&mut *tx)
        .await?;

    let result = sqlx::query(&format!(
        "DELETE FROM public.notifications \
          WHERE created_at < now() - interval '{RETENTION_DAYS} days'"
    ))
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(result.rows_affected())
}

/// Tổng hợp `deliveries` của ngày hôm trước: tổng, giao thành công, thất bại,
/// COD đã thu. Trả tuple để `tracing` ghi một dòng, không cần bảng riêng.
async fn daily_summary(pool: &PgPool, today: &str) -> Result<(i64, i64, i64, f64), sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT set_config('app.bypass_rls', 'on', true)")
        .execute(&mut *tx)
        .await?;

    let row = sqlx::query(
        r#"SELECT count(*)::int8 AS total,
                  count(*) FILTER (WHERE status = 'DELIVERED')::int8 AS delivered,
                  count(*) FILTER (WHERE status = 'FAILED')::int8 AS failed,
                  COALESCE(sum(cod_amount_collected), 0)::float8 AS cod
             FROM public.deliveries
            WHERE created_at >= ($1::date - 1)::timestamp
              AND created_at < $1::date::timestamp"#,
    )
    .bind(today)
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;

    Ok((
        row.try_get("total").unwrap_or(0),
        row.try_get("delivered").unwrap_or(0),
        row.try_get("failed").unwrap_or(0),
        row.try_get("cod").unwrap_or(0.0),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_matches_the_nest_jobs() {
        assert_eq!(CLEANUP_AT, (0, 0), "Nest: EVERY_DAY_AT_MIDNIGHT");
        assert_eq!(SUMMARY_AT, (6, 0), "Nest: EVERY_DAY_AT_6AM");
        assert_eq!(RETENTION_DAYS, 30, "Nest: setDate(-30)");
    }

    #[test]
    fn time_values_are_valid() {
        assert_eq!(time_of(CLEANUP_AT), "00:00");
        assert_eq!(time_of(SUMMARY_AT), "06:00");
    }
}
