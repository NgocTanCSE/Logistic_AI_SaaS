'use strict';

/**
 * Test tĩnh: hợp đồng route giữa adapter REST của frontend và controller thật.
 *
 * Không cần node_modules, không cần DB, không cần Prisma client. Chỉ đọc file
 * nguồn bằng regex. Mục đích: bắt tái diễn lỗi "FE gọi path mà BE không có",
 * loại lỗi đã từng làm ~45 nhóm route trả 404 trong im lặng.
 *
 * Chạy: node --test backend/core-api/test/
 */

const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');

const REPO_ROOT = path.resolve(__dirname, '../../..');
const CORE_API_SRC = path.join(REPO_ROOT, 'backend/core-api/src');

const ADAPTERS = [
  'frontend/reporting/tenant-portal/src/lib/mock/repository.ts',
  'frontend/reporting/pack-station-web/src/lib/mock/repository.ts',
  'frontend/reporting/customer-portal/src/lib/mock/repository.ts',
];

/** Liệt kê file đệ quy theo đuôi. */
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
 * Thu thập route thật từ mọi `*.controller.ts`.
 *
 * Nest áp decorator theo thứ tự khai báo, nên chỉ cần tập hợp (method, path);
 * test này kiểm tra "có tồn tại" chứ không kiểm tra thứ tự match.
 */
function collectBackendRoutes() {
  const routes = [];
  for (const file of walk(CORE_API_SRC, '.controller.ts')) {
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
 * Path literal của adapter, có thay biến cục bộ (`${packLog}`) bằng giá trị
 * khai báo trong chính file đó.
 */
function collectAdapterCalls(relativeFile) {
  const file = path.join(REPO_ROOT, relativeFile);
  if (!fs.existsSync(file)) return [];
  const source = fs.readFileSync(file, 'utf8');

  const constants = {};
  const constPattern = /const\s+(\w+)\s*=\s*'([^']*)'\s*;/g;
  let constant;
  while ((constant = constPattern.exec(source)) !== null) {
    constants[constant[1]] = constant[2];
  }

  const calls = [];
  const callPattern = /request\(\s*'([A-Z]+)'\s*,\s*[`']([^`']*)[`']/g;
  let call;
  while ((call = callPattern.exec(source)) !== null) {
    const method = call[1];
    let raw = call[2];
    raw = raw.replace(/\$\{(\w+)\}/g, (_, name) => constants[name] ?? ':var');
    raw = raw.replace(/\$\{[^}]*\}/g, ':var');
    const segments = normalizePath(raw)
      .split('/')
      .map((segment) => (segment.includes(':') ? ':param' : segment));
    calls.push({ method, path: segments.join('/') || '/', raw: call[2] });
  }
  return calls;
}

/** So khớp một lời gọi với một route backend, có tham số động. */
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

const backendRoutes = collectBackendRoutes();

test('backend có ít nhất 200 route (chống parse hỏng)', () => {
  assert.ok(
    backendRoutes.length >= 200,
    `chỉ thu được ${backendRoutes.length} route — regex hỏng hoặc đường dẫn sai`,
  );
});

test('mọi lời gọi adapter khớp route thật của core-api', () => {
  const unmatched = [];
  for (const adapter of ADAPTERS) {
    for (const call of collectAdapterCalls(adapter)) {
      const found = backendRoutes.some((route) => routeMatches(route, call.method, call.path));
      if (!found) unmatched.push(`${adapter}: ${call.method} ${call.raw}`);
    }
  }
  assert.deepStrictEqual(unmatched, [], `Lời gọi không có route tương ứng:\n${unmatched.join('\n')}`);
});

test('các route từng bị thiếu vẫn tồn tại', () => {
  const required = [
    ['GET', '/tenant/dashboard/stats'],
    ['GET', '/tenant/settings'],
    ['GET', '/tenant/reports/summary'],
    ['GET', '/tenant/billing/invoices'],
    ['POST', '/orders/bulk/upload'],
    ['POST', '/orders/:id/status'],
    ['POST', '/logistics/sos'],
    ['GET', '/logistics/sos'],
    ['GET', '/logistics/drivers/ranking'],
    ['GET', '/logistics/drivers/:id/trip-log'],
    ['POST', '/inventory/putaway-suggestion'],
    ['PATCH', '/logistics/finance/expenses/:id/decision'],
    ['PATCH', '/webhooks/:id'],
    ['POST', '/vehicles/fuel'],
    ['POST', '/vehicles/maintenance'],
    ['GET', '/return-reasons'],
  ];

  const missing = required.filter(
    ([method, target]) => !backendRoutes.some((route) => routeMatches(route, method, target)),
  );
  assert.deepStrictEqual(
    missing.map(([method, target]) => `${method} ${target}`),
    [],
    'Các route sau vẫn thiếu',
  );
});

test('không có route trùng method + path', () => {
  const seen = new Map();
  const duplicates = [];
  for (const route of backendRoutes) {
    const key = `${route.method} ${route.path}`;
    if (seen.has(key)) duplicates.push(`${key} (${seen.get(key)} và ${route.file})`);
    else seen.set(key, route.file);
  }
  assert.deepStrictEqual(duplicates, [], `Route trùng:\n${duplicates.join('\n')}`);
});

module.exports = { collectBackendRoutes, collectAdapterCalls, routeMatches };
