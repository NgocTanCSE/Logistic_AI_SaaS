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

//! Rate limit cửa sổ cố định, lưu trong PostgreSQL để nhiều replica dùng chung.
//!
//! Bảng `public.rate_limit_buckets` (tạo idempotent trong `bootstrap.rs`) giữ
//! `(key, window_start, count, expires_at)`. Mỗi lần `check` là một câu
//! `INSERT ... ON CONFLICT DO UPDATE` nguyên tử, nên hai instance nhận request
//! cùng IP/cùng lúc vẫn đếm đúng một bộ đếm.
//!
//! `check` giữ nguyên chữ ký đồng bộ để `routes/auth.rs::throttle` không phải
//! đổi. Trong runtime multi-thread (mặc định của binary) nó dùng
//! `block_in_place` + `Handle::block_on`; trên runtime current-thread (chủ yếu
//! test) nó mở một kết nối riêng trên thread phụ để không deadlock reactor.
//! DB lỗi/hết thời gian chờ ⇒ **fail-closed** (từ chối request) kèm log rõ.
//!
//! `RateLimiter::new()` giữ backend in-memory chỉ cho test không có DB (các
//! constructor `AppState` trong test dùng nó). Production dùng
//! `RateLimiter::with_pool`.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use sqlx::PgPool;

/// Trần số key giữ trong bộ nhớ của backend test.
const MAX_BUCKETS: usize = 10_000;
/// Giới hạn thời gian một lần đọc/ghi bucket DB — tránh treo worker auth.
const DB_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug)]
struct Window {
    start: Instant,
    count: u32,
}

#[derive(Debug)]
enum Backend {
    /// Chỉ dùng cho test/không có DB. Không chia sẻ giữa các replica.
    Memory(Mutex<HashMap<String, Window>>),
    Postgres(PgPool),
}

/// Trả `true` nếu request được chấp nhận, `false` nếu vượt giới hạn.
#[derive(Debug)]
pub struct RateLimiter {
    backend: Backend,
}

impl Default for RateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

impl RateLimiter {
    /// Backend in-memory — chỉ dùng cho test/đường dựng state không có DB.
    pub fn new() -> Self {
        Self {
            backend: Backend::Memory(Mutex::new(HashMap::new())),
        }
    }

    /// Backend PostgreSQL dùng chung cho mọi replica.
    pub fn with_pool(pool: PgPool) -> Self {
        Self {
            backend: Backend::Postgres(pool),
        }
    }

    /// Lấy mutex, **không panic** khi mutex bị poison.
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Window>> {
        match &self.backend {
            Backend::Memory(buckets) => match buckets.lock() {
                Ok(guard) => guard,
                Err(poisoned) => {
                    tracing::warn!("rate limiter mutex bị poison; dùng lại dữ liệu đếm");
                    poisoned.into_inner()
                }
            },
            Backend::Postgres(_) => unreachable!("lock() chỉ dùng cho backend memory"),
        }
    }

    /// Kiểm tra một request. Khi cửa sổ hiện tại hết hạn thì cửa sổ mới
    /// bắt đầu từ đầu — đúng semantic fixed-window của Nest throttler.
    pub fn check(&self, key: &str, limit: u32, window: Duration) -> bool {
        match &self.backend {
            Backend::Memory(_) => self.check_memory(key, limit, window),
            Backend::Postgres(pool) => check_postgres_blocking(pool.clone(), key, limit, window),
        }
    }

    fn check_memory(&self, key: &str, limit: u32, window: Duration) -> bool {
        let mut buckets = self.lock();
        let now = Instant::now();

        // Dọn cửa sổ đã hết hạn khi chạm trần: giữ bộ nhớ có chặn trên mà không
        // phải chạy vòng quét định kỳ.
        if buckets.len() >= MAX_BUCKETS && !buckets.contains_key(key) {
            buckets.retain(|_, entry| now.duration_since(entry.start) < window);
        }
        if buckets.len() >= MAX_BUCKETS && !buckets.contains_key(key) {
            tracing::warn!(key = %key, "rate limiter đầy; từ chối request mới");
            return false;
        }

        let entry = buckets.entry(key.to_string()).or_insert_with(|| Window {
            start: now,
            count: 0,
        });
        if now.duration_since(entry.start) >= window {
            entry.start = now;
            entry.count = 0;
        }
        if entry.count < limit {
            entry.count += 1;
            true
        } else {
            false
        }
    }

    /// Số key đang giữ — dùng cho test giới hạn bộ nhớ.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.lock().len()
    }
}

fn window_millis(window: Duration) -> i64 {
    window.as_millis().min(i64::MAX as u128) as i64
}

fn limit_int(limit: u32) -> i32 {
    limit.min(i32::MAX as u32) as i32
}

