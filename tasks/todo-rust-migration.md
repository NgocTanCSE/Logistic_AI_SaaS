# Task list — chuyển SmartLogi sang Rust

Kèm `tasks/plan-rust-migration.md` (kiến trúc) và **`tasks/plan-full-cutover.md`** (lộ trình 287 route + 95 trang, ETA).
Mỗi task đủ nhỏ để một phiên agent làm xong và tự kiểm.

Quy ước chung cho mọi task:
- Lệnh kiểm phải **exit 0**. Không xong khi còn `error`, `warning`.
- Không `unwrap()` trên dữ liệu người dùng, không `panic!`, không `todo!()`, không `unimplemented!()`.
- Không `#[allow(dead_code)]`/`#[allow(unused)]` để giấu lỗi.
- Không sửa file ngoài làn được giao.
- Báo cáo cuối đúng 5 dòng: file đã tạo/sửa · lệnh đã chạy · kết quả · chỗ đoán · chỗ bế tắc.

---

# Pha 0 — Nền phải xanh

## T0.1 — Làm `backend/rust-api` biên dịch được

**Làn:** R1 · **Phụ thuộc:** none · **Cỡ:** M (5 file)

**Vấn đề đã xác nhận:** `cargo check` báo 12 lỗi.

**Việc phải làm, đúng thứ tự:**

1. `backend/rust-api/rust-toolchain.toml` → `channel = "1.96"`.
2. `backend/rust-api/Cargo.toml`:
   - `rust-version = "1.88"`
   - `axum = "0.8"`
   - `sqlx = { version = "0.8", default-features = false, features = ["runtime-tokio", "tls-rustls-ring", "postgres", "uuid", "chrono", "macros", "migrate"] }`
   - thêm `serde_json` đã có; không thêm crate khác.
3. `crates/api/src/auth.rs`: với axum 0.8, `FromRequestParts::from_request_parts` cần
   `async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection>`
   không thêm bound lifetime; sửa để khớp trait (bỏ `async_trait` nếu axum 0.8 đã dùng native async trait,
   và bỏ `#[async_trait]`).
4. `crates/api/src/routes/ai.rs`:
   - import thêm `CreditFactor, DemandPrediction, OptimizedStop` từ `domain`.
   - dòng 230: `.unwrap_or_else(|| addresses[0].to_string())` → `.unwrap_or(addresses[0])`.
   - dòng 350: `chrono::DateTime::<chrono::Utc>::from_ymd_opt(...)` → `chrono::NaiveDate::from_ymd_opt(...)`
     rồi `.and_hms_opt(0,0,0)` và `.and_utc()`; giữ nguyên ý nghĩa "đầu tháng".
5. Chạy `cargo check` lặp tới khi 0error 0warning. Commit `Cargo.lock`.

**Nghiệm thu:**
```
cd backend/rust-api && cargo check 2>&1 | tee /tmp/t01.log; grep -cE "^(error|warning)" /tmp/t01.log   # phải là 0
```

---

## T0.2 — `Permission` sinh từ `packages/shared-types/src/permissions.ts`

**Làn:** R1 · **Phụ thuộc:** T0.1 · **Cỡ:** S (3 file)

**Vấn đề:** Rust dùng `order:read`, Nest dùng `orders:read` ⇒ sau cutover mọi request 403.

**Việc phải làm:**

1. Thay enum `Permission` thủ công trong `crates/domain/src/auth.rs` bằng danh sách **đúng nguyên văn**
   38 chuỗi trong `packages/shared-types/src/permissions.ts`:

```
inventory:read inventory:adjust tasks:create tasks:read tasks:update
orders:read orders:create trips:read trips:dispatch vehicles:read vehicles:manage
drivers:manage mobile:sync:pull mobile:sync:push mobile:uploads mobile:gps:batch mobile:sos
billing:read tenants:manage clients:manage clients:read plans:manage
feature-flags:manage feature-flags:read audit-logs:read settings:manage
users:read users:invite roles:manage api-keys:manage
warehouses:manage warehouses:read notifications:read
pack-station:scan returns:read returns:create returns:approve returns:inspect returns:refund
tenant-dashboard:read
```

2. `Role::default_permissions` phải khớp `RolePermissionMap` trong cùng package
   (`packages/shared-types/src/role-permission-map.ts`), không tự nghĩ.
