<!--
  Copyright 2026 Lê Ngọc Tân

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

# SmartLogi

SmartLogi là nền tảng quản lý kho (WMS) và điều vận (TMS) nhiều khách thuê: mỗi doanh
nghiệp logistics có một tenant riêng, dùng chung backend nhưng dữ liệu tách theo
row-level-security. Repo gồm một backend Rust (axum) duy nhất và 8 portal Leptos (wasm, CSR)
dùng chung một edge nginx: ops (Quản trị đơn), warehouse (Kho vận hành), logistics (Điều phối),
accounting (Kế toán), pack (Trạm đóng gói), client (Cổng khách hàng), admin (Nền tảng) và
driver (ứng dụng tài xế PWA). Schema/migration và seed cũng chạy bằng chính binary
Rust — không còn Node, Prisma, ts-node hay gateway Nest trên đường chạy.

## Cấu trúc thư mục

```
frontend/rust-web                    Leptos CSR: 8 portal dưới một edge (subpath)
                                     crates/{tenant,warehouse,logistics,accounting,pack,customer,admin,driver}
backend/rust-api                     BACKEND DUY NHẤT — Rust workspace (axum):
                                     API /api/v1 + GPS ingest + webhook + AI + outbox
backend/rust-api/migrations          migration SQL (sqlx) — nguồn chuẩn schema
backend/rust-api/crates/domain       vai trò + quyền (nguồn chuẩn), trạng thái đơn
backend/rust-api/tests               test RLS đọc/ghi chéo tenant
packages/ui-tokens                   token màu/font + preset Tailwind cho rust-web
```

## Chạy bằng Docker Compose

Cần Docker + Docker Compose. Tạo `.env` từ template rồi điền tối thiểu hai biến:

```bash
cp .env.example .env
# POSTGRES_PASSWORD=...   (bắt buộc)
# JWT_SECRET=...          (bắt buộc)
docker compose up -d --build
```

Stack mặc định (các cổng chỉ bind loopback `127.0.0.1`; đổi `BIND_ADDR=0.0.0.0` khi cần mở
ra host/LAN):

| Cổng | Thành phần |
|---|---|
| 8082 (HTTP) / 8091 (UDP) | rust-api — toàn bộ `/api/v1` + GPS ingest |
| 4200 | edge nginx — trang chọn ứng dụng `/` + cửa duy nhất của 8 portal |
| 5434 | postgres (PostGIS) |
| 4566 | s3 (LocalStack) |

Các portal không còn cổng riêng (4201–4204/4100 đã bỏ); mọi cửa vào nằm dưới `http://localhost:4200`:

| App | Subpath | Đăng nhập |
|---|---|---|
| Quản trị đơn (OMS) | `/ops/` | `/ops/login` |
| Kho vận hành (WMS) | `/warehouse/` | `/warehouse/login` |
| Điều phối (TMS) | `/logistics/` | `/logistics/login` |
| Kế toán | `/accounting/` | `/accounting/login` |
| Trạm đóng gói | `/pack/` | `/pack/login` |
| Cổng khách hàng | `/client/` | `/client/login` |
| Nền tảng (Super Admin) | `/admin/` | `/admin/login` |
| Ứng dụng tài xế (PWA) | `/driver/` | `/driver/login` |

Mở `http://localhost:4200/` để thấy trang chọn 8 ứng dụng (trang tĩnh trong
`deploy/edge/landing/index.html`).

Mỗi portal là container tĩnh tự đủ: nginx phục vụ wasm và proxy `/api/` sang `rust-api:8080`,
nên API cùng origin (không CORS) và không cần gateway; edge chỉ định tuyến subpath tới từng
container và là nơi duy nhất mở cổng portal ra host.

Backend chỉ gồm một binary Rust, không dùng Redis, Kafka hay service Python trong đường chạy.
Shared state giữa các replica dùng chính PostgreSQL: rate limit (`rate_limit_buckets`) và
idempotency webhook (`webhook_idempotency`) ghi DB với thao tác nguyên tử, lỗi DB fail-closed;
cron lấy `pg_try_advisory_lock` theo job và tính theo timezone từng tenant; SSE fan-out qua
`pg_notify`/`LISTEN` kèm reconnect backoff + fallback poll `notifications` (keyset phân trang
`(created_at, id)` hết burst >200, dedupe theo id). Các bảng platform
này được `bootstrap.rs` tạo idempotent. Outbox dispatcher claim bằng `FOR UPDATE SKIP LOCKED`,
tự đưa event kẹt `PROCESSING` quá 5 phút lại `PENDING` (hoặc `FAILED` nếu đã hết lượt thử),
và phát thêm SSE nghiệp vụ đúng tenant (`order`, `return`, `delivery`, `sos`) sau khi xử lý
`EVENT` + xếp hàng webhook; payload SSE được sanitize theo allowlist định danh/trạng thái (không
PII/địa chỉ/SĐT/email/ghi chú/items), hàng `tenant_id = NULL` (Stripe/system) không phát SSE
tenant. Event vượt giới hạn `pg_notify` (~8000 byte) vẫn phát local nhưng bản `pg_notify` rút
gọn còn `{id, topic, truncated: true}` để replica HTTP khác refresh.
Mặc định một tiến trình chạy cả HTTP lẫn outbox/cron/GPS UDP; có thể tách background worker
bằng `smartlogi-api --worker` (chỉ outbox + cron + GPS UDP, không bind HTTP, không mở SSE
listener) và đặt `RUN_BACKGROUND_WORKERS=false` trên tiến trình HTTP. Tiến trình HTTP **luôn**
giữ SSE listener kể cả khi `RUN_BACKGROUND_WORKERS=false`, để client SSE nhận `pg_notify` từ
worker/outbox khác.

CSS của portal sinh bằng binary Tailwind tĩnh (`frontend/rust-web/scripts/tailwind.sh`); không
cần npm/pnpm. `styles/app.css` được commit nên image build không phải tải gì thêm.

