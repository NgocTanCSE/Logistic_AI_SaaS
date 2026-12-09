#!/usr/bin/env node
/**
 * Đọc schema thật từ `backend/rust-api/migrations/*.sql`.
 *
 * Vì sao không đọc `schema.prisma` nữa: Prisma đã bị loại khỏi repo, migration
 * SQL mới là nguồn chuẩn duy nhất của schema. Các script kiểm tra tĩnh
 * (`sql-columns-exist`, `sql-insert-columns`) cần biết bảng nào có cột nào —
 * đọc thẳng `CREATE TABLE` trong migration là kiểm đúng thứ DB thật có, không
 * phải kiểm một file mô tả có thể đã lệch.
 *
 * Chỉ xử lý đúng những gì migration dùng: `CREATE TABLE "x" (...)` dạng phẳng,
 * mỗi dòng một cột hoặc ràng buộc, cộng `ALTER TABLE "x" ADD COLUMN [IF NOT EXISTS]`
 * (migration RLS thêm `tenant_id` sau khi tạo bảng). Không xử lý
 * `CREATE TABLE AS`, bảng kế thừa hay cột sinh — migration không dùng.
 */
import { readdirSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
export const REPO = join(HERE, '../..');
export const MIGRATIONS = join(REPO, 'backend/rust-api/migrations');

/** Bỏ comment `--` và nội dung trong dấu ngoặc kép khi đọc tên cột. */
function stripComment(line) {
  const index = line.indexOf('--');
  return (index === -1 ? line : line.slice(0, index)).trim();
}

/**
 * `table → { columns: string[], hasUpdatedAt: boolean }`.
 *
 * `CREATE TABLE IF NOT EXISTS` cũng nhận: migration idempotent của
 * `02-…`/`outbox_events` dùng dạng đó.
 */
export function schemaTables() {
  const tables = new Map();

  const files = readdirSync(MIGRATIONS)
    .filter((name) => name.endsWith('.sql'))
    .sort();

  for (const file of files) {
    const source = readFileSync(join(MIGRATIONS, file), 'utf8');
    let current = null;

    // Migration RLS thêm `tenant_id` cho cả danh sách bảng bằng một vòng lặp
    // `DO $$ ... EXECUTE format(...)`. Không đọc được bằng mẫu ALTER tĩnh, nên
    // nhận diện đúng hình dạng đó: mảng tên bảng + ADD COLUMN "tenant_id".
    if (
      source.includes('ADD COLUMN IF NOT EXISTS "tenant_id"') &&
      /tables\s+text\[\]\s*:=\s*ARRAY\[/.test(source)
    ) {
      for (const name of source.matchAll(/^\s*'([a-zA-Z_][a-zA-Z0-9_]*)',?\s*$/gm)) {
        const table = name[1];
        const columns = tables.get(table);
        if (columns && !columns.includes('tenant_id')) {
          columns.push('tenant_id');
        }
      }
    }

    for (const raw of source.split('\n')) {
      const line = stripComment(raw);

      if (current === null) {
        const start = /^CREATE TABLE(?:\s+IF NOT EXISTS)?\s+"([^"]+)"\s*\($/.exec(line);
        if (start) {
          current = { table: start[1], columns: [] };
          tables.set(current.table, current.columns);
        }
        continue;
      }

      // Dòng đóng bảng: `);` — cho phép cả `) ;`.
      if (/^\)\s*;?$/.test(line)) {
        current = null;
        continue;
      }

      // Ràng buộc bảng (PRIMARY KEY/UNIQUE/FOREIGN KEY/CHECK/CONSTRAINT).
      if (/^(CONSTRAINT|PRIMARY|UNIQUE|FOREIGN|CHECK|EXCLUDE)\b/i.test(line)) {
        continue;
      }

      // Cột: `"name" TYPE ...`. Tên luôn có ngoặc kép trong migration.
      const column = /^"([^"]+)"\s+/.exec(line);
      if (column) {
        current.columns.push(column[1]);
      }
    }

    // `ALTER TABLE "x" ADD COLUMN [IF NOT EXISTS] "y" ...` — bảng RLS nhận
    // `tenant_id` ở migration sau, không khai trong `CREATE TABLE`.
    for (const alter of source.matchAll(
      /^ALTER TABLE\s+(?:ONLY\s+)?"([^"]+)"\s+ADD\s+(?:COLUMN\s+)?(?:IF NOT EXISTS\s+)?"([^"]+)"/gm,
    )) {
      const [, table, column] = alter;
      const columns = tables.get(table);
      if (columns && !columns.includes(column)) {
        columns.push(column);
      }
    }
  }

  return tables;
}

/** Cột bắt buộc phải truyền khi INSERT (Prisma sinh ở client: `id`, `updated_at`). */
export function requiredInsertColumns() {
  const required = new Map();
  for (const [table, columns] of schemaTables()) {
    const needs = [];
    if (columns.includes('id')) needs.push('id');
    if (columns.includes('updated_at')) needs.push('updated_at');
    required.set(table, needs);
  }
  return required;
}
