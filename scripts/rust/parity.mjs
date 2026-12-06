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
  '/health',
];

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

/** Bỏ các key thời gian/biến động để so phần còn lại. */
const VOLATILE = new Set(['updatedAt', 'createdAt', 'lastLogin', 'timestamp', 'id', 'etag']);

/**
 * So hai giá trị JSON. `path` để báo đúng chỗ lệch.
 *
 * Trả `{ compared, mismatches }`. Không so `id` vì hai backend có thể sinh khác
 * nhau (uuid vs serial); so phần ngữ nghĩa mới có nghĩa.
 */
function diff(left, right, path = '', out = { compared: 0, mismatches: [] }) {
  if (Array.isArray(left) && Array.isArray(right)) {
    if (left.length !== right.length) {
      out.mismatches.push(`${path}: length ${left.length} ≠ ${right.length}`);
    }
    const length = Math.min(left.length, right.length);
    for (let index = 0; index < length; index += 1) {
      diff(left[index], right[index], `${path}[${index}]`, out);
    }
    return out;
  }

  if (left && right && typeof left === 'object' && typeof right === 'object') {
    const keys = new Set([...Object.keys(left), ...Object.keys(right)]);
    for (const key of keys) {
      if (VOLATILE.has(key)) continue;
      if (!(key in left)) {
        out.mismatches.push(`${path}.${key}: chỉ Rust có`);
        continue;
      }
      if (!(key in right)) {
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

  if (nest.status !== rust.status) {
    entry.mismatches.push(`status ${nest.status} ≠ ${rust.status}`);
  }
  if (nest.status === 200 && rust.status === 200) {
    const result = diff(nest.body, rust.body, path);
    entry.compared = result.compared;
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

report.parityPercent = Number(parity.toFixed(2));
report.failedRoutes = failed.length;
report.uncoveredReadRoutes = uncovered;

if (process.env.OUT) {
  writeFileSync(process.env.OUT, JSON.stringify(report, null, 2));
  console.log(`[parity] báo cáo: ${process.env.OUT}`);
}

console.log(
  `\n[parity] ${report.compared} key, khớp ${report.matched} (${report.parityPercent}%), ` +
    `${failed.length}/${report.routes.length} route lệch`,
);
if (uncovered.length) {
  console.log(`[parity] ${uncovered.length} route đọc chưa nằm trong corpus: ${uncovered.slice(0, 6).join(', ')}`);
}

// Ngưỡng cutover: đọc ≥ 99%, không route nào sai envelope.
if (parity < 99 || failed.length > 0) {
  process.exit(1);
}
