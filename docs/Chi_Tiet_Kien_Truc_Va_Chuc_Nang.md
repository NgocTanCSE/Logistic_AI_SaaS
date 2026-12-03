# Bóc Tách Chi Tiết Kiến Trúc 4 Tầng (BE, FE, API, Data) & Danh Mục Chức Năng Hệ Thống SmartLogi AI SaaS

> **Dự án**: Nền tảng Quản lý Kho bãi & Điều vận Thông minh Đa Khách thuê (SmartLogi AI SaaS WMS/TMS)  
> **Kiến trúc**: NestJS modular monolith (`backend/core-api`) + Multi-Tenancy (schema + RLS) + Go Ingestion + VRP heuristic JS (không có time window)  
> **Cập nhật ngày**: 06/09/2026

---

## MỤC LỤC
1. [Tổng Quan Kiến Trúc Kỹ Thuật Hệ Thống](#1-tổng-quan-kiến-trúc-kỹ-thuật-hệ-thống)
2. [Bóc Tách Tầng Backend (BE Layer)](#2-bóc-tách-tầng-backend-be-layer)
3. [Bóc Tách Tầng Frontend & Thiết Bị (FE Layer)](#3-bóc-tách-tầng-frontend--thiết-bị-fe-layer)
4. [Bóc Tách Tầng Giao Tiếp API & Sự Kiện Bất Đồng Bộ (API Layer)](#4-bóc-tách-tầng-giao-tiếp-api--sự-kiện-bất-đồng-bộ-api-layer)
5. [Bóc Tách Tầng Dữ Liệu & Multi-Tenancy (Data Layer)](#5-bóc-tách-tầng-dữ-liệu--multi-tenancy-data-layer)
6. [Đặc Tả Chi Tiết Từng Chức Năng Nghiệp Vụ](#6-đặc-tả-chi-tiết-từng-chức-năng-nghiệp-vụ)

---

## 1. Tổng Quan Kiến Trúc Kỹ Thuật Hệ Thống

SmartLogi AI SaaS là nền tảng quản lý chuỗi cung ứng khép kín tích hợp Quản trị Kho hàng (WMS - Warehouse Management System) và Quản trị Điều vận Vận tải (TMS - Transportation Management System):

```
[Khách hàng / Quản lý Kho / Điều phối viên / Tài xế]
                         │
                         ▼
        [Lớp Giao Diện Đa Cổng (4 Next.js portal + 1 Expo app)]
(Admin Portal, Tenant Portal, Customer Portal, Pack Station Web, Driver App)
                         │
                         ▼
              [api-gateway — NestJS (:3000)]
      (verify JWT ở edge, rate limit, proxy longest-prefix)
                         │
                         ▼
      [core-api — NestJS modular monolith (:8081)]
      (iam, wms, orders, logistics, customer, notification)
                         │
     ┌───────────────────┼───────────────────┐
     ▼                   ▼                   ▼
[gps-ingestion]     [webhook-service]    [ai-worker]
 (Go, UDP :8091)      (Go, :8092)      (Cloudflare Worker:
       │                   │            VRP heuristic + LLM)
       └─────────┬─────────┘
                 ▼
   [PostgreSQL + PostGIS — schema-per-tenant + RLS]
   [Redis (rate limit, webhook queue)]  [S3/LocalStack: ảnh ePOD]
```

Không có Kong, không có OR-Tools/OSRM, không có service Python. `backend/rust-api`
(axum) đang được port dần và hiện trả `501` ở hầu hết route.

---

## 2. Bóc Tách Tầng Backend (BE Layer)

### 2.1. Ngăn Xếp Công Nghệ (Polyglot)

- **Dịch vụ Lõi Nghiệp vụ**: Node.js 20 LTS, NestJS, TypeScript. Một ứng dụng duy
  nhất `backend/core-api`, chia module trong nội bộ (`iam`, `wms`, `orders`,
  `logistics`, `customer`, `notification`), global prefix `api/v1`.
- **Dịch vụ Nạp Tọa độ**: Go 1.21 (`backend/gps-ingestion-service`), chỉ dùng
  `pgx/v5` + PostgreSQL/PostGIS, nhận bản tin qua UDP `:8091` và expose health
  `:8090`. Không có Redis, không có Kafka.
- **Phát webhook**: Go 1.21 (`backend/webhook-service`, `:8092`), dùng Redis cho
  retry/queue.
- **Động cơ AI**: Cloudflare Worker (`workers/ai-worker`, Hono). VRP là heuristic
  JS (nearest-neighbour + capacity insertion + 2-opt, khoảng cách haversine × 1.41,
  **không có ràng buộc khung giờ**). Dự báo gọi LLM qua Workers AI (`AI` binding),
  fallback OpenAI nếu có `OPENAI_API_KEY`, cuối cùng là hàm tất định. Không có model
  ML tự huấn luyện.
- **Bộ đệm**: Redis 7 dùng cho rate limit ở gateway và hàng đợi webhook. Không dùng
  Redis GEO cho lộ trình.
- **Định vị địa chỉ**: `GeocodingService` gọi Nominatim (OpenStreetMap) trước, rồi
  Google Geocoding nếu có `GOOGLE_GEOCODING_API_KEY`; không có service nội bộ và
  không có dữ liệu đường đi thật.
- **Backend thay thế**: `backend/rust-api` (axum) — đang port dần, hiện trả `501`
  ở hầu hết route.

### 2.2. Danh Mục Thành Phần Backend

| Thành Phần | Cổng | Ngôn Ngữ / Framework | Trách Nhiệm & Vai Trò Nghiệp Vụ |
|---|:---:|---|---|
| `api/api-gateway` | `3000` | NestJS / Express middleware | Định tuyến longest-prefix, verify JWT ở edge, rate limit, chuyển tiếp xuống core-api/Go/Worker |
| `backend/core-api` — module `iam` | `8081` | NestJS / TypeScript | Tenant, người dùng, vai trò, phân quyền RBAC, billing, audit log |
| `backend/core-api` — module `wms` | `8081` | NestJS / TypeScript | Bin/zone, nhập kho, putaway, wave picking, kiểm kê, điều chỉnh tồn |
| `backend/core-api` — module `logistics` | `8081` | NestJS / TypeScript | Chuyến xe, điểm dừng, đội xe, tài xế, geofence, GPS batch, COD, chi phí |
| `backend/core-api` — module `orders` | `8081` | NestJS / TypeScript | Tiếp nhận đơn, vòng đời trạng thái, gán chuyến, tracking code |
| `backend/core-api` — module `customer` | `8081` | NestJS / TypeScript | API cho customer portal: đơn, tồn, hoá đơn, đổi trả, webhook khách |
| `backend/core-api` — module `notification` | `8081` | NestJS / TypeScript | Email/SMS/push (provider `console` nếu chưa cấu hình), webhook ra ngoài |
| `backend/gps-ingestion-service` | `8090` / `8091` | Go | Nhận bản tin UDP từ thiết bị, ghi toạ độ vào PostgreSQL/PostGIS |
| `backend/webhook-service` | `8092` | Go | Gửi webhook ra hệ thống ngoài (SAP, Odoo, sàn TMĐT), retry qua Redis |
| `workers/ai-worker` | — | Cloudflare Worker (Hono) | VRP heuristic, dự báo/churn qua LLM, fallback tất định |

---

## 3. Bóc Tách Tầng Frontend & Thiết Bị (FE Layer)

Hệ thống cung cấp 5 ứng dụng giao diện riêng cho từng nhóm người dùng (4 portal
Next.js và 1 app Expo), tất cả đọc/ghi qua lớp data của portal mình.

### 3.1. Danh Mục 4 Portal Next.js + 1 App Expo

Thư mục thật: `frontend/reporting/*`, `frontend/feature-test/admin-portal`,
`frontend/mobile/driver-app`.

1. **`frontend/feature-test/admin-portal`**: Cổng quản trị nền tảng (Super Admin):
   tenant, billing, audit log, api key, dashboard tổng.
2. **`frontend/reporting/tenant-portal`**: Bảng điều khiển của từng công ty logistics:
   - *WMS*: bin/zone, tồn kho, nhập kho, wave picking, kiểm kê, đóng gói.
   - *TMS*: chuyến xe, đội xe, tài xế, geofence, COD, chi phí; bản đồ Leaflet.
   - *Vận hành*: tài chính, báo cáo, người dùng/vai trò, cài đặt tenant.
3. **`frontend/reporting/pack-station-web`**: Bàn đóng gói tại kho — đọc cân qua
   Web Serial API (khi trình duyệt/thiết bị hỗ trợ) và bắt sự kiện quét mã vạch.
4. **`frontend/mobile/driver-app`**: App Expo cho tài xế — danh sách đơn trong
   chuyến, e-POD, thu COD, nút SOS.
5. **`frontend/reporting/customer-portal`**: Cổng B2B self-service cho khách hàng —
   tạo đơn, theo dõi, tồn kho, hoá đơn, đổi trả.

`docker compose` build 4 portal với `NEXT_PUBLIC_DATA_SOURCE=api` (compose có core-api
thật). Deploy tĩnh như Vercel Hobby build với `mock` để chạy không cần backend. Biến
được nhúng vào bundle **lúc build**, đổi runtime không có tác dụng. Admin portal là
ngoại lệ: dữ liệu đọc từ `src/lib/local-store.ts` (localStorage), cờ
`NEXT_PUBLIC_DATA_SOURCE` đã được truyền vào build nhưng mã chưa dùng cờ này.

---

## 4. Bóc Tách Tầng Giao Tiếp API & Sự Kiện Bất Đồng Bộ (API Layer)

### 4.1. Ma Trận API Endpoints Tiêu Biểu (đúng route hiện có)

Controller thật trong `backend/core-api/src/modules`, tất cả dưới prefix `api/v1`.
Có hai điểm dễ đọc sai: controller RMA (`orders/controllers/returns.controller.ts`)
khai báo `@Controller()` **rỗng** nên path thật là `/return-requests/*`,
`/return-reasons` (không nằm dưới `/orders`); gateway có alias `/wms/*` →
`/api/v1/*` nhưng core-api **không** có controller `/wms` hay `/packing-sessions`.

| Phân Hệ | Method | Endpoint Path | Quyền Hạn (Guards) | Mục Đích Xử Lý & Dữ Liệu |
|---|---|---|---|---|
| **Kho bãi (WMS)** | `GET` | `/api/v1/inventory/summary` | JWT + Permission | Tổng hợp tồn kho theo bin/SKU |
| | `POST` | `/api/v1/inventory/receive` | JWT + Permission | Nhập kho, sinh movement |
| | `POST` | `/api/v1/waves/generate` | JWT + Permission | Gom đơn thành wave picking |
| | `GET` | `/api/v1/bins` | JWT + Permission | Danh sách ô kệ |
| | `POST` | `/api/v1/inventory/cycle-counts` | JWT + Permission | Tạo phiếu kiểm kê |
| | `PATCH` | `/api/v1/inventory/cycle-counts/:id/status` | JWT + Permission | Duyệt / đóng phiếu |
| **Vận chuyển (TMS)**| `POST` | `/api/v1/logistics/routing/optimize-async` | JWT + Permission | Xếp hàng đợi job xếp tuyến (heuristic trong ai-worker) |
| | `GET` | `/api/v1/logistics/routing/jobs/:jobId` | JWT + Permission | Lấy kết quả job xếp tuyến |
| | `POST` | `/api/v1/logistics/routing/jobs/:jobId/apply` | JWT + Permission | Tạo `Trip` + `Delivery` từ kết quả |
| | `GET` | `/api/v1/trips` | JWT + Permission | Danh sách chuyến |
| | `POST` | `/api/v1/logistics/trips/:id/dispatch` | JWT + Permission | Điều chuyến |
| | `GET` | `/api/v1/drivers`, `/api/v1/vehicles` | JWT + Permission | Đội xe và tài xế |
| | `GET` | `/api/v1/logistics/reports/fleet` | JWT + Permission | Báo cáo đội xe |
| **Đổi trả (RMA)** | `POST` | `/api/v1/orders/:orderId/return-requests` | JWT + Permission | Tạo yêu cầu hoàn trả |
| | `POST` | `/api/v1/return-requests/:id/inspect` | JWT + Permission | Giám định hàng trả |
| **Tài xế & Khẩn cấp**|`POST`| `/api/v1/driver-app/remittance` | JWT + Permission | Kê khai COD nộp về quỹ |
| | `POST` | `/api/v1/driver-app/sos` | JWT + Permission | Ghi `SosAlert` (`status = OPEN`, suy ra tài xế từ JWT) |

> Các path kiểu `/api/v1/wms/*`, `/api/v1/tms/*`, `/api/v1/returns/*` từng được
> ghi trong tài liệu cũ **không tồn tại** trong core-api. Gateway có alias
> `/api/v1/wms` → `/api/v1` nhưng `/api/v1/tms` và `/api/v1/returns` thì không.

### 4.2. Bất Đồng Bộ: Outbox + Webhook

- Sự kiện nghiệp vụ đi qua bảng `OutboxEvent` (migration
  `20240617000000_outbox_events`) và `outbox-dispatcher.service`, chạy bằng `@Cron`
  trong tiến trình core-api (không phải worker/cron bên ngoài). Mỗi vòng lấy tối đa
  20 event bằng `FOR UPDATE SKIP LOCKED`, lỗi thì tăng `attempts` và lùi
  `available_at` (tối đa 5 lần).
- core-api có producer Kafka **tuỳ chọn**: nếu đặt `KAFKA_BROKERS` thì dispatcher
  phát event lên Kafka; nếu không, event nằm trong outbox và được retry. Không có
  consumer/event mesh đầy đủ trong repo.
- `webhook-service` (Go) nhận `POST /deliver` từ core-api (kèm `WEBHOOK_AUTH_TOKEN`),
  gửi HTTP ra hệ thống ngoài và retry qua Redis. Đăng ký webhook của khách nằm ở
  core-api (`ClientWebhook`, controller `/api/v1/webhooks`).
- GPS: Thiết bị gửi bản tin UDP tới `gps-ingestion-service`, ghi trực tiếp vào
  PostgreSQL/PostGIS; app tài xế gửi batch qua `POST /api/v1/mobile/gps-batch`
  (core-api).

---

## 5. Bóc Tách Tầng Dữ Liệu & Multi-Tenancy (Data Layer)

### 5.1. Cơ Chế Cô Lập Đa Khách Thuê (Schema + RLS)
Hệ thống chạy PostgreSQL (image `postgis/postgis:15-3.3`), mô hình **một CSDL, nhiều
schema**:
- Mỗi tenant có schema vật lý riêng; tên sinh tự động theo mẫu
  `tenant_<slug>_<base36 timestamp>` (`admin-tenants.controller.ts`), tenant demo dùng `public`.
- `prisma.service.ts` mở transaction và chạy `SET LOCAL search_path TO "<schema>", public`
  cùng `SELECT set_config('app.tenant_id', $1, true)`.
- Migration `20240616000000_enable_tenant_rls` bật row-level-security trên các bảng
  nghiệp vụ; role `smartlogi_app` là `NOSUPERUSER NOBYPASSRLS` nên policy có hiệu lực.
  Role migrator (`POSTGRES_USER`) vẫn bypass RLS để chạy migration/seed.
- **Giới hạn**: cách ly phụ thuộc việc mọi truy vấn đi qua `PrismaService` với tenant
  context. Truy vấn thô dùng connection khác sẽ không được bảo vệ.

### 5.2. Danh Mục Thực Thể CSDL Thật (`packages/prisma-schemas`)
Schema có **66 model**. Nhóm theo nghiệp vụ (tên đúng như trong `schema.prisma`):
1. **Tổ chức & IAM**: `Tenant`, `TenantUser`, `SystemAdmin`, `CustomRole`, `RolePermission`,
   `UserRole`, `Branch`, `TenantSetting`, `SystemSetting`, `FeatureFlag`, `TenantApiKey`,
   `ClientApiKey`, `ApiUsageDaily`.
2. **Kho & tồn (WMS)**: `Warehouse`, `Zone`, `Rack`, `Bin`, `Category`, `Product`,
   `Inventory`, `StockMovement`, `WavePicking`, `Task`, `TaskItem`, `CycleCount`,
   `Adjustment`, `ScanLog`, `PackStationLog`, `StaffShift`, `EquipmentCheckout`.
3. **Vận tải (TMS)**: `Order`, `OrderItem`, `OrderTrackingEvent`, `Trip`, `TripStop`,
   `Delivery`, `Vehicle`, `Driver`, `GpsTrackingLog`, `Geofence`, `RouteOptimizationJob`,
   `DriverExpense`, `CodRemittance`, `SosAlert`.
4. **Đổi trả & tài chính**: `ReturnRequest`, `ReturnItem`, `ReturnReason`,
   `ReturnInspection`, `Refund`, `Invoice`, `InvoiceLineItem`, `PaymentTransaction`,
   `ShippingRate`.
5. **Khách hàng, thông báo, AI**: `Client`, `ClientUser`, `ClientWebhook`, `Notification`,
   `NotificationTemplate`, `AiModel`, `AiFeedback`, `DemandForecast`, `FileAttachment`,
   `TenantUiConfig`, `OutboxEvent`, `SystemAuditLog`, `SubscriptionPlan`.

> Không có bảng `SKU`, `InventoryItem`, `LotNumber`, `Wave`, `PickingTask`, `RouteLeg`,
> `StopPoint`, `GPSTrack`, `PODRecord`, `RmaRequest` hay `CodTransaction`; tài liệu cũ
> dùng các tên này nhưng mã nguồn dùng tên ở trên.

---

## 6. Đặc Tả Chi Tiết Từng Chức Năng Nghiệp Vụ

### Chức Năng 1: Xếp Tuyến Giao Hàng Bằng Heuristic (không phải VRP solver)
- **Tác nhân**: Điều phối viên vận tải (Dispatcher).
- **Luồng thật trong mã nguồn**:
  1. *FE*: Dispatcher chọn tập điểm giao và danh sách xe có sức chứa trên giao diện
     TMS, rồi gọi job xếp tuyến.
  2. *API*: `POST /api/v1/logistics/routing/optimize-async` → trả `jobId`;
     `GET /api/v1/logistics/routing/jobs/:jobId` để lấy kết quả;
     `POST /api/v1/logistics/routing/jobs/:jobId/apply` để ghi vào chuyến.
  3. *BE (core-api)*: Trích toạ độ điểm giao và gửi sang `workers/ai-worker`
     (Cloudflare Worker) qua `AI_WORKER_URL`.
  4. *Worker (`src/lib/vrp.ts`)*:
     - Không có OSRM, không có ma trận đường đi thật: khoảng cách là
       `haversine(a, b) * 1.41` (hệ số đường vòng) làm tròn xuống.
     - Khởi tạo lời giải bằng nearest-neighbour, chèn điểm còn lại nếu còn sức chứa
       (capacity insertion), rồi cải thiện bằng 2-opt.
     - `demand` của mỗi điểm mặc định 0 nếu không truyền (`locations[j].demand || 0`),
       nên chỉ điểm có demand > 0 mới thực sự chiếm sức chứa; không có ràng buộc
       khung giờ (time window), không có ràng buộc loại đường/cấm tải.
     - Không chạy mô hình tối ưu toàn cục và không chạy guided local search; kết quả
       là *xấp xỉ*, không tối ưu. Response luôn kèm `meta` ghi rõ
       `time_windows: false`, `road_matrix: false`, `distance_model: 'haversine*1.41'`.
  5. *Data*: Khi apply, kết quả tạo `Trip` và `Delivery` (stop) trong một transaction,
     đồng thời chuyển đơn sang `DISPATCHED`.
  6. *FE hiển thị*: Bản đồ Leaflet vẽ tuyến theo thứ tự điểm đã sắp.

> Tài liệu cũ mô tả OR-Tools + OSRM + time window + guided local search 8 giây và
> "giảm 23% quãng đường": **không có trong mã nguồn**.

### Chức Năng 2: Đóng Gói Kết Hợp Cân Điện Tử Web Serial
- **Tác nhân**: Nhân viên đóng gói tại kho (Packer).
- **Luồng thật**:
  1. *Thiết bị ngoại vi*: Cân bàn điện tử nối cổng COM/USB của máy đóng gói.
  2. *FE (`pack-station-web`)*: Nhân viên cấp quyền Web Serial API
     (`navigator.serial.requestPort`); hook đọc luồng byte RS-232 và giải mã trọng
     lượng. Trình duyệt không hỗ trợ Web Serial thì phải nhập tay.
  3. *Thao tác quét*: Nhân viên quét mã vận đơn bằng máy quét (bắt sự kiện bàn phím).
  4. *API*: core-api chỉ có `GET/POST /api/v1/inventory/ops/pack-log` (`PackStationLog`)
     để ghi log đóng gói. Adapter của pack-station-web ánh xạ luồng đóng gói sang
     `inventory/ops/pack-log` (và `inventory/ops/*`), nhưng một số màn vẫn dùng
     `/wms/packing-sessions*`; gateway rewrite `/api/v1/wms/*` → `/api/v1/*` nên
     chúng thành `/api/v1/packing-sessions*` — **route này chưa có trong core-api**
     (schema không có bảng phiên đóng gói), nên phần đó chỉ chạy ở chế độ mock.
  5. *BE*: core-api **không** đối chiếu trọng lượng với dung sai và **không** tự
     chuyển đơn sang `PACKED`; `createPackLog` chỉ ghi `PackStationLog` (đã resolve
     `orderId`/`warehouseId`). Việc so khớp trọng lượng hiện chỉ có trong lớp mock
     của pack-station-web. Trạng thái `PICKING → PACKED` là một bước chuyển trạng
     thái đơn thủ công (`POST /api/v1/orders/:id/status`), không do cân kích hoạt.
  6. *Data*: Ghi `weightGrams`, `dimensionCm`, `deviceId` vào `PackStationLog`.

### Chức Năng 3: Giám Định Hàng Đổi Trả Khách Hàng (RMA Reverse Logistics)
- **Tác nhân**: Khách hàng (yêu cầu trả) và Nhân viên QC Kho (giám định).
- **Luồng thật**:
  1. *FE*: Khách tạo yêu cầu đổi trả trên customer portal.
  2. *API*: `POST /api/v1/orders/:orderId/return-requests`.
  3. *BE*: Tạo hồ sơ trả hàng, sinh mã vận đơn thu hồi.
  4. *Tại kho*: QC mở trang đổi trả, quét kiện và kiểm tra ngoại quan.
  5. *Quyết định phân loại*: `condition` (chuỗi tự do) được lưu vào
     `ReturnInspection` qua `POST /api/v1/return-requests/:id/inspect`; controller
     **không** có nhánh `RESTOCKED`/bảo hành/`SCRAPPED`, cũng **không** tự điều
     chỉnh tồn kho. Chỉ khi yêu cầu đang ở `PICKED_UP`/`IN_TRANSIT` mới giám định
     được; sau đó trạng thái là `INSPECTED`.
  6. *Data*: Ghi `ReturnInspection` và `OrderTrackingEvent`; hoàn tiền là bước riêng
     (`POST /api/v1/return-requests/:id/refund`), số tiền bị chặn theo `items`.

### Chức Năng 4: Tiếp Nhận Báo Động SOS Tài Xế
- **Tác nhân**: Tài xế hiện trường và Điều phối viên trung tâm.
- **Luồng thật**:
  1. *FE Mobile*: Tài xế nhấn giữ nút SOS trên `driver-app`.
  2. *API*: `POST /api/v1/driver-app/sos` với `{ tripId, message }`. Tài xế được
     suy ra từ JWT (`req.user.sub` → `Driver`), không nhận `driverId` từ body; body
     cũng không có `lat/lng/speed/battery`.
  3. *BE (core-api)*: Ghi bản ghi `SosAlert` với `status` mặc định `OPEN` (schema
     không có mức `CRITICAL`). Hiện **không** phát outbox/webhook và **không** có
     WebSocket đẩy cảnh báo tới dispatcher. Có `NotificationGateway` (socket.io)
     trong module notification nhưng chỉ dùng cho thông báo email/SMS/push, SOS
     không gọi tới.
  4. *FE Control Tower*: Dispatcher thấy cảnh báo bằng cách đọc danh sách SOS qua
     `GET /api/v1/logistics/sos` (controller `SosController`) hoặc
     `GET /api/v1/logistics/finance/sos` (góc nhìn tài chính của cùng module
     logistics); bản đồ hiển thị vị trí nếu có dữ liệu GPS. Đây là polling, không
     phải push.

---
*Tài liệu mô tả trạng thái mã nguồn tại thời điểm cập nhật; không có số liệu benchmark
hay coverage. Đọc kèm `docs/Tien_Do_Va_Do_Hoan_Thien_Chi_Tiet.md` để biết phần còn thiếu.*
