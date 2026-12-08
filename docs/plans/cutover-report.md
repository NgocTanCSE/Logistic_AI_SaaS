# Báo cáo cutover SmartLogi sang Rust — C1 → C4

> Ngày đo: 07/12/2026 · Môi trường: staging thật (Docker, Postgres 16, user DB
> `smartlogi_app` không phải superuser nên RLS có hiệu lực đúng như production).

Tài liệu điều kiện nghiệm thu: `tasks/plan-full-cutover.md` §6.
Nhật ký lỗi kỹ thuật: `docs/rust-api-db-verification.md` §7–§9.

---

## 1. Kết luận

| Gói | Điều kiện nghiệm thu | Kết quả | Trạng thái |
|---|---|---|---|
| **C1** | Parity đọc ≥ 99%, 0 sai envelope | **100%** (26.530/26.530 key), 0/65 route lệch | ✅ |
| **C2** | 0 rò tenant, 401/403/429 đúng | **12/12** kiểm đạt | ✅ |
| **C3** | Canary theo tenant + rollback < 5 phút | **4/4** kiểm đạt, rollback **7 s** | ✅ |
| **C4** | p95 ≤ 1,5× Nest, error rate không tăng, soak 7 ngày | p95 **0,27×** Nest, 0 lỗi; harness soak xong | ⏳ chờ chạy đủ 7 ngày |

Điều kiện cutover còn lại **duy nhất** là thời gian soak 7 ngày — không phải
việc kỹ thuật còn thiếu.

---

## 2. Bốn cổng kiểm tự động (đều chạy trên dữ liệu thật)

| Cổng | Lệnh | Kết quả hiện tại |
|---|---|---|
| Parity đọc | `node scripts/rust/parity.mjs` | **100%**, 0/65 route lệch |
| Bảo mật | `node scripts/rust/security.mjs` | **12/12** |
| Canary | `node scripts/rust/canary.mjs` | **4/4**, rollback 7 s |
| Tải | `node scripts/rust/load.mjs` | p95 Rust/Nest **0,27** |
| Soak | `node scripts/rust/soak.mjs` | cơ chế đã chứng minh bắt lỗi thật |
| Đọc toàn bộ | `node scripts/rust/sweep.mjs` | **113/113** route GET, 0 lỗi |
| Ghi toàn bộ | `node scripts/rust/write-sweep.mjs` | **19/19** bước ghi, 0 lỗi |
| Bố cục | `node frontend/rust-web/scripts/layout-gate.mjs` | 5 portal × route × 3 trạng thái |
| Hợp đồng route | `GET /api/v1/meta/routes` | **288/288**, 0 pending, 0 missing, 0 extra |
| Tĩnh SQL | 3 script `sql-*.mjs` | 0 / 0 / 0 |
| Test Rust | `cargo test` | **176 pass** |
| Test frontend | `cargo test --workspace` | **122 pass** |
| Test gateway | `jest` | **22 pass** (3 suite) |

---

## 3. Ba lỗi chặn cutover chỉ phát hiện khi chạy đúng môi trường

Cả ba đều **không thể** thấy bằng test đơn vị hay bằng chạy binary local dưới
quyền `root`. Đây là lý do bắt buộc phải kiểm trên image Docker + user DB thật
trước khi tuyên bố cutover.

### 3.1 Container Rust không bao giờ `healthy` ⇒ gateway không khởi động được

Dockerfile runtime là `debian:bookworm-slim`, **không có `curl` lẫn `wget`**.
Healthcheck của `docker-compose.yml` lại gọi `wget`, nên container chạy đúng,
trả 200 khi gọi từ host, nhưng healthcheck luôn fail. `api-gateway` khai
`depends_on: rust-api: condition: service_healthy` ⇒ **không bao giờ start** ⇒
canary không thể bật ở bất kỳ mức nào.

