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

//! DTOs cho module orders (T1.1a). `OrderRow` là subset field trang danh
//! sách đơn của FE portal đọc; `OrderListMeta` là envelope phân trang.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderRow {
    pub id: String,
    pub tracking_code: String,
    pub status: String,
    pub recipient_name: String,
    pub recipient_phone: String,
    pub recipient_address: String,
    pub cod_amount: f64,
    pub shipping_fee: f64,
    pub created_at: String,
}

/// Meta phân trang theo contract `/api/v1` (`{data, meta:{total,page,limit}}`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderListMeta {
    pub total: i64,
    pub page: i64,
    pub limit: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(json: &str, parsed: &serde_json::Value) {
        let value = serde_json::to_value(parsed).expect("serialize parsed struct");
        let original: serde_json::Value =
            serde_json::from_str(json).expect("sample json must be valid");
        assert_eq!(value, original, "round-trip must preserve every field");
    }

    #[test]
    fn order_row_roundtrip() {
        let json = r#"{
            "id": "order-1",
            "trackingCode": "SLG-20261204-000123",
            "status": "OUT_FOR_DELIVERY",
            "recipientName": "An Bắc",
            "recipientPhone": "0908123456",
            "recipientAddress": "Số 5 Ngõ 123 Láng Hạ, Đống Đa, Hà Nội",
            "codAmount": 250000.0,
            "shippingFee": 15000.0,
            "createdAt": "2026-12-04T07:15:00.000Z"
        }"#;
        let parsed: OrderRow = serde_json::from_str(json).expect("parse OrderRow");
        assert_eq!(parsed.tracking_code, "SLG-20261204-000123");
        assert_eq!(parsed.status, "OUT_FOR_DELIVERY");
        assert_eq!(parsed.cod_amount, 250000.0);
        assert_eq!(parsed.shipping_fee, 15000.0);
        roundtrip(json, &serde_json::to_value(parsed).expect("serialize"));
    }

    #[test]
    fn order_list_meta_roundtrip() {
        let json = r#"{ "total": 137, "page": 2, "limit": 20 }"#;
        let parsed: OrderListMeta = serde_json::from_str(json).expect("parse OrderListMeta");
        assert_eq!(parsed.total, 137);
        assert_eq!(parsed.page, 2);
        assert_eq!(parsed.limit, 20);
        roundtrip(json, &serde_json::to_value(parsed).expect("serialize"));
    }
}
