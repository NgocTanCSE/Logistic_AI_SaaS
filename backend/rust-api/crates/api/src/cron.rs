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

//! Cron nền — thay `TasksService` của Nest (`@nestjs/schedule`).
//!
//! Binary tự chạy 2 job theo lịch trong tiến trình:
//! - **00:00 mỗi ngày**: xoá `notifications` cũ hơn 30 ngày.
//! - **06:00 mỗi ngày**: tổng hợp giao hàng của ngày hôm qua và ghi log.
//!
//! Cả hai chạy trong tiến trình `smartlogi-api` (không cần cron ngoài, không
//! cần Node). Mốc giờ tính **theo timezone riêng của từng tenant** (đọc
//! `settings_json.timezone`), không lấy tenant đầu tiên rồi áp cho tất cả.
//!
//! Các job dùng `pg_try_advisory_lock(hashtext(key))` trên một connection
//! riêng: nếu replica khác đang giữ lock thì bỏ qua nhịp đó; lock được nhả
//! tường minh sau job và tự nhả nếu connection đóng (tiến trình chết).
//!
//! Job ở đây chỉ đọc/ghi DB dưới `app.bypass_rls` (đọc xuyên tenant), giống
//! `runAsPlatform` của Nest.

use std::collections::HashMap;
use std::time::Duration;

use sqlx::{Connection, PgConnection, PgPool, Row};

use crate::state::AppState;

/// Giờ chạy job dọn thông báo (giờ tenant, mặc định Asia/Ho_Chi_Minh).
const CLEANUP_AT: (u32, u32) = (0, 0);
/// Giờ chạy job tổng hợp ngày.
const SUMMARY_AT: (u32, u32) = (6, 0);
/// Thông báo cũ hơn số ngày này thì xoá — khớp `setDate(-30)` của Nest.
const RETENTION_DAYS: i64 = 30;