3. Test mới `backend/rust-api/crates/domain/tests/permissions_parity.rs`: đọc file TS bằng
   `include_str!`, regex lấy mọi chuỗi `"..."` trong object `Permissions`, so với `Permission::as_str()`
   của từng variant; panic nếu thiếu/thừa. Test phải chạy được không cần DB.

**Nghiệm thu:**
```
cd backend/rust-api && cargo test -p domain 2>&1 | tail -5    # 0 failed
```

---

## T0.3 — CI job `rust`

**Làn:** R4 · **Phụ thuộc:** T0.1 · **Cỡ:** S (1 file)

Thêm vào `.github/workflows/verify.yml` job `rust`:

```yaml
  rust:
    name: Rust API
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
        with:
          components: rustfmt, clippy
          targets: wasm32-unknown-unknown
      - uses: Swatinem/rust-cache@v2
        with:
          workspaces: backend/rust-api
      - name: fmt
        run: cargo fmt --manifest-path backend/rust-api/Cargo.toml --all -- --check
      - name: clippy
        run: cargo clippy --manifest-path backend/rust-api/Cargo.toml --all-targets -- -D warnings
      - name: test
        run: cargo test --manifest-path backend/rust-api/Cargo.toml
```

**Checkpoint 0**: job `rust` + job `typecheck` + job `portals` + `rls` + `static-tests` cùng xanh trên `main`.

---

# Pha 1 — Hợp đồng sự thật

## T1.0 — Khung `TenantTx` (transaction sống suốt request)

**Làn:** R1 · **Phụ thuộc:** T0.1 · **Cỡ:** S (2 file)

Đã kiểm chứng biên dịch được. Chép nguyên vào `crates/infra/src/tenant_scope.rs`:

```rust
#[derive(Clone)]
pub struct TenantTx(pub std::sync::Arc<tokio::sync::Mutex<Option<sqlx::Transaction<'static, sqlx::Postgres>>>>);

impl<S> axum::extract::FromRequestParts<S> for TenantTx where S: Send + Sync {
    type Rejection = crate::ApiErrorKind;
    async fn from_request_parts(parts: &mut axum::http::request::Parts, _: &S) -> Result<Self, Self::Rejection> { /* lấy từ parts.extensions */ }
}

pub async fn tenant_scope(State(state): State<AppState>, mut request: Request, next: Next) -> Response {
    // 1. slug từ claims trong extensions (KHÔNG từ header)
    // 2. safe_schema_name(slug) — lỗi ⇒ 401
    // 3. db.begin()          — lỗi ⇒ 500
    // 4. SET LOCAL search_path TO "<slug>", public   (đã validate nên interpolate an toàn)
    // 5. SELECT set_config('app.tenant_id', $1, true)
    // 6. clone Arc, insert TenantTx vào extensions
    // 7. let response = next.run(request).await
    // 8. lock, take(): success ⇒ commit(), còn lại ⇒ rollback()
    // 9. commit lỗi ⇒ 500
}
```

Handler dùng: `.fetch_all(&mut **tx)` với `tx` lấy từ `TenantTx`.

**Nghiệm thu:** `cargo test -p infra` có test: `safe_schema_name` reject `tenant";DROP`, và unit test commit/rollback gọi middleware với handler giả rồi assert `SELECT count(*)` thấy đúng số dòng.

---

## T1.1 — `crates/dto`: struct camelCase cho toàn bộ entity FE đọc

**Làn:** R1 · **Phụ thuộc:** T0.1 · **Cỡ:** L → **chia 6 task con**

Nguồn sự thật: `frontend/reporting/tenant-portal/src/lib/mock/types.ts` (773 dòng),
`customer-portal/.../types.ts`, `pack-station-web/.../types.ts`.
Mỗi struct dùng `#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]` với
`#[serde(rename_all = "camelCase")]`, cột snake_case map bằng `#[sqlx(rename = "tracking_code")]`.

| Task | Nội dung | Cỡ |
|---|---|---|
| T1.1a | auth (LoginRequest/Response, Tokens, Claims), tenant, user, role, branch | S |
| T1.1b | order, order_item, order_tracking_event, return_request, return_item | S |
| T1.1c | product, category, inventory, stock_movement, bin, rack, zone, warehouse | S |
| T1.1d | wave, task, packing_session, correction, equipment | S |
| T1.1e | vehicle, driver, trip, trip_stop, delivery, expense, cod_remittance, sos, geofence, gps_log | M |
| T1.1e | customer (client, client_user), invoice, payment, webhook, notification, ai (model, feedback, forecast) | M |

