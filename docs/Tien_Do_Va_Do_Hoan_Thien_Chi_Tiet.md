# Báo Cáo Tiến Độ & Giới Hạn Thực Tế Mã Nguồn SmartLogi AI SaaS

> **Dự án**: Nền tảng Quản lý Kho bãi & Điều vận Đa Khách thuê (SmartLogi AI SaaS WMS/TMS)
> **Căn cứ đánh giá**: đọc trực tiếp mã nguồn `backend/`, `frontend/`, `api/`,
> `workers/`, `packages/`, tài liệu `docs/`
> **Cập nhật ngày**: 06/09/2026

Không có số liệu coverage hay benchmark hiệu năng trong repo. Các nhãn trạng thái dưới
đây là đánh giá định tính theo khối lượng mã đã có, không phải kết quả đo.

---

## 1. Bảng Tổng Hợp Theo Tầng

| Tầng Kỹ Thuật | Trạng Thái | Chi Tiết Thực Trạng Mã Nguồn |
|---|:---:|---|
| **Core API (NestJS monolith)** | Chạy được | Một app `core-api` (:8081, prefix `api/v1`), module iam/wms/orders/logistics/customer/notification. Không phải microservice. |
| **API Gateway (NestJS)** | Chạy được | Proxy longest-prefix theo ranh giới segment, verify JWT ở edge, rate limit Redis (fallback in-memory), circuit breaker. Không phải Kong. `ROUTE_RULES` phủ mọi prefix `@Controller` của core-api, gồm cả `/return-requests` và `/return-reasons` (RMA khai báo bằng `@Controller()` rỗng). |
| **WMS** | Phần lớn xong | Bin/zone, nhập kho, putaway, wave, task, kiểm kê, điều chỉnh tồn, optimistic lock bằng cột `version`. |
| **TMS** | Phần lớn xong | Chuyến, điểm dừng, đội xe, tài xế, geofence, GPS batch, COD, chi phí, báo cáo. |
| **Nạp toạ độ GPS (Go)** | Chạy được, nhỏ | `gps-ingestion-service`: UDP `:8091` + health `:8090`, chỉ `pgx` + PostGIS. Không có Redis/Kafka, không có benchmark kết nối. |
| **VRP** | Heuristic, có giới hạn | Heuristic JS trong `workers/ai-worker/src/lib/vrp.ts`: nearest-neighbour + capacity insertion + 2-opt, khoảng cách `haversine × 1.41`, **không có time window**. Không có OR-Tools/OSRM. |
| **Dự báo / AI** | Phụ thuộc LLM | Gọi LLM qua Workers AI (`AI` binding); nếu thiếu thì thử OpenAI (`OPENAI_API_KEY`), cuối cùng dùng fallback tất định. Không có model ML tự huấn luyện. |
| **Giao diện (4 portal + 1 app)** | Chạy được với mock | 4 portal Next.js + driver app Expo. Các portal có `src/lib/data.ts` đọc `NEXT_PUBLIC_DATA_SOURCE` (mặc định `mock`); admin portal dùng `local-store.ts` riêng. Chế độ `api` cần build lại vì biến nhúng lúc build. |
| **CSDL & đa khách thuê** | Chạy được | Prisma schema + migration; schema-per-tenant (`search_path`) và RLS (`app.tenant_id`). Role app là NOSUPERUSER/NOBYPASSRLS. |
| **Sự kiện / tích hợp** | Một phần | Outbox + dispatcher; Kafka producer tuỳ chọn (`KAFKA_BROKERS`, nếu trống thì event được giữ và retry); webhook-service (Go, Redis retry). Email/SMS/push mặc định provider `console`. |
| **rust-api (thay thế)** | Mới port một phần | Workspace axum; hầu hết handler trả `501 not_implemented`. |

---

## 2. Ma Trận Tiến Độ Theo Chức Năng

