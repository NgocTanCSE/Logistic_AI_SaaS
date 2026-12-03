// `rate_limiter` dùng ở T2.1 (login 5/phút, refresh 10/phút).
#![allow(dead_code)]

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
}

impl infra::DbPoolProvider for AppState {
    fn db_pool(&self) -> &PgPool {
        &self.db
    }
}
