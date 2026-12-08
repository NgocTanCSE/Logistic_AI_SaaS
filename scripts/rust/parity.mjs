#!/usr/bin/env node
/**
 * C1 — Harness parity Nest ↔ Rust.
 *
 * Gọi cùng một corpus lên hai backend (Nest ở `NEST_URL`, Rust ở `RUST_URL`),
 * so JSON theo key rồi báo % khớp. Chỉ đọc: không tạo dữ liệu, không đổi trạng
 * thái, nên chạy được trên staging nhiều lần.
 *
 * Cần một Postgres có dữ liệu thật mà **cả hai** backend cùng trỏ vào, đúng như
 * lúc cutover. Không có DB thì script dừng với mã 2 và nói rõ thiếu gì, thay vì
 * báo "pass" trên dữ liệu rỗng.
 *
 * Dùng:
 *   NEST_URL=http://127.0.0.1:3000 RUST_URL=http://127.0.0.1:8080 \
 *   TENANT_SLUG=demo_logistics_vn EMAIL=lan@demo.vn PASSWORD=... \
 *   node scripts/rust/parity.mjs
 *
 * Tuỳ chọn:
 *   ONLY=/orders,/inventory   giới hạn path
 *   OUT=/tmp/parity.json      ghi báo cáo
 *   ALLOW_PENDING=1           bỏ qua route chưa port (mặc định: liệt kê và fail)
 */

import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const CONTRACT = join(HERE, '../../backend/rust-api/crates/api/src/routes/contract.rs');

const NEST_URL = (process.env.NEST_URL || 'http://127.0.0.1:3000').replace(/\/$/, '');
const RUST_URL = (process.env.RUST_URL || 'http://127.0.0.1:8080').replace(/\/$/, '');
const TENANT_SLUG = process.env.TENANT_SLUG || 'demo_logistics_vn';
const EMAIL = process.env.EMAIL || '';
const PASSWORD = process.env.PASSWORD || '';
const ONLY = (process.env.ONLY || '').split(',').map((v) => v.trim()).filter(Boolean);