Sửa: `smartlogi-api --health` tự gọi `/api/v1/health` bằng `std::net` (không
thêm dependency), exit 0 chỉ khi HTTP 200 **và** `database: true`. Healthcheck
đổi sang `["CMD", "smartlogi-api", "--health"]`. Không cài gói nào vào image
(không phình image, không thêm CVE, không cần mạng lúc build).

### 3.2 `/tenant/users` N+1

408 user × 1 query `user_roles` = 408 round-trip DB trong một request. p95 chậm
**2,43×** Nest. Parity không phát hiện vì nội dung vẫn đúng; chỉ `load.mjs` mới
thấy.

Sửa: `user_roles_bulk()` một query cho cả lô (`WHERE ur.user_id = ANY($1)`),
gom theo user. `/tenant/users` từ **483 ms → 43 ms**.

### 3.3 RLS bị bỏ qua trên nhánh platform

`public_tx()` chỉ `begin()` mà không `set_config('app.bypass_rls', 'on')`, trong
khi Nest dùng `runAsPlatform`. Chạy dưới `root` (superuser) thì lỗi bị che; dưới
`smartlogi_app` mọi đếm xuyên tenant trả **0** — `/admin/dashboard/*` toàn số 0.
Đã set cờ transaction-local đúng như Nest.

Lỗi này cũng là lý do C1 trước đó "đạt 100%" một cách giả tạo — đo dưới `root`
thì RLS không chạy nên mọi thứ khớp. Sau khi đổi sang `smartlogi_app`, C1 lộ ra
2 route lệch thật (đã sửa) và **vẫn 100%** sau khi sửa.

---

## 4. Lỗ hổng bảo mật đã đóng

`x-tenant-slug` trước đây bị **bỏ qua im lặng**: gửi token tenant A kèm header
slug tenant B vẫn nhận 200 — dữ liệu trả về đúng của A, nhưng người vận hành
tưởng đã đọc B. Với API đa tenant, im lặng như vậy che mất cấu hình sai và là
bước đệm của leo thang đặc quyền.

Nay `authenticate` trả **403** khi header lệch tenant trong token. Token platform
(super admin) được miễn vì route API key cần `?tenantId=`. Đây là hành vi **chặt
hơn** Nest (Nest trả 200), nên `parity.mjs` không thử trường hợp này — nó nằm
trong `security.mjs`, nơi kiểm *an toàn* chứ không kiểm *khớp*.

---

## 5. Canary và rollback

Gateway chuyển request sang Rust theo **tiền tố** và **phần trăm ổn định theo
tenant** (hash FNV-1a của `tenantSlug + path`), nên một tenant luôn đi cùng một
backend trong suốt phiên — không có chuyện đọc đơn ở Nest rồi xem chi tiết ở
Rust với dữ liệu lệch thời điểm.

`canary.mjs` xác nhận **backend nào thực sự phục vụ** bằng cách so từng key của
response gateway với hai backend gọi trực tiếp, chứ không tin log:

| Mức | Route khớp Nest | Route khớp Rust |
|---|---:|---:|
| canary 0 | 5/5 | 0/5 |
| canary 100 | 0/5 | 5/5 |

Rollback = đặt `RUST_CANARY_PERCENT=0` rồi `up -d api-gateway`: **7 giây**, không
mất request, không cần build lại, không cần revert code.

---

## 6. Hiệu năng

Đo **cùng đường đi** (cả hai qua gateway, cùng concurrency 8, 20 s):

| Backend phía sau | request | lỗi | p50 | p95 | p99 |
|---|---:|---:|---:|---:|---:|
| Nest | 18.115 | 0 | 2,2 ms | 28,8 ms | 106,4 ms |
| Rust | 41.423 | 0 | 2,0 ms | **7,8 ms** | 48,0 ms |

Rust nhanh hơn **2,3×** về thông lượng và **3,7×** về p95.

Đo trực tiếp backend (không qua gateway, 25 s): Rust p95 58 ms vs Nest 103 ms,
11.038 vs 3.527 request.

