<!--
  Copyright 2026 SmartLogi contributors

  Licensed under the Apache License, Version 2.0 (the "License");
  you may not use this file except in compliance with the License.
  You may obtain a copy of the License at

      http://www.apache.org/licenses/LICENSE-2.0

  Unless required by applicable law or agreed to in writing, software
  distributed under the License is distributed on an "AS IS" BASIS,
  WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
  See the License for the specific language governing permissions and
  limitations under the License.
-->

# SmartLogi AI SaaS — tài liệu kỹ thuật

SmartLogi là nền tảng quản lý kho (WMS) và điều vận (TMS) nhiều khách thuê, viết bằng Rust
(axum + Leptos). Tài liệu này mô tả **đúng trạng thái mã nguồn hiện tại**.

---

## 1. Kiến trúc thật

```
8 portal Leptos (wasm, nginx tĩnh)   ops / warehouse / logistics / accounting / pack / client / admin / driver (PWA)
        │  /  (trang chọn ứng dụng) + /api/  (nginx portal proxy; edge :4200 định tuyến subpath)
        ▼
backend/rust-api (axum, :8080 nội bộ / :8082 ra host)
        │  - /api/v1/*           toàn bộ route nghiệp vụ (JWT hoặc X-API-Key)
        │  - /api/v1/events      SSE realtime (pg_notify/LISTEN + poll fallback)
        │  - /api/v1/public/*    tra cứu / xác thực vận đơn công khai
        │  - /api/v1/gps/ingest  + UDP :8091
        │  - /api/v1/inbound/webhooks/*
        │  - /api/v1/ai/v1/*     + /api/v1/routing/solve (VRP time window/capacity/OSRM)
        │  - outbox dispatcher nền (EVENT nội bộ + SSE nghiệp vụ + WEBHOOK khách)
        │  - cron nền (dọn thông báo 00:00, tổng hợp giao hàng 06:00)
        │  - tuỳ chọn `--worker`: outbox + cron + GPS UDP, không HTTP/SSE listener
        ▼
Postgres/PostGIS  (một schema `public` + row-level-security theo tenant_id)
+ S3 (LocalStack) — ảnh POD / chữ ký (bucket tự tạo idempotent lúc khởi động)
Edge nginx :4200 (landing + 8 portal subpath + security headers/CSP; TLS opt-in
qua docker-compose.tls.yml với TLS_CERT_PATH/TLS_KEY_PATH)
```

- **rust-api** là backend duy nhất. GPS ingest, webhook ra ngoài, AI (VRP + dự báo), SSE, cron
  và outbox dispatcher đều nằm trong cùng binary.
- **Không dùng** gateway Node, backend Nest, Redis, Kafka hay service Python trong đường chạy.
  Shared state giữa các replica dùng PostgreSQL: rate limit (`rate_limit_buckets`), idempotency
  webhook (`webhook_idempotency`), cron advisory lock (`pg_try_advisory_lock`) và SSE fan-out
  (`pg_notify`/`LISTEN` + fallback poll `notifications` keyset phân trang hết burst >200). Outbox
  claim bằng `FOR UPDATE SKIP LOCKED`; tự requeue event kẹt `PROCESSING` quá 5 phút (hoặc `FAILED`
  nếu hết lượt thử). Sau khi xử lý `EVENT` + xếp hàng webhook, outbox phát thêm SSE nghiệp vụ
  đúng tenant (`order`/`return`/`delivery`/`sos`) với payload sanitize allowlist, không PII; bỏ
  qua `tenant_id=NULL`. Payload `pg_notify` vượt ~8000 byte được thay bằng event tối giản
  `{id, topic, truncated: true}` (local broadcast vẫn đủ) để replica HTTP khác refresh.
- **Worker mode**: mặc định all-in-one (HTTP + SSE listener + outbox/cron/GPS UDP).
  `smartlogi-api --worker` chạy outbox + cron + GPS UDP (nếu `UDP_PORT>0`), không bind HTTP,
  không mở SSE listener, chờ SIGINT/SIGTERM rồi đóng pool. Tiến trình HTTP đặt
  `RUN_BACKGROUND_WORKERS=false` để tắt outbox/cron/GPS UDP khi tách worker; **SSE listener
  vẫn luôn chạy trên HTTP** để client nhận `pg_notify` từ worker/outbox khác.
