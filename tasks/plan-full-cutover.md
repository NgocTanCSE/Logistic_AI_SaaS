# Kế hoạch chuyển TOÀN BỘ SmartLogi sang Rust

**Lập ngày:** 05/12/2026 · **Người lập:** reviewer · **Thi hành:** subagent + reviewer kiểm

Tài liệu kiến trúc: `tasks/plan-rust-migration.md`. Task list nền: `tasks/todo-rust-migration.md`.
Tài liệu này là **lộ trình duy nhất** để trả lời câu hỏi "bao giờ chuyển hết": mọi gói đều có
ID, phạm vi, điều kiện nghiệm thu và trạng thái. Chỉ báo cáo hoàn tất khi gói **C4** xong.

---

## 1. "Chuyển hết" nghĩa là gì

1. **287/287 route** `/api/v1/*` của Nest có handler Rust thật, đúng method + path + quyền +
   envelope; **0 route thừa** ngoài hợp đồng (trừ `GET /meta/routes` của chính Rust).
2. **95/95 trang** của 4 portal có bản Leptos; mỗi bảng đủ 4 trạng thái; mọi action ghi cập nhật UI.
3. **Bố cục:** `layout-check` 0 chồng chéo / 0 tràn ở 1440·1024·768·420 cho mọi trang × 4 trạng thái.
4. **Auth thật:** verify mật khẩu hash bcrypt hiện có, JWT access/refresh tương thích Nest,
   401/403/tenant-isolation đúng.
5. **Một binary Rust** phục vụ `/api/v1` + tĩnh `dist/`, gateway chuyển prefix sang Rust,
   4 portal Next vẫn chạy được để rollback.
6. **Soak 7 ngày** trên canary 100%: error rate không tăng, không mất dữ liệu, rollback đã thử.

Ngoài phạm vi: `frontend/mobile/driver-app` (React Native) **không port**; chỉ giữ hợp đồng API
`/mobile/*` + `/driver-app/*` để app cũ chạy tiếp. Muốn port thì mở kế hoạch riêng.

---

## 2. Hiện trạng đo được (05/12/2026)

### 2.1 Backend

| Hạng mục | Số | Ghi chú |
|---|---:|---|
| Route hợp đồng Nest | **287** | 226 path, 116 GET · 115 POST · 40 PATCH · 13 DELETE · 3 PUT |
| Khung route sau B0 | **287/287** | `contract.rs` sinh từ Nest, đúng method + path, `{id}`, 0 thừa/0 thiếu |
| Router dựng thật | pass | test `router_builds_without_path_panic` dùng `PgPool::connect_lazy` |
| Route trả dữ liệu thật | **2/287** | `GET /health`, `GET /logistics/drivers/ranking` (synthetic) |
| Route AI synthetic | 0 | 8 route phantom đã xoá; B14b port đúng `/ai/models`, `/logistics/ai/*` |
| Path param | 287/287 `{id}` | trước B0 dùng `:id` → axum 0.8 panic khi dựng router |
| Test backend | 63 pass | `cargo test -p api -p domain -p dto -p infra` |

**Kết luận:** trước B0 khung route không phải bản sao hợp đồng (36/226 path, `:id` làm axum panic).
B0 đã dựng lại `contract.rs` 287/287 và test router dựng thật; từ đây mỗi gói B chỉ thay handler
501 bằng handler thật, không sửa path.

**Tiến độ hiện tại:** 287/287 route thật, 0 còn 501. Toàn bộ route backend đã port.
`meta.rs` không còn khai tay `IMPLEMENTED` — số liệu lấy từ `routes::real_paths()` lúc chạy,
nên không thể lệch với router thật.

### 2.2 Frontend

| Portal | Trang | Đã port | Còn |
|---|---:|---:|---:|
| tenant (Next 15) | 53 | 3 (`/login`, `/orders`, `/dashboard`) | 50 |
| customer | 13 | 0 | 13 |
| pack-station | 6 | 0 | 6 |
| admin | 23 | 0 | 23 |
| **Tổng** | **95** | **3** | **92** |

