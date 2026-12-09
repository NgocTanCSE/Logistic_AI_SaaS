#!/usr/bin/env node
/**
 * Kiểm tra tĩnh: mọi `INSERT INTO <bảng>` trong route Rust phải truyền `id` và
 * `updated_at` khi bảng có hai cột đó.
 *
 * Vì sao cần: `id` và `updated_at` do tầng ứng dụng sinh (không có DEFAULT ở
 * Postgres) và là NOT NULL. Thiếu một trong hai ⇒ mọi thao tác tạo mới trả 500
 * (`null value in column "id"/"updated_at" ... violates not-null constraint`),
 * trong khi sweep GET vẫn xanh và test đơn vị vẫn pass.
 *
 * Dùng: node scripts/rust/sql-insert-columns.mjs
 */
import { readdirSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { requiredInsertColumns } from './schema.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = join(HERE, '../..');
const ROUTES = join(REPO, 'backend/rust-api/crates/api/src/routes');

const required = requiredInsertColumns();
const problems = [];

for (const file of readdirSync(ROUTES).filter((name) => name.endsWith('.rs'))) {
  const source = readFileSync(join(ROUTES, file), 'utf8');

  // Chỉ xét INSERT nằm trong string literal: bỏ escape \" để đọc tên cột.
  const pattern = /INSERT INTO\s+(?:public\.)?"?(\w+)"?(?:\s+AS\s+\w+)?\s*\(([^)]*)\)/gs;
  for (const match of source.matchAll(pattern)) {
    const table = match[1];
    const needs = required.get(table);
    if (!needs || needs.length === 0) continue;

    const columns = match[2]
      .replace(/\\\s*\n/g, ' ')
      .split(',')
      .map((part) => part.trim().replace(/^"|"$/g, ''))
      .filter(Boolean);

    const missing = needs.filter((column) => !columns.includes(column));
    if (missing.length === 0) continue;

    const line = source.slice(0, match.index).split('\n').length;
    problems.push({ file, line, table, missing: missing.join(','), columns: columns.join(',') });
  }
}

for (const problem of problems) {
  console.log(
    `FAIL ${problem.file}:${problem.line} INSERT ${problem.table} thiếu ${problem.missing} ` +
      `(cột: ${problem.columns})`,
  );
}
console.log(`\n${problems.length} INSERT thiếu cột bắt buộc.`);
process.exit(problems.length > 0 ? 1 : 0);
