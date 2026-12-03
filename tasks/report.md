# Báo cáo khắc phục SmartLogi — đối chiếu với báo cáo audit

## 1. Kết luận ngắn

Báo cáo audit đúng ở phần lớn chẩn đoán, nhưng **sai hoặc lỗi thời ở một số chỗ** — ghi rõ
bên dưới. Sau khi sửa: 106 file chỉnh, 7 file mới, không commit, không build (ràng buộc
AGENTS.md: không chạy npm/pnpm/docker/prisma/go/cargo trên máy này).

Kiểm chứng duy nhất có thể làm là **tĩnh**: đối chiếu 287 route khai báo trong
`backend/core-api/src/**/*.controller.ts` với 183 lời gọi của 3 adapter REST, cân bằng
ngoặc từng file (bỏ qua string/comment/template), so 4 nguồn phân quyền với nhau.

## 2. Sửa theo từng mục báo cáo

### 2.1 L-P0-1 / L-P0-2 — portal mặc định mock, build arg

| Việc | File | Trạng thái |
|---|---|---|
| `NEXT_PUBLIC_DATA_SOURCE` thành `ARG`+`ENV` ở builder | 4 `Dockerfile` portal | Xong |
| compose truyền qua `build.args`, bỏ khỏi `environment:` runtime | `docker-compose.yml` (4 service) | Xong |
| Comment nêu rõ NEXT_PUBLIC_* nhúng lúc build | `data.ts` của 3 portal | Xong |

### 2.2 L-P0-3 — ROUTE_RULES

Báo cáo nói thiếu `/settings`, `/dashboard`, `/users`, `/roles`, `/customers`,
`/order-partials`. **Sai ở thời điểm hiện tại**: adapter tenant portal đã được đổi sang
`/tenant/*` (xem 2.3), nên các path đó không còn được gọi.

Bug thật còn lại: `returns.controller.ts` khai báo `@Controller()` rỗng và đặt resource
trong method path → `/api/v1/return-requests/*` và `/api/v1/return-reasons` không khớp
rule nào. Thêm 3 rule: `/api/v1/auth`, `/api/v1/return-requests`, `/api/v1/return-reasons`.

Đã mô phỏng lại `matchRoute` (longest-prefix, ranh giới segment) trên 30 path nghi vấn:
**30/30 khớp**, kiểm tra âm tính `/api/v1/wmsx`, `/tenantx`, `/returns/abc` → `null`.

### 2.3 L-P0-4 / L-P0-5 — hợp đồng FE↔BE lệch

Adapter tenant portal được viết lại. Mỗi path là `@Controller` + `@Get/@Post` thật:

```
/settings                  -> /tenant/settings
/dashboard/summary         -> /tenant/dashboard/stats
/users,/roles,/audit-logs  -> /tenant/users,/tenant/roles,/tenant/audit-logs
/reports/*                 -> /tenant/reports/*
/finance/invoices          -> /tenant/billing/invoices
/products,/bins            -> /products,/bins   (trước là /wms/*)
/tasks,/waves              -> /tasks,/waves     (trước là /wms/*)
/finance/cod-remittances   -> /finance/cod
/finance/expenses          -> /logistics/finance/expenses
/admin/api-keys            -> /api-keys
/admin/ai-insights         -> (không có endpoint -> báo lỗi rõ)
```

Báo cáo đếm "~45 nhóm route lệch". Đếm lại sau khi sửa: **0** lời gọi không khớp route
thật (183 lời gọi, 3 adapter).

Ngoài ra adapter giờ **map shape**, không trả raw Prisma row. Đây là lỗi báo cáo không
nêu nhưng nghiêm trọng hơn 404: BE trả `recipientName` phẳng, domain type cần
`customer.name` lồng → trang crash ở lần render đầu.

### 2.4 L-P1-1 — throttle

`app.module.ts`: global 10 → 600/phút, auth 5 → 10. Health vẫn `@SkipThrottle`.

### 2.5 L-P1-2 / L-P1-3 — cross-tenant billing/admin audit

- `admin-billing.controller.ts`: thêm `where.tenantId` khi không phải SUPER_ADMIN, áp cho cả
  `findMany` và `count`; thiếu tenant_id → `ForbiddenException`.
- `tenant-audit-logs.controller.ts`: bắt buộc `tenantId` trong `where`, áp cho cả count.
- `audit-log.interceptor.ts`: ghi `tenantId` cho cả nhánh success và error.

Báo cáo đúng. Xác nhận `system_audit_logs.tenant_id` tồn tại trong migration baseline
(`migration.sql:49`), nên ghi được.

