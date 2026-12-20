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

# Implementation Plan: Hoàn thiện 5 khoảng trống còn lại

## Overview

Đóng 5 nhóm khoảng trống đã audit trước khi chốt code: ghi audit log thật, API key seed/auth
dùng được, bỏ giới hạn single-instance (rate limit, idempotency, cron, SSE), hoàn thiện dữ liệu
lớn/bản đồ/AI ở frontend + backend, và hardening production (DB role, CORS, headers/CSP, TLS,
port binding, LocalStack). Không đổi kiến trúc “một binary Rust + PostgreSQL/PostGIS + S3”,
không thêm Redis/Node/backend phụ; state dùng chung đi qua PostgreSQL.

## Chốt phạm vi (2026-12-19)

- `client_api_keys`: làm **CRUD đầy đủ** (list/create/revoke + auth + scopes + audit + UI).
- **TLS/nginx: tạm gác** trong đợt này (không sửa TLS/nginx/CSP nginx; vẫn làm CORS fail-closed
  và các phần hardening không cần nginx).
- **SSE đa replica**: làm bằng PostgreSQL `LISTEN/NOTIFY`.
- **Train AI**: làm baseline thống kê trong binary, lưu `ai_models`, bỏ `501`.

## Architecture Decisions

- **Shared state dùng PostgreSQL**, không thêm Redis: bảng platform tạo idempotent trong
  `backend/rust-api/crates/api/src/bootstrap.rs`; khóa nghiệp vụ vẫn nằm trong `migrations/`.
- **Audit log trung tâm**: một helper `audit::record(...)` ghi `system_audit_logs` trong cùng
  transaction với thao tác ghi; IP lấy từ extractor `ClientIp` tin cậy proxy nội bộ.
- **Client IP**: chỉ tin `X-Forwarded-For` khi peer là loopback/private (nginx nội bộ), lấy
  phần tử đầu tiên; nếu không thì dùng socket peer.
- **API key**: chỉ lưu SHA-256; seed in/đặt raw key qua biến môi trường dev và không commit
  secret; `client_api_keys` có auth + quản lý thật, không để bảng mồ côi.
- **Seed đa tenant**: seed ghim rõ `tenant_id = DEMO_TENANT_ID`/`app.tenant_id` thay vì dựa
  vào default tenant cũ nhất.
- **Cron/SSE đa replica**: cron dùng `pg_try_advisory_lock`; SSE/notification fan-out dùng
  `LISTEN/NOTIFY` của PostgreSQL (fallback polling DB nếu connection listen rớt).
- **Production hardening fail-closed**: production từ chối thiếu `ALLOWED_ORIGINS`,
  `APP_DB_PASSWORD`, JWT secret mặc định; nginx thêm security headers/CSP và profile TLS.
- **Không phá hợp đồng API**: giữ envelope `{data, meta}`, tên route `/api/v1/*`, cột DB hiện
  có; chỉ thêm bảng platform/index/cột phụ nếu thật sự cần.

## Task List

### Phase 1: Audit log thật

