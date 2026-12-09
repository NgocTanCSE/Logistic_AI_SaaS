# SmartLogi AI SaaS — tài liệu kỹ thuật

SmartLogi là nền tảng quản lý kho (WMS) và điều vận (TMS) nhiều khách thuê, viết bằng Rust
(axum + Leptos). Tài liệu này mô tả **đúng trạng thái mã nguồn hiện tại**.

---

## 1. Kiến trúc thật

```
5 portal Leptos (wasm, nginx tĩnh)   tenant / customer / pack / admin / driver (PWA)
        │  /api/  (cùng origin, nginx proxy)
        ▼
backend/rust-api (axum, :8080 nội bộ / :8082 ra host)
        │  - /api/v1/*           toàn bộ route nghiệp vụ
        │  - /api/v1/gps/ingest  + UDP :8091
        │  - /api/v1/inbound/webhooks/*
        │  - /api/v1/ai/v1/*     + /api/v1/routing/solve
        │  - outbox dispatcher nền (webhook + thông báo)
        ▼
Postgres/PostGIS  (một schema `public` + row-level-security theo tenant_id)
+ S3 (LocalStack) — ảnh POD / chữ ký
```

- **rust-api** là backend duy nhất. GPS ingest, webhook ra ngoài, AI (VRP + dự báo) và
  outbox dispatcher đều nằm trong cùng binary (trước đây là 2 service Go + 1 Cloudflare Worker).
- **Không có** gateway Node, backend Nest, Redis, Kafka hay service Python trong đường chạy.
  Rate limit và idempotency webhook giữ trong RAM của tiến trình — đúng cho một instance.
- Schema DB nằm ở `backend/rust-api/migrations` và áp bởi chính binary Rust
  (`smartlogi-api --migrate`) qua container `db-migrator`; không còn Node/Prisma.
- Vai trò + quyền là hằng trong `backend/rust-api/crates/domain/src/auth.rs`
  (`Role`, `Permission`), seed ghi thẳng vào `custom_roles`/`role_permissions`.
- Realtime dùng SSE `GET /api/v1/events` (thay socket.io); cron dọn thông báo 00:00 và tổng
  hợp giao hàng 06:00 chạy trong tiến trình.

---

## 2. Trạng thái thật

### Có mã nguồn hoạt động

| Hạng mục | Ghi chú |
|---|---|
| rust-api | `/api/v1/*` — 287/287 route hợp đồng có handler thật; `pending` rỗng |
| GPS ingest | `/api/v1/gps/ingest` (HTTP) + listener UDP `:8091` |
| Webhook ra ngoài | `routes/webhook.rs`: chặn SSRF, HMAC, retry backoff, idempotency |
| AI | `routes/ai.rs`: VRP heuristic + dự báo/churn; gọi LLM nếu có key, fallback tất định |
| Outbox | `OutboxEvent` + dispatcher trong tiến trình; migration `20240617000000_outbox_events` |
| RLS theo tenant | `SET LOCAL search_path` + GUC `app.tenant_id`; role `smartlogi_app` là NOSUPERUSER/NOBYPASSRLS |
| 5 portal Leptos | tenant / customer / pack / admin / driver (PWA); wasm tĩnh, gọi API cùng origin |

### Một phần / giới hạn

| Hạng mục | Thực tế |
|---|---|
| VRP | Heuristic nearest-neighbour + capacity insertion + 2-opt, khoảng cách haversine × 1.41, không có time window; capacity theo `demand`, không phải kg/m³ |
| Dự báo / AI | Gọi LLM khi có key; thiếu key thì dùng hàm tất định. Không có model ML tự huấn luyện |
| Email / SMS / push | Provider mặc định `console` — chỉ log, không gửi thật nếu thiếu cấu hình |
| Geocoding | Nominatim trước, rồi Google Geocoding nếu có key; phụ thuộc mạng ngoài |
| Scale ngang | Rate limit + idempotency trong RAM: nhiều replica cần store dùng chung (chưa có) |

---

## 3. Chạy bằng Docker Compose

Cần file `.env` (copy từ `.env.example`) với tối thiểu `POSTGRES_PASSWORD` và `JWT_SECRET`.
Seed **không** tự chạy (`SEED_ON_START=false`): đặt `SEED_ON_START=true` và cấp
`SEED_SUPER_ADMIN_PASSWORD` / `SEED_TENANT_PASSWORD` nếu muốn có dữ liệu mẫu.

```bash
cp .env.example .env   # điền POSTGRES_PASSWORD, JWT_SECRET
docker compose up -d --build
```

Cổng: `rust-api` `8082` (HTTP) và `8091/udp` (GPS); các portal `admin-web` `4201`,
`tenant-web` `4202`, `customer-web` `4203`, `pack-web` `4204`, `driver-app` `4100`.
Mỗi portal proxy `/api/` nội bộ sang `rust-api:8080`.

---

## 4. Nguồn dữ liệu của portal

`NEXT_PUBLIC_DATA_SOURCE` nhận `api` (mặc định) hoặc `mock`. Biến được đọc lúc `trunk build`
(`option_env!`), nên đổi giá trị phải build lại wasm/image; đặt ở runtime không có tác dụng.
`mock` nhúng dữ liệu mô phỏng vào wasm cho bản demo tĩnh không có backend.

---

## 5. Kiểm thử

```bash
cargo fmt   --manifest-path backend/rust-api/Cargo.toml --all -- --check
cargo clippy --manifest-path backend/rust-api/Cargo.toml --all-targets -- -D warnings
cargo test  --manifest-path backend/rust-api/Cargo.toml
```

Cộng thêm cổng tĩnh SQL ↔ migration (`node scripts/rust/sql-*.mjs` — chỉ đọc file, không cần cài gì) và test RLS
(`backend/rust-api/tests/tenant-isolation.sql`) trên DB đã migrate.
`.github/workflows/verify.yml` chạy toàn bộ các cổng này. Không có số liệu coverage, không có e2e.

---

## 6. Realtime + cron (thay socket.io và @nestjs/schedule)

| Trước (Nest) | Nay (Rust) |
|---|---|
| socket.io `/notifications`, room `tenant:*`/`user:*` | `GET /api/v1/events` — SSE, lọc theo tenant/user trong JWT |
| `@Cron(EVERY_DAY_AT_MIDNIGHT)` dọn notification > 30 ngày | `cron::cleanup_notifications`, 00:00 giờ tenant |
| `@Cron(EVERY_DAY_AT_6AM)` tổng hợp giao hàng hôm qua | `cron::daily_summary`, 06:00 giờ tenant |

- SSE chỉ đi qua middleware `authenticate` (không `tenant_scope`) để stream dài
  không giữ transaction/row lock. nginx tắt `proxy_buffering` cho đúng route này.
- Frontend: `shared::events::subscribe` đọc stream bằng `fetch` + Bearer (không
  dùng `EventSource` để tránh đưa token vào query string/log). Badge thông báo
  nằm trên nav tenant portal.
- Cron và kênh phát nằm trong tiến trình: một instance thì đúng; nhiều replica
  cần bus dùng chung (Redis/NATS) — hiện chưa có.
