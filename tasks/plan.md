# Plan fix — sau báo cáo review working tree

## 0. Đánh giá báo cáo review

Báo cáo review **đúng** ở các điểm sau (tôi đã kiểm lại bằng grep, không tin lời):

| Nhận định | Xác nhận |
|---|---|
| 114 file thay đổi (107 M + 7 mới) | Đúng |
| Chưa commit, HEAD = 5ac454d | Đúng |
| Backend `*.spec.ts` = 0 | Đúng (toàn repo 3 spec, đều ở gateway/worker/wms-engine) |
| Chưa build được | Đúng, không có `node_modules`, không có Prisma client generate |
| `compose` networks/volumes đúng | Đúng — báo cáo cũ sai |
| ROUTE_RULES hụt `/return-requests`, `/return-reasons` | Đúng, đã thêm |
| Rủi ro "caller dùng `this.prisma` trực tiếp" | **Đúng và tôi đã kiểm cụ thể**, xem §2 |

Chỗ review chưa kiểm hết (và tôi kiểm bổ sung):

- 183 call ↔ 287 route: đã chạy lại bằng script, **0 lệch** (không chỉ spot-check).
- 3 nguồn role khớp 7/7: đã chạy lại script so từng role, **khớp tuyệt đối** cả 3 nguồn.

Review cũng **bỏ sót** 1 lỗi RLS thật, xem P0-2.

## 1. Thứ tự ưu tiên

P0 = phải xong trước khi tin tầng dữ liệu. P1 = nên xong trong đợt này.
P2 = ghi nhận, không làm.

## 2. P0 — Lỗi đúng/sai dữ liệu

### P0-1. Commit toàn bộ trước khi sửa tiếp

114 file nằm ở working tree, `git checkout`/`clean` là mất. Commit một lần làm mốc
(không push), rồi mới sửa tiếp để có thể diff từng bước.

### P0-2. `invoice_line_items` vừa là bảng platform vừa bật RLS

Đây là lỗi **review bỏ sót**, tôi tìm ra khi đối chiếu 2 danh sách:

- `prisma/migrations/20240616000000_enable_tenant_rls/migration.sql:78` đưa
  `invoice_line_items` vào mảng bật RLS + `tenant_id SET NOT NULL`.
- `core/provisioner/schema-provisioner.ts` lại xếp `invoice_line_items` vào
  `PLATFORM_TABLES` (không nhân bản sang schema tenant, không set search_path).

Hệ quả: `POST /admin/billing/invoices` tạo `invoice` + nested `items` bằng **client gốc**
(`this.prisma.invoice.create`). Prisma không set `tenantId` cho từng line item, cột
`tenant_id` NOT NULL, không có `app.tenant_id` ⇒ insert fail `null value in column
"tenant_id"`. Hoặc nếu default `app_current_tenant_id()` trả NULL thì cũng fail.

Sửa:
- Trong `createInvoice`, truyền `tenantId: body.tenantId` cho **từng** line item.
- Bọc phần ghi trong `runAsPlatform` (đây là endpoint super-admin, đọc/ghi xuyên tenant),
  để policy `WITH CHECK ... OR app.bypass_rls = 'on'` không chặn.
- Không tạo migration mới (không chạy được prisma local).

### P0-3. Audit ghi SUCCESS dù transaction rollback

`AuditLogInterceptor` là interceptor **bên trong** `TenantSchemaInterceptor`, nên `tap()`
chạy **trước khi commit**, ghi bằng client gốc, `.catch(()=>{})`.

Hệ quả: request fail ở commit vẫn có dòng audit SUCCESS. Audit không còn là bằng chứng.

Sửa: đưa audit ghi **sau khi** transaction tenant kết thúc, dùng `runAsPlatform` +
`tenantId` lấy từ JWT. Cụ thể: đăng ký `AuditLogInterceptor` **trước**
`TenantSchemaInterceptor` trong `app.module.ts` (outer), và trong `tap`/`catchError`
await `runAsPlatform` để ghi. Ghi lỗi audit không được làm hỏng response.

### P0-4. Transaction 30s bao cả lời gọi mạng ngoài

`runWithTenantRequest` mở transaction 30s cho toàn bộ request. Các handler sau gọi mạng
**bên trong** transaction, giữ connection pool:

- `upload.controller.ts` — `s3Service.uploadFile()` (S3/MinIO).
- `tracking.controller.ts` — `dispatchWebhooks()` gọi HTTP ra ngoài.
- `logistics.service.ts optimizeRouting` — BullMQ `add` (Redis).
- Bất kỳ chỗ gọi AI worker.

Hệ quả thật: pool cạn khi tải; P99 tăng; upload file lớn giữ transaction.

Sửa (thứ tự rẻ → đắt):
1. `upload.controller.ts`: upload S3 **trước** khi mở phần DB, hoặc chuyển route này sang
   `runAsPlatform` với `tenantId` từ JWT rồi tự verify delivery bằng `where: { id, tenantId }`.
   Cách này bỏ transaction bao mạng mà vẫn giữ kiểm quyền.
2. `tracking.controller.ts`: gọi `dispatchWebhooks` **sau** `$transaction` (hiện đã
   fire-and-forget nên chỉ cần bỏ `await` khỏi transaction scope / chuyển ra ngoài).
