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

use axum::{extract::State, http::StatusCode, routing::get, Json, Router};
use domain::Envelope;
use serde::Serialize;

use crate::state::AppState;

#[derive(Serialize)]
struct HealthBody {
    status: &'static str,
    service: &'static str,
    version: &'static str,
    environment: String,
    database: bool,
}

/// Route của module này, dùng cho `routes::MODULES`.
pub const PATHS: &[&str] = &["GET /api/v1/health"];

pub fn router() -> Router<AppState> {
    Router::new().route("/health", get(health))
}

async fn health(State(state): State<AppState>) -> (StatusCode, Json<Envelope<HealthBody>>) {
    let database = infra::ping(&state.db).await;
    let status = if database {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };

    (
        status,
        Json(Envelope::new(HealthBody {
            status: if database { "ok" } else { "degraded" },
            service: "smartlogi-rust-api",
            version: env!("CARGO_PKG_VERSION"),
            environment: state.config.app_env.clone(),
            database,
        })),
    )
}
