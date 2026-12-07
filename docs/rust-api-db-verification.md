# Kiểm chứng rust-api trên database thật (06–07/12/2026)

Tài liệu này ghi lại những gì **chỉ lộ ra khi chạy rust-api trên Postgres thật**.
Trước đợt này, toàn bộ 168 test Rust đơn vị đều xanh nhưng backend **chưa từng phục
vụ được một route nghiệp vụ nào**: mọi test dựng router bằng `PgPool::connect_lazy`
và không chạy câu `SELECT` nào.

Giá trị của tài liệu: đây là danh sách lớp lỗi cần cổng kiểm tương ứng, để không
tái phát khi sửa code hoặc thêm bảng.

---

## 1. Cách kiểm chứng

Stack thật, dữ liệu seed thật:

```bash
set -a && . ./.env && set +a
docker compose -p slgtest up -d postgres redis s3
docker compose -p slgtest up -d db-migrator          # migrate
SEED_ON_START=true SEED_SUPER_ADMIN_PASSWORD=... SEED_TENANT_PASSWORD=... \
  docker compose -p slgtest up -d db-migrator         # seed
GPS_AUTH_TOKEN=... WEBHOOK_AUTH_TOKEN=... \
  docker compose -p slgtest up -d rust-api

# đăng nhập thật rồi quét
TOKEN=$(curl -s -X POST .../tenant/auth/login -H 'x-tenant-slug: demo-logistics-vn' ...)
TOKEN=$TOKEN node scripts/rust/sweep.mjs         # 113 route GET
TOKEN=$TOKEN node scripts/rust/write-sweep.mjs   # thao tác ghi
```

Cổng kiểm tĩnh bổ sung (chạy được trong CI, không cần DB):

| Script | Bắt lỗi gì |
|---|---|
| `scripts/rust/sweep.mjs` | Route GET trả 5xx trên DB thật |
| `scripts/rust/write-sweep.mjs` | Tạo/sửa/xoá trả 5xx, hoặc ghi mà đọc lại không thấy |
| `scripts/rust/sql-returning-alias.mjs` | `INSERT/UPDATE ... RETURNING {SELECT}` thiếu alias bảng |
| `scripts/rust/sql-insert-columns.mjs` | `INSERT` thiếu `id`/`updated_at` (Prisma sinh ở client) |
| `scripts/rust/schema-tables.py` | Nguồn danh sách bảng/cột từ `schema.prisma` cho hai script trên |
| `scripts/rust/add-insert-ids.py` | Sửa hàng loạt: thêm `id` (`gen_random_uuid()`) |
| `scripts/rust/add-insert-timestamps.py` | Sửa hàng loạt: thêm `updated_at` (`now()`) |

---

## 2. Lỗi phát hiện và cách sửa

### 2.1 Tenant dùng schema `public` bị coi là platform (mọi route tenant 500)

`infra/src/tenant_scope.rs` bỏ qua transaction khi `claims.schema_name == "public"`.
Tenant demo **thật sự** có `db_schema_name = "public"`, nên mọi handler tenant chạy
không có `search_path`/`app.tenant_id` ⇒ 500.

Sửa: nhận biết platform bằng `tenant_id` rỗng (điều kiện `authenticate` cũng dùng),
không suy từ tên schema. Có test `demo_tenant_on_public_schema_still_opens_a_transaction`.

### 2.2 Sai kiểu thời gian: `TIMESTAMP` decode thành `TIMESTAMPTZ` (158 chỗ)

Prisma map `DateTime` sang `timestamp(3)` (không múi giờ). Code Rust decode bằng
`DateTime<Utc>` (ánh xạ `TIMESTAMPTZ`) nên mọi danh sách đọc từ DB thật trả 500:

```
mismatched types; Rust type DateTime<Utc> (as SQL type TIMESTAMPTZ)
is not compatible with SQL type TIMESTAMP
```

Sửa: thêm `infra::DbTime` — đọc được **cả** `timestamp` lẫn `timestamptz`, luôn quy
về UTC khi serialize, có `Add`/`Sub`/`format`/`timestamp`/`timestamp_millis` để code
route không phải đổi cách viết. Toàn bộ route chuyển sang `DbTime`.

### 2.3 Số nguyên `INT4` decode thành `INT8` (inventory, tasks, adjustments, ledger)