`db-migrator` dùng chính image `rust-api` với `smartlogi-api --migrate` (và `--seed` khi
`SEED_ON_START=true`). Không còn Node/Prisma/ts-node. DB đã tạo bởi Prisma được **adopt** tự
động: version trong `_prisma_migrations` được ghi sang `_sqlx_migrations`, nên baseline không
chạy lại. Bucket S3 (`S3_BUCKET`, mặc định `smartlogi-pod`) được `rust-api` tự tạo idempotent
lúc khởi động nếu chưa có, nên upload POD chạy được ngay trên LocalStack.

Seed **không** chạy mặc định. Muốn có dữ liệu mẫu, đặt `SEED_ON_START=true` và cấp
`SEED_SUPER_ADMIN_PASSWORD`, `SEED_TENANT_PASSWORD` (production sẽ lỗi nếu thiếu). Không có
mật khẩu seed hardcode trong mã. Seed API key mẫu đọc `SEED_TENANT_API_KEY`/`SEED_CLIENT_API_KEY`
(để trống ⇒ dev tự sinh raw key và in một lần; DB chỉ lưu hash SHA-256, production bỏ qua seed
key demo).

### TLS opt-in & security headers

Mặc định stack local chạy HTTP ở edge `:4200`. Muốn bật HTTPS, tạo cert (self-signed cho dev
hoặc cert thật đặt ở `deploy/tls/` đã `.gitignore`; **không commit cert thật**) rồi chạy
override TLS:

```bash
install -d deploy/tls
openssl req -x509 -newkey rsa:2048 -nodes -days 30 \
  -subj "/CN=localhost" \
  -addext "subjectAltName=DNS:localhost,IP:127.0.0.1" \
  -keyout deploy/tls/privkey.pem -out deploy/tls/fullchain.pem
docker compose -f docker-compose.yml -f docker-compose.tls.yml up -d --build
```

- Biến TLS: `TLS_CERT_PATH` (mặc định `./deploy/tls/fullchain.pem`), `TLS_KEY_PATH` (mặc định
  `./deploy/tls/privkey.pem`), `TLS_HTTPS_PORT` (mặc định `443`; khác 443 thì redirect tự kèm
  `:port` qua envsubst template `deploy/edge/nginx.tls.conf` + loader `nginx.tls.loader.conf`),
  `TLS_NGINX_CONF` (mặc định `./deploy/edge/nginx.tls.conf` là template; loader cố định
  `deploy/edge/nginx.tls.loader.conf` mount vào conf.d).
- HTTP `:4200` chỉ còn redirect 301 sang HTTPS (trừ ACME/health); webroot ACME mount
  `./deploy/tls/acme:/var/www/certbot` (gitignore); `.dockerignore` loại `deploy/tls/**` để cert
  không vào build context; toàn bộ route nghiệp vụ ở `listen 443 ssl`.
- Edge/nginx portal/driver gửi security headers + CSP chặt (`wasm-unsafe-eval` cho wasm,
  `img-src` cho phép `tile.openstreetmap.org`/`*.tile.openstreetmap.org`). **Đổi
  `MAP_TILE_URL` sang nguồn tile khác thì phải thêm origin đó vào CSP**
  (`deploy/edge/security-headers.conf`); landing tách script/style ra asset tĩnh để không cần
  inline.

### Biến môi trường & hardening production

- `APP_BASE_URL`: gốc URL public dùng dựng link trong email reset mật khẩu, mặc định
  `http://localhost:4200`; production fail-closed bắt buộc `https://` + domain thật (không
  `localhost`/loopback). Link có dạng
  `<APP_BASE_URL>/<portal>/reset-password?token=...&email=...` (ví dụ `/ops/reset-password`,
  `/client/reset-password`, `/driver/reset-password`, `/admin/reset-password`). Email reset gửi
  thật qua `EMAIL_PROVIDER=sendgrid` + `SENDGRID_API_KEY` + `EMAIL_FROM` (thiếu cấu hình/lỗi
  provider ⇒ log cảnh báo và xoá token vừa tạo; response luôn giữ thông điệp chung chống dò tài
  khoản). `EMAIL_PROVIDER=console` chỉ ghi log ở dev, **không gửi email thật**; production từ
  chối console trừ khi `ALLOW_CONSOLE_NOTIFICATIONS=true`. DB chỉ lưu hash SHA-256 của token
  (không plaintext) và kiểm hạn/token cũ.
- Cảnh báo SOS: `SOS_HOTLINE`, fallback `DEFAULT_SOS_HOTLINE`, cuối cùng mặc định
  `support@smartlogi.vn`.
- Runtime binary (tuỳ chọn): `DB_MAX_CONNECTIONS` (mặc định `10`), `REQUEST_TIMEOUT_SECS` (`30`),
  `RUST_LOG` (`info,tower_http=debug`), `STATIC_DIR` (trống ⇒ chỉ phục vụ `/api/v1`; nginx portal
  phục vụ file tĩnh). Compose truyền sẵn `DB_MAX_CONNECTIONS`/`REQUEST_TIMEOUT_SECS`/`RUST_LOG`/
  `STATIC_DIR`/`RUN_BACKGROUND_WORKERS`; các biến vắng mặt dùng default của code.
- `APP_DB_PASSWORD`: mật khẩu riêng của role ứng dụng `smartlogi_app` (`APP_DB_USER`, mặc định
  `smartlogi_app`; dev mặc định `change_me_app` trong compose). Production fail-closed: bắt buộc
  đặt khác placeholder, tối thiểu 12 ký tự và khác `POSTGRES_PASSWORD` (kiểm ở `Config`, nên
  `db-migrator` chặn stack trước khi API nhận request). `rust-api` dùng biến này trong
  `DATABASE_URL`; `db-migrator` cũng nhận để `bootstrap::ensure_app_role` tạo/đổi role idempotent.
  `POSTGRES_PASSWORD` chỉ còn là fallback dev khi `APP_DB_PASSWORD` trống (production cũng bị
  kiểm placeholder/độ dài ≥ 12 ký tự ở `db-migrator`). Migration `20240622000000_revoke_app_create`
  thu hồi `CREATE` trên schema `public` và database của `smartlogi_app` (role app chỉ còn
  DML/sequence).
