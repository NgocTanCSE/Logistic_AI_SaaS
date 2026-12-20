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

use std::sync::Arc;

use sqlx::PgPool;

use tokio::sync::broadcast;

use crate::{config::Config, ratelimit::RateLimiter, routes::events::TenantEvent};

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub config: Arc<Config>,
    /// Kênh realtime (SSE) cục bộ của tiến trình. Các replica được nối với nhau
    /// qua PostgreSQL `LISTEN/NOTIFY` (`routes::events::spawn_listener`).
    pub events: broadcast::Sender<TenantEvent>,
    /// Rate limit cửa sổ cố định lưu trong PostgreSQL (dùng chung nhiều
    /// replica). Giới hạn cụ thể (login 5/phút, refresh 10/phút...) truyền vào
    /// `RateLimiter::check`.
    pub rate_limiter: Arc<RateLimiter>,
    /// Wrapper idempotency webhook — state thật nằm ở bảng
    /// `public.webhook_idempotency`, không giữ HashMap trong RAM.
    pub idempotency: Arc<crate::routes::webhook::Idempotency>,
}

impl AppState {
    /// Đánh dấu đã xử lý xong một khoá idempotency trong PostgreSQL.
    pub async fn mark(&self, scope: &str, key: &str) -> Result<(), sqlx::Error> {
        self.idempotency.mark(&self.db, scope, key).await
    }

    /// Giữ chỗ nguyên tử cho một khoá idempotency (tránh check-then-act) trong
    /// PostgreSQL. Lỗi DB được trả về để caller quyết định fail-closed.
    pub async fn reserve(&self, scope: &str, key: &str) -> Result<bool, sqlx::Error> {
        self.idempotency.reserve(&self.db, scope, key).await
    }
}

impl infra::DbPoolProvider for AppState {
    fn db_pool(&self) -> &PgPool {
        &self.db
    }
}
