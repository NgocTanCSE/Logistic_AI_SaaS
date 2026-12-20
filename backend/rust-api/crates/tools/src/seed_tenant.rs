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

//! `seed-tenant` — tạo tenant thứ hai qua API admin, thay `scripts/rust/seed-second-tenant.mjs`.
//!
//! Gọi chính `POST /api/v1/admin/tenants` để provision schema + role + user,
//! không tự chèn SQL. In slug/email/mật khẩu để chạy `security`.
//!
//! ```bash
//! ADMIN_URL=http://127.0.0.1:8082 SUPER_EMAIL=... SUPER_PASSWORD=... \
//!   smartlogi-tools seed-tenant
//! ```

use anyhow::Result;
use reqwest::Method;
use serde_json::{json, Value};

use crate::env;
use crate::http;

pub async fn run() -> Result<bool> {
    let base = env::url_from("ADMIN_URL", "http://127.0.0.1:8082");
    let super_email = env::opt("SUPER_EMAIL").unwrap_or_default();
    let super_password = env::opt("SUPER_PASSWORD").unwrap_or_default();
    let tenant_name = env::text("TENANT_NAME", "An Phat Staging");
    let tenant_slug = env::text("TENANT_SLUG", "an-phat-staging");
    let admin_email = env::text("TENANT_ADMIN_EMAIL", "admin@anphat-staging.vn");
    let admin_password = env::text("TENANT_ADMIN_PASSWORD", "AnPhat@12345");
    let plan = env::text("TENANT_PLAN", "OPS");

    if super_email.is_empty() || super_password.is_empty() {
        anyhow::bail!("[seed-tenant] Thiếu SUPER_EMAIL/SUPER_PASSWORD của super admin staging.");
    }

    let client = http::client();

    let login = http::send(
        &client,
        Method::POST,
        &format!("{base}/api/v1/admin/auth/login"),
        None,
        &[],
        Some(json!({ "email": super_email, "password": super_password })),
    )
    .await?;
    if login.status != 200 && login.status != 201 {
        anyhow::bail!(
            "[seed-tenant] login super admin HTTP {}: {}",
            login.status,
            http::brief(&login.body, 300)
        );
    }
    let token = http::field(&login.body, "accessToken")
        .map(ToString::to_string)
        .ok_or_else(|| anyhow::anyhow!("[seed-tenant] login không trả accessToken"))?;

    // Kiểm tenant đã tồn tại chưa để chạy lại không tạo trùng.
    let list = http::send(
        &client,
        Method::GET,
        &format!("{base}/api/v1/admin/tenants?limit=100"),
        Some(&token),
        &[],
        None,
    )
    .await?;
    let exists = http::rows(&list.body)
        .iter()
        .any(|row| row.get("slug").and_then(Value::as_str) == Some(tenant_slug.as_str()));
    if exists {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "status": "exists",
                "slug": tenant_slug,
                "email": admin_email,
            }))?
        );
        return Ok(true);
    }

    let created = http::send(
        &client,
        Method::POST,
        &format!("{base}/api/v1/admin/tenants"),
        Some(&token),
        &[],
        Some(json!({
            "name": tenant_name,
            "slug": tenant_slug,
            // `plan` bắt buộc theo TenantCreateDto.
            "plan": plan,
            "adminEmail": admin_email,
            "adminPassword": admin_password,
        })),
    )
    .await?;
    if created.status != 200 && created.status != 201 {
        anyhow::bail!(
            "[seed-tenant] tạo tenant HTTP {}: {}",
            created.status,
            http::brief(&created.body, 300)
        );
    }

    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "status": "created",
            "slug": tenant_slug,
            "email": admin_email,
            "password": admin_password,
            "tenant": created.body,
        }))?
    );
    Ok(true)
}
