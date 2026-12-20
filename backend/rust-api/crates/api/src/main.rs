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

mod app;
mod auth;
mod bootstrap;
mod config;
mod cron;
mod crud;
mod error;
mod jwt;
mod notify_transport;
mod ratelimit;
mod routes;
mod seed;
mod state;
mod storage;

use std::{net::SocketAddr, sync::Arc, time::Duration};

use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

use crate::{config::Config, state::AppState};

/// Chế độ chạy của binary, chọn bằng cờ đầu tiên sau tên binary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunMode {
    /// Mặc định: HTTP API + background workers (trừ khi `RUN_BACKGROUND_WORKERS=false`).
    Api,
    /// `--worker`: chỉ background workers (outbox, cron, GPS UDP), không HTTP.
    Worker,
    Migrate,
    Seed,
    Health,
}

fn parse_run_mode(args: &[String]) -> RunMode {
    match args.get(1).map(String::as_str) {
        Some("--health") => RunMode::Health,
        Some("--migrate") => RunMode::Migrate,
        Some("--seed") => RunMode::Seed,
        Some("--worker") => RunMode::Worker,
        _ => RunMode::Api,
    }
}

/// `RUN_BACKGROUND_WORKERS` mặc định bật; chỉ tắt với `false`/`0`/`no`/`off`.
fn parse_background_workers(raw: Option<&str>) -> bool {
    match raw.map(str::trim).filter(|value| !value.is_empty()) {
        None => true,
        Some(value) => !matches!(
            value.to_ascii_lowercase().as_str(),
            "false" | "0" | "no" | "off"
        ),
    }
}

/// Quyết định task nền nào được spawn theo mode + môi trường.
///
/// Tiến trình HTTP (`Api`) **luôn** bật SSE listener để client trên tiến trình
/// này nhận `pg_notify` từ outbox/worker khác, kể cả khi
/// `RUN_BACKGROUND_WORKERS=false` tắt outbox/cron/GPS UDP. `--worker` không
/// phục vụ SSE nên không mở listener vô ích.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BackgroundPlan {
    event_listener: bool,
    workers: bool,
}

fn background_plan(mode: RunMode, background_workers_raw: Option<&str>) -> BackgroundPlan {
    match mode {
        RunMode::Api => BackgroundPlan {
            event_listener: true,
            workers: parse_background_workers(background_workers_raw),
        },
        RunMode::Worker => BackgroundPlan {
            event_listener: false,
            workers: true,
        },
        RunMode::Migrate | RunMode::Seed | RunMode::Health => BackgroundPlan {
            event_listener: false,
            workers: false,
        },
    }
}

/// Spawn SSE listener (LISTEN/NOTIFY PostgreSQL → broadcast local). Chỉ gọi
/// trên tiến trình HTTP đang phục vụ `GET /api/v1/events`.
fn spawn_event_listener(state: &AppState) {
    // Task tự chạy nền; bỏ JoinHandle ở đây không huỷ task (tokio detach).
    let _events_listener = routes::events::spawn_listener(state.clone());
}