- `crates/tenant` có shell + 3 trang; `customer`/`pack`/`admin` mới là scaffold rỗng.
- `route_table()` của tenant lấy từ nav, **không phủ** 53 trang (thiếu route động + trang ngoài nav).
- Chưa có lớp mock wasm: trang gọi API thật; AGENTS §3 yêu cầu mock là mặc định.
- Cổng bố cục `scripts/layout-check.mjs` đã có, đang pass cho 3 trang hiện có.

---

## 3. Quy ước thi hành

- Mỗi gói = **một phiên subagent** (model theo chỉ định của bạn), reviewer đọc diff + chạy cổng kiểm.
- Thứ tự: **B0 → B1 … B15 → F0 … F17 → C1 … C4**. Trong một pha được chạy song song 2 làn
  (B: IAM/đơn hàng | WMS/logistics; F: tenant | customer+pack+admin) nếu quota cho phép.
- Không sửa `backend/core-api` (nguồn đối chiếu). Không xoá 4 portal Next trước C4.
- Mỗi gói commit riêng, message `feat(rust-api): Bx — …` hoặc `feat(rust-web): Fx — …`.
- Hết gói mà cổng kiểm đỏ ⇒ không mở gói kế; sửa trong cùng gói.

---

## 4. Gói backend (287 route)

Ký hiệu: **[ ]** chưa làm · **[~]** đang làm · **[x]** xong · **[!]** chặn.

| ID | Phạm vi | Route | Làn | Phụ thuộc | Trạng thái |
|---|---|---|---:|---|---|
| **B0** | Khung route đúng hợp đồng: `contract.rs` 287 route method+path, `{id}`, bỏ `any(guard)`, xoá 87 path thừa + 8 route AI phantom, test parity 2 chiều, test dựng router | 0 | R1 | — | [x] |
| **B1a** | Auth public + tenant + mobile (trừ Google) + verify API key: login bcrypt, refresh, forgot/reset/change password, profile, danh sách tenant | 14 | R1 | B0 | [x] |
| B1b | Google login tenant + mobile (verify ID token, client id) | 2 | R1 | B1a | [ ] |
| **B2a** | Auth client + admin (trừ Google): login bcrypt (system_admin + tenant customer), refresh platform scope, forgot/reset/change password, profile | 14 | R1 | B1a | [x] |
| B2b | Google login client + admin (verify ID token, allow-list super admin) | 2 | R1 | B2a | [ ] |
| **B3** | Tenant users / roles / branches: list/detail, tạo user + mật khẩu tạm, sửa, vô hiệu hoá, gán vai trò, CRUD vai trò + quyền, CRUD chi nhánh | 16 | R1 | B2a | [x] |
| **B4** | Tenant settings, feature flags (+bulk/check), audit log (+actions), dashboard stats, 4 báo cáo, billing plan/invoices/payments | 18 | R1 | B3 | [x] |
| **B5** | Orders: list/detail/tạo/sửa/huỷ, state machine status, assign-trip, partial, reschedule, live, SLA, tracking theo mã, + trả hàng (tạo/duyệt/từ chối/hẹn lấy/kiểm/hoàn tiền/reasons) | 22 | R1 | B3 | [x] |
| B5b | Orders bulk-upload Excel/CSV (multipart + đọc file) | 1 | R1 | B5 | [ ] |
| **B6/B13/B14a/B14b/B15** | Phần còn lại: clients + webhooks đăng ký, customer API (đơn/tồn kho/hoá đơn/trả/webhook, lọc theo clientId), admin (tenant, billing plans/invoices/payments, dashboard, audit log, api-keys), AI models/feedback, xếp hạng tài xế, routing job (greedy theo toạ độ thật) | 77 | R1/R2 | B5 | [x] |
| **B7** | WMS master data: products (CRUD + soft-delete), zones/racks/bins, tồn kho read | 23 | R2 | B0 | [x] |
| **B8** | Warehouses (CRUD + soft-delete) + inventory list/detail | 7 | R2 | B7 | [x] |
| **B9a** | Inventory: adjust (chặn tồn âm, tăng version), receive, transfer, summary, ledger, adjustments, putaway, cycle-counts + state machine | 12 | R2 | B8 | [x] |
| **B9b** | Warehouse-ops (equipment, pack-log, shift) + tasks CRUD/assign/complete + waves list/detail/generate + products JSON import | 14 | R2 | B9a | [x] |
| **B10a** | Logistics: trips list/detail CRUD, dispatch (kiểm tài xế/xe đủ điều kiện), shipments, reports trips/fleet, unassigned orders, driver trip-log | 15 | R2 | B5 | [x] |
| **B10b** | Trips start/complete/cancel/stops/assign + mobile trips + driver-app (profile, remittance, expenses, SOS) | 11 | R2 | B10a | [x] |
| **B11a** | Vehicles CRUD + soft-delete + fleet + fuel/maintenance (ghi driver_expenses), drivers CRUD | 16 | R2 | B10b | [x] |
| **B11b** | Geofences CRUD (polygon PostGIS, không lat/lng) + GPS batch/active-fleet + driver-app check-in/complete + mobile sync/wallet/scan-log + tracking công khai che tên/địa chỉ | 26 | R2 | B11a | [x] |
| **B12a** | Finance: COD list/detail/approve/reject/reconcile/submit (state machine), chi phí tài xế + quyết định duyệt/từ chối, SOS list/detail/acknowledge/resolve, trả hàng vận tải (confirm pickup, complete, tạo chuyến lấy) | 24 | R2 | B10a | [x] |
| B12b | Logistics returns + SOS + upload + notifications | 16 | R2 | B12a | [ ] |
| B13 | Customer API: client orders/inventory/invoices/returns/webhooks + public tracking | 17 | R3 | B6 | [ ] |
| B14a | Admin tenants + billing | 13 | R3 | B4 | [ ] |
| B14b | AI models + feedback + routing optimize (đúng path Nest; xoá 8 route phantom) | 10 | R3 | B0 | [ ] |
| B15 | Admin audit/dashboard + api-keys + health đủ + metrics + stripe-webhook | 11 | R3 | B14a | [ ] |