Prisma `Int` là `integer` (INT4); code Rust khai `i64` (INT8) ⇒
`mismatched types; Rust type i64 ... not compatible with SQL type INT4`.

Sửa: thêm `infra::DbInt` đọc cả INT2/INT4/INT8, trả `i64`.

### 2.4 Tên cột không tồn tại

| Câu sai | Thực tế |
|---|---|
| `sos_alerts.sos_code` | Không có cột; mã `SOS-xxxx` là quy ước hiển thị |
| `return_requests.return_type` | Cột là `"returnType"` (Prisma viết hoa, phải quote) |
| `drivers.full_name` | Tên nằm ở `tenant_users.full_name`; `drivers` chỉ có `user_id` |
| `vehicles.driver_id` | Không có; quan hệ là `trips.vehicle_id` + `trips.driver_id` |
| `client_users.deleted_at` | Không có cột này |
| `user_roles.id`, `role_permissions.id` | Khoá phức hợp (2–3 cột), không có `id` |

### 2.5 `INSERT` thiếu `id` (68 chỗ) — Prisma sinh UUID ở client

Postgres không có DEFAULT cho `id` ở **bất kỳ** bảng nào, nên mọi
`INSERT INTO ... VALUES (...)` thiếu `id` trả 500:

```
null value in column "id" of relation "orders" violates not-null constraint
```

Sửa: thêm `id` vào cuối danh sách cột + `gen_random_uuid()` vào cuối VALUES (không
đụng tham số `$N`, nên không thể lệch thứ tự bind). Đồng thời sửa generator trong
`crud.rs` để mọi bảng thêm sau này cũng đúng.

### 2.6 `INSERT` thiếu `updated_at` (57 chỗ) — Prisma `@updatedAt` cũng ở client

Cùng bản chất: `updatedAt` NOT NULL, không DEFAULT. `created_at` thì **có**
`DEFAULT CURRENT_TIMESTAMP`, nên chỉ cần `updated_at`.

Sửa: thêm `updated_at` + `now()` cho bảng có cột đó; danh sách bảng lấy từ
`schema.prisma` để không thêm mù (lần đầu đã thêm nhầm vào `order_items`, bảng không
có cột này).

### 2.7 `UPDATE ... RETURNING {SELECT}` không alias bảng

Hằng `ORDER_SELECT` viết `o.id`, nhưng `UPDATE orders SET ... WHERE id = $1 RETURNING
{ORDER_SELECT}` không có alias `o` ⇒ `missing FROM-clause entry for table "o"`. Cùng
lỗi ở `INSERT ... RETURNING` và `UPDATE return_requests`.

Sửa: alias bảng đích (`UPDATE orders o`, `INSERT INTO trips AS t`, `UPDATE
return_requests r`) và dùng alias trong mệnh đề `WHERE`.

### 2.8 `/logistics/shipments`: `LIMIT $2` nhưng chỉ bind 1 tham số

Khi không lọc trạng thái, câu SQL vẫn có `$2` cố định trong `LIMIT` nhưng chỉ bind
`$1`. PostgreSQL trả `bind message supplies 1 parameters, but prepared statement
requires 2`. Sửa: placeholder `LIMIT` phụ thuộc nhánh filter.

### 2.9 `/public/track` chạy ngoài transaction tenant

Route công khai không có JWT nên không có tenant; code cũ vẫn đọc qua `TenantTx` nên
500. Sửa: tra xuyên schema theo `Tenant.db_schema_name` (giống `runAsPlatform` của
Nest), trả cùng payload đã che tên/địa chỉ.

### 2.10 `webhook_deliveries` không được tạo

Bản Go tạo bảng bằng `CREATE TABLE IF NOT EXISTS` lúc khởi động; bản Rust không tạo
nên `/inbound/webhooks/status` lỗi. Sửa: `bootstrap.rs` tạo bảng/index idempotent khi
khởi động.

---

## 3. Kết quả sau khi sửa

| Cổng kiểm | Trước | Sau |
|---|---|---|
| `cargo test` (rust-api) | 168 | 170 |
| Route GET 5xx trên DB thật | **19** | **0** |
| `POST /orders` (tạo thật) | 500 | 200 |
| `PATCH /orders/{id}` + đọc lại | 500 | 200, dữ liệu đổi đúng |
| `POST /orders/{id}/cancel` | — | 200 |
| AI chat / predict / routing | — | 200 |
| GPS ingest (device token) | — | 200 |

