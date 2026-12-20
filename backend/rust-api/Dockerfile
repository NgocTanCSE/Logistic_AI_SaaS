# Copyright 2026 SmartLogi contributors

# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at

#     http://www.apache.org/licenses/LICENSE-2.0

# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.


FROM rust:1.96.1-bookworm AS builder

WORKDIR /app

COPY Cargo.toml rust-toolchain.toml Cargo.lock ./
COPY crates ./crates
# `sqlx::migrate!` nhúng nội dung migration lúc biên dịch; thiếu thư mục này
# thì build image lỗi "migrations directory not found".
COPY migrations ./migrations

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