- Schema DB nằm ở `backend/rust-api/migrations` và áp bởi chính binary Rust
  (`smartlogi-api --migrate`) qua container `db-migrator`; không còn Node/Prisma. Mọi bảng
  nghiệp vụ ở `public`, `Tenant.db_schema_name` chuẩn hoá `public` (migration
  `20240620000000_single_public_schema`). Migration `20240622000000_revoke_app_create` thu hồi
  `CREATE` trên schema `public`/database của `smartlogi_app` (role app chỉ còn DML/sequence).
- Vai trò + quyền là hằng trong `backend/rust-api/crates/domain/src/auth.rs`
  (`Role`, `Permission`), seed ghi thẳng vào `custom_roles`/`role_permissions`.
- Realtime dùng SSE `GET /api/v1/events` fan-out qua `pg_notify`/`LISTEN`; cron chạy trong
  tiến trình với advisory lock và timezone theo từng tenant như bảng §6. Bảng platform
  (`rate_limit_buckets`, `webhook_idempotency`, `webhook_deliveries`) được `bootstrap.rs` tạo
  idempotent; DB lỗi khi rate limit/idempotency fail-closed kèm log.

---

## 2. Trạng thái thật

### Có mã nguồn hoạt động

| Hạng mục | Ghi chú |
|---|---|
| rust-api | `/api/v1/*` — 287/287 route hợp đồng + extension có handler thật; `pending` rỗng |
| Auth ngoài FE | `Authorization: Bearer <jwt>` (portal) hoặc `X-API-Key: <key>` (khoá ở `/api-keys`, quyền theo `scopes`) |
| Reset mật khẩu | Gửi email thật qua provider Email (`EMAIL_PROVIDER=sendgrid` + `SENDGRID_API_KEY` + `EMAIL_FROM`; `console` chỉ log ở dev, production từ chối console), token lưu hash SHA-256 (không plaintext), link `APP_BASE_URL/<portal>/reset-password?token=...&email=...`, giữ thông điệp chống dò tài khoản và xoá token nếu gửi lỗi |
| Audit | Ghi đầy đủ write `tenant_units`, `tenant_notify` (webhook/notification send), AI legacy; `find_tenant` chỉ theo `slug` (test slug `public`) |
| Tra cứu công khai | `GET /api/v1/public/track/{code}`, `GET /api/v1/public/verify/{code}`; che tên/địa chỉ; trang `/client/track` dùng `PublicShell` không nav nhân viên |
| GPS ingest | `/api/v1/gps/ingest` (HTTP, `GPS_AUTH_TOKEN`) + listener UDP `:8091` |
| Webhook ra ngoài | CRUD `client_webhooks`; outbox fan-out theo sự kiện, chặn SSRF, HMAC, retry backoff, idempotency lưu PostgreSQL (`webhook_idempotency`) |
| AI | `routes/ai.rs`: VRP heuristic nhận `time_window` (`start`/`end` phút từ depot), capacity `weight` (kg)/`volume` (m³) fallback `demand`, ma trận OSRM optional (`OSRM_BASE_URL` gọi `/table/v1/driving/...`, fallback haversine × 1.41); `meta` trả `time_windows`/`road_matrix`/`distance_model`/`capacity_unit`; kèm dự báo/churn, train baseline thống kê `demand`/`delivery_time`/`churn` lưu `ai_models`, gọi LLM nếu có key, fallback tất định |
| Outbox | `outbox_events` + dispatcher (`EVENT` xử lý nội bộ + phát SSE nghiệp vụ kind `order`/`return`/`delivery`/`sos` đúng tenant, payload sanitize không PII; `WEBHOOK` gửi khách); retry backoff; requeue `PROCESSING` >5 phút; bỏ qua SSE khi `tenant_id=NULL` |
| Worker mode | `smartlogi-api --worker` chạy outbox/cron/GPS UDP không HTTP, không SSE listener; trên HTTP `RUN_BACKGROUND_WORKERS=false` chỉ tắt outbox/cron/GPS UDP, SSE listener vẫn luôn chạy |
| RLS theo tenant | Một schema `public` + GUC `app.tenant_id`; role `smartlogi_app` là NOSUPERUSER/NOBYPASSRLS |
| 8 portal Leptos | ops / warehouse / logistics / accounting / pack / client / admin / driver (PWA); wasm tĩnh, gọi API cùng origin; sidebar + masthead, liquid glass nhẹ, icon SVG cho hành động; ResourcePage/`/inventory` phân trang server-side; Leaflet vendor local + `MAP_TILE_URL`; SSE realtime có reconnect |
| Bảo mật biên | Security headers + CSP ở edge/portal/driver (`wasm-unsafe-eval`, tile đúng nguồn OSM/`MAP_TILE_URL` — đổi tile phải sửa `deploy/edge/security-headers.conf`); TLS opt-in `docker-compose.tls.yml` (`TLS_CERT_PATH`/`TLS_KEY_PATH`/`TLS_HTTPS_PORT`/`TLS_NGINX_CONF`); `tools/security` lấy tracking code thật (`TRACKING_CODE`), `OTHER_SLUG`/`OTHER_EMAIL`/`OTHER_PASSWORD` + `REQUIRE_ISOLATION` kiểm cách ly |