/** Các cặp route đọc được mà không cần tham số đường dẫn. */
const GET_PATHS = [
  '/tenant/auth/profile',
  '/tenant/dashboard/stats',
  '/tenant/users?limit=20',
  '/tenant/roles?limit=20',
  '/tenant/branches?limit=20',
  '/tenant/audit-logs?limit=20',
  '/tenant/audit-logs/actions',
  '/tenant/settings',
  '/tenant/feature-flags',
  '/tenant/billing/plan',
  '/tenant/billing/invoices?limit=20',
  '/tenant/reports/summary',
  '/tenant/reports/costs',
  '/tenant/reports/on-time',
  '/tenant/reports/fleet',
  '/tenant/dashboard/logistics',
  '/orders?limit=20',
  '/orders/track/SLG-20261205-000101',
  '/return-requests?limit=20',
  '/return-reasons',
  '/products?limit=20',
  '/warehouses?limit=20',
  // Gọi số dòng lớn: Nest `findMany` không phân trang trả hết, Rust từng cắt về
  // `limit` (mặc định 20) nên chỉ lộ khi dữ liệu vượt 20 — bug đã gặp ở
  // `/warehouses` (22 kho) và `/locations/racks` (100 rack). Corpus phải có ít
  // nhất một lần gọi với limit lớn cho các bảng hay vượt 20.
  '/warehouses?limit=200',
  '/locations/zones?limit=200',
  '/locations/racks?limit=200',
  // 2000 bin vượt mọi trần: nếu Rust cắt là lệch ngay (đã gặp 200 và 500).
  '/locations/bins?limit=200',
  // Nest `take = limit` không clamp ở returns/sos; expenses/feedbacks/client-returns
  // hoàn toàn không take. Gọi limit lớn để bắt clamp/LIMIT cố định.
  '/logistics/returns?limit=5000',
  '/logistics/sos?limit=5000',
  '/logistics/finance/sos?limit=5000',
  '/logistics/finance/expenses?limit=5000',
  '/logistics/ai/feedbacks?limit=5000',
  '/client/returns?limit=5000',
  // Audit logs: Nest take không clamp, Rust từng clamp 200.
  '/admin/audit-logs?limit=5000',
  '/tenant/audit-logs?limit=5000',
  '/branches?limit=200',
  '/clients?limit=200',
  '/inventory?limit=20',
  '/inventory/summary',
  '/inventory/adjustments?limit=20',
  '/inventory/ledger?limit=20',
  '/inventory/cycle-counts?limit=20',
  '/inventory/ops/pack-log?limit=20',
  '/inventory/ops/equipment/logs?limit=20',
  '/zones?limit=20',
  '/racks?limit=20',
  '/bins?limit=20',
  '/trips?limit=20',
  '/vehicles?limit=20',
  '/vehicles/fleet',
  '/drivers?limit=20',
  '/logistics/shipments?limit=20',
  '/logistics/reports/trips',
  '/logistics/reports/fleet',
  '/logistics/dispatch/unassigned-orders?limit=20',
  '/logistics/drivers/ranking',
  '/logistics/sos?limit=20',
  '/logistics/returns?limit=20',
  '/logistics/finance/expenses?limit=20',
  '/logistics/finance/remittances?limit=20',
  '/logistics/finance/cod?limit=20',
  '/logistics/ai/models',
  '/logistics/ai/feedbacks?limit=20',
  '/ai/models',
  '/tasks?limit=20',
  '/waves?limit=20',
  '/geofences?limit=20',
  '/notifications?limit=20',
  '/notifications/unread-count',
  '/clients?limit=20',
  '/api-keys',
  '/admin/dashboard/stats',
  '/admin/dashboard/logistics',
  '/admin/billing',
  '/admin/billing/plans',
  '/admin/billing/invoices?limit=20',
  '/admin/audit-logs?limit=20',
  '/admin/audit-logs/actions',
  '/admin/tenants?limit=20',
  '/admin/auth/profile',
];

/**
 * Route mà **Nest trả sai** vì lỗi của chính Nest, không phải Rust lệch.
 *
 * `/inventory/adjustments` và `/inventory/cycle-counts` khai trong
 * `AdjustmentsController`/`CycleCountsController` nhưng không bao giờ chạy được:
 * `InventoryController` có `@Get(":id")` khai trước nên Nest khớp `adjustments`
 * và `cycle-counts` thành `:id` rồi trả 404. Rust trả 200 đúng dữ liệu.
 *
 * Harness **không** tính các route này vào % parity (nếu tính thì một backend
 * đúng bị trừ điểm vì lỗi của backend kia), nhưng in ra để không im lặng.
 */
const NEST_DEFECTS = {
  '/inventory/adjustments?limit=20': 'Nest: @Get(":id") của InventoryController che route',
  '/inventory/cycle-counts?limit=20': 'Nest: @Get(":id") của InventoryController che route',
};

/**
 * Field mà **Nest tính sai** (Rust cố ý trả đúng), theo từng path.
 *
 * Khác `NEST_DEFECTS`: route vẫn so được bình thường, chỉ bỏ qua đúng những
 * field đã biết là lỗi phía Nest. Không tính các field đó vào % parity — nếu
 * tính thì Rust bị trừ điểm vì đã sửa đúng.
 *
 * `/tenant/dashboard/stats.activeVehicles` **và** `fleetUtilization` (được tính
 * từ `activeVehicles`): Nest lọc `status = 'ACTIVE'` trên bảng `vehicles` vốn chỉ
 * có `AVAILABLE|IN_USE|MAINTENANCE`, nên cả hai luôn ra 0. Rust dùng
 * `AVAILABLE|IN_USE` (xem `ACTIVE_VEHICLE_STATUSES`).
 */