- `RUN_BACKGROUND_WORKERS`: mặc định `true`; đặt `false` trên tiến trình HTTP khi chạy worker
  riêng `smartlogi-api --worker` (worker chỉ outbox + cron + GPS UDP, không HTTP/SSE listener).
  Trên HTTP, `false` chỉ tắt outbox/cron/GPS UDP — SSE listener **luôn** chạy để nhận
  `pg_notify` từ worker.
- `BIND_ADDR`: mặc định `127.0.0.1` — Postgres `:5434`, S3 `:4566`, rust-api `:8082`/
  `:8091/udp` và edge `:4200` chỉ bind loopback; đặt `0.0.0.0` khi chủ đích mở ra host/LAN.
- `LOCALSTACK_DEBUG`: mặc định `0` (tắt `DEBUG` của LocalStack); đặt `1` khi cần log.
- `OSRM_BASE_URL` (optional): base URL OSRM (không gồm `/table/...`); có giá trị ⇒ VRP gọi
  `/table/v1/driving/...` lấy ma trận khoảng cách/thời gian, trống/lỗi ⇒ fallback haversine
  × 1.41. VRP nhận `time_window` (`start`/`end` phút tính từ depot), capacity theo
  `weight` (kg)/`volume` (m³) fallback `demand`; `meta` trả `time_windows`, `road_matrix`,
  `distance_model` (`osrm` hoặc `haversine*1.41`) và `capacity_unit` (`kg`/`m3`/`kg+m3`/
  `demand_units`).
- Provider ngoài & OAuth: `SENDGRID_API_KEY`/`EMAIL_FROM`, `TWILIO_*`, `FCM_SERVER_KEY`;
  override URL cho test/mock (để trống ⇒ endpoint production): `SENDGRID_API_URL`,
  `TWILIO_API_BASE`, `FCM_API_URL`, `GOOGLE_JWKS_URL`, `STRIPE_API_BASE`. Google ID token dùng
  `GOOGLE_CLIENT_ID`; `SUPER_ADMIN_GOOGLE_EMAILS` (danh sách email phân tách dấu phẩy được tự
  tạo super admin lần đầu) và `GOOGLE_AUTO_PROVISION=true` (tự tạo tenant user lần đầu ở portal
  tenant).
- `MAP_TILE_URL` (build arg wasm, không phải runtime): URL tile bản đồ TMS, mặc định
  `https://{s}.tile.openstreetmap.org/{z}/{x}/{y}.png`; đổi nguồn phải khớp CSP cho phép ảnh.
  `PUBLIC_URL`/`SITE_BASE` là build arg theo từng portal (`/ops/`, `/client/`…): compose truyền
  `PUBLIC_URL`, Dockerfile/build.sh suy ra `SITE_BASE` (code wasm đọc `option_env!("SITE_BASE")`).
- `TLS_CERT_PATH`/`TLS_KEY_PATH`/`TLS_HTTPS_PORT`/`TLS_NGINX_CONF`: cert/key, cổng HTTPS và
  file nginx config cho `docker-compose.tls.yml` (mặc định `deploy/tls/fullchain.pem`,
  `deploy/tls/privkey.pem`, `443`, `./deploy/edge/nginx.tls.conf`).
- `smartlogi-tools security`: `TRACKING_CODE` (hoặc lấy mã đơn thật từ API), `OTHER_SLUG`/
  `OTHER_EMAIL`/`OTHER_PASSWORD` để kiểm cách ly chéo tenant; thiếu `OTHER_*` in `SKIPPED` trừ
  khi `REQUIRE_ISOLATION=true` biến thành lỗi.
- Production (`APP_ENV=production`) fail-closed ở `Config`: `JWT_SECRET`/`JWT_REFRESH_SECRET` ≥ 32
  ký tự; `ALLOWED_ORIGINS`
  bắt buộc khác rỗng, không chứa `*` và không trỏ `localhost`/loopback; `APP_BASE_URL` bắt buộc
  `https://` + domain thật; `APP_DB_PASSWORD` ≥ 12 ký tự, không placeholder và khác
  `POSTGRES_PASSWORD` (và `POSTGRES_PASSWORD` ≥ 12 ký tự); `S3_ACCESS_KEY`/`S3_SECRET_KEY` không được
  rỗng hoặc `test`. `db-migrator` nhận cùng `JWT_SECRET`, `ALLOWED_ORIGINS`, `APP_BASE_URL` và S3
  credential như `rust-api` để bước migrate không bị chặn cấu hình.

### Checklist trước khi chạy production

1. Copy `.env.example` → `.env` và đặt tối thiểu: `APP_ENV=production`, `POSTGRES_PASSWORD` và
   `APP_DB_PASSWORD` (hai giá trị random khác nhau, ≥ 12 ký tự), `APP_DB_USER=smartlogi_app`,
   `JWT_SECRET`/`JWT_REFRESH_SECRET` (random, ≥ 32 ký tự), `APP_BASE_URL=https://<domain>`,
   `ALLOWED_ORIGINS=https://<domain>`, `GPS_AUTH_TOKEN`/`WEBHOOK_AUTH_TOKEN` (random).
2. Thay S3 LocalStack bằng kho thật (S3/MinIO): đặt `S3_ENDPOINT`/`S3_ACCESS_KEY`/`S3_SECRET_KEY`
   thật, không dùng `http://s3:4566` hay key `test`; nếu vẫn muốn demo thì tắt dịch vụ `s3` và
   trỏ endpoint ngoài.
3. Cấu hình provider thật: `EMAIL_PROVIDER=sendgrid` + `SENDGRID_API_KEY` + `EMAIL_FROM` (bắt buộc
   để reset mật khẩu gửi thật; đặt `ALLOW_CONSOLE_NOTIFICATIONS=false`); tuỳ chọn Twilio/FCM,
   Stripe, Google OAuth (`GOOGLE_CLIENT_ID`, `SUPER_ADMIN_GOOGLE_EMAILS`,
   `GOOGLE_AUTO_PROVISION=false`), `OSRM_BASE_URL`, `OPENAI_API_KEY`.
