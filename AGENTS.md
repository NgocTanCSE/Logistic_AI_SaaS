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

# AGENTS.md — SmartLogi SaaS

Tài liệu ràng buộc cho mọi agent làm việc trong repo này. Đọc hết trước khi sửa code.

## 1. Môi trường làm việc

- **Local chỉ để viết code.** Không chạy `npm`, `pnpm`, `npx`, `docker`, `docker compose`
  trên máy local (repo không còn `package.json`/lockfile Node).
- **Ngoại lệ cho Rust**: `cargo`, `cargo fmt`, `cargo clippy`, `cargo test`, `cargo check`,
  `trunk build` được phép chạy — chỉ trong `backend/rust-api/**` và `frontend/rust-web/**`.
  Rust là ngôn ngữ biên dịch; phải `cargo check`/`clippy`/`test` xanh trước khi báo xong.
- Ứng dụng chạy bằng Docker Compose trên host; portal là wasm tĩnh do nginx phục vụ, không
  cần Node/Next ở đường chạy. Không giả định có cron/worker nền ngoài tiến trình `rust-api`
  (mặc định all-in-one; có thể tách `smartlogi-api --worker` và đặt
  `RUN_BACKGROUND_WORKERS=false` trên tiến trình HTTP).
- Script vận hành và kiểm tra tĩnh nằm trong crate `backend/rust-api/crates/tools` (binary
  `smartlogi-tools`: smoke/load/soak/security/sweep/write-sweep/seed-tenant/sql-check). Chỉ đọc
  file `.rs`/`.sql` và gọi API; không chạy formatter/linter Node vì repo không còn toolchain đó.
- E2E trình duyệt nằm ở `tests/e2e/` (`portal_smoke.py` + `run.sh`, Playwright Python chạy trong
  Docker, nhận `E2E_BASE_URL`, không thêm Node/package.json); CI có job `e2e` (compose + script)
  và job `coverage` (`cargo-llvm-cov` backend/frontend, chỉ báo cáo, artifact LCOV).
- Không commit `.env`, token, khoá Google, chuỗi kết nối thật.
- Không xoá file của người khác khi chưa đọc. Không `git checkout`/`reset`/`clean` để dọn
  working tree.

## 2. Kiến trúc hiện tại

```
frontend/rust-web                       Leptos CSR: 8 portal web + app tài xế (PWA)
                                        crates/{tenant,warehouse,logistics,accounting,pack,customer,admin,driver}
backend/rust-api                        BACKEND DUY NHẤT — Rust workspace (axum):
                                        API /api/v1 + GPS ingest + webhook + AI + outbox
backend/rust-api/migrations             migration SQL (sqlx) — nguồn chuẩn schema
backend/rust-api/crates/domain           vai trò + quyền (nguồn chuẩn), trạng thái đơn
backend/rust-api/crates/tools            binary `smartlogi-tools`: smoke/load/soak/security/sweep/sql-check
backend/rust-api/tests                   test RLS đọc/ghi chéo tenant (SQL)
packages/ui-tokens                      token màu/font + preset Tailwind cho rust-web
```

- Backend production là **`backend/rust-api`** (một workspace, nhiều crate), phục vụ trực
  tiếp `/api/v1/*`. Không có gateway Node, không có backend Nest, không tạo lại
  `services/*`/`apps/*`.
- 8 portal trong `frontend/rust-web` là container tĩnh tự đủ: nginx phục vụ wasm + proxy
  `/api/` sang `rust-api:8080`, nên API cùng origin, không CORS. Edge nginx (`:4200`) là cửa
  duy nhất ra host, định tuyến 8 subpath (`/ops/`, `/warehouse/`, `/logistics/`,
  `/accounting/`, `/pack/`, `/client/`, `/admin/`, `/driver/`).
