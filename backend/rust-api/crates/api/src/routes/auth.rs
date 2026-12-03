use axum::{routing::post, Json, Router};
use domain::{AuthTokens, Envelope};
use serde::Deserialize;

use crate::{error::ApiError, state::AppState};

#[derive(Debug, Deserialize)]
struct LoginRequest {
    email: String,
    #[serde(default)]
    password: String,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/auth/login", post(login))
        .route("/tenant/auth/login", post(login))
}

/// Passwords are verified by the IAM module. Until it is ported, this endpoint
/// refuses to mint tokens rather than accepting unverified credentials.
async fn login(Json(payload): Json<LoginRequest>) -> Result<Json<Envelope<AuthTokens>>, ApiError> {
    if payload.email.trim().is_empty() || payload.password.is_empty() {
        return Err(ApiError::BadRequest(
            "email và password là bắt buộc.".to_string(),
        ));
    }
    Err(ApiError::NotImplemented)
}
