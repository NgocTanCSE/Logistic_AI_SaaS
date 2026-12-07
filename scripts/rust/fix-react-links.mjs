#!/usr/bin/env node
/**
 * Sửa liên kết `react`/`react-dom` trong các workspace package dùng chung.
 *
 * Triệu chứng: `next build` của 4 portal Next fail với
 *   Incompatible React versions: react 19.2.3 vs react-dom 19.0.0
 * hoặc `Invariant: Expected workUnitAsyncStorage to have a store`.
 *
 * Nguyên nhân: `packages/ui-kit` và `packages/ui-components` khai
 * `peerDependencies: { react: "^19.0.0" }`. `^19.0.0` cho phép 19.2.3, mà
 * `frontend/mobile/driver-app` (Expo) ghim `react: 19.2.3`, nên pnpm chọn 19.2.3
 * cho peer — trong khi 4 portal Next ghim `react: 19.0.0` + `react-dom: 19.0.0`.
 * Kết quả: cây `node_modules` có **hai** bản react; Next đọc một bản react và
 * một bản react-dom khác phiên bản ⇒ crash lúc prerender.
 *
 * Còn một nguồn thứ hai: `.npmrc` đặt `shamefully-hoist=true`, nên
 * `node_modules/next` ở gốc repo trỏ vào biến thể `next` được cài cho peer
 * react **19.2.3** (do Expo kéo vào). `npx next build` lấy bin ở gốc ⇒ vẫn nạp
 * react 19.2.3. Vì vậy script sửa cả ba chỗ: peer của hai package dùng chung,
 * `node_modules/next` ở gốc, và `node_modules/.bin/next` của từng portal để
 * trỏ về biến thể `next` cài cho react 19.0.0.
 *
 * Chỉ sửa liên kết trong `node_modules` — **không** sửa `package.json` hay
 * `pnpm-lock.yaml` (AGENTS §6 cấm), nên chạy lại script này sau mỗi lần
 * `pnpm install` trên máy dev.
 *
 * Đây là sửa ở môi trường dev. Image Docker build bằng pnpm riêng trong
 * container nên không bị ảnh hưởng.
 *
 * Dùng: node scripts/rust/fix-react-links.mjs
 */

import { existsSync, lstatSync, readdirSync, readFileSync, rmSync, symlinkSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

// `fileURLToPath` không thêm `/` ở cuối (khác `.pathname`), nên `../../..` đi
// đúng ba cấp: `scripts/rust` → `scripts` → gốc repo.
const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const REACT = 'node_modules/.pnpm/react@19.0.0/node_modules/react';
const REACT_DOM = 'node_modules/.pnpm/react-dom@19.0.0_react@19.0.0/node_modules/react-dom';
const PACKAGES = ['packages/ui-kit', 'packages/ui-components'];

/** Bốn portal Next (đều ghim react/react-dom 19.0.0). */
const NEXT_PORTALS = [
  'frontend/reporting/tenant-portal',
  'frontend/reporting/customer-portal',
  'frontend/reporting/pack-station-web',
  'frontend/feature-test/admin-portal',
];

/**
 * Biến thể `next` được cài cho peer react 19.0.0.
 *
 * pnpm tạo một thư mục `.pnpm/next@<ver>_..._<hash>` cho mỗi tổ hợp peer, nên
 * không thể suy tên thư mục từ phiên bản — phải đọc chính `react` mà biến thể
 * đó trỏ tới.
 */
function nextVariantForReact19() {
  const pnpm = join(ROOT, 'node_modules/.pnpm');
  if (!existsSync(pnpm)) return null;
  for (const entry of readdirSync(pnpm)) {
    if (!entry.startsWith('next@')) continue;
    const reactPath = join(pnpm, entry, 'node_modules/react');
    if (!existsSync(reactPath)) continue;
    try {
      if (readFileSync(join(reactPath, 'package.json'), 'utf8').includes('"version": "19.0.0"')) {
        return `node_modules/.pnpm/${entry}/node_modules/next`;
      }
    } catch {
      // biến thể hỏng, bỏ qua
    }
  }
  return null;
}

function link(target, path, label) {
  const absoluteTarget = join(ROOT, target);
  if (!existsSync(absoluteTarget)) {
    console.error(`[react-links] thiếu ${target} — chạy pnpm install trước.`);
    return false;
  }
  if (existsSync(path) || isLink(path)) rmSync(path, { force: true });
  // Liên kết tương đối để repo di chuyển được.
  const relative = join('..', '..', '..', target);
  symlinkSync(relative, path);
  const version = JSON.parse(
    readFileSync(join(absoluteTarget, 'package.json'), 'utf8'),
  ).version;
  console.log(`[react-links] ${label} -> ${version}`);
  return true;
}

function isLink(path) {
  try {
    return lstatSync(path).isSymbolicLink();
  } catch {
    return false;
  }
}

let ok = true;

// `node_modules/next` ở gốc: `npx next` và script của workspace dùng bin này.
const nextVariant = nextVariantForReact19();
if (nextVariant) {
  // `node_modules/next` là liên kết tương đối tới `.pnpm/...`.
  const rootNext = join(ROOT, 'node_modules/next');
  if (existsSync(rootNext) || isLink(rootNext)) rmSync(rootNext, { force: true });
  symlinkSync(join('.pnpm', nextVariant.replace('node_modules/.pnpm/', '')), rootNext);
  console.log('[react-links] node_modules/next -> biến thể peer react 19.0.0');
} else {
  console.error('[react-links] không tìm thấy biến thể next dùng react 19.0.0');
  ok = false;
}

for (const portal of NEXT_PORTALS) {
  const bin = join(ROOT, portal, 'node_modules/.bin/next');
  if (!existsSync(join(ROOT, portal, 'node_modules'))) continue;
  // `.bin/next` là shell script ghi cứng `basedir/../next`; trỏ `node_modules/next`
  // của portal về biến thể đúng là đủ, không cần sửa bin.
  const portalNext = join(ROOT, portal, 'node_modules/next');
  if (!existsSync(portalNext) && !isLink(portalNext)) continue;
  const target = `../../../../${nextVariant}`;
  rmSync(portalNext, { force: true });
  symlinkSync(target, portalNext);
  console.log(`[react-links] ${portal}/node_modules/next -> 19.0.0`);
  void bin;
}

for (const pkg of PACKAGES) {
  const dir = join(ROOT, pkg, 'node_modules');
  if (!existsSync(dir)) {
    console.log(`[react-links] bỏ qua ${pkg} (chưa cài node_modules)`);
    continue;
  }
  ok = link(REACT, join(dir, 'react'), `${pkg}/react`) && ok;
  ok = link(REACT_DOM, join(dir, 'react-dom'), `${pkg}/react-dom`) && ok;
}

process.exit(ok ? 0 : 1);
