// `rate_limiter` dùng ở T2.1 (login 5/phút, refresh 10/phút).
use std::sync::Arc;

use sqlx::PgPool;

use crate::{config::Config, ratelimit::RateLimiter};

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub config: Arc<Config>,
    /// Rate limit dạng cửa sổ cố định, theo IP — tương đương
    /// `@nestjs/throttler` khi chạy single-instance (storage mặc định của
    /// Nest cũng là in-memory). Giới hạn cụ thể (login 5/phút, refresh
    /// 10/phút...) truyền vào `RateLimiter::check`.
    pub rate_limiter: Arc<RateLimiter>,
    /// Sổ idempotency của webhook-service. Bản Go dùng Redis khi có
    /// `REDIS_URL`; workspace Rust chưa có client Redis nên giữ trong RAM và
    /// ghi rõ giới hạn (một instance) trong log lúc khởi động.
    pub idempotency: Arc<crate::routes::webhook::Idempotency>,
}

impl AppState {
    /// Đánh dấu đã xử lý xong một khoá idempotency.
    pub fn mark(&self, key: &str) {
        self.idempotency.mark(key);
    }

    /// Giữ chỗ nguyên tử cho một khoá idempotency (tránh check-then-act).
    pub fn reserve(&self, key: &str) -> bool {
        self.idempotency.reserve(key)
    }
}

impl infra::DbPoolProvider for AppState {
    fn db_pool(&self) -> &PgPool {
        &self.db
    }
}