- Edge + nginx portal/driver gửi security headers và CSP (có `wasm-unsafe-eval` cho wasm; ảnh
  tile cho phép đúng nguồn OSM hoặc `MAP_TILE_URL` cấu hình lúc build — đổi tile phải sửa CSP
  trong `deploy/edge/security-headers.conf`). Script inline của landing/portal/driver được tách
  idempotent bằng `deploy/edge/externalize-inline-scripts.sh` thành
  `trunk-inline-<sha256-12>.js` (dọn file cũ không còn tham chiếu); nginx portal/driver dùng
  `location ^~ /api/` và `no-cache` cho `trunk-inline-*.js`. TLS là opt-in qua
  `docker compose -f docker-compose.yml -f docker-compose.tls.yml up -d --build` (mount
  `TLS_CERT_PATH`/`TLS_KEY_PATH`, tuỳ chọn `TLS_HTTPS_PORT`, `TLS_NGINX_CONF`; port khác 443 tự
  kèm `:port` khi redirect qua envsubst template `nginx.tls.conf` + loader `nginx.tls.loader.conf`;
  ACME webroot `./deploy/tls/acme:/var/www/certbot`; không commit cert thật, `.dockerignore` loại
  `deploy/tls/**`; mặc định HTTP cho local, HTTP :4200 redirect 301 sang HTTPS).
- Schema DB do `backend/rust-api/migrations` quản lý (sqlx): một schema `public` +
  row-level-security theo `tenant_id`. `db-migrator` chạy chính binary Rust
  (`--migrate`, thêm `--seed` khi `SEED_ON_START=true`). Không có Node/Prisma. Role ứng dụng
  `smartlogi_app` dùng mật khẩu riêng `APP_DB_PASSWORD` (dev fallback `POSTGRES_PASSWORD`
  khi trống) và bị thu hồi `CREATE` trên schema `public`/database bởi migration
  `20240622000000_revoke_app_create` (chỉ còn DML/sequence).
- Hợp đồng API chuẩn là `/api/v1/*`, do **rust-api** phục vụ trực tiếp trên cổng 8082 ra host
  (8080 trong network) và qua nginx của từng portal. Response envelope giữ nguyên
  (`{ data, meta }` cho danh sách; `{ data }` cho một bản ghi; `{ error, message, statusCode }`
  cho lỗi). Mọi thay đổi backend không được buộc sửa UI.

## 3. Frontend Rust (Leptos CSR)

- Nguồn dữ liệu của portal: chỉ gọi API `/api/v1` qua chính origin (nginx của portal proxy
  `/api/` sang rust-api). Không có chế độ mock/dữ liệu mô phỏng; biến `NEXT_PUBLIC_DATA_SOURCE`
  đã bị loại bỏ.
- CSS sinh bằng binary Tailwind tĩnh (`frontend/rust-web/scripts/tailwind.sh`), không dùng
  npm/pnpm. `styles/app.css` được commit; `--check` báo lệch khi thêm class mà quên sinh lại.
- Dùng primitive trong `frontend/rust-web/crates/ui` (port từ thiết kế editorial cũ):
  header trang, metric band, section, nhãn trạng thái, bảng, form, modal, toast, empty note.
  Không tự vẽ lại component đã có trong `crates/ui`.
- Không thêm dependency JS/TS mới. Không import chéo portal; dùng `crates/shared`,
  `crates/shell`, `crates/ui`.
- **Khung portal hiện tại**: sidebar trái thu gọn/mở rộng (`w-16`/`w-56`; mục active nền ink,
  chữ surface; mục con active nền `surface-alt`) + masthead sticky phía trên; dưới `768px`
  sidebar ẩn và dùng sheet trên masthead. Trang công khai `/track`, `/track/:code` của customer
  dùng `shell::PublicShell` (không sidebar/nav/menu nhân viên).
- **Vật liệu & icon**: liquid glass nhẹ đã triển khai trong `styles/glass.css` cho bề mặt, panel,
  input và control (blur + viền sáng mềm, có fallback nền đặc); icon SVG inline `ui::Icon` chỉ
  dùng cho hành động/điều hướng thật, không icon trang trí.