### Một phần / giới hạn

| Hạng mục | Thực tế |
|---|---|
| Dự báo / AI | Gọi LLM khi có key; thiếu key thì dùng hàm tất định. Có train baseline thống kê trong binary cho `demand`, `delivery_time`, `churn`, lưu `ai_models` (is_current/metrics/metadata); không có model ML/Python service ngoài |
| Email / SMS / push | Gửi thật khi cấu hình SendGrid/Twilio/FCM; override URL cho test/mock: `SENDGRID_API_URL`, `TWILIO_API_BASE`, `FCM_API_URL`, `GOOGLE_JWKS_URL`, `STRIPE_API_BASE` (để trống ⇒ endpoint production). Mặc định `console` chỉ log ở dev, `APP_ENV=production` từ chối console trừ `ALLOW_CONSOLE_NOTIFICATIONS=true` |
| Scale ngang | Rate limit, idempotency webhook, cron advisory lock, outbox `FOR UPDATE SKIP LOCKED` và SSE `LISTEN/NOTIFY` dùng chung PostgreSQL (fallback poll `notifications`); worker tách được bằng `--worker` |

---

## 3. Chạy bằng Docker Compose

Cần file `.env` (copy từ `.env.example`) với tối thiểu `POSTGRES_PASSWORD` và `JWT_SECRET`.
Seed **không** tự chạy (`SEED_ON_START=false`): đặt `SEED_ON_START=true` và cấp
`SEED_SUPER_ADMIN_PASSWORD` / `SEED_TENANT_PASSWORD` nếu muốn có dữ liệu mẫu.

```bash
cp .env.example .env   # điền POSTGRES_PASSWORD, JWT_SECRET
docker compose up -d --build
```

Biến môi trường bổ sung:

- `APP_DB_PASSWORD`: mật khẩu riêng của role `smartlogi_app` (`APP_DB_USER`, mặc định
  `smartlogi_app`; dev mặc định `change_me_app`; production đổi khác `POSTGRES_PASSWORD`);
  `rust-api` dùng trong `DATABASE_URL`, `db-migrator` nhận để migrate/seed; `POSTGRES_PASSWORD`
  chỉ là fallback dev khi `APP_DB_PASSWORD` trống.
- `APP_BASE_URL`: gốc URL public dựng link email reset mật khẩu, mặc định
  `http://localhost:4200`; link dạng `<APP_BASE_URL>/<portal>/reset-password?token=...&email=...`.
  Email reset gửi thật khi đặt `EMAIL_PROVIDER=sendgrid` + `SENDGRID_API_KEY` + `EMAIL_FROM`;
  `EMAIL_PROVIDER=console` chỉ ghi log ở dev (không gửi thật), production từ chối console trừ
  `ALLOW_CONSOLE_NOTIFICATIONS=true`.
- `RUN_BACKGROUND_WORKERS`: mặc định `true`; đặt `false` trên HTTP khi tách worker bằng
  `smartlogi-api --worker` (chỉ tắt outbox/cron/GPS UDP; SSE listener trên HTTP vẫn luôn chạy).
