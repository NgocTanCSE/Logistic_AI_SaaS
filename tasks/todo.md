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

# Todo chi tiết — 4 mục triển khai

TLS/nginx tạm gác. Mỗi mục giao 1 subagent, file ownership rõ ràng; lead giữ quyền sửa file
tích hợp chung (`README.md`, `AGENTS.md`, `docs/**`) và chạy verify cuối.

## Mục 1 — Audit log thật + Client IP + API keys/seed (backend)
**Owner files:** `crates/api/src/audit.rs` (mới), `crates/api/src/net.rs` (mới),
`crates/api/src/auth.rs`, `crates/api/src/routes/auth.rs`, `crates/api/src/routes/client_api.rs`
(mới), `crates/api/src/routes/mod.rs`, `crates/api/src/routes/tenant_admin.rs`,
`crates/api/src/seed.rs`, `crates/api/src/routes/orders.rs`,
`crates/api/src/routes/tenant_finance.rs`, `crates/api/src/routes/tenant_trips.rs`,
`crates/api/src/routes/tenant_wms_ops.rs`, `crates/api/src/routes/tenant_settings.rs`,
`crates/api/src/routes/tenant_iam.rs`, `crates/domain/src/auth.rs` (chỉ khi thật cần).
**Không sửa:** `bootstrap.rs`, `state.rs`, `config.rs`, `app.rs`, `cron.rs`, `ratelimit.rs`,
`routes/webhook.rs`, `routes/events.rs`, `routes/outbox.rs`, `ai.rs`, frontend.

- [x] 1.1 Audit helper + `ClientIp` extractor tin cậy proxy loopback/private; ghi
  `system_audit_logs` trong cùng transaction; lỗi audit rollback thao tác ghi; có unit test.
- [x] 1.2 Gắn audit cho nghiệp vụ tenant: orders (create/status/cancel/return), inventory
  adjust, trips/SOS, COD/payment/invoice, tenant settings/feature flags/IAM/API keys.
  Mỗi thao tác ghi tạo đúng 1 dòng với actor/tenant/resource/old-new/IP.
- [x] 1.3 Gắn audit cho platform admin (tenant/plan/API key) với `tenant_id` đúng;
  đảm bảo `/tenant/audit-logs` và `/admin/audit-logs` thấy dòng mới, không lộ chéo tenant.
- [x] 1.4 Throttle auth dùng `ClientIp` thay socket peer; test IP public giả `X-Forwarded-For`
  không đổi bucket, IP private/loopback lấy đúng phần tử đầu.
- [x] 1.5 Seed API key: bỏ `md5`; sinh raw key dev từ env `SEED_TENANT_API_KEY` (hoặc in một
  lần khi seed dev), lưu SHA-256; production không seed key demo; test `X-API-Key` xác thực
  được và scopes đúng.
- [x] 1.6 Client API keys CRUD đầy đủ: `GET/POST/DELETE /api/v1/client/api-keys`
  (list trả mảng `{id,name,prefix,scopes,createdAt,revokedAt}`, create trả
  `{id,name,scopes,createdAt,key}` raw một lần, delete revoke), yêu cầu
  `clients:manage` + app customer; xác thực `X-API-Key` từ `client_api_keys` (scope hẹp theo
  key, gắn tenant+client, không chéo tenant), revoke có hiệu lực ngay; audit tạo/revoke; test.
- [x] 1.7 Seed ghim `tenant_id = DEMO_TENANT_ID`/`app.tenant_id` thay vì dựa default tenant
  cũ nhất; test/reseed với 2 tenant không ghi nhầm; thêm test cách ly.
- [x] 1.8 Chạy test focused (`cargo test -p api ...` trong Docker builder), báo file đã sửa +
  lưu ý tích hợp. Không `cargo fmt --all` toàn workspace (lead chạy cuối).

## Mục 2 — Shared state PostgreSQL + SSE + cron + app DB password (backend)
**Owner files:** `crates/api/src/bootstrap.rs`, `crates/api/src/state.rs`,
`crates/api/src/ratelimit.rs`, `crates/api/src/cron.rs`, `crates/api/src/main.rs`,
`crates/api/src/routes/webhook.rs`, `crates/api/src/routes/events.rs`,
`crates/api/src/routes/outbox.rs`, `crates/api/src/routes/tenant_notify.rs` (nếu cần publish
SSE), `crates/api/src/routes/health.rs` (nếu cần).
**Không sửa:** `config.rs`, `app.rs`, `routes/mod.rs`, `auth.rs`, `routes/auth.rs`, `seed.rs`,
`ai.rs`, `bootstrap.rs` phần ngoài app role/table, frontend.

- [x] 2.1 Thêm bảng platform idempotent `rate_limit_buckets` (key, window_start, count, PK)
  trong `bootstrap.rs`; `RateLimiter` dùng PostgreSQL atomic fixed-window, giữ API `check`
  hiện tại (async/call site cần cập nhật nếu đổi); dọn entry hết hạn; DB lỗi fail-closed log
  rõ; test với DB thật hoặc unit tách logic.
- [x] 2.2 Webhook idempotency chuyển sang PostgreSQL (bảng/unique index platform, reserve
  atomic `INSERT ... ON CONFLICT`, TTL, mark/complete); bỏ `HashMap` trong RAM; cập nhật
  `state.rs` bỏ field idempotency hoặc giữ wrapper DB; test trùng key/khác key/hết TTL.
- [x] 2.3 Cron: `pg_try_advisory_lock` mỗi job, bỏ qua nếu instance khác giữ; nhả lock sau
  job; daily summary tính đúng từng tenant theo timezone riêng (không lấy tenant đầu tiên /
  không gộp chéo). Test 2 connection / 2 tenant.
