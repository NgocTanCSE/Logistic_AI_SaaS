#!/usr/bin/env node
/**
 * Kiểm tra tĩnh: cột mà câu SQL Rust tham chiếu phải tồn tại trong
 * `packages/prisma-schemas/prisma/schema.prisma`.
 *
 * Vì sao cần: thêm `t.deleted_at` vào SELECT của `trips` không làm `cargo check`
 * đỏ (đó chỉ là chuỗi), nhưng DB thật trả
 * `column t.deleted_at does not exist` → cả `/trips` 500. Lỗi này đã xảy ra
 * hai lần trong đợt kiểm chứng (một lần với `drivers.full_name`, một lần với
 * `trips.deleted_at`).
 *
 * Giới hạn có chủ đích: chỉ kiểm câu SQL **một bảng** dạng
 * `SELECT|INSERT|UPDATE|DELETE ... FROM|INTO|UPDATE <bảng>` không có JOIN, và
 * chỉ kiểm cột có tiền tố trùng alias bảng (`t.deleted_at`) hoặc cột trần khi
 * câu chỉ chọn từ một bảng. Cột tính toán (`count(*)`, `now()`, `gen_random_uuid()`,
 * `::float8`, `AS x`) được bỏ qua. Không kiểm JOIN vì cần phân giải alias.
 *
 * Dùng: node scripts/rust/sql-columns-exist.mjs
 */
import { readdirSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = join(HERE, '../..');
const ROUTES = join(REPO, 'backend/rust-api/crates/api/src');
const SCHEMA = join(REPO, 'packages/prisma-schemas/prisma/schema.prisma');

/** table → Set(cột snake_case). */
function schemaColumns() {
  const tables = new Map();
  let model = null;
  let table = null;
  let columns = [];

  const flush = () => {
    if (model === null) return;
    tables.set(table || model, new Set(columns));
  };

  for (const line of readFileSync(SCHEMA, 'utf8').split('\n')) {
    const trimmed = line.trim();
    if (model === null) {
      const start = /^model\s+(\w+)\s*\{/.exec(trimmed);
      if (start) {
        model = start[1];
        table = null;
        columns = [];
      }
      continue;
    }
    if (trimmed === '}') {
      flush();
      model = null;
      continue;
    }
    const mapped = /@@map\("([^"]+)"\)/.exec(trimmed);
    if (mapped) {
      table = mapped[1];
      continue;
    }
    if (!trimmed || trimmed.startsWith('@@') || trimmed.startsWith('///') || trimmed.startsWith('//')) {
      continue;
    }
    const name = /^(\w+)\s+/.exec(trimmed);
    if (!name) continue;
    const mapped_col = /@map\("([^"]+)"\)/.exec(trimmed);
    columns.push(mapped_col ? mapped_col[1] : name[1]);
  }
  return tables;
}

const SKIP = new Set([
  'now', 'count', 'sum', 'coalesce', 'case', 'when', 'then', 'else', 'end',
  'as', 'true', 'false', 'null', 'distinct', 'select', 'from', 'where',
  'and', 'or', 'not', 'interval', 'lateral', 'left', 'right', 'inner', 'join',
  'on', 'order', 'by', 'limit', 'offset', 'group', 'having', 'returning',
  'set', 'values', 'insert', 'into', 'update', 'delete', 'intersect', 'extract',
  'filter', 'over', 'partition', 'row_number', 'rank', 'dense_rank',
  'gen_random_uuid', 'st_setsrid', 'st_makepoint', 'st_geomfromtext', 'st_contains',
  'st_asgeojson', 'cast', 'float8', 'int8', 'int4', 'text', 'double', 'precision',
]);

const tables = schemaColumns();

/**
 * Hằng `const X: &str = "SELECT ..."` được tham chiếu bằng `{X}` trong câu SQL
 * khác (vd `SELECT {TRIP_SELECT} FROM trips t`). Không mở rộng thì phần cột
 * nằm trong hằng không bao giờ được kiểm — đúng lỗi `trips.deleted_at` vừa xảy ra.
 */
