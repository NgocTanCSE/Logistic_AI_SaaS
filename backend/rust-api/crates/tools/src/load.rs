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

//! `load` — đo tải p50/p95/p99 + error rate, thay `scripts/rust/load.mjs`.
//!
//! Ngưỡng tuyệt đối `MAX_P95_MS` / `MAX_ERROR_RATE` (không so với backend khác).

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::json;

use crate::env;
use crate::http;
use crate::results::{percentile, round1};

const ALL_PATHS: &[&str] = &[
    "/orders?limit=20",
    "/products?limit=50",
    "/inventory?limit=50",
    "/trips?limit=20",
    "/logistics/shipments?limit=20",
    "/logistics/returns?limit=20",
    "/inventory/ledger?limit=20",
    "/tenant/users?limit=20",
    "/tenant/dashboard/stats",
    "/logistics/finance/remittances?limit=20",
    "/bins?limit=50",
    "/warehouses?limit=20",
];

struct Measurement {
    requests: usize,
    errors: usize,
    error_rate: f64,
    p50: f64,
    p95: f64,
    p99: f64,
    mean: f64,
    per_route: Vec<(String, usize, usize, f64)>,
}

pub async fn run() -> Result<bool> {
    let base = env::base_url("http://127.0.0.1:8082");
    let tenant_slug = env::text("TENANT_SLUG", "demo-logistics-vn");
    let email = env::opt("EMAIL").unwrap_or_default();
    let password = env::opt("PASSWORD").unwrap_or_default();
    let duration = Duration::from_secs_f64(env::number("DURATION", 30.0));
    let concurrency = env::integer("CONCURRENCY", 8) as usize;
    let max_p95 = env::number("MAX_P95_MS", 2000.0);
    let max_error_rate = env::number("MAX_ERROR_RATE", 0.01);
    let only = env::list("ONLY");

    if email.is_empty() || password.is_empty() {
        anyhow::bail!("[load] Thiếu EMAIL/PASSWORD của tài khoản tenant.");
    }

    let paths: Vec<String> = ALL_PATHS
        .iter()
        .filter(|path| {
            only.is_empty() || only.iter().any(|needle| path.starts_with(needle.as_str()))
        })
        .map(ToString::to_string)
        .collect();

    let client = http::client();
    let token = login(&client, &base, &tenant_slug, &email, &password).await?;

    println!(
        "[load] {base} — {concurrency} song song, {}s",
        duration.as_secs_f64()
    );

    let result = measure(
        &client,
        &base,
        &tenant_slug,
        &email,
        &password,
        &token,
        &paths,
        concurrency,
        duration,
    )
    .await;

    println!("\nbackend  request   lỗi    p50      p95      p99      mean");
    println!(
        "{:<24} {:>6} {:>4}  {:>7}ms {:>7}ms {:>7}ms {:>7}ms",
        base,
        result.requests,
        result.errors,
        round1(result.p50),
        round1(result.p95),
        round1(result.p99),
        round1(result.mean),
    );

    let mut slowest = result.per_route.clone();
    slowest.sort_by(|a, b| b.3.partial_cmp(&a.3).unwrap_or(std::cmp::Ordering::Equal));
    println!("[load] route p95 chậm nhất:");
    for (path, requests, errors, p95) in slowest.iter().take(5) {
        println!(
            "        {:<42} p95 {:>7}ms · lỗi {errors}/{requests}",
            path,
            round1(*p95)
        );
    }

    if let Some(out) = env::opt("OUT") {
        let report = json!({
            "generatedAt": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            "concurrency": concurrency,
            "durationMs": duration.as_millis() as u64,
            "maxP95Ms": max_p95,
            "maxErrorRate": max_error_rate,
            "requests": result.requests,
            "errors": result.errors,
            "errorRate": result.error_rate,
            "p50": round1(result.p50),
            "p95": round1(result.p95),
            "p99": round1(result.p99),
            "mean": round1(result.mean),
            "slowest": slowest.iter().map(|(path, requests, errors, p95)| json!({
                "path": path,
                "requests": requests,
                "errors": errors,
                "p95": round1(*p95),
            })).collect::<Vec<_>>(),
        });
        std::fs::write(&out, serde_json::to_vec_pretty(&report)?)?;
        println!("[load] báo cáo: {out}");
    }

    let errors_ok = result.error_rate <= max_error_rate;
    let p95_ok = result.p95 <= max_p95;
    if !errors_ok || !p95_ok {
        eprintln!(
            "[load] KHÔNG đạt ngưỡng: p95 {}ms (≤ {max_p95}) · error rate {:.2}% (≤ {:.2}%)",
            round1(result.p95),
            result.error_rate * 100.0,
            max_error_rate * 100.0
        );
        return Ok(false);
    }
    println!("[load] đạt ngưỡng p95 và error rate.");
    Ok(true)
}

