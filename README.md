# SmartLogi

SmartLogi là nền tảng quản lý kho (WMS) và điều vận (TMS) nhiều khách thuê: mỗi doanh
nghiệp logistics có một tenant riêng, dùng chung backend nhưng dữ liệu tách theo
row-level-security. Repo gồm một backend Rust (axum) duy nhất, năm portal Leptos (wasm, CSR)
gồm 4 portal web và app tài xế PWA. Schema/migration và seed cũng chạy bằng chính binary
Rust — không còn Node, Prisma, ts-node hay gateway Nest trên đường chạy.

## Cấu trúc thư mục

```
frontend/rust-web                    Lepton CSR: 4 portal web + app tài xế (PWA)
                                     crates/{tenant,customer,pack,admin,driver}
backend/rust-api                     BACKEND DUY NHẤT — Rust workspace (axum):
                                     API /api/v1 + GPS ingest + webhook + AI + outbox
backend/rust-api/migrations          migration SQL (sqlx) — nguồn chuẩn schema
backend/rust-api/crates/domain       vai trò + quyền (nguồn chuẩn), trạng thái đơn
backend/rust-api/tests               test RLS đọc/ghi chéo tenant
packages/ui-tokens                   token màu/font + preset Tailwind cho rust-web
```

## Chạy bằng Docker Compose

Cần Docker + Docker Compose. Tạo `.env` từ template rồi điền tối thiểu hai biến:

```bash
cp .env.example .env
# POSTGRES_PASSWORD=...   (bắt buộc)
# JWT_SECRET=...          (bắt buộc)
docker compose up -d --build
```

Stack mặc định:

| Cổng | Thành phần |
|---|---|
| 8082 (HTTP) / 8091 (UDP) | rust-api — toàn bộ `/api/v1` + GPS ingest |
| 4201 | admin-web |
| 4202 | tenant-web |
| 4203 | customer-web |
| 4204 | pack-web |
| 4100 | driver-app (PWA) |
| 5434 | postgres (PostGIS) |
| 4566 | s3 (LocalStack) |

Mỗi portal là container tĩnh tự đủ: nginx phục vụ wasm và proxy `/api/` sang `rust-api:8080`,
nên API cùng origin (không CORS) và không cần gateway.

Redis và Kafka/Zookeeper là **tuỳ chọn**: mặc định chỉ dựng `rust-api` + 5 portal +
Postgres + S3. Khi chạy nhiều replica thì bật Redis (idempotency/khoá cron dùng chung);
khi cần consumer ngoài đọc topic thật thì bật `docker compose --profile events-bus up -d`.

CSS của portal sinh bằng binary Tailwind tĩnh (`frontend/rust-web/scripts/tailwind.sh`); không
cần npm/pnpm. `styles/app.css` được commit nên image build không phải tải gì thêm.

`db-migrator` dùng chính image `rust-api` với `smartlogi-api --migrate` (và `--seed` khi
`SEED_ON_START=true`). Không còn Node/Prisma/ts-node. DB đã tạo bởi Prisma được **adopt** tự
động: version trong `_prisma_migrations` được ghi sang `_sqlx_migrations`, nên baseline không
chạy lại.

Seed **không** chạy mặc định. Muốn có dữ liệu mẫu, đặt `SEED_ON_START=true` và cấp
`SEED_SUPER_ADMIN_PASSWORD`, `SEED_TENANT_PASSWORD` (production sẽ lỗi nếu thiếu). Không có
mật khẩu seed hardcode trong mã.

## Nguồn dữ liệu của portal

`NEXT_PUBLIC_DATA_SOURCE=api|mock`.

- `api` (mặc định): gọi `/api/v1` qua chính origin của portal (nginx proxy sang rust-api).
- `mock`: dữ liệu mô phỏng nhúng trong wasm, cho bản demo tĩnh không backend.

Biến được `trunk build` đọc qua `option_env!` và nhúng vào wasm **lúc build**; đổi chế độ phải
build lại image (`docker compose build --no-cache tenant-web`). Đặt ở `environment:` lúc chạy
container **không có tác dụng**.

## Thật / Mock / Giới hạn

Không có Kong, OR-Tools, OSRM, Redis, Kafka hay service Python trong đường chạy. Bảng dưới đây
mô tả trạng thái mã nguồn, không phải số liệu đo.

| Hạng mục | Loại | Trạng thái |
|---|---|---|
| RLS + schema `public` theo tenant | Thật | `search_path` + `app.tenant_id`, role app `NOBYPASSRLS` |
| Outbox sự kiện | Thật | Bảng `OutboxEvent` + dispatcher trong tiến trình, retry backoff |
| Optimistic lock | Thật | Cột `version` khi trừ tồn kho (waves) |
| rust-api route | Đủ chức năng | `/api/v1` route nghiệp vụ + GPS ingest + webhook + AI; route chưa port trả 501 |
| 5 portal Leptos | Thật | wasm tĩnh, gọi API cùng origin; chế độ `mock` cho demo tĩnh |
| VRP | Một phần | Heuristic nearest-neighbour + chèn theo sức chứa + 2-opt, haversine × 1.41, **không có time window**, capacity theo `demand` chứ không phải kg/m³ |
| Dự báo / AI | Một phần | Gọi LLM khi có key, cuối cùng là hàm tất định. Không có model tự huấn luyện |
| Email / SMS / push | Một phần | Provider `console` (chỉ log) nếu không cấu hình SendGrid/Twilio/FCM |
| Định tuyến / bản đồ | Một phần | Toạ độ thật; khoảng cách VRP là haversine × 1.41, không có OSRM hay ma trận đường thật |
| Geocoding | Một phần | Nominatim (OpenStreetMap) trước, Google Geocoding nếu có key; không có service nội bộ |
| Scale ngang | Chưa có | Rate limit + idempotency trong RAM của tiến trình; nhiều replica cần store dùng chung |

## Kiểm thử

```bash
# Rust backend
cargo fmt    --manifest-path backend/rust-api/Cargo.toml --all -- --check
cargo clippy --manifest-path backend/rust-api/Cargo.toml --all-targets -- -D warnings
cargo test   --manifest-path backend/rust-api/Cargo.toml

# Cổng tĩnh SQL ↔ schema.prisma (không cần DB)
node scripts/rust/sql-columns-exist.mjs
node scripts/rust/sql-insert-columns.mjs
node scripts/rust/sql-returning-alias.mjs

# Portal wasm (một portal)
cd frontend/rust-web && ./build.sh tenant
```

`.github/workflows/verify.yml` chạy các job Rust (fmt/clippy/test), build wasm cho 5 portal,
cổng tĩnh SQL ↔ migration, và test RLS thật trên PostGIS
(`backend/rust-api/tests/tenant-isolation.sql`, gồm cả đọc và ghi chéo tenant).
Không có số liệu coverage và không có e2e.
