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

//! `soak` — soak nhiều giờ, ghi JSONL mỗi cửa sổ, thay `scripts/rust/soak.mjs`.
//!
//! Token dùng lại giữa các cửa sổ; chỉ đăng nhập lại khi backend trả 401 (đó
//! mới là hồi quy cần bắt). 429 do chính soak vượt rate limit được đếm riêng,
//! không tính là lỗi backend.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::json;

use crate::env;
use crate::http;
use crate::results::{percentile, round1};

const PATHS: &[&str] = &[
    "/orders?limit=20",
    "/inventory?limit=50",
    "/trips?limit=20",
    "/inventory/ledger?limit=20",
    "/tenant/dashboard/stats",
    "/tenant/users?limit=20",
    "/logistics/returns?limit=20",
    "/warehouses?limit=20",
];

struct WindowResult {
    backend: &'static str,
    requests: usize,
    errors: usize,
    throttled: usize,
    error_rate: f64,
    p50: f64,
    p95: f64,
    p99: f64,
    login_failed: Option<String>,
}

pub async fn run() -> Result<bool> {
    let base = env::base_url("http://127.0.0.1:8082");
    let tenant_slug = env::text("TENANT_SLUG", "demo-logistics-vn");
    let email = env::opt("EMAIL").unwrap_or_default();
    let password = env::opt("PASSWORD").unwrap_or_default();
    let hours = env::number("HOURS", 168.0);
    let window = Duration::from_secs_f64(env::number("WINDOW", 300.0));
    let concurrency = env::integer("CONCURRENCY", 4) as usize;
    let max_error_rate = env::number("MAX_ERROR_RATE", 0.01);
    let max_p95 = env::number("MAX_P95_MS", 2000.0);
    let out = env::opt("OUT");
    let rps = env::number("RPS", 10.0);

    if email.is_empty() || password.is_empty() {
        anyhow::bail!("[soak] Thiếu EMAIL/PASSWORD của tài khoản tenant.");
    }

    let client = http::client();
    println!(
        "[soak] {hours}h, cửa sổ {}s, {concurrency} song song — Rust {base}",
        window.as_secs_f64()
    );
    println!("[soak] lúc      backend  req    lỗi  chặn   tỉ lệ    p50      p95      p99");

    let deadline = Instant::now() + Duration::from_secs_f64(hours * 3600.0);
    let mut tokens: HashMap<String, String> = HashMap::new();
    let mut windows = 0_usize;
    let mut failures = 0_usize;

    while Instant::now() < deadline {
        let result = run_window(
            &client,
            &base,
            &tenant_slug,
            &email,
            &password,
            &mut tokens,
            concurrency,
            window,
            rps,
        )
        .await;

        windows += 1;
        if let Some(path) = &out {
            append_jsonl(path, &result)?;
        }
        let at = chrono::Local::now().format("%H:%M:%S").to_string();
        println!(
            "        {at}  {:<6} {:>5} {:>5} {:>5}  {:>6.2}% {:>7}ms {:>7}ms {:>7}ms{}",
            result.backend,
            result.requests,
            result.errors,
            result.throttled,
            result.error_rate * 100.0,
            round1(result.p50),
            round1(result.p95),
            round1(result.p99),
            result
                .login_failed
                .as_ref()
                .map(|message| format!("  login: {message}"))
                .unwrap_or_default(),
        );

        if result.error_rate > max_error_rate || result.p95 > max_p95 {
            failures += 1;
            eprintln!(
                "[soak] cửa sổ vượt ngưỡng (error {:.2}% > {:.2}% hoặc p95 {}ms > {max_p95}ms)",
                result.error_rate * 100.0,
                max_error_rate * 100.0,
                round1(result.p95)
            );
        }
    }

    println!();
    if failures > 0 {
        eprintln!("[soak] KHÔNG đạt: {failures} cửa sổ vượt ngưỡng trên {windows} cửa sổ.");
        return Ok(false);
    }
    println!("[soak] đạt: {windows} cửa sổ, không cửa sổ nào vượt ngưỡng.");
    Ok(true)
}