### 2.6 L-P1-4 — public verify lộ POD

`verify()` giờ nhận `VerifyTrackingDto` (đã thêm `@Matches(/^\d{4}$/)`), so 4 số cuối
điện thoại người nhận, sai → cùng `NotFoundException` như "không tìm thấy".

**Bổ sung ngoài báo cáo**: route `verify` trước đây nằm dưới `@UseInterceptors(CacheInterceptor)`
ở cấp class. Cache key mặc định chỉ là URL, **không gồm `last4`** → người gọi sau nhận lại
ảnh chữ ký đã xác minh của người trước. Đã bỏ cache ở cấp class, chỉ gắn cho route `track`.

### 2.7 L-P1-5 — IDOR POD upload

`upload.controller.ts`: thêm `PermissionsGuard` + `MobileUploads`; kiểm delivery tồn tại
trong tenant scope (RLS + search_path), DRIVER chỉ upload cho delivery của mình.

### 2.8 L-P1-8 — tin `x-tenant-id` từ client

`tenant.middleware.ts`: bỏ hoàn toàn header, tenant chỉ lấy từ JWT đã verify.

**Bổ sung ngoài báo cáo**: `notifications.controller.ts` cũng tin header `x-user-id`
(`req.user?.sub || req.headers['x-user-id']`) → đọc/sửa thông báo của user khác. Đã bỏ
fallback header ở cả 4 method.

### 2.9 L-P1-13 — outbox không await

- `kafka-event.service.ts`: `emit` thành `async`, `await lastValueFrom(client.emit(...))`,
  bỏ buffer RAM (buffer im lặng chính là bug báo cáo mô tả).
- `outbox-dispatcher.service.ts`: `await this.kafka.emit(...)`.
- `outbox.service.ts`: ghi `public."outbox_events"` tường minh trên PostgreSQL, vì
  provisioning có thể nhân bản bảng sang schema tenant và dispatcher đọc `public`.

### 2.10 L-P1-14 — JWT guard nuốt lỗi DB

Tách verify token (401) khỏi lỗi DB (`ServiceUnavailableException`).

### 2.11 L-P1-15 — super admin không refresh được

`login` trả `refreshToken`; thêm `POST /admin/auth/refresh` + `refreshAdminSession`;
payload refresh có `scope: 'platform'`.

### 2.12 L-P1-16..20 — "AI" không thật

| Mục | Sửa |
|---|---|
| VRP | thêm `meta.solver/time_windows/road_matrix/distance_model/capacity_unit` trả trong mọi response; sửa comment nói rõ không phải OR-Tools/VRPTW |
| predict | thêm `source: 'llm'|'fallback'` + `model_kind: 'prompt-llm'` |
| `/train/:type` | trả 501 `not_implemented` thay vì "queued" |
| pack station AI | bỏ `mobilenet.load()` (15MB không dùng) và `hashString` → SKU; UI chỉ còn quét mã + camera xem trực tiếp |
| Web Serial | `useSerialPort` có `disconnect()`, cleanup unmount, parse trọng lượng → `weightGrams` |

### 2.13 L-P1-21 — role-switch sửa JWT

`admin-portal/src/lib/role-switch.ts`: bỏ `reEncodeToken`/`decodeJwtPayload` (ghi lại
payload + giữ chữ ký cũ). Giờ chỉ là xem trước UI: ghi `user.role` + cờ
`smartlogi_admin_role_preview`; `clearRolePreview()` đọc lại role thật từ token.

### 2.14 L-P1-22 — 3 role dùng chung ADMIN_PERMISSIONS

Tách bảng quyền theo phạm vi thật. Đồng bộ **4 nguồn** (trước đây lệch nhau):

- `backend/core-api/src/modules/iam/scripts/default-roles.ts`
- `packages/prisma-schemas/prisma/seeds/01-roles.ts`
- `packages/shared-types/src/role-permission-map.ts`
- `api/api-gateway/src/guards/jwt.gateway.guard.ts` — bảng thứ tư này **không được dùng ở đâu**
  (dead code) và mâu thuẫn; đã xoá, gateway chỉ verify JWT.

Kiểm chứng bằng script: 7/7 role khớp tuyệt đối giữa 3 nguồn còn lại.

### 2.15 L-P1-23 — mật khẩu seed

Bỏ `Admin@123`/`Tenant@123`; production thiếu env → throw; dev sinh mật khẩu tạm và in
một lần. `SEED_ON_START` mặc định `false` ở cả compose, entrypoint, `.env.example`.