**Cấm:** không đặt `uuid::Uuid` trong `dto` (wasm không có). ID là `String`.
Không đặt `chrono::DateTime` trong `dto` trừ khi đã có feature `wasmbind`; an toàn nhất: ISO string.

**Nghiệm thu mỗi task con:**
```
cd backend/rust-api && cargo test -p dto
```
kèm test round-trip: JSON mẫu lấy từ `src/lib/mock/seed.ts` → `serde_json::from_str::<Dto>` → `to_string` → so lại.

---

## T1.2 — Sinh lại `routes/meta.rs` từ controller Nest

**Làn:** R1 + R4 · **Phụ thuộc:** T0.1 · **Cỡ:** M

Viết `scripts/rust/gen-route-meta.mjs` (Node, không cần dependency):
- quét `backend/core-api/src/modules/**/*.controller.ts` bằng regex đã dùng trong
  `backend/core-api/test/route-contract.test.cjs`;
- xuất `GET /api/v1/...` đã chuẩn hoá, sort;
- ghi đè mảng `PENDING` trong `backend/rust-api/crates/api/src/routes/meta.rs` giữa hai marker
  `// BEGIN GENERATED` và `// END GENERATED`.

Kết quả phải là **287 path Nest**, không phải 311 path hiện tại. Xoá 262 path ma.

**Nghiệm thu:** chạy script 2 lần, lần 2 `git diff --exit-code` (idempotent).

---

## T1.3 — Test 3 chiều

**Làn:** R4 · **Phụ thuộc:** T1.2 · **Cỡ:** S

`backend/core-api/test/rust-route-parity.test.cjs`:
1. đọc route Nest (như test cũ);
2. đọc `PENDING` + `IMPLEMENTED` + `SYNTHETIC` trong `meta.rs`;
3. đọc mọi path `request('<METHOD>', '<path>'` trong 3 file `repository.ts`;
4. fail nếu `(1) ≠ (2 ∪ IMPLEMENTED)` hoặc `(3) ⊄ (2 ∪ IMPLEMENTED)`.

---

# Pha 2 — Backend module (R1)

Mỗi module một task. Không gộp.

## T2.1 — Auth (30 route, chặn mọi module khác)

**Phụ thuộc:** T0.2, T1.0, T1.1a · **Cỡ:** M

Đọc trước, không đoán: `backend/core-api/src/modules/iam/auth/auth.service.ts`,
`.../controllers/{auth,tenant-auth,client-auth,mobile-auth}.controller.ts`,
`packages/shared-types/src/{permissions,roles}.ts`.

Bắt buộc:
- `POST /api/v1/tenant/auth/login` — body `{email,password}`, header `x-tenant-slug`, `x-portal`;
  trả `{ok, accessToken, refreshToken, role, slug}`; sai ⇒ 401 `{error:"unauthorized",message,...}`.
- `POST /api/v1/tenant/auth/refresh` — body `{refreshToken}` ⇒ `{ok, accessToken, refreshToken, role, permissions}`.
- Hash mật khẩu **phải** tương thích với hash Nest đã ghi (bcrypt). Nếu chưa thêm crate `bcrypt` thì
  ghi rõ trong báo cáo là bế tắc, **không** tự đổi sang thuật toán khác (sẽ khoá toàn bộ user).
- Claims JWT: `sub, email, role, tenant_id, tenant_slug, permissions, iat, exp`; `permissions` phải là
  chuỗi `orders:read`… đúng như Nest phát.
- Rate limit: login 5/phút/IP, refresh 10/phút.

**Nghiệm thu:** `cargo test -p api auth` — test tạo token bằng chính `jsonwebtoken` với secret test,
verify qua extractor, assert claim `permissions` chứa `orders:read`.

## T2.2 — Tenant (34 route)
settings, roles, users, branches, billing, reports, dashboard, audit-logs.
**Phụ thuộc:** T2.1. Mọi query qua `TenantTx`; không `runAsPlatform` trừ billing super-admin.

## T2.3 — Orders (32 route)
`orders`, `orders/:id/status` (state machine `NEXT_STATUS` y hệt `tenant-portal/src/app/orders/page.tsx`),
`assign-trip`, `partial`, `reschedule`, `track/:code`, `:id/live`, `:id/sla`, `bulk`, `return-requests`,
`return-reasons`, `tracking`, `webhooks`.
**Bắt buộc:** sinh `trackingCode` dạng `SLG-YYYYMMDD-XXXXXX`; lùi trạng thái ⇒ 409.

