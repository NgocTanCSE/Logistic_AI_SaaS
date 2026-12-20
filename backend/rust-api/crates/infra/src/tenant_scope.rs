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

//! Request-scoped tenant transaction.
//!
//! One PostgreSQL transaction is opened by the middleware and lives for the
//! whole request; it is committed only after the handler has produced a
//! successful response. Everything the handler runs goes through this
//! transaction (`&mut **tx` from `TenantTx`), so RLS and the per-tenant
//! `search_path` cannot be bypassed by accident.
//!
//! The middleware reads the tenant slug and id from `Claims` stored in the
//! request extensions by the auth layer — never from headers. The auth layer
//! is wired in `crates/api` (T2.1); until then this middleware is not layered
//! into the router, because nothing inserts `Claims` into extensions yet.

use std::sync::Arc;

use axum::{
    extract::{FromRequestParts, Request, State},
    http::{request::Parts, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use domain::Claims;
use serde_json::json;
use sqlx::{PgPool, Postgres, Transaction};
use tokio::sync::Mutex;

use crate::tenancy::safe_schema_name;

#[derive(Clone)]
pub struct TenantTx(pub Arc<Mutex<Option<Transaction<'static, Postgres>>>>);

impl<S> FromRequestParts<S> for TenantTx
where
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        parts.extensions.get::<TenantTx>().cloned().ok_or_else(|| {
            // Không có transaction nghĩa là phiên **không có tenant** (token nền
            // tảng có `tenant_id` rỗng, nên `tenant_scope` bỏ qua). Trả 403 kèm
            // envelope thay vì 500: handler này cần ngữ cảnh tenant, mà phiên
            // hiện tại không có — đó là vấn đề quyền, không phải lỗi máy chủ.
            envelope(StatusCode::FORBIDDEN)
        })
    }
}

pub trait DbPoolProvider {
    fn db_pool(&self) -> &PgPool;
}

pub async fn open_tenant_tx(pool: &PgPool, claims: &Claims) -> Result<TenantTx, StatusCode> {
    let schema_source = if claims.schema_name.is_empty() {
        &claims.tenant_slug
    } else {
        &claims.schema_name
    };
    let slug = safe_schema_name(schema_source).map_err(|error| {
        tracing::warn!(schema = %schema_source, error = %error, "tenant schema rejected");
        StatusCode::UNAUTHORIZED
    })?;

    let mut tx = pool.begin().await.map_err(|error| {
        tracing::error!(error = %error, "failed to begin tenant transaction");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    sqlx::query(&format!("SET LOCAL search_path TO \"{slug}\", public"))
        .execute(&mut *tx)
        .await
        .map_err(|error| {
            tracing::error!(error = %error, slug = %slug, "failed to set tenant search_path");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    sqlx::query("SELECT set_config('app.tenant_id', $1, true)")
        .bind(&claims.tenant_id)
        .execute(&mut *tx)
        .await
        .map_err(|error| {
            tracing::error!(error = %error, "failed to set app.tenant_id");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    Ok(TenantTx(Arc::new(Mutex::new(Some(tx)))))
}

fn envelope(status: StatusCode) -> Response {
    let (code, message) = match status {
        StatusCode::UNAUTHORIZED => ("unauthorized", "unauthorized"),
        StatusCode::FORBIDDEN => (
            "forbidden",
            "Tác vụ này cần ngữ cảnh tenant; phiên hiện tại không có.",
        ),
        _ => ("internal_error", "Lỗi máy chủ. Vui lòng thử lại sau."),
    };
    (
        status,
        Json(json!({
            "error": code,
            "message": message,
            "statusCode": status.as_u16(),
        })),
    )
        .into_response()
}

pub async fn tenant_scope<S>(State(state): State<S>, mut request: Request, next: Next) -> Response
where
    S: DbPoolProvider + Clone + Send + Sync + 'static,
{
    let Some(claims) = request.extensions().get::<Claims>().cloned() else {
        tracing::debug!("tenant_scope: no claims in request extensions");
        return envelope(StatusCode::UNAUTHORIZED);
    };

    if claims.tenant_id.is_empty() {
        return next.run(request).await;
    }

    let tx = match open_tenant_tx(state.db_pool(), &claims).await {
        Ok(tx) => tx,
        Err(status) => return envelope(status),
    };

    let handle = Arc::clone(&tx.0);
    request.extensions_mut().insert(tx);

    let response = next.run(request).await;

    let mut guard = handle.lock().await;
    if let Some(tx) = guard.take() {
        if response.status().is_success() {
            if let Err(error) = tx.commit().await {
                tracing::error!(error = %error, "tenant transaction commit failed");
                return envelope(StatusCode::INTERNAL_SERVER_ERROR);
            }
        } else {
            if let Err(error) = tx.rollback().await {
                tracing::error!(error = %error, "tenant transaction rollback failed");
            }
        }
    }

    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::postgres::PgPoolOptions;
    use std::time::Duration;

    fn claims(tenant_slug: &str) -> Claims {
        Claims {
            sub: "user-1".into(),
            email: "user@example.com".into(),
            role: "TENANT_USER".into(),
            tenant_id: "tenant-1".into(),
            tenant_slug: tenant_slug.into(),
            schema_name: tenant_slug.into(),
            roles: Vec::new(),
            permissions: Vec::new(),
            portal: "tenant".into(),
            apps: Vec::new(),
            iat: 0,
            exp: 0,
        }
    }

    async fn unreachable_pool() -> PgPool {
        PgPoolOptions::new()
            .max_connections(1)
            .acquire_timeout(Duration::from_secs(2))
            .connect_lazy("postgresql://localhost:1/nope")
            .expect("test DSN parses")
    }

    #[tokio::test]
    async fn demo_tenant_on_public_schema_still_opens_a_transaction() {
        let pool = unreachable_pool().await;

        let mut demo = claims("public");
        demo.tenant_id = "11111111-1111-4111-8111-111111111111".into();

        assert_eq!(
            open_tenant_tx(&pool, &demo).await.err(),
            Some(StatusCode::INTERNAL_SERVER_ERROR),
            "tenant schema public phải mở transaction, không bị coi là platform"
        );
    }

    #[tokio::test]
    async fn invalid_schema_names_are_rejected_before_any_sql() {
        let pool = unreachable_pool().await;

        for slug in [
            "tenant\"; DROP SCHEMA public; --",
            "Tenant_ABC",
            "1tenant",
            "",
        ] {
            assert_eq!(
                open_tenant_tx(&pool, &claims(slug)).await.err(),
                Some(StatusCode::UNAUTHORIZED),
                "slug {slug:?} must be rejected with 401"
            );
        }
    }

    #[tokio::test]
    async fn valid_schema_names_reach_the_pool() {
        let pool = unreachable_pool().await;

        for slug in ["tenant_abc123", "demo_logistics_vn"] {
            assert_eq!(
                open_tenant_tx(&pool, &claims(slug)).await.err(),
                Some(StatusCode::INTERNAL_SERVER_ERROR),
                "slug {slug:?} is valid; begin() must fail with 500"
            );
        }
    }
}
