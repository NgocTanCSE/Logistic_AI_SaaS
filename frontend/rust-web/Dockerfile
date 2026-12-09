# Image tĩnh cho 5 portal Leptos (tenant, customer, pack, admin, driver).
#
#   docker build -f frontend/rust-web/Dockerfile --build-arg PORTAL=tenant .
#
# Hai nhánh, chọn bằng stage đích:
#
#   prebuilt  (mặc định) — chỉ COPY `crates/<portal>/dist` đã build sẵn.
#             Không cài Rust/trunk/wasm-opt: build vài giây, không cần mạng.
#             Dùng cho `docker compose build` thường ngày.
#
#   built     — biên dịch wasm trong image (rust 1.96.1 + trunk 0.22.2).
#             Cần khi `dist` không có trong context (checkout sạch) hoặc khi
#             muốn tái lập hoàn toàn từ mã nguồn. Chậm và cần mạng.
#
# Compose chọn stage bằng `target:` (xem `docker-compose.yml`), mặc định
# `prebuilt`, đổi bằng `RUST_WEB_TARGET=built`.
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
# `api` = gọi backend thật qua `/api/v1`; `mock` = dữ liệu mô phỏng trong wasm.
# Đây là biến biên dịch (`option_env!`), không đổi được lúc chạy container.
ARG NEXT_PUBLIC_DATA_SOURCE=api
# 1 = tải trước wasm-opt (chậm hơn nhưng wasm nhỏ hơn).
# 0 = bỏ qua wasm-opt (không cần mạng; dùng khi mạng build yếu).
ARG WASM_OPT=1
ARG WASM_OPT_VERSION=version_131

WORKDIR /app

# `trunk` truyền môi trường của tiến trình build vào `option_env!`.
ENV NEXT_PUBLIC_DATA_SOURCE=${NEXT_PUBLIC_DATA_SOURCE}

COPY frontend/rust-web/Cargo.toml frontend/rust-web/Cargo.lock ./frontend/rust-web/
COPY frontend/rust-web/crates ./frontend/rust-web/crates
COPY frontend/rust-web/styles ./frontend/rust-web/styles
COPY packages/ui-tokens/fonts ./packages/ui-tokens/fonts

# Kiểm tra portal tồn tại trước khi build (báo lỗi rõ thay vì "file not found").
RUN test -f "frontend/rust-web/crates/${PORTAL}/Cargo.toml" \
    || (echo "portal không tồn tại: ${PORTAL} (tenant, customer, pack, admin, driver)" >&2; exit 1)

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
      cd "frontend/rust-web/crates/${PORTAL}" && trunk build --release; \
    else \
      cd "frontend/rust-web/crates/${PORTAL}" && trunk build --release --no-default-features; \
    fi

# ---------------------------------------------------------------------------
# Nền runtime dùng chung
# ---------------------------------------------------------------------------
FROM nginx:1.27-alpine AS runtime

# wasm và manifest phải đúng MIME; `/etc/nginx/mime.types` của image đã có wasm,
# còn webmanifest thì không — nginx.conf gán riêng (`default_type`).
COPY frontend/rust-web/nginx.conf /etc/nginx/conf.d/default.conf

EXPOSE 80

# ---------------------------------------------------------------------------
# prebuilt (mặc định): dùng `dist` đã có trong repo, không cần toolchain
# ---------------------------------------------------------------------------
FROM runtime AS prebuilt

ARG PORTAL=tenant

# Kiểm tra `dist` thật sự có index.html: copy thư mục rỗng sẽ phục vụ 404 và
# lỗi chỉ lộ ra khi mở trình duyệt.
COPY frontend/rust-web/crates/${PORTAL}/dist /usr/share/nginx/html
RUN test -f /usr/share/nginx/html/index.html \
    || (echo "thiếu crates/${PORTAL}/dist/index.html — chạy frontend/rust-web/build.sh ${PORTAL}" >&2; exit 1)

# ---------------------------------------------------------------------------
# built: copy kết quả vừa biên dịch
# ---------------------------------------------------------------------------
FROM runtime AS built

ARG PORTAL=tenant

COPY --from=builder /app/frontend/rust-web/crates/${PORTAL}/dist /usr/share/nginx/html
RUN test -f /usr/share/nginx/html/index.html \
    || (echo "trunk không sinh index.html cho ${PORTAL}" >&2; exit 1)