4. Bật TLS thật: đặt cert/key ngoài repo (`deploy/tls/` đã gitignore, `.dockerignore` loại khỏi
   build context) và chạy `docker compose -f docker-compose.yml -f docker-compose.tls.yml up -d --build`;
   giữ `BIND_ADDR=127.0.0.1` và đặt reverse proxy/LB TLS phía trước edge nếu cần mở internet.
5. `SEED_ON_START=false` trên production (chỉ chạy seed demo khi staging/dev). Tạo tenant thật
   bằng `smartlogi-tools seed-tenant` hoặc công cụ quản trị; đặt `SEED_SUPER_ADMIN_PASSWORD`/
   `SEED_TENANT_PASSWORD` chỉ khi chủ đích seed. Không bật `FORCE_RESEED`.
6. Sao lưu volume `pgdata` (PostgreSQL/PostGIS) và `localstack`/bucket S3; chạy
   `smartlogi-api --worker` + `RUN_BACKGROUND_WORKERS=false` trên HTTP khi cần tách tiến trình;
   giữ một replica Postgres và bật `pg_notify`/advisory lock sẵn có.
7. Kiểm sau khi lên: `curl -fsS https://<domain>/api/v1/health`, 8 portal trả 200, security
   headers/CSP/HSTS có mặt, `smartlogi-tools smoke` + `security` (đặt `OTHER_*` và
   `REQUIRE_ISOLATION=true`) đạt.

Lưu ý phạm vi: repo là stack Docker Compose một host (PostgreSQL/PostGIS + S3 + Rust API + edge
nginx + 8 portal tĩnh), không có orchestration/Kubernetes, backup tự động hay ML service ngoài;
VRP dùng heuristic + OSRM optional, AI là baseline thống kê/LLM optional, bản đồ cần mạng tới
tile server đã khai trong CSP. Các giới hạn này đã ghi ở bảng “Thật / Giới hạn”.

## Nguồn dữ liệu của portal

Portal **luôn** gọi API thật `/api/v1` qua chính origin của mình (nginx của portal proxy `/api/`
sang rust-api). Không có chế độ dữ liệu mô phỏng nhúng trong wasm; biến `NEXT_PUBLIC_DATA_SOURCE`
đã bị loại bỏ.

## Giao diện & tính năng frontend

- **Khung & vật liệu**: sidebar trái thu gọn/mở rộng + masthead sticky (dưới `768px` sidebar ẩn,
  dùng sheet trên masthead), liquid glass nhẹ trong `styles/glass.css` và icon SVG inline cho
  hành động/điều hướng thật.
- **Phân trang server-side**: `ResourcePage` đọc `meta.total/page/limit`, gửi `page`/`limit` và
  hiển thị `Trước`/`Sau` + `Trang x/y`; “Sổ tồn kho” (`/inventory`), “Phiếu điều chỉnh”
  (`/inventory/adjustments`) và “Nhật ký kho” (`/inventory/ledger`) xem được bản ghi cũ hơn trang
  đầu. Endpoint có `meta` và hỗ trợ tìm server (`q`; riêng chuyến dùng `search`): `/inventory`,
  `/client/orders`, `/logistics/trips`, `/vehicles`, `/admin/tenants`. Endpoint có `meta` nhưng
  không hỗ trợ `q` (`/inventory/ledger`, `/inventory/adjustments`, `/logistics/sos`,
  `/logistics/returns`, `/logistics/routing/jobs`, audit logs) giữ lọc client trên dữ liệu trang
  hiện tại; endpoint trả mảng trần (kho, tasks, waves, webhooks, hoá đơn/trả hàng client…) giữ
  phân trang/lọc client-side như trước.
- **Leaflet local**: portal TMS dùng Leaflet 1.9.4 vendor trong
  `frontend/rust-web/crates/logistics/assets/leaflet` (Trunk copy sang `vendor/leaflet`), không
  gọi `unpkg.com`/CDN cho Leaflet; map dựng bằng `assets/leaflet/map-init.js` gọi
  `window.__smartlogiMountMap` qua JS function (không `eval`/inline, hợp CSP). Map khoá bounds
  Việt Nam (`VN_BOUNDS` 8.35–23.45°N, 102.0–109.7°E, không kéo/zoom ra đảo xa hay nước khác;
  `minZoom` tự tính theo khung nhìn để không lộ ngoài bounds). URL tile cấu hình
  lúc build qua `MAP_TILE_URL` (mặc định OpenStreetMap), lỗi tải CSS/script hoặc tile hiển thị
  cảnh báo UI, danh sách xe vẫn hiển thị.
- **Realtime SSE**: frontend dùng `shared::events::subscribe` (fetch + Bearer, có reconnect
  backoff, không treo tab) để nhận cập nhật thông báo/đơn/trả hàng realtime từ
  `GET /api/v1/events`; badge thông báo vẫn có polling ngắn dự phòng khi stream đóng. Trang
  `ResetPassword` của mọi portal prefill sẵn `token`/`email` từ query string của link email.
- **PWA tài xế**: `driver/sw.js` cache v2 — network-first cho navigation/HTML và file không hash
  (`trunk-inline-*.js`, manifest, icon), cache-first cho asset có hash, xoá cache cũ khi activate.
- **CSP/asset tĩnh**: bản build portal tách script inline Trunk/driver bằng
  `deploy/edge/externalize-inline-scripts.sh` (idempotent, tên `trunk-inline-<sha256-12>.js`,
  dọn file cũ không còn tham chiếu); nginx portal/driver trả `no-cache` cho
  `trunk-inline-*.js` và dùng `location ^~ /api/`.
- **Công khai & trạng thái**: `/client/track` và `/client/track/:code` dùng `PublicShell` (không
  sidebar/nav nhân viên) và vẫn tra cứu/xác thực mã công khai; masthead có `HealthBadge` gọi thật
  `GET /api/v1/health` định kỳ 30 giây (`Đang kiểm tra/Trực tuyến/Suy giảm/Mất kết nối`) thay cho
  badge “Trực tuyến” tĩnh; `Drawer`/`ConfirmDialog` đóng khi click backdrop, ngoài Esc và nút
  đóng.
