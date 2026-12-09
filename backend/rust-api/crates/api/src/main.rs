mod ai_worker;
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

use std::{net::SocketAddr, sync::Arc};

use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

use crate::{config::Config, state::AppState};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();

    // `smartlogi-api --health` — probe HTTP cho container HEALTHCHECK.
    //
    // Image runtime là `debian:bookworm-slim` và **không** cài `curl`/`wget`
    // (thêm chúng chỉ để healthcheck sẽ phình image, thêm CVE và cần mạng lúc
    // build). Docker HEALTHCHECK gọi lại chính binary với cờ này, nên probe
    // luôn khớp với định dạng `/api/v1/health` mà gateway cũng dùng để chờ.
    if std::env::args().nth(1).as_deref() == Some("--health") {
        return probe_health().await;
    }

    // `--migrate` / `--seed` thay container `db-migrator` (Node + Prisma) cũ:
    // cùng binary, cùng DATABASE_URL, không cần toolchain Node.
    let command = std::env::args().nth(1);
    if matches!(command.as_deref(), Some("--migrate") | Some("--seed")) {
        dotenvy::dotenv().ok();
        let config = Config::from_env()?;
        let pool = infra::connect(&config.database_url, config.db_max_connections).await?;
        bootstrap::ensure_platform_tables(&pool).await?;
        bootstrap::run_migrations(&pool).await?;
        if command.as_deref() == Some("--seed") {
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
        rate_limiter: std::sync::Arc::new(ratelimit::RateLimiter::new()),
        idempotency: std::sync::Arc::new(routes::webhook::Idempotency::default()),
        events: routes::events::channel(),
    };

    let listener = tokio::net::TcpListener::bind(config.socket_addr()).await?;
    tracing::info!(addr = %listener.local_addr()?, "listening");

    // Outbox: phát event nghiệp vụ (webhook + thông báo) như Nest.
    routes::outbox::spawn(shared.clone());

    // Cron nền: dọn thông báo 00:00, tổng hợp giao hàng 06:00 (thay
    // TasksService của Nest).
    cron::spawn(shared.clone());

    // Thiết bị GPS: UDP listener chạy song song với HTTP (thay service Go).
    if config.gps_udp_port > 0 {
        tokio::spawn(routes::gps::run_udp_listener(
            shared.clone(),
            config.gps_udp_port,
        ));
    } else {
        tracing::info!("gps udp listener tắt (UDP_PORT=0)");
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
