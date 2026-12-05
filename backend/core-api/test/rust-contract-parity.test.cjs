'use strict';

/**
 * Parity 2 chiều giữa controller Nest và khung route Rust thật.
 *
 * Khác `rust-route-parity.test.cjs` (chỉ so manifest meta.rs), test này đọc
 * chính `routes/contract.rs` — bảng sinh từ Nest và được `routes/mod.rs` dùng
 * để dựng axum router. Vì vậy nó bắt được drift như:
 *   - route thừa trong Rust (`/admin/clients`, `/ai-insights/...`)
 *   - route Nest bị thiếu
 *   - path còn `:id` (axum 0.8 panic)
 *
 * Chạy: node --test backend/core-api/test/
 */

const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');

const REPO_ROOT = path.resolve(__dirname, '../../..');
const CONTRACT_RS = path.join(
  REPO_ROOT,
  'backend/rust-api/crates/api/src/routes/contract.rs',
);
const ROUTES_DIR = path.join(REPO_ROOT, 'backend/rust-api/crates/api/src/routes');
const META_RS = path.join(ROUTES_DIR, 'meta.rs');
const MODULES_DIR = path.join(REPO_ROOT, 'backend/core-api/src/modules');

/** Route của chính Rust API, không thuộc hợp đồng Nest. */
const RUST_ONLY = new Set(['GET /api/v1/meta/routes']);

const MAX_DIFF_LINES = 20;

function walk(dir, suffix, out = []) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) walk(full, suffix, out);
    else if (entry.name.endsWith(suffix)) out.push(full);
  }
  return out;
}