**Cảnh báo cho production:** `api-gateway` là proxy Node đơn luồng. Ở giới hạn
0,25 CPU nó chỉ đạt ~40 req/s và **trở thành nút cổ chai** — đo qua nó sẽ kết
luận sai là Rust chậm hơn. Staging đặt 1,0 CPU; production cần **≥ 1 CPU hoặc
nhiều replica** để không mất phần thắng của Rust.

---

## 7. Vấn đề đã biết, không chặn cutover

| Vấn đề | Ảnh hưởng | Xử lý đã áp dụng |
|---|---|---|
| `POST /admin/tenants` của core-api ghi role/user tenant mới vào schema `public` (Prisma không khai `multiSchema`) | Tenant mới tạo bằng API không đăng nhập được vào Rust | `auth.rs::effective_schema()` fallback `public` **chỉ khi** schema riêng rỗng, luôn giữ `app.tenant_id`, log `WARN`. Sửa core-api thì xoá nhánh này |
| `/inventory/adjustments`, `/inventory/cycle-counts` luôn 404 ở Nest | Không phải lỗi Rust | `@Get(":id")` của `InventoryController` che route. Harness ghi nhận riêng (`NEST_DEFECTS`), không tính vào % parity |
| 2 route trên trả 200 ở Rust | Khác Nest (404) | Đúng theo hợp đồng route; giữ nguyên |

---

## 8. Soak 7 ngày — việc còn lại

```bash
HOURS=168 WINDOW=300 RPS=10 \
  RUST_URL=http://127.0.0.1:3002 \
  TENANT_SLUG=demo-logistics-vn EMAIL=... PASSWORD=... \
  OUT=/tmp/soak.jsonl \
  node scripts/rust/soak.mjs
```

Cơ chế đã được chứng minh: dừng container Rust giữa lúc soak ⇒ mọi cửa sổ
**100% lỗi** kèm `login: HTTP 502`, exit 1. Bản chạy 3 phút liên tục: 0 lỗi,
p95 29–32 ms. Cần một máy chạy liên tục 7 ngày để nghiệm thu chính thức C4.

Sau 7 ngày, nếu `failures === 0` thì C4 xong và có thể tuyên bố "đã chuyển hết";
lúc đó mới xoá Nest/Go/Worker (hiện **chưa** xoá, vẫn giữ để rollback).


---

## 9. Bố cục — 5 portal × route × 3 trạng thái

`frontend/rust-web/scripts/layout-gate.mjs` (mới) lấy danh sách route từ chính
`app.rs` của từng portal — một nguồn duy nhất, thêm trang là tự động được kiểm —
rồi chạy `layout-check.mjs` cho mỗi route × mỗi trạng thái, ở 4 bề rộng
1440/1024/768/420.

| Portal | Route | Trạng thái | Lần kiểm | Kết quả |
|---|---:|---:|---:|---|
| tenant | 42 | data/empty/error | 126 | PASS |
| admin | 20 | data/empty/error | 60 | PASS |
| customer | 12 | data/empty/error | 36 | PASS |
| driver | 6 | data/empty/error | 18 | PASS |
| pack | 2 | data/empty/error | 6 | PASS |
| **Tổng** | **82** | | **246** | **0 lỗi bố cục** |

### Ba lỗi của chính harness (không phải lỗi UI)

Đáng ghi lại vì cả ba đều *báo động giả* — nếu tin ngay sẽ đi sửa UI không hỏng:

1. **Cổng DevTools hardcode 9336.** Chạy nhiều trang song song thì hai Chrome
   tranh cổng, một tiến trình không kết nối được và **treo vô hạn**. Sửa:
   `CDP_PORT` cấu hình được, gate cấp cổng riêng cho từng job.