#[derive(Debug, Clone, PartialEq, Eq)]
struct TenantClock {
    tenant_id: String,
    timezone: String,
    today: String,
    clock: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Summary {
    total: i64,
    delivered: i64,
    failed: i64,
    cod: f64,
}

/// Lock advisory theo session giữ trên một connection riêng (đã detach khỏi
/// pool). `release()` mở khoá tường minh; nếu future bị cancel/panic,
/// connection bị drop ⇒ socket đóng ⇒ PostgreSQL tự nhả lock.
struct JobLock {
    conn: PgConnection,
    key: String,
}

impl JobLock {
    async fn release(mut self) {
        let unlock = sqlx::query("SELECT pg_advisory_unlock(hashtext($1))")
            .bind(&self.key)
            .execute(&mut self.conn)
            .await;
        if let Err(error) = unlock {
            tracing::warn!(error = %error, key = %self.key, "cron: không nhả được advisory lock");
        }
        let _ = self.conn.close().await;
    }
}

/// Thử lấy advisory lock cho một job. Trả `Ok(None)` nếu instance khác đang
/// giữ; lỗi DB trả `Err` để caller log.
async fn try_job_lock(pool: &PgPool, key: &str) -> Result<Option<JobLock>, sqlx::Error> {
    // Detach khỏi pool để connection không quay lại pool mang theo session lock.
    let pooled = pool.acquire().await?;
    let mut conn: PgConnection = pooled.detach();
    let acquired: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock(hashtext($1))")
        .bind(key)
        .fetch_one(&mut conn)
        .await?;
    if !acquired {
        let _ = conn.close().await;
        return Ok(None);
    }
    Ok(Some(JobLock {
        conn,
        key: key.to_string(),
    }))
}

/// Chạy scheduler nền. Lỗi từng job chỉ log, không làm chết tiến trình.
pub fn spawn(state: AppState) {
    tokio::spawn(async move {
        tracing::info!(
            cleanup = %format!("{:02}:{:02}", CLEANUP_AT.0, CLEANUP_AT.1),
            summary = %format!("{:02}:{:02}", SUMMARY_AT.0, SUMMARY_AT.1),
            "cron nền đã bật"
        );

        let mut last_cleanup: HashMap<String, String> = HashMap::new();
        let mut last_summary: HashMap<String, String> = HashMap::new();

        loop {
            // Kiểm tra mỗi phút: rẻ, và tự bắt kịp nếu tiến trình ngủ/restart.
            tokio::time::sleep(Duration::from_secs(60)).await;

            let tenants = match tenant_clocks(&state.db).await {
                Ok(tenants) => tenants,
                Err(error) => {
                    tracing::error!(error = %error, "cron: không đọc được timezone tenant");
                    continue;
                }
            };

            for tenant in tenants {
                let tenant_id = tenant.tenant_id.as_str();

                if last_cleanup.get(tenant_id) != Some(&tenant.today)
                    && tenant.clock.as_str() >= time_of(CLEANUP_AT).as_str()
                {
                    last_cleanup.insert(tenant_id.to_string(), tenant.today.clone());
                    let lock_key = format!("cron:cleanup:{tenant_id}");
                    match try_job_lock(&state.db, &lock_key).await {
                        Ok(Some(lock)) => {
                            let result = cleanup_notifications(&state.db, tenant_id).await;
                            lock.release().await;
                            match result {
                                Ok(removed) => tracing::info!(
                                    tenant = %tenant_id,
                                    removed,
                                    "cron: dọn thông báo cũ"
                                ),
                                Err(error) => {
                                    tracing::error!(tenant = %tenant_id, error = %error, "cron: dọn thông báo lỗi")
                                }
                            }
                        }
                        Ok(None) => tracing::debug!(
                            tenant = %tenant_id,
                            job = "cleanup",
                            "cron: instance khác đang giữ lock; bỏ qua"
                        ),
                        Err(error) => {
                            tracing::error!(tenant = %tenant_id, error = %error, "cron: lỗi lấy advisory lock cleanup")
                        }
                    }
                }

                if last_summary.get(tenant_id) != Some(&tenant.today)
                    && tenant.clock.as_str() >= time_of(SUMMARY_AT).as_str()
                {
                    last_summary.insert(tenant_id.to_string(), tenant.today.clone());
                    let lock_key = format!("cron:daily_summary:{tenant_id}:{}", tenant.today);
                    match try_job_lock(&state.db, &lock_key).await {
                        Ok(Some(lock)) => {
                            let result = daily_summary(
                                &state.db,
                                tenant_id,
                                &tenant.timezone,
                                &tenant.today,
                            )
                            .await;
                            lock.release().await;
                            match result {
                                Ok(summary) => tracing::info!(
                                    tenant = %tenant_id,
                                    timezone = %tenant.timezone,
                                    date = %tenant.today,
                                    total = summary.total,
                                    delivered = summary.delivered,
                                    failed = summary.failed,
                                    cod = summary.cod,
                                    "cron: tổng hợp giao hàng hôm qua"
                                ),
                                Err(error) => {
                                    tracing::error!(tenant = %tenant_id, error = %error, "cron: tổng hợp lỗi")
                                }
                            }
                        }
                        Ok(None) => tracing::debug!(
                            tenant = %tenant_id,
                            job = "daily_summary",
                            "cron: instance khác đang giữ lock; bỏ qua"
                        ),
                        Err(error) => {
                            tracing::error!(tenant = %tenant_id, error = %error, "cron: lỗi lấy advisory lock daily_summary")
                        }
                    }
                }
            }
        }
    });
}

fn time_of((hour, minute): (u32, u32)) -> String {
    format!("{hour:02}:{minute:02}")
}

/// Danh sách tenant đang hoạt động kèm ngày/giờ hiện tại **theo timezone
/// riêng** của từng tenant. Timezone cấu hình sai/không tồn tại được thay
/// bằng `Asia/Ho_Chi_Minh` thay vì làm hỏng cả vòng lặp của mọi tenant.
async fn tenant_clocks(pool: &PgPool) -> Result<Vec<TenantClock>, sqlx::Error> {
    let rows: Vec<(String, String, String, String)> = sqlx::query_as(
        r#"SELECT t.id,
                  tz.name,
                  to_char(now() AT TIME ZONE tz.name, 'YYYY-MM-DD'),
                  to_char(now() AT TIME ZONE tz.name, 'HH24:MI')
             FROM public."Tenant" t
             CROSS JOIN LATERAL (
               SELECT CASE
                 WHEN tz_in.name IS NOT NULL THEN tz_in.name
                 ELSE 'Asia/Ho_Chi_Minh'
               END AS name
                 FROM (
                   SELECT candidate.name
                     FROM (
                       SELECT COALESCE(
                         NULLIF(t.settings_json::jsonb ->> 'timezone', ''),
                         'Asia/Ho_Chi_Minh'
                       ) AS name
                     ) candidate
                     JOIN pg_timezone_names z ON z.name = candidate.name
                 ) tz_in
               UNION ALL
               SELECT 'Asia/Ho_Chi_Minh'
               WHERE NOT EXISTS (
                 SELECT 1
                   FROM pg_timezone_names z
                  WHERE z.name = COALESCE(
                    NULLIF(t.settings_json::jsonb ->> 'timezone', ''),
                    'Asia/Ho_Chi_Minh'
                  )
               )
               LIMIT 1
             ) tz
            WHERE t.deleted_at IS NULL
            ORDER BY t.id"#,
    )
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|(tenant_id, timezone, today, clock)| TenantClock {
            tenant_id,
            timezone,
            today,
            clock,
        })
        .collect())
}

