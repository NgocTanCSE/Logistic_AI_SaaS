'use strict';

/**
 * Test tĩnh: 3 nguồn phân quyền phải khớp nhau, và mọi `Permissions.X` được
 * dùng phải tồn tại trong enum.
 *
 * Lịch sử: TENANT_ADMIN, WAREHOUSE_MANAGER, LOGISTICS_MANAGER từng dùng chung
 * một mảng 36 quyền (không phải RBAC), và gateway giữ thêm một bảng quyền thứ
 * tư không dùng ở đâu. Test này giữ 3 nguồn còn lại đồng bộ.
 *
 * Chạy: node --test backend/core-api/test/
 */

const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');

const REPO_ROOT = path.resolve(__dirname, '../../..');
const BACKEND_ROLES = 'backend/core-api/src/modules/iam/scripts/default-roles.ts';
const SEED_ROLES = 'packages/prisma-schemas/prisma/seeds/01-roles.ts';
const SHARED_ROLES = 'packages/shared-types/src/role-permission-map.ts';
const PERMISSIONS = 'packages/shared-types/src/permissions.ts';

const ROLES = [
  'TENANT_ADMIN',
  'WAREHOUSE_MANAGER',
  'WAREHOUSE_STAFF',
  'LOGISTICS_MANAGER',
  'DRIVER',
  'CUSTOMER_CLIENT',
  'TENANT_USER',
];

function read(relative) {
  return fs.readFileSync(path.join(REPO_ROOT, relative), 'utf8');
}

function uniqueSorted(values) {
  return [...new Set(values)].sort();
}

/** Resolve `const NAME = [...spread, 'literal']` thành tập quyền. */
function resolveConstArrays(source) {
  const consts = {};
  const pattern = /const\s+(\w+)\s*=\s*\[([\s\S]*?)\n\](?:\s*as const)?;/g;

  let match;
  while ((match = pattern.exec(source)) !== null) {
    const name = match[1];
    const body = match[2];
    const items = body.match(/'[^']+'|"[^"]+"/g) || [];
    const resolved = new Set(items.map((item) => item.slice(1, -1)));
    for (const spread of body.match(/\.\.\.(\w+)/g) || []) {
      const ref = spread.replace('...', '');
      for (const value of consts[ref] || []) resolved.add(value);
    }
    consts[name] = resolved;
  }
  return consts;
}

