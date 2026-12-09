# AGENTS.md — SmartLogi SaaS

Tài liệu ràng buộc cho mọi agent làm việc trong repo này. Đọc hết trước khi sửa code.

## 1. Môi trường làm việc

- **Local chỉ để viết code.** Không chạy `npm`, `pnpm`, `npx`, `docker`, `docker compose`
  trên máy local (repo không còn `package.json`/lockfile Node).
- **Ngoại lệ cho Rust**: `cargo`, `cargo fmt`, `cargo clippy`, `cargo test`, `cargo check`,
  `trunk build` được phép chạy — chỉ trong `backend/rust-api/**` và `frontend/rust-web/**`.
  Rust là ngôn ngữ biên dịch; phải `cargo check`/`clippy`/`test` xanh trước khi báo xong.
- Ứng dụng chạy bằng Docker Compose trên host; portal là wasm tĩnh do nginx phục vụ, không
  cần Node/Next ở đường chạy. Không giả định có cron/worker nền ngoài tiến trình `rust-api`.
- Script kiểm tra tĩnh (`scripts/rust/*.mjs`, Python) chỉ đọc file `.rs`/`.sql`; thay đổi ở đó
  phải kiểm bằng cách chạy script, không chạy formatter/linter Node. Không thêm thư viện mới.
- Không commit `.env`, token, khoá Google, chuỗi kết nối thật.
- Không xoá file của người khác khi chưa đọc. Không `git checkout`/`reset`/`clean` để dọn
  working tree.

## 2. Kiến trúc hiện tại

```
frontend/rust-web                       Leptos CSR: 4 portal web + app tài xế (PWA)
                                        crates/{tenant,customer,pack,admin,driver}
backend/rust-api                        BACKEND DUY NHẤT — Rust workspace (axum):
                                        API /api/v1 + GPS ingest + webhook + AI + outbox
backend/rust-api/migrations             migration SQL (sqlx) — nguồn chuẩn schema
backend/rust-api/crates/domain           vai trò + quyền (nguồn chuẩn), trạng thái đơn
backend/rust-api/tests                   test RLS đọc/ghi chéo tenant (SQL)
packages/ui-tokens                      token màu/font + preset Tailwind cho rust-web
```

- Backend production là **`backend/rust-api`** (một workspace, nhiều crate), phục vụ trực
  tiếp `/api/v1/*`. Không có gateway Node, không có backend Nest, không tạo lại
  `services/*`/`apps/*`.
- 5 portal trong `frontend/rust-web` là container tĩnh tự đủ: nginx phục vụ wasm + proxy
  `/api/` sang `rust-api:8080`, nên API cùng origin, không CORS.
- Schema DB do `backend/rust-api/migrations` quản lý (sqlx): một schema `public` +
  row-level-security theo `tenant_id`. `db-migrator` chạy chính binary Rust
  (`--migrate`, thêm `--seed` khi `SEED_ON_START=true`). Không có Node/Prisma.
- Hợp đồng API chuẩn là `/api/v1/*`, do **rust-api** phục vụ trực tiếp trên cổng 8082 ra host
  (8080 trong network) và qua nginx của từng portal. Response envelope giữ nguyên
  (`{ data, meta }` cho danh sách; `{ data }` cho một bản ghi; `{ error, message, statusCode }`
  cho lỗi). Mọi thay đổi backend không được buộc sửa UI.

## 3. Frontend Rust (Leptos CSR)

- Nguồn dữ liệu đọc lúc biên dịch: `NEXT_PUBLIC_DATA_SOURCE=api|mock`.
  - `api` (mặc định): gọi `/api/v1` qua chính origin (nginx proxy sang rust-api).
  - `mock`: dữ liệu mô phỏng nhúng trong wasm, cho bản demo tĩnh không backend.
  - Biến được `option_env!` đọc lúc `trunk build`; đổi phải build lại image.
- CSS sinh bằng binary Tailwind tĩnh (`frontend/rust-web/scripts/tailwind.sh`), không dùng
  npm/pnpm. `styles/app.css` được commit; `--check` báo lệch khi thêm class mà quên sinh lại.
- Dùng primitive trong `frontend/rust-web/crates/ui` (port từ thiết kế editorial cũ):
  header trang, metric band, section, nhãn trạng thái, bảng, form, modal, toast, empty note.
  Không tự vẽ lại component đã có trong `crates/ui`.
- Không thêm dependency JS/TS mới. Không import chéo portal; dùng `crates/shared`,
  `crates/shell`, `crates/ui`.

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

- Tỉ lệ **60/30/10**: paper `#f6f9f6` (60%, nền + card) · ink `#0c0f0e` (30%, chữ + CTA +
  nav active) · teal `#3f6f63` (10%, chỉ link/progress/chart/chip). Hairline `#dfe3df`.
- **Top nav ngang ~56px**, không sidebar dọc. Menu giữa; mục đang chọn là **pill đen đặc,
  chữ trắng** — không dùng teal cho active state.
- Một hàng KPI liền mạch (không phải 4 card rời), số 24–28px + nhãn 10px uppercase + sparkline.
- Card phẳng: chỉ hairline, radius 10–12px, **không shadow**. Không gradient, không glass, không
  blur, không parallax, không scroll-reveal, không pill CTA, không icon trang trí, không emoji.
- Trạng thái = chấm + nhãn chữ, hoặc chip nền tint nhạt radius 6px.
- `Cormorant Garamond` chỉ cho page title/wordmark; body `Plus Jakarta Sans`.
- Bảng mật độ cao: header 10–11px uppercase tracking, dòng 12–13px, cao 36–44px, đường kẻ
  hairline, không zebra màu mạnh.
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
  build được.
- Báo cáo cuối: file đã sửa, route đã thêm, lỗi/thiếu/sai sót phát hiện, phần chưa làm được.
  Không đưa ra đề xuất ngoài phạm vi.

## 8. Backend Rust (backend duy nhất)

- Workspace: `backend/rust-api`, crate `api` (axum), `domain`, `dto`, `infra`.
- Mọi route `/api/v1/*` do chính binary phục vụ. `routes/contract.rs` là bảng route sinh từ
  hợp đồng cũ; `routes/meta.rs` báo `implemented`/`pending`. Route chưa port trả 501 sau khi
  kiểm JWT, không phải lỗi runtime.
- Response envelope giữ nguyên như mục 2. Auth: `Authorization: Bearer <jwt>`; tenant cách ly
  bằng RLS + tên schema phải qua `infra::safe_schema_name` trước khi dùng.
- Rate limit và idempotency webhook giữ trong RAM của tiến trình (đúng cho một instance).
  Scale nhiều replica cần store dùng chung — hiện chưa có, ghi rõ nếu đụng tới.
- Phải xanh `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test` trước khi báo xong.
- DDL bảng phụ trợ lớp platform chạy idempotent trong `bootstrap.rs`; bảng nghiệp vụ do
  migration Prisma quản lý, không tạo trực tiếp trong handler.