- `OSRM_BASE_URL` (optional): base URL OSRM (không gồm `/table/...`); có giá trị ⇒ VRP gọi
  `/table/v1/driving/...`, trống/lỗi ⇒ fallback haversine × 1.41. VRP hỗ trợ `time_window`
  (`start`/`end` phút từ depot), capacity `weight`/`volume` fallback `demand`; meta trả
  `time_windows`, `road_matrix`, `distance_model`, `capacity_unit`.
- Provider override URL cho test/mock (trống ⇒ production): `SENDGRID_API_URL`, `TWILIO_API_BASE`,
  `FCM_API_URL`, `GOOGLE_JWKS_URL`, `STRIPE_API_BASE`. Google dùng `GOOGLE_CLIENT_ID`,
  `SUPER_ADMIN_GOOGLE_EMAILS` (danh sách email được tự tạo super admin) và
  `GOOGLE_AUTO_PROVISION=true` (tự tạo tenant user).
- `APP_DB_PASSWORD`: mật khẩu role `smartlogi_app` (`APP_DB_USER`, mặc định `smartlogi_app`; dev
  fallback `POSTGRES_PASSWORD` nếu trống).
- `MAP_TILE_URL` (build arg wasm): tile bản đồ TMS, mặc định
  `https://{s}.tile.openstreetmap.org/{z}/{x}/{y}.png`; `PUBLIC_URL`/`SITE_BASE` là build arg theo
  portal (compose truyền `PUBLIC_URL`, Dockerfile/build.sh suy ra `SITE_BASE`; wasm đọc
  `option_env!("SITE_BASE")`).
- `SEED_TENANT_API_KEY`/`SEED_CLIENT_API_KEY` (dev; production bỏ qua seed key demo; raw chỉ
  hiện một lần, DB lưu hash SHA-256).
- `TLS_CERT_PATH`/`TLS_KEY_PATH`/`TLS_HTTPS_PORT`/`TLS_NGINX_CONF`: cert/key, cổng HTTPS và
  nginx config cho `docker-compose.tls.yml` (mặc định `./deploy/tls/fullchain.pem`,
  `./deploy/tls/privkey.pem`, `443`, `./deploy/edge/nginx.tls.conf`; `deploy/tls/` đã
  `.gitignore`, không commit cert thật; HTTP→HTTPS redirect).
- `TRACKING_CODE`, `REQUIRE_ISOLATION`, `OTHER_SLUG`/`OTHER_EMAIL`/`OTHER_PASSWORD`: cho
  `smartlogi-tools security` (mã tracking thật; bắt buộc kiểm cách ly; tài khoản tenant thứ hai).
- `TEST_DATABASE_URL`: integration test DB của crate `api` (trống ⇒ skip; CI trỏ DB đã migrate).
- Cảnh báo SOS: `SOS_HOTLINE`, fallback `DEFAULT_SOS_HOTLINE`, mặc định `support@smartlogi.vn`.
- Runtime tuỳ chọn: `DB_MAX_CONNECTIONS` (10), `REQUEST_TIMEOUT_SECS` (30), `RUST_LOG`,
  `STATIC_DIR` (trống ⇒ chỉ `/api/v1`); `APP_DB_USER` (mặc định `smartlogi_app`) và
  `POSTGRES_PASSWORD` (fallback dev cho `APP_DB_PASSWORD`).
- `smartlogi-tools` khác: `BASE` (fallback `RUST_URL`/`ADMIN_URL`, mặc định
  `http://127.0.0.1:8082`), `SMOKE_TENANT_SLUG`/`SMOKE_EMAIL`/`SMOKE_PASSWORD`, `TENANT_SLUG`
  (mặc định `demo-logistics-vn`), `EMAIL`, `PASSWORD`, `TOKEN`, `DRIVER_TOKEN`, `ONLY`, `OUT`,
  `CONTRACT`, `EXPECT_4XX`, `DURATION` (30), `CONCURRENCY` (8/4), `MAX_P95_MS` (2000),
  `MAX_ERROR_RATE` (0.01), `HOURS` (168), `WINDOW` (300), `RPS` (10), `SUPER_EMAIL`/
  `SUPER_PASSWORD`, `TENANT_NAME`/`TENANT_SLUG`/`TENANT_ADMIN_EMAIL`/`TENANT_ADMIN_PASSWORD`/
  `TENANT_PLAN` (`OPS`).
