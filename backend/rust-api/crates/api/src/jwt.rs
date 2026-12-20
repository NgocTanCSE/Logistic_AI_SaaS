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

//! Mint và verify JWT — claims giữ nguyên với Nest (`auth.service.ts`):
//! access token 1 ngày (`JwtModule` signOptions), refresh token 7 ngày,
//! refresh payload có `type: 'refresh'` và `tenant_id`.

use chrono::Utc;
use domain::Claims;
use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};

pub const ACCESS_TOKEN_TTL_SECS: i64 = 86_400;

pub const REFRESH_TOKEN_TTL_SECS: i64 = 7 * 86_400;

pub fn sign_access(claims: &Claims, secret: &str) -> anyhow::Result<String> {
    sign_access_with_ttl(claims, secret, ACCESS_TOKEN_TTL_SECS)
}

pub fn sign_access_with_ttl(
    claims: &Claims,
    secret: &str,
    ttl_secs: i64,
) -> anyhow::Result<String> {
    let now = Utc::now().timestamp();
    let mut payload = claims.clone();
    payload.iat = now as usize;
    payload.exp = (now + ttl_secs) as usize;

    let token = encode(
        &Header::new(Algorithm::HS256),
        &payload,
        &EncodingKey::from_secret(secret.as_bytes()),
    )?;
    Ok(token)
}

pub fn verify_access(token: &str, secret: &str) -> anyhow::Result<Claims> {
    let mut validation = Validation::new(Algorithm::HS256);
    validation.validate_exp = true;
    validation.leeway = 5;
    let decoded = decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &validation,
    )?;
    Ok(decoded.claims)
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct RefreshPayload {
    pub sub: String,
    #[serde(rename = "type")]
    pub typ: String,
    pub tenant_id: String,
    pub iat: usize,
    pub exp: usize,
}

pub fn sign_refresh(sub: &str, tenant_id: &str, secret: &str) -> anyhow::Result<String> {
    let now = Utc::now().timestamp() as usize;
    let payload = RefreshPayload {
        sub: sub.to_string(),
        typ: "refresh".to_string(),
        tenant_id: tenant_id.to_string(),
        iat: now,
        exp: now + REFRESH_TOKEN_TTL_SECS as usize,
    };

    let token = encode(
        &Header::new(Algorithm::HS256),
        &payload,
        &EncodingKey::from_secret(secret.as_bytes()),
    )?;
    Ok(token)
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct PlatformRefreshPayload {
    pub sub: String,
    #[serde(rename = "type")]
    pub typ: String,
    #[serde(default)]
    pub scope: String,
    pub iat: usize,
    pub exp: usize,
}

pub fn sign_platform_refresh(sub: &str, secret: &str) -> anyhow::Result<String> {
    let now = Utc::now().timestamp() as usize;
    let payload = PlatformRefreshPayload {
        sub: sub.to_string(),
        typ: "refresh".to_string(),
        scope: "platform".to_string(),
        iat: now,
        exp: now + REFRESH_TOKEN_TTL_SECS as usize,
    };

    Ok(encode(
        &Header::new(Algorithm::HS256),
        &payload,
        &EncodingKey::from_secret(secret.as_bytes()),
    )?)
}

pub fn verify_platform_refresh(
    token: &str,
    secret: &str,
) -> anyhow::Result<PlatformRefreshPayload> {
    let mut validation = Validation::new(Algorithm::HS256);
    validation.validate_exp = true;

    let data = decode::<PlatformRefreshPayload>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &validation,
    )?;
    Ok(data.claims)
}

pub fn verify_refresh(token: &str, secret: &str) -> anyhow::Result<RefreshPayload> {
    let mut validation = Validation::new(Algorithm::HS256);
    validation.validate_exp = true;

    let data = decode::<RefreshPayload>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &validation,
    )?;
    Ok(data.claims)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret() -> String {
        "test-secret-must-be-at-least-32-chars-long".to_string()
    }

    #[test]
    fn access_token_carries_permissions_and_lifetimes() {
        let claims = Claims {
            sub: "user-1".into(),
            email: "lan@demo.vn".into(),
            role: "TENANT_ADMIN".into(),
            tenant_id: "tenant-7".into(),
            tenant_slug: "demo_logistics_vn".into(),
            schema_name: "demo_logistics_vn".into(),
            roles: vec!["TENANT_ADMIN".into()],
            permissions: vec!["orders:read".into(), "trips:dispatch".into()],
            portal: "tenant".into(),
            apps: Vec::new(),
            iat: 0,
            exp: 0,
        };

        let token = sign_access(&claims, &secret()).expect("sign");
        let data = decode::<Claims>(
            &token,
            &DecodingKey::from_secret(secret().as_bytes()),
            &Validation::new(Algorithm::HS256),
        )
        .expect("verify with same secret");

        assert_eq!(data.claims.sub, "user-1");
        assert_eq!(data.claims.role, "TENANT_ADMIN");
        assert!(data.claims.permissions.contains(&"orders:read".to_string()));
        assert!(data.claims.exp > data.claims.iat);
        assert!(data.claims.exp - data.claims.iat <= ACCESS_TOKEN_TTL_SECS as usize + 5);
    }

    #[test]
    fn refresh_token_roundtrip_and_type_claim() {
        let token = sign_refresh("user-1", "tenant-7", &secret()).expect("sign refresh");
        let payload = verify_refresh(&token, &secret()).expect("verify refresh");

        assert_eq!(payload.sub, "user-1");
        assert_eq!(payload.tenant_id, "tenant-7");
        assert_eq!(payload.typ, "refresh");
        assert!(payload.exp > payload.iat);
    }

    #[test]
    fn refresh_token_with_wrong_secret_is_rejected() {
        let token = sign_refresh("user-1", "tenant-7", &secret()).expect("sign refresh");
        assert!(verify_refresh(&token, "a-different-secret-32-chars-long!!!").is_err());
    }

    #[test]
    fn expired_token_is_rejected() {
        let mut validation = Validation::new(Algorithm::HS256);
        validation.validate_exp = true;

        let claims = Claims {
            sub: "user-1".into(),
            email: "a@b.c".into(),
            role: "DRIVER".into(),
            tenant_id: "t".into(),
            tenant_slug: "t".into(),
            schema_name: "t".into(),
            roles: vec![],
            permissions: vec![],
            portal: "mobile".into(),
            apps: Vec::new(),
            iat: 1,
            exp: 2,
        };
        let token = encode(
            &Header::new(Algorithm::HS256),
            &claims,
            &EncodingKey::from_secret(secret().as_bytes()),
        )
        .expect("sign expired");

        assert!(decode::<Claims>(
            &token,
            &DecodingKey::from_secret(secret().as_bytes()),
            &validation,
        )
        .is_err());
    }
}