- **Client API keys**: portal customer (edge `/client/api-keys`) có route `/api-keys`, nav gate
  `clients:manage`, gọi `GET/POST/DELETE /api/v1/client/api-keys`: liệt kê khoá, tạo mới và hiện
  raw key một lần kèm nút sao chép + cảnh báo, thu hồi có xác nhận; đủ 4 trạng thái
  loading/rỗng/lỗi/có dữ liệu.

## Tích hợp ngoài FE

Mọi chức năng đều gọi được qua HTTP, không phụ thuộc UI:

- **API nghiệp vụ**: `/api/v1/*` qua edge `http://localhost:4200/api/v1/*` hoặc trực tiếp
  `http://localhost:8082/api/v1/*`. Phiên portal dùng `Authorization: Bearer <jwt>`.
- **API key cho hệ thống ngoài**: tạo khoá ở `/ops/admin/api-keys` (hoặc
  `POST /api/v1/api-keys`), gửi `X-API-Key: <key>` (hoặc `Authorization: Bearer <key>`).
  Quyền của khoá đúng bằng `scopes` đã chọn (ví dụ `orders:read`, `orders:create`, hoặc `*`).
  Khoá API cho khách hàng được quản lý ở portal customer `/api-keys` (edge `/client/api-keys`),
  gọi `GET/POST/DELETE /api/v1/client/api-keys` và yêu cầu quyền `clients:manage`.
- **Tra cứu công khai**: `GET /api/v1/public/track/{trackingCode}` và
  `GET /api/v1/public/verify/{trackingCode}` trả trạng thái + ETA, che tên người nhận và chỉ
  giữ đoạn cuối địa chỉ; trang khách hàng dùng ở `/client/track` (giao diện công khai
  `PublicShell`, không nav nhân viên).
- **Webhook khách hàng**: đăng ký ở `/webhooks` (tenant) hoặc `/client/webhooks`; các sự kiện
  `order.created`, `order.updated`, `order.cancelled`, `return.requested`, `return.approved`,
  `return.rejected`, `return.pickup_scheduled` được outbox fan-out, ký
  `X-Webhook-Signature` (HMAC-SHA256 bằng `secret_token`) và retry có backoff.
- **GPS**: `POST /api/v1/gps/ingest` (header `Authorization: Bearer <GPS_AUTH_TOKEN>`) và UDP
  `:8091`, nhận điểm theo `driver_id`.
- **AI**: `POST /api/v1/ai/v1/*` và `POST /api/v1/routing/solve` với `X-AI-API-Key`/Bearer
  `AI_API_KEY` hoặc JWT người dùng; `POST /api/v1/ai/v1/train/{kind}` train baseline thống kê
  cho `demand`, `delivery_time`, `churn` và lưu `ai_models`. VRP nhận `time_window`
  (`start`/`end` phút từ depot) và capacity `weight`/`volume` (fallback `demand`), dùng OSRM
  nếu đặt `OSRM_BASE_URL` (fallback haversine × 1.41); `meta` phản ánh `time_windows`,
  `road_matrix`, `distance_model`, `capacity_unit`.
- **SSE realtime**: `GET /api/v1/events` (Bearer JWT) — nhận thông báo và event nghiệp vụ
  `order`/`return`/`delivery`/`sos` được outbox phát đúng tenant/user; đa replica qua
  `pg_notify`/`LISTEN`, fallback poll `notifications`.
- **Stripe webhook**: `POST /api/v1/webhooks/stripe` (verify chữ ký `STRIPE_WEBHOOK_SECRET`).
- **Dữ liệu mẫu / công cụ vận hành**: `smartlogi-api --seed`, `smartlogi-api --worker` (chạy
  nền tách khỏi HTTP), `smartlogi-api --migrate`, `smartlogi-api --health` và binary
  `smartlogi-tools` (`smoke`, `load`, `soak`, `security`, `sweep`, `write-sweep`, `seed-tenant`,
  `sql-check`). `security` lấy tracking code thật (`TRACKING_CODE` hoặc từ API/DB), không
  hardcode, kiểm cách ly bằng `OTHER_SLUG`/`OTHER_EMAIL`/`OTHER_PASSWORD`; thiếu `OTHER_*` in
  `SKIPPED`, `REQUIRE_ISOLATION=true` biến thành lỗi.

## Thật / Giới hạn

Bảng dưới đây mô tả trạng thái mã nguồn, không phải số liệu đo.