- `BIND_ADDR`: mặc định `127.0.0.1` (Postgres `:5434`, S3 `:4566`, rust-api `:8082`/
  `:8091/udp`, edge `:4200`); đặt `0.0.0.0` khi cần public ra host/LAN.
- `LOCALSTACK_DEBUG`: mặc định `0` (tắt debug LocalStack); đặt `1` khi cần log.
- Production (`APP_ENV=production`) fail-closed: `JWT_SECRET` ≥ 32 ký tự; `ALLOWED_ORIGINS` bắt
  buộc khác rỗng, không chứa `*` và không trỏ `localhost`/loopback; `APP_BASE_URL` bắt buộc
  `https://` + domain thật; `APP_DB_PASSWORD` ≥ 12 ký tự, không placeholder và khác
  `POSTGRES_PASSWORD` (và `POSTGRES_PASSWORD` ≥ 12 ký tự); `S3_ACCESS_KEY`/`S3_SECRET_KEY` không
  được rỗng hoặc `test`. `db-migrator` cũng nhận `JWT_SECRET`, `ALLOWED_ORIGINS`, `APP_BASE_URL`
  và S3 credential như `rust-api`. Checklist đầy đủ trước khi chạy production ở README gốc
  (“Checklist trước khi chạy production”).

Cổng: `rust-api` `8082` (HTTP) và `8091/udp` (GPS); **edge** `4200` là cửa duy nhất của 8
portal, mỗi app một subpath (`/ops/`, `/warehouse/`, `/logistics/`, `/accounting/`, `/pack/`,
`/client/`, `/admin/`, `/driver/`), và `/` là trang chọn ứng dụng tĩnh
(`deploy/edge/landing/index.html`). Các portal không còn cổng riêng; mỗi portal proxy `/api/`
nội bộ sang `rust-api:8080`. TLS là opt-in: tạo cert (self-signed dev hoặc cert thật trong
`deploy/tls/` đã `.gitignore`; không commit cert thật) rồi chạy:

```bash
install -d deploy/tls
openssl req -x509 -newkey rsa:2048 -nodes -days 30 \
  -subj "/CN=localhost" \
  -addext "subjectAltName=DNS:localhost,IP:127.0.0.1" \
  -keyout deploy/tls/privkey.pem -out deploy/tls/fullchain.pem
docker compose -f docker-compose.yml -f docker-compose.tls.yml up -d --build
```

HTTP :4200 chỉ redirect 301 sang HTTPS (trừ ACME/health); biến tuỳ chọn `TLS_CERT_PATH`,
`TLS_KEY_PATH`, `TLS_HTTPS_PORT` (mặc định 443; khác 443 được tự thêm `:port` vào redirect qua
envsubst template `deploy/edge/nginx.tls.conf` + loader `nginx.tls.loader.conf`), `TLS_NGINX_CONF`
(mặc định `./deploy/edge/nginx.tls.conf`). Webroot ACME mount
`./deploy/tls/acme:/var/www/certbot` (gitignore); `.dockerignore` loại `deploy/tls/**` để cert
không vào build context. Mặc định local vẫn HTTP. Edge/nginx portal/driver gửi security
headers và CSP chặt (`wasm-unsafe-eval`; `img-src` cho phép OSM/`*.tile.openstreetmap.org` —
đổi `MAP_TILE_URL` phải thêm origin vào `deploy/edge/security-headers.conf`).

---

## 4. Nguồn dữ liệu của portal

Portal gọi API thật `/api/v1` cùng origin (nginx của portal proxy `/api/` sang `rust-api:8080`);
không có chế độ mock hay dữ liệu mô phỏng nhúng trong wasm.

### Frontend & tính năng portal

- **Khung & vật liệu**: sidebar trái thu gọn/mở rộng + masthead sticky (dưới `768px` dùng sheet
  trên masthead); liquid glass nhẹ trong `styles/glass.css`; icon SVG inline `ui::Icon` chỉ cho
  hành động/điều hướng thật.
