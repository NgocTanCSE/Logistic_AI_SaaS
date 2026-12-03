# SmartLogi AI SaaS — tài liệu kỹ thuật

SmartLogi là nền tảng quản lý kho (WMS) và điều vận (TMS) nhiều khách thuê, viết
bằng TypeScript (NestJS + Next.js), Go và Rust. Tài liệu này mô tả **đúng trạng
thái mã nguồn hiện tại**, không mô tả kiến trúc dự kiến.

---

## 1. Kiến trúc thật

```
4 portal Next.js + 1 app Expo
        │
        ▼
api/api-gateway (NestJS, :3000)  ← auth ở edge, rate limit, proxy
        │
        ├── backend/core-api (NestJS modular monolith, :8081, prefix /api/v1)
        │      modules: iam, wms, orders, logistics, customer, notification
        ├── backend/gps-ingestion-service (Go, UDP :8091 + HTTP :8090)
        ├── backend/webhook-service (Go, :8092)
        └── workers/ai-worker (Cloudflare Worker: VRP heuristic + gọi LLM)
```

- **core-api** là một ứng dụng NestJS duy nhất (không phải microservice). Toàn bộ
  route nghiệp vụ nằm dưới `/api/v1/*`.
- **api-gateway** là NestJS proxy, không phải Kong/APISIX/Envoy. Bảng định tuyến
  `ROUTE_RULES` khớp longest-prefix trên ranh giới segment; nó phủ mọi prefix
  `@Controller` của core-api, kể cả 2 prefix RMA khai báo bằng `@Controller()` rỗng
  (`/api/v1/return-requests`, `/api/v1/return-reasons`).
- **gps-ingestion-service** (Go) chỉ phụ thuộc `pgx` và PostgreSQL/PostGIS. Không
  dùng Redis, không dùng Kafka; nhận bản tin UDP rồi ghi vào DB.
- **webhook-service** (Go) phát webhook ra hệ thống ngoài (có dùng Redis cho
  retry/queue).
- **ai-worker** là Cloudflare Worker (Hono). Giải VRP bằng heuristic JS và gọi
  model qua Workers AI; nếu không có `AI` binding/key thì thử OpenAI, cuối cùng trả
  kết quả fallback tất định.
- **backend/rust-api** là workspace axum đang được port dần. Phần lớn handler
  hiện trả `501 not_implemented`.
- **Không có** Kong, OR-Tools, OSRM hay service Python trong repo. Gateway là
  NestJS; VRP là heuristic JS.

---

## 2. Trạng thái thật

### Chạy được (đã có mã nguồn hoạt động)

| Hạng mục | Ghi chú |
|---|---|
| core-api | Auth, tenant, WMS (bin/task/wave/inventory/cycle-count), orders, logistics (trip/vehicle/driver/geofence/COD/finance), customer, notification |
| RLS theo tenant | `SET LOCAL search_path` + GUC `app.tenant_id`; role `smartlogi_app` là NOSUPERUSER/NOBYPASSRLS |
| Outbox | `OutboxEvent` + dispatcher trong core-api, migration `20240617000000_outbox_events` |
| Optimistic lock | Tăng `version` khi trừ allocation tồn kho (waves.service) |
| Gateway | Proxy theo longest-prefix (ranh giới segment), verify JWT ở edge, rate limit (Redis, fallback in-memory), circuit breaker. Bảng route phủ hết prefix `@Controller` của core-api |
| Mock layer portal | tenant/customer/pack-station có `src/lib/mock/` (seed, ghi, reset, giả lập lỗi); admin dùng `local-store.ts` |
| gps-ingestion / webhook | Go, có Dockerfile riêng trong repo; chưa có e2e với hệ thống ngoài |

### Mock hoặc một phần

| Hạng mục | Thực tế |
|---|---|
| Dữ liệu 4 portal | `docker compose` build với `NEXT_PUBLIC_DATA_SOURCE=api`; deploy tĩnh dùng `mock`. Admin portal luôn dùng `local-store.ts`. Biến được nhúng lúc build |
| VRP | Heuristic nearest-neighbour + capacity insertion + 2-opt, khoảng cách haversine × 1.41, không có time window; capacity tính theo `demand` (mặc định 0 nếu không truyền), không phải kg/m³ |
| Dự báo / AI | Gọi LLM qua Workers AI (`AI` binding); nếu không có thì thử OpenAI (`OPENAI_API_KEY`), cuối cùng là hàm tất định. Không có model ML huấn luyện |
| Email / SMS / push | Provider mặc định `console` — chỉ log, không gửi thật |
| Geocoding | `GeocodingService` gọi Nominatim (OpenStreetMap) trước, rồi Google Geocoding nếu có `GOOGLE_GEOCODING_API_KEY`; kết quả phụ thuộc mạng ngoài, không có service nội bộ, không có ma trận đường thật |

### Chưa có / trả 501

| Hạng mục | Thực tế |
|---|---|
| rust-api | Hầu hết route trả `501 not_implemented`; đang port từng phần |
| VRP nâng cao | Chưa có ràng buộc khung giờ, tải trọng thực tế (kg/m³), ma trận đường đi thật |
| Đóng gói (pack station) | Core-api chỉ có `GET/POST /api/v1/inventory/ops/pack-log`; `/api/v1/packing-sessions*` (alias `/wms/*`) chưa có nên luồng đầy đủ chỉ chạy ở mock |

---

## 3. Chạy bằng Docker Compose

Cần file `.env` (copy từ `.env.example`) với tối thiểu `POSTGRES_PASSWORD` và
`JWT_SECRET`. Seed **không** tự chạy (`SEED_ON_START=false`): đặt `SEED_ON_START=true`
và cấp `SEED_SUPER_ADMIN_PASSWORD` / `SEED_TENANT_PASSWORD` nếu muốn có dữ liệu mẫu.
Seed không còn mật khẩu hardcode.

Địa chỉ service nội bộ: gateway đọc `CORE_API_URL` (mặc định `http://core-api:8081`),
core-api và 2 service Go dùng chung `POSTGRES_*`/`APP_DB_USER`.

```bash
cp .env.example .env   # điền POSTGRES_PASSWORD, JWT_SECRET
docker compose up -d --build
```

Cổng: gateway `3000`, admin `4001`, tenant `4002`, customer `4003`,
pack-station `4004`, proxy gộp `8080`. Proxy này định tuyến theo host
(`admin.localhost:8080`, `tenant.localhost:8080`, ...), không theo path.

---

## 4. Chế độ dữ liệu

`NEXT_PUBLIC_DATA_SOURCE` nhận `api` (mặc định của `docker compose`) hoặc `mock`
(deploy tĩnh như Vercel Hobby).

Vì Next.js nhúng biến `NEXT_PUBLIC_*` vào bundle **lúc build**, đổi chế độ phải
build lại image (đặt trong `build.args` của `docker-compose.yml`); đặt biến ở
`environment:` runtime không có tác dụng với trình duyệt.

---

## 5. Kiểm thử

Số test hiện có rất ít: `packages/wms-engine/src/index.spec.ts`,
`api/api-gateway/src/**/*.spec.ts`, `workers/ai-worker/tests/*.test.ts`. Không có
số liệu coverage. Mọi thay đổi UI/route hiện được kiểm tra tĩnh (đọc import,
kiểu, đường dẫn) chứ không có e2e.