- **ResourcePage phân trang server-side**: đọc `meta.total/page/limit` từ envelope `{data, meta}`,
  gửi `page`/`limit` (và `q`/`search`/`status` khi endpoint hỗ trợ), hiển thị `Trước`/`Sau` +
  `Trang x/y`; endpoint trả mảng trần giữ fetch gốc + phân trang client-side. “Sổ tồn kho”
  `/inventory`, “Phiếu điều chỉnh” `/inventory/adjustments` và “Nhật ký kho” `/inventory/ledger`
  dùng server pagination; endpoint không hỗ trợ `q` giữ lọc client trên trang hiện tại.
- **Bản đồ TMS**: Leaflet 1.9.4 vendor trong `crates/logistics/assets/leaflet` (Trunk copy sang
  `vendor/leaflet`), không gọi CDN/unpkg; map dựng bằng `assets/leaflet/map-init.js` gọi
  `window.__smartlogiMountMap` (không `eval`/inline, hợp CSP); lỗi CSS/script/tile báo UI. URL
  tile lấy từ build arg `MAP_TILE_URL` (mặc định OpenStreetMap); đổi nguồn tile phải khớp CSP
  cho phép ảnh nguồn đó. Link nội bộ wasm dùng `option_env!("SITE_BASE")`, được
  Dockerfile/build.sh suy ra từ build arg `PUBLIC_URL` theo từng portal (compose tự truyền).
- **PWA tài xế**: `driver/sw.js` cache v2 — network-first cho navigation/HTML và file không hash
  (`trunk-inline-*.js`, manifest, icon), cache-first cho asset có hash, xoá cache cũ khi activate.
- **Reset password**: `shell::ResetPassword` prefill `token`/`email` từ query string của link
  email.
- **Realtime SSE**: frontend dùng `shared::events::subscribe` (fetch + Bearer, không đưa token
  vào query string) cho cập nhật realtime, có reconnect backoff và không treo tab; badge thông
  báo vẫn có polling ngắn dự phòng khi stream đóng.
- **Customer `/api-keys`**: quản lý client API key (`GET/POST/DELETE /api/v1/client/api-keys`),
  gate quyền `clients:manage` (cả route lẫn nav), đủ 4 trạng thái, raw key chỉ hiện một lần kèm
  nút sao chép và cảnh báo; route có trong `route_table`/nav của customer.
- **Masthead & dialog**: `HealthBadge` gọi thật `GET /api/v1/health` định kỳ 30 giây (không
  badge “Trực tuyến” tĩnh); `ui::Drawer` và `ui::ConfirmDialog` đóng khi click backdrop (ngoài
  Esc và nút đóng).

### 3.1 Mỗi app sở hữu một nhóm chức năng

Nguồn chuẩn: `backend/rust-api/crates/domain/src/app.rs` (`AppDef`, `APPS`, `Resource`).

- 8 app: `oms` (`/ops/`) · `wms` (`/warehouse/`) · `pack` (`/pack/`) · `tms` (`/logistics/`)
  · `fin` (`/accounting/`) · `customer` (`/client/`) · `platform` (`/admin/`) · `driver`
  (`/driver/`). Test đối chiếu `base` với `deploy/edge/nginx.conf`.
- Mỗi `Resource` có **đúng một** app sở hữu (`owns`). App khác chỉ đọc qua API và deep-link
  sang app chủ; không dựng màn hình thứ hai cho cùng một việc.
- Portal ngoài phạm vi dùng `shell::HandoffCard` (`app` + `inner` + lý do), không dùng
  `GenericPage` để giả lập màn hình của app khác.
- Dashboard mỗi app chỉ nói số liệu app đó. Không bê số SOS/tồn kho/COD của app khác vào
  dashboard OMS: người dùng thấy "con số của mình" rồi bấm sang sẽ gặp trang handoff.
- Token đăng nhập mang `apps[]` (`id`, `label`, `path`). Đích chuyển sau đăng nhập lấy từ
  `landing` (app đầu tiên theo registry); tài khoản nhiều vai trò đổi app bằng switcher trên
  masthead, không đăng nhập lại.
- Đăng nhập một cửa (`/ops/login`) nhận mọi vai trò nhân viên tenant. Quyền vào app kiểm
  bằng `apps[]` / `AuthUser::require_app`, không chặn ở bước xác thực.
