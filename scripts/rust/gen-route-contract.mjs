#!/usr/bin/env node
/**
 * gen-route-contract.mjs — sinh `contract.rs` từ controller Nest thật.
 *
 * Chạy từ gốc repo:
 *   node scripts/rust/gen-route-contract.mjs
 *
 * Nguồn duy nhất: `backend/core-api/src/modules/**\/*.controller.ts`.
 * Đầu ra: `backend/rust-api/crates/api/src/routes/contract.rs` gồm đúng
 * 287 `RouteDef` (method + path + module + public).
 *
 * Quy ước:
 * - Ghép `@Controller('base')` + `@Get('segment')`, chuẩn hoá `/`, thêm `/api/v1`.
 * - Đổi `:id` → `{id}` vì axum 0.8 panic với cú pháp cũ.
 * - `public`: controller không có `@UseGuards` ở cấp class **và** method không
 *   có `@UseGuards`. Auth controller đặt guard ở từng method nên login/refresh
 *   vẫn public, profile/change-password vẫn protected.
 * - Không dependency ngoài node:fs + node:path. Chạy lại phải idempotent.
 */

import fs from 'node:fs';
import path from 'node:path';

const SCRIPT_DIR = path.resolve(decodeURIComponent(new URL('.', import.meta.url).pathname));
const REPO_ROOT = path.resolve(SCRIPT_DIR, '../..');
const MODULES_DIR = path.join(REPO_ROOT, 'backend/core-api/src/modules');
const OUT_RS = path.join(REPO_ROOT, 'backend/rust-api/crates/api/src/routes/contract.rs');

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

/** `:id` → `{id}`; giữ nguyên các segment khác. */
function axumPath(routePath) {
  return routePath
    .split('/')
    .map((segment) => (segment.startsWith(':') ? `{${segment.slice(1)}}` : segment))
    .join('/');
}

/** Module nghiệp vụ để chia gói B1..B15. */
function moduleOf(file) {
  const relative = path.relative(MODULES_DIR, file).split(path.sep);
  return relative[0];
}

function collectRoutes() {
  const routes = [];
  for (const file of walk(MODULES_DIR, '.controller.ts')) {
    const source = fs.readFileSync(file, 'utf8');
    const controller = source.match(/@Controller\(([^)]*)\)/);
    const base = controller ? stripQuotes(controller[1]) : '';

    const decorators = [...source.matchAll(/@(Get|Post|Patch|Put|Delete)\(\s*(?:['"`]([^'"`]*)['"`])?\s*\)/g)];
    const firstMethodIndex = decorators.length ? decorators[0].index : source.length;
    const classHasGuard = /@UseGuards\(/.test(source.slice(0, firstMethodIndex));

    let previousEnd = 0;
    for (const match of decorators) {
      const method = match[1].toUpperCase();
      const segment = match[2] ? stripQuotes(match[2]) : '';
      const before = source.slice(previousEnd, match.index);
      const methodHasGuard = /@UseGuards\(/.test(before);
      const isPublic = !classHasGuard && !methodHasGuard;
      previousEnd = match.index + match[0].length;

      const routePath = normalizePath(base ? `${base}/${segment}` : segment);
      routes.push({
        method,
        path: `/api/v1${routePath === '/' ? '' : routePath}`,
        module: moduleOf(file),
        public: isPublic,
      });
    }
  }

  routes.sort((a, b) => (a.path === b.path ? a.method.localeCompare(b.method) : a.path.localeCompare(b.path)));
  return routes;
}

function render(routes) {
  // Xuống dòng từng field để `cargo fmt` không đổi lại (idempotent).
  const lines = routes.map(
    (route) => `    RouteDef {
        method: "${route.method}",
        path: "${axumPath(route.path)}",
        module: "${route.module}",
        public: ${route.public},
    },`,
  );

  return `// GENERATED — chạy scripts/rust/gen-route-contract.mjs, đừng sửa tay.
//! Hợp đồng route \`/api/v1\` lấy từ controller Nest.
//!
//! \`path\` đã đổi \`:id\` → \`{id}\` cho axum 0.8. \`public\` = route không có
//! \`JwtAuthGuard\`; \`module\` dùng để chia gói port B1..B15.

/// Một route trong hợp đồng Nest.
#[derive(Debug, Clone, Copy)]
pub struct RouteDef {
    pub method: &'static str,
    pub path: &'static str,
    pub module: &'static str,
    /// Không cần JWT (login, refresh, tracking công khai, webhook...).
    pub public: bool,
}

pub static ROUTES: &[RouteDef] = &[
${lines.join('\n')}
];
`;
}

const routes = collectRoutes();

if (routes.length !== 287) {
  console.error(`Số route lệch: ${routes.length}, cần 287`);
  process.exit(1);
}

const seen = new Set();
for (const route of routes) {
  const key = `${route.method} ${route.path}`;
  if (seen.has(key)) {
    console.error(`Route trùng: ${key}`);
    process.exit(1);
  }
  seen.add(key);
}

const next = render(routes);
const previous = fs.existsSync(OUT_RS) ? fs.readFileSync(OUT_RS, 'utf8') : '';
fs.writeFileSync(OUT_RS, next);
console.log(`${previous === next ? 'không đổi' : 'đã ghi'} ${path.relative(REPO_ROOT, OUT_RS)} — ${routes.length} route`);