**Tổng: 287 route / 22 gói (gồm B0).**

### Cổng kiểm backend (mỗi gói)

```
cd backend/rust-api
cargo fmt --all -- --check
cargo check --all-targets
cargo clippy --all-targets -- -D warnings
cargo test
node --test ../../backend/core-api/test/*.cjs     # gồm parity 2 chiều
```

- `PENDING` trong `meta.rs` phải giảm đúng số route gói đó port; `pending + implemented + synthetic = 287`.
- Không còn `any(guard)`, `ApiError::NotImplemented`, `todo!`, `unwrap()` trên input.
- Mỗi handler ghi phải nằm trong `TenantTx`; route customer/admin dùng đúng scope.
- Test quyền: không token → 401; sai quyền → 403; đúng → 200/201; tenant khác → 404.

---

## 5. Gói frontend (92 trang còn lại)

| ID | Phạm vi | Trang | Làn | Phụ thuộc | Trạng thái |
|---|---|---|---:|---|---|
| **F0a** | Lớp mock wasm: 21 collection seed tiếng Việt, localStorage, `reset()`, bật lỗi/rỗng; `shared::api` tự dùng mock trừ khi build `NEXT_PUBLIC_DATA_SOURCE=api` | 0 | R3 | — | [x] |
| **F0b** | Auth dùng chung + tenant `/forgot-password`, `/reset-password` | 2 | R3 | F0a | [ ] |
| F1a | Tenant profile, notifications, settings, users, roles, branches | 6 | R3 | F0b | [ ] |
| F1b | Tenant warehouses, warehouse detail, order detail, forecast, rate-estimation | 5 | R3 | F0b | [ ] |
| F2 | Tenant inventory: tổng quan, adjustments, cycle-count, locking, putaway, stock-alerts | 6 | R3 | B9a | [ ] |
| F3 | Tenant WMS: tổng quan, equipment, packing, products, tasks, waves | 6 | R3 | B9b | [ ] |
| F4 | Tenant logistics core: control-tower, dispatch, optimize, reports, geofences, SOS, expenses | 7 | R3 | B10a | [ ] |
| F5 | Tenant logistics ops: returns, trip POD, vehicles, fuel, maintenance | 5 | R3 | B11a | [ ] |
| F6 | Tenant drivers: danh sách, ranking, trip-log, my-trips | 4 | R3 | B11a | [ ] |
| F7 | Tenant finance: COD, reports | 2 | R3 | B12a | [ ] |
| F8 | Tenant admin: AI insights, api-keys, audit-logs, billing, clients | 5 | R3 | B14a | [ ] |
| F9 | Tenant root + demo | 2 | R3 | F1a | [ ] |
| F10 | Customer auth + root: login, forgot, reset, `/` | 4 | R4 | F0b | [ ] |
| F11a | Customer dashboard, orders, orders upload, profile | 4 | R4 | B13 | [ ] |
| F11b | Customer inventory, invoices, returns, webhooks | 4 | R4 | B13 | [ ] |
| F12 | Customer public tracking `/track/[code]` | 1 | R4 | B13 | [ ] |
| F13 | Pack station: login, forgot, reset, `/`, `/pack`, `/pack/logs` | 6 | R4 | F0b | [ ] |
| F14 | Admin auth + root: login, forgot, reset, `/login`, `/`, `/tenant` | 6 | R4 | F0b | [ ] |
| F15 | Admin dashboard, orders, orders/new, orders/upload, shipments, pricing | 6 | R4 | B14a | [ ] |
| F16 | Admin tenants, tenant detail, billing, customer-support, audit-logs | 5 | R4 | B14a | [ ] |
| F17 | Admin control-tower, ai-insights, ai-models, driver-assistant, managerial-insights, profile | 6 | R4 | B14b | [ ] |