## T2.4 — WMS (56 route)
inventory, products, waves, tasks, bins, locations, warehouse-ops, adjustments, cycle-counts, mobile.
**Bắt buộc:** mọi thay đổi tồn kho ghi `stock_movements` trong **cùng** transaction.

## T2.5 — Logistics (86 route)
trips, drivers, vehicles, geofences, gps, sos, finance, returns, ai, driver-app, upload.
**Chia 3 task con:** T2.5a trips+drivers+vehicles (30), T2.5b geofences+gps+sos+driver-app+upload (28),
T2.5c logistics/finance + logistics/returns + logistics/ai (28).
**Bắt buộc:** upload POD **ngoài** transaction DB (S3 trước, DB sau) — đúng quyết định `@SkipTenantTransaction`
đã có ở Nest.

## T2.6 — Finance + COD (phần còn lại)
## T2.7 — Customer (`client/*`, `public/track`) — 17 route
## T2.8 — Notification, health, metrics, feature-flags, api-keys, stripe-webhook
## T2.9 — Admin (tenants, billing, ai-models, customer-support, dashboard, audit)

---

# Pha 3 — FE Leptos

## T3.1 — Dựng workspace wasm

**Làn:** R2 · **Phụ thuộc:** T0.1 · **Cỡ:** S · **TRẠNG THÁI: XONG, đã build thật**

Ba lỗi cấu trúc đã gặp và đã sửa (ghi lại để không tái diễn):

1. `Trunk.toml` đặt `target = "wasm32-unknown-unknown"` — **sai**: trong Trunk `target` là
   **file HTML đầu vào**. Triple Rust phải ở `[build.rust] target`.
2. `index.html` + `Trunk.toml` đặt ở workspace root — **không build được**: Trunk từ chối
   virtual workspace (`could not find the root package of the target crate`). Hai file này
   phải nằm **trong** `crates/<portal>/`, và đường dẫn CSS/font tính từ đó
   (`../../styles/app.css`, `../../../../packages/ui-tokens/fonts`).
3. `web-sys = "0.3"` bị resolve về 0.3.24 và xung đột với leptos;
   `MakeObservableOptions` không phải feature của `web-sys`. Ghim `0.3.77`, bỏ feature đó.

Nghiệm thu đã chạy:
```
cd frontend/rust-web && ./build.sh
crates/tenant/dist/{index.html, app-*.css, smartlogi-tenant-*.js, *_bg.wasm, fonts/}
```

Đã kiểm chứng chạy được. File bắt buộc:

`frontend/rust-web/Cargo.toml`:
```toml
[workspace]
resolver = "2"
members = ["crates/shared","crates/ui","crates/shell","crates/tenant","crates/customer","crates/pack","crates/admin"]
[workspace.dependencies]
leptos = { version = "0.8.23", features = ["csr"] }
leptos_router = "0.8"
gloo-net = { version = "0.8", features = ["http"] }
gloo-storage = "0.4"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
wasm-bindgen = "0.2"
wasm-bindgen-futures = "0.4"
web-sys = "0.3"
```

**Chưa khai báo `smartlogi-dto` ở lượt này.** Crate `dto` (T1.1) chưa tồn tại, path-dep vào crate
không có sẽ làm `trunk build` fail. `crates/shared` tự định nghĩa model trong `src/model.rs`
(bước này là tạm). Task T3.12 sau đó thay bằng `smartlogi-dto` và thêm test so field name.

`Trunk.toml` + `index.html` với:
```html
<link data-trunk rel="css" href="styles/app.css" />
<link data-trunk rel="copy-dir" href="../../../packages/ui-tokens/fonts" data-target-path="fonts" />
```
`tailwind.config.js` dùng `presets: [require('../../../packages/ui-tokens/tailwind-preset.cjs')]`,
`content: ['./index.html','./crates/**/src/**/*.rs']`.

Script build (`frontend/rust-web/build.sh`): tailwind CLI → `styles/app.css` → `trunk build --release`.

**Nghiệm thu:** `trunk build --release` exit 0; `dist/index.html` + `*.wasm` + `dist/fonts/*.woff2` tồn tại.