3. Ghi chú giới hạn trong code cho các chỗ còn lại; không refactor toàn bộ interceptor
   trong đợt này.

### P0-5. `payments` của admin-billing không kiểm invoice thuộc tenant

`createPayment` nhận `tenantId` từ **body** — super admin gọi được, nhưng nếu role khác lọt
vào thì ghi chéo. Thêm: khi không phải SUPER_ADMIN, ép `tenantId = req.user.tenant_id` và
verify `invoice.tenantId === tenantId`.

## 3. P1 — Test & CI (rủi ro số 1: không có lưới an toàn)

Không cài được dependency mới (cấm sửa `package.json`/lockfile), nên dùng **Node 20
built-in `node:test` + ts-node đã có**:

### P1-1. Bộ test tĩnh chạy không cần DB (giá trị cao, rủi ro 0)

`backend/core-api/test/`:

- `route-contract.spec.ts` — quét `src/**/*.controller.ts` bằng regex, dựng danh sách
  `(method, path)`; so với danh sách path mà 3 adapter REST gọi (đọc file adapter). Fail
  nếu có path không khớp. Đây chính là thứ bắt được lỗi "45 nhóm route lệch" tái diễn.
- `permissions.spec.ts` — so `role-permission-map.ts` với `default-roles.ts` và
  `seeds/01-roles.ts`; fail nếu lệch. Bắt được "3 role dùng chung ADMIN_PERMISSIONS".
- `permission-keys.spec.ts` — mọi `Permissions.X` dùng trong `src/**` phải tồn tại trong
  enum. Bắt được lỗi enum thiếu.

Script: `"test": "node -r ts-node/register --test test/**/*.spec.ts"`.

### P1-2. CI typecheck + test

`.github/workflows/verify.yml`:

- Job `typecheck`: pnpm install, `prisma generate`, `tsc --noEmit` cho `core-api`,
  `api-gateway`, 3 portal, `ai-worker`.
- Job `test`: chạy `node:test` ở trên (không cần DB).
- Job `rls`: service `postgres:16` + postgis, `prisma migrate deploy`, seed, chạy
  `prisma/tests/tenant-isolation.sql` (file 600 dòng đã có sẵn nhưng chưa từng chạy tự động).

### P1-3. Test RLS tích hợp (2–3 case tối thiểu)

Trong `tenant-isolation.sql` đã có case đọc; bổ sung case **ghi**:
- INSERT vào `orders` khi `app.tenant_id = A` → row có `tenant_id = A`.
- UPDATE row của B khi context = A → 0 row affected.
- DELETE row của B khi context = A → 0 row affected.

## 4. P1 — Chế độ dữ liệu

### P1-4. Quyết định default `NEXT_PUBLIC_DATA_SOURCE`

Hiện default `mock`. Lý do hợp lý: deploy chính là Vercel Hobby, không có backend thường trú.
Giữ `mock` làm default, nhưng:

- `docker-compose.yml` set `NEXT_PUBLIC_DATA_SOURCE: ${NEXT_PUBLIC_DATA_SOURCE:-api}` cho
  môi trường compose (vì compose có core-api thật) — mock chỉ dành cho deploy tĩnh.
- Ghi rõ trong README: "compose = api, deploy tĩnh = mock".

### P1-5. Admin portal chưa đọc cờ

`frontend/feature-test/admin-portal/src/lib/local-store.ts` luôn dùng localStorage. Hoặc:
- đọc `NEXT_PUBLIC_DATA_SOURCE` và khi `api` thì gọi gateway, hoặc
- ghi rõ trong README là admin portal là demo tĩnh (không hứa nối backend).

Chọn cách 2 (rẻ, trung thực) + comment trong `local-store.ts`.

## 5. P2 — Ghi nhận, không làm

- Rust-api 501 (26 file), Kafka không consumer, email/SMS console, VRP không time window,
  pack-station mock. Đây là **khai báo trung thực**, không phải bug ẩn. README đã ghi.

## 6. Cách chia việc

Model cho subagent: `ifm/IFM/K2-Horizon-375B-A23B` (chỉ code theo chỉ dẫn, không suy luận).

| Làn | Việc | File |
|---|---|---|
| S1 | P0-2, P0-3, P0-5 | `admin-billing.controller.ts`, `audit-log.interceptor.ts`, `app.module.ts` |
| S2 | P0-4 (upload, tracking) | `upload.controller.ts`, `tracking.controller.ts` |
| S3 | P1-1, P1-2, P1-3 | `backend/core-api/test/**`, `.github/workflows/verify.yml`, `tenant-isolation.sql` |
| S4 | P1-4, P1-5 | `docker-compose.yml`, `README.md`, `local-store.ts` |
| Quản lý | Rà chéo, route coverage, commit | — |

## 7. Kiểm chứng sau khi sửa

- Script route coverage: 0 lệch.
- Script 4 nguồn quyền: 7/7 khớp.
- Cân bằng ngoặc toàn bộ file đã sửa.
- Không còn `this.prisma.<bảng tenant>` ngoài nhánh `isSqlite`.
- Không TODO/FIXME/console.log mới.
- CI workflow đúng cú pháp YAML (đọc bằng mắt + parse Python).