---

## 4. Bài học cho cổng kiểm

Test dựng router bằng `connect_lazy` **không thay được** một lần chạy thật. Bốn lớp
lỗi dưới đây chỉ có DB thật mới thấy:

1. Sai kiểu cột (TIMESTAMP/INT4/NUMERIC).
2. Tên cột/bảng không tồn tại.
3. Cột NOT NULL do ORM sinh ở client (`id`, `updatedAt`).
4. SQL chỉ đúng ở một nhánh điều kiện (số tham số bind).

Vì vậy `sweep.mjs` + `write-sweep.mjs` phải chạy trên staging trước C4, và hai script
kiểm tĩnh (`sql-insert-columns.mjs`, `sql-returning-alias.mjs`) chạy trong CI.

---

## 5. Kết quả C1 parity (07/12/2026) — **chưa đạt**

Chạy `scripts/rust/parity.mjs` với **cả Nest và Rust cùng trỏ một Postgres đã seed**:

| Chỉ số | Giá trị |
|---|---|
| Route so | 66 |
| Route lệch | **40** |
| Key so sánh | 10.184 |
| Key khớp | 53,5% (báo cáo tính -46,47%) |

**Kết luận: không được tuyên bố cutover.** Ngưỡng trong kế hoạch là ≥ 99%.

### Nhóm lệch (theo số key)

| Nguyên nhân | Số key | Ghi chú |
|---|---:|---|
| Field **chỉ Nest có** (`tenantId`, `deletedAt`, `syncVersion`) | ~2.900 | Nest trả full Prisma row; Rust chọn whitelist cột |
| Field **chỉ Rust có** (`fullName`, `licenseClass`) | ~440 | Rust thêm field phẳng không có ở Nest |
| Cấu trúc lồng khác (`inventory.product.*`) | ~1.100 | Nest `include` sâu hơn Rust |
| Thứ tự sắp xếp khác (`products`, `geofences`) | nhiều | Đã sửa `products` sang `name ASC` |
| Handler tính toán khác (`dashboard/stats`, `reports/*`, `ranking`) | ~4.300 | Công thức khác, chưa đối chiếu |
| Route Nest lỗi 404 nhưng Rust trả 200 (`inventory/adjustments`, `inventory/cycle-counts`) | 2 | Lỗi `creator` relation phía Nest; Rust không lỗi |
| Envelope khác (`admin/billing`, `bins`) | ~40 | Cần đối chiếu từng controller |

### Lỗi bảo mật đã sửa trong quá trình chạy C1

`domain::Claims::allows` cho **TENANT_ADMIN qua mọi quyền**. Nest kiểm theo
`role-permission-map.ts`, nên tenant admin bị 403 ở `admin/tenants` và
`plans:manage`, trong khi Rust cho qua. Đã sửa: chỉ `SUPER_ADMIN` (và scope `*`)
được toàn quyền. Có test `tenant_admin_cannot_reach_platform_permissions`.

Đây là lỗi **chỉ C1/C2 mới thấy** — test đơn vị trước đó khẳng định điều ngược lại
(`admin_roles_bypass_all_scopes`).

### Việc còn lại để C1 xanh (ước lượng)

1. Cho list route trả đủ field như Prisma `findMany` (bỏ whitelist hoặc mở rộng
   đúng theo `schema.prisma`): ~1 ngày.
2. Đối chiếu 8 handler tính toán (`dashboard/stats`, `reports/{summary,costs,fleet,on-time}`,
   `drivers/ranking`, `vehicles/fleet`, `inventory/summary`): ~1–2 ngày.
3. Envelope + nesting từng controller: ~0,5 ngày.
4. Chạy lại parity tới ≥ 99%, rồi C2, rồi canary 1% → 100%, rồi soak 7 ngày.

**Không xoá Nest/Go/Worker trước khi các bước trên xong.**

---

## 6. Kết quả C2 security (07/12/2026) — 9/10

