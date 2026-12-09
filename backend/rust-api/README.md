# Rust API — backend duy nhất của SmartLogi

> Trạng thái: **production**. Backend Nest cũ đã gỡ; `rust-api` phục vụ toàn bộ
> `/api/v1/*`, GPS ingest, webhook ra ngoài, AI và outbox dispatcher trong một binary axum.

## Phạm vi

Một binary `smartlogi-api` gánh tất cả:

- `/api/v1/*` — route nghiệp vụ (IAM, WMS, orders, logistics, finance, customer, admin...).
  `routes/contract.rs` là bảng route; `routes/meta.rs` báo `implemented`/`pending`.
- `/api/v1/gps/ingest` + listener UDP `:8091` — nhận điểm GPS thiết bị.
- `/api/v1/inbound/webhooks/*` — webhook nội bộ (SSRF guard, HMAC, idempotency).
- `/api/v1/ai/v1/*` + `/api/v1/routing/solve` — VRP heuristic + dự báo/churn.
- Outbox dispatcher nền — phát event nghiệp vụ (webhook + thông báo).

Rate limit và idempotency webhook giữ trong RAM của tiến trình — đúng cho một instance.
Scale nhiều replica cần store dùng chung (hiện chưa có).

## Cấu trúc

```
backend/rust-api/
├── Cargo.toml                 # workspace
├── rust-toolchain.toml        # pin toolchain
├── Dockerfile                 # multi-stage, chạy cổng 8080
├── .env.example
├── migrations/                # schema chuẩn (sqlx); áp bằng `smartlogi-api --migrate`
├── tests/                     # test RLS đọc/ghi chéo tenant (SQL)
└── crates/
    ├── domain/                # kiểu thuần + Permission/Role (nguồn chuẩn quyền)
    ├── dto/                   # DTO request/response
    ├── infra/                 # pool Postgres, transaction theo tenant (RLS)
    └── api/                   # axum: config, state, auth extractor, routes
        └── src/
            ├── main.rs
            ├── app.rs         # CORS, request-id, trace, timeout, phục vụ tĩnh tuỳ chọn
            ├── bootstrap.rs   # DDL bảng platform idempotent
            ├── config.rs
            ├── error.rs       # envelope lỗi `{ error, message, statusCode }`
            ├── auth.rs        # JWT extractor + kiểm tra quyền
            └── routes/        # mỗi nhóm route một file
```

## Hợp đồng HTTP

- Prefix: `/api/v1`.
- Danh sách: `{ "data": [...], "meta": { "total", "page", "limit" } }`.
- Một bản ghi: `{ "data": { ... } }`.
- Lỗi: `{ "error": "code", "message": "...", "statusCode": 409 }` — frontend đang đọc
  `message`, nên giữ nguyên.
- Auth: `Authorization: Bearer <jwt>`; claims có `sub`, `email`, `role`, `tenant_id`,
  `tenant_slug`, `permissions`, `exp`.
- Tenant cách ly bằng RLS + `tenant_slug` lấy từ token. Tên schema phải qua
  `infra::safe_schema_name` trước khi dùng.

## Trạng thái route

`routes/meta.rs` liệt kê mọi route của `/api/v1`: route đã port trả dữ liệu thật,
`PENDING` trả `501 not_implemented` **sau khi** JWT được kiểm tra. Danh sách đầy đủ
(implemented / pending / theo module) trả qua `GET /api/v1/meta/routes`.

- `GET /api/v1/health`, `GET /api/v1/health/ready`, `GET /api/v1/meta/routes`
- AI (`ai.rs`): `POST /api/v1/logistics/trips/optimize`,
  `POST /api/v1/logistics/trips/:id/optimize`, `GET /api/v1/logistics/drivers/ranking`,
  `GET /api/v1/logistics/vehicles/fuel/predict`, `POST /api/v1/forecast`,
  `GET /api/v1/customers/scoring`, `GET /api/v1/anomalies`,
  `POST /api/v1/ai-insights/decide`, `POST /api/v1/admin/ai-insights/:id/decision`.

Mọi path còn lại cũng đã khai báo — trả `501` phục vụ ước tính tiến độ chuyển đổi,
không phải lỗi runtime. Khi một module được port xong, route rời khỏi `PENDING`.

## Chạy trên host

Backend và portal chạy bằng Docker Compose trên
host triển khai.

```bash
docker compose up -d --build rust-api
```

Kiểm tra:

```bash
curl -s localhost:8082/api/v1/health
curl -s localhost:8082/api/v1/meta/routes
```

## Kiểm thử

`domain`, `dto`, `infra` và `api` đều có unit test cho:

- tên schema tenant: `safe_schema_name` (XSS/vấn đề tên table);
- map trạng thái đơn: `OrderStatus::can_move_to` + `STATUS_ORDER` tiến mỗi lần
  một trạng thái, không cho lùi;
- phân quyền theo vai trò: `Claims::allows`, quyền ngắn nhất và wildcard scope;
- quyền của mỗi vai trò đều thuộc `Permission::ALL` và mỗi quyền tenant được cấp
  cho ít nhất một vai trò;
- đối soát COD đúng/lệch;
- cách ly tenant: token tenant A không đọc được dữ liệu tenant B.

Khi thêm module, thêm test cho mỗi điều kiện trên. Unit test chạy bằng
`cargo test --workspace`; cổng tĩnh SQL ↔ schema nằm trong `scripts/rust/sql-*.mjs`.

## Biến môi trường

Xem `.env.example`. Bắt buộc: `DATABASE_URL`, `JWT_SECRET` (≥ 32 ký tự ở production).
`ALLOWED_ORIGINS` phải được đặt ở production; để trống chỉ dành cho development.