async fn login(
    client: &reqwest::Client,
    base: &str,
    slug: &str,
    email: &str,
    password: &str,
) -> Result<String> {
    for _ in 0..3 {
        let reply = http::send(
            client,
            reqwest::Method::POST,
            &format!("{base}/api/v1/tenant/auth/login"),
            None,
            &[("x-tenant-slug", slug)],
            Some(json!({ "email": email, "password": password })),
        )
        .await?;

        if reply.status == 429 {
            println!("[load] login bị giới hạn tần suất, chờ 65s");
            tokio::time::sleep(Duration::from_secs(65)).await;
            continue;
        }
        if reply.status != 200 && reply.status != 201 {
            anyhow::bail!("login {base} HTTP {}", reply.status);
        }
        let token = http::field(&reply.body, "accessToken")
            .ok_or_else(|| anyhow::anyhow!("login {base} không trả accessToken"))?;
        return Ok(token.to_string());
    }
    anyhow::bail!("login {base} bị giới hạn tần suất")
}

#[allow(clippy::too_many_arguments)]
async fn measure(
    client: &reqwest::Client,
    base: &str,
    slug: &str,
    email: &str,
    password: &str,
    token: &str,
    paths: &[String],
    concurrency: usize,
    duration: Duration,
) -> Measurement {
    let latencies = Arc::new(std::sync::Mutex::new(Vec::<f64>::new()));
    let per_route = Arc::new(std::sync::Mutex::new(
        HashMap::<String, (Vec<f64>, usize)>::new(),
    ));
    let cursor = Arc::new(AtomicUsize::new(0));
    let errors = Arc::new(AtomicUsize::new(0));
    // Token chia sẻ giữa các worker; đăng nhập lại khi gặp 401 (token 15 phút)
    // để phép đo dài không biến thành phép thử token hết hạn.
    let token = Arc::new(std::sync::Mutex::new(token.to_string()));
    let deadline = Instant::now() + duration;

    let mut workers = Vec::with_capacity(concurrency);
    for _ in 0..concurrency {
        let client = client.clone();
        let base = base.to_string();
        let slug = slug.to_string();
        let email = email.to_string();
        let password = password.to_string();
        let token = token.clone();
        let paths = paths.to_vec();
        let latencies = latencies.clone();
        let per_route = per_route.clone();
        let cursor = cursor.clone();
        let errors = errors.clone();

        workers.push(tokio::spawn(async move {
            while Instant::now() < deadline {
                let index = cursor.fetch_add(1, Ordering::Relaxed) % paths.len();
                let path = &paths[index];
                let started = Instant::now();
                let current = token.lock().expect("token").clone();
                let mut status = 0_u16;
                if let Ok(response) = client
                    .get(format!("{base}/api/v1{path}"))
                    .headers(http::headers(Some(&current)))
                    .header("x-tenant-slug", &slug)
                    .send()
                    .await
                {
                    status = response.status().as_u16();
                    // Đọc hết body để đo cả chi phí serialize như bản JS.
                    let _ = response.bytes().await;
                }
                if status == 401 {
                    // Token hết hạn giữa phép đo: lấy token mới cho các request sau.
                    if let Ok(fresh) = login(&client, &base, &slug, &email, &password).await {
                        *token.lock().expect("token") = fresh;
                    }
                }
                let elapsed = started.elapsed().as_secs_f64() * 1000.0;

                latencies.lock().expect("latencies").push(elapsed);
                let mut map = per_route.lock().expect("per-route");
                let bucket = map.entry(path.clone()).or_insert_with(|| (Vec::new(), 0));
                bucket.0.push(elapsed);
                if status == 0 || status >= 500 {
                    bucket.1 += 1;
                    errors.fetch_add(1, Ordering::Relaxed);
                }
            }
        }));
    }
    for worker in workers {
        let _ = worker.await;
    }

    let all = latencies.lock().expect("latencies").clone();
    let mut sorted = all.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let total_errors = errors.load(Ordering::Relaxed);
    let request_count = all.len();

    let mut per: Vec<(String, usize, usize, f64)> = per_route
        .lock()
        .expect("per-route")
        .iter()
        .map(|(path, (values, route_errors))| {
            let mut route_sorted = values.clone();
            route_sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            (
                path.clone(),
                values.len(),
                *route_errors,
                percentile(&route_sorted, 0.95),
            )
        })
        .collect();
    per.sort_by(|a, b| a.0.cmp(&b.0));

    Measurement {
        requests: request_count,
        errors: total_errors,
        error_rate: if request_count == 0 {
            0.0
        } else {
            total_errors as f64 / request_count as f64
        },
        p50: percentile(&sorted, 0.5),
        p95: percentile(&sorted, 0.95),
        p99: percentile(&sorted, 0.99),
        mean: all.iter().sum::<f64>() / request_count.max(1) as f64,
        per_route: per,
    }
}