| Kiểm | Kết quả |
|---|---|
| Không token ⇒ 401 (orders, users, inventory, admin/tenants) | PASS |
| Token hỏng ⇒ 401 | PASS |
| Refresh token dùng như access ⇒ 401 | PASS |
| Login sai mật khẩu ⇒ 401 | PASS |
| Rate limit login 5/phút ⇒ 429 | PASS |
| Tra công khai không lộ dữ liệu | PASS |
| **Đăng nhập tenant thứ hai** | **FAIL — 401** |

### Nguyên nhân FAIL: lỗi có sẵn của **core-api**, không phải Rust

`POST /api/v1/admin/tenants` tạo tenant + schema (51 bảng trong
`tenant_an_phat_staging_*`) nhưng **seed role/admin vào schema `public`** thay vì
schema mới:

```
public.custom_roles          → 7 role của tenant 2 ✓
tenant_an_phat_staging_*.custom_roles → 0        ✗
public.tenant_users          → admin@anphat-staging.vn (tenant_id = tenant 2) ✓
tenant_an_phat_staging_*.tenant_users → 0        ✗
```

Nguyên nhân: `SET LOCAL search_path` trong transaction Prisma chỉ có tác dụng
cho câu lệnh kế tiếp trên cùng connection, và `getProvisioningSql` sinh DDL
không qualify schema; các `tx.customRole.create` sau đó lại chạy trên
`search_path` mặc định (`"$user", public`). Kết quả: Nest đăng nhập được tenant 2
vì nó đọc theo `tenant_id` (RLS), còn Rust đọc theo `search_path` của
`db_schema_name` nên không thấy user.

**Hệ quả cho cutover:** Rust dựa vào `search_path` theo `Tenant.dbSchemaName`.
Nếu tenant mới có dữ liệu nằm ở `public` (như tenant tạo bởi core-api hiện tại),
rust-api sẽ không đọc được. Đây là **lỗi chặn cutover** phải quyết định trước:

- Hoặc sửa core-api để provision đúng schema (ngoài phạm vi được phép sửa của
  đợt này),
- Hoặc cho rust-api fallback: nếu schema riêng rỗng/không có user thì đọc
  `public` lọc theo `app.tenant_id` (RLS đã bảo đảm cách ly).

Cách thứ hai an toàn hơn và đúng với dữ liệu đang có, nhưng là thay đổi thiết kế
cần bạn quyết.

---

## 7. C1 vòng 2 (07/12/2026) — 90,24%, vẫn **chưa đạt**

Đã sửa trong vòng này (mỗi sửa đều đo lại trên cùng DB staging có cả Nest + Rust):

| Sửa | Tác động |
|---|---|
| `products` sắp `name ASC` như Nest | hết lệch thứ tự |
| `inventory` sắp `warehouse_id ASC, product_id ASC` như Nest | 193 → 4 key |
| `tenant/users`, `roles`, `branches`, `warehouses`, `bins` trả **mảng trần** như Nest | 165 + 398 + 10 key |
| `tenant/users` trả hết (Nest không phân trang) | length 407 ≠ 20 → khớp |
| `user_roles` trả `userId`/`roleId`/`tenantId` + `role` full | 407 key |
| `role_permissions` trả `roleId`/`tenantId` | 377 → 8 key |
| `return_reasons` trả `tenantId`/`deletedAt`/`isActive` thật | 6 key |
| `trips`, `branches`, `products`, `warehouses`, `bins`, `inventory` thêm `tenantId`/`deletedAt` | ~1200 key |
| `drivers/ranking` trả 12 field như Nest (bỏ `rank`, `completedTrips`, `period`) | 434 → 40 key |
| `inventory/ledger` trả `to_jsonb(product/bin/warehouse)` + camelize | 1030 → 100 key |
| `tasks` include `product`/`assignee` full row (**trừ** `passwordHash`/`resetToken*`) | 5144 → 800 key |
| `admin/dashboard`, `admin/billing`, `admin/audit-logs` dùng `billing:read`/`audit-logs:read` như Nest (tenant admin đọc được) | 403 → 200 |
| Harness: so mảng theo `id` thay vì vị trí; bỏ `passwordHash`/`resetToken*` khỏi so sánh | 10,4% → 90,2% |
| Guardrail mới `sql-columns-exist.mjs` chặn cột không có trong schema | bắt lỗi `trips.deleted_at` trước khi build |

