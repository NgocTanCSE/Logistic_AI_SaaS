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

# Implementation Plan — Vòng 2: xử lý toàn bộ 12 mục rà soát

## Phạm vi đã chốt

- Nhận toàn bộ 12 mục còn lại (A/B/C). Không tạm gác TLS/nginx nữa.
- Với tích hợp cần khoá ngoài (SendGrid/Twilio/FCM, Google, OAuth, OSRM, S3 thật…):
  code đọc đúng tên biến môi trường, xử lý đầy đủ logic + lỗi/timeout/fail-closed; user sẽ tự
  điền name/value vào `.env` hoặc `.env.example` sau khi nhận báo cáo.
- Không thêm Node/package.json vào repo. E2E trình duyệt dùng container Playwright Python
  (script Python + Docker image), CI gọi script; coverage dùng `cargo-llvm-cov` trong CI.
- Không commit; working tree do user/lead chốt ở bước cuối. Lead chạy verify toàn bộ + báo cáo.

## Phân công 5 subagent (file ownership)

### WS1 — Auth reset + audit còn thiếu + tools/slug (backend)
Files: `crates/api/src/routes/auth.rs`, `crates/api/src/routes/tenant_units.rs`,
`crates/api/src/routes/tenant_notify.rs`, `crates/tools/src/security.rs`,
`crates/api/src/audit.rs` (chỉ nếu cần).
- [ ] Password reset gửi email thật qua `notify_transport` (Email); token lưu hash SHA-256
  (không plaintext); link dùng `APP_BASE_URL` (default `http://localhost:4200`) + đúng portal
  route (`/ops|/driver|/warehouse|/logistics|/accounting|/pack|/client|/admin` + `/reset-password`);
  admin reset tương tự `/admin/reset-password`; giữ thông điệp chống dò tài khoản; xử lý
  provider thiếu/lỗi rõ ràng (không lộ token trong log production); verify token cũ/hết hạn.
- [ ] Audit các write còn thiếu: `tenant_units` (products/warehouses/zones/racks/bins
  create/update/delete), `tenant_notify` (webhook create/update/delete, notification send).
- [ ] `tools/security.rs`: không hardcode `SLG-...`; lấy tracking code thật từ API/DB hoặc
  env `TRACKING_CODE`; báo rõ khi thiếu `OTHER_*`/skip isolation (không im lặng).
- [ ] `find_tenant`: chỉ tra theo `slug = $1` (bỏ OR `db_schema_name`), test slug `public`.
- [ ] Dọn comment stale trong file thuộc WS1; test unit/Docker focused; báo env names mới.

### WS2 — AI/VRP + external providers + legacy AI audit (backend)
Files: `crates/api/src/routes/ai.rs`, `crates/api/src/config.rs`,
`crates/api/src/notify_transport.rs`, `crates/api/src/routes/google.rs`,
`crates/api/src/routes/tenant_upload.rs`, `crates/api/src/storage.rs` (chỉ nếu cần override test).
- [ ] VRP: hỗ trợ `time_window` (mở/đóng) khi stop có, capacity theo `weight`/`volume` (fallback
  `demand`), optional `OSRM_BASE_URL` gọi `/table/v1/driving/...` build matrix; fallback
  haversine × 1.41; `meta` phản ánh đúng (time_windows, road_matrix, capacity_unit); test.
- [ ] AI: audit legacy mutations `/ai/v1/models/*` + feedback; tăng chất lượng baseline nếu
  hợp lý (features giờ/ngày, metrics rõ), giữ contract.
- [ ] External providers: thêm override URL/env cho test/mock (`SENDGRID_API_URL`,
  `TWILIO_API_BASE`, `FCM_API_URL`, `GOOGLE_JWKS_URL`, `STRIPE_API_BASE` nếu cần) và test unit
  payload/signature/error; giữ default production; báo env names mới.
- [ ] `config.rs`: thêm field cần thiết (`osrm_base_url`, `app_base_url` nếu cần) nhưng không
  phá Config production fail-closed hiện có; test config.

### WS3 — Frontend SSE + map tile config + e2e trình duyệt (frontend/tests)
Files: `frontend/rust-web/**`, `tests/e2e/**` (mới).
- [ ] Nối `shared::events::subscribe` vào badge thông báo/màn hình phù hợp (thay hoặc bổ sung
  polling, reconnect có backoff, không treo tab); test logic.