/** Backend: `ROLE: [...]` hoặc `ROLE: CONST_ARRAY`. */
function parseBackendRoles() {
  const source = read(BACKEND_ROLES);
  const consts = resolveConstArrays(source);
  const roles = {};

  const mapStart = source.indexOf('ROLE_PERMISSION_MAP');
  const map = source.slice(mapStart);
  const pattern = /^\s{2}(\w+):\s*(?:(\w+)|\[([\s\S]*?)\n\s{2}\])/gm;

  let match;
  while ((match = pattern.exec(map)) !== null) {
    const [, name, constRef, inline] = match;
    if (!ROLES.includes(name)) continue;

    if (constRef) {
      roles[name] = uniqueSorted(consts[constRef] || []);
      continue;
    }

    const resolved = new Set(
      ((inline || '').match(/'[^']+'|"[^"]+"/g) || []).map((v) => v.slice(1, -1)),
    );
    // Nhánh inline vẫn có thể spread const (`...WAREHOUSE_OPERATIONS`).
    for (const spread of (inline || '').match(/\.\.\.(\w+)/g) || []) {
      const ref = spread.replace('...', '');
      for (const value of consts[ref] || []) resolved.add(value);
    }
    roles[name] = uniqueSorted([...resolved]);
  }
  return roles;
}

/** Seed: `TENANT_ADMIN` dùng `adminPerms`, các role khác dùng mảng inline. */
function parseSeedRoles() {
  const source = read(SEED_ROLES);
  const adminMatch = source.match(/const\s+adminPerms\s*=\s*\[([\s\S]*?)\n\s*\];/);
  const admin = uniqueSorted((adminMatch?.[1] || '').match(/'[^']+'/g)?.map((v) => v.slice(1, -1)) || []);

  const roles = { TENANT_ADMIN: admin };
  const pattern = /^\s{4}'(\w+)':\s*\[([\s\S]*?)\n\s{4}\],/gm;

  let match;
  while ((match = pattern.exec(source)) !== null) {
    const name = match[1];
    if (name === 'TENANT_ADMIN' || !ROLES.includes(name)) continue;
    roles[name] = uniqueSorted(match[2].match(/'[^']+'/g)?.map((v) => v.slice(1, -1)) || []);
  }
  return roles;
}

/** shared-types: `[Roles.NAME]: [ "..." ]`. */
function parseSharedRoles() {
  const source = read(SHARED_ROLES);
  const roles = {};
  const pattern = /\[Roles\.(\w+)\]:\s*\[([\s\S]*?)\n\s{2}\],/g;

  let match;
  while ((match = pattern.exec(source)) !== null) {
    roles[match[1]] = uniqueSorted((match[2].match(/"[^"]+"/g) || []).map((v) => v.slice(1, -1)));
  }
  return roles;
}

const backendRoles = parseBackendRoles();
const seedRoles = parseSeedRoles();
const sharedRoles = parseSharedRoles();

test('parse được đủ 7 role ở cả 3 nguồn', () => {
  for (const [label, roles] of [
    ['backend', backendRoles],
    ['seed', seedRoles],
    ['shared-types', sharedRoles],
  ]) {
    const missing = ROLES.filter((role) => !roles[role] || roles[role].length === 0);
    assert.deepStrictEqual(missing, [], `${label} thiếu role hoặc role rỗng: ${missing.join(', ')}`);
  }
});

test('3 nguồn phân quyền khớp nhau cho từng role', () => {
  const diffs = [];
  for (const role of ROLES) {
    const a = backendRoles[role] || [];
    const b = seedRoles[role] || [];
    const c = sharedRoles[role] || [];

    const onlyBackend = a.filter((value) => !b.includes(value) || !c.includes(value));
    const onlySeed = b.filter((value) => !a.includes(value));
    const onlyShared = c.filter((value) => !a.includes(value));

    if (onlyBackend.length || onlySeed.length || onlyShared.length) {
      diffs.push(
        `${role}: backend-only=${onlyBackend.join('|')} seed-only=${onlySeed.join('|')} shared-only=${onlyShared.join('|')}`,
      );
    }
  }
  assert.deepStrictEqual(diffs, [], `Phân quyền lệch giữa các nguồn:\n${diffs.join('\n')}`);
});

test('BA role quản lý không dùng chung một mảng quyền', () => {
  // Lỗi cũ: LOGISTICS_MANAGER = WAREHOUSE_MANAGER = ADMIN_PERMISSIONS.
  const admin = backendRoles.TENANT_ADMIN.join(',');
  const warehouse = backendRoles.WAREHOUSE_MANAGER.join(',');
  const logistics = backendRoles.LOGISTICS_MANAGER.join(',');

  assert.notStrictEqual(warehouse, admin, 'WAREHOUSE_MANAGER trùng quyền TENANT_ADMIN');
  assert.notStrictEqual(logistics, admin, 'LOGISTICS_MANAGER trùng quyền TENANT_ADMIN');
  assert.notStrictEqual(logistics, warehouse, 'LOGISTICS_MANAGER trùng quyền WAREHOUSE_MANAGER');
});

test('mọi Permissions.X dùng trong backend đều tồn tại trong enum', () => {
  const permissionsSource = read(PERMISSIONS);
  const defined = new Set(
    (permissionsSource.match(/^\s{2}(\w+):\s*"/gm) || []).map((line) =>
      line.trim().replace(/:.*$/, ''),
    ),
  );

  const used = new Set();
  const files = [];
  (function walk(dir) {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.name.endsWith('.ts')) files.push(full);
    }
  })(path.join(REPO_ROOT, 'backend/core-api/src'));

  for (const file of files) {
    const source = fs.readFileSync(file, 'utf8');
    const pattern = /Permissions\.(\w+)/g;
    let match;
    while ((match = pattern.exec(source)) !== null) used.add(match[1]);
  }

  const missing = [...used].filter((name) => !defined.has(name)).sort();
  assert.deepStrictEqual(missing, [], `Permissions.X không tồn tại trong enum: ${missing.join(', ')}`);
});

test('các quyền mới thêm vẫn còn', () => {
  const permissions = read(PERMISSIONS);
  for (const key of ['WarehousesRead', 'FeatureFlagsRead']) {
    assert.ok(permissions.includes(`${key}:`), `Thiếu Permissions.${key}`);
  }
});

module.exports = { parseBackendRoles, parseSeedRoles, parseSharedRoles };
