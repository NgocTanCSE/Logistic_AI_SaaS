# AGENTS.md — SmartLogi SaaS

Tài liệu ràng buộc cho mọi agent làm việc trong repo này. Đọc hết trước khi sửa code.

## 1. Môi trường làm việc

- **Local chỉ để viết code.** Không chạy `npm`, `pnpm`, `npx`, `docker`, `docker compose`,
  `next dev`, `next build`, `prisma`, `go` trên máy local.
- **Ngoại lệ cho Rust** (bổ sung khi chuyển sang Rust): `cargo`, `cargo fmt`, `cargo clippy`,
  `cargo test`, `cargo check`, `trunk build` được phép chạy — chỉ trong `backend/rust-api/**`
  và `frontend/rust-web/**`. Lý do lệnh cấm cũ ("không có toolchain, không kiểm chứng được")
  không còn đúng: `cargo 1.100` và `trunk 0.22.2` đã cài và build thật thành công. Rust là
  ngôn ngữ biên dịch; viết 287 route mà không được `cargo check` là bảo đảm thất bại.
- **Ứng dụng chỉ chạy trên host free plan** (Vercel Hobby cho frontend). Mọi thay đổi phải
  build được ở đó, không được giả định có server riêng, cron, worker nền hay database local.
- Với phần chưa có toolchain (Next/Go), mọi thay đổi phải **kiểm tra tĩnh**: đọc lại
  import/export, kiểu dữ liệu, đường dẫn route, props component, cú pháp JSX. Không dùng
  thư viện mới.
- Không commit `.env`, token, khoá Google, chuỗi kết nối thật.
- Không xoá file của người khác khi chưa đọc. Không `git checkout`/`reset`/`clean` để dọn
  working tree.

## 2. Kiến trúc hiện tại

```
frontend/feature-test/admin-portal      Admin Portal (Next 15) — site deploy chính
frontend/reporting/tenant-portal        Tenant Portal (Next 15) — back-office vận hành
frontend/reporting/customer-portal      Customer Portal (Next 15) — B2B self-service
frontend/reporting/pack-station-web     Pack Station (Next 15) — trạm đóng gói
frontend/rust-web                       Lepton CSR: 4 portal web + app tài xế (PWA) thay bản Next/RN
                                        (app tài xế cũ Expo/RN đã xoá, xem frontend/rust-web/crates/driver)
backend/rust-api                        BACKEND CHÍNH — Rust workspace: API /api/v1 + GPS + webhook
                                        + AI + outbox (axum; workers/ai-worker đã xoá, nằm trong đây)
backend/core-api                        LEGACY / ROLLBACK ONLY — NestJS, giữ tạm để đối chiếu parity
                                        và rollback (`RUST_CANARY_PERCENT=0`); xoá sau khi hết soak
packages/ui-tokens                      token màu/font duy nhất
packages/ui-kit                         shell + editorial primitives
packages/ui-components                  bảng, form, modal, toast, trạng thái dữ liệu
packages/wms-engine                     FIFO / LIFO / FEFO, putaway, wave
```

- Backend production là **`backend/rust-api`** (một workspace, nhiều crate), phục vụ trực tiếp
  `/api/v1/*` qua chính nó — không qua gateway Node. 4 portal Rust (`frontend/rust-web`) tự
  proxy `/api/` sang `rust-api`. Không tạo lại `services/*` hay `apps/*`.
- `api-gateway` (Nest) và 4 portal Next nằm trong compose profile **`legacy`**, không dựng
  theo mặc định. `backend/core-api` (Nest) chỉ còn vai trò **legacy/rollback**: baseline parity
  và đường lùi tạm thời. Mọi tính năng mới viết bằng Rust, không thêm vào Nest.
- Hợp đồng API chuẩn là `/api/v1/*`, hiện do **rust-api** phục vụ trực tiếp trên cổng 8082
  (và qua nginx của từng portal). Mọi mock phải phản chiếu đúng hợp đồng này; đổi backend
  không được buộc sửa UI.

## 3. Frontend-first, mock là mặc định

- Biến môi trường: `NEXT_PUBLIC_DATA_SOURCE=mock|api`.
  - `mock` (mặc định khi không set): dùng lớp mock trong `src/lib/mock/`, không gọi mạng.
  - `api`: dùng adapter REST trỏ `/api/v1`, dành cho lúc backend thật chạy.