2. **Chrome mồ côi.** `chrome.kill()` chỉ giết tiến trình cha; renderer/GPU/
   crashpad ở lại. Sau hàng trăm lần chạy tích thành hàng chục Chrome ăn CPU —
   rồi chính phép đo bố cục fail vì máy quá tải. Sửa: `detached: true` +
   `process.kill(-pid)` để dọn cả process group; thêm timeout cứng cho mỗi lần
   kiểm (treo phải báo lỗi, không im lặng).
3. **Hai selector dò nhầm.**
   - `hasHeader` dựa vào `<header>`: `EditorialPageHeader` cũng render
     `<header>`, nên app tài xế (kiểu app, có tab bar) bị đòi nav desktop. Sửa:
     kiểm `tabBar` trước `hasHeader`, và thêm luật tab bar phải có ≥ 3 mục.
   - KPI band dò `main .grid.grid-cols-2`: khớp nhầm lưới thẻ SOS rồi đòi
     hairline trên ô không phải KPI. Sửa: dò đúng
     `.grid.grid-cols-2.border-t.border-l`.

## 10. Những gì chưa làm / còn nợ

| Việc | Trạng thái | Ghi chú |
|---|---|---|
| Soak 7 ngày | chưa chạy đủ | harness xong, đã chứng minh bắt được sự cố thật |
| `next build` 4 portal Next | **lỗi có sẵn** | react 19.2.3 (workspace) vs 19.0.0 (portal) — lỗi cài `node_modules` cục bộ, không liên quan Rust; build trong Docker dùng pnpm riêng nên không bị |
| Xoá Nest/Go/Worker | **chưa** | cố ý giữ để rollback; chỉ xoá sau khi soak xong |
| core-api `multiSchema` | chưa sửa | ngoài phạm vi (AGENTS §1 cấm sửa `backend/core-api`); Rust có fallback + WARN |

---

## 11. Đợt rà soát chất lượng sau cutover (08/12/2026)

Parity 100% chỉ chứng minh **hai backend trả giống nhau**, không chứng minh
**đúng**. Đợt này rà từng module bằng bốn subagent song song, kiểm chứng từng
phát hiện trên DB thật trước khi sửa.

### Lỗi làm mất dữ liệu (RLS) — nghiêm trọng nhất

`/gps`, `/inbound/webhooks`, `/ai` nằm ở `edge_public_router`, **không** đi qua
middleware `tenant_scope`, nên handler không có `app.tenant_id`. Bảng nghiệp vụ
bật `FORCE ROW LEVEL SECURITY` và role ứng dụng là NOBYPASSRLS, nên mọi truy vấn
trên pool trần trả 0 dòng hoặc lỗi ghi:

| Triệu chứng trước sửa | Sau sửa |
|---|---|
| GPS: `received: 0, skipped: 1`, log không tăng | `received: 1`, log 156 → 157 |
| `last_known_location` cast `::geography` (cột là `geometry`) → mọi điểm bị bỏ | ghi được |
| Webhook: `POST /webhooks` → 404 | 201 |
| Webhook: `GET /webhooks` → `[]` dù vừa tạo | 1 webhook |
| AI: `GET /ai/v1/models` → `[]` dù DB có 3 | 3 model |
| AI: `POST /ai/v1/feedback` → 500 violates RLS | 201 |

Toàn bộ test trước đó chạy dưới user `root` (superuser bỏ qua RLS) nên không
lộ — đây là bài học: **phải chạy cổng kiểm bằng đúng role production**.

### Lỗi nghiệp vụ (Nest cũng sai, parity không thấy)