- **Phân trang server-side**: `ResourcePage` đọc `meta.total/page/limit`, gửi `page`/`limit`, hiển
  thị `Trước`/`Sau` + `Trang x/y`; “Sổ tồn kho” `/inventory`, “Phiếu điều chỉnh”
  `/inventory/adjustments`, “Nhật ký kho” `/inventory/ledger` xem được bản ghi cũ hơn trang đầu.
  Endpoint có `meta` và hỗ trợ tìm server (`q`; riêng chuyến dùng `search`): `/inventory`,
  `/client/orders`, `/logistics/trips`, `/vehicles`, `/admin/tenants`. Endpoint có `meta` nhưng
  không hỗ trợ `q` (`/inventory/ledger`, `/inventory/adjustments`, `/logistics/sos`,
  `/logistics/returns`, `/logistics/routing/jobs`, audit logs) giữ lọc client trên dữ liệu trang
  hiện tại; endpoint trả mảng trần giữ phân trang/lọc client-side như trước.
- **Leaflet local**: portal TMS dùng Leaflet 1.9.4 vendor trong
  `frontend/rust-web/crates/logistics/assets/leaflet` (Trunk copy sang `vendor/leaflet`), không
  gọi `unpkg.com`/CDN cho Leaflet; map dựng bằng `assets/leaflet/map-init.js` gọi
  `window.__smartlogiMountMap` (không `eval`/inline, hợp CSP). URL tile build-time qua
  `MAP_TILE_URL` (mặc định OSM), lỗi CSS/script hoặc tile hiển thị cảnh báo UI. CSP cho phép ảnh
  đúng nguồn tile.
- **Reset password**: `shell::ResetPassword` prefill `token`/`email` từ query string của link
  email (`/portal/reset-password?token=...&email=...`).
- **Realtime SSE**: `shared::events::subscribe` (fetch + Bearer, không đưa token vào query
  string) nhận event `notification` và nghiệp vụ `order`/`return`/`delivery`/`sos`, có reconnect
  backoff và không treo tab; badge thông báo vẫn có polling ngắn dự phòng.
- **PWA tài xế**: `driver/sw.js` cache v2 — network-first cho navigation/HTML và file không hash
  (`trunk-inline-*.js`, manifest, icon), cache-first cho asset có hash, xoá cache cũ khi activate.
- **Tách script inline / nginx**: `deploy/edge/externalize-inline-scripts.sh` idempotent, tách
  script inline thành `trunk-inline-<sha256-12>.js` (hash nội dung), dọn file cũ không còn tham
  chiếu; nginx portal/driver dùng `location ^~ /api/` và `no-cache` cho `trunk-inline-*.js`.
- **Công khai & trạng thái**: `/track`, `/track/:code` của customer dùng `PublicShell` không
  sidebar/nav nhân viên; masthead có `HealthBadge` gọi thật `GET /api/v1/health` định kỳ 30 giây
  (`Đang kiểm tra/Trực tuyến/Suy giảm/Mất kết nối`), không badge tĩnh; `Drawer`/`ConfirmDialog`
  đóng khi click backdrop, ngoài Esc và nút đóng.
- **Client API keys**: portal customer có route `/api-keys` (edge `/client/api-keys`), gate
  `clients:manage`, gọi `GET/POST/DELETE /api/v1/client/api-keys`; liệt kê, tạo mới và hiện raw
  key một lần kèm nút sao chép + cảnh báo, thu hồi có xác nhận; đủ 4 trạng thái.

---

## 5. Kiểm thử

```bash
cargo fmt   --manifest-path backend/rust-api/Cargo.toml --all -- --check
cargo clippy --manifest-path backend/rust-api/Cargo.toml --all-targets -- -D warnings
cargo test  --manifest-path backend/rust-api/Cargo.toml
```

