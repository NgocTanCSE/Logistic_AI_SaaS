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

# Rust API — backend duy nhất của SmartLogi

> Trạng thái: **production**. Backend Nest cũ đã gỡ; `rust-api` phục vụ toàn bộ
> `/api/v1/*`, GPS ingest, webhook ra ngoài, AI và outbox dispatcher trong một binary axum.

## Phạm vi

Một binary `smartlogi-api` gánh tất cả:

- `/api/v1/*` — route nghiệp vụ (IAM, WMS, orders, logistics, finance, customer, admin...).
  `routes/contract.rs` là bảng route; `routes/meta.rs` báo `implemented`/`pending`.
- `/api/v1/gps/ingest` + listener UDP `:8091` — nhận điểm GPS thiết bị.
- `/api/v1/inbound/webhooks/*` — webhook nội bộ (SSRF guard, HMAC, idempotency).
- `/api/v1/ai/v1/*` + `/api/v1/routing/solve` — VRP heuristic nhận `time_window`
  (`start`/`end` phút từ depot), capacity theo `weight` (kg)/`volume` (m³) fallback `demand`,
  ma trận OSRM optional qua `OSRM_BASE_URL` (gọi `/table/v1/driving/...`, fallback haversine
  × 1.41); `meta` trả `time_windows`, `road_matrix`, `distance_model`, `capacity_unit`. Kèm dự
  báo/churn và train baseline thống kê trong binary (`demand`, `delivery_time`, `churn`) lưu
  `ai_models`.
- Outbox dispatcher nền — phát event nghiệp vụ: gửi thông báo, fan-out webhook khách và phát
  SSE nghiệp vụ đúng tenant (`order`, `return`, `delivery`, `sos`; bỏ qua `tenant_id=NULL`)
  với payload sanitize allowlist (không PII). Event kẹt `PROCESSING` >5 phút được requeue
  `PENDING` hoặc chốt `FAILED` nếu hết lượt thử trước mỗi lượt claim.
- Cron nền — dọn thông báo 00:00 và tổng hợp giao hàng 06:00 theo timezone riêng từng
  tenant, có advisory lock chống chạy trùng giữa các replica.
- SSE `GET /api/v1/events` — phát thông báo và event nghiệp vụ qua PostgreSQL
  `pg_notify`/`LISTEN`, fallback poll bảng `notifications` (keyset `(created_at, id)` phân trang
  hết burst >200) và dedupe theo id (chỉ kind `notification`). `publish` giới hạn payload
  `pg_notify` ~8000 byte: vượt limit thì gửi event tối giản `{id, topic, truncated: true}`
  (local broadcast vẫn đủ) hoặc bỏ `pg_notify`.

Chế độ chạy: mặc định một tiến trình all-in-one (HTTP + SSE listener + outbox + cron + GPS UDP).
`smartlogi-api --worker` chạy riêng outbox + cron + GPS UDP, không bind HTTP và không mở SSE
listener. Trên tiến trình HTTP, `RUN_BACKGROUND_WORKERS=false` chỉ tắt outbox/cron/GPS UDP (SSE
listener vẫn luôn chạy để nhận `pg_notify` từ worker). `--migrate`, `--seed`, `--health` giữ
nguyên; worker vẫn cần config/database như bình thường.

Shared state giữa các replica dùng PostgreSQL: bảng platform `rate_limit_buckets`,
`webhook_idempotency`, `webhook_deliveries` được `bootstrap.rs` tạo idempotent lúc migrate/khởi
động. Rate limit dùng `RateLimiter::with_pool`, idempotency webhook là wrapper DB (`Idempotency`);
lỗi/timeout DB fail-closed và log rõ. Outbox dispatcher chạy claim bằng `FOR UPDATE SKIP LOCKED`;
SSE broadcast trong RAM chỉ là kênh phát local của từng replica, còn đồng bộ đa replica qua
`pg_notify`/`LISTEN` + fallback poll.

## Cấu trúc