function collectConstants(source) {
  const constants = new Map();
  const re = /const\s+([A-Z_][A-Z0-9_]*)\s*:\s*&str\s*=\s*r?#?"((?:[^"\\]|\\[\s\S])*)"#?\s*;/g;
  let match;
  while ((match = re.exec(source)) !== null) {
    constants.set(match[1], match[2].replace(/\\"/g, '"').replace(/\\[\s\S]/g, ' '));
  }
  return constants;
}

function expandConstants(text, constants) {
  let output = text;
  for (let round = 0; round < 4; round += 1) {
    const next = output.replace(/\{([A-Z_][A-Z0-9_]*)\}/g, (whole, name) =>
      constants.has(name) ? constants.get(name) : whole,
    );
    if (next === output) break;
    output = next;
  }
  return output;
}

/** Sinh các string literal SQL (bỏ escape `\"` để đọc tên cột). */
function* sqlBlocks(source) {
  // `[\s\S]` chứ không phải `.` cho phần sau dấu `\`: Rust nối chuỗi bằng
  // `\` + xuống dòng, mà `.` không khớp newline nên sẽ bỏ sót các câu multi-line.
  const re = /r?#?"((?:[^"\\]|\\[\s\S])*)"#?/g;
  let match;
  while ((match = re.exec(source)) !== null) {
    const text = match[1].replace(/\\"/g, '"');
    if (/\b(SELECT|INSERT INTO|UPDATE)\b/i.test(text)) {
      yield { text, index: match.index };
    }
  }
}

const problems = [];

for (const file of readdirSync(ROUTES, { recursive: true })) {
  if (!String(file).endsWith('.rs')) continue;
  const path = join(ROUTES, String(file));
  const source = readFileSync(path, 'utf8');
  const constants = collectConstants(source);

  for (const block of sqlBlocks(source)) {
    // Hằng chỉ chứa danh sách cột (không FROM) sẽ được kiểm qua câu dùng nó.
    const text = expandConstants(block.text, constants);

    // Bỏ JOIN và subquery: không phân giải alias an toàn.
    if (/\bJOIN\b/i.test(text)) continue;
    if (/\bSELECT\b[\s\S]*\(\s*SELECT\b/i.test(text)) continue;

    const target = /\b(?:FROM|INTO|UPDATE)\s+"?(\w+)"?/i.exec(text);
    if (!target) continue;
    const table = target[1];
    const known = tables.get(table);
    if (!known) continue;

    // Alias bảng nếu có: `FROM trips t`, `FROM orders AS o`.
    const aliasMatch = new RegExp(
      `\\b(?:FROM|INTO|UPDATE)\\s+"?${table}"?(?:\\s+AS)?\\s+([a-z]\\w*)?`,
      'i',
    ).exec(block.text);
    const alias = aliasMatch && aliasMatch[1] && !/^(SET|WHERE|VALUES|SELECT)$/i.test(aliasMatch[1])
      ? aliasMatch[1]
      : null;

    // Chỉ lấy các định danh dạng `x.col` hoặc cột trần; bỏ chuỗi 'literal'.
    const withoutStrings = text.replace(/'(?:[^']|'')*'/g, "''");
    const identifiers = new Set();

    for (const matchAlias of withoutStrings.matchAll(/\b([a-z_][a-z0-9_]*)\.("?[a-z_][a-z0-9_]*"?)/gi)) {
      // Chỉ kiểm cột thuộc **bảng đích**: `o.tracking_code` trong câu JOIN bảng
      // `return_requests` là cột của `orders`. Khi câu có alias thì alias phải
      // khớp; khi câu không alias thì chỉ nhận tiền tố trùng tên bảng.
      const prefix = matchAlias[1].toLowerCase();
      const expected = alias ? alias.toLowerCase() : table.toLowerCase();
      if (prefix !== expected) continue;
      identifiers.add(matchAlias[2].replace(/"/g, ''));
    }

    // Cột trần chỉ kiểm khi không có alias (câu một bảng không đặt alias).
    if (!alias) {
      for (const part of withoutStrings
        .replace(/\([^)]*\)/g, ' ')
        .split(/[,\n]/)
        .map((value) => value.trim())
        .filter(Boolean)) {
        const bare = /^"?([a-z_][a-z0-9_]*)"?\s*(?:::|=|$|\s+(?:ASC|DESC)\b)/i.exec(part);
        if (bare) identifiers.add(bare[1]);
      }
    }

    for (const column of identifiers) {
      const lower = column.toLowerCase();
      if (SKIP.has(lower)) continue;
      if (known.has(column)) continue;
      // Cột alias trong SELECT (`x AS y`) sẽ không có ở đây vì đã tách theo `,`.
      problems.push({ file: String(file), table, column, snippet: text.slice(0, 80).replace(/\s+/g, ' ') });
    }
  }
}

const unique = new Map();
for (const problem of problems) {
  unique.set(`${problem.file}|${problem.table}.${problem.column}`, problem);
}

for (const problem of unique.values()) {
  console.log(
    `FAIL ${problem.file}: ${problem.table}.${problem.column} không có trong schema — ${problem.snippet}`,
  );
}
console.log(`\n${unique.size} cột không khớp schema.`);
process.exit(unique.size > 0 ? 1 : 0);