**Tổng: 92 trang / 21 gói.**

### Cổng kiểm frontend (mỗi gói)

```
cd frontend/rust-web
./build.sh <portal>
cargo clippy --target wasm32-unknown-unknown -p <crate> --all-targets -- -D warnings
cargo test -p <crate>
node scripts/layout-check.mjs <route> data|empty|error|loading
```

- 4 trạng thái bảng phải có ảnh chụp; `layout-check` exit 0 ở 4 bề rộng.
- Không còn `NotPortedPage` cho route đã khai `[x]`; route mới phải có mục nav (hoặc ghi lý do).
- Không dùng màu ngoài 3 màu; không icon/emoji/gradient/shadow/pill CTA.
- `route_table` mỗi portal phải phủ **đúng** số trang của portal đó, có test đếm.

---

## 6. Gói cutover

| ID | Nội dung | Phụ thuộc | Trạng thái |
|---|---|---|---|
| **C1** | Harness parity: gọi cùng corpus lên Nest và Rust, diff JSON theo key, báo % khớp; ma trận quyền 401/403; cần **Postgres staging** | B15, F17 | [ ] |
| **C2** | Load + bảo mật: rate limit login/refresh, tenant isolation, SQL injection, JWT hết hạn, CORS | C1 | [ ] |
| **C3** | Binary một cổng: `ServeDir` + fallback SPA, Dockerfile, deploy cạnh Nest, gateway `RUST_PREFIXES` canary 10% → 50% → 100% | C2 | [ ] |
| **C4** | Soak 7 ngày, đo error rate/p95, thử rollback, lưu trữ Next, **báo cáo hoàn tất** | C3 | [ ] |

**Điều kiện cutover:** parity đọc ≥ 99%, ghi 100%, 0 sai envelope, 0 rò tenant, p95 ≤ 1,5× Nest,
rollback < 5 phút. Thiếu một điều kiện ⇒ dừng, không tuyên bố xong.