function stripQuotes(value) {
  return String(value || '').trim().replace(/^['"`]|['"`]$/g, '');
}

function normalizePath(value) {
  const joined = '/' + String(value || '').replace(/^\/+/, '');
  return joined.replace(/\/{2,}/g, '/').replace(/\/$/, '') || '/';
}

function collectNestRoutes() {
  const routes = new Set();
  for (const file of walk(MODULES_DIR, '.controller.ts')) {
    const source = fs.readFileSync(file, 'utf8');
    const controller = source.match(/@Controller\(([^)]*)\)/);
    const base = controller ? stripQuotes(controller[1]) : '';
    const pattern = /@(Get|Post|Patch|Put|Delete)\(\s*(?:['"`]([^'"`]*)['"`])?\s*\)/g;
    let match;
    while ((match = pattern.exec(source)) !== null) {
      const segment = match[2] ? stripQuotes(match[2]) : '';
      const routePath = normalizePath(base ? `${base}/${segment}` : segment)
        .split('/')
        .map((part) => (part.startsWith(':') ? `{${part.slice(1)}}` : part))
        .join('/');
      routes.add(`${match[1].toUpperCase()} /api/v1${routePath}`);
    }
  }
  return routes;
}

/** Đọc bảng sinh trong contract.rs. */
function collectContractRoutes() {
  const source = fs.readFileSync(CONTRACT_RS, 'utf8');
  const pattern =
    /RouteDef \{\s*method: "(GET|POST|PATCH|PUT|DELETE)",\s*path: "([^"]+)",\s*module: "([^"]+)",\s*public: (true|false),\s*\}/g;
  const routes = [];
  let match;
  while ((match = pattern.exec(source)) !== null) {
    routes.push({
      method: match[1],
      path: match[2],
      module: match[3],
      public: match[4] === 'true',
    });
  }
  return routes;
}

/** Route khai báo thật trong các router còn lại (health/auth) + meta. */
function collectRealRoutes() {
  const routes = new Set();
  for (const file of ['health.rs', 'auth.rs', 'meta.rs']) {
    const source = fs.readFileSync(path.join(ROUTES_DIR, file), 'utf8');
    const pattern = /\.route\(\s*"([^"]+)"\s*,\s*(get|post|patch|put|delete)\(/g;
    let match;
    while ((match = pattern.exec(source)) !== null) {
      routes.add(`${match[2].toUpperCase()} /api/v1${match[1] === '/' ? '' : match[1]}`);
    }
  }
  return routes;
}

function parseMetaList(name) {
  const source = fs.readFileSync(META_RS, 'utf8');
  const pattern = new RegExp(`const ${name}: &\\[&str\\] = &\\[(.*?)\\];`, 's');
  const match = source.match(pattern);
  assert.ok(match, `meta.rs thiếu ${name}`);
  return [...match[1].matchAll(/"([^"]+)"/g)].map((item) => item[1]);
}

function capLines(lines) {
  return lines.slice(0, MAX_DIFF_LINES).join('\n');
}

const nest = collectNestRoutes();
const contract = collectContractRoutes();
const contractSet = new Set(contract.map((route) => `${route.method} ${route.path}`));

test('contract.rs có đúng 287 route, không trùng', () => {
  assert.strictEqual(contract.length, 287, `contract.rs có ${contract.length} route`);
  assert.strictEqual(contractSet.size, contract.length, 'contract.rs có route trùng');
});

test('contract.rs === controller Nest (2 chiều, đúng method + path)', () => {
  const missing = [...nest].filter((route) => !contractSet.has(route)).sort();
  const phantom = [...contractSet].filter((route) => !nest.has(route)).sort();

  assert.deepStrictEqual(
    missing,
    [],
    `route Nest thiếu trong contract.rs (tối đa ${MAX_DIFF_LINES} dòng):\n${capLines(missing)}`,
  );
  assert.deepStrictEqual(
    phantom,
    [],
    `route contract.rs không có ở Nest (tối đa ${MAX_DIFF_LINES} dòng):\n${capLines(phantom)}`,
  );
});

test('path contract.rs dùng {param}, không còn :param', () => {
  const legacy = contract
    .filter((route) => route.path.split('/').some((segment) => segment.startsWith(':')))
    .map((route) => route.path);
  assert.deepStrictEqual(legacy, [], `path còn cú pháp axum 0.7:\n${capLines(legacy)}`);
});

test('router thật (health/auth/meta) nằm trong hợp đồng hoặc RUST_ONLY', () => {
  const real = collectRealRoutes();
  const stray = [...real]
    .filter((route) => !nest.has(route) && !RUST_ONLY.has(route))
    .sort();
  assert.deepStrictEqual(
    stray,
    [],
    `route thật không có trong hợp đồng:\n${capLines(stray)}`,
  );
});

test('meta.rs: PENDING là toàn bộ 287 route Nest, không khai tay IMPLEMENTED', () => {
  const pending = parseMetaList('PENDING');
  assert.strictEqual(pending.length, 287);

  // PENDING sinh từ chính controller Nest nhưng còn cú pháp `:id`; Nest ở đây
  // đã chuẩn hoá `{id}` nên phải đổi trước khi so.
  const normalized = pending.map((route) =>
    route.replace(/:([A-Za-z_][A-Za-z0-9_]*)/g, '{$1}'),
  );
  const pendingSet = new Set(normalized);
  const missing = [...nest].filter((route) => !pendingSet.has(route)).sort();
  const phantom = normalized.filter((route) => !nest.has(route)).sort();
  assert.deepStrictEqual(missing, [], `Nest có nhưng PENDING thiếu:\n${capLines(missing)}`);
  assert.deepStrictEqual(phantom, [], `PENDING có nhưng Nest không có:\n${capLines(phantom)}`);

  // `implemented` phải sinh từ router thật. Khai tay lại là mầm lệch số liệu.
  const source = fs.readFileSync(META_RS, 'utf8');
  assert.ok(
    !/const IMPLEMENTED/.test(source),
    'meta.rs không được khai tay IMPLEMENTED — lấy từ routes::real_paths()',
  );
  assert.ok(
    /super::real_paths\(\)/.test(source),
    'meta.rs phải đọc routes::real_paths()',
  );
});

test('route public được đánh dấu đúng ở các mốc auth', () => {
  const byKey = new Map(contract.map((route) => [`${route.method} ${route.path}`, route]));
  assert.strictEqual(byKey.get('POST /api/v1/tenant/auth/login').public, true);
  assert.strictEqual(byKey.get('POST /api/v1/tenant/auth/refresh').public, true);
  assert.strictEqual(byKey.get('GET /api/v1/tenant/auth/profile').public, false);
  assert.strictEqual(byKey.get('GET /api/v1/public/track/{trackingCode}').public, true);
  assert.strictEqual(byKey.get('GET /api/v1/orders').public, false);
});