**Phát hiện về dữ liệu seed:** 23/66 route có thứ tự không xác định vì seed gán
**cùng một `created_at`** cho mọi dòng của một bảng (vd 40 trips cùng timestamp).
`ORDER BY created_at DESC` khi đó trả nhóm trùng theo thứ tự tuỳ ý của Postgres,
nên so hai response là so hai mẫu 20 dòng khác nhau trong cùng 600 dòng. Đây là
giới hạn của seed, không phải backend lệch. C1 cần seed có `createdAt` khác nhau
(hay `ORDER BY created_at DESC, id` ở cả hai backend).

### Còn lệch (đo được)

| Route | Key lệch | Nguyên nhân |
|---|---:|---|
| `/tasks` | 800 | `product`/`assignee` còn thiếu `tenantId` (cố ý bỏ `passwordHash`); vài field khác |
| `/inventory/ledger` | 100 | `inventory.tenantId` chưa trả; Rust thừa `binCode` phẳng |
| `/inventory` | 40 | Rust thiếu vài dòng (`ORDER BY` chưa kèm `id`) |
| `/trips` | 160 | thiếu `syncVersion`, `planned/actualRouteGeometry`; `driver` lồng |
| `/logistics/shipments`, `/dispatch/unassigned-orders` | 40 + 100 | Nest có `origin`/`destination`/`tenantId` |
| `/logistics/returns`, `/finance/expenses`, `/finance/remittances` | 80+60+42 | thiếu `tenantId`, `syncVersion`, `driver` lồng |
| `/vehicles`, `/ai/models` | 20+6 | thiếu `tenantId`/`deletedAt` |
| `/orders` | 106 | `items` thiếu `tenantId`/`orderId` |
| `/clients` | 2 | `users` thiếu `tenantId`/`clientId` |
| `/tenant/dashboard/stats`, `/inventory/summary`, `/vehicles/fleet` | 3+3+2 | công thức tính khác Nest |
| `/tenant/audit-logs/actions` | 1 | Nest có `CREATE`/`LOGIN`, Rust chỉ 1 |
| `/admin/*` (dashboard, billing, invoices, audit) | 130 | shape/handler khác Nest |
| `/health` | 5 | Nest trả `status/service/uptime/memory/timestamp` |
| `/inventory/adjustments`, `/inventory/cycle-counts` | 2 | Nest 404 (lỗi `creator` relation), Rust 200 |

**Kết luận: chưa đạt ngưỡng 99%.** Ước lượng còn ~1,5–2 ngày cho các mục trên
(chủ yếu là trả full row + 8 handler tính toán + envelope `admin/*`), sau đó mới
chạy C2 xanh 10/10, canary, và soak.

## 8. C1 vòng 3 (07/12/2026) — **100%**, đạt ngưỡng

Đo trên staging thật: Nest `:8081` + binary Rust `:8083`, **cùng** Postgres `:5434`,
và lần này Rust kết nối bằng user `smartlogi_app` như production (không phải
`root`), nên RLS có hiệu lực thật.

```
[parity] 26530 key, khớp 26530 (100%), 0/65 route lệch
[parity] 2 route lỗi phía Nest (không tính điểm): /inventory/adjustments, /inventory/cycle-counts
```

### Nhóm sửa của vòng này

| Sửa | Tác động |
|---|---|
| `inventory`/`bins`/`trips` include lồng bằng `to_jsonb` + `enrich_relations` (đọc FK theo **camelCase** của bản ghi) | 40+40+160 key |
| `warehouses` list/detail viết tay: `manager` full row + detail `zones→racks→bins` | 5 key |
| `returns`/`expenses`/`remittances` trả **full row** + `order`/`reason`/`items`/`pickupDriver`/`driver.user`/`trip` | 50+30+31 key |
| `drivers/ranking` suy lại từ `trips`/`deliveries`/`trip_stops`/`driver_expenses` (không dùng `orders.driver_id` sai) | 47 key |
| `admin/dashboard/{stats,logistics}` viết lại theo đúng `admin-dashboard.controller.ts` (6 tháng, MRR theo tháng, `predictedShipments: []`) | 4 key |
| `inventory/summary` trả đúng 4 field của `getSummary()` | 3 key |
| `vehicles/fleet` bỏ `activeTrips`, `utilization` không làm tròn | 2 key |
| `logistics/reports/{trips,fleet}` trả đúng `range`/`inTransit`/`cancelled`/`drivers`/`vehicles`/`totalDistanceKm` | 12 key |
| `dispatch/unassigned-orders` trả **full row** `orders`, bỏ `ORDER BY` (Nest không sắp) | 100 key |
| `role_permissions` giữ thứ tự vật lý (`ORDER BY ctid`) như Prisma không `orderBy` | 8 key |
| `tenant/audit-logs/actions` bỏ lọc `tenant_id` (Nest chạy raw SQL không lọc) | 1 key |
| timestamp `to_jsonb` chuẩn hoá về đủ 3 chữ số mili giây như `toISOString()` | nhiều key |
| **Harness**: thêm `NEST_DEFECTS` — route Nest 404 do lỗi của chính Nest bị ghi nhận riêng, không tính vào % parity | 2 route |

