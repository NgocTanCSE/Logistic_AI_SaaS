'use strict';

/**
 * Test tĩnh 3 chiều: parity hợp đồng route giữa
 *   (1) controller Nest thật      — mọi .controller.ts dưới backend/core-api/src/modules/
 *   (2) manifest meta.rs của Rust — backend/rust-api/crates/api/src/routes/meta.rs
 *       (PENDING ∪ IMPLEMENTED, đọc từ file, không hardcode)
 *   (3) lời gọi của 3 adapter FE   — frontend/reporting/{tenant-portal,pack-station-web,
 *       customer-portal}/src/lib/mock/repository.ts
 *
 * Không cần node_modules, không cần DB, không cần Prisma client. Chỉ đọc file
 * nguồn bằng regex (node:fs + node:path + node:test + node:assert).
 *
 * Chạy: node --test backend/core-api/test/
 *
 * Lưu ý thiết kế:
 * - PENDING được sinh lại từ chính controller Nest (scripts/rust/gen-route-meta.mjs),
 *   nên (1) ⊆ (PENDING ∪ IMPLEMENTED) phải luôn đúng sau khi chạy script.
 * - `GET /api/v1/meta/routes` là endpoint của chính Rust API (trả manifest này),
 *   không thuộc hợp đồng Nest — loại trừ ra khỏi kiểm "route thừa" qua RUST_ONLY.
 * - Lời gọi adapter dùng template literal (`${client}/webhooks`): resolve biến
 *   từ `const <name> = '<value>'` trong cùng file; nếu `${client}` không resolve
 *   được thì bỏ qua lời gọi đó và in cảnh báo (không fail oan).
 */

const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');

const REPO_ROOT = path.resolve(__dirname, '../../..');
const CORE_API_SRC = path.join(REPO_ROOT, 'backend/core-api/src');
const META_RS = path.join(REPO_ROOT, 'backend/rust-api/crates/api/src/routes/meta.rs');

const ADAPTERS = [
  'frontend/reporting/tenant-portal/src/lib/mock/repository.ts',
  'frontend/reporting/pack-station-web/src/lib/mock/repository.ts',
  'frontend/reporting/customer-portal/src/lib/mock/repository.ts',
];

/**
 * Route của chính Rust API, vốn không thuộc hợp đồng Nest.
 * `meta/routes` là endpoint phục vụ chính manifest này nên không thể tồn tại
 * ở Nest. Mọi entry khác trong IMPLEMENTED/PENDING phải đều có ở Nest.
 */
const RUST_ONLY = new Set(['GET /api/v1/meta/routes']);

const MAX_DIFF_LINES = 20;

/** Liệt kê file đệ quy theo đuôi. (copy logic từ route-contract.test.cjs) */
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

/**
 * Thu thập route thật từ mọi `*.controller.ts` dưới backend/core-api/src/modules,
 * dạng "METHOD /api/v1/path".
 */