```
backend/rust-api/
├── Cargo.toml                 # workspace
├── rust-toolchain.toml        # pin toolchain
├── Dockerfile                 # multi-stage, chạy cổng 8080
├── .env.example
├── migrations/                # schema chuẩn (sqlx); áp bằng `smartlogi-api --migrate`
├── tests/                     # test RLS đọc/ghi chéo tenant (SQL)
└── crates/
    ├── domain/                # kiểu thuần + Permission/Role (nguồn chuẩn quyền)
    ├── dto/                   # DTO request/response
    ├── infra/                 # pool Postgres, transaction theo tenant (RLS)
    └── api/                   # axum: config, state, auth extractor, routes
        └── src/
            ├── main.rs
            ├── app.rs         # CORS, request-id, trace, timeout, phục vụ tĩnh tuỳ chọn
            ├── bootstrap.rs   # DDL bảng platform idempotent (webhook_deliveries, rate_limit_buckets, webhook_idempotency)
            ├── config.rs
            ├── error.rs       # envelope lỗi `{ error, message, statusCode }`
            ├── auth.rs        # JWT extractor + kiểm tra quyền
            └── routes/        # mỗi nhóm route một file
```

## Hợp đồng HTTP

- Prefix: `/api/v1`.
- Danh sách: `{ "data": [...], "meta": { "total", "page", "limit" } }`.
- Một bản ghi: `{ "data": { ... } }`.
- Lỗi: `{ "error": "code", "message": "...", "statusCode": 409 }` — frontend đang đọc
  `message`, nên giữ nguyên.
- Auth: `Authorization: Bearer <jwt>` cho phiên người dùng, hoặc `X-API-Key: <key>` (cũng
  nhận raw key qua `Authorization: Bearer`) cho tích hợp ngoài; khoá tạo ở `/api-keys`, quyền
  chỉ gồm `scopes` của khoá. Claims có `sub`, `email`, `role`, `tenant_id`, `tenant_slug`,
  `permissions`, `apps`, `exp`.
- Tenant cách ly bằng RLS trên một schema `public` + GUC `app.tenant_id` (tên schema nếu còn
  dùng phải qua `infra::safe_schema_name`).
- Tra cứu công khai: `GET /api/v1/public/track/{code}`, `GET /api/v1/public/verify/{code}`
  (che tên/địa chỉ); webhook đăng ký ở `/webhooks` được outbox fan-out và ký HMAC-SHA256.

## Trạng thái route

`routes/meta.rs` liệt kê mọi route của `/api/v1`: toàn bộ 287 route hợp đồng đã có
handler thật (`pending` rỗng trong `GET /api/v1/meta/routes`); các route phụ trợ khác nằm
trong danh sách `extensions`. `POST /api/v1/ai/v1/train/{kind}` đã train baseline thống kê
cho `demand`, `delivery_time`, `churn` từ dữ liệu tenant (đơn hàng/order items, thời gian
giao, khách hàng), lưu model kèm metrics/version vào `ai_models` của tenant và trả kết quả;
không còn trả `501`. Đây là baseline thống kê trong binary, không phải service ML/Python
ngoài; kind lạ hoặc tenant chưa đủ dữ liệu trả `400`.

- `GET /api/v1/health`, `GET /api/v1/health/ready`, `GET /api/v1/meta/routes`
- AI (`ai.rs`): `POST /api/v1/logistics/trips/optimize`,
  `POST /api/v1/logistics/trips/:id/optimize`, `GET /api/v1/logistics/drivers/ranking`,
  `GET /api/v1/logistics/vehicles/fuel/predict`, `POST /api/v1/forecast`,
  `GET /api/v1/customers/scoring`, `GET /api/v1/anomalies`,
  `POST /api/v1/ai-insights/decide`, `POST /api/v1/admin/ai-insights/:id/decision`.

## Chạy trên host

Backend và portal chạy bằng Docker Compose trên
host triển khai.

```bash
docker compose up -d --build rust-api
```

Chạy worker nền tách riêng (không bind HTTP):

```bash
docker compose run --rm --entrypoint smartlogi-api rust-api --worker
```

Kiểm tra:

```bash
curl -s localhost:8082/api/v1/health
curl -s localhost:8082/api/v1/meta/routes
```

## Kiểm thử

`domain`, `dto`, `infra` và `api` đều có unit test cho:

- tên schema tenant: `safe_schema_name` (XSS/vấn đề tên table);
- map trạng thái đơn: `OrderStatus::can_move_to` + `STATUS_ORDER` tiến mỗi lần
  một trạng thái, không cho lùi;
- phân quyền theo vai trò: `Claims::allows`, quyền ngắn nhất và wildcard scope;
- quyền của mỗi vai trò đều thuộc `Permission::ALL` và mỗi quyền tenant được cấp
  cho ít nhất một vai trò;