| Lỗi | Hệ quả | Đo trước → sau |
|---|---|---|
| `activeVehicles` lọc `status='ACTIVE'` | Dashboard "0/150 xe hoạt động" | 0 → 150, fleet 0% → 100% |
| `SCHEDULED` không dispatch được | 9 chuyến trong DB kẹt | 400 → 200, DISPATCHED |
| Hoá đơn trả góp (2 chỗ: client + tenant billing) | Trả 3×1/3 vẫn PENDING, công nợ sai | cộng dồn |
| `codPending` cộng tiền **đã nộp** | Tài xế giữ 11.087.028 ₫ vẫn báo 0 | 0 → 11.087.028 |
| `cod_submit` không nhận `submittedAmount` | `amount_remitted` luôn 0, không đối soát được | ghi thật + variance |
| `mobile_wallet` cộng mọi trạng thái | Phiếu REJECTED vẫn "đã nộp" ⇒ thoát nợ sai | chỉ APPROVED/SETTLED |
| `complete_return` không cộng `returned_quantity` | Trả 3/5 sản phẩm, dòng hàng vẫn 0 | cộng dồn + event |
| `complete_return` chỉ nhận PICKED_UP | Phiếu INSPECTED không bao giờ đóng được | nhận cả INSPECTED |
| `inspect` bỏ sót `RECEIVED` | Phiếu RECEIVED kẹt | nhận thêm |
| `DISPUTED` thiếu trong state machine | Phiếu nộp lệch kẹt vĩnh viễn | thêm trạng thái + cạnh |
| `update_driver` `RETURNING` sai khoá | UPDATE xong vẫn 500 | join đúng |
| `payment-intent` hardcode `"usd"` | 1.250.000 ₫ → **1.250.000 USD** | tz/currency từ settings |
| KPI "hôm nay" cắt ngày theo UTC | Sai 7 tiếng mỗi sáng | neo tz tenant |
| `report/on-time` đếm trùng, nuốt đơn | Tổng > số đơn, đơn không xe mất tích | LEFT JOIN + gom theo đơn |
| `?groupBy=`/`?actorEmail=` rơi mất | Mọi báo cáo theo xe trả nhóm kho | nhận camelCase |
| `upload_pod` 500 sau khi đẩy S3 | File trên S3, DB không ghi | transaction mới |
| `apply_routing_job` cast text→geometry | 500 hoặc luôn "thiếu toạ độ" | lấy `orders.lat/lng` |

### Lỗi tài nguyên / đường biên

Webhook đọc body upstream không giới hạn (OOM) → stream 64KB · routing matrix
n² không trần (60k điểm ≈ 28 GB) → chặn 500 · body limit 2MB của axum chặn upload
10MB → 12MB · xlsx zip-bomb → chặn 200k ô · reconcile không trần dòng → 5.000 ·
UDP spawn vô hạn → channel 4096 + 4 worker · POD giữ connection DB khi chờ S3 →
nhả transaction · `/webhooks` decode `events` sai kiểu (`text` ≠ `text[]`) ·
parse tiền `1.250.000`→0 và `1500.50`→`150050` → gom `parse_money()` ·
idempotency check-then-act → `reserve()` nguyên tử · GPS speed âm → chặn ·
vị trí offline lùi thời gian → điều kiện timestamp.

### Cổng kiểm

`184 → 210+ test Rust`, parity 100% (25.237 key, 0/65 lệch), 113/113 route GET,
19/19 bước ghi, security 12/12, fmt/clippy sạch, 3 guardrail SQL 0 lỗi.

**Điều kiện cutover còn lại vẫn chỉ là soak 7 ngày** — không còn việc kỹ thuật.

## 12. Chốt backend mặc định + hai lỗi chặn người dùng kiểm thử (08/12/2026)

### Vì sao vẫn tưởng "Rust chưa phải backend chính"

Ba nguyên nhân xếp chồng, không phải một:

1. `docker-compose.yml` để `RUST_PREFIXES=${RUST_PREFIXES:-}` và
   `RUST_CANARY_PERCENT=${RUST_CANARY_PERCENT:-0}`. Dựng lại môi trường mà
   không export biến ⇒ gateway đẩy **0%** sang Rust, mọi request về Nest, dù
   Rust đã phủ 100% route.
2. `AGENTS.md` và báo cáo cũ mô tả `backend/core-api` là backend chính; Rust
   chỉ là "bản thay thế". Người đọc tài liệu kết luận đúng theo tài liệu.
