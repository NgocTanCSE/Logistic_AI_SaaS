#!/usr/bin/env node
/**
 * gen-route-meta.mjs — T1.2: sinh lại mảng PENDING trong
 * backend/rust-api/crates/api/src/routes/meta.rs từ controller Nest thật.
 *
 * Chạy từ gốc repo:
 *   node scripts/rust/gen-route-meta.mjs
 *
 * Chỉ dùng node:fs + node:path (không dependency). Regex lấy route copy logic
 * từ backend/core-api/test/route-contract.test.cjs:
 *   - @Controller('base')  → base path
 *   - @Get|Post|Patch|Put|Delete('segment') → method + segment
 * Ghép base/segment, chuẩn hoá // và / cuối, thêm tiền tố /api/v1, sort, dedupe.
 *
 * Dải ghi giữ nguyên 4 marker và chỉ thay thế khối `const PENDING: &[&str]`.
 * Nếu marker chưa tồn tại: thay thế nguyên khối PENDING đầu tiên. Nếu đã
 * tồn tại: thay thế nội dung giữa hai marker. Chạy lại lần 2 phải không đổi
 * gì (idempotent).
 *
 * IMPLEMENTED, SYNTHETIC, NOTES, RouteInfo, router(), handler đều giữ nguyên.
 */

import fs from 'node:fs';
import path from 'node:path';

const SCRIPT_DIR = path.resolve(decodeURIComponent(new URL('.', import.meta.url).pathname));
const REPO_ROOT = path.resolve(SCRIPT_DIR, '../..');
const MODULES_DIR = path.join(REPO_ROOT, 'backend/core-api/src/modules');
const META_RS = path.join(REPO_ROOT, 'backend/rust-api/crates/api/src/routes/meta.rs');

const BEGIN_MARKER = '// BEGIN GENERATED — chạy scripts/rust/gen-route-meta.mjs, đừng sửa tay';
const END_MARKER = '// END GENERATED';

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
 * Thu thập route thật từ mọi `*.controller.ts` dưới backend/core-api/src/modules.
 * Trả về mảng chuỗi "METHOD /api/v1/path", đã sort và dedupe.
 */
function collectRoutes() {
  const routes = [];
  for (const file of walk(MODULES_DIR, '.controller.ts')) {
    const source = fs.readFileSync(file, 'utf8');
    const controller = source.match(/@Controller\(([^)]*)\)/);
    const base = controller ? stripQuotes(controller[1]) : '';
    const pattern = /@(Get|Post|Patch|Put|Delete)\(\s*(?:['"`]([^'"`]*)['"`])?\s*\)/g;

    let match;
    while ((match = pattern.exec(source)) !== null) {
      const method = match[1].toUpperCase();
      const segment = match[2] ? stripQuotes(match[2]) : '';
      routes.push(`${method} /api/v1${normalizePath(base ? `${base}/${segment}` : segment)}`);
    }
  }
  return [...new Set(routes)].sort();
}

/** Tạo khối văn bản ghi vào meta.rs, kèm marker. */
function buildBlock(routes) {
  const lines = [
    BEGIN_MARKER,
    'const PENDING: &[&str] = &[',
    ...routes.map((route) => `    "${route}",`),
    '];',
    END_MARKER,
  ];
  return lines.join('\n');
}

function main() {
  if (!fs.existsSync(MODULES_DIR)) {
    throw new Error(`không tìm thấy ${path.relative(REPO_ROOT, MODULES_DIR)} — chạy script từ gốc repo`);
  }
  if (!fs.existsSync(META_RS)) {
    throw new Error(`không tìm thấy ${path.relative(REPO_ROOT, META_RS)}`);
  }

  const routes = collectRoutes();
  const block = buildBlock(routes);
  const content = fs.readFileSync(META_RS, 'utf8');

  let updated;
  const beginIndex = content.indexOf(BEGIN_MARKER);
  if (beginIndex !== -1) {
    // Marker đã tồn tại: thay thế nguyên dải BEGIN..END.
    const endIndex = content.indexOf(END_MARKER, beginIndex);
    if (endIndex === -1) {
      throw new Error('meta.rs có BEGIN GENERATED nhưng thiếu END GENERATED — sửa tay file trước khi chạy script');
    }
    updated =
      content.slice(0, beginIndex) +
      block +
      content.slice(endIndex + END_MARKER.length);
  } else {
    // Marker chưa tồn tại: thay thế nguyên khối `const PENDING: &[&str] = &[ ... ];` đầu tiên.
    const pendingBlock = content.match(/const PENDING: &\[&str\] = &\[(.*?)\];/s);
    if (!pendingBlock) {
      throw new Error('không tìm thấy `const PENDING: &[&str] = &[ ... ];` trong meta.rs');
    }
    updated =
      content.slice(0, pendingBlock.index) +
      block +
      content.slice(pendingBlock.index + pendingBlock[0].length);
  }

  fs.writeFileSync(META_RS, updated);
  console.error(
    `gen-route-meta: ${routes.length} route từ Nest controller → PENDING trong ${path.relative(REPO_ROOT, META_RS)}`,
  );
}

main();