---

## 7. Mốc thời gian

Giả định 1 gói/ngày làm việc (mức thận trọng vì quota subagent đã cạn nhiều lần); 2 gói/ngày
nếu quota cho phép. Không tính 01/01/2027.

| Mốc | Nội dung | Gói | Ngày (1 gói/ngày) |
|---|---|---|---|
| M0 | Nền Rust + 3 trang + cổng bố cục | xong | 05/12/2026 |
| M1 | Hợp đồng route + auth | B0–B2 | 09/12/2026 |
| M2 | IAM tenant | B3–B4 | 11/12/2026 |
| M3 | Orders + WMS master | B5–B8 | 18/12/2026 |
| M4 | WMS ops + logistics | B9a–B10b | 23/12/2026 |
| M5 | Fleet + finance/SOS | B11a–B12b | 30/12/2026 |
| M6 | Customer + AI + admin API | B13–B15 | 06/01/2027 |
| M7 | Mock + auth + tenant core | F0a–F1b | 08/01/2027 |
| M8 | Tenant modules | F2–F9 | 15/01/2027 |
| M9 | Customer + pack + admin | F10–F17 | 22/01/2027 |
| M10 | Parity + load + canary | C1–C3 | 27/01/2027 |
| M11 | Soak 7 ngày + báo cáo | C4 | **03/02/2027** |

- **Mốc cam kết: 05/02/2027** (dự phòng 2 ngày).
- **Đường nhanh: 22/01/2027** nếu ngày 2 gói và staging DB sẵn từ đầu.
- **Xấu nhất: 19/02/2027** nếu quota còn 1 gói/ngày và phải chờ staging.

---

## 8. Chặn và quyết định

| # | Vấn đề | Ảnh hưởng | Cần |
|---|---|---|---|
| **D1** | Không có Postgres local (AGENTS §1 cấm docker) ⇒ không chạy được parity/tenant-isolation thật | C1 không xong ⇒ không cutover | **Cấp 1 DB staging** (connection string chỉ đặt trong env, không commit) hoặc cho phép `docker compose up postgres` **chỉ để test** |
| **D2** | Crate `bcrypt` chưa có ⇒ login trả 501 | B1 chặn toàn bộ FE | Duyệt thêm `bcrypt = "0.17"` (chỉ verify hash Nest, không tự sinh schema mới) |
| **D3** | 8 route AI synthetic không có trong hợp đồng Nest | FE gọi sai path, parity fail | Duyệt xoá hoặc map về `/logistics/routing/optimize-async`, `/ai/models`, `/logistics/ai/*` |
| **D4** | Dark mode trong ảnh tham chiếu chưa làm | F0–F17 phải biết trước để không sửa 2 lần | Chốt light-only hay làm cả dark |
| **D5** | Quota subagent | Tiến độ | Chấp nhận 1 gói/ngày, hoặc bật thêm model dự phòng |

---

## 9. Nhật ký

