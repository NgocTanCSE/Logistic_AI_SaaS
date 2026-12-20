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

//! DTOs cho nhóm auth (T2.1). Shape lấy từ
//! bản NestJS cũ (`tenant-auth.controller.ts`) để frontend không phải sửa.

use serde::{Deserialize, Serialize};

/// `POST /api/v1/tenant/auth/login` — body gửi lên.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

/// `POST /api/v1/tenant/auth/login` — response. Nest trả đúng shape này
/// (`ok`, `accessToken`, `refreshToken`, `role`, `slug`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginResponse {
    pub ok: bool,
    pub access_token: String,
    pub refresh_token: String,
    pub role: String,
    pub slug: String,
}

/// `POST /api/v1/tenant/auth/refresh` — response.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefreshResponse {
    pub ok: bool,
    pub access_token: String,
    pub refresh_token: String,
    pub role: String,
    pub permissions: Vec<String>,
}

/// View của claims JWT, dùng cho screen "tài khoản của tôi" ở wasm FE.
/// Tên field `tenant_id`/`tenant_slug` map sang `tenantId`/`tenantSlug`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimsView {
    pub sub: String,
    pub email: String,
    pub role: String,
    pub tenant_id: String,
    pub tenant_slug: String,
    pub permissions: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sample JSON (camelCase) → from_str → to_value → so field.
    fn roundtrip(json: &str, parsed: &serde_json::Value) {
        let value = serde_json::to_value(parsed).expect("serialize parsed struct");
        let original: serde_json::Value =
            serde_json::from_str(json).expect("sample json must be valid");
        assert_eq!(value, original, "round-trip must preserve every field");
    }

    #[test]
    fn login_request_roundtrip() {
        let json = r#"{"email":"lan@demo.vn","password":"secret123"}"#;
        let parsed: LoginRequest = serde_json::from_str(json).expect("parse LoginRequest");
        assert_eq!(parsed.email, "lan@demo.vn");
        assert_eq!(parsed.password, "secret123");
        roundtrip(json, &serde_json::to_value(parsed).expect("serialize"));
    }

    #[test]
    fn login_response_roundtrip() {
        let json = r#"{
            "ok": true,
            "accessToken": "eyJhbGciOiJIUzI1NiJ9.access",
            "refreshToken": "eyJhbGciOiJIUzI1NiJ9.refresh",
            "role": "TENANT_ADMIN",
            "slug": "demo-logistics"
        }"#;
        let parsed: LoginResponse = serde_json::from_str(json).expect("parse LoginResponse");
        assert!(parsed.ok);
        assert_eq!(parsed.access_token, "eyJhbGciOiJIUzI1NiJ9.access");
        assert_eq!(parsed.refresh_token, "eyJhbGciOiJIUzI1NiJ9.refresh");
        assert_eq!(parsed.role, "TENANT_ADMIN");
        assert_eq!(parsed.slug, "demo-logistics");
        roundtrip(json, &serde_json::to_value(parsed).expect("serialize"));
    }

    #[test]
    fn refresh_response_roundtrip() {
        let json = r#"{
            "ok": true,
            "accessToken": "eyJhbGciOiJIUzI1NiJ9.new-access",
            "refreshToken": "eyJhbGciOiJIUzI1NiJ9.new-refresh",
            "role": "WAREHOUSE_STAFF",
            "permissions": ["orders:read", "tasks:read", "tenant-dashboard:read"]
        }"#;
        let parsed: RefreshResponse = serde_json::from_str(json).expect("parse RefreshResponse");
        assert!(parsed.ok);
        assert_eq!(parsed.permissions.len(), 3);
        assert_eq!(parsed.permissions[0], "orders:read");
        roundtrip(json, &serde_json::to_value(parsed).expect("serialize"));
    }

    #[test]
    fn claims_view_roundtrip() {
        let json = r#"{
            "sub": "user-42",
            "email": "lan@demo.vn",
            "role": "LOGISTICS_MANAGER",
            "tenantId": "tenant-7",
            "tenantSlug": "demo_logistics_vn",
            "permissions": ["trips:read", "trips:dispatch"]
        }"#;
        let parsed: ClaimsView = serde_json::from_str(json).expect("parse ClaimsView");
        assert_eq!(parsed.sub, "user-42");
        assert_eq!(parsed.tenant_id, "tenant-7");
        assert_eq!(parsed.tenant_slug, "demo_logistics_vn");
        assert_eq!(parsed.permissions, vec!["trips:read", "trips:dispatch"]);
        roundtrip(json, &serde_json::to_value(parsed).expect("serialize"));
    }
}