| Hạng mục | Loại | Trạng thái |
|---|---|---|
| RLS + schema `public` theo tenant | Thật | Một schema `public`, RLS `tenant_id` + GUC `app.tenant_id`, role app `NOBYPASSRLS` |
| Outbox sự kiện | Thật | Bảng `outbox_events` + dispatcher (`EVENT` + `WEBHOOK`), retry backoff, requeue event kẹt `PROCESSING` >5 phút; mỗi `EVENT` nghiệp vụ phát SSE đúng tenant (bỏ qua `tenant_id=NULL`) với payload sanitize không PII; payload lớn rút gọn khi `pg_notify` |
| Worker mode | Thật | Mặc định all-in-one; `--worker` chạy outbox/cron/GPS UDP không HTTP, không SSE listener; `RUN_BACKGROUND_WORKERS=false` chỉ tắt outbox/cron/GPS UDP trên HTTP, SSE listener vẫn luôn chạy |
| Optimistic lock | Thật | Cột `version` khi trừ tồn kho (waves) |
| rust-api route | Đủ chức năng | `/api/v1` route nghiệp vụ + GPS ingest + webhook + AI; `pending` rỗng |
| 8 portal Leptos | Thật | wasm tĩnh, chỉ gọi API `/api/v1` cùng origin; sidebar + masthead, liquid glass nhẹ; ResourcePage/“Sổ tồn kho” phân trang server-side theo `meta`; Leaflet local; `/track` dùng `PublicShell` |
| Phân trang danh sách | Thật | Đọc `meta.total/page/limit`, gửi `page`/`limit` (và `q`/`search` khi endpoint hỗ trợ); endpoint không có `q` lọc client trên trang hiện tại |
| Bản đồ TMS | Thật | Leaflet 1.9.4 vendor tại `vendor/leaflet`, không unpkg/CDN; tile URL build-time `MAP_TILE_URL` (mặc định OSM); lỗi tile/script hiện cảnh báo UI |
| VRP | Thật (heuristic) | Nearest-neighbour + chèn theo sức chứa + 2-opt; `time_window` (`start`/`end` phút từ depot), capacity `weight` (kg)/`volume` (m³) fallback `demand`, OSRM optional qua `OSRM_BASE_URL` (`/table/v1/driving/...`) fallback haversine × 1.41; meta `time_windows`/`road_matrix`/`distance_model`/`capacity_unit` |
| Dự báo / AI | Một phần | Gọi LLM khi có `OPENAI_API_KEY`, cuối cùng là hàm tất định; có train baseline thống kê trong binary cho `demand`, `delivery_time`, `churn`, lưu `ai_models` (`is_current`/metrics/metadata). Không có service ML/Python ngoài |
| Email / SMS / push | Thật khi cấu hình | Gửi thật qua SendGrid (`EMAIL_PROVIDER=sendgrid` + `SENDGRID_API_KEY` + `EMAIL_FROM`), Twilio, FCM (override URL cho test/mock); `EMAIL_PROVIDER=console` chỉ ghi log ở dev, `APP_ENV=production` từ chối console trừ `ALLOW_CONSOLE_NOTIFICATIONS=true`. Email reset mật khẩu gửi thật qua provider Email, token lưu hash SHA-256 |
| Auth / audit | Thật | Reset mật khẩu dùng `APP_BASE_URL` + link `/portal/reset-password?token=...&email=...` + token hash; phản hồi chung chống dò tài khoản; audit phủ `tenant_units`, `tenant_notify` (webhook/notification send), AI legacy; `find_tenant` chỉ theo `slug` |
| Bảo mật biên | Thật | Security headers + CSP ở edge/portal/driver; TLS opt-in `docker-compose.tls.yml` (`TLS_CERT_PATH`/`TLS_KEY_PATH`/`TLS_HTTPS_PORT`/`TLS_NGINX_CONF`); `tools/security` lấy tracking code thật (`TRACKING_CODE`), `OTHER_*`/`REQUIRE_ISOLATION` kiểm cách ly |
| Scale ngang | Thật (dùng chung PostgreSQL) | Rate limit `rate_limit_buckets`, idempotency webhook `webhook_idempotency`, cron advisory lock, outbox `FOR UPDATE SKIP LOCKED` và SSE `LISTEN/NOTIFY` (+ fallback poll) dùng PostgreSQL; worker có thể tách tiến trình `--worker` |

## Kiểm thử

Toàn bộ kiểm thử chạy được bằng **Docker**, không cần cài Rust/Node trên host. Sau khi có `.env`:

```bash
# 1. Build + chạy stack (db-migrator chạy migration; seed khi SEED_ON_START=true)
docker compose up -d --build
docker compose ps -a

# 2. Health API + 8 portal
curl -fsS http://localhost:4200/api/v1/health
for p in ops warehouse logistics accounting pack client admin driver; do
  curl -fsS -o /dev/null "http://localhost:4200/$p/"
done

# 3. Kiểm tra dữ liệu seed (tuỳ chọn)
docker compose exec -T postgres psql -U root -d smartlogi \
  -c "SELECT status, count(*) FROM orders GROUP BY status ORDER BY status;"
```

### Các tầng kiểm thử

| Tầng | Phạm vi | Cách chạy |
|---|---|---|
| Backend unit/integration | Domain quyền, API route, seed, bootstrap, DTO, infra, tools, DB test của `api` | `cargo test --workspace` trong builder `backend/rust-api` (DB test cần `TEST_DATABASE_URL` trỏ DB đã migrate; thiếu thì tự skip) |
| Backend lint | `rustfmt` + `clippy -D warnings` toàn workspace/all-targets | CI job `rust`, hoặc container builder |
| Frontend workspace | `ui`, `shell`, 8 portal (route, nav active, forecast, iam, returns, webhooks…) | `cargo test --workspace` trong builder `frontend/rust-web` |
| Portal release | `trunk build --release` cho cả 8 portal wasm | `docker compose up -d --build` hoặc CI matrix |
| CSS | `styles/app.css` khớp `styles/tw.css` + class trong `*.rs` | `frontend/rust-web/scripts/tailwind.sh --check` |
| SQL ↔ schema | Tên bảng/cột trong câu SQL Rust khớp migration | `cargo run -p tools -- sql-check` |
| RLS | Đọc/ghi chéo tenant bị chặn trên PostgreSQL + PostGIS | CI job `rls` chạy `backend/rust-api/tests/tenant-isolation.sql` |
| Stack Docker | `db-migrator` exit 0, `rust-api` healthy, 8 portal HTML/CSS/JS/WASM HTTP 200 | lệnh ở trên |
| E2E trình duyệt | Landing, 8 portal, đăng nhập tenant admin/customer, dashboard/orders/audit/inventory pagination, `/client/api-keys`, `/client/track`, Leaflet local không gọi unpkg, health badge | `tests/e2e/portal_smoke.py` qua `tests/e2e/run.sh` (Docker Playwright Python, `PLAYWRIGHT_IMAGE`); nhận `E2E_BASE_URL` (mặc định `http://localhost:4200`) và `E2E_TENANT_*`/`E2E_CUSTOMER_EMAIL`/`E2E_DISPATCH_EMAIL` |
| Coverage CI | Backend + frontend với `cargo-llvm-cov` (chỉ báo cáo, chưa đặt ngưỡng fail) | job `coverage` trong `.github/workflows/verify.yml`, xuất artifact `coverage-lcov` |
| Công cụ vận hành | `smoke`, `load`, `soak`, `security`, `sweep`, `write-sweep`, `seed-tenant` | binary `smartlogi-tools` |