| Ngày | Gói | Kết quả | Commit |
|---|---|---|---|
| 05/12/2026 | M0 | 3 trang + layout-check pass; sửa `meta.rs` báo pending sai (đang tính cả route đã port) | xem `git log` |
| 05/12/2026 | B0 | `contract.rs` 287/287 route khớp Nest, 0 thừa/0 thiếu; xoá 10 file stub + 8 route AI phantom; test router không panic; 17 test Node + 37 test Rust pass | xem `git log` |
| 05/12/2026 | B1a | Login bcrypt, refresh 7 ngày, forgot/reset/change password, profile, tenant picker, verify API key; `Claims` thêm `schema_name`/`roles`; tenant_scope dùng schema thật; 17 test Node + 44 test Rust pass | xem `git log` |
| 06/12/2026 | Hoàn tất backend | `tenant_crm.rs` (clients, branches, AI models/feedback, ranking thật theo chuyến, routing greedy), `tenant_upload.rs` (CSV đơn hàng + đối soát, Stripe payment-intent REST, Stripe webhook verify HMAC + chống replay 5 phút), `google.rs` (verify ID token qua JWKS, kiểm aud/iss/exp/email_verified), Google login 4 portal + `/auth/refresh-token` cũ. **287/287 route có handler**. | 17 Node + 125 Rust |
| 05/12/2026 | B11b+B12a | `tenant_finance.rs`: COD state machine PENDING→SUBMITTED→RECONCILED→APPROVED, chặn đổi trạng thái đã chốt; chi phí tài xế + quyết định (409 khi đã chốt); SOS ack/resolve đơn điệu; trả hàng vận tải; geofence dùng **polygon PostGIS** (phát hiện controller Nest dùng polygon, không phải lat/lng); GPS batch bỏ điểm mồ côi; delivery complete có optimistic lock + chặn thu COD vượt số phải thu; tra công khai che tên/địa chỉ, không lộ COD/SĐT | 72 test Rust |
| 05/12/2026 | B10a+B10b+B11a | `support.rs` helper dùng chung (tx, meta, ISO); trips: state machine PLANNED→DISPATCHED→IN_PROGRESS→COMPLETED, dispatch kiểm tài xế AVAILABLE/bằng lái/không trùng chuyến và xe AVAILABLE, complete/cancel giải phóng tài xế+xe; shipments/reports/unassigned; driver-app; vehicles CRUD (bỏ status "ACTIVE" sai, dùng AVAILABLE), fuel/maintenance ghi driver_expenses; drivers CRUD | 68 test Rust |
| 05/12/2026 | F0a | `shared/src/mock/{mod,seed,router}.rs`: 21 collection seed, query/lọc/phân trang thuần hàm, dispatch trả đúng envelope Nest, route lạ báo lỗi kèm tên (không trả rỗng); `api.rs` mặc định dùng mock | 41 test shared |
| 05/12/2026 | B9a+B9b | 26 route WMS ops: adjust/receive/transfer/summary/ledger/adjustments/putaway/cycle-counts; equipment/pack-log/shift; tasks; waves generate (greedy FIFO/LIFO/FEFO); products JSON import | 81 test Rust |
| 05/12/2026 | B5 | Đơn hàng: list/detail/tạo/sửa/huỷ, state machine 9 trạng thái không lùi, ghi tracking event mỗi lần đổi, outbox cùng transaction ghi `public.outbox_events`, assign-trip, partial, reschedule, live từ GPS log thật, SLA trả null khi thiếu dữ liệu; trả hàng: tạo/duyệt (kiểm trần số lượng)/từ chối/hẹn lấy/kiểm/hoàn tiền (kiểm trần tiền)/reasons | xem `git log` |
| 05/12/2026 | B4 | Settings JSON merge có kiểm kiểu, feature flag CRUD + bulk upsert + check, audit log lọc theo tenant, dashboard 16 field, báo cáo summary/on-time/costs/fleet, billing plan/invoices/ghi thanh toán; `payment-intent` (Stripe) vẫn 501 | xem `git log` |
| 05/12/2026 | B3 / B7 / B8 | `crud.rs` sinh list/detail/create/update/delete từ whitelist cột; tenant users/roles/branches; products/warehouses/zones/racks/bins/inventory; 0 route khai sai hợp đồng (test chặn); 17 Node + 62 Rust pass | xem `git log` |
| 05/12/2026 | B2a | Login client (portal customer) + super admin (`system_admins`), refresh platform scope riêng, reset/change password admin, profile; chặn leo thang đặc quyền khi refresh token tenant dùng vào route admin; 17 Node + 46 Rust pass | xem `git log` |

### Việc làm ngay sau tài liệu này

1. **B0** — dựng lại khung 287 route đúng method/path, xoá 87 path thừa, test parity 2 chiều.
2. **B1** — auth thật (bcrypt + JWT) để FE có phiên.
3. **F0a/F0b** — mock wasm + auth pages, rồi mở hàng loạt trang.

Chỉ khi **C4** xong mới gửi báo cáo "đã chuyển hết".
