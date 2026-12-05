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

/// Envelope phân trang của backend: `{ data, meta: { total, page, limit } }`.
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

/// Đơn hàng — shape `GET /api/v1/orders` trả về.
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

/// `POST /api/v1/tenant/auth/login` — body.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

/// `POST /api/v1/tenant/auth/login` — response.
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
}