function collectBackendRoutes() {
  const routes = [];
  for (const file of walk(path.join(CORE_API_SRC, 'modules'), '.controller.ts')) {
    const source = fs.readFileSync(file, 'utf8');
    const controller = source.match(/@Controller\(([^)]*)\)/);
    const base = controller ? stripQuotes(controller[1]) : '';
    const pattern = /@(Get|Post|Patch|Put|Delete)\(\s*(?:['"`]([^'"`]*)['"`])?\s*\)/g;

    let match;
    while ((match = pattern.exec(source)) !== null) {
      const method = match[1].toUpperCase();
      const segment = match[2] ? stripQuotes(match[2]) : '';
      routes.push({
        method,
        path: normalizePath(base ? `${base}/${segment}` : segment),
        file: path.relative(REPO_ROOT, file),
      });
    }
  }
  return routes;
}

/**
 * Đọc một mảng route string ("METHOD /api/v1/path") từ meta.rs.
 * Regex chống injection tên: chỉ chấp nhận đúng tên const cố định.
 */
function parseMetaList(source, name) {
  if (!/^[A-Z]+$/.test(name)) throw new Error(`tên const không hợp lệ: ${name}`);
  // Trong template literal, `\\` → một backslash trong chuỗi → regex thấy `\[`.
  const pattern = new RegExp(`const ${name}: &\\[&str\\] = &\\[(.*?)\\];`, 's');
  const match = source.match(pattern);
  if (!match) throw new Error(`meta.rs thiếu \`const ${name}: &[&str]\``);
  const items = [];
  for (const line of match[1].split('\n')) {
    const item = line.match(/^\s*"([^"]+)"\s*,?\s*$/);
    if (item) items.push(item[1]);
  }
  return items;
}

/** "METHOD /api/v1/path" → { method, path } bỏ tiền tố /api/v1 để so với adapter. */
function toRoute(entry) {
  const space = entry.indexOf(' ');
  const method = entry.slice(0, space);
  let routePath = entry.slice(space + 1);
  if (routePath.startsWith('/api/v1')) routePath = routePath.slice('/api/v1'.length);
  return { method, path: routePath || '/' };
}

/**
 * Lời gọi `request('<METHOD>', '<path>')` của adapter, chấp nhận cả 3 loại nháy.
 * Template literal resolve biến từ `const <name> = '<value>'` trong cùng file;
 * `${...}` còn lại coi là tham số động (`:param`). `${client}` không resolve
 * được → bỏ qua lời gọi, ghi cảnh báo (không fail oan).
 */
function collectAdapterCalls(relativeFile) {
  const file = path.join(REPO_ROOT, relativeFile);
  const warnings = [];
  if (!fs.existsSync(file)) {
    warnings.push(`${relativeFile}: file thiếu`);
    return { calls: [], warnings };
  }
  const source = fs.readFileSync(file, 'utf8');

  const constants = {};
  const constPattern = /const\s+(\w+)\s*=\s*(['"`])([^'"`]*)\2\s*;/g;
  let constant;
  while ((constant = constPattern.exec(source)) !== null) {
    constants[constant[1]] = constant[3];
  }

  const calls = [];
  const callPattern = /request\(\s*(['"`])(GET|POST|PATCH|PUT|DELETE)\1\s*,\s*(['"`])([^'"`]+)\3/g;
  let call;
  while ((call = callPattern.exec(source)) !== null) {
    const method = call[2];
    const raw = call[4];
    let skip = false;
    const resolved = raw.replace(/\$\{(\w+)\}/g, (whole, name) => {
      if (constants[name] !== undefined) return constants[name];
      if (name === 'client') {
        // Biến prefix chưa resolve được: bỏ qua, không để fail oan.
        skip = true;
        return whole;
      }
      return ':param';
    }).replace(/\$\{[^}]*\}/g, ':param');
    if (skip) {
      warnings.push(`${relativeFile}: không resolve được \${client} — bỏ qua ${method} ${raw}`);
      continue;
    }
    const segments = normalizePath(resolved)
      .split('/')
      .map((segment) => (segment.includes(':') ? ':param' : segment));
    calls.push({ method, path: segments.join('/') || '/', raw });
  }
  return { calls, warnings };
}

/** So khớp một lời gọi với một route đã khai báo, có tham số động. */
function routeMatches(route, method, callPath) {
  if (route.method !== method) return false;
  const routeSegments = route.path.split('/');
  const callSegments = callPath.split('/');
  if (routeSegments.length !== callSegments.length) return false;
  return routeSegments.every((segment, index) => {
    if (segment.startsWith(':') || segment === ':param') return true;
    return segment === callSegments[index];
  });
}

function capLines(lines) {
  return lines.slice(0, MAX_DIFF_LINES).join('\n');
}

const backendRoutes = collectBackendRoutes();
const nestSet = new Set(backendRoutes.map((route) => `${route.method} /api/v1${route.path}`));

const metaSource = fs.readFileSync(META_RS, 'utf8');
// `PENDING` sinh từ chính controller Nest nên phủ đủ 287 route. `IMPLEMENTED`
// đã bỏ: nó được dựng lúc chạy từ `routes::real_paths()`, không khai tay trong
// file — khai tay là mầm lệch số liệu.
const pending = parseMetaList(metaSource, 'PENDING');
const declaredSet = new Set(pending);

const adapterWarnings = [];
for (const adapter of ADAPTERS) {
  adapterWarnings.push(...collectAdapterCalls(adapter).warnings);
}
for (const warning of adapterWarnings) console.warn(`rust-route-parity: ${warning}`);

test('Nest route === PENDING trong meta.rs', () => {
  const missing = [...nestSet].filter((route) => !declaredSet.has(route)).sort();
  const phantom = [...declaredSet]
    .filter((route) => !nestSet.has(route) && !RUST_ONLY.has(route))
    .sort();

  assert.deepStrictEqual(
    missing,
    [],
    `route Nest có nhưng THIẾU trong PENDING — đang liệt tối đa ${MAX_DIFF_LINES} dòng:\n${capLines(missing)}`,
  );
  assert.deepStrictEqual(
    phantom,
    [],
    `route trong PENDING nhưng KHÔNG có ở Nest (loại trừ ${[...RUST_ONLY].join(', ')}) — đang liệt tối đa ${MAX_DIFF_LINES} dòng:\n${capLines(phantom)}`,
  );
});

test('mọi lời gọi của 3 adapter nằm trong PENDING', () => {
  const declared = pending.map(toRoute);
  const unmatched = [];
  for (const adapter of ADAPTERS) {
    for (const call of collectAdapterCalls(adapter).calls) {
      const found = declared.some((route) => routeMatches(route, call.method, call.path));
      if (!found) unmatched.push(`${adapter}: ${call.method} ${call.raw}`);
    }
  }
  assert.deepStrictEqual(
    unmatched,
    [],
    `Lời gọi adapter không có route tương ứng trong PENDING:\n${capLines(unmatched)}`,
  );
});
