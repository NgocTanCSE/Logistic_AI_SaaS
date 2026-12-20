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


# Image tĩnh cho 8 portal Leptos (tenant, warehouse, logistics, accounting,
# pack, customer, admin, driver).
#
#   docker build -f frontend/rust-web/Dockerfile --build-arg PORTAL=tenant .
#
# Hai nhánh, chọn bằng stage đích:
#
#   built     (mặc định) — biên dịch wasm trong image (rust 1.96.1 + trunk
#             0.22.2). Không cần `dist` trên máy: đây là đường build duy nhất
#             tái lập được từ mã nguồn. Chậm và cần mạng.
#
#   prebuilt  — chỉ COPY `crates/<portal>/dist` đã build sẵn trên máy
#             (`frontend/rust-web/build.sh <portal>`). Nhanh, không cần mạng;
#             chỉ dùng khi dev UI mà không muốn chờ biên dịch.
#
# Compose chọn stage bằng `target:` (xem `docker-compose.yml`), mặc định
# `built`, đổi bằng `RUST_WEB_TARGET=prebuilt`.
#
# Ghi chú biên dịch:
# - `trunk 0.22.2` đòi rustc ≥ 1.96.1 (xem `frontend/rust-web/rust-toolchain.toml`).
# - Trunk tự tải `wasm-bindgen` và `wasm-opt` từ GitHub ở lần build đầu. Mạng
#   chậm/chặn làm bước `wasm-opt` timeout, nên image tải trước hai công cụ này
#   bằng `curl` có retry. `WASM_OPT=0` để bỏ qua tối ưu hoá (build nhanh hơn).

# ---------------------------------------------------------------------------
# Nhánh biên dịch wasm (chỉ dùng khi target=built)
# ---------------------------------------------------------------------------
FROM rust:1.96.1-bookworm AS builder