fn append_jsonl(path: &str, result: &WindowResult) -> Result<()> {
    use std::io::Write;
    let line = json!({
        "at": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        "backend": result.backend,
        "requests": result.requests,
        "errors": result.errors,
        "throttled": result.throttled,
        "errorRate": result.error_rate,
        "p50": round1(result.p50),
        "p95": round1(result.p95),
        "p99": round1(result.p99),
        "loginFailed": result.login_failed,
    });
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(file, "{}", serde_json::to_string(&line)?)?;
    Ok(())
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
async fn run_window(
    client: &reqwest::Client,
    base: &str,
    slug: &str,
    email: &str,
    password: &str,
    tokens: &mut HashMap<String, String>,
    concurrency: usize,
    window: Duration,
    rps: f64,
) -> WindowResult {
    let token = match tokens.get(base) {
        Some(token) => token.clone(),
        None => match login(client, base, slug, email, password).await {
            Ok(token) => {
                tokens.insert(base.to_string(), token.clone());
                token
            }
            Err(error) => {
                // Vẫn chiếm đúng một cửa sổ để không quay cuồng và che mất sự cố.
                tokio::time::sleep(window).await;
                return WindowResult {
                    backend: "rust",
                    requests: 0,
                    errors: 0,
                    throttled: 0,
                    error_rate: 1.0,
                    p50: 0.0,
                    p95: 0.0,
                    p99: 0.0,
                    login_failed: Some(error.to_string().chars().take(160).collect()),
                };
            }
        },
    };

    let latencies = Arc::new(std::sync::Mutex::new(Vec::<f64>::new()));
    let errors = Arc::new(AtomicUsize::new(0));
    let throttled = Arc::new(AtomicUsize::new(0));
    let cursor = Arc::new(AtomicUsize::new(0));
    // Token dùng chung giữa các worker trong cửa sổ: khi một worker nhận 401
    // (access token hết hạn) nó đăng nhập lại và cập nhật đây, các worker khác
    // dùng token mới ở lần gọi kế tiếp. Không có bước này, token hết hạn giữa
    // phiên làm **mọi** request sau đó 401 và soak báo 100% lỗi sai.
    let token = Arc::new(std::sync::Mutex::new(token));
    let deadline = Instant::now() + window;
    let gap = if rps > 0.0 {
        Duration::from_millis(((1000.0 / rps) * concurrency as f64).round().max(1.0) as u64)
    } else {
        Duration::ZERO
    };

    let mut workers = Vec::with_capacity(concurrency);
    for _ in 0..concurrency {
        let client = client.clone();
        let base = base.to_string();
        let slug = slug.to_string();
        let email = email.to_string();
        let password = password.to_string();
        let token = token.clone();
        let latencies = latencies.clone();
        let errors = errors.clone();
        let throttled = throttled.clone();
        let cursor = cursor.clone();

        workers.push(tokio::spawn(async move {
            while Instant::now() < deadline {
                let index = cursor.fetch_add(1, Ordering::Relaxed) % PATHS.len();
                // Sao chép token hiện tại rồi nhả khoá trước khi gửi request.
                let current = token.lock().expect("token").clone();
                let started = Instant::now();
                let mut status = 0_u16;
                if let Ok(response) = client
                    .get(format!("{base}/api/v1{}", PATHS[index]))
                    .headers(http::headers(Some(&current)))
                    .header("x-tenant-slug", &slug)
                    .send()
                    .await
                {
                    status = response.status().as_u16();
                    let _ = response.bytes().await;
                }
                latencies
                    .lock()
                    .expect("latencies")
                    .push(started.elapsed().as_secs_f64() * 1000.0);

                if status == 401 {
                    // Access token hết hạn là hồi quy cần thấy, nhưng trước hết
                    // phải thử đăng nhập lại để phân biệt "token hết hạn" với
                    // "auth hỏng". Nếu đăng nhập được, các request sau đi tiếp
                    // bằng token mới; lần 401 này vẫn đếm là lỗi để không che
                    // mất tín hiệu.
                    if let Ok(fresh) = login(&client, &base, &slug, &email, &password).await {
                        *token.lock().expect("token") = fresh;
                    }
                    errors.fetch_add(1, Ordering::Relaxed);
                } else if status == 429 {
                    throttled.fetch_add(1, Ordering::Relaxed);
                } else if status == 0 || status >= 400 {
                    errors.fetch_add(1, Ordering::Relaxed);
                }

                if !gap.is_zero() {
                    tokio::time::sleep(gap).await;
                }
            }
        }));
    }
    for worker in workers {
        let _ = worker.await;
    }

    let mut sorted = latencies.lock().expect("latencies").clone();
    let requests = sorted.len();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let total_errors = errors.load(Ordering::Relaxed);
    let total_throttled = throttled.load(Ordering::Relaxed);
    let counted = requests.saturating_sub(total_throttled).max(1);

    WindowResult {
        backend: "rust",
        requests,
        errors: total_errors,
        throttled: total_throttled,
        error_rate: if requests == 0 {
            0.0
        } else {
            total_errors as f64 / counted as f64
        },
        p50: percentile(&sorted, 0.5),
        p95: percentile(&sorted, 0.95),
        p99: percentile(&sorted, 0.99),
        login_failed: None,
    }
}
