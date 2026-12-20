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

//! `sweep` — quét mọi route GET của hợp đồng, báo 5xx.
//!
//! Vì `cargo check` và test đơn vị dựng router bằng `connect_lazy` nên không
//! chạy câu SELECT nào; lỗi cột/kiểu chỉ lộ ra trên schema thật. Route được đọc
//! thẳng từ `routes/contract.rs`.

use anyhow::Result;
use regex::Regex;

use crate::env;
use crate::http;

/// Tham số đường dẫn phải là giá trị có thật, nếu không route trả 404.
const SAMPLES: &[(&str, &str)] = &[
    ("{id}", "00000000-0000-0000-0000-000000000000"),
    ("{deliveryId}", "00000000-0000-0000-0000-000000000000"),
    ("{jobId}", "00000000-0000-0000-0000-000000000000"),
    ("{driverId}", "00000000-0000-0000-0000-000000000000"),
    ("{trackingCode}", "SLG-20261205-000101"),
    ("{code}", "SLG-20261205-000101"),
];

pub async fn run() -> Result<bool> {
    let contract = env::opt("CONTRACT").unwrap_or_else(|| {
        concat!(env!("CARGO_MANIFEST_DIR"), "/../api/src/routes/contract.rs").to_string()
    });
    let base = env::base_url("http://127.0.0.1:8082");
    let token = env::opt("TOKEN");
    let only = env::list("ONLY");
    let expect_4xx = env::flag("EXPECT_4XX");

    let source = std::fs::read_to_string(&contract)
        .map_err(|error| anyhow::anyhow!("không đọc được {contract}: {error}"))?;
    let pattern = Regex::new(r#"method:\s*"GET",\s*\n\s*path:\s*"([^"]+)""#)?;
    let routes: Vec<String> = pattern
        .captures_iter(&source)
        .map(|capture| capture[1].to_string())
        .collect();

    let client = http::client();
    let mut results: Vec<(String, i32, String)> = Vec::new();

    for raw in routes {
        if raw.starts_with("/api/v1/meta") || raw == "/api/v1/health" {
            continue;
        }
        let mut path = raw.strip_prefix("/api/v1").unwrap_or(&raw).to_string();
        for (key, value) in SAMPLES {
            path = path.replace(key, value);
        }
        if path.contains('{') {
            continue;
        }
        if !only.is_empty() && !only.iter().any(|prefix| path.starts_with(prefix.as_str())) {
            continue;
        }

        match http::send(
            &client,
            reqwest::Method::GET,
            &format!("{base}/api/v1{path}"),
            token.as_deref(),
            &[],
            None,
        )
        .await
        {
            Ok(reply) => {
                let bad = reply.status >= 500 || (expect_4xx && reply.status >= 400);
                let message = if bad {
                    http::brief(&reply.body, 160).replace(['\n', '\r'], " ")
                } else {
                    String::new()
                };
                results.push((path, i32::from(reply.status), message));
            }
            Err(error) => results.push((path, -1, error.to_string())),
        }
    }

    let mut failures = 0;
    for (path, status, message) in &results {
        let bad = *status >= 500 || *status == -1 || (expect_4xx && *status >= 400);
        if bad {
            failures += 1;
        }
        println!(
            "{} {:>3} {}{}",
            if bad { "FAIL" } else { "ok  " },
            status,
            path,
            if message.is_empty() {
                String::new()
            } else {
                format!("  {message}")
            }
        );
    }

    println!("\nTổng {} route GET, {} lỗi.", results.len(), failures);
    Ok(failures == 0)
}