- [ ] **Task 1 — Audit helper + ClientIp extractor**
  - **Description:** Thêm module `audit` trong API ghi `system_audit_logs` (id, tenant_id,
    actor_id/email, action, resource_type/id, old/new JSON, ip, created_at) và extractor IP
    tin cậy proxy nội bộ (`X-Real-IP`/`X-Forwarded-For` khi peer loopback/private).
  - **Acceptance criteria:**
    - [ ] Ghi được audit trong cùng tx; lỗi ghi audit làm rollback thao tác ghi.
    - [ ] `ClientIp` có test cho loopback/private vs public, header giả bị bỏ qua.
    - [ ] Không hardcode IP `127.0.0.1` trong helper.
  - **Verification:** `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
    test unit `audit`/`ClientIp` xanh.
  - **Dependencies:** None
  - **Files likely touched:** `crates/api/src/audit.rs` (mới), `crates/api/src/lib.rs`,
    `crates/api/src/auth.rs`, `crates/api/src/routes/mod.rs`
  - **Estimated scope:** M (3–5 files)

- [ ] **Task 2 — Gắn audit cho nghiệp vụ tenant**
  - **Description:** Gọi `audit::record` trong các handler ghi chính: đơn hàng (tạo/huỷ/đổi
    trạng thái/trả hàng), kho (điều chỉnh/tồn kho), chuyến/SOS, COD/thanh toán/hoá đơn.
  - **Acceptance criteria:**
    - [ ] Mỗi thao tác ghi tạo đúng 1 dòng audit với actor/tenant/resource/value before-after.
    - [ ] `GET /tenant/audit-logs` và `/tenant/audit-logs/actions` thấy dòng mới ngay.
    - [ ] Test xác nhận lỗi quyền/validation không tạo audit rác.
  - **Verification:** unit/integration tests + smoke tạo đơn/đổi trạng thái rồi đọc audit log.
  - **Dependencies:** Task 1
  - **Files likely touched:** `routes/orders.rs`, `routes/tenant_finance.rs`,
    `routes/tenant_trips.rs`, `routes/tenant_wms_ops.rs`, `routes/tenant_settings.rs`
  - **Estimated scope:** L (tách commit theo cụm nếu cần)

- [ ] **Task 3 — Gắn audit cho IAM/platform + kiểm tra UI**
  - **Description:** Audit cho user/role/settings/feature-flag/API key/webhook/plan/tenant;
    đảm bảo `/admin/audit-logs` lọc đúng platform/tenant và trang UI refresh sau thao tác ghi.
  - **Acceptance criteria:**
    - [ ] Thao tác SUPER_ADMIN ghi `tenant_id = NULL` hoặc tenant đích đúng thiết kế.
    - [ ] Test route admin/tenant đọc được audit mới; không lộ chéo tenant.
  - **Verification:** test + smoke với SUPER_ADMIN và TENANT_ADMIN.
  - **Dependencies:** Task 1
  - **Files likely touched:** `routes/tenant_iam.rs`, `routes/tenant_settings.rs`,
    `routes/tenant_admin.rs`, `frontend/rust-web/crates/admin/src/pages/audit_logs.rs`
  - **Estimated scope:** M

### Checkpoint 1 (sau Task 1–3)
- [ ] Backend fmt/clippy/test xanh; RLS test vẫn pass.
- [ ] Smoke: tạo/sửa/xoá thật → audit log tăng dòng đúng tenant/actor/IP.

### Phase 2: API key & seed đúng

- [ ] **Task 4 — Seed API key dùng được**
  - **Description:** Bỏ `md5(...)` seed; sinh/đọc raw key dev từ env (ví dụ
    `SEED_TENANT_API_KEY`, mặc định in một lần khi seed dev), lưu SHA-256 hash; production
    không seed key demo. Ghi rõ key demo trong output seed dev, không ghi `.env`.
  - **Acceptance criteria:**
    - [ ] `X-API-Key` của key seed gọi được route theo `scopes`; key sai/hết hạn bị 401.
    - [ ] Hash trong DB là SHA-256; không còn hash `md5` trong `seed.rs`.
    - [ ] Seed chạy lại idempotent, không nhân đôi key.
  - **Verification:** test hash/auth + smoke `GET /api/v1/...` bằng `X-API-Key`.
  - **Dependencies:** None
  - **Files likely touched:** `crates/api/src/seed.rs`, `crates/api/src/auth.rs`,
    `.env.example`, `README.md`
  - **Estimated scope:** M

- [ ] **Task 5 — Client API key thật**
  - **Description:** Bỏ dữ liệu `client_api_keys` chỉ để hiển thị: thêm xác thực `X-API-Key`
    cho client (scope giới hạn theo key, gắn tenant + client), thêm route quản lý
    `/client/api-keys` (list/create/revoke) theo quyền `api-keys:manage`/customer admin.
  - **Acceptance criteria:**
    - [ ] Key tạo từ UI/API xác thực được các route khách hàng được scope; không đọc được
      tenant/portal khác.
    - [ ] Revoke có hiệu lực ngay; audit log ghi tạo/revoke.
    - [ ] Seed không tạo hash không dùng được.
  - **Verification:** test auth/tenant isolation + smoke tạo/revoke/gọi API.
  - **Dependencies:** Task 4
  - **Files likely touched:** `crates/api/src/auth.rs`, `routes/mod.rs`,
    `routes/customer.rs`/`routes/client*.rs`, `seed.rs`, frontend customer API keys page/nav
  - **Estimated scope:** L

- [ ] **Task 6 — Seed đa tenant & cron theo tenant**
  - **Description:** Seed ghim `tenant_id`/`app.tenant_id` cho tenant demo; sửa cron daily
    summary duyệt từng tenant theo timezone riêng thay vì lấy tenant đầu tiên + gộp toàn cục.
  - **Acceptance criteria:**
    - [ ] Tạo tenant thứ 2 rồi `FORCE_RESEED` không ghi nhầm dữ liệu sang tenant cũ.
    - [ ] Cron tính summary đúng từng tenant (test với 2 tenant khác timezone).
  - **Verification:** test seed two-tenant + unit cron.
  - **Dependencies:** None
  - **Files likely touched:** `crates/api/src/seed.rs`, `crates/api/src/cron.rs`
  - **Estimated scope:** M

### Checkpoint 2 (sau Task 4–6)
- [ ] API key thật hoạt động qua `X-API-Key`; seed 2 tenant đúng; cron per-tenant test xanh.

### Phase 3: Bỏ giới hạn single-instance

- [ ] **Task 7 — Client IP tin cậy cho rate limit**
  - **Description:** Dùng `ClientIp` (Task 1) cho throttle login/refresh/forgot thay vì socket
    peer; test header giả từ IP public không vượt được rate limit.
  - **Acceptance criteria:**
    - [ ] Qua edge nginx mỗi client có bucket riêng; không còn 429 chung cả container.
    - [ ] IP public gửi `X-Forwarded-For` giả không thay đổi bucket.
  - **Verification:** unit tests + smoke login nhiều IP giả lập.
  - **Dependencies:** Task 1
  - **Files likely touched:** `crates/api/src/auth.rs`, `crates/api/src/routes/auth.rs`,
    `deploy/edge/nginx.conf`
  - **Estimated scope:** S–M

- [ ] **Task 8 — Rate limiter lưu PostgreSQL**
  - **Description:** Tạo bảng platform `rate_limit_buckets` (idempotent bootstrap), thay
    `RateLimiter` in-memory bằng atomic upsert/expiry trong DB; giữ API `check` để route auth
    không đổi.
  - **Acceptance criteria:**
    - [ ] Hai instance API dùng chung giới hạn theo key/cửa sổ; hết cửa sổ tự reset.
    - [ ] Dọn entry hết hạn; DB lỗi fail-closed có log rõ.
    - [ ] Test fixed-window + giới hạn key vẫn xanh (chuyển sang test DB/transaction).
  - **Verification:** backend test + chạy 2 replica giả lập gọi chung DB.
  - **Dependencies:** Task 7
  - **Files likely touched:** `crates/api/src/bootstrap.rs`, `crates/api/src/ratelimit.rs`,
    `crates/api/src/routes/auth.rs`
  - **Estimated scope:** M

- [ ] **Task 9 — Webhook idempotency lưu PostgreSQL**
  - **Description:** Lưu khoá idempotency vào bảng platform/unique index (scope tenant/url),
    `reserve` nguyên tử bằng `INSERT ... ON CONFLICT`, TTL dọn dần; bỏ `HashMap` trong RAM.
  - **Acceptance criteria:**
    - [ ] Hai instance nhận cùng request chỉ gửi 1 lần; retry trong TTL bị bỏ qua.
    - [ ] Sau TTL gửi lại được; key rỗng vẫn không chặn.
    - [ ] Test idempotency cũ chuyển sang DB và xanh.
  - **Verification:** test + smoke gửi 2 request trùng song song.
  - **Dependencies:** None
  - **Files likely touched:** `crates/api/src/bootstrap.rs`, `crates/api/src/routes/webhook.rs`,
    `crates/api/src/state.rs`
  - **Estimated scope:** M

- [ ] **Task 10 — Cron advisory lock**
  - **Description:** Trước khi chạy job cron lấy `pg_try_advisory_lock`, bỏ qua nếu instance
    khác đang chạy; nhả lock sau job; giữ per-tenant timezone từ Task 6.
  - **Acceptance criteria:**
    - [ ] 2 instance khởi động cùng lúc chỉ 1 instance chạy job mỗi nhịp.
    - [ ] Instance chết giữa chừng lock tự nhả khi connection đóng.
  - **Verification:** test DB/2 connection + smoke logs.
  - **Dependencies:** Task 6
  - **Files likely touched:** `crates/api/src/cron.rs`
  - **Estimated scope:** S

- [ ] **Task 11 — SSE/notification fan-out đa replica**
  - **Description:** Phát notification qua `pg_notify`; mỗi replica mở 1 connection `LISTEN`
    và đẩy event tới các subscriber SSE cục bộ; fallback poll DB định kỳ nếu listen rớt.
  - **Acceptance criteria:**
    - [ ] Client SSE nối replica A nhận được notification phát sinh từ replica B.
    - [ ] Rớt kết nối LISTEN tự reconnect, không rò task nền.
    - [ ] Test publish/subscribe bằng DB thật hoặc integration test.
  - **Verification:** test integration + smoke 2 instance (hoặc 2 process cùng DB).
  - **Dependencies:** None
  - **Files likely touched:** `crates/api/src/routes/notifications.rs`/`events`,
    `crates/api/src/outbox.rs`, `crates/api/src/state.rs`
  - **Estimated scope:** M–L

### Checkpoint 3 (sau Task 7–11)
- [ ] Rate limit/idempotency/cron/SSE đều dùng PostgreSQL, test 2 instance xanh.
- [ ] Không còn `HashMap`/`Mutex` state dùng chung bị mất khi restart.

### Phase 4: Frontend dữ liệu lớn, bản đồ, AI train

- [ ] **Task 12 — Phân trang server-side cho danh sách**
  - **Description:** `ResourcePage` đọc `meta.total/page/limit` từ API, hiển thị điều hướng
    trang và gửi `page/limit/q`; bỏ giới hạn chỉ trang đầu ở các danh sách kho/tenant.
  - **Acceptance criteria:**
    - [ ] “Nhật ký kho”, “Phiếu điều chỉnh”, “Sổ tồn kho” xem được bản ghi cũ hơn trang đầu.
    - [ ] Tổng số hiển thị bằng `meta.total` server, không phải độ dài slice.
    - [ ] Test format query/pagination + smoke với dữ liệu > 50 dòng.
  - **Verification:** frontend cargo test + smoke UI/API.
  - **Dependencies:** None
  - **Files likely touched:** `crates/shell/src/resource.rs`,
    `crates/warehouse/src/pages/wms.rs`, các `specs.rs` liên quan, `ui` pagination
  - **Estimated scope:** M

- [ ] **Task 13 — Vendor Leaflet & báo lỗi tải bản đồ**
  - **Description:** Sao chép Leaflet JS/CSS/icon vào asset tĩnh của portal TMS, bỏ
    `unpkg.com`; nếu script lỗi hiển thị lỗi rõ thay vì im lặng; giữ tile server hợp lệ cho
    CSP.
  - **Acceptance criteria:**
    - [ ] Trang bản đồ chạy offline/LAN không cần unpkg; không request CDN ngoài cho Leaflet.
    - [ ] Lỗi tải tile/script có thông báo UI.
    - [ ] Test/build portal logistics xanh; asset có trong image.
  - **Verification:** `trunk build` logistics + smoke trang `/map` với chặn mạng ngoài.
  - **Dependencies:** None
  - **Files likely touched:** `crates/logistics/src/pages/map.rs`,
    `crates/logistics/index.html`/assets, `frontend/rust-web/Dockerfile` nếu copy asset
  - **Estimated scope:** M

- [ ] **Task 14 — Thay 501 bằng train AI thật (baseline)**
  - **Description:** `POST /ai/v1/train/{kind}` cho các kind hỗ trợ (`demand`,
    `delivery_time`, `churn`) tính thống kê/baseline từ dữ liệu tenant (đơn, delivery, khách),
    lưu `ai_models` kèm metrics/version rồi trả kết quả; kind lạ trả 400.
  - **Acceptance criteria:**
    - [ ] Không còn `501`; gọi train tạo/ghi model trong DB, `/ai/models` thấy model mới.
    - [ ] Predict dùng model mới nếu active; test dữ liệu rỗng/đủ dữ liệu.
    - [ ] README cập nhật “AI một phần” đúng thực tế (không gọi là ML service).
  - **Verification:** backend unit/integration test + smoke train/predict.
  - **Dependencies:** None
  - **Files likely touched:** `crates/api/src/routes/ai.rs`, `routes/meta.rs`,
    `README.md`
  - **Estimated scope:** M

- [ ] **Task 15 — Trang công khai & chi tiết UI còn sót**
  - **Description:** Trang `/track` của khách dùng layout công khai (không Shell nhân viên);
    sửa dialog để click backdrop đóng đúng như comment; thay badge “Trực tuyến” tĩnh bằng
    trạng thái health thật hoặc bỏ.
  - **Acceptance criteria:**
    - [ ] `/track` không hiện sidebar/nav nhân viên, vẫn tra cứu được bằng mã.
    - [ ] Dialog đóng khi click backdrop; test UI/logic.
    - [ ] Badge không hiển thị trạng thái giả.
  - **Verification:** frontend cargo test + smoke trang customer/dialog.
  - **Dependencies:** None
  - **Files likely touched:** `crates/customer/src/app.rs`,
    `crates/customer/src/pages/track.rs`, `crates/ui/src/dialog.rs`,
    `crates/shell/src/masthead.rs`
  - **Estimated scope:** S–M

### Checkpoint 4 (sau Task 12–15)
- [ ] Danh sách > 50 dòng xem được trang cũ; bản đồ không gọi CDN; train AI trả 200;
  khách tra cứu không thấy nav nhân viên.

### Phase 5: Hardening production

- [ ] **Task 16 — Tách mật khẩu app DB + thu hồi quyền CREATE**
  - **Description:** Thêm `APP_DB_PASSWORD` riêng khỏi `POSTGRES_PASSWORD`; bootstrap tạo/đổi
    role `smartlogi_app` với mật khẩu đó; migration mới (có header Apache) `REVOKE CREATE` trên
    schema `public`/database nếu không cần; compose/.env.example truyền biến.
  - **Acceptance criteria:**
    - [ ] `smartlogi_app` không dùng được mật khẩu root; `CREATE TABLE` bị từ chối.
    - [ ] Stack migrate sạch trên DB mới; RLS test pass.
    - [ ] Không commit secret; `.env.example` có `APP_DB_PASSWORD=change_me_app`.
  - **Verification:** docker compose up trên volume mới + RLS test + thử DDL bằng app role.
  - **Dependencies:** None
  - **Files likely touched:** `crates/api/src/bootstrap.rs`,
    `migrations/2024..._restrict_app_role.sql` (mới), `docker-compose.yml`, `.env.example`,
    `README.md`
  - **Estimated scope:** M

- [ ] **Task 17 — CORS fail-closed** *(security headers/CSP/nginx tạm gác cùng TLS)*
  - **Description:** Production bắt buộc `ALLOWED_ORIGINS` khác rỗng/không `*`; từ chối khởi
    động khi production thiếu cấu hình CORS; test config.
  - **Acceptance criteria:**
    - [ ] `APP_ENV=production` thiếu CORS rỗng bị từ chối khởi động (test config).
    - [ ] Production không chấp nhận origin `*`; dev vẫn giữ hành vi hiện tại.
  - **Verification:** config unit test + `docker compose config`.
  - **Dependencies:** None
  - **Files likely touched:** `crates/api/src/config.rs`, `crates/api/src/app.rs`
  - **Estimated scope:** S

- [ ] **Task 18 — Port loopback và LocalStack hardening** *(TLS nginx tạm gác)*
  - **Description:** Bind Postgres/S3/rust-api/edge mặc định `127.0.0.1:${...}` (override bằng
    `BIND_ADDR`); tắt `DEBUG=1`, yêu cầu credential S3 từ env (không dùng mặc định `test` khi
    production).
  - **Acceptance criteria:**
    - [ ] `docker compose config` cho thấy port bind loopback mặc định; production không dùng
      S3 key `test`.
    - [ ] README ghi rõ biến môi trường production mới.
  - **Verification:** compose config + smoke khởi động stack.
  - **Dependencies:** None
  - **Files likely touched:** `docker-compose.yml`, `.env.example`
  - **Estimated scope:** S

- [ ] **Task 19 — Đồng bộ tài liệu/CI & kiểm tra cuối**
  - **Description:** Cập nhật README/AGENTS (ghi rõ sidebar/liquid glass là chủ đích hiện tại),
    bảng Thật/Giới hạn, test counts; thêm CI job cho PostgreSQL-backed limiter/idempotency/audit
    nếu cần; rà soát không còn `TODO`/placeholder/secret.
  - **Acceptance criteria:**
    - [ ] README hết mâu thuẫn notification/route/giới hạn; AGENTS khớp UI hiện tại.
    - [ ] CI `verify.yml` chạy đủ fmt/clippy/test + RLS + test mới; local Docker smoke 8 portal.
    - [ ] Working tree sạch sau commit (không còn untracked bắt buộc như LICENSE/deploy).
  - **Verification:** backend + frontend fmt/clippy/test, `tailwind.sh --check`, docker compose
    up --build, health/portals/RLS smoke.
  - **Dependencies:** Task 1–18
  - **Files likely touched:** `README.md`, `AGENTS.md`, `docs/README.md`,
    `.github/workflows/verify.yml`, `backend/rust-api/README.md`
  - **Estimated scope:** M

### Checkpoint cuối (sau Task 19)
- [ ] Tất cả task checkbox xanh; backend 256+ test, frontend 329+ test; clippy/fmt sạch.
- [ ] `docker compose up -d --build` xanh từ volume trống; 8 portal 200; RLS pass.
- [ ] Không còn 5 khoảng trống audit/API key/shared-state/frontend/hardening.

## Risks and Mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| Chuyển rate limit/idempotency sang DB làm tăng tải Postgres mỗi request auth | Trung bình | Chỉ dùng cho route auth/webhook; index key+expiry; dọn định kỳ; test tải |
| Migration REVOKE CREATE làm hỏng bootstrap/test cũ | Cao | Chạy sau khi tạo bảng; test trên volume mới + DB hiện có; idempotent |
| Client API key mở thêm bề mặt auth | Cao | Scope hẹp theo `client_id`/tenant, hash SHA-256, revoke tức thì, test isolation |
| LISTEN/NOTIFY thêm connection thường trực | Trung bình | 1 connection/replica, reconnect backoff, fallback polling; không giữ transaction |
| CSP làm hỏng landing/portal hiện có | Cao | Di chuyển inline asset trước, kiểm tra console 8 portal + landing, CSP báo cáo trước khi enforce |
| Train AI baseline bị hiểu là ML thật | Thấp | Ghi rõ là statistical baseline; metrics/version lưu DB; không gọi external service |
| TLS self-signed/profile làm phức tạp demo local | Trung bình | Giữ default HTTP cho local; profile TLS opt-in bằng env/cert |

## Open Questions

Đã chốt:
1. **Client API keys**: CRUD đầy đủ (Task 5).
2. **TLS/nginx**: tạm gác trong đợt này.
3. **AI train**: baseline thống kê trong binary (Task 14).
4. **SSE đa replica**: PostgreSQL LISTEN/NOTIFY (Task 11).