- đối soát COD đúng/lệch;
- cách ly tenant: token tenant A không đọc được dữ liệu tenant B.

Khi thêm module, thêm test cho mỗi điều kiện trên. Unit test chạy bằng
`cargo test --workspace`; cổng tĩnh SQL ↔ schema nằm trong `crates/tools` (`smartlogi-tools sql-check`).

Các test tích hợp DB thật của crate `api` (rate limit fixed-window, idempotency webhook, cron
advisory lock + per-tenant timezone, SSE `pg_notify`/poll fallback) đọc `TEST_DATABASE_URL` trỏ
tới DB đã chạy `smartlogi-api --migrate`; nếu thiếu biến này chúng tự skip. Ví dụ chạy đầy đủ:

```bash
TEST_DATABASE_URL=postgresql://root:postgres@localhost:5432/smartlogi \
  cargo test --workspace
```

CI job `rust` dựng PostGIS, chạy `--migrate` rồi đặt `TEST_DATABASE_URL` trước bước test để các
test DB này luôn chạy thật. CI còn có job `e2e` (docker compose + `tests/e2e/run.sh` với
`tests/e2e/portal_smoke.py`, Playwright Python trong Docker, không cần Node) và job `coverage`
(`cargo-llvm-cov` cho backend/frontend, upload artifact LCOV, chưa đặt ngưỡng fail).
Chạy e2e cục bộ trên stack đang chạy: `E2E_BASE_URL=http://localhost:4200 tests/e2e/run.sh`
(các biến `E2E_TENANT_SLUG`/`E2E_TENANT_EMAIL`/`E2E_CUSTOMER_EMAIL`/`E2E_TENANT_PASSWORD` có
default theo seed demo).

Các hành vi vòng 2 có test riêng: map topic outbox → SSE kind/payload đã sanitize (không PII)
và bỏ qua tenant NULL, dedupe SSE chỉ áp cho kind `notification`, requeue/fail event kẹt
`PROCESSING`, rút gọn payload `pg_notify` vượt limit (UTF-8 an toàn), poll burst >200, parse cờ
`--worker` và `RUN_BACKGROUND_WORKERS`,
reset mật khẩu (token hash + link `APP_BASE_URL`), audit `tenant_units`/`tenant_notify`/AI,
`find_tenant` theo slug, VRP time window/capacity/OSRM, override URL provider, và
`tools/security` không hardcode tracking code.

## Biến môi trường

Xem `.env.example` ở gốc repo. Bắt buộc: `DATABASE_URL`, `JWT_SECRET` (≥ 32 ký tự ở production).
`APP_DB_PASSWORD` là mật khẩu riêng của role ứng dụng `smartlogi_app` (dev mặc định
`change_me_app` trong compose; production phải đổi khác `POSTGRES_PASSWORD`), dùng cho
`DATABASE_URL` của `rust-api` và bước `--migrate`/`--seed` của `db-migrator`.

Biến vòng 2:

- `APP_BASE_URL`: gốc URL public cho link email reset mật khẩu (mặc định
  `http://localhost:4200`; production fail-closed bắt buộc `https://` + domain thật, không
  `localhost`); link dạng
  `<APP_BASE_URL>/<portal>/reset-password?token=...&email=...`. Gửi email thật cần
  `EMAIL_PROVIDER=sendgrid` + `SENDGRID_API_KEY` + `EMAIL_FROM`; `EMAIL_PROVIDER=console` chỉ
  ghi log ở dev (không gửi thật), production từ chối console trừ
  `ALLOW_CONSOLE_NOTIFICATIONS=true`. Token reset chỉ lưu hash SHA-256 (không plaintext), kiểm
  hạn/token cũ; phản hồi luôn chung chung chống dò tài khoản, lỗi provider xoá token vừa tạo.
- `RUN_BACKGROUND_WORKERS`: mặc định `true`; đặt `false` trên container HTTP khi chạy riêng
  `smartlogi-api --worker` (chỉ tắt outbox/cron/GPS UDP; SSE listener trên HTTP luôn chạy).