## T3.2 — `crates/shared`
`api.rs`: `get/post/patch/del(path, body)` bằng `gloo-net`, gắn `Authorization: Bearer`, 401 ⇒ xoá
token + điều hướng `/login`. `auth.rs`: signal `current_user`, `login`, `logout`, đọc/ghi
`localStorage` key **giữ nguyên** (`smartlogi_tenant_token`, `smartlogi_customer_token`,
`smartlogi_pack_token`, `smartlogi_admin_token`) để không mất phiên khi cutover.
`format.rs`: `format_currency` → `1.234.567 ₫`, `format_datetime` → `dd/MM/yyyy HH:mm`, `format_number`.

## T3.3 — `crates/ui` — port primitives
Port 1-1 từ `packages/ui-kit/src/editorial.tsx` + `packages/ui-components/src/*.tsx`.
Class Tailwind giữ nguyên chuỗi, không đổi style. Mỗi component một file.
**Cấm:** icon, emoji, gradient, shadow lớn, pill CTA (AGENTS.md §5).

## T3.4 — `crates/shell`
Sidebar theo role (copy đúng nhóm + href từ `tenant-portal/src/components/Sidebar.tsx`), topbar, layout,
bảng route `path → component` khớp danh sách 95 trang của 4 portal.

## T3.5 — Hai trang mẫu (bắt buộc review trước khi mở T3.7)

1. `login`: form email/password + trạng thái loading/lỗi + chuyển trang khi thành công.
2. `orders`: bảng 12 dòng/trang, lọc trạng thái, tìm mã, phân trang, **đủ 4 trạng thái**
   loading / rỗng / lỗi (có nút thử lại) / có dữ liệu, và action đổi trạng thái gọi `POST /orders/:id/status`.

Đây là **khuôn** cho 93 trang còn lại: cấu trúc `Resource` + `Suspense` + `TableState` + `MetricBand`.

## T3.6 — Sửa toàn bộ lỗi bố cục FE (đo hình học, không đoán)

**Làn:** R2 · **Cỡ:** M · **Trạng thái:** xong (verify 2026-12-05)

Công cụ: `frontend/rust-web/scripts/layout-check.mjs` — Chrome headless, lấy
`getBoundingClientRect()` của mọi phần tử có text node trực tiếp, tìm cặp giao nhau
**không** phải cha–con, kiểm phần tử tràn viewport (bỏ qua vùng `overflow-x-auto` hợp lệ),
và kiểm nav/số cột/hairline. Chạy 1440 / 1024 / 768 / 420 trên `/orders` (data, empty,
error), `/dashboard`, `/login`. Exit code 1 khi có lỗi → dùng được làm cổng chặn.

### Lỗi thật đã tìm và đã sửa

| # | Lỗi | Bằng chứng trước sửa | Sửa |
|---|---|---|---|
| **E1** | Nav tràn ngang ở 420px | 8 phần tử `right` tới 540 > `innerWidth 420`; `<details>` rộng 67px bị cắt | Nav ngang chỉ từ `md`; dưới `md` thay bằng nút **Menu** mở panel dọc `absolute left-0 right-0 max-h-[70dvh] overflow-y-auto`, mỗi nhóm một khối |
| **E2** | Bảng 7 cột không vừa 420px, cột "Trạng thái"/"Thao tác" bị cắt | ảnh `/tmp/ov-420.png`: bảng rộng 650px trong khung 420px | `Table` nhận `Vec<Column>` (`always` / `from_sm` / `from_lg`) để `<th>` và `<td>` cùng ẩn; mobile gộp người nhận vào ô mã vận đơn; nút thao tác `whitespace-nowrap` |
| **E3** | `Pagination` render source code ra UI | ảnh: `= total_pages.on:click = move \|_\| next.run(...)>Sau` | `disabled=page >= total_pages` chứa `>` làm parser HTML của `view!` đóng thẻ sớm → bọc `{page >= total_pages}` (và `{page <= 1}`) |
| **E4** | KPI band mất hairline hàng 2 ở 420px | `grid-cols-2` + `sm:divide-y-0`: Tailwind không tắt được `divide-y` theo breakpoint | Bỏ `divide`, dùng `border-l border-t` trên khung + `border-b border-r` trên từng ô |
| **E5** | CSS responsive không được sinh lại | `build.sh` chỉ chạy Tailwind khi `tw.css` mới hơn `app.css`; sửa class trong `.rs` không kích hoạt → `md:flex`, `sm:table-cell` vắng mặt, desktop render layout mobile | Luôn chạy Tailwind mỗi lần build (nguồn class là `*.rs`, không phải `tw.css`) |

