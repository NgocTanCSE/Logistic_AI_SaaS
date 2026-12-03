# SmartLogi

SmartLogi là nền tảng quản lý kho (WMS) và điều vận (TMS) nhiều khách thuê: mỗi doanh
nghiệp logistics có một tenant riêng, dùng chung backend nhưng dữ liệu tách theo schema
và row-level-security. Repo gồm 4 portal Next.js, một app Expo cho tài xế, gateway
NestJS, backend nghiệp vụ NestJS, hai service Go, một Cloudflare Worker, một workspace
Rust đang port dần và các package UI dùng chung.

## Cấu trúc thư mục

```
frontend/feature-test/admin-portal   Admin Portal — quản trị nền tảng (Next 15)
frontend/reporting/tenant-portal     Tenant Portal — WMS/TMS/back-office (Next 15)
frontend/reporting/customer-portal   Customer Portal — B2B self-service (Next 15)
frontend/reporting/pack-station-web  Pack Station — trạm đóng gói (Next 15)
frontend/mobile/driver-app           Driver App — Expo / React Native

api/api-gateway                      Gateway NestJS :3000 (JWT edge, rate limit, proxy)
backend/core-api                     NestJS modular monolith :8081, route /api/v1
backend/gps-ingestion-service        Go, UDP :8091 + PostGIS
backend/webhook-service              Go, phát webhook ra ngoài :8092
backend/rust-api                     Workspace axum, thay thế một phần core-api
workers/ai-worker                    Cloudflare Worker (VRP heuristic + LLM)

packages/ui-tokens                   token màu/font
packages/ui-kit                      shell + editorial primitives
packages/ui-components               bảng, form, modal, toast
packages/wms-engine                  FIFO/LIFO/FEFO, putaway, wave
packages/prisma-schemas              Prisma schema, migration, seed
packages/map-components              component bản đồ Leaflet
packages/offline-sync-engine         engine đồng bộ offline
packages/hardware-bridge             cầu nối cân/máy quét
packages/mobile-ui-kit               component cho app di động
```

## Chạy bằng Docker Compose

Cần Docker + Docker Compose. Tạo `.env` từ template rồi điền tối thiểu hai biến:

```bash
cp .env.example .env
# POSTGRES_PASSWORD=...   (bắt buộc)
# JWT_SECRET=...          (bắt buộc)
docker compose up -d --build
```

Gateway chuyển tiếp xuống core-api qua `CORE_API_URL` (mặc định `http://core-api:8081`);
đổi địa chỉ này thì sửa `environment:` của service `api-gateway`, không phải sửa `src/`.

Cổng truy cập:

| Cổng | Thành phần |
|---|---|
| 3000 | api-gateway (toàn bộ API `/api/v1`) |
| 4001 | admin-portal |
| 4002 | tenant-portal |
| 4003 | customer-portal |
| 4004 | pack-station-web |
| 8080 | portals-proxy (một host cho mỗi portal: `admin.localhost:8080`, `tenant.localhost:8080`, ...) |
| 8090 / 8091 | gps-ingestion (HTTP health / UDP) |

Seed **không** chạy mặc định (`SEED_ON_START=false`). Muốn có dữ liệu mẫu, đặt
`SEED_ON_START=true` và cấp `SEED_SUPER_ADMIN_PASSWORD`, `SEED_TENANT_PASSWORD`
(production sẽ lỗi nếu thiếu). Không còn mật khẩu seed hardcode trong mã.

## Chế độ dữ liệu của portal

`NEXT_PUBLIC_DATA_SOURCE=mock|api`, mặc định `mock`.

- `mock`: dùng `src/lib/mock/` của portal, lưu localStorage, có reset và giả lập lỗi.
  Không gọi mạng, chạy được khi backend không có.
- `api`: dùng adapter REST trỏ `/api/v1` qua gateway.