RUN apt-get update \
    && apt-get install -y --no-install-recommends curl xz-utils \
    && rm -rf /var/lib/apt/lists/*

RUN cargo install trunk --locked --version 0.22.2 \
    && rustup target add wasm32-unknown-unknown \
    && cargo install wasm-bindgen-cli --version 0.2.130 --locked

ARG PORTAL=tenant
# Tile server bản đồ TMS; trunk nhúng giá trị này qua `option_env!("MAP_TILE_URL")`
# vào wasm lúc build (mặc định OpenStreetMap, khớp CSP img-src của nginx).
ARG MAP_TILE_URL=https://{s}.tile.openstreetmap.org/{z}/{x}/{y}.png

# Tiền tố công khai khi nhiều site chạy chung một origin (C4). Rỗng = mỗi portal
# một cổng, phục vụ ở `/` như trước.
ARG PUBLIC_URL=/
# `SITE_BASE` là tiền tố mà wasm dùng để ghép link nội bộ. Mặc định lấy bằng
# `PUBLIC_URL`; compose chỉ truyền `PUBLIC_URL` nên nếu để rỗng ở đây, mọi link
# trong site sẽ trỏ về `/x` thay vì `/warehouse/x` và bấm vào là 404.
ARG SITE_BASE=${PUBLIC_URL}
# 1 = tải trước wasm-opt (chậm hơn nhưng wasm nhỏ hơn).
# 0 = bỏ qua wasm-opt (không cần mạng; dùng khi mạng build yếu).
ARG WASM_OPT=1
ARG WASM_OPT_VERSION=version_131

WORKDIR /app

# `trunk` truyền môi trường của tiến trình build vào `option_env!`.
ENV SITE_BASE=${SITE_BASE}
ENV MAP_TILE_URL=${MAP_TILE_URL}

COPY frontend/rust-web/Cargo.toml frontend/rust-web/Cargo.lock ./frontend/rust-web/
COPY frontend/rust-web/crates ./frontend/rust-web/crates
COPY frontend/rust-web/styles ./frontend/rust-web/styles
COPY packages/ui-tokens/fonts ./packages/ui-tokens/fonts

# Kiểm tra portal tồn tại trước khi build (báo lỗi rõ thay vì "file not found").
RUN test -f "frontend/rust-web/crates/${PORTAL}/Cargo.toml" \
    || (echo "portal không tồn tại: ${PORTAL} (tenant, warehouse, logistics, accounting, pack, customer, admin, driver)" >&2; exit 1)

# Tải trước wasm-opt để trunk không phải tải giữa lúc build (nguồn timeout hay
# gặp). `--retry-all-errors` vì lỗi hay gặp là "error decoding response body"
# (kết nối bị cắt), không phải HTTP 4xx/5xx.
RUN if [ "${WASM_OPT}" = "1" ]; then \
      mkdir -p /root/.cache/trunk \
      && curl --fail --location --retry 5 --retry-all-errors --retry-delay 3 \
             --connect-timeout 20 --max-time 600 \
             -o /tmp/wasm-opt.tar.gz \
             "https://github.com/WebAssembly/binaryen/releases/download/${WASM_OPT_VERSION}/binaryen-${WASM_OPT_VERSION}-x86_64-linux.tar.gz" \
      && tar -xzf /tmp/wasm-opt.tar.gz -C /tmp \
      && mv "/tmp/binaryen-${WASM_OPT_VERSION}" "/root/.cache/trunk/wasm-opt-${WASM_OPT_VERSION}" \
      && chmod +x "/root/.cache/trunk/wasm-opt-${WASM_OPT_VERSION}/bin/wasm-opt" \
      && rm -f /tmp/wasm-opt.tar.gz; \
    fi

RUN if [ "${WASM_OPT}" = "1" ]; then \
      cd "frontend/rust-web/crates/${PORTAL}" && trunk build --release --public-url "${PUBLIC_URL}"; \
    else \
      cd "frontend/rust-web/crates/${PORTAL}" && trunk build --release --no-default-features --public-url "${PUBLIC_URL}"; \
    fi

# ---------------------------------------------------------------------------
# Nền runtime dùng chung
# ---------------------------------------------------------------------------
FROM nginx:1.27-alpine AS runtime

# wasm và manifest phải đúng MIME; `/etc/nginx/mime.types` của image đã có wasm,
# còn webmanifest thì không — nginx.conf gán riêng (`default_type`).
COPY frontend/rust-web/nginx.conf /etc/nginx/conf.d/default.conf
# Header bảo mật + CSP dùng chung cho portal nginx, driver nginx và edge.
COPY deploy/edge/security-headers.conf /etc/nginx/snippets/security-headers.conf
# Tách <script> inline do Trunk sinh ra file tĩnh để CSP không cần unsafe-inline.
COPY deploy/edge/externalize-inline-scripts.sh /usr/local/bin/externalize-inline-scripts.sh
RUN chmod +x /usr/local/bin/externalize-inline-scripts.sh

EXPOSE 80

# ---------------------------------------------------------------------------
# prebuilt (mặc định): dùng `dist` đã có trong repo, không cần toolchain
# ---------------------------------------------------------------------------
FROM runtime AS prebuilt

ARG PORTAL=tenant
ARG PUBLIC_URL=/

# Kiểm tra `dist` thật sự có index.html: copy thư mục rỗng sẽ phục vụ 404 và
# lỗi chỉ lộ ra khi mở trình duyệt.
COPY frontend/rust-web/crates/${PORTAL}/dist /usr/share/nginx/html
RUN test -f /usr/share/nginx/html/index.html \
    || (echo "thiếu crates/${PORTAL}/dist/index.html — chạy frontend/rust-web/build.sh ${PORTAL}" >&2; exit 1)
RUN /usr/local/bin/externalize-inline-scripts.sh \
      /usr/share/nginx/html/index.html /usr/share/nginx/html "${PUBLIC_URL}"

# ---------------------------------------------------------------------------
# built: copy kết quả vừa biên dịch
# ---------------------------------------------------------------------------
FROM runtime AS built

ARG PORTAL=tenant
ARG PUBLIC_URL=/

COPY --from=builder /app/frontend/rust-web/crates/${PORTAL}/dist /usr/share/nginx/html
RUN test -f /usr/share/nginx/html/index.html \
    || (echo "trunk không sinh index.html cho ${PORTAL}" >&2; exit 1)
RUN /usr/local/bin/externalize-inline-scripts.sh \
      /usr/share/nginx/html/index.html /usr/share/nginx/html "${PUBLIC_URL}"
