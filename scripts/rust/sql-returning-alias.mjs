#!/usr/bin/env node
/**
 * Kiểm tra tĩnh: `INSERT ... RETURNING` / `UPDATE ... RETURNING` dùng hằng
 * `SELECT` có alias cột (`o.id`, `r.status`…) thì bảng đích **phải** có cùng
 * alias.
 *
 * Vì sao cần: lần chạy đầu trên DB thật, `POST /orders` trả 500 với
 * `missing FROM-clause entry for table "o"` — hằng `ORDER_SELECT` viết `o.id`,
 * nhưng câu `UPDATE orders SET ... RETURNING {ORDER_SELECT}` không có alias `o`.
 * `cargo check` không thấy vì đó là lỗi SQL lúc chạy.
 *
 * Dùng: node scripts/rust/sql-returning-alias.mjs
 */
import { readdirSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const ROUTES = join(HERE, '../../backend/rust-api/crates/api/src/routes');

const problems = [];
for (const file of readdirSync(ROUTES).filter((name) => name.endsWith('.rs'))) {
  const source = readFileSync(join(ROUTES, file), 'utf8');

  // Hằng SELECT: tên → biểu thức.
  const constants = new Map();
  for (const match of source.matchAll(/const ([A-Z_]+): &str = "([\s\S]*?)";/g)) {
    constants.set(match[1], match[2]);
  }

  for (const [name, expression] of constants) {
    const aliases = new Set([...expression.matchAll(/\b([a-z]+)\.[a-z_"\\]/g)].map((m) => m[1]));
    if (aliases.size === 0) continue;

    // Câu INSERT/UPDATE tham chiếu hằng này.
    const pattern = new RegExp(`"((?:INSERT|UPDATE)[^"]*?RETURNING \\{${name}\\}[^"]*?)"`, 'gs');
    for (const match of source.matchAll(pattern)) {
      const statement = match[1];
      const target = /(?:INSERT INTO|UPDATE)\s+(\w+)(?:\s+AS\s+(\w+)|\s+(\w+))?/s.exec(statement);
      if (!target) continue;

      const table = target[1];
      const candidate = target[2] || target[3];
      const alias = candidate && candidate !== 'SET' ? candidate : null;
      if (alias) continue;

      problems.push({ file, name, table, aliases: [...aliases].join(','), statement: statement.slice(0, 90) });
    }
  }
}

for (const problem of problems) {
  console.log(
    `FAIL ${problem.file}: RETURNING {${problem.name}} trên "${problem.table}" không có alias ` +
      `(hằng dùng ${problem.aliases}) — ${problem.statement.replace(/\s+/g, ' ')}`,
  );
}

console.log(`\n${problems.length} lỗi alias RETURNING.`);
process.exit(problems.length > 0 ? 1 : 0);