Biến này được Next.js nhúng vào bundle **lúc build**: nó là `ARG`/`ENV` trong từng
`Dockerfile` và được truyền qua `build.args` của `docker-compose.yml`. Đổi chế độ phải
build lại image (`docker compose build --no-cache tenant-portal`); thêm biến vào
`environment:` lúc chạy container **không có tác dụng** với bundle trình duyệt.

Riêng admin portal đọc dữ liệu từ `src/lib/local-store.ts` (mock localStorage) và chỉ gọi
gateway ở vài màn AI; cờ `NEXT_PUBLIC_DATA_SOURCE` đã truyền vào build nhưng mã chưa dùng.

## Thật / Mock / Chưa có

Không có Kong, OR-Tools, OSRM hay service Python trong repo: gateway là NestJS viết
tay, VRP là heuristic JS, khoảng cách là haversine × 1.41. Bảng dưới đây là mô tả
trạng thái mã nguồn, không phải số liệu đo.

| Hạng mục | Loại | Trạng thái |
|---|---|---|
| RLS + schema-per-tenant | Thật | `search_path` + `app.tenant_id`, role app `NOBYPASSRLS` |
| Outbox sự kiện | Thật | Bảng `OutboxEvent` + dispatcher, retry khi Kafka không nối được |
| Optimistic lock | Thật | Cột `version` khi trừ tồn kho (waves) |
| Gateway route table | Thật | `ROUTE_RULES` khớp longest-prefix theo ranh giới segment; bảng path đã đối chiếu tĩnh với toàn bộ `@Controller` của core-api (kể cả RMA `/return-requests`, `/return-reasons` khai báo bằng `@Controller()` rỗng). `/auth/refresh-token` là public ở edge vì được gọi khi access token đã hết hạn |
| Mock layer 4 portal | Mock | Seed tiếng Việt, ghi, reset, giả lập lỗi (admin portal dùng `local-store.ts`, chưa đọc cờ `DATA_SOURCE`) |
| VRP | Một phần | Heuristic JS (nearest-neighbour + chèn theo sức chứa + 2-opt), khoảng cách haversine × 1.41, **không có time window**, capacity tính theo `demand` chứ không phải kg/m³ |
| Dự báo | Một phần | Gọi LLM qua Workers AI; nếu thiếu binding thì thử OpenAI (`OPENAI_API_KEY`), cuối cùng là hàm tất định. Không có model tự huấn luyện |
| Kafka | Một phần | Producer tuỳ chọn trong core-api (`KAFKA_BROKERS`); không đặt thì outbox giữ event và retry, không có consumer/event mesh đầy đủ |
| Email / SMS / push | Một phần | Provider `console` (chỉ log) nếu không cấu hình SendGrid/Twilio/FCM |
| Định tuyến / bản đồ | Một phần | Leaflet với toạ độ thật; khoảng cách VRP là haversine × 1.41, không có OSRM hay ma trận đường thật |
| Đóng gói (pack station) | Mock | Core-api chỉ có `GET/POST /api/v1/inventory/ops/pack-log` (bảng `PackStationLog`), không đối chiếu trọng lượng và không có bảng phiên đóng gói. Adapter map luồng đơn/scan sang `inventory/ops/*`, nhưng `/wms/packing-sessions*` (rewrite thành `/api/v1/packing-sessions*`) chưa tồn tại nên phần phiên chỉ chạy ở mock |
| Geocoding | Một phần | Nominatim (OpenStreetMap) trước, Google Geocoding nếu có `GOOGLE_GEOCODING_API_KEY`; không có service nội bộ |
| rust-api | Chưa có | Phần lớn route trả `501 not_implemented` |
| Webhook ra ngoài | Chưa kiểm chứng | Service Go có mã nguồn nhưng chưa có test đầu-cuối với hệ thống thật |

## Kiểm thử

Số test hiện rất ít: `packages/wms-engine/src/index.spec.ts`,
`api/api-gateway/src/**/*.spec.ts`, `workers/ai-worker/tests/*.test.ts`. Không có
số liệu coverage và không có e2e. Phần lớn thay đổi được kiểm tra bằng đọc mã tĩnh
(import, kiểu, đường dẫn route) trước khi build.