### 2.16 L-P1-24 — RMA trùng mã

`Math.random()` → `crypto.randomBytes(4).toString('hex')`, retry 3 lần khi P2002, hết
lượt → 409.

### 2.17 L-P1-25 — `::uuid` trên cột TEXT

Bỏ `::uuid` ở `inventory.service.ts` (6 chỗ), `waves.service.ts`, `tasks.controller.ts`,
`mobile.controller.ts`.

### 2.18 L-P1-26 — metrics luôn 0

`MetricsService` singleton, đăng ký `APP_INTERCEPTOR`/`APP_FILTER` qua DI (trước đây
`new` trong `main.ts` nên mỗi instance một bộ đếm).

### 2.19 L-P1-27 — provider console

Production + provider `console` + không có `ALLOW_CONSOLE_NOTIFICATIONS=true` → throw.
Response có `simulated: true`.

### 2.20 L-P1-28 — compose networks/volumes

Kiểm tra lại: `networks:` và `volumes:` đã đúng ở top-level. **Báo cáo sai** ở mục này.

### 2.21 L-DOC-1/2, L-REP-1

Xoá mọi tuyên bố Kong/OR-Tools/OSRM/`<5ms`/`95%`/`self-learning` (10 hit còn lại đều là
câu phủ định). Thêm `README.md` 110 dòng có bảng Thật/Mock/Chưa có.

## 3. Lỗi phát hiện thêm (báo cáo không nêu)

| Lỗi | File | Xử lý |
|---|---|---|
| Trang dashboard API gọi 5 endpoint rời, bỏ qua `/tenant/dashboard/stats` | `tenant-portal/src/app/dashboard/page.tsx` | gộp còn 1 request |
| `tenant/dashboard/stats` chỉ trả 4 field, portal đọc 16 | `tenant-dashboard.controller.ts` | trả đủ `DashboardSummary` |
| Notifications `POST /send` là open relay: nhận URL tuỳ ý → SSRF | `notifications.controller.ts` | chặn `WEBHOOK`, thêm `RequirePermissions` |
| `POST /orders/bulk/upload` chỉ có JwtAuthGuard | `bulk-upload.controller.ts` | thêm `PermissionsGuard` + `OrdersCreate` |
| `GET /clients` đòi quyền ghi `clients:manage` | `clients.controller.ts` | đổi sang `clients:read` |
| `GET /warehouses` đòi `warehouses:manage` | `warehouses.controller.ts` | tách `warehouses:read` |
| `POST /vehicles/fuel` và `/maintenance` không tồn tại, portal vẫn gọi | `vehicles.controller.ts` | thêm 2 route ghi `DriverExpense` |
| `POST /inventory/putaway-suggestion` không tồn tại | `inventory.controller.ts` | thêm route + DTO |
| `PATCH /logistics/finance/expenses/:id/decision` không tồn tại | `finance.controller.ts` | thêm route |
| `POST /logistics/sos` không tồn tại | `sos.controller.ts` (mới) | thêm route + validate driver/trip |
| `GET /logistics/drivers/ranking`, `/trip-log` không tồn tại | `logistics.controller.ts` | thêm, suy từ trip/delivery/expense |
| `PATCH /webhooks/:id` không tồn tại | `webhooks.controller.ts` | thêm |
| `POST /finance/cod/:id/submit` ghi đè số phải nộp → variance luôn 0 | `cod-remittances.controller.ts` | giữ `amountRemitted` là số phải nộp, trả `expectedAmount`/`variance` |
| Đơn tạo có `NEW` nhưng wave/điều phối lọc `PENDING` | `logistics.service.ts`, `waves.service.ts` | sửa bộ trạng thái |
| Trip tạo `DRAFT`, điều phối đòi `PLANNED`/`DRAFT`, start đòi `DISPATCHED`, portal dùng `IN_PROGRESS` | `trips.controller.ts`, `logistics.service.ts` | chuẩn hoá `PLANNED→DISPATCHED→IN_PROGRESS→COMPLETED` |
| Vehicle/Driver lọc `ACTIVE`/`ONLINE` không tồn tại | `vehicles.controller.ts`, `logistics.service.ts`, `admin-dashboard`, `gps.controller` | dùng `AVAILABLE|IN_USE`, `AVAILABLE|ON_TRIP` |
| Driver mới tạo `OFFLINE` (ngoài bộ portal) | `drivers.controller.ts` | `AVAILABLE` |
| `tenant/users` UPDATE bỏ qua `phone` | `tenant-users.controller.ts` | nhận + trả `phone` |
| Mời user thiếu `password` → không tạo được | `tenant-users.controller.ts` | tự sinh mật khẩu tạm, trả một lần |
| `api-keys` POST không trả `id` → không revoke được ngay | `api-keys.controller.ts` | trả kèm `id` |
| `api-keys` list không trả `scopes` | `api-keys.controller.ts` | có trong `select` |
| Mock `drivers.ranking` trả `onTimeRate: 98` hardcode | `tenant-portal/src/lib/mock/store.ts` | tính từ đơn thật, không dữ liệu → 0 |
| Mock store dùng biến `reviews` không tồn tại (HEAD đã lỗi) | `tenant-portal/src/lib/mock/store.ts` | `clone(customerReviews)` |
| Adapter pack-station gọi `/wms/packing-sessions/*`, `/inventory/ops/skus`, `/stations`, `/staff` — không có controller | `pack-station-web/src/lib/mock/repository.ts` | viết lại theo route thật |
| Adapter pack-station tra đơn bằng `/orders/:id` với `packCode` (là trackingCode) | như trên | `/orders/track/:code` |
| Customer adapter gọi `/client/profile`, `/client/dashboard`, `/client/orders/:id/payments` | `customer-portal/src/lib/mock/repository.ts` | `/client/auth/profile`, bỏ dashboard, `/client/invoices/:id/pay` |
| Customer `requestReturn` gửi `orderTrackingCode` trong khi BE cần `orderId`+`items` | như trên | tra đơn rồi map |
| Client order list không include `items`/`product` → itemCount/weight luôn 0 | `client-orders.controller.ts` | thêm include |
| `data.ts` 3 portal bỏ tham số `query` thứ 4 → filter không bao giờ gửi | 3 `data.ts` | truyền `params` |
| Portal phân trang client (12–15/trang) nhưng adapter chỉ lấy 20 dòng | 3 adapter | `limit=200` |
| `tenant/billing/invoices` không trả `invoiceNumber`/`client` | `tenant-billing.controller.ts` | trả đủ |
| `POST /tenant/billing/payments` không kiểm invoice thuộc tenant | `tenant-billing.controller.ts` | đã có `where: { id: invoiceId }` + tenant scope; ghi nhận |

