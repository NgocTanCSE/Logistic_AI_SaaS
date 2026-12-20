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

//! `smoke` — kiểm end-to-end nhanh, thay `scripts/smoke-api.mjs`.
//!
//! Kiểm: API sẵn sàng, health, 401 khi thiếu token, tra công khai ẩn danh,
//! login tenant, các bảng chính, validation tạo đơn (400 không phải 500).

use std::time::{Duration, Instant};

use anyhow::Result;
use reqwest::Method;
use serde_json::{json, Value};

use crate::env;
use crate::http;
use crate::results::Report;

pub async fn run() -> Result<bool> {
    let base = env::base_url("http://127.0.0.1:8082");
    println!("Smoke testing {base}\n");

    let client = http::client();
    let mut report = Report::new();

    if !wait_ready(&client, &base).await {
        report.check("API sẵn sàng", false, "không phản hồi trong 90s");
        return Ok(report.finish("smoke"));
    }

    expect(
        &client,
        &mut report,
        "API health",
        &base,
        "/api/v1/health",
        Method::GET,
        None,
        &[],
        None,
        &[200],
    )
    .await;

    expect(
        &client,
        &mut report,
        "Orders require authentication",
        &base,
        "/api/v1/orders",
        Method::GET,
        None,
        &[],
        None,
        &[401],
    )
    .await;

    expect(
        &client,
        &mut report,
        "Public tracking stays anonymous",
        &base,
        "/api/v1/public/track/SMOKE-DOES-NOT-EXIST",
        Method::GET,
        None,
        &[],
        None,
        &[200, 400, 404],
    )
    .await;

    expect(
        &client,
        &mut report,
        "Probe endpoint removed",
        &base,
        "/api/v1/admin/keys",
        Method::GET,
        None,
        &[],
        None,
        &[401, 404],
    )
    .await;

    let tenant_slug = env::opt("SMOKE_TENANT_SLUG");
    let email = env::opt("SMOKE_EMAIL");
    let password = env::opt("SMOKE_PASSWORD");

    let (Some(slug), Some(email), Some(password)) = (tenant_slug, email, password) else {
        println!("\n[SKIP] Authenticated checks — set SMOKE_TENANT_SLUG, SMOKE_EMAIL and SMOKE_PASSWORD.");
        return Ok(report.finish("smoke"));
    };

    let login = http::send(
        &client,
        Method::POST,
        &format!("{base}/api/v1/tenant/auth/login"),
        None,
        &[("x-tenant-slug", &slug), ("x-portal", "tenant")],
        Some(json!({ "email": email, "password": password })),
    )
    .await;

    let login = match login {
        Ok(reply) => {
            let ok = reply.status == 200 || reply.status == 201;
            report.check("Tenant login", ok, format!("HTTP {}", reply.status));
            if ok {
                reply.body
            } else {
                return Ok(report.finish("smoke"));
            }
        }
        Err(error) => {
            report.check("Tenant login", false, error.to_string());
            return Ok(report.finish("smoke"));
        }
    };

    let token = http::field(&login, "accessToken").map(ToString::to_string);
    let refresh = http::field(&login, "refreshToken").map(ToString::to_string);
    report.check(
        "Login returns access token",
        token.is_some(),
        if token.is_some() {
            "present"
        } else {
            "missing"
        },
    );

    let Some(token) = token else {
        return Ok(report.finish("smoke"));
    };

    expect(
        &client,
        &mut report,
        "Orders list",
        &base,
        "/api/v1/orders",
        Method::GET,
        Some(&token),
        &[],
        None,
        &[200],
    )
    .await;

    expect(
        &client,
        &mut report,
        "Products list",
        &base,
        "/api/v1/products?limit=1",
        Method::GET,
        Some(&token),
        &[],
        None,
        &[200],
    )
    .await;

    expect(
        &client,
        &mut report,
        "WMS waves",
        &base,
        "/api/v1/waves?status=ACTIVE",
        Method::GET,
        Some(&token),
        &[],
        None,
        &[200],
    )
    .await;

    expect(
        &client,
        &mut report,
        "GPS active fleet",
        &base,
        "/api/v1/gps/active-fleet",
        Method::GET,
        Some(&token),
        &[],
        None,
        &[200],
    )
    .await;

    expect(
        &client,
        &mut report,
        "Vehicles fleet",
        &base,
        "/api/v1/vehicles/fleet",
        Method::GET,
        Some(&token),
        &[],
        None,
        &[200],
    )
    .await;

    expect(
        &client,
        &mut report,
        "Mobile wallet",
        &base,
        "/api/v1/mobile/wallet",
        Method::GET,
        Some(&token),
        &[],
        None,
        &[200, 403],
    )
    .await;

    // Validation phải là 4xx, không được 500 do thiếu mảng `items`.
    expect(
        &client,
        &mut report,
        "Order creation validates items",
        &base,
        "/api/v1/orders",
        Method::POST,
        Some(&token),
        &[],
        Some(json!({
            "recipientName": "Smoke Test",
            "recipientPhone": "0000000000",
            "recipientAddress": "Smoke address",
            "items": [],
        })),
        &[400],
    )
    .await;

    match refresh {
        Some(refresh) => {
            expect(
                &client,
                &mut report,
                "Refresh token exchange",
                &base,
                "/api/v1/tenant/auth/refresh",
                Method::POST,
                None,
                &[],
                Some(json!({ "refreshToken": refresh })),
                &[200, 201],
            )
            .await;
        }
        None => report.check(
            "Refresh token exchange",
            false,
            "login did not return a refresh token",
        ),
    }

    if let Some(gps_token) = env::opt("GPS_AUTH_TOKEN") {
        expect(
            &client,
            &mut report,
            "GPS batch endpoint is public at the edge",
            &base,
            "/api/v1/gps/ingest",
            Method::POST,
            Some(&gps_token),
            &[],
            Some(json!({ "points": [] })),
            &[200, 201, 400],
        )
        .await;
    }

    Ok(report.finish("smoke"))
}

async fn wait_ready(client: &reqwest::Client, base: &str) -> bool {
    let deadline = Instant::now() + Duration::from_secs(90);
    while Instant::now() < deadline {
        for path in ["/api/v1/health"] {
            if let Ok(response) = client.get(format!("{base}{path}")).send().await {
                if response.status().is_success() {
                    return true;
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    false
}

#[allow(clippy::too_many_arguments)]
async fn expect(
    client: &reqwest::Client,
    report: &mut Report,
    name: &str,
    base: &str,
    path: &str,
    method: Method,
    token: Option<&str>,
    extra: &[(&str, &str)],
    body: Option<Value>,
    allowed: &[u16],
) {
    match http::send(client, method, &format!("{base}{path}"), token, extra, body).await {
        Ok(reply) => {
            let ok = allowed.contains(&reply.status);
            report.check(
                name,
                ok,
                format!(
                    "HTTP {}{}",
                    reply.status,
                    if ok {
                        String::new()
                    } else {
                        format!(" {}", http::brief(&reply.body, 160))
                    }
                ),
            );
        }
        Err(error) => report.check(name, false, error.to_string()),
    }
}