Cộng thêm cổng tĩnh SQL ↔ migration (`smartlogi-tools sql-check` — chỉ đọc file, không cần DB) và
test RLS (`backend/rust-api/tests/tenant-isolation.sql`) trên DB đã migrate. Các test tích hợp DB
của crate `api` (rate limit, idempotency webhook, cron advisory lock/per-tenant, SSE LISTEN/NOTIFY)
đọc `TEST_DATABASE_URL` trỏ tới DB đã migrate; thiếu biến thì tự skip. CI đặt biến này sau bước
`smartlogi-api --migrate` để chạy thật. `.github/workflows/verify.yml` chạy thêm FE workspace
(fmt/clippy/test + tailwind check), build wasm 8 portal, RLS trên PostGIS, job `e2e` (docker
compose + `tests/e2e/run.sh`, Playwright Python trong Docker, nhận `E2E_BASE_URL`) và job
`coverage` (`cargo-llvm-cov` cho backend + frontend, artifact LCOV, chưa đặt ngưỡng fail).
Chạy e2e cục bộ trên stack đang chạy: `E2E_BASE_URL=http://localhost:4200 tests/e2e/run.sh`.
Các biến `E2E_TENANT_SLUG`/`E2E_TENANT_EMAIL`/`E2E_CUSTOMER_EMAIL`/`E2E_DISPATCH_EMAIL`/
`E2E_TENANT_PASSWORD` có default theo dữ liệu seed demo; `PLAYWRIGHT_IMAGE` đổi image Playwright.
Job `coverage` xuất LCOV bằng `cargo llvm-cov` cho
`backend/rust-api` và `frontend/rust-web`; chưa đặt ngưỡng fail, chỉ đính kèm artifact
`coverage-lcov` để theo dõi xu hướng.

---

## 6. Realtime + cron (thay socket.io và @nestjs/schedule)

| Trước (Nest) | Nay (Rust) |
|---|---|
| socket.io `/notifications`, room `tenant:*`/`user:*` | `GET /api/v1/events` — SSE, lọc theo tenant/user trong JWT; phát qua `pg_notify`, mỗi replica `LISTEN` (reconnect backoff, fallback poll `notifications`, dedupe theo id) |
| `@Cron(EVERY_DAY_AT_MIDNIGHT)` dọn notification > 30 ngày | `cron::cleanup_notifications`, 00:00 **giờ từng tenant** (`settings_json.timezone`), có advisory lock |
| `@Cron(EVERY_DAY_AT_6AM)` tổng hợp giao hàng hôm qua | `cron::daily_summary`, 06:00 **giờ từng tenant**, tổng hợp riêng theo `tenant_id`, có advisory lock |

- SSE chỉ đi qua middleware `authenticate` (không `tenant_scope`) để stream dài
  không giữ transaction/row lock. nginx tắt `proxy_buffering` cho đúng route này.
- Frontend: `shared::events::subscribe` đọc stream bằng `fetch` + Bearer (không
  dùng `EventSource` để tránh đưa token vào query string/log). Badge thông báo
  nằm trên nav tenant portal.
- Mỗi replica giữ một connection `LISTEN` riêng cho kênh `smartlogi_events`; mất kết nối thì
  tự reconnect có backoff và poll bảng `notifications` định kỳ để không mất thông báo đã ghi DB.
  Broadcast trong RAM chỉ là kênh phát local của từng replica. Dedupe theo id chỉ áp cho kind
  `notification`; event nghiệp vụ (`order`/`return`/`delivery`/`sos`) cùng entity id vẫn phát đủ
  qua nhiều lần đổi trạng thái.
- Outbox phát SSE nghiệp vụ sau khi `handle_event` + xếp hàng webhook thành công, dùng
  `tenant_id` của dòng outbox; payload sanitize theo allowlist định danh/trạng thái (`id`, `topic`,
  `orderId`, `deliveryId`, `sosId`, `trackingCode`, `returnCode`, `status`, `driverId`…), không
  PII/địa chỉ/SĐT/email/ghi chú/items; dòng `tenant_id=NULL` (Stripe/system) không phát SSE
  tenant. Outbox không map topic `notification` tenant-wide: `log_notification`/`notify_user`
  phát kind `notification` với `user_id` đúng người nhận; client dedupe nếu cần theo
  `(kind, id/topic)`.
- `events::publish` chặn payload `pg_notify` vượt ~8000 byte (limit an toàn 7500): local
  broadcast giữ nguyên, bản `pg_notify` rút gọn `{id, topic, truncated: true}` (cắt chuỗi UTF-8 an
  toàn), hoặc bỏ `pg_notify` nếu bản tối giản cũng không vừa.