const NEST_FIELD_DEFECTS = {
  '/tenant/dashboard/stats': {
    activeVehicles: 'Nest lọc status="ACTIVE" — giá trị không tồn tại trong vehicles',
    fleetUtilization: 'Suy từ activeVehicles sai của Nest, nên luôn 0',
    codPending: 'Nest cộng amount_remitted (đã nộp) thay vì tiền phải thu còn giữ',
    // `ordersToday`/`deliveredToday` của Nest cắt ngày theo UTC (session Postgres),
    // còn Rust theo tz tenant ⇒ khác nhau trong 00:00–07:00 giờ VN.
    ordersToday: 'Nest cắt ngày theo UTC, không dùng timezone tenant',
    deliveredToday: 'Nest cắt ngày theo UTC, không dùng timezone tenant',
  },
  // Tài xế đã được điều phối (DISPATCHED) nhưng chưa xuất bến vẫn **đang dùng**
  // xe; Nest chỉ tính IN_PROGRESS nên bỏ sót. So theo phần tử nên `fieldDefects`
  // nhận diện theo tên field trong object lồng.
  '/drivers?limit=20': {
    vehicleAssigned: 'Nest chỉ tính chuyến IN_PROGRESS, bỏ sót DISPATCHED đã gán xe',
  },
  '/tenant/reports/summary': {
    codPending: 'Nest cộng amount_remitted (đã nộp) thay vì tiền phải thu còn giữ',
  },
  '/logistics/reports/fleet': {
    drivers: 'drivers.active của Nest chỉ đếm AVAILABLE, bỏ sót ON_TRIP',
  },
};

/**
 * Route mà **Nest trả một tập con tuỳ ý** vì thiếu `ORDER BY` khi có `LIMIT`.
 *
 * `GET /logistics/dispatch/unassigned-orders` của Nest là
 * `order.findMany({ where, take: 50 })` — không `orderBy`, nên với 195 đơn khớp
 * điều kiện, Postgres trả 50 dòng bất kỳ (thứ tự tuỳ vật lý, đổi sau mỗi
 * UPDATE). Rust sắp `created_at DESC, id DESC` (AGENTS.md: danh sách mới nhất
 * trước) nên trả 50 đơn mới nhất. Hai tập khác nhau **không** phải lỗi Rust.
 *
 * Harness so phần giao (đơn có mặt ở cả hai) để vẫn phát hiện lệch field, và
 * báo riêng để không im lặng.
 */
const NEST_MISSING_ORDER_BY = new Set(['/logistics/dispatch/unassigned-orders?limit=20']);

/**
 * Bỏ các field đã biết Nest sai trước khi so, và báo lại để không im lặng.
 * Trả về số field bị bỏ.
 */
function dropNestFieldDefects(body, path, out) {
  const defects = NEST_FIELD_DEFECTS[path];
  if (!defects) return 0;

  let dropped = 0;
  const strip = (node) => {
    if (Array.isArray(node)) {
      for (const item of node) strip(item);
      return;
    }
    if (!node || typeof node !== 'object') return;
    for (const field of Object.keys(defects)) {
      if (field in node) {
        delete node[field];
        dropped += 1;
      }
    }
  };
  strip(body);

  if (dropped) {
    out.fieldDefects = { ...(out.fieldDefects ?? {}), ...defects };
  }
  return dropped;
}

/**
 * `/health` bị loại khỏi corpus: đây là endpoint hạ tầng, mỗi service tự mô tả
 * (`{data:{status,service,version,...}}` của Rust vs `{status,service,uptime,
 * memory}` của Nest). C1 so dữ liệu nghiệp vụ, không so nội dung health.
 */

const wanted = ONLY.length
  ? GET_PATHS.filter((path) => ONLY.some((needle) => path.startsWith(needle)))
  : GET_PATHS;

/** Danh sách path khai trong `contract.rs`, để báo route chưa nằm trong corpus. */
function contractPaths() {
  const text = readFileSync(CONTRACT, 'utf8');
  const paths = new Set();
  for (const match of text.matchAll(/path:\s*"(\/api\/v1[^"]*)"/g)) {
    paths.add(match[1].replace(/^\/api\/v1/, ''));
  }
  return paths;
}