- `OSRM_BASE_URL`: optional, base URL OSRM (không gồm `/table/...`); có ⇒ gọi
  `/table/v1/driving/...`, trống/lỗi ⇒ haversine × 1.41. VRP nhận `time_window`
  (`start`/`end` phút từ depot), capacity `weight`/`volume` fallback `demand`; meta trả
  `time_windows`, `road_matrix`, `distance_model`, `capacity_unit`.
- Override URL provider (test/mock; trống ⇒ production): `SENDGRID_API_URL`,
  `TWILIO_API_BASE`, `FCM_API_URL`, `GOOGLE_JWKS_URL`, `STRIPE_API_BASE`.
- Google: `GOOGLE_CLIENT_ID` (bật đăng nhập Google ID token), `SUPER_ADMIN_GOOGLE_EMAILS`
  (danh sách email phân tách dấu phẩy được tự tạo super admin lần đầu) và
  `GOOGLE_AUTO_PROVISION=true` (tự tạo tenant user lần đầu ở portal tenant).
- `SEED_TENANT_API_KEY`, `SEED_CLIENT_API_KEY`: API key seed dev (production bỏ qua; raw chỉ
  hiện một lần, DB lưu hash SHA-256).
- `TRACKING_CODE`, `OTHER_SLUG`/`OTHER_EMAIL`/`OTHER_PASSWORD`, `REQUIRE_ISOLATION`: cho
  `smartlogi-tools security`; không còn hardcode `SLG-...`, thiếu `OTHER_*` in `SKIPPED` (trừ khi
  `REQUIRE_ISOLATION=true` biến thành lỗi).
- `MAP_TILE_URL` là build arg phía frontend (`frontend/rust-web/Dockerfile`/compose), không
  phải biến runtime của backend; mặc định OpenStreetMap. `PUBLIC_URL`/`SITE_BASE` là build arg
  theo portal: compose truyền `PUBLIC_URL`, Dockerfile/build.sh suy ra `SITE_BASE` mà wasm đọc
  qua `option_env!("SITE_BASE")`. Đổi nền tile phải cập nhật CSP trong
  `deploy/edge/security-headers.conf`.
- `TLS_CERT_PATH`/`TLS_KEY_PATH`/`TLS_HTTPS_PORT`/`TLS_NGINX_CONF`: cert/key, cổng HTTPS và
  nginx config cho `docker-compose.tls.yml` ở edge (mặc định `./deploy/tls/fullchain.pem`,
  `./deploy/tls/privkey.pem`, `443`, `./deploy/edge/nginx.tls.conf` là template envsubst; loader
  cố định `nginx.tls.loader.conf`; port khác 443 tự kèm `:port` khi redirect; ACME webroot
  `./deploy/tls/acme:/var/www/certbot`; `.dockerignore` loại `deploy/tls/**`; không commit cert
  thật).
- `E2E_BASE_URL` (và `PLAYWRIGHT_IMAGE`, `E2E_TENANT_SLUG`/`E2E_TENANT_EMAIL`/
  `E2E_CUSTOMER_EMAIL`/`E2E_DISPATCH_EMAIL`/`E2E_TENANT_PASSWORD`): cấu hình
  `tests/e2e/run.sh`, không phải runtime của API.
- `TEST_DATABASE_URL`: chỉ dùng cho integration test DB của crate `api` (trống ⇒ skip).
- Runtime tuỳ chọn khác: `DB_MAX_CONNECTIONS` (10), `REQUEST_TIMEOUT_SECS` (30), `RUST_LOG`
  (`info,tower_http=debug`), `STATIC_DIR` (trống ⇒ chỉ phục vụ `/api/v1`), `APP_DB_USER`
  (mặc định `smartlogi_app`), `POSTGRES_PASSWORD` (chỉ fallback dev khi `APP_DB_PASSWORD` trống).
- Cảnh báo SOS: `SOS_HOTLINE`, fallback `DEFAULT_SOS_HOTLINE`, cuối cùng mặc định
  `support@smartlogi.vn`.

Production (`APP_ENV=production`) fail-closed khi khởi động: `JWT_SECRET` và
`JWT_REFRESH_SECRET` (nếu đặt) ≥ 32 ký tự;
`ALLOWED_ORIGINS` bắt buộc khác rỗng, không chứa `*` và không trỏ `localhost`/loopback;
`APP_BASE_URL` bắt buộc `https://` + domain thật; `APP_DB_PASSWORD` ≥ 12 ký tự, không placeholder
và khác `POSTGRES_PASSWORD` (và `POSTGRES_PASSWORD` ≥ 12 ký tự); `S3_ACCESS_KEY`/`S3_SECRET_KEY`
không được rỗng hoặc `test`.
Development giữ mặc định LocalStack (`test`) và CORS mở khi `ALLOWED_ORIGINS` trống.
`db-migrator` cũng nhận `JWT_SECRET`, `ALLOWED_ORIGINS`, `APP_BASE_URL` và S3 credential như
`rust-api` để `--migrate` không bị chặn bởi kiểm tra cấu hình production.