## 4. Phần cố ý KHÔNG sửa (và lý do)

| Hạng mục | Lý do |
|---|---|
| Viết migration mới cho `order_partials`, `packing_sessions`, `corrections`, `bank_transactions` | Không chạy được prisma; thêm bảng không kiểm chứng được là rủi ro lớn hơn. Adapter báo lỗi rõ thay vì gọi path ma. |
| `VRPTW`/OR-Tools thật | Cần solver native + ma trận đường; ngoài phạm vi. Đã ghi rõ giới hạn trong `meta` + docs. |
| Model ML huấn luyện | Không có hạ tầng; `/train` trả 501. |
| `changestream`/`x-user-id` ở driver-app | Cần rà riêng; đã xử lý notifications. |
| Xoá dependency `@tensorflow-models/mobilenet` khỏi `package.json` | Không được sửa `package.json`/lockfile. |
| `rate-limit.middleware.ts` dùng `x-tenant-id` để phân vùng limit | Chỉ là khoá đếm rate limit, không phải phân quyền; đổi sẽ ảnh hưởng hành vi và cần test tải. |

## 5. Rủi ro còn lại

1. **Chưa build.** 106 file TS sửa bằng tay, chỉ kiểm tra cân bằng ngoặc, import/export,
   tên field Prisma đối chiếu `schema.prisma`. Lỗi kiểu tinh vi (generic Prisma, narrowing)
   có thể còn.
2. `backend/core-api/src/core/provisioner/schema-provisioner.ts` báo "unbalanced" ở script
   kiểm tra thủ công; đã xác nhận **HEAD cũng vậy** — do `npx prisma migrate diff` trong
   template string, không phải lỗi tôi tạo.
3. Nhánh `runAsPlatform` + `getTenantDb()` fail-closed: mọi caller ngoài request đã được rà
   (`notification.service`, `outbox.service`, `stripe.service`, `stripe-webhook`,
   `admin-dashboard`, `routing.processor`). Nếu còn caller nào bị bỏ sót, request đó sẽ
   ném lỗi thay vì lặng lẽ đọc sai tenant — fail-closed như thiết kế.
4. Adapter trả `null`/`[]` cho endpoint chưa có (AI insights, bank transactions,
   live/sla của khách, scan log). UI hiển thị "chưa có dữ liệu"; không bịa số.
