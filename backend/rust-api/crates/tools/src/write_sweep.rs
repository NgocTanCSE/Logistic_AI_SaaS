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

//! `write-sweep` — quét thao tác ghi trên backend thật, thay `scripts/rust/write-sweep.mjs`.
//!
//! GET sweep không chạm tới INSERT/UPDATE. Script gọi các route có body mẫu hợp lệ
//! rồi kiểm **dữ liệu thật sự đổi**: tạo xong phải đọc lại được bằng GET.

use anyhow::Result;
use reqwest::Method;
use serde_json::{json, Value};

use crate::env;
use crate::http;
use crate::results::Report;

pub async fn run() -> Result<bool> {
    let base = env::base_url("http://127.0.0.1:8082");
    let token = env::opt("TOKEN");
    let only = env::list("ONLY");
    let driver_token = env::opt("DRIVER_TOKEN");

    let client = http::client();
    let mut report = Report::new();

    let enabled = |name: &str| only.is_empty() || only.iter().any(|item| item == name);

    if enabled("orders") {
        orders(&client, &base, token.as_deref(), &mut report).await;
    }
    if enabled("products") {
        products(&client, &base, token.as_deref(), &mut report).await;
    }
    if enabled("warehouse") {
        warehouse(&client, &base, token.as_deref(), &mut report).await;
    }
    if enabled("iam") {
        iam(&client, &base, token.as_deref(), &mut report).await;
    }
    if enabled("driverApp") {
        driver_app(
            &client,
            &base,
            token.as_deref(),
            driver_token.as_deref(),
            &mut report,
        )
        .await;
    }
    if enabled("webhook") {
        webhook(&client, &base, token.as_deref(), &mut report).await;
    }
    if enabled("ai") {
        ai(&client, &base, token.as_deref(), &mut report).await;
    }

    Ok(report.finish("write-sweep"))
}