Migration `20240622000000_revoke_app_create` thu hồi `CREATE` trên schema `public` và database
của `smartlogi_app` (role app chỉ còn DML/sequence, không tự tạo object DDL). `BIND_ADDR`
(mặc định `127.0.0.1`) và `LOCALSTACK_DEBUG` (mặc định `0`) được điều khiển ở
`docker-compose.yml`.

## Script vận hành

Crate `crates/tools` sinh binary `smartlogi-tools` (thay `scripts/rust/*.mjs`). Cùng tham số
qua biến môi trường và cùng mã thoát (0 đạt, 1 lỗi, 2 thiếu cấu hình).

```bash
cargo build -p tools
smartlogi-tools sql-check     # tĩnh: cột/INSERT/RETURNING ↔ migrations (không cần DB)
smartlogi-tools smoke         # health, 401, login, list, validation (/api/v1/waves)
smartlogi-tools load          # DURATION=30 CONCURRENCY=8 MAX_P95_MS=2000 MAX_ERROR_RATE=0.01 EMAIL PASSWORD [ONLY OUT TENANT_SLUG]
smartlogi-tools soak          # HOURS=168 WINDOW=300 RPS=10 CONCURRENCY=4 MAX_P95_MS=2000 MAX_ERROR_RATE=0.01 [OUT TENANT_SLUG EMAIL PASSWORD]
smartlogi-tools security      # 401/403/429 + cách ly tenant (TRACKING_CODE, OTHER_SLUG/EMAIL/PASSWORD, REQUIRE_ISOLATION)
smartlogi-tools sweep         # BASE TOKEN [ONLY CONTRACT EXPECT_4XX]
smartlogi-tools write-sweep   # TOKEN [DRIVER_TOKEN ONLY] — quét thao tác ghi
smartlogi-tools seed-tenant   # ADMIN_URL SUPER_EMAIL/SUPER_PASSWORD; TENANT_NAME/SLUG/ADMIN_EMAIL/ADMIN_PASSWORD/PLAN
```

Biến môi trường của `smartlogi-tools`:
- URL chung: `BASE` (fallback `RUST_URL` rồi `ADMIN_URL`, mặc định `http://127.0.0.1:8082`);
  riêng `seed-tenant` dùng `ADMIN_URL` (cùng default).
- `smoke`: `SMOKE_TENANT_SLUG`, `SMOKE_EMAIL`, `SMOKE_PASSWORD`, `GPS_AUTH_TOKEN`.
- `load`/`soak`: `TENANT_SLUG` (mặc định `demo-logistics-vn`), `EMAIL`, `PASSWORD`, `ONLY`, `OUT`;
  `load` thêm `DURATION` (30), `CONCURRENCY` (8), `MAX_P95_MS` (2000), `MAX_ERROR_RATE` (0.01);
  `soak` thêm `HOURS` (168), `WINDOW` (300), `RPS` (10), `CONCURRENCY` (4), `MAX_P95_MS` (2000),
  `MAX_ERROR_RATE` (0.01).
- `security`: `TENANT_SLUG`, `EMAIL`, `PASSWORD`, `OTHER_SLUG`, `OTHER_EMAIL`, `OTHER_PASSWORD`,
  `REQUIRE_ISOLATION`, `TRACKING_CODE`.
- `sweep`: `TOKEN`, `ONLY`, `CONTRACT`, `EXPECT_4XX`; `write-sweep`: `TOKEN`, `DRIVER_TOKEN`, `ONLY`.
- `seed-tenant`: `ADMIN_URL`, `SUPER_EMAIL`, `SUPER_PASSWORD`, `TENANT_NAME`, `TENANT_SLUG`,
  `TENANT_ADMIN_EMAIL`, `TENANT_ADMIN_PASSWORD`, `TENANT_PLAN` (mặc định `OPS`).
