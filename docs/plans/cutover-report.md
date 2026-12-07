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