- Mọi truy cập dữ liệu của page/component đi qua `@/lib/data`, **không** gọi `api.get`
  trực tiếp trong page mới. Không import fixture rải rác trong component.
- Dữ liệu mock nằm trong `src/lib/mock/` của từng portal. Không tạo package workspace mới
  (lockfile không được regenerate trên host).
- Mock phải có: dữ liệu Việt Nam thực tế, thao tác ghi hoạt động, lưu `localStorage`, hàm
  `reset()` để trả về seed, độ trễ giả lập, trạng thái lỗi/rỗng có thể bật để kiểm tra UI.
- Không thêm dependency mới. Dùng `swr`, `axios`, `date-fns`, `recharts`, `@hello-pangea/dnd`,
  `react-dropzone` đã có trong portal tương ứng.

## 4. Hợp đồng dữ liệu

- Kiểu dữ liệu domain khai báo một lần trong `src/lib/mock/types.ts` của mỗi portal.
- Tiền tệ: `number` VND, hiển thị `1.234.567 ₫`; ngày lưu ISO 8601, hiển thị
  `dd/MM/yyyy HH:mm`; số liệu dùng `tabular-nums`.
- Mã nghiệp vụ theo mẫu đang dùng: `SLG-YYYYMMDD-XXXXXX` (đơn), `TRP-xxxx` (chuyến),
  `WAV-xxxx` (wave), `RET-xxxx` (trả hàng), `COD-xxxx` (quyết toán), `SOS-xxxx`.
- Trạng thái đơn: `NEW | UNASSIGNED | PENDING_PICKUP | PICKING | PACKED | IN_TRANSIT |
  OUT_FOR_DELIVERY | DELIVERED | FAILED | RETURN_REQUESTED | RETURNED | CANCELLED`.
- Trạng thái chuyến: `PLANNED | DISPATCHED | IN_PROGRESS | COMPLETED | CANCELLED`.
- Mọi danh sách trả về mảng đã sắp xếp mới nhất trước; lọc/phân trang xử lý ở tầng data.

## 5. Ngôn ngữ thị giác (bắt buộc)

Nguồn chuẩn: `tasks/design-language.md` (màu lấy mẫu pixel từ ảnh tham chiếu), kèm
`docs/plans/ui-consistency.md`.

- Tỉ lệ **60/30/10**: paper `#f6f9f6` (60%, nền + card) · ink `#0c0f0e` (30%, chữ + CTA +
  nav active) · teal `#3f6f63` (10%, chỉ link/progress/chart/chip). Hairline `#dfe3df`.
- **Top nav ngang ~56px**, không sidebar dọc. Menu giữa; mục đang chọn là **pill đen đặc,
  chữ trắng** — không dùng teal cho active state.
- Một hàng KPI liền mạch (không phải 4 card rời), số 24–28px + nhãn 10px uppercase + sparkline.
- Card phẳng: chỉ hairline, radius 10–12px, **không shadow**. Không gradient, không glass, không
  blur, không parallax, không scroll-reveal, không pill CTA, không icon trang trí, không emoji.
- Trạng thái = chấm + nhãn chữ, hoặc chip nền tint nhạt radius 6px.
- `Cormorant Garamond` chỉ cho page title/wordmark; body `Plus Jakarta Sans`.
- Ưu tiên `EditorialPageHeader`, `MetricBand`, `EditorialSection`, `StatusLabel`, `EmptyNote`
  từ `ui-kit`. Form/bảng dùng `ui-components` (`Table`, `Modal`, `Input`, `Select`, `Button`,
  `TableState`, `Pagination`, `ToastHost`).
- Không double padding: `AppShell` đã có padding, page không thêm `p-8 max-w-7xl mx-auto`.
- Bảng mật độ cao: header 10–11px uppercase tracking, dòng 12–13px, cao 36–44px, đường kẻ
  hairline, không zebra màu mạnh.
- Copy UI tiếng Việt, không viết hoa toàn bộ câu, không dùng từ marketing.

## 6. Phân vùng sở hữu (tránh xung đột khi chạy song song)