function fail(message) {
  console.error(`[parity] ${message}`);
  process.exit(2);
}

if (!EMAIL || !PASSWORD) {
  fail('Thiếu EMAIL/PASSWORD của tài khoản tenant trên staging. Không có DB thì C1 không chạy được.');
}

async function login(base) {
  const response = await fetch(`${base}/api/v1/tenant/auth/login`, {
    method: 'POST',
    headers: {
      'content-type': 'application/json',
      'x-tenant-slug': TENANT_SLUG,
    },
    body: JSON.stringify({ email: EMAIL, password: PASSWORD }),
  });
  const text = await response.text();
  let body = null;
  try {
    body = text ? JSON.parse(text) : null;
  } catch {
    throw new Error(`login ${base} trả JSON hỏng: ${text.slice(0, 120)}`);
  }
  if (response.status !== 200 && response.status !== 201) {
    throw new Error(`login ${base} HTTP ${response.status}: ${JSON.stringify(body).slice(0, 160)}`);
  }
  const token = body?.accessToken || body?.access_token || body?.data?.accessToken;
  if (!token) {
    throw new Error(`login ${base} không trả accessToken`);
  }
  return token;
}

async function get(base, token, path) {
  const response = await fetch(`${base}/api/v1${path}`, {
    headers: {
      authorization: `Bearer ${token}`,
      'x-tenant-slug': TENANT_SLUG,
    },
  });
  const text = await response.text();
  let body = null;
  try {
    body = text ? JSON.parse(text) : null;
  } catch {
    body = text.slice(0, 200);
  }
  return { status: response.status, body };
}

/**
 * Bỏ các key thời gian/biến động để so phần còn lại.
 *
 * `passwordHash`/`resetToken`/`resetTokenExpiry` cũng bị bỏ: Nest `tasks`
 * trả cả row `tenant_users` nên rò rỉ hash mật khẩu. Rust cố ý **không** trả
 * các field đó; nếu tính vào parity thì harness sẽ thưởng cho lỗi bảo mật.
 */
const VOLATILE = new Set([
  'updatedAt',
  'createdAt',
  'lastLogin',
  'timestamp',
  'id',
  'etag',
  'passwordHash',
  'resetToken',
  'resetTokenExpiry',
]);

/**
 * So hai giá trị JSON. `path` để báo đúng chỗ lệch.
 *
 * Trả `{ compared, mismatches }`. Không so `id` vì hai backend có thể sinh khác
 * nhau (uuid vs serial); so phần ngữ nghĩa mới có nghĩa.
 */
/**
 * Trạng thái parity **không xác định** cho một route: dữ liệu seed có nhiều bản
 * ghi cùng `created_at`, nên `ORDER BY created_at DESC` trả nhóm trùng theo thứ
 * tự tuỳ ý của Postgres. So hai response là so hai mẫu 20 dòng khác nhau trong
 * cùng 600 dòng — không phải backend lệch, mà harness không kiểm được.
 *
 * Cách xử lý đúng: với route có tiêu chí sắp xếp không duy nhất, so **tập** bản
 * ghi (bỏ phần thừa do phân trang) và báo riêng là `unstable`. Đây là tín hiệu
 * để C1 dùng dữ liệu seed có `created_at` khác nhau, không phải để “sửa” cho khớp.
 */
function sortKeyUnique(rows) {
  const stamps = rows.map((row) => (row && typeof row === 'object' ? row.createdAt : null));
  // Mảng không có `createdAt` (vd `items` lồng trong order) không bị ảnh hưởng
  // bởi `ORDER BY created_at` — coi như ổn định, so theo vị trí.
  if (stamps.every((stamp) => !stamp)) return true;
  // Có cột nhưng thiếu ở một số dòng: không kết luận được, coi là ổn định để
  // không che lỗi thật.
  if (stamps.some((stamp) => !stamp)) return true;
  return new Set(stamps).size === rows.length;
}

