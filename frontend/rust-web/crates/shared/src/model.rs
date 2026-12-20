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

//! Model FE đang đọc — tạm thời, cho tới khi nối crate `dto` dùng chung với BE.
//!
//! Lý do tạm: crate `dto` nằm trong workspace native (`backend/rust-api`) và chỉ
//! được thêm vào `Cargo.toml` sau khi mọi struct của nó đã có test round-trip.
//! Trong lúc đó FE tự khai báo đúng shape JSON mà `/api/v1` trả về (camelCase,
//! giống Prisma), nên khi thay bằng `dto` chỉ đổi đường dẫn import.
//!
//! Quy ước: ID là `String`, thời gian là `String` ISO 8601.

use serde::{Deserialize, Serialize};

pub type Id = String;
pub type IsoDate = String;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Meta {
    #[serde(default)]
    pub total: i64,
    #[serde(default)]
    pub page: i64,
    #[serde(default)]
    pub limit: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Page<T> {
    #[serde(default = "Vec::new")]
    pub data: Vec<T>,
    #[serde(default)]
    pub meta: Meta,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Order {
    pub id: Id,
    pub tracking_code: String,
    pub status: String,
    pub recipient_name: String,
    pub recipient_phone: String,
    pub recipient_address: String,
    #[serde(default)]
    pub cod_amount: f64,
    #[serde(default)]
    pub shipping_fee: f64,
    pub created_at: IsoDate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub permissions: Vec<String>,
    /// App tài khoản vào được + trang mở đầu, backend tính từ toàn bộ vai trò.
    #[serde(default)]
    pub apps: Vec<crate::auth::AppRef>,
    #[serde(default)]
    pub landing: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_deserializes_camel_case_payload() {
        let json = r#"{
            "id": "o-1",
            "trackingCode": "SLG-20261203-000001",
            "status": "IN_TRANSIT",
            "recipientName": "Nguyễn Thị Lan",
            "recipientPhone": "0901234567",
            "recipientAddress": "12 Lê Lợi, Quận 1",
            "codAmount": 250000,
            "shippingFee": 15000,
            "createdAt": "2026-12-03T09:05:00.000Z"
        }"#;

        let order: Order = serde_json::from_str(json).expect("parse order");
        assert_eq!(order.tracking_code, "SLG-20261203-000001");
        assert_eq!(order.cod_amount, 250_000.0);
        assert_eq!(order.created_at, "2026-12-03T09:05:00.000Z");
    }

    #[test]
    fn page_defaults_when_fields_missing() {
        let page: Page<Order> = serde_json::from_str(r#"{"data": []}"#).expect("parse page");
        assert!(page.data.is_empty());
        assert_eq!(page.meta.total, 0);
    }

    #[test]
    fn login_response_round_trips() {
        let json = r#"{
            "ok": true,
            "accessToken": "a.b.c",
            "refreshToken": "d.e.f",
            "role": "TENANT_ADMIN",
            "slug": "demo_logistics_vn"
        }"#;

        let parsed: LoginResponse = serde_json::from_str(json).expect("parse login");
        assert!(parsed.ok);
        assert_eq!(parsed.role, "TENANT_ADMIN");
        assert_eq!(parsed.slug, "demo_logistics_vn");

        let value = serde_json::to_value(&parsed).expect("serialize");
        assert_eq!(value["accessToken"], "a.b.c");
        assert!(value.get("access_token").is_none(), "phải là camelCase");
    }

    #[test]
    fn login_response_carries_apps_and_landing() {
        let json = r#"{
            "ok": true,
            "accessToken": "a.b.c",
            "refreshToken": "d.e.f",
            "role": "WAREHOUSE_MANAGER",
            "slug": "demo_logistics_vn",
            "apps": [
                { "id": "wms", "label": "Kho vận hành", "path": "/warehouse/today" },
                { "id": "pack", "label": "Trạm đóng gói", "path": "/pack/dashboard" }
            ],
            "landing": "/warehouse/today"
        }"#;

        let parsed: LoginResponse = serde_json::from_str(json).expect("parse login");
        assert_eq!(parsed.apps.len(), 2);
        assert_eq!(parsed.apps[0].id, "wms");
        assert_eq!(parsed.apps[0].path, "/warehouse/today");
        assert_eq!(parsed.landing, "/warehouse/today");
    }

    #[test]
    fn login_response_without_apps_still_parses() {
        // Phiên cũ / backend chưa nâng cấp: trường thiếu phải không làm vỡ FE.
        let json = r#"{"ok": true, "accessToken": "a.b.c", "role": "TENANT_USER"}"#;
        let parsed: LoginResponse = serde_json::from_str(json).expect("parse login");
        assert!(parsed.apps.is_empty());
        assert!(parsed.landing.is_empty());
    }
}