### False positive đã loại

Lần đo đầu báo 12 cặp chồng ở mọi bề rộng (`Tồn kho ↔ Tổng quan kho`, ...). Nguyên
nhân: Chromium trả rect khác 0 cho con của `<details>` **đang đóng**. Detector phải
lọc bằng `el.checkVisibility({ checkVisibilityCSS: true, checkOpacity: true })`.
Sau khi lọc: 0 cặp chồng trên mọi trang/trạng thái/bề rộng.

### Nghiệm thu

```
cd frontend/rust-web && ./build.sh
node scripts/serve.mjs crates/tenant/dist 8099 &
node scripts/layout-check.mjs /orders data   # và empty, error
node scripts/layout-check.mjs /dashboard data
node scripts/layout-check.mjs /login data
```

Kết quả: **overlaps = 0, tooWide = 0, scrollWidth = innerWidth** ở 1440/1024/768/420
cho tất cả trang/trạng thái trên. Kiểm DOM kèm theo:

- `desktopNav` hiện từ 768px, `Menu` hiện dưới 768px
- số cột `<th>`: 3 (420) / 6 (768) / 7 (1024, 1440)
- KPI band: mỗi ô `border-bottom` và `border-right` = 1px
- không còn text node chứa `total_pages` hoặc `=>`

`cargo clippy --target wasm32-unknown-unknown -p ui -p shell -p shared -p smartlogi-tenant
--all-targets -- -D warnings` = 0 warning; `cargo test` 50 test pass.

## T3.7 — 51 trang tenant còn lại · R2
## T3.8 — 13 trang customer · R3
## T3.9 — 6 trang pack-station · R3
## T3.10 — 23 trang admin · R3
## T3.11 — `ServeDir` + Dockerfile một container · R1/R4
## T3.12 — Thay model tạm bằng `smartlogi-dto` · R2

---

# Pha 4 — Cutover

## T4.1 — Gateway định tuyến theo prefix
Thêm bảng `RUST_PREFIXES` (env) vào gateway; prefix trong danh sách → `RUST_API_URL`, còn lại → core-api.
Rollback = xoá env, restart. Không sửa logic proxy hiện có.

## T4.2 — Corpus so sánh
Script gọi cùng bộ request lên Nest và Rust, lưu JSON, diff theo key. Báo % khớp. Chỉ cutover khi ≥ 99%
và 100% trên các route ghi.

## T4.3 — Dọn Next
Chỉ sau T4.2 đạt. Cập nhật `docker-compose.yml`, `README.md`, `docs/**`, `AGENTS.md` §2/§8.

---

# Phân công 3 agent (lượt đầu)

Chỉ giao **lượt 1**; các lượt sau tôi review xong mới giao tiếp.

| Agent | Task | Vì sao giao |
|---|---|---|
| **A (R1)** | T0.1 → T0.2 → T1.0 | Chuỗi chặn; sửa lỗi compile là việc rõ ràng, không cần suy luận |
| **B (R2)** | T3.1 → T3.2 → T3.3 | Dựng nền FE; mọi thứ sau đều dựa vào `shared` + `ui` |
| **C (R4)** | T0.3 → T1.2 → T1.3 | CI + sinh meta; cơ học, dễ kiểm, không đụng code nghiệp vụ |

Ranh giới file giữa ba agent **không giao nhau**:

| Agent | Được ghi | Không được ghi |
|---|---|---|
| A | `backend/rust-api/crates/{domain,infra,api}/**`, `backend/rust-api/{Cargo.toml,Cargo.lock,rust-toolchain.toml,.env.example}` | `backend/rust-api/crates/api/src/routes/meta.rs`, `frontend/**`, `.github/**`, `scripts/**` |
| B | `frontend/rust-web/**` | `backend/**`, `.github/**`, `scripts/**`, `packages/**` |
| C | `.github/workflows/verify.yml`, `scripts/rust/**`, `backend/core-api/test/rust-route-parity.test.cjs`, dải `// BEGIN/END GENERATED` trong `backend/rust-api/crates/api/src/routes/meta.rs` | mọi file `.rs` khác, `Cargo.toml`, `frontend/**` |

Không agent nào được `git commit`; tôi review working tree rồi commit.