- Nav mỗi app không chứa mục của app khác; `shell::nav::item_required` chỉ khai quyền cho
  đường dẫn còn thuộc app đó.

## 4. Hợp đồng dữ liệu

- Tiền tệ: `number` VND, hiển thị `1.234.567 ₫`; ngày lưu ISO 8601, hiển thị
  `dd/MM/yyyy HH:mm`; số liệu dùng `tabular-nums`.
- Mã nghiệp vụ theo mẫu đang dùng: `SLG-YYYYMMDD-XXXXXX` (đơn), `TRP-xxxx` (chuyến),
  `WAV-xxxx` (wave), `RET-xxxx` (trả hàng), `COD-xxxx` (quyết toán), `SOS-xxxx`.
- Trạng thái đơn: `NEW | UNASSIGNED | PENDING_PICKUP | PICKING | PACKED | IN_TRANSIT |
  OUT_FOR_DELIVERY | DELIVERED | FAILED | RETURN_REQUESTED | RETURNED | CANCELLED`.
- Trạng thái chuyến: `PLANNED | DISPATCHED | IN_PROGRESS | COMPLETED | CANCELLED`.
- Mọi danh sách trả về mảng đã sắp xếp mới nhất trước; lọc/phân trang xử lý ở tầng handler.

## 5. Ngôn ngữ thị giác (bắt buộc)

Nguồn chuẩn: `tasks/design-language.md` (màu lấy mẫu pixel từ ảnh tham chiếu). Token thật
nằm ở `packages/ui-tokens/tailwind-preset.cjs` (port sang `frontend/rust-web/crates/ui`).

- Tỉ lệ **60/30/10**: paper `#f6f9f6` (60%, nền + panel) · ink `#0c0f0e` (30%, chữ + CTA +
  dấu nhấn) · teal `#3f6f63` (10%, chỉ link/focus/một điểm dữ liệu). Hairline `#dfe3df`.
  Teal không làm nền khối lớn; mỗi màn hình chỉ một điểm teal.
- **Ba chế độ, chọn trước khi vẽ**: ĐỌC (bảng/list/split/board/biểu đồ) · LÀM (hành động trên
  dòng/drawer/form/stepper) · THỂ HIỆN (statement/băng cảnh báo/timeline). Cây quyết định và
  giới hạn "1 vùng chính + 2 phụ, 1 số lớn, 1 khối ink" ở `tasks/design-language.md` §2.
- **Khung portal**: sidebar trái thu gọn/mở rộng (`w-16`/`w-56`) + masthead sticky phía trên
  (`h-16`). Mục active trong sidebar = nền ink, chữ surface; mục con active nền `surface-alt`.
  Dưới `768px` sidebar ẩn, dùng sheet trên masthead. Trang công khai `/track` dùng
  `PublicShell` không sidebar.
- **Chất liệu & icon**: liquid glass nhẹ trong `styles/glass.css` cho bề mặt/control (blur + viền
  sáng mềm, fallback nền đặc khi trình duyệt không hỗ trợ); icon SVG inline (`ui::Icon`) chỉ cho
  hành động/điều hướng thật. Bảng dữ liệu vẫn giữ hairline và độ đọc cao.
- Số liệu: 1 số lớn 32px/trang, còn lại 13–15px `tabular-nums`; **không** đặt dải KPI trên
  trang danh sách.
- Hình khối: panel radius **12px** + `shadow-panel`, thẻ KPI **14px** + `shadow-panel`,
  input/nút 4px, chip 3px (lớp liquid glass trong `styles/glass.css` bo mềm panel/control theo
  chất liệu kính). Không gradient màu/trang trí (liquid glass chỉ dùng sheen kính rất nhẹ),
  không parallax, không scroll-reveal, không icon trang trí, không emoji, không card lồng card.
- Trạng thái = chấm + nhãn chữ, hoặc chip nền tint nhạt radius 3px.
- `Cormorant Garamond` chỉ cho wordmark và **một câu statement mỗi site**; tiêu đề trang dùng
  `Plus Jakarta Sans` 20px semibold; body `Plus Jakarta Sans`.
