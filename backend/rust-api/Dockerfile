FROM rust:1.88-bookworm AS builder

WORKDIR /app

COPY Cargo.toml rust-toolchain.toml Cargo.lock ./
COPY crates ./crates

# `--locked` để build tái lập: lockfile đã có trong repo.
RUN cargo build --release --locked --bin smartlogi-api

FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

COPY --from=builder /app/target/release/smartlogi-api /usr/local/bin/smartlogi-api

ENV APP_ENV=production
ENV PORT=8080
# Tuỳ chọn: trỏ tới thư mục `dist` của portal Leptos để một binary phục vụ cả
# API (`/api/v1`) và tĩnh + fallback SPA. Không đặt thì chỉ phục vụ API.
# ENV STATIC_DIR=/app/dist
EXPOSE 8080

USER 10001:10001

CMD ["smartlogi-api"]