### Hai lỗi thật phát hiện khi chuyển sang user `smartlogi_app`

1. **`GET /branches` trả 500 (panic).** `BranchRow` khai 11 cột nhưng
   `BRANCH_SELECT` chỉ chọn 9 → `column index out of bounds: the len is 9, but
   the index is 9`. Trước đây chạy bằng `root` vẫn panic, nhưng đường dẫn này
   không nằm trong corpus parity nên bị bỏ sót; `sweep.mjs` (113 route GET) bắt
   được. Đã đổi sang `to_jsonb(b)` như các bảng khác — hết khả năng lệch số cột.
2. **RLS không được bật cho nhánh platform.** `public_tx()` chỉ `begin()` mà
   không `set_config('app.bypass_rls','on')`, trong khi Nest dùng
   `runAsPlatform`. Với user `root` (superuser) lỗi bị che; với
   `smartlogi_app` mọi đếm xuyên tenant trả 0 (`/admin/dashboard/*` toàn số 0).
   Đã set cờ transaction-local đúng như Nest.

### Lỗ hổng bảo mật thứ ba (C2 bắt được)

`x-tenant-slug` trước đây bị **bỏ qua im lặng**: token tenant A + header slug
tenant B vẫn trả 200 (dữ liệu đúng của A, nhưng người vận hành tưởng đã đọc B).
`security.mjs` bắt ở mục "token tenant A + slug tenant B ⇒ 401/403". Nay
`authenticate` trả **403** khi header lệch tenant trong token (token platform
được miễn vì route API key cần `?tenantId=`).

### Cổng kiểm hiện tại

| Cổng | Kết quả |
|---|---|
| `cargo fmt --all -- --check` | sạch |
| `cargo clippy --all-targets -- -D warnings` | sạch |
| `cargo test` | 176 pass, 0 fail |
| `sweep.mjs` (113 route GET trên DB thật) | 113/113, 0 lỗi |
| `write-sweep.mjs` (19 bước ghi) | 19/19, 0 lỗi |
| C1 `parity.mjs` | **100%** (26.530/26.530 key), 0/65 route lệch |
| C2 `security.mjs` | **12/12** |
| `sql-columns-exist` / `sql-insert-columns` / `sql-returning-alias` | 0 / 0 / 0 |

### Ghi chú thiết kế: tenant thứ hai

`schema.prisma` của core-api không khai `multiSchema`, nên Prisma luôn sinh SQL
có `"public"` cứng. `POST /admin/tenants` tạo **bảng** trong schema riêng nhưng
mọi `create` của `custom_roles`/`tenant_users`/`user_roles` lại ghi vào
`public` kèm `tenant_id`. Rust đọc theo `db_schema_name` nên tenant mới không
đăng nhập được.

Xử lý: `effective_schema()` chỉ fallback về `public` khi schema riêng **hoàn
toàn không có** `tenant_users` (tức chưa từng provision đúng cách), luôn giữ
`app.tenant_id` nên RLS vẫn giới hạn đúng tenant, và log `WARN` để lỗi provision
không bị che. Đây là dung sai có chủ đích cho giai đoạn chuyển đổi; khi sửa
core-api (thêm `multiSchema` hoặc qualify schema khi ghi) thì nhánh fallback
không còn được dùng và có thể xoá.

**Kết luận: C1 đạt ngưỡng ≥99% của `tasks/plan-full-cutover.md`. C2 12/12.**