| Làn | Vai | Được sửa | Không được sửa |
|---|---|---|---|
| A0 | Nền tảng (đã xong, đóng băng) | — | `frontend/reporting/tenant-portal/src/lib/**` — mọi sửa đổi |
| A1 | WMS & đơn hàng | `tenant-portal/src/app/orders/**`, `app/inventory/**`, `app/wms/**` | `src/lib/**`, `app/logistics/**`, `app/finance/**`, `app/admin/**`, `app/roles/**`, `app/users/**`, `app/settings/**`, `app/warehouses/**`, `app/profile/**` |
| A2 | TMS & đội xe | `tenant-portal/src/app/logistics/**`, `app/drivers/**`, `app/warehouses/**` | `src/lib/**`, `app/orders/**`, `app/inventory/**`, `app/wms/**`, `app/finance/**`, `app/admin/**`, `app/profile/**` |
| A3 | Tài chính & quản trị tenant | `tenant-portal/src/app/finance/**`, `app/admin/**`, `app/roles/**`, `app/users/**`, `app/settings/**`, `app/branches/**`, `app/profile/**` | `src/lib/**`, `app/logistics/**`, `app/orders/**`, `app/inventory/**`, `app/wms/**`, `app/warehouses/**` |
| A4 | Admin portal | toàn bộ `frontend/feature-test/admin-portal/**` | các portal khác, `packages/**` |
| A5 | Customer + Pack Station | `frontend/reporting/customer-portal/**`, `frontend/reporting/pack-station-web/**` | tenant/admin portal, `packages/**`, lockfile |
| A6 | Rust (backend chính) | `backend/rust-api/**`, `frontend/rust-web/**` | frontend Next, `backend/core-api/**` |

- Chỉ A0 sửa `src/lib/**` tenant portal. Lập bản đồ mà không sửa.
- A1–A3 không sửa `src/lib/**` của tenant portal. Làn nào cần thêm hàm/kiểu mới thì báo
  lỗi cụ thể (tên hàm + file + lý do) vào báo cáo, A0 sẽ bổ sung sau.
- Không sửa `packages/ui-kit`, `packages/ui-components`, `packages/ui-tokens`,
  `packages/map-components` trong đợt song song này.
- A4 sửa `store.ts` admin portal riêng, A5 tạo `mock/` riêng cho customer và pack station.
- A6 sửa `backend/rust-api/**`. Không xoá `backend/core-api`.
- Không sửa `pnpm-lock.yaml`, `package.json` workspace, `docker-compose.yml`.

## 7. Chuẩn hoàn thành

Một task chỉ được coi là xong khi:

- Không còn `TODO`, `FIXME`, `placeholder`, nút bấm rỗng, `alert()` giả, `console.log` sót.
- Mọi bảng có đủ 4 trạng thái: loading, rỗng, lỗi, có dữ liệu.
- Mọi hành động ghi (tạo, sửa, duyệt, huỷ, đối soát) cập nhật mock và phản ánh lại UI.
- Không import chéo giữa các portal, không import file không tồn tại, không dùng component
  chưa được export.
- Route mới phải thêm mục điều hướng tương ứng trong `Sidebar` của portal đó (chỉ khi được
  phép sửa file đó — nếu không, ghi rõ route cần thêm trong báo cáo cuối).
- Báo cáo cuối: file đã sửa, route đã thêm, lỗi/thiếu/sai sót phát hiện, phần chưa làm được.
  Không đưa ra đề xuất ngoài phạm vi.

## 8. Backend Rust (backend chính)

- Workspace: `backend/rust-api`, crate `api` (axum), `domain`, `infra`.
- Route phải trùng `/api/v1/*` với core-api; response envelope giữ nguyên
  (`{ data, meta }` cho danh sách).
- Được chạy `cargo check`, `cargo clippy -- -D warnings`, `cargo test`, `cargo fmt`, `trunk build`
  trong `backend/rust-api/**` và `frontend/rust-web/**` (xem §1). Phải xanh trước khi báo xong.
- Hành vi phải khớp Nest (đây là điều kiện thay thế): khi lệch, sửa Rust theo Nest, ghi rõ
  trong báo cáo. Chỉ sửa Nest nếu lỗi đó cũng ảnh hưởng đường rollback.
- `backend/core-api` là legacy/rollback-only: không thêm feature mới, không refactor.
  Chỉ xoá khi soak 7 ngày đạt và có xác nhận của người dùng.