- [ ] Map tile URL cấu hình qua build-time `MAP_TILE_URL` (`option_env!`), default OSM; lỗi
  tile hiển thị rõ; giữ Leaflet local.
- [ ] E2E Python Playwright (`tests/e2e/portal_smoke.py` + `tests/e2e/run.sh`): chạy trong
  Docker image Playwright Python; test landing, 8 portal load, login tenant admin/customer,
  dashboard/orders/audit/inventory pagination, `/client/api-keys`, `/client/track`, map
  Leaflet local không gọi unpkg, health badge; script nhận `E2E_BASE_URL`; nếu môi trường
  không pull được image thì vẫn hoàn thiện script + báo lead chạy.
- [ ] Test frontend workspace; cập nhật `styles/app.css` nếu thêm class (tailwind.sh).

### WS4 — Infra TLS/nginx/CSP + CI e2e/coverage (infra/CI)
Files: `deploy/edge/**`, `frontend/rust-web/nginx.conf`,
`frontend/rust-web/crates/driver/nginx.conf`, `frontend/rust-web/Dockerfile`,
`docker-compose.yml`, `docker-compose.tls.yml` (mới), `.gitignore`, `.github/workflows/verify.yml`.
- [ ] Security headers + CSP cho edge/portal/driver; tách inline script/style landing ra asset
  tĩnh (`deploy/edge/landing/...`), CSP chặt có `wasm-unsafe-eval`, tile ảnh cho phép đúng
  nguồn OSM/config; không phá landing/8 portal.
- [ ] TLS opt-in: `docker-compose.tls.yml` + nginx TLS config mount cert/key (env path/secret
  hoặc thư mục `deploy/tls/` không commit cert thật; `.gitignore`), HTTP→HTTPS redirect; giữ
  mặc định HTTP cho local; README env names do WS5 cập nhật.
- [ ] `MAP_TILE_URL` build arg trong Dockerfile/compose (khớp WS3).
- [ ] CI: thêm job e2e (docker compose up --build + `tests/e2e/run.sh`) và coverage
  (`cargo-llvm-cov` backend + frontend, artifact/summary); giữ các job cũ xanh; kiểm YAML.
- [ ] Kiểm `nginx -t` (hoặc container nginx test) cho cấu hình mới; `docker compose config -q`.

### WS5 — SSE backend propagation + worker mode + docs/env (backend/docs)
Files: `crates/api/src/routes/outbox.rs`, `crates/api/src/main.rs`,
`crates/api/src/routes/events.rs` (chỉ nếu cần), `README.md`, `AGENTS.md`, `docs/README.md`,
`backend/rust-api/README.md`, `.env.example`.
- [ ] Khi outbox xử lý topic nghiệp vụ (`order.created/updated/cancelled`, `return.*`,
  `delivery.completed`, notification…) publish SSE event đúng tenant/user qua `events::publish`
  để frontend nhận realtime.
- [ ] Worker mode: thêm `smartlogi-api --worker` (chạy outbox + cron + SSE listener + GPS UDP
  nếu bật, không HTTP) và env `RUN_BACKGROUND_WORKERS` (mặc định true; false khi chạy API
  riêng với worker). Không phá `--migrate/--seed/--health`.
- [ ] Docs/env: cập nhật toàn bộ biến mới (`APP_BASE_URL`, `OSRM_BASE_URL`, `MAP_TILE_URL`,
  override provider URLs, TLS vars, seed API key vars…), mô tả 12 mục đã xử lý, bỏ dòng
  geocoding không tồn tại, cập nhật test counts/coverage/e2e sau khi lead verify; giữ
  Apache header cho file mới; không sửa file ngoài ownership.

## Thứ tự & kiểm tra
- 5 subagent chạy song song; lead kiểm mỗi 20 phút; con nào xong nhận thêm việc còn lại.
- Sau khi xong: lead chạy fmt/clippy/test backend + frontend, DB test, build Docker + trunk,
  migrate, smoke API/portal/audit/API key/train/SSE/TLS headers/pagination, chạy e2e nếu môi
  trường cho phép, cập nhật test counts/coverage/e2e vào docs, báo cáo đầy đủ.