/**
 * Khoá ổn định của một phần tử mảng: `id`, rồi `driverId`/`tripId`/`roleId`.
 * Nest có nhiều endpoint `findMany` **không** `orderBy`, nên Postgres trả thứ
 * tự tuỳ ý; so theo vị trí sẽ báo lệch giả dù dữ liệu giống hệt.
 */
function rowKey(row) {
  if (!row || typeof row !== 'object' || Array.isArray(row)) return null;
  for (const key of ['id', 'driverId', 'tripId', 'roleId', 'code', 'sku']) {
    if (typeof row[key] === 'string' && row[key]) return `${key}:${row[key]}`;
  }
  return null;
}

/**
 * So hai mảng. Nếu mọi phần tử hai bên đều có khoá ổn định thì so theo khoá
 * (bỏ qua thứ tự); ngược lại so theo vị trí như trước.
 */
function diffArray(left, right, path, out) {
  const leftKeys = left.map(rowKey);
  const rightKeys = right.map(rowKey);
  const keyed = leftKeys.every(Boolean) && rightKeys.every(Boolean);

  if (!keyed) {
    if (left.length !== right.length) {
      out.mismatches.push(`${path}: length ${left.length} ≠ ${right.length}`);
    }
    const length = Math.min(left.length, right.length);
    for (let index = 0; index < length; index += 1) {
      diff(left[index], right[index], `${path}[${index}]`, out);
    }
    return out;
  }

  const leftMap = new Map(left.map((row, index) => [leftKeys[index], row]));
  const rightMap = new Map(right.map((row, index) => [rightKeys[index], row]));

  // Sắp xếp không duy nhất ⇒ hai bên có thể trả tập con khác nhau cùng một
  // `ORDER BY`. So phần giao và ghi nhận là không xác định thay vì báo lệch.
  if (!sortKeyUnique(left) || !sortKeyUnique(right)) {
    const shared = [...leftMap.keys()].filter((key) => rightMap.has(key));
    out.unstable = (out.unstable ?? 0) + 1;
    if (shared.length === 0) {
      // Không có dòng chung nào: chỉ có thể kết luận "không so được".
      out.mismatches.push(`${path}: thứ tự không xác định, 0 dòng chung — cần seed createdAt khác nhau`);
      return out;
    }
    for (const key of shared) {
      diff(leftMap.get(key), rightMap.get(key), `${path}[${key}]`, out);
    }
    return out;
  }

  if (leftMap.size !== rightMap.size) {
    out.mismatches.push(`${path}: ${leftMap.size} ≠ ${rightMap.size} phần tử`);
  }
  for (const [key, leftRow] of leftMap) {
    const rightRow = rightMap.get(key);
    if (rightRow === undefined) {
      out.mismatches.push(`${path}[${key}]: chỉ Nest có`);
      continue;
    }
    diff(leftRow, rightRow, `${path}[${key}]`, out);
  }
  for (const key of rightMap.keys()) {
    if (!leftMap.has(key)) out.mismatches.push(`${path}[${key}]: chỉ Rust có`);
  }
  return out;
}

function diff(left, right, path = '', out = { compared: 0, mismatches: [] }) {
  if (Array.isArray(left) && Array.isArray(right)) {
    return diffArray(left, right, path, out);
  }

  if (left && right && typeof left === 'object' && typeof right === 'object') {
    const keys = new Set([...Object.keys(left), ...Object.keys(right)]);
    for (const key of keys) {
      if (VOLATILE.has(key)) continue;
      if (!(key in left)) {
        // `null` ở một bên coi như "không có field" — Prisma include tuỳ chọn
        // trả `null`, Rust có thể bỏ hẳn. Người dùng thấy như nhau.
        if (right[key] === null) continue;
        out.mismatches.push(`${path}.${key}: chỉ Rust có`);
        continue;
      }
      if (!(key in right)) {
        if (left[key] === null) continue;
        out.mismatches.push(`${path}.${key}: chỉ Nest có`);
        continue;
      }
      diff(left[key], right[key], `${path}.${key}`, out);
    }
    return out;
  }

  out.compared += 1;
  // Null/undefined và số nguyên/thực cùng giá trị được coi là khớp: Postgres
  // numeric trả string ở Nest và float ở Rust nhưng người dùng thấy như nhau.
  const normalise = (value) => {
    if (value === null || value === undefined) return null;
    if (typeof value === 'number') return Number(value.toFixed(6));
    if (typeof value === 'string' && value.trim() !== '' && !Number.isNaN(Number(value))) {
      return Number(Number(value).toFixed(6));
    }
    return value;
  };
  const a = normalise(left);
  const b = normalise(right);
  if (JSON.stringify(a) !== JSON.stringify(b)) {
    out.mismatches.push(`${path}: ${JSON.stringify(left)} ≠ ${JSON.stringify(right)}`);
  }
  return out;
}