3. Image `frontend/rust-web` dựng từ `dist` nhưng Dockerfile/build.sh **không**
   truyền `NEXT_PUBLIC_DATA_SOURCE`, nên wasm rơi về nhánh mock: giao diện chạy
   bằng dữ liệu mô phỏng, không gọi Rust. Nhìn bên ngoài giống "Rust không có
   dữ liệu thật".

### Đã sửa

- Compose (cả `docker-compose.yml` và `docker-compose.staging.yml`): mặc định
  `RUST_PREFIXES=/api/v1`, `RUST_CANARY_PERCENT=100`; `core-api` được ghi rõ là
  **legacy/rollback-only**.
- `AGENTS.md` §2, §8, bảng phân làn: `backend/rust-api` là backend chính; Nest
  chỉ còn để đối chiếu/rollback, không thêm feature.
- `frontend/rust-web/Dockerfile` + `build.sh`: nhận `NEXT_PUBLIC_DATA_SOURCE`
  (mặc định `api`, override `mock`); 5 service wasm trong compose truyền cờ này.
- `crates/tenant/src/pages/login.rs`: slug hợp lệ nhận cả `-` (slug thật là
  `demo-logistics-vn`); trước đó validate chỉ cho `_` nên **không thể đăng nhập
  tenant thật** qua giao diện, và ô slug mặc định là slug mock.

### Bằng chứng sau sửa

| Kiểm | Kết quả |
|---|---|
| `GET :3001/api/v1/health` (gateway) | `service: smartlogi-rust-api` |
| `GET :4202/api/v1/health` (portal → nginx proxy) | `service: smartlogi-rust-api` |
| `POST :4202/api/v1/tenant/auth/login` + slug thật | 200, token 1.264 ký tự |
| `GET /tenant/dashboard/stats` | `activeVehicles 150`, `fleetUtilization 100` (binary cũ: 0) |
| `GET /orders` bằng token qua portal | 200, dữ liệu DB thật |
| Parity đọc | 100% — 76.717 key, 0/79 route lệch |
| Test | Rust 211 pass, frontend 122 pass (70 chạy trong workspace wasm), sweep 113/113, write-sweep 19/19 |

### Trạng thái soak

Log soak hiện có: **2026-12-07T18:01Z → 2026-12-08T15:22Z** (~21 h, 250 event,
0 lỗi). Còn thiếu ~6 ngày; mốc đủ 7 ngày là **2026-12-14T18:01Z**. Chỉ sau mốc
đó mới xoá `backend/core-api`.

### 12.1. Bỏ hẳn gateway khỏi đường chạy (09/12/2026)

Yêu cầu "chuyển đổi tất cả, không cầu nối/cộng sinh" được thực hiện bằng cấu hình,
không phải bằng tuyên bố:

- `core-api`, `api-gateway`, 4 portal Next và `portals-proxy` được đưa vào compose
  profile **`legacy`**; `docker compose up` mặc định **không dựng** chúng.
- Stack mặc định còn: `postgres`, `redis`, `kafka`, `s3`, `rust-api`, `tenant-web`,
  `admin-web`, `customer-web`, `pack-web`, `driver-app`.
- Container `slgtest-core-api-1` và `slgtest-api-gateway-1` đã dừng/xoá khỏi môi trường
  staging. Không còn process Nest nào phục vụ request.
- 5 portal wasm proxy `/api/` trực tiếp sang `rust-api:8080`; đăng nhập thật qua cả 4
  portal (tenant/customer/pack/driver) đều 200 sau khi bỏ gateway.
- `docker-compose.yml` gắn `image: slgtest-web-<portal>:latest` cho 5 portal để
  `up -d --no-build` không đòi toolchain Rust.

Rollback (nếu soak phát hiện lỗi): `docker compose --profile legacy up -d` — vẫn giữ
được nhưng **không còn là đường chạy mặc định**.