| STT | Chức Năng | Trạng Thái | Đã Có | Giới Hạn / Còn Thiếu |
|:---:|---|:---:|---|---|
| **1** | **Đa khách thuê** | Chạy được | `search_path` theo tenant, GUC `app.tenant_id`, RLS policy, unique theo tenant. `POST /api/v1/admin/tenants` sinh schema qua `SchemaProvisioner` trong cùng transaction (DDL + role mặc định). | Admin Portal hiện chỉ có màn danh sách/chi tiết tenant, chưa có form gọi endpoint tạo. Chưa có script tách rời/backfill cho tenant cũ; nếu transaction fail giữa đường phải xoá schema thủ công. |
| **2** | **Vị trí ô kệ & tồn kho** | Chạy được | Zone/Bin, putaway, lot, FEFO, khoá tồn, ledger movement. | Chưa có heatmap tần suất lấy hàng. |
| **3** | **Wave picking** | Chạy được | Gom đơn theo tiêu chí, sinh `Task` với `taskType = 'PICK'` (không có model `PickingTask`), xác nhận pick. | Lộ trình nhặt hàng chưa tối ưu theo sơ đồ kho. |
| **4** | **Cân điện tử Web Serial** | Một phần | Đọc luồng RS-232 qua `navigator.serial`, giải mã trọng lượng ra gram và chỉ hiển thị. So khớp dung sai chỉ có trong lớp mock. | core-api chỉ ghi `PackStationLog`, không đối chiếu trọng lượng nên không tự chuyển đơn sang `PACKED`. Chỉ chạy trên Chromium có Web Serial; chưa hỗ trợ giao thức riêng của Ohaus/Mettler Toledo. |
| **5** | **Xếp tuyến giao hàng** | Heuristic, không tối ưu | nearest-neighbour + capacity insertion + 2-opt; áp kết quả vào Trip. | Không có time window, không có ma trận đường thật, không tối ưu toàn cục; capacity theo `demand`, không theo kg/m³. |
| **6** | **Theo dõi GPS** | Chạy được | UDP ingestion ghi PostGIS, API đọc track, bản đồ Leaflet. | Chưa có cảnh báo lệch hành lang tuyến. |
| **7** | **Đổi trả (RMA)** | Chạy được | Tạo yêu cầu, approve/reject, pickup, inspect, refund. | Chưa tự động hoàn tiền qua ví điện tử. |
| **8** | **Đối soát COD & chi phí** | Chạy được | Ghi COD, kê khai chi phí có ảnh, chốt sổ. | Chưa sinh VietQR động. |
| **9** | **Kiểm kê** | Chạy được | Phiếu kiểm kê theo bin, nhập số đếm, tính chênh lệch. | Chưa có luồng trình ký duyệt điều chỉnh tồn. |
| **10**| **SOS tài xế** | Chạy được (một phần) | Tài xế tạo `SosAlert` (`status` mặc định `OPEN`); portal đọc danh sách qua `GET /api/v1/logistics/sos`. | Không có WebSocket/outbox push tức thời — portal phải polling; chưa tự động gọi hotline, chưa có mức ưu tiên `CRITICAL`. |

---

## 3. Chi Tiết Từng Tầng

### 3.1. Backend
- **Ưu điểm**: một monolith dễ chạy, module hoá rõ; transaction mang tenant context
  (schema + RLS) cho mọi truy vấn qua `PrismaService`; optimistic lock ở nghiệp vụ
  trừ tồn kho; outbox cho sự kiện.
- **Giới hạn**:
  - Cách ly tenant chỉ đúng khi truy vấn đi qua `PrismaService` với context. Truy vấn
    thô trên connection khác sẽ không được RLS bảo vệ.
  - Kafka chỉ là producer tuỳ chọn (`KAFKA_BROKERS`). Không có consumer/event
    mesh đầy đủ; luồng chính vẫn là outbox + HTTP webhook.
  - Chưa có benchmark tải; không có số liệu p95/p99.

### 3.2. Giao diện (4 portal + 1 app)
- **Ưu điểm**: tenant/customer/pack-station có lớp mock đầy đủ (seed tiếng Việt, ghi
  localStorage, reset, giả lập lỗi) nên demo chạy không cần backend; admin portal dùng
  `local-store.ts` riêng.
- **Giới hạn**:
  - Dữ liệu mặc định là mock; chế độ `api` phụ thuộc backend thật và phải build lại
    image vì `NEXT_PUBLIC_*` nhúng lúc build.
  - Driver app là Expo/React Native; đồng bộ offline dùng `src/lib/offline-utils`
    (hàng đợi trong AsyncStorage), không phải Service Worker.

---

## 4. Rủi Ro Kỹ Thuật & Cách Đang Xử Lý

1. **Rò rỉ dữ liệu giữa tenant**: dùng schema-per-tenant + RLS, role app
   `NOBYPASSRLS`. Rủi ro còn lại: truy vấn thô ngoài `PrismaService`.
2. **Tải ghi GPS**: ingestion ghi trực tiếp PostgreSQL/PostGIS, không đệm Redis.
   Với tần suất cao cần batch hoặc partition bảng `GpsTrackingLog` (chưa làm).
3. **Mất kết nối cân điện tử**: hook Web Serial cần tự kết nối lại; trình duyệt
   không hỗ trợ thì phải nhập tay.
4. **Mật khẩu seed**: seed không còn mật khẩu hardcode. Production bắt buộc đặt
   `SEED_SUPER_ADMIN_PASSWORD` / `SEED_TENANT_PASSWORD`; dev sinh mật khẩu tạm và
   in ra log. Seed mặc định tắt (`SEED_ON_START=false`).

---

## 5. Việc Tiếp Theo (trong phạm vi đã có)

- [ ] Port thêm route từ `core-api` sang `backend/rust-api` (hiện đa số trả 501).
- [ ] Bổ sung ràng buộc khung giờ cho VRP nếu nghiệp vụ cần.
- [ ] Batch/partition ghi GPS để giảm tải PostgreSQL.
- [ ] Thêm test cho gateway route table và luồng ghi chính của core-api.