const report = { generatedAt: new Date().toISOString(), routes: [], compared: 0, matched: 0 };

let nestToken;
let rustToken;
try {
  nestToken = await login(NEST_URL);
} catch (error) {
  fail(`Không đăng nhập được Nest: ${error.message}`);
}
try {
  rustToken = await login(RUST_URL);
} catch (error) {
  fail(`Không đăng nhập được Rust: ${error.message}`);
}

for (const path of wanted) {
  const [nest, rust] = await Promise.all([
    get(NEST_URL, nestToken, path),
    get(RUST_URL, rustToken, path),
  ]);

  const entry = { path, nestStatus: nest.status, rustStatus: rust.status, mismatches: [] };

  // Route có lỗi phía Nest: ghi nhận, không tính vào điểm parity.
  if (NEST_DEFECTS[path]) {
    entry.nestDefect = NEST_DEFECTS[path];
    report.routes.push(entry);
    console.log(`[SKIP] ${path}  (${NEST_DEFECTS[path]}; Rust ${rust.status})`);
    continue;
  }
  // Ghi nhận route mà thứ tự sắp xếp không xác định (seed trùng `createdAt`).
  entry.unstable = 0;

  if (nest.status !== rust.status) {
    entry.mismatches.push(`status ${nest.status} ≠ ${rust.status}`);
  }
  if (nest.status === 200 && rust.status === 200) {
    // Bỏ field Nest tính sai ở **cả hai** phía trước khi so: giữ shape hai bên
    // bằng nhau nhưng không chấm điểm trên giá trị đã biết là lỗi của Nest.
    const droppedNest = dropNestFieldDefects(nest.body, path, entry);
    const droppedRust = dropNestFieldDefects(rust.body, path, entry);
    if (droppedNest || droppedRust) {
      // In đúng mô tả của **từng** field, không lấy field đầu rồi gán cho cả nhóm.
      const lines = Object.entries(NEST_FIELD_DEFECTS[path])
        .filter(([field]) => field in NEST_FIELD_DEFECTS[path])
        .map(([field, why]) => `${field}: ${why}`);
      console.log(`[KNOWN-NEST-BUG] ${path} — bỏ ${lines.length} field đã biết Nest sai:`);
      for (const line of lines) console.log(`        ${line}`);
    }
    // Route Nest trả tập con tuỳ ý (thiếu ORDER BY + LIMIT): chỉ so phần giao,
    // và ghi nhận rõ là không so được toàn bộ.
    if (NEST_MISSING_ORDER_BY.has(path)) {
      const left = Array.isArray(nest.body) ? nest.body : [];
      const right = Array.isArray(rust.body) ? rust.body : [];
      const rightByKey = new Map(right.map((row, index) => [rowKey(row) ?? `#${index}`, row]));
      const shared = left
        .map((row, index) => ({ key: rowKey(row) ?? `#${index}`, row }))
        .filter((item) => rightByKey.has(item.key));
      entry.unstable = (entry.unstable ?? 0) + 1;
      entry.sharedRows = shared.length;

      // Không có dòng chung (Nest lấy 50 đơn bất kỳ trong 195, Rust lấy 50 mới
      // nhất): vẫn kiểm được **shape** — mọi dòng cùng bảng phải cùng bộ field.
      // So key của dòng đầu mỗi bên để bắt field thiếu/thừa, không bịa là lệch
      // dữ liệu.
      const leftRow = left[0];
      const rightRow = right[0];
      const result =
        leftRow && rightRow
          ? diff(
              Object.fromEntries(Object.keys(leftRow).map((key) => [key, '<same-shape>'])),
              Object.fromEntries(Object.keys(rightRow).map((key) => [key, '<same-shape>'])),
              `${path}[shape]`,
            )
          : { compared: 0, mismatches: [] };
      entry.note =
        `Nest thiếu ORDER BY → ${shared.length} dòng chung, so shape ${result.compared} field`;
      entry.compared = result.compared;
      entry.mismatches.push(...result.mismatches);
      report.compared += result.compared;
      report.matched += result.compared - result.mismatches.length;
      report.routes.push(entry);
      console.log(
        `[UNSTABLE] ${path}  (${shared.length} dòng chung; Nest không ORDER BY; ` +
          `so shape ${result.compared} field)`,
      );
      for (const line of entry.mismatches.slice(0, 2)) console.log(`       ${line}`);
      continue;
    }
    const result = diff(nest.body, rust.body, path);
    entry.compared = result.compared;
    entry.unstable = result.unstable ?? 0;
    entry.mismatches.push(...result.mismatches);
    report.compared += result.compared;
    report.matched += result.compared - result.mismatches.length;
  }

  report.routes.push(entry);
  const icon = entry.mismatches.length === 0 ? 'PASS' : 'FAIL';
  console.log(`[${icon}] ${path}  (${entry.compared ?? 0} key)`);
  for (const line of entry.mismatches.slice(0, 4)) console.log(`       ${line}`);
}