async fn call(
    client: &reqwest::Client,
    base: &str,
    token: Option<&str>,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> http::Reply {
    http::send(
        client,
        method,
        &format!("{base}/api/v1{path}"),
        token,
        &[],
        body,
    )
    .await
    .unwrap_or(http::Reply {
        status: 0,
        body: Value::Null,
    })
}

async fn orders(client: &reqwest::Client, base: &str, token: Option<&str>, report: &mut Report) {
    let products = call(client, base, token, Method::GET, "/products?limit=1", None).await;
    let product_id = http::rows(&products.body)
        .first()
        .and_then(|row| row.get("id").and_then(Value::as_str))
        .map(ToString::to_string);
    let Some(product_id) = product_id else {
        report.check("orders", false, "không có product để tạo đơn");
        return;
    };

    let created = call(
        client,
        base,
        token,
        Method::POST,
        "/orders",
        Some(json!({
            "recipientName": "Nguyễn Văn Kiểm",
            "recipientPhone": "0901234567",
            "recipientAddress": "12 Lê Lợi, Quận 1, TP.HCM",
            "codAmount": 450000,
            "items": [{ "productId": product_id, "quantity": 2 }],
        })),
    )
    .await;
    let id = created
        .body
        .get("id")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    report.check(
        "orders.create",
        matches!(created.status, 200 | 201),
        format!(
            "HTTP {} id={}",
            created.status,
            id.as_deref().unwrap_or("-")
        ),
    );
    let Some(id) = id else { return };

    // State machine: NEW → UNASSIGNED → PENDING_PICKUP → PICKING. Nhảy cóc bị 400.
    let skip = call(
        client,
        base,
        token,
        Method::POST,
        &format!("/orders/{id}/status"),
        Some(json!({ "status": "PICKING" })),
    )
    .await;
    report.check(
        "orders.status.skipBlocked",
        skip.status == 400,
        format!("HTTP {}", skip.status),
    );

    let status = call(
        client,
        base,
        token,
        Method::POST,
        &format!("/orders/{id}/status"),
        Some(json!({ "status": "UNASSIGNED" })),
    )
    .await;
    report.check(
        "orders.status",
        status.status == 200,
        format!("HTTP {}", status.status),
    );

    let updated = call(
        client,
        base,
        token,
        Method::PATCH,
        &format!("/orders/{id}"),
        Some(json!({ "notes": "Giao giờ hành chính" })),
    )
    .await;
    report.check(
        "orders.update",
        updated.status == 200,
        format!("HTTP {}", updated.status),
    );

    let read_back = call(
        client,
        base,
        token,
        Method::GET,
        &format!("/orders/{id}"),
        None,
    )
    .await;
    let notes = read_back
        .body
        .get("notes")
        .and_then(Value::as_str)
        .unwrap_or("-");
    report.check(
        "orders.readBack",
        read_back.status == 200 && notes == "Giao giờ hành chính",
        format!("HTTP {} notes={notes}", read_back.status),
    );

    let cancelled = call(
        client,
        base,
        token,
        Method::POST,
        &format!("/orders/{id}/cancel"),
        Some(json!({ "reason": "Khách đổi ý" })),
    )
    .await;
    report.check(
        "orders.cancel",
        cancelled.status == 200,
        format!("HTTP {}", cancelled.status),
    );
}

async fn products(client: &reqwest::Client, base: &str, token: Option<&str>, report: &mut Report) {
    let sku = format!("TEST-{}", chrono::Utc::now().timestamp_millis());
    let created = call(
        client,
        base,
        token,
        Method::POST,
        "/products",
        Some(json!({
            "sku": sku,
            "name": "Sản phẩm kiểm thử",
            "weightKg": 1.5,
            "volumeCbm": 0.002,
        })),
    )
    .await;
    let id = created
        .body
        .get("id")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    report.check(
        "products.create",
        matches!(created.status, 200 | 201),
        format!("HTTP {}", created.status),
    );

    let list = call(
        client,
        base,
        token,
        Method::GET,
        &format!("/products?q={}&limit=5", urlencode(&sku)),
        None,
    )
    .await;
    let found = http::rows(&list.body)
        .iter()
        .any(|row| row.get("sku").and_then(Value::as_str) == Some(sku.as_str()));
    report.check("products.readBack", found, format!("found={found}"));

    if let Some(id) = id {
        let removed = call(
            client,
            base,
            token,
            Method::DELETE,
            &format!("/products/{id}"),
            None,
        )
        .await;
        report.check(
            "products.delete",
            matches!(removed.status, 200 | 204),
            format!("HTTP {}", removed.status),
        );
    }
}

async fn warehouse(client: &reqwest::Client, base: &str, token: Option<&str>, report: &mut Report) {
    let code = format!("WH-T{}", chrono::Utc::now().timestamp_millis() % 100_000);
    let created = call(
        client,
        base,
        token,
        Method::POST,
        "/warehouses",
        Some(json!({
            "code": code,
            "name": "Kho kiểm thử",
            "address": "1 Nguyễn Huệ, Quận 1, TP.HCM",
        })),
    )
    .await;
    report.check(
        "warehouses.create",
        matches!(created.status, 200 | 201),
        format!("HTTP {}", created.status),
    );

    let list = call(
        client,
        base,
        token,
        Method::GET,
        &format!("/warehouses?q={}&limit=5", urlencode(&code)),
        None,
    )
    .await;
    // `GET /warehouses` trả mảng trần, chấp nhận cả envelope.
    let rows: &[Value] = list
        .body
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_else(|| http::rows(&list.body));
    let found = rows
        .iter()
        .any(|row| row.get("code").and_then(Value::as_str) == Some(code.as_str()));
    report.check("warehouses.readBack", found, format!("found={found}"));
}

async fn iam(client: &reqwest::Client, base: &str, token: Option<&str>, report: &mut Report) {
    let email = format!(
        "test.user.{}@example.vn",
        chrono::Utc::now().timestamp_millis()
    );
    let created = call(
        client,
        base,
        token,
        Method::POST,
        "/tenant/users",
        Some(json!({
            "email": email,
            "fullName": "Người dùng kiểm thử",
            "role": "TENANT_USER",
        })),
    )
    .await;
    let created_ok = matches!(created.status, 200 | 201);
    // 403 = đã đạt maxUsers của tenant (hợp lệ), không phải lỗi server.
    report.check(
        "users.create (403 = đạt maxUsers)",
        created_ok || created.status == 403,
        format!("HTTP {}", created.status),
    );

    if created_ok {
        let list = call(
            client,
            base,
            token,
            Method::GET,
            "/tenant/users?limit=200",
            None,
        )
        .await;
        let found = http::rows(&list.body)
            .iter()
            .any(|row| row.get("email").and_then(Value::as_str) == Some(email.as_str()));
        report.check("users.readBack", found, format!("found={found}"));
    }
}

async fn driver_app(
    client: &reqwest::Client,
    base: &str,
    token: Option<&str>,
    driver_token: Option<&str>,
    report: &mut Report,
) {
    let sos = call(
        client,
        base,
        token,
        Method::POST,
        "/driver-app/sos",
        Some(json!({ "message": "Kiểm thử cảnh báo SOS" })),
    )
    .await;
    report.check(
        "driver-app.sos (tenant admin => 403)",
        sos.status == 403,
        format!("HTTP {}", sos.status),
    );

    let expenses = call(
        client,
        base,
        token,
        Method::POST,
        "/driver-app/expenses",
        Some(json!({
            "category": "FUEL",
            "amount": 350000,
            "note": "Đổ dầu kiểm thử",
        })),
    )
    .await;
    report.check(
        "driver-app.expenses (tenant admin => 403)",
        expenses.status == 403,
        format!("HTTP {}", expenses.status),
    );

    let Some(driver_token) = driver_token else {
        return;
    };

    let driver_sos = call(
        client,
        base,
        Some(driver_token),
        Method::POST,
        "/driver-app/sos",
        Some(json!({ "message": "Kiểm thử cảnh báo SOS" })),
    )
    .await;
    report.check(
        "driver-app.sos (driver)",
        driver_sos.status == 200,
        format!("HTTP {}", driver_sos.status),
    );

    let driver_expense = call(
        client,
        base,
        Some(driver_token),
        Method::POST,
        "/driver-app/expenses",
        Some(json!({ "category": "FUEL", "amount": 350000, "note": "Đổ dầu kiểm thử" })),
    )
    .await;
    report.check(
        "driver-app.expenses (driver)",
        driver_expense.status == 200,
        format!("HTTP {}", driver_expense.status),
    );
}

async fn webhook(client: &reqwest::Client, base: &str, token: Option<&str>, report: &mut Report) {
    let health = call(
        client,
        base,
        token,
        Method::GET,
        "/inbound/webhooks/health",
        None,
    )
    .await;
    report.check(
        "webhook.health",
        health.status == 200,
        format!("HTTP {}", health.status),
    );

    // URL loopback phải bị chặn (SSRF) — 400, không phải 500.
    let blocked = call(
        client,
        base,
        token,
        Method::POST,
        "/inbound/webhooks/deliver",
        Some(json!({ "url": "http://127.0.0.1:8092/x", "event": "test", "body": {} })),
    )
    .await;
    report.check(
        "webhook.ssrf",
        blocked.status == 400 || blocked.status == 401,
        format!("HTTP {}", blocked.status),
    );
}

async fn ai(client: &reqwest::Client, base: &str, token: Option<&str>, report: &mut Report) {
    let chat = call(
        client,
        base,
        token,
        Method::POST,
        "/ai/v1/chat",
        Some(json!({ "messages": [{ "role": "user", "content": "đơn hàng" }] })),
    )
    .await;
    let has_content = chat
        .body
        .get("content")
        .map(|value| !value.is_null())
        .unwrap_or(false);
    report.check(
        "ai.chat",
        chat.status == 200 && has_content,
        format!("HTTP {}", chat.status),
    );

    let demand = call(
        client,
        base,
        token,
        Method::POST,
        "/ai/v1/predict/demand",
        Some(json!({ "day_of_week": 1, "hour": 12, "item_count": 10 })),
    )
    .await;
    let predicted = demand
        .body
        .get("predicted_weight_kg")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    report.check(
        "ai.predict",
        demand.status == 200 && predicted > 0.0,
        format!("HTTP {}", demand.status),
    );

    let routing = call(
        client,
        base,
        token,
        Method::POST,
        "/routing/solve",
        Some(json!({
            "locations": [
                { "id": "depot", "lat": 10.7769, "lng": 106.7009, "demand": 0 },
                { "id": "a", "lat": 10.78, "lng": 106.704, "demand": 2 },
            ],
            "vehicles": [{ "id": "v1", "capacity": 10 }],
            "depot_index": 0,
        })),
    )
    .await;
    let ok = routing
        .body
        .get("ok")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    report.check(
        "ai.routing",
        routing.status == 200 && ok,
        format!("HTTP {}", routing.status),
    );
}

/// Mã hoá query giống `encodeURIComponent` cho các ký tự hay gặp.
fn urlencode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}