/// Spawn outbox + cron + GPS UDP (không gồm SSE listener).
fn spawn_background_workers(state: &AppState) {
    // Outbox: phát event nghiệp vụ (webhook + thông báo + SSE).
    routes::outbox::spawn(state.clone());

    // Cron nền: dọn thông báo 00:00, tổng hợp giao hàng 06:00 (thay
    // TasksService của Nest).
    cron::spawn(state.clone());

    // Thiết bị GPS: UDP listener chạy song song với HTTP (thay service Go).
    if state.config.gps_udp_port > 0 {
        tokio::spawn(routes::gps::run_udp_listener(
            state.clone(),
            state.config.gps_udp_port,
        ));
    } else {
        tracing::info!("gps udp listener tắt (UDP_PORT=0)");
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    let args: Vec<String> = std::env::args().collect();
    let mode = parse_run_mode(&args);

    // `smartlogi-api --health` — probe HTTP cho container HEALTHCHECK.
    //
    // Image runtime là `debian:bookworm-slim` và **không** cài `curl`/`wget`
    // (thêm chúng chỉ để healthcheck sẽ phình image, thêm CVE và cần mạng lúc
    // build). Docker HEALTHCHECK gọi lại chính binary với cờ này, nên probe
    // luôn khớp với định dạng `/api/v1/health` mà gateway cũng dùng để chờ.
    if mode == RunMode::Health {
        return probe_health().await;
    }

    // `--migrate` / `--seed` thay container `db-migrator` (Node + Prisma) cũ:
    // cùng binary, cùng DATABASE_URL, không cần toolchain Node.
    if matches!(mode, RunMode::Migrate | RunMode::Seed) {
        dotenvy::dotenv().ok();
        let config = Config::from_env()?;
        let pool = infra::connect(&config.database_url, config.db_max_connections).await?;
        bootstrap::ensure_platform_tables(&pool).await?;
        bootstrap::run_migrations(&pool).await?;
        if mode == RunMode::Seed {
            let force = std::env::var("FORCE_RESEED")
                .map(|value| value.eq_ignore_ascii_case("true"))
                .unwrap_or(false);
            seed::run(&pool, force).await?;
        }
        pool.close().await;
        return Ok(());
    }

    tracing_subscriber::registry()
        .with(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,tower_http=debug".into()))
        .with(tracing_subscriber::fmt::layer())
        .init();

    let config = Arc::new(Config::from_env()?);
    tracing::info!(
        environment = %config.app_env,
        port = config.port,
        mode = ?mode,
        "smartlogi rust api starting"
    );

    let pool = infra::connect(&config.database_url, config.db_max_connections).await?;

    // Bảng platform mà binary tự cần (thay `initDB()` của webhook-service Go).
    // Lỗi DDL không chặn API nghiệp vụ: route webhook sẽ trả lỗi DB rõ ràng nếu
    // bảng thiếu, còn phần còn lại vẫn phục vụ.
    if let Err(error) = bootstrap::ensure_platform_tables(&pool).await {
        tracing::warn!(error = %error, "không tạo được bảng platform; webhook /status có thể lỗi");
    }
    let shared = AppState {
        db: pool.clone(),
        config: config.clone(),
        rate_limiter: std::sync::Arc::new(ratelimit::RateLimiter::with_pool(pool.clone())),
        idempotency: std::sync::Arc::new(routes::webhook::Idempotency::new()),
        events: routes::events::channel(),
    };

    if mode == RunMode::Worker {
        // `--worker`: chạy nền độc lập (tách khỏi container HTTP), không bind
        // listener HTTP và không mở SSE listener (worker không phục vụ SSE).
        let plan = background_plan(mode, None);
        tracing::info!("worker mode: bật outbox + cron + GPS UDP, không HTTP/SSE listener");
        if plan.workers {
            spawn_background_workers(&shared);
        }
        shutdown_signal().await;
        pool.close().await;
        tracing::info!("worker shutdown complete");
        return Ok(());
    }

    // Kho POD (LocalStack/MinIO/AWS): bảo đảm bucket tồn tại trước khi tài xế
    // upload. Chạy nền có retry để S3 khởi động chậm không chặn API; lỗi chỉ
    // cảnh báo (upload sẽ trả 503 kèm lý do nếu bucket vẫn thiếu).
    if let Some(s3) = storage::S3Config::from_config(&config) {
        tokio::spawn(async move {
            for attempt in 1..=15_u32 {
                match storage::ensure_bucket(&s3).await {
                    Ok(()) => {
                        tracing::info!(bucket = %s3.bucket, "s3 bucket sẵn sàng");
                        return;
                    }
                    Err(error) => {
                        tracing::warn!(attempt, %error, "s3: chưa tạo được bucket");
                        tokio::time::sleep(Duration::from_secs(2)).await;
                    }
                }
            }
            tracing::error!(
                bucket = %s3.bucket,
                "s3: không tạo được bucket sau nhiều lần thử; upload POD sẽ lỗi"
            );
        });
    }

    let listener = tokio::net::TcpListener::bind(config.socket_addr()).await?;
    tracing::info!(addr = %listener.local_addr()?, "listening");

    let plan = background_plan(
        mode,
        std::env::var("RUN_BACKGROUND_WORKERS").ok().as_deref(),
    );

    // SSE listener luôn chạy trên tiến trình HTTP: client SSE nối vào đây phải
    // nhận được event do worker/outbox khác phát qua `pg_notify`, kể cả khi
    // outbox/cron/GPS UDP bị tắt bởi `RUN_BACKGROUND_WORKERS=false`.
    if plan.event_listener {
        spawn_event_listener(&shared);
    }
    if plan.workers {
        spawn_background_workers(&shared);
    } else {
        tracing::info!(
            "RUN_BACKGROUND_WORKERS=false: bỏ qua outbox/cron/GPS UDP trong tiến trình HTTP (dùng smartlogi-api --worker); SSE listener vẫn chạy"
        );
    }

    axum::serve(
        listener,
        app::router(shared).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;

    pool.close().await;
    tracing::info!("shutdown complete");
    Ok(())
}

/// Gọi `GET /api/v1/health` trên chính tiến trình; thoát 0 khi `database: true`.
///
/// Dùng `std::net` để không cần thêm dependency async HTTP client chỉ cho
/// healthcheck; đây là một request nội bộ rất nhỏ.
async fn probe_health() -> anyhow::Result<()> {
    use std::io::{Read, Write};

    let port = std::env::var("PORT").unwrap_or_else(|_| "8080".to_string());
    let address = format!("127.0.0.1:{port}");

    let mut stream = std::net::TcpStream::connect(&address)?;
    stream.set_read_timeout(Some(std::time::Duration::from_secs(4)))?;
    stream.write_all(
        format!("GET /api/v1/health HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    )?;

    let mut response = String::new();
    stream.read_to_string(&mut response)?;

    let healthy = response.starts_with("HTTP/1.1 200") && response.contains("\"database\":true");
    if !healthy {
        anyhow::bail!(
            "health probe failed: {}",
            response.lines().next().unwrap_or("")
        );
    }
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("failed to install Ctrl+C handler");
    };

    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("failed to install SIGTERM handler")
            .recv()
            .await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }

    tracing::info!("shutdown signal received");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn run_mode_parses_flags() {
        assert_eq!(parse_run_mode(&args(&["smartlogi-api"])), RunMode::Api);
        assert_eq!(
            parse_run_mode(&args(&["smartlogi-api", "--worker"])),
            RunMode::Worker
        );
        assert_eq!(
            parse_run_mode(&args(&["smartlogi-api", "--migrate"])),
            RunMode::Migrate
        );
        assert_eq!(
            parse_run_mode(&args(&["smartlogi-api", "--seed"])),
            RunMode::Seed
        );
        assert_eq!(
            parse_run_mode(&args(&["smartlogi-api", "--health"])),
            RunMode::Health
        );
        assert_eq!(
            parse_run_mode(&args(&["smartlogi-api", "--unknown"])),
            RunMode::Api
        );
    }

    #[test]
    fn background_workers_default_true_and_false_values() {
        assert!(parse_background_workers(None));
        assert!(parse_background_workers(Some("")));
        assert!(parse_background_workers(Some("  ")));
        assert!(parse_background_workers(Some("true")));
        assert!(parse_background_workers(Some("TRUE")));
        assert!(parse_background_workers(Some("1")));
        assert!(parse_background_workers(Some("yes")));
        assert!(parse_background_workers(Some("on")));
        assert!(!parse_background_workers(Some("false")));
        assert!(!parse_background_workers(Some("FALSE")));
        assert!(!parse_background_workers(Some("0")));
        assert!(!parse_background_workers(Some("no")));
        assert!(!parse_background_workers(Some("off")));
    }

    #[test]
    fn http_always_keeps_event_listener_even_with_workers_disabled() {
        let default = background_plan(RunMode::Api, None);
        assert!(default.event_listener);
        assert!(default.workers);

        let split = background_plan(RunMode::Api, Some("false"));
        assert!(
            split.event_listener,
            "RUN_BACKGROUND_WORKERS=false không được tắt SSE listener trên HTTP"
        );
        assert!(!split.workers, "outbox/cron/GPS UDP phải tắt trên HTTP");
    }

    #[test]
    fn worker_mode_runs_workers_without_event_listener() {
        let plan = background_plan(RunMode::Worker, Some("false"));
        assert!(
            !plan.event_listener,
            "worker không phục vụ SSE nên không mở listener"
        );
        assert!(plan.workers, "worker luôn chạy outbox/cron/GPS UDP");
    }

    #[test]
    fn utility_modes_spawn_nothing() {
        for mode in [RunMode::Migrate, RunMode::Seed, RunMode::Health] {
            let plan = background_plan(mode, Some("true"));
            assert!(!plan.event_listener);
            assert!(!plan.workers);
        }
    }
}