Chạy backend test/lint hoàn toàn trong Docker (không ghi artifact ra host):

```bash
docker build --target builder -t smartlogi-rust-builder backend/rust-api
docker run --rm -v "$PWD:/src:ro" -w /src/backend/rust-api \
  -e CARGO_TARGET_DIR=/tmp/target smartlogi-rust-builder \
  sh -c 'cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace'
```

Chạy frontend test/fmt trong Docker:

```bash
docker build --target builder -f frontend/rust-web/Dockerfile \
  --build-arg PORTAL=tenant -t smartlogi-web-builder .
docker run --rm -v "$PWD/frontend/rust-web:/src:ro" -w /src \
  -e CARGO_TARGET_DIR=/tmp/target smartlogi-web-builder \
  sh -c 'cargo fmt --check && cargo test --workspace'
```

Kiểm tra `app.css` khớp nguồn (binary Tailwind tĩnh tải trong container):

```bash
docker run --rm --entrypoint bash -v "$PWD:/work" -w /work smartlogi-web-builder \
  -c 'TAILWIND_BIN=/tmp/tailwindcss frontend/rust-web/scripts/tailwind.sh --check'
```

Lưu ý: mount `$PWD` (không chỉ `backend/rust-api`) khi chạy backend test vì `domain` đọc
`deploy/edge/nginx.conf` lúc biên dịch.

Chạy e2e trình duyệt trên stack đang chạy (Docker Playwright Python, không cần Node):

```bash
E2E_BASE_URL=http://localhost:4200 tests/e2e/run.sh
# Tuỳ chọn: PLAYWRIGHT_IMAGE=... E2E_TENANT_SLUG=... E2E_TENANT_EMAIL=...
# E2E_TENANT_PASSWORD=... E2E_CUSTOMER_EMAIL=... E2E_DISPATCH_EMAIL=...
```

Coverage cục bộ (CI chạy job `coverage` và upload artifact LCOV):

```bash
cargo llvm-cov --manifest-path backend/rust-api/Cargo.toml --workspace \
  --lcov --output-path coverage/backend.lcov
cargo llvm-cov --manifest-path frontend/rust-web/Cargo.toml --workspace \
  --lcov --output-path coverage/frontend.lcov
```

Script vận hành dùng chính binary Rust `smartlogi-tools` (thay `scripts/rust/*.mjs` cũ):

```bash
cargo build --manifest-path backend/rust-api/Cargo.toml -p tools
smartlogi-tools smoke      # health, 401, login, list, validation (path /api/v1/waves)
smartlogi-tools load      # DURATION=30 CONCURRENCY=8 MAX_P95_MS=2000 MAX_ERROR_RATE=0.01 EMAIL=... PASSWORD=...
smartlogi-tools soak      # HOURS=168 WINDOW=300 RPS=10 CONCURRENCY=4 MAX_P95_MS=2000 MAX_ERROR_RATE=0.01 OUT=...
smartlogi-tools security  # TENANT_SLUG/EMAIL/PASSWORD; TRACKING_CODE hoặc lấy mã thật; OTHER_SLUG/OTHER_EMAIL/OTHER_PASSWORD để kiểm cách ly; REQUIRE_ISOLATION=true bắt buộc phải có OTHER_*
smartlogi-tools sweep     # BASE=... TOKEN=... [ONLY=... CONTRACT=... EXPECT_4XX=true]
smartlogi-tools write-sweep  # TOKEN=... [DRIVER_TOKEN=... ONLY=...]
smartlogi-tools seed-tenant  # SUPER_EMAIL/SUPER_PASSWORD; TENANT_NAME/TENANT_SLUG/TENANT_ADMIN_EMAIL/TENANT_ADMIN_PASSWORD/TENANT_PLAN=OPS
```

- URL chung của `smartlogi-tools`: `BASE` (fallback `RUST_URL` rồi `ADMIN_URL`, mặc định
  `http://127.0.0.1:8082`); `smoke` nhận `SMOKE_TENANT_SLUG`/`SMOKE_EMAIL`/`SMOKE_PASSWORD` và
  dùng `GPS_AUTH_TOKEN`; `load`/`soak` nhận `TENANT_SLUG` (mặc định `demo-logistics-vn`),
  `EMAIL`, `PASSWORD`, `ONLY`, `OUT` cùng các biến tuning ở trên; `seed-tenant` nhận
  `ADMIN_URL` riêng (mặc định `http://127.0.0.1:8082`).
- Test tích hợp DB của `api` nhận `TEST_DATABASE_URL` (trống ⇒ skip); CI đặt biến này trỏ DB đã
  migrate.

`.github/workflows/verify.yml` chạy các job Rust (fmt/clippy/test), kiểm FE workspace
(fmt/clippy/test + app.css), build wasm cho 8 portal, cổng tĩnh SQL ↔ migration, test RLS
thật trên PostGIS (`backend/rust-api/tests/tenant-isolation.sql`, gồm cả đọc và ghi chéo tenant),
job e2e trình duyệt (docker compose + `tests/e2e/run.sh` trong image Playwright Python) và job
coverage (`cargo-llvm-cov` cho backend và frontend kèm artifact/summary).
Job `rust` dựng PostGIS, chạy `smartlogi-api --migrate` rồi đặt `TEST_DATABASE_URL` để các
test tích hợp DB của `api` (rate limit, idempotency webhook, cron, SSE) chạy thật thay vì skip.

### Kết quả kiểm tra gần nhất (2026-12-20)

- Backend: **357 test** workspace xanh (297 api unit + 5 type_guards + 33 domain + 11 dto + 10 infra + 1 tools),
  gồm test tích hợp DB thật cho rate limit/idempotency/cron/SSE/provider mock/VRP/audit/reset token
  với `TEST_DATABASE_URL`; `clippy --workspace --all-targets -- -D warnings` sạch; `cargo fmt --check` sạch.