/// Câu upsert fixed-window. `RETURNING count <= $3` trả `true` nếu request
/// vừa tăng bộ đếm trong hạn mức. Khi vượt hạn mức, `count` giữ ở `limit + 1`
/// để mọi request sau trong cùng cửa sổ đều bị từ chối (không phình vô hạn).
const CHECK_SQL: &str = r#"
WITH pruned AS (
  DELETE FROM public.rate_limit_buckets
   WHERE expires_at < now() AND key <> $1
)
INSERT INTO public.rate_limit_buckets (key, window_start, count, expires_at, updated_at)
VALUES ($1, now(), 1, now() + ($2::bigint * interval '1 millisecond'), now())
ON CONFLICT (key) DO UPDATE SET
  window_start = CASE
    WHEN public.rate_limit_buckets.expires_at <= now() THEN now()
    ELSE public.rate_limit_buckets.window_start
  END,
  count = CASE
    WHEN public.rate_limit_buckets.expires_at <= now() THEN 1
    WHEN public.rate_limit_buckets.count < $3 THEN public.rate_limit_buckets.count + 1
    ELSE $3 + 1
  END,
  expires_at = CASE
    WHEN public.rate_limit_buckets.expires_at <= now()
      THEN now() + ($2::bigint * interval '1 millisecond')
    ELSE public.rate_limit_buckets.expires_at
  END,
  updated_at = now()
RETURNING count <= $3 AS allowed
"#;

async fn check_pool(
    pool: &PgPool,
    key: &str,
    limit: u32,
    window: Duration,
) -> Result<bool, sqlx::Error> {
    let ms = window_millis(window);
    let limit = limit_int(limit);
    sqlx::query_scalar::<_, bool>(CHECK_SQL)
        .bind(key)
        .bind(ms)
        .bind(limit)
        .fetch_one(pool)
        .await
}

async fn check_connection(
    conn: &mut sqlx::PgConnection,
    key: &str,
    limit: u32,
    window: Duration,
) -> Result<bool, sqlx::Error> {
    // Kết nối mới (fallback ngoài runtime multi-thread): vẫn dùng câu SQL y hệt.
    let ms = window_millis(window);
    let limit = limit_int(limit);
    sqlx::query_scalar::<_, bool>(CHECK_SQL)
        .bind(key)
        .bind(ms)
        .bind(limit)
        .fetch_one(&mut *conn)
        .await
}

async fn check_pool_logged(pool: &PgPool, key: &str, limit: u32, window: Duration) -> bool {
    match tokio::time::timeout(DB_TIMEOUT, check_pool(pool, key, limit, window)).await {
        Ok(Ok(allowed)) => allowed,
        Ok(Err(error)) => {
            tracing::error!(
                error = %error,
                key = %key,
                "rate limiter DB lỗi; từ chối request (fail-closed)"
            );
            false
        }
        Err(_) => {
            tracing::error!(
                key = %key,
                "rate limiter DB quá thời gian; từ chối request (fail-closed)"
            );
            false
        }
    }
}