- Bảng mật độ cao: header dính 10px uppercase tracking, dòng 12px, cao 40px, hairline, không
  zebra; `<640px` chuyển thành dòng xếp, không cuộn ngang.
- Copy UI tiếng Việt, không viết hoa toàn bộ câu, không dùng từ marketing.

## 6. Phân vùng sở hữu (tránh xung đột khi chạy song song)

| Làn | Vai | Được sửa | Không được sửa |
|---|---|---|---|
| A6 | Rust backend | `backend/rust-api/**` | `frontend/rust-web/**` (trừ khi kiêm port UI) |
| A7 | Rust web | `frontend/rust-web/**` | `backend/rust-api/**` |
| A0 | Nền tảng (schema + token) | `backend/rust-api/migrations/**`, `backend/rust-api/crates/domain/**`, `packages/ui-tokens/**` | `backend/rust-api/crates/api/**` (A6) |

- `backend/rust-api/crates/domain/src/auth.rs` là **hợp đồng quyền** duy nhất (`Role`,
  `Permission`, `Permission::ALL`). Thêm/bớt quyền sửa ở đây; `cargo test -p domain` kiểm
  role không khai quyền lạ và mọi quyền tenant đều được cấp cho ai đó.
- Không sửa `docker-compose.yml` khi làm task không liên quan hạ tầng.
- Không thêm dependency npm/pnpm: repo không còn `package.json`/lockfile Node.

## 7. Chuẩn hoàn thành

Một task chỉ được coi là xong khi:

- Không còn `TODO`, `FIXME`, `placeholder`, nút bấm rỗng, `alert()` giả, `console.log` sót.
- Mọi bảng có đủ 4 trạng thái: loading, rỗng, lỗi, có dữ liệu.
- Mọi hành động ghi (tạo, sửa, duyệt, huỷ, đối soát) thay đổi dữ liệu thật và phản ánh lại UI.
- Không import file không tồn tại, không dùng component chưa được export.
- Route mới phải hiện trong điều hướng của portal tương ứng.
- `cargo fmt`, `cargo clippy -- -D warnings`, `cargo test` xanh; `trunk build` cho portal bị sửa
  build được; giữ CI e2e Playwright (`tests/e2e/`) và coverage xanh.
- Báo cáo cuối: file đã sửa, route đã thêm, lỗi/thiếu/sai sót phát hiện, phần chưa làm được.
  Không đưa ra đề xuất ngoài phạm vi.

## 8. Backend Rust (backend duy nhất)

- Workspace: `backend/rust-api`, crate `api` (axum), `domain`, `dto`, `infra`.
- Mọi route `/api/v1/*` do chính binary phục vụ. `routes/contract.rs` là bảng route sinh từ
  hợp đồng cũ; `routes/meta.rs` báo `implemented`/`pending`. Route chưa port trả 501 sau khi
  kiểm JWT, không phải lỗi runtime. Ngoại lệ đã hoàn thành: `POST /api/v1/ai/v1/train/{kind}`
  train baseline thống kê trong binary cho `demand`, `delivery_time`, `churn`, lưu `ai_models`
  của tenant (không phải service ML/Python ngoài); kind lạ/thiếu dữ liệu trả 400.
- Response envelope giữ nguyên như mục 2. Auth: `Authorization: Bearer <jwt>` cho phiên portal,
  hoặc `X-API-Key: <key>` (khoá tạo ở `/api-keys`, quyền giới hạn theo `scopes`) cho tích hợp
  hệ thống ngoài. Tenant cách ly bằng RLS trên một schema `public` + GUC `app.tenant_id`; tên
  schema (nếu còn dùng ở đâu) phải qua `infra::safe_schema_name` trước khi dùng.