/// Xoá thông báo cũ hơn `RETENTION_DAYS` của một tenant. Trả số dòng đã xoá.
async fn cleanup_notifications(pool: &PgPool, tenant_id: &str) -> Result<u64, sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT set_config('app.bypass_rls', 'on', true)")
        .execute(&mut *tx)
        .await?;

    let result = sqlx::query(
        "DELETE FROM public.notifications \
          WHERE tenant_id = $1 \
            AND created_at < now() - make_interval(days => $2)",
    )
    .bind(tenant_id)
    .bind(RETENTION_DAYS as i32)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(result.rows_affected())
}

/// Tổng hợp `deliveries` của ngày hôm trước **trong phạm vi một tenant**.
///
/// `today` là ngày theo timezone tenant; biên ngày được quy đổi từ giờ địa
/// phương sang UTC (cột `created_at` là timestamp không múi giờ lưu UTC) rồi
/// lọc thêm `tenant_id` để không gộp chéo tenant.
async fn daily_summary(
    pool: &PgPool,
    tenant_id: &str,
    timezone: &str,
    today: &str,
) -> Result<Summary, sqlx::Error> {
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
            WHERE tenant_id = $1
              AND created_at >= (($3::date - 1)::timestamp AT TIME ZONE $2) AT TIME ZONE 'UTC'
              AND created_at < ($3::date::timestamp AT TIME ZONE $2) AT TIME ZONE 'UTC'"#,
    )
    .bind(tenant_id)
    .bind(timezone)
    .bind(today)
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;

    Ok(Summary {
        total: row.try_get("total").unwrap_or(0),
        delivered: row.try_get("delivered").unwrap_or(0),
        failed: row.try_get("failed").unwrap_or(0),
        cod: row.try_get("cod").unwrap_or(0.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn cleanup_test_data(
        pool: &PgPool,
        deliveries: &[&String],
        orders: &[&String],
        trips: &[&String],
        tenants: &[&String],
    ) {
        let ids = |values: &[&String]| -> Vec<String> {
            values.iter().map(|value| value.to_string()).collect()
        };
        let _ = sqlx::query("DELETE FROM public.deliveries WHERE id = ANY($1)")
            .bind(ids(deliveries))
            .execute(pool)
            .await;
        let _ = sqlx::query("DELETE FROM public.orders WHERE id = ANY($1)")
            .bind(ids(orders))
            .execute(pool)
            .await;
        let _ = sqlx::query("DELETE FROM public.trips WHERE id = ANY($1)")
            .bind(ids(trips))
            .execute(pool)
            .await;
        let _ = sqlx::query("DELETE FROM public.\"Tenant\" WHERE id = ANY($1)")
            .bind(ids(tenants))
            .execute(pool)
            .await;
    }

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

    #[test]
    fn lock_keys_include_tenant_and_day_scope() {
        let cleanup = format!("cron:cleanup:{}", "tenant-a");
        let summary = format!("cron:daily_summary:{}:{}", "tenant-a", "2026-12-19");
        assert_ne!(cleanup, summary);
        assert!(summary.contains("tenant-a"));
        assert!(summary.contains("2026-12-19"));
    }

    /// Test DB thật: hai connection tranh advisory lock; lock nhả khi release
    /// và khi connection bị đóng.
    #[tokio::test]
    async fn advisory_lock_excludes_second_instance_and_releases() {
        let Ok(url) = std::env::var("TEST_DATABASE_URL") else {
            eprintln!("bỏ qua test DB: thiếu TEST_DATABASE_URL");
            return;
        };
        let pool = PgPool::connect(&url).await.expect("kết nối test DB");
        let key = format!("test-cron-lock-{}", uuid::Uuid::new_v4());

        let lock = try_job_lock(&pool, &key)
            .await
            .expect("lấy lock lần đầu")
            .expect("lock lần đầu phải thành công");
        assert!(
            try_job_lock(&pool, &key)
                .await
                .expect("thử lock lần hai")
                .is_none(),
            "connection thứ hai không được giữ cùng lock"
        );

        lock.release().await;
        let reacquired = try_job_lock(&pool, &key)
            .await
            .expect("thử lock sau release")
            .expect("sau release phải lấy lại được");
        reacquired.release().await;

        // Connection chết giữa chừng: giữ lock rồi drop connection (không release).
        let held = try_job_lock(&pool, &key)
            .await
            .expect("thử lock lần ba")
            .expect("phải lấy được lock trước khi drop");
        drop(held);
        let mut reacquired = None;
        for _ in 0..20 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if let Some(lock) = try_job_lock(&pool, &key).await.expect("thử lock sau drop") {
                reacquired = Some(lock);
                break;
            }
        }
        let reacquired = reacquired.expect("lock phải tự nhả khi connection đóng");
        reacquired.release().await;

        pool.close().await;
    }

    /// Test DB thật: mỗi tenant có timezone/ngày riêng và summary lọc đúng
    /// tenant, đúng biên ngày theo timezone.
    #[tokio::test]
    async fn per_tenant_clock_and_summary_are_isolated() {
        let Ok(url) = std::env::var("TEST_DATABASE_URL") else {
            eprintln!("bỏ qua test DB: thiếu TEST_DATABASE_URL");
            return;
        };
        let pool = PgPool::connect(&url).await.expect("kết nối test DB");
        let suffix = uuid::Uuid::new_v4().simple().to_string();
        let tenant_a = format!("test-m2-a-{suffix}");
        let tenant_b = format!("test-m2-b-{suffix}");
        let trip_a = format!("test-trip-a-{suffix}");
        let trip_b = format!("test-trip-b-{suffix}");
        let order_a = format!("test-order-a-{suffix}");
        let order_b = format!("test-order-b-{suffix}");
        let delivery_a = format!("test-delivery-a-{suffix}");
        let delivery_b = format!("test-delivery-b-{suffix}");

        cleanup_test_data(
            &pool,
            &[&delivery_a, &delivery_b],
            &[&order_a, &order_b],
            &[&trip_a, &trip_b],
            &[&tenant_a, &tenant_b],
        )
        .await;

        for (tenant_id, timezone) in [
            (&tenant_a, "Asia/Ho_Chi_Minh"),
            (&tenant_b, "America/New_York"),
        ] {
            let settings = format!(r#"{{"timezone":"{timezone}"}}"#);
            sqlx::query(
                r#"INSERT INTO public."Tenant"
                     (id, name, slug, db_schema_name, status, settings_json, created_at, updated_at)
                   VALUES ($1, $1, $1, $1, 'ACTIVE', $2, now(), now())"#,
            )
            .bind(tenant_id)
            .bind(&settings)
            .execute(&pool)
            .await
            .expect("tạo tenant test");
        }

        let clocks = tenant_clocks(&pool).await.expect("đọc clock tenant");
        let clock_a = clocks
            .iter()
            .find(|item| item.tenant_id == tenant_a)
            .expect("có tenant A");
        let clock_b = clocks
            .iter()
            .find(|item| item.tenant_id == tenant_b)
            .expect("có tenant B");
        assert_eq!(clock_a.timezone, "Asia/Ho_Chi_Minh");
        assert_eq!(clock_b.timezone, "America/New_York");

        // Tạo trip/order/delivery tối thiểu cho cả hai tenant. Cột created_at
        // là timestamp UTC không múi giờ.
        let mut tx = pool.begin().await.expect("mở tx");
        sqlx::query("SELECT set_config('app.bypass_rls', 'on', true)")
            .execute(&mut *tx)
            .await
            .expect("bypass rls");
        let inserted = async {
            for (tenant_id, trip_id, order_id) in [
                (&tenant_a, &trip_a, &order_a),
                (&tenant_b, &trip_b, &order_b),
            ] {
                sqlx::query(
                    "INSERT INTO public.trips \
                       (id, trip_code, status, created_at, updated_at, tenant_id) \
                     VALUES ($1, $1, 'IN_PROGRESS', now(), now(), $2)",
                )
                .bind(trip_id)
                .bind(tenant_id)
                .execute(&mut *tx)
                .await?;
                sqlx::query(
                    "INSERT INTO public.orders \
                       (id, tracking_code, status, recipient_name, recipient_phone, \
                        recipient_address, shipping_fee, created_at, updated_at, tenant_id) \
                     VALUES ($1, $1, 'DELIVERED', 'Test', '0900000000', 'Test', 0, now(), now(), $2)",
                )
                .bind(order_id)
                .bind(tenant_id)
                .execute(&mut *tx)
                .await?;
            }
            // Delivery tenant A: 2026-12-18 10:00 giờ VN = 2026-12-18 03:00 UTC
            sqlx::query(
                "INSERT INTO public.deliveries \
                   (id, trip_id, order_id, stop_sequence, stop_type, status, \
                    customer_name, customer_phone, delivery_address, lat, lng, \
                    cod_amount_collected, created_at, updated_at, tenant_id) \
                 VALUES ($1, $2, $3, 1, 'DELIVERY', 'DELIVERED', 'A', '0900000000', \
                         'Addr', 0, 0, 100000, TIMESTAMP '2026-12-18 03:00:00', now(), $4)",
            )
            .bind(&delivery_a)
            .bind(&trip_a)
            .bind(&order_a)
            .bind(&tenant_a)
            .execute(&mut *tx)
            .await?;
            // Delivery tenant B: 2026-12-18 10:00 giờ New York (UTC-5) =
            // 2026-12-18 15:00 UTC (vẫn thuộc ngày 18 theo timezone NY).
            sqlx::query(
                "INSERT INTO public.deliveries \
                   (id, trip_id, order_id, stop_sequence, stop_type, status, \
                    customer_name, customer_phone, delivery_address, lat, lng, \
                    cod_amount_collected, created_at, updated_at, tenant_id) \
                 VALUES ($1, $2, $3, 1, 'DELIVERY', 'FAILED', 'B', '0900000000', \
                         'Addr', 0, 0, 50000, TIMESTAMP '2026-12-18 15:00:00', now(), $4)",
            )
            .bind(&delivery_b)
            .bind(&trip_b)
            .bind(&order_b)
            .bind(&tenant_b)
            .execute(&mut *tx)
            .await?;
            Ok::<(), sqlx::Error>(())
        }
        .await;
        if let Err(error) = inserted {
            let _ = tx.rollback().await;
            cleanup_test_data(
                &pool,
                &[&delivery_a, &delivery_b],
                &[&order_a, &order_b],
                &[&trip_a, &trip_b],
                &[&tenant_a, &tenant_b],
            )
            .await;
            panic!("chèn dữ liệu test lỗi: {error}");
        }
        tx.commit().await.expect("commit dữ liệu test");

        let summary_a = daily_summary(&pool, &tenant_a, "Asia/Ho_Chi_Minh", "2026-12-19")
            .await
            .expect("summary A");
        let summary_b = daily_summary(&pool, &tenant_b, "America/New_York", "2026-12-19")
            .await
            .expect("summary B");

        assert_eq!(summary_a.total, 1, "tenant A chỉ thấy delivery của A");
        assert_eq!(summary_a.delivered, 1);
        assert_eq!(summary_a.failed, 0);
        assert!((summary_a.cod - 100000.0).abs() < 0.01);

        assert_eq!(summary_b.total, 1, "tenant B chỉ thấy delivery của B");
        assert_eq!(summary_b.delivered, 0);
        assert_eq!(summary_b.failed, 1);
        assert!((summary_b.cod - 50000.0).abs() < 0.01);

        cleanup_test_data(
            &pool,
            &[&delivery_a, &delivery_b],
            &[&order_a, &order_b],
            &[&trip_a, &trip_b],
            &[&tenant_a, &tenant_b],
        )
        .await;
        pool.close().await;
    }
}