## 9. C3 + C4 trên staging thật (07/12/2026)

Đo trên **image Docker** (`slgtest-rust-api`, `debian:bookworm-slim`, user 10001)
chứ không phải binary local — tức là đúng thứ sẽ deploy.

### 9.1 Ba lỗi chặn cutover phát hiện trong bước này

1. **Container Rust không bao giờ `healthy`.** Dockerfile runtime là
   `debian:bookworm-slim` **không có `curl` lẫn `wget`**, còn healthcheck của
   `docker-compose.yml` lại gọi `wget`. Container chạy đúng, trả 200 khi gọi từ
   host, nhưng healthcheck luôn fail ⇒ `api-gateway` có `depends_on:
   rust-api: service_healthy` nên **không bao giờ khởi động được** ⇒ canary
   không thể bật. Sửa: thêm `smartlogi-api --health` (tự gọi
   `/api/v1/health`, kiểm cả `database: true`), healthcheck đổi sang
   `["CMD", "smartlogi-api", "--health"]`. Không cài thêm gói nào vào image.
2. **`/tenant/users` N+1.** 408 user × 1 query `user_roles` = 408 round-trip
   trong một request; p95 chậm **2,4×** Nest. Đo bằng `load.mjs` mới thấy, C1
   không thấy vì chỉ so nội dung. Sửa: `user_roles_bulk()` một query cho cả lô;
   p95 từ 483ms xuống 43ms.
3. **Gateway là nút cổ chai của chính phép đo.** `api-gateway` bị giới hạn 0,25
   CPU nên chỉ đạt ~40 req/s, trong khi Rust phía sau đạt ~440 req/s. Đo "Nest
   trực tiếp" với "Rust qua gateway" sẽ luôn kết luận sai là Rust chậm hơn. Ghi
   rõ trong `docker-compose.staging.yml`: staging đặt 1,0 CPU, production cần
   ≥ 1 CPU hoặc nhiều replica.

### 9.2 C3 — canary (`scripts/rust/canary.mjs`)

Gọi gateway thật ở ba mức và xác nhận *backend nào thực sự phục vụ* bằng cách
so khớp từng key với hai backend gọi trực tiếp.

| Kiểm | Kết quả |
|---|---|
| canary 0 ⇒ gateway phục vụ Nest | PASS (5/5 route khớp Nest, 0/5 khớp Rust) |
| canary 100 ⇒ gateway phục vụ Rust | PASS (5/5 route khớp Rust, 0/5 khớp Nest) |
| cùng tenant + path luôn cùng backend (hash ổn định) | PASS |
| rollback 100 → 0 phục vụ lại Nest | PASS — **7 s** |

Parity đo **qua gateway** ở canary 100 vẫn 100% (26.528 key), nên đường proxy
không làm đổi shape.

### 9.3 C4 — tải và soak

`scripts/rust/load.mjs` so hai backend **qua cùng gateway** (canary 0 vs 100),
cùng concurrency 8, 20 s mỗi lượt:

| Đường đi | request | lỗi | p50 | p95 | p99 |
|---|---:|---:|---:|---:|---:|
| gateway → Nest | 18.115 | 0 | 2,2 ms | 28,8 ms | 106,4 ms |
| gateway → Rust | 41.423 | 0 | 2,0 ms | **7,8 ms** | 48,0 ms |

p95 Rust/Nest = **0,27** (ngưỡng 1,5). Gọi trực tiếp backend (không qua
gateway): Rust p95 58 ms vs Nest 103 ms, 11.038 vs 3.527 request trong 25 s.

`scripts/rust/soak.mjs` ghi error rate/p95 theo từng cửa sổ, đăng nhập lại chỉ
khi gặp 401, tách riêng 429 (do chính soak vượt rate limit gateway). Đã chứng
minh nó **bắt được sự cố thật**: dừng container Rust ⇒ mọi cửa sổ 100% lỗi kèm
`login: HTTP 502`, exit 1. Bản chạy 3 phút liên tục: 0 lỗi, p95 29–32 ms.

Soak 7 ngày nghiệm thu C4 cần một máy chạy liên tục:
`HOURS=168 WINDOW=300 RPS=10 node scripts/rust/soak.mjs`.