- `Config::from_env` production fail-closed: `JWT_SECRET` và `JWT_REFRESH_SECRET` (nếu đặt) ≥ 32
  ký tự; `ALLOWED_ORIGINS` bắt buộc
  khác rỗng, không chứa `*`, không trỏ loopback (dev giữ mặc định mở khi trống); `APP_BASE_URL`
  bắt buộc `https://` + domain thật; `APP_DB_PASSWORD` ≥ 12 ký tự, không placeholder và khác
  `POSTGRES_PASSWORD` (và `POSTGRES_PASSWORD` ≥ 12 ký tự); `S3_ACCESS_KEY`/`S3_SECRET_KEY`
  không được rỗng hoặc `test`. `db-migrator` trong compose nhận cùng `JWT_SECRET`,
  `ALLOWED_ORIGINS`, `APP_BASE_URL` và S3 credential như `rust-api` để `--migrate` không bị
  chặn cấu hình production; `BIND_ADDR` mặc định `127.0.0.1`, `LOCALSTACK_DEBUG` mặc định `0`.
- Shared state dùng PostgreSQL (không thêm Redis): `bootstrap.rs` tạo idempotent các bảng
  platform `rate_limit_buckets`, `webhook_idempotency` (và `webhook_deliveries`). Rate limit
  dùng `RateLimiter::with_pool`, idempotency webhook là wrapper DB (`Idempotency`), DB
  lỗi/timeout **fail-closed** kèm log rõ. Cron mỗi job lấy `pg_try_advisory_lock(hashtext(...))`
  và tính `daily_summary`/dọn thông báo theo timezone riêng từng tenant. SSE đa replica dùng
  `pg_notify`/`LISTEN` trên kênh `smartlogi_events` (`events::spawn_listener`) với reconnect
  backoff, fallback poll bảng `notifications` (keyset `(created_at, id)` phân trang hết burst
  >200, dedupe theo id; chỉ event kind `notification`; event nghiệp vụ `order`/`return` nhiều
  lần đổi trạng thái vẫn phát đủ). Outbox dispatcher claim bằng `FOR UPDATE SKIP LOCKED`; trước
  mỗi lượt claim requeue event `PROCESSING` quá 5 phút về `PENDING` nếu còn lượt thử, hoặc
  `FAILED` kèm `last_error` nếu đã đủ `MAX_ATTEMPTS`; lỗi `mark_sent` được log và dòng sẽ được
  requeue khi quá hạn. Sau khi xử lý `EVENT` thành công và xếp hàng webhook thì phát SSE nghiệp
  vụ (`order`, `return`, `delivery`, `sos`) đúng tenant từ payload outbox đã sanitize allowlist
  (chỉ id/trạng thái/orderId/deliveryId/sosId/trackingCode/driverId… — không PII/địa chỉ/SĐT/
  email/ghi chú/items; bỏ qua `tenant_id = NULL` như Stripe/system). `log_notification` phát
  thêm kind `notification` cho đúng user; client dedupe nếu cần theo `(kind, id/topic)`. Nếu
  event vượt giới hạn `pg_notify` (~8000 byte), `events::publish` vẫn phát local đầy đủ nhưng
  gửi bản tối giản `{id, topic, truncated: true}` cho replica khác (UTF-8 an toàn), hoặc bỏ
  `pg_notify` nếu không còn vừa.
- Chế độ chạy: mặc định all-in-one (HTTP + SSE listener + outbox + cron + GPS UDP).
  `smartlogi-api --worker` chỉ chạy outbox + cron + GPS UDP, không bind HTTP và không mở SSE
  listener; tiến trình HTTP đặt `RUN_BACKGROUND_WORKERS=false` để không spawn trùng
  outbox/cron/GPS UDP, nhưng SSE listener trên HTTP **luôn** chạy để nhận `pg_notify` từ worker.
  `--migrate`, `--seed`, `--health` giữ nguyên. Shared state vẫn cần PostgreSQL/config như cũ.