- `poll_notifications` dùng keyset `(created_at, id)` trong cửa sổ `[since, cutoff]` tới khi hết
  dòng nên burst >200 không bị mất khi cursor nhảy tới `now`; dedupe theo id vẫn giữ.
- Worker mode: `smartlogi-api --worker` chạy outbox + cron + GPS UDP mà không bind HTTP và
  không mở SSE listener; trên tiến trình HTTP đặt `RUN_BACKGROUND_WORKERS=false` để tránh
  chạy trùng outbox/cron/GPS UDP, còn SSE listener vẫn luôn chạy trên HTTP để nhận `pg_notify`
  từ worker. Cả hai vẫn cần config/db và đóng pool sạch khi nhận SIGINT/SIGTERM.
- TLS/CSP: edge + nginx portal/driver trả security headers/CSP (wasm cần `wasm-unsafe-eval`,
  `img-src` cho phép OSM/`*.tile.openstreetmap.org`; đổi `MAP_TILE_URL` phải sửa CSP trong
  `deploy/edge/security-headers.conf`); landing + script inline được externalize bằng
  `deploy/edge/externalize-inline-scripts.sh` (tên `trunk-inline-<sha256-12>.js`, nginx
  portal/driver `no-cache` + `location ^~ /api/`). TLS bật opt-in bằng
  `docker compose -f docker-compose.yml -f docker-compose.tls.yml up -d --build` với
  `TLS_CERT_PATH`/`TLS_KEY_PATH`/`TLS_HTTPS_PORT`/`TLS_NGINX_CONF` (port khác 443 tự kèm `:port`
  khi redirect qua envsubst template + loader `nginx.tls.loader.conf`; ACME webroot
  `./deploy/tls/acme:/var/www/certbot`; `.dockerignore` loại `deploy/tls/**`), HTTP→HTTPS
  redirect, mặc định HTTP cho local; không commit cert thật (`deploy/tls/` đã `.gitignore`).
- Cron mỗi job lấy `pg_try_advisory_lock(hashtext(...))` trên connection riêng (instance khác
  đang giữ thì bỏ qua nhịp đó; lock nhả sau job hoặc khi connection đóng), thời gian tính theo
  timezone riêng từng tenant.

---

## 7. Tích hợp ngoài FE

| Chức năng | Cách gọi |
|---|---|
| API nghiệp vụ | `/api/v1/*` qua edge `:4200` hoặc rust-api `:8082`; JWT Bearer hoặc `X-API-Key` |
| API key | Tạo ở `/ops/admin/api-keys` (`POST /api/v1/api-keys`); `scopes` như `orders:read`, `orders:create`, `*` |
| Client API key | UI portal customer `/api-keys` (edge `/client/api-keys`) gọi `GET/POST/DELETE /api/v1/client/api-keys`; cần `clients:manage` |
| Tra cứu công khai | `GET /api/v1/public/track/{code}`, `GET /api/v1/public/verify/{code}` |
| Webhook khách | `/webhooks` hoặc `/client/webhooks`; nhận `X-Webhook-Signature` HMAC-SHA256, retry backoff |
| GPS | `POST /api/v1/gps/ingest` với `GPS_AUTH_TOKEN` + UDP `:8091` |
| AI | `POST /api/v1/ai/v1/*`, `/api/v1/routing/solve` với `AI_API_KEY` hoặc JWT; train baseline thống kê ở `POST /api/v1/ai/v1/train/{kind}`; VRP nhận `time_window` (`start`/`end` phút) + capacity `weight`/`volume`, `meta.time_windows`/`road_matrix`/`distance_model`/`capacity_unit` |
| SSE | `GET /api/v1/events` với Bearer JWT — nhận `notification` và nghiệp vụ `order`/`return`/`delivery`/`sos` |
| Tools security | `smartlogi-tools security`: `TENANT_SLUG`/`EMAIL`/`PASSWORD`, `TRACKING_CODE` (hoặc lấy mã thật), `OTHER_SLUG`/`OTHER_EMAIL`/`OTHER_PASSWORD`, `REQUIRE_ISOLATION=true` để bắt buộc kiểm cách ly |
| Stripe | `POST /api/v1/webhooks/stripe` (verify chữ ký `STRIPE_WEBHOOK_SECRET`; override `STRIPE_API_BASE` cho test) |