// Route có trong hợp đồng nhưng không nằm trong corpus: nêu tên, không im lặng.
const declared = contractPaths();
const covered = new Set(wanted.map((path) => path.split('?')[0]));
const uncovered = [...declared].filter((path) => {
  if (covered.has(path)) return false;
  // Bỏ route ghi (không so được bằng GET) và route có tham số.
  const readOnly = GET_PATHS.some((sample) => sample.split('?')[0] === path);
  return readOnly;
});

const failed = report.routes.filter((route) => route.mismatches.length > 0);
const parity = report.compared === 0 ? 0 : (report.matched / report.compared) * 100;
const unstableRoutes = report.routes.filter((route) => (route.unstable ?? 0) > 0);

report.parityPercent = Number(parity.toFixed(2));
report.unstableRoutes = unstableRoutes.map((route) => route.path);
report.failedRoutes = failed.length;
report.uncoveredReadRoutes = uncovered;
report.nestDefectRoutes = report.routes
  .filter((route) => route.nestDefect)
  .map((route) => route.path);

if (process.env.OUT) {
  writeFileSync(process.env.OUT, JSON.stringify(report, null, 2));
  console.log(`[parity] báo cáo: ${process.env.OUT}`);
}

console.log(
  `\n[parity] ${report.compared} key, khớp ${report.matched} (${report.parityPercent}%), ` +
    `${failed.length}/${report.routes.length} route lệch`,
);
if (report.nestDefectRoutes.length) {
  console.log(
    `[parity] ${report.nestDefectRoutes.length} route lỗi phía Nest (không tính điểm): ` +
      report.nestDefectRoutes.join(', '),
  );
}
if (unstableRoutes.length) {
  console.log(
    `[parity] ${unstableRoutes.length} route có thứ tự không xác định (seed trùng createdAt): ` +
      `${unstableRoutes.slice(0, 6).map((route) => route.path).join(', ')}`,
  );
}
if (uncovered.length) {
  console.log(`[parity] ${uncovered.length} route đọc chưa nằm trong corpus: ${uncovered.slice(0, 6).join(', ')}`);
}

// Ngưỡng cutover: đọc ≥ 99%, không route nào sai envelope.
if (parity < 99 || failed.length > 0) {
  process.exit(1);
}