- Email reset mật khẩu gửi thật qua `notify_transport` khi cấu hình
  `EMAIL_PROVIDER=sendgrid` + `SENDGRID_API_KEY` + `EMAIL_FROM` (`EMAIL_PROVIDER=console` chỉ ghi
  log ở dev, không gửi thật; production từ chối console trừ `ALLOW_CONSOLE_NOTIFICATIONS=true`).
  Token lưu hash SHA-256 (không plaintext), link dùng `APP_BASE_URL` (mặc định
  `http://localhost:4200`) dạng `<APP_BASE_URL>/<portal>/reset-password?token=...&email=...`;
  response giữ thông điệp chung chống dò tài khoản và lỗi provider xoá token vừa tạo. Audit đầy
  đủ các ghi `tenant_units`/`tenant_notify`/AI legacy; `find_tenant` chỉ tra theo `slug` (kể cả
  slug `public`). VRP nhận `time_window` (`start`/`end` phút từ depot), capacity `weight` (kg)/
  `volume` (m³) fallback `demand`, ma trận OSRM optional qua `OSRM_BASE_URL`
  (`/table/v1/driving/...`, fallback haversine × 1.41); `meta` trả `time_windows`,
  `road_matrix`, `distance_model`, `capacity_unit`. Provider ngoài có override URL cho test/mock:
  `SENDGRID_API_URL`, `TWILIO_API_BASE`, `FCM_API_URL`, `GOOGLE_JWKS_URL`, `STRIPE_API_BASE`.
  Google dùng `GOOGLE_CLIENT_ID`, `SUPER_ADMIN_GOOGLE_EMAILS` (danh sách email được tự tạo super
  admin) và `GOOGLE_AUTO_PROVISION=true` (tự tạo tenant user). Seed API key mẫu dùng
  `SEED_TENANT_API_KEY`/`SEED_CLIENT_API_KEY` (raw chỉ hiện một lần, DB lưu hash; bỏ qua ở
  production).
- `Config::from_env` production fail-closed như trên; các override URL/provider để trống thì
  dùng endpoint production. `tools/security` không hardcode tracking code (`TRACKING_CODE` hoặc
  lấy mã thật từ API/DB), `OTHER_SLUG`/`OTHER_EMAIL`/`OTHER_PASSWORD` để kiểm cách ly chéo tenant;
  thiếu `OTHER_*` in `SKIPPED`, `REQUIRE_ISOLATION=true` biến cảnh báo đó thành lỗi. Các tool
  khác nhận `BASE` (fallback `RUST_URL`/`ADMIN_URL`, default `http://127.0.0.1:8082`),
  `SMOKE_TENANT_SLUG`/`SMOKE_EMAIL`/`SMOKE_PASSWORD`, `TENANT_SLUG` (default
  `demo-logistics-vn`), `EMAIL`/`PASSWORD`, `TOKEN`/`DRIVER_TOKEN`, `ONLY`/`OUT`/`CONTRACT`/
  `EXPECT_4XX`, `DURATION`/`CONCURRENCY`/`MAX_P95_MS`/`MAX_ERROR_RATE`, `HOURS`/`WINDOW`/`RPS`,
  `SUPER_EMAIL`/`SUPER_PASSWORD`, `TENANT_NAME`/`TENANT_ADMIN_EMAIL`/`TENANT_ADMIN_PASSWORD`/
  `TENANT_PLAN` (`OPS`).
- Runtime tuỳ chọn của binary: `DB_MAX_CONNECTIONS` (10), `REQUEST_TIMEOUT_SECS` (30), `RUST_LOG`,
  `STATIC_DIR` (trống ⇒ chỉ `/api/v1`), `APP_DB_USER` (default `smartlogi_app`),
  `POSTGRES_PASSWORD` (chỉ fallback dev cho `APP_DB_PASSWORD`). Cảnh báo SOS dùng `SOS_HOTLINE`,
  fallback `DEFAULT_SOS_HOTLINE`, cuối cùng mặc định `support@smartlogi.vn`. `TEST_DATABASE_URL`
  chỉ dùng cho integration test DB của `api` (trống ⇒ skip).
- Integration test DB của crate `api` đọc `TEST_DATABASE_URL` (trỏ tới DB đã migrate);
  thiếu biến thì các test DB tự skip. CI đặt biến này sau bước `--migrate` để chạy thật.
- Phải xanh `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test` trước khi báo xong.
- DDL bảng phụ trợ lớp platform chạy idempotent trong `bootstrap.rs`; bảng nghiệp vụ do
  `backend/rust-api/migrations` (sqlx) quản lý, không tạo trực tiếp trong handler.