- [x] 2.4 SSE đa replica: publish notification/events qua `pg_notify`; mỗi replica có
  background task LISTEN (1 connection) đẩy vào broadcast local; reconnect backoff; fallback
  poll định kỳ hoặc đảm bảo event không mất khi rớt; test publish/subscribe DB.
- [x] 2.5 `bootstrap::ensure_app_role` dùng `APP_DB_PASSWORD` (fallback `POSTGRES_PASSWORD` cho
  dev), không log mật khẩu; giữ ALTER ROLE idempotent. Phối hợp Mục 4 thêm biến vào compose.
- [x] 2.6 Chạy test focused trong Docker builder; báo file đã sửa + migration/bootstrap thay
  đổi. Không sửa file ngoài quyền sở hữu; nếu cần chạm `app.rs`/`main.rs` chỉ báo lead.

## Mục 3 — Frontend: phân trang, bản đồ, UI công khai, Client API keys UI
**Owner files:** `frontend/rust-web/**` (toàn bộ frontend).
**Không sửa:** backend/**.

- [x] 3.1 `ResourcePage` phân trang server-side: đọc `meta.total/page/limit` từ API, gửi
  `page/limit/q`, hiển thị điều hướng trang, không còn cắt theo slice trang đầu; áp dụng cho
  danh sách kho/ledger/adjustments (gửi limit phù hợp hoặc server pagination); test query/
  format + smoke logic với >50 dòng.
- [x] 3.2 Vendor Leaflet JS/CSS/icon vào asset tĩnh portal TMS, bỏ CDN `unpkg.com`; hiển thị
  lỗi UI nếu tải script/tile thất bại; giữ chức năng bản đồ; build/check logistics.
- [x] 3.3 Trang `/track` khách dùng layout công khai (không Shell nhân viên), vẫn tra cứu
  được; dialog đóng khi click backdrop đúng comment; badge “Trực tuyến” dùng trạng thái
  health thật hoặc bỏ badge tĩnh.
- [x] 3.4 Trang khách quản lý API keys (`/api-keys` trong portal customer, route + nav + page):
  list/create (hiện raw key một lần kèm copy)/revoke, gọi đúng contract
  `GET/POST/DELETE /client/api-keys`, gate quyền `clients:manage`, đủ 4 trạng thái
  loading/rỗng/lỗi/có dữ liệu; test route/nav/component.
- [x] 3.5 Chạy focused test/check frontend trong Docker builder (dùng target dir chia sẻ
  `/tmp/opencode/slg-target-web` nếu có), báo file đã sửa. Không sửa backend; không build
  compose image (lead làm cuối).

## Mục 4 — AI train baseline + hardening không nginx (backend + compose)
**Owner files:** `crates/api/src/routes/ai.rs`, `crates/api/src/routes/meta.rs` (nếu cần),
`crates/api/src/config.rs`, `crates/api/src/app.rs`, migration mới
`backend/rust-api/migrations/20240622000000_revoke_app_create.sql` (mới, header Apache),
`docker-compose.yml`, `.env.example`.
**Không sửa:** `bootstrap.rs` (Mục 2 sửa APP_DB_PASSWORD), nginx/deploy, `routes/auth.rs`,
`seed.rs`, `state.rs`, `ratelimit.rs`, frontend.

- [x] 4.1 Train AI baseline: thay `501` ở `POST /ai/v1/train/{kind}` cho `demand`,
  `delivery_time`, `churn`; tính baseline thống kê từ dữ liệu tenant (orders/deliveries/clients),
  ghi `ai_models` kèm metrics/version/is_current hợp lý, trả JSON kết quả; kind lạ trả 400;
  dữ liệu rỗng trả lỗi rõ/không panic; predict dùng model nếu phù hợp; test unit/helper +
  cập nhật test route nếu có.
- [x] 4.2 CORS fail-closed: `Config` production bắt buộc `ALLOWED_ORIGINS` khác rỗng, không
  chứa `*`; dev giữ mặc định hiện tại; test config/app cors layer.
- [x] 4.3 Hardening DB/compose: migration mới idempotent revoke `CREATE` trên schema
  `public`/database của `smartlogi_app` (chỉ khi role tồn tại, không phá migration cũ);
  `docker-compose.yml` thêm `APP_DB_PASSWORD` cho db-migrator/rust-api (Mục 2 đọc biến),
  bind port mặc định `127.0.0.1` (override `BIND_ADDR`), tắt `DEBUG=1` LocalStack, yêu cầu
  S3 key/secret từ env thay default `test` (dev vẫn có hướng dẫn), `.env.example` bổ sung
  biến; không sửa nginx/TLS.
- [x] 4.4 Chạy focused test trong Docker builder (`cargo test -p api ...`), `docker compose
  config -q`; báo file đã sửa + các biến môi trường mới cho lead cập nhật README/AGENTS.

## Checkpoints & điều phối
- Cứ ~20 phút lead kiểm tra tiến độ các subagent (`automation` nhắc + đọc trạng thái).
- Khi một subagent xong: lead review diff, chạy verify nhanh phần đó, rồi chia task còn lại
  của mục khác/việc tích hợp cho subagent rảnh.
- Sau khi cả 4 xong: lead sửa tích hợp (README/AGENTS/CI), chạy backend + frontend
  fmt/clippy/test, build Docker/trunk, migrate DB, smoke 8 portal/API/RLS/audit/API key/SSE/
  train, báo cáo cuối.