- Frontend: **356 test** workspace xanh (shared 53, shell 59, tenant 66, logistics 31, ui 47,
  customer 24, warehouse 24, admin 20, accounting 19, pack 9, driver 4);
  `clippy --workspace --all-targets -- -D warnings` sạch; `cargo fmt --check` sạch.
- E2E Playwright: `tests/e2e/run.sh` **toàn bộ PASS** — landing, 8 portal, reset password prefill
  `token`/`email`, tenant login/dashboard/SSE/orders/audit/inventory pagination, customer
  login/api-keys tạo + thu hồi/track `PublicShell`, logistics map Leaflet local không gọi unpkg
  + drawer geofence đóng khi click backdrop.
- Security/CSP/TLS: edge/portal/driver có security headers + CSP; landing đã externalize script
  inline; TLS opt-in test self-signed với `TLS_HTTPS_PORT=8443`: HTTP 301 đúng
  `https://host:8443/...`, HTTPS/2 có HSTS + CSP, `/api/v1/health` trả 200; cấu hình compose
  base/TLS OK (`docker compose config`).
- Công cụ vận hành: `smartlogi-tools security` **12/12** (lấy tracking thật, masking pass,
  isolation `SKIPPED` khi thiếu `OTHER_*` và `REQUIRE_ISOLATION=true` fail đúng), `smoke`
  **15/15** (đã sửa path `/api/v1/waves`), `sql-check` **0 lỗi**.
- CSS: `styles/app.css` khớp nguồn (`tailwind.sh --check`).
- Build Docker: `docker compose up -d --build` một lệnh dựng đủ 8 portal wasm + rust-api từ nguồn;
  `db-migrator` exit 0; `rust-api` healthy; PostgreSQL + S3 healthy; tất cả portal trả 200 cho
  HTML/CSS/JS/WASM. Chạy sạch từ clone mới vẫn cần `cp .env.example .env` và điền tối thiểu
  `POSTGRES_PASSWORD`/`JWT_SECRET` (compose fail-closed nếu thiếu; đặt `SEED_ON_START=true` nếu
  muốn dữ liệu demo); `docker compose config` base/TLS và `--env-file .env.example` hợp lệ.
- Seed kiểm chứng: **864 đơn** trải 30 ngày, đủ gói dịch vụ, cấu hình tenant, feature flag,
  wave, ca làm việc, thiết bị, SOS, trả hàng, hoá đơn, audit log và các bảng nghiệp vụ khác;
  5 geofence demo là đa giác quanh Quận 1/3/10, Phú Nhuận, Quận 7 — PostGIS `ST_IsValid=true`,
  `ST_Intersects` giữa các cặp = 0 (không chồng lấn, không còn lưới chữ nhật trùng nhau).
- Production fail-closed kiểm thực tế trên binary image: `APP_ENV=production` từ chối
  `ALLOWED_ORIGINS` localhost, `APP_BASE_URL` http/localhost, `APP_DB_PASSWORD` placeholder/ngắn,
  S3 key `test`; cấu hình production hợp lệ chạy `--migrate` exit 0.
- Giấy phép: Apache 2.0 (`LICENSE`) + header đầy đủ cho mã nguồn/tài liệu (6 migration lịch sử
  giữ nguyên để không phá checksum sqlx, có ghi chú trong `migrations/README.md`); thông báo bên
  thứ ba ở `THIRD_PARTY_NOTICES.md` kèm license Leaflet BSD-2-Clause và OFL 1.1 của 2 font,
  attribution OSM có link trên bản đồ.
- Migration & bảo mật: migration `20240621000000` bật RLS cho 7 bảng tenant còn thiếu,
  `20240622000000` thu hồi `CREATE` của `smartlogi_app` (đã kiểm chứng role không tạo được
  bảng); RLS tenant-isolation test pass; role app kết nối bằng `APP_DB_PASSWORD` riêng.
- Smoke nghiệp vụ mới: audit log thật ghi thao tác SOS/client key; `GET/POST/DELETE
  /api/v1/client/api-keys` hoạt động, `X-API-Key` đúng scope/403 ngoài scope/401 sau revoke;
  `POST /ai/v1/train/demand` tạo model active và predict trả `source=model`;
  `rate_limit_buckets` + `webhook_idempotency` được tạo; Leaflet local phục vụ 200.
- Coverage: CI job `coverage` (`cargo-llvm-cov` backend/frontend, artifact LCOV) đã cấu hình
  và kiểm YAML; **chưa đo coverage cục bộ trong máy này** (CI sẽ chạy).

## Giấy phép

Dự án được phát hành theo **Apache License 2.0** — xem [`LICENSE`](LICENSE).

Bản quyền: **Copyright 2026 Lê Ngọc Tân** — ghi trong [`LICENSE`](LICENSE), [`NOTICE`](NOTICE)
và header mọi tệp mã nguồn/tài liệu. Hai migration đã áp dụng
(`20240621000000_rls_remaining_tenant_tables.sql`, `20240622000000_revoke_app_create.sql`) giữ
nguyên header cũ để không phá checksum `sqlx`; bản quyền vẫn thuộc về tác giả theo `LICENSE`/`NOTICE`.

Mọi tệp mã nguồn và tài liệu Markdown đều có header bản quyền/giấy phép Apache 2.0 ở đầu tệp.
Các migration SQL đã áp dụng trong `backend/rust-api/migrations/*.sql` được giữ nguyên nội dung
để không phá checksum của `sqlx` (xem `backend/rust-api/migrations/README.md`); migration tạo
mới phải có header Apache 2.0.

Thành phần bên thứ ba được liệt kê đầy đủ trong
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md): Leaflet 1.9.4 (BSD-2-Clause, kèm
`frontend/rust-web/crates/logistics/assets/leaflet/LICENSE`), font Cormorant Garamond và Plus
Jakarta Sans (SIL OFL 1.1, kèm file `OFL-*.txt` trong `packages/ui-tokens/fonts/`), attribution
bản đồ © OpenStreetMap contributors (ODbL) hiển thị trên bản đồ TMS.