/// Gọi DB từ ngữ cảnh đồng bộ. Multi-thread runtime: `block_in_place` để
/// worker khác tiếp tục chạy trong lúc chờ query. Current-thread runtime
/// (test): mở kết nối riêng trên thread phụ với runtime tạm, tránh deadlock
/// vì thread duy nhất đang bị chặn.
fn check_postgres_blocking(pool: PgPool, key: &str, limit: u32, window: Duration) -> bool {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
            let key = key.to_string();
            let pool = pool.clone();
            tokio::task::block_in_place(|| {
                handle.block_on(async move { check_pool_logged(&pool, &key, limit, window).await })
            })
        }
        _ => {
            let options = (*pool.connect_options()).clone();
            let key = key.to_string();
            let joined = std::thread::Builder::new()
                .name("rate-limit-db".to_string())
                .spawn(move || {
                    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    else {
                        return false;
                    };
                    runtime.block_on(async move {
                        let fut = async {
                            use sqlx::Connection;
                            let mut conn = sqlx::PgConnection::connect_with(&options).await?;
                            check_connection(&mut conn, &key, limit, window).await
                        };
                        match tokio::time::timeout(DB_TIMEOUT, fut).await {
                            Ok(Ok(allowed)) => allowed,
                            Ok(Err(error)) => {
                                tracing::error!(
                                    error = %error,
                                    key = %key,
                                    "rate limiter DB lỗi; từ chối request (fail-closed)"
                                );
                                false
                            }
                            Err(_) => {
                                tracing::error!(
                                    key = %key,
                                    "rate limiter DB quá thời gian; từ chối request (fail-closed)"
                                );
                                false
                            }
                        }
                    })
                });
            match joined {
                Ok(handle) => handle.join().unwrap_or_else(|_| {
                    tracing::error!("rate limiter thread phụ panic; từ chối request (fail-closed)");
                    false
                }),
                Err(error) => {
                    tracing::error!(error = %error, "không tạo được thread rate limiter; fail-closed");
                    false
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_up_to_limit_then_rejects() {
        let limiter = RateLimiter::new();
        let window = Duration::from_millis(60);

        assert!(limiter.check("1.2.3.4", 2, window));
        assert!(limiter.check("1.2.3.4", 2, window));
        assert!(
            !limiter.check("1.2.3.4", 2, window),
            "third request over limit"
        );
        assert!(limiter.check("5.6.7.8", 2, window));
    }

    #[test]
    fn window_resets_after_expiry() {
        let limiter = RateLimiter::new();
        let window = Duration::from_millis(40);
        assert!(limiter.check("reset-key", 1, window));
        assert!(!limiter.check("reset-key", 1, window));
        std::thread::sleep(Duration::from_millis(70));
        assert!(limiter.check("reset-key", 1, window));
    }

    /// Mutex bị poison (thread khác panic khi đang giữ khoá) không được làm
    /// panic request tiếp theo.
    #[test]
    fn poisoned_mutex_still_serves_requests() {
        let limiter = RateLimiter::new();
        let window = Duration::from_secs(60);

        let poisoned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let guard = limiter.lock();
            let _ = &guard;
            panic!("giả lập panic khi đang giữ khoá");
        }));
        assert!(poisoned.is_err(), "phải panic để poison mutex");
        if let Backend::Memory(buckets) = &limiter.backend {
            assert!(buckets.is_poisoned());
        }

        assert!(limiter.check("9.9.9.9", 1, window));
        assert!(!limiter.check("9.9.9.9", 1, window));
    }

    /// Key hết hạn phải được dọn khi chạm trần — chặn rò rỉ bộ nhớ.
    #[test]
    fn expired_keys_are_pruned_at_the_cap() {
        let limiter = RateLimiter::new();
        let window = Duration::from_millis(30);

        for index in 0..MAX_BUCKETS {
            assert!(limiter.check(&format!("ip-{index}"), 1, window));
        }
        assert_eq!(limiter.len(), MAX_BUCKETS);

        std::thread::sleep(Duration::from_millis(60));

        assert!(
            limiter.check("ip-mới", 1, window),
            "phải dọn key hết hạn thay vì từ chối"
        );
    }

    #[test]
    fn db_sql_uses_atomic_upsert_and_prunes() {
        assert!(CHECK_SQL.contains("INSERT INTO public.rate_limit_buckets"));
        assert!(CHECK_SQL.contains("ON CONFLICT (key) DO UPDATE"));
        assert!(CHECK_SQL.contains("DELETE FROM public.rate_limit_buckets"));
        assert!(CHECK_SQL.contains("expires_at < now()"));
        assert!(CHECK_SQL.contains("RETURNING count <= $3"));
    }

    /// Test tích hợp DB thật (chạy khi đặt `TEST_DATABASE_URL`).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn postgres_fixed_window_shared_and_expires() {
        let Ok(url) = std::env::var("TEST_DATABASE_URL") else {
            eprintln!("bỏ qua test DB: thiếu TEST_DATABASE_URL");
            return;
        };
        let pool = PgPool::connect(&url).await.expect("kết nối test DB");
        crate::bootstrap::ensure_platform_tables(&pool)
            .await
            .expect("tạo bảng platform");

        let key = format!("test-rate-{}", uuid::Uuid::new_v4());
        let limiter = RateLimiter::with_pool(pool.clone());
        let window = Duration::from_millis(80);

        // Hai "instance" (hai RateLimiter cùng pool) dùng chung bộ đếm.
        let other = RateLimiter::with_pool(pool.clone());
        assert!(limiter.check(&key, 2, window));
        assert!(other.check(&key, 2, window));
        assert!(!limiter.check(&key, 2, window));
        assert!(!other.check(&key, 2, window));

        tokio::time::sleep(Duration::from_millis(140)).await;
        assert!(limiter.check(&key, 2, window), "hết cửa sổ phải reset");

        // Dọn entry hết hạn (key khác) bằng câu check kế tiếp.
        let expired_key = format!("test-rate-expired-{}", uuid::Uuid::new_v4());
        sqlx::query(
            "INSERT INTO public.rate_limit_buckets (key, window_start, count, expires_at) \
             VALUES ($1, now() - interval '2 minutes', 5, now() - interval '1 minute')",
        )
        .bind(&expired_key)
        .execute(&pool)
        .await
        .expect("chèn entry hết hạn");
        let probe_key = format!("test-rate-probe-{}", uuid::Uuid::new_v4());
        assert!(limiter.check(&probe_key, 1, window));
        let still_there: Option<String> =
            sqlx::query_scalar("SELECT key FROM public.rate_limit_buckets WHERE key = $1")
                .bind(&expired_key)
                .fetch_optional(&pool)
                .await
                .expect("đọc lại");
        assert!(still_there.is_none(), "entry hết hạn phải bị dọn");

        let _ = sqlx::query("DELETE FROM public.rate_limit_buckets WHERE key = ANY($1)")
            .bind(vec![key.clone(), probe_key])
            .execute(&pool)
            .await;
        pool.close().await;
    }

    /// DB lỗi ⇒ fail-closed (không panic, trả `false`) — test bằng pool trỏ
    /// cổng đóng với timeout ngắn.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn database_failure_fails_closed() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .acquire_timeout(Duration::from_millis(200))
            .connect_lazy("postgresql://user:pass@127.0.0.1:1/nope")
            .expect("DSN hợp lệ");
        let limiter = RateLimiter::with_pool(pool);
        assert!(
            !limiter.check("fail-closed", 5, Duration::from_secs(60)),
            "DB lỗi phải từ chối request"
        );
    }
}
