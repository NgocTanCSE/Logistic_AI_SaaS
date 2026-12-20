// Copyright 2026 SmartLogi contributors

// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at

//     http://www.apache.org/licenses/LICENSE-2.0

// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! `sql-check` — ba cổng tĩnh SQL ↔ migration, thay `scripts/rust/sql-*.mjs`
//! và `scripts/rust/schema.mjs`.
//!
//! `cargo check` chỉ thấy chuỗi; câu SQL sai tên bảng/cột hay thiếu `id`/`updated_at`
//! khi INSERT chỉ lộ ra trên DB thật. Ba cổng:
//!   1. cột mà SQL Rust tham chiếu phải tồn tại trong migration;
//!   2. `INSERT INTO` phải truyền `id` và `updated_at` khi bảng có hai cột đó;
//!   3. `INSERT/UPDATE ... RETURNING {CONST}` phải đặt alias bảng khớp hằng SELECT.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use anyhow::Result;
use regex::Regex;

const SKIP: &[&str] = &[
    "now",
    "count",
    "sum",
    "coalesce",
    "case",
    "when",
    "then",
    "else",
    "end",
    "as",
    "true",
    "false",
    "null",
    "distinct",
    "select",
    "from",
    "where",
    "and",
    "or",
    "not",
    "interval",
    "lateral",
    "left",
    "right",
    "inner",
    "join",
    "on",
    "order",
    "by",
    "limit",
    "offset",
    "group",
    "having",
    "returning",
    "set",
    "values",
    "insert",
    "into",
    "update",
    "delete",
    "intersect",
    "extract",
    "filter",
    "over",
    "partition",
    "row_number",
    "rank",
    "dense_rank",
    "gen_random_uuid",
    "st_setsrid",
    "st_makepoint",
    "st_geomfromtext",
    "st_contains",
    "st_asgeojson",
    "cast",
    "float8",
    "int8",
    "int4",
    "text",
    "double",
    "precision",
    // Hàm SQL dùng trong biểu thức của INSERT ... SELECT (seed). Không phải cột.
    "lpad",
    "rpad",
    "hashtext",
    "ceil",
    "floor",
    "round",
    "abs",
    "substring",
    "generate_series",
    "concat",
    "replace",
    "lower",
    "upper",
    "trim",
    "length",
    "to_char",
    "to_date",
    "date_trunc",
    "make_interval",
    "greatest",
    "least",
    "nullif",
    "md5",
    "encode",
    "decode",
];

/// Một bảng: danh sách cột theo thứ tự xuất hiện trong migration.
type Tables = BTreeMap<String, Vec<String>>;

pub async fn run() -> bool {
    let root = repo_root();
    match check(&root) {
        Ok(true) => true,
        Ok(false) => false,
        Err(error) => {
            eprintln!("[sql-check] {error:#}");
            false
        }
    }
}

/// Tìm gốc repo bằng cách đi ngược lên tới thư mục có `backend/rust-api/migrations`.
fn repo_root() -> PathBuf {
    let mut current = Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf();
    loop {
        if current.join("backend/rust-api/migrations").is_dir() {
            return current;
        }
        if !current.pop() {
            return PathBuf::from(".");
        }
    }
}

fn check(root: &Path) -> Result<bool> {
    let migrations = root.join("backend/rust-api/migrations");
    let tables = schema_tables(&migrations)?;
    let mut ok = true;

    let columns = columns_exist(&root.join("backend/rust-api/crates/api/src"), &tables)?;
    println!("\n{} cột không khớp schema.", columns.len());
    for problem in &columns {
        println!("FAIL {problem}");
    }
    ok &= columns.is_empty();

    let inserts = insert_columns(
        &root.join("backend/rust-api/crates/api/src/routes"),
        &tables,
    )?;
    println!("\n{} INSERT thiếu cột bắt buộc.", inserts.len());
    for problem in &inserts {
        println!("FAIL {problem}");
    }
    ok &= inserts.is_empty();

    let returns = returning_alias(&root.join("backend/rust-api/crates/api/src/routes"))?;
    println!("\n{} lỗi alias RETURNING.", returns.len());
    for problem in &returns {
        println!("FAIL {problem}");
    }
    ok &= returns.is_empty();

    Ok(ok)
}

/// Đọc `CREATE TABLE "x" (...)` + `ALTER TABLE "x" ADD COLUMN ...` từ mọi migration.
fn schema_tables(dir: &Path) -> Result<Tables> {
    let create = Regex::new(r#"^CREATE TABLE(?:\s+IF NOT EXISTS)?\s+"([^"]+)"\s*\($"#)?;
    let close = Regex::new(r"^\)\s*;?$")?;
    let constraint = Regex::new(r"^(CONSTRAINT|PRIMARY|UNIQUE|FOREIGN|CHECK|EXCLUDE)\b")?;
    let column = Regex::new(r#"^"([^"]+)"\s+"#)?;
    let alter = Regex::new(
        r#"(?m)^ALTER TABLE\s+(?:ONLY\s+)?"([^"]+)"\s+ADD\s+(?:COLUMN\s+)?(?:IF NOT EXISTS\s+)?"([^"]+)""#,
    )?;
    let rls_loop = Regex::new(r"tables\s+text\[\]\s*:=\s*ARRAY\[")?;
    let rls_name = Regex::new(r#"(?m)^\s*'([a-zA-Z_][a-zA-Z0-9_]*)',?\s*$"#)?;

    let mut tables: Tables = BTreeMap::new();
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "sql"))
        .collect();
    files.sort();

    for file in files {
        let source = std::fs::read_to_string(&file)?;
        let mut current: Option<String> = None;

        // Migration RLS thêm `tenant_id` cho danh sách bảng qua vòng lặp `DO $$`.
        if source.contains(r#"ADD COLUMN IF NOT EXISTS "tenant_id""#) && rls_loop.is_match(&source)
        {
            for capture in rls_name.captures_iter(&source) {
                let table = &capture[1];
                if let Some(columns) = tables.get_mut(table) {
                    if !columns.iter().any(|column| column == "tenant_id") {
                        columns.push("tenant_id".to_string());
                    }
                }
            }
        }

        for raw in source.lines() {
            let line = strip_comment(raw);

            if current.is_none() {
                if let Some(capture) = create.captures(line) {
                    let table = capture[1].to_string();
                    tables.entry(table.clone()).or_default();
                    current = Some(table);
                }
                continue;
            }

            if close.is_match(line) {
                current = None;
                continue;
            }
            if constraint.is_match(line) {
                continue;
            }
            if let Some(capture) = column.captures(line) {
                let table = current.as_ref().expect("đang ở trong bảng");
                tables
                    .entry(table.clone())
                    .or_default()
                    .push(capture[1].to_string());
            }
        }

        for capture in alter.captures_iter(&source) {
            let table = &capture[1];
            let name = &capture[2];
            if let Some(columns) = tables.get_mut(table) {
                if !columns.iter().any(|column| column == name) {
                    columns.push(name.to_string());
                }
            }
        }
    }

    Ok(tables)
}

fn strip_comment(line: &str) -> &str {
    let trimmed = match line.find("--") {
        Some(index) => &line[..index],
        None => line,
    };
    trimmed.trim()
}

/// Các file `.rs` trong `dir`.
///
/// `sql-columns-exist.mjs` cũ dùng `readdirSync(dir, { recursive: true })` nên đi
/// sâu; hai script còn lại chỉ đọc một cấp. `recursive` giữ đúng cả hai hành vi.
fn rust_files(dir: &Path, recursive: bool) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        for entry in std::fs::read_dir(&current)? {
            let path = entry?.path();
            if path.is_dir() {
                if recursive {
                    stack.push(path);
                }
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                files.push(path);
            }
        }
    }
    Ok(files)
}

/// Sinh các string literal SQL (bỏ escape `\"` để đọc tên cột).
fn sql_blocks(source: &str) -> Vec<String> {
    let literal = Regex::new(r##"r?#?"((?:[^"\\]|\\[\s\S])*)"#?"##).expect("regex literal");
    let statement = Regex::new(r"(?i)\b(SELECT|INSERT INTO|UPDATE)\b").expect("regex statement");
    literal
        .captures_iter(source)
        .filter_map(|capture| {
            let text = capture[1].replace("\\\"", "\"");
            if statement.is_match(&text) {
                Some(text)
            } else {
                None
            }
        })
        .collect()
}

/// Hằng `const X: &str = "SELECT ..."` được tham chiếu bằng `{X}` trong câu khác.
fn collect_constants(source: &str) -> HashMap<String, String> {
    let pattern = Regex::new(
        r##"const\s+([A-Z_][A-Z0-9_]*)\s*:\s*&str\s*=\s*r?#?"((?:[^"\\]|\\[\s\S])*)"#?\s*;"##,
    )
    .expect("regex constant");
    let mut map = HashMap::new();
    for capture in pattern.captures_iter(source) {
        let text = capture[2].replace("\\\"", "\"").replace('\\', " ");
        map.insert(capture[1].to_string(), text);
    }
    map
}

fn expand_constants(text: &str, constants: &HashMap<String, String>) -> String {
    let placeholder = Regex::new(r"\{([A-Z_][A-Z0-9_]*)\}").expect("regex placeholder");
    let mut output = text.to_string();
    for _ in 0..4 {
        let mut changed = false;
        let next = placeholder.replace_all(&output, |caps: &regex::Captures| {
            match constants.get(&caps[1]) {
                Some(value) => {
                    changed = true;
                    value.clone()
                }
                None => caps[0].to_string(),
            }
        });
        output = next.to_string();
        if !changed {
            break;
        }
    }
    output
}

fn columns_exist(routes: &Path, tables: &Tables) -> Result<Vec<String>> {
    let target_table = Regex::new(r#"(?i)\b(?:FROM|INTO|UPDATE)\s+"?(\w+)"?"#)?;
    let join = Regex::new(r"(?i)\bJOIN\b")?;
    let subquery = Regex::new(r"(?i)\bSELECT\b[\s\S]*\(\s*SELECT\b")?;
    let alias_re = Regex::new(r#"(?i)\b(?:FROM|INTO|UPDATE)\s+"?(\w+)"?(?:\s+AS)?\s+([a-z]\w*)?"#)?;
    let ident = Regex::new(r#"(?i)\b([a-z_][a-z0-9_]*)\.("?[a-z_][a-z0-9_]*"?)"#)?;
    let literal = Regex::new(r"'(?:[^']|'')*'")?;
    let bare = Regex::new(r#"(?i)^"?([a-z_][a-z0-9_]*)"?\s*(?:::|=|$|\s+(?:ASC|DESC)\b)"#)?;
    let parens = Regex::new(r"\([^)]*\)")?;

    let mut problems: BTreeSet<String> = BTreeSet::new();

    for file in rust_files(routes, true)? {
        let source = std::fs::read_to_string(&file)?;
        let constants = collect_constants(&source);
        let name = file
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("?")
            .to_string();

        for block in sql_blocks(&source) {
            let text = expand_constants(&block, &constants);
            if join.is_match(&text) || subquery.is_match(&text) {
                continue;
            }
            let Some(target) = target_table.captures(&text) else {
                continue;
            };
            let table = target[1].to_string();
            let Some(known) = tables.get(&table) else {
                continue;
            };

            let alias = alias_re.captures(&block).and_then(|capture| {
                capture
                    .get(2)
                    .map(|value| value.as_str().to_string())
                    .filter(|value| {
                        !matches!(
                            value.to_ascii_uppercase().as_str(),
                            "SET" | "WHERE" | "VALUES" | "SELECT"
                        )
                    })
            });

            let without_strings = literal.replace_all(&text, "''");
            let mut identifiers: BTreeSet<String> = BTreeSet::new();

            for capture in ident.captures_iter(&without_strings) {
                let prefix = capture[1].to_ascii_lowercase();
                let expected = alias
                    .as_deref()
                    .map(str::to_ascii_lowercase)
                    .unwrap_or_else(|| table.to_ascii_lowercase());
                if prefix != expected {
                    continue;
                }
                identifiers.insert(capture[2].replace('"', "").to_string());
            }

            if alias.is_none() {
                let stripped = parens.replace_all(&without_strings, " ");
                for part in stripped.split([',', '\n']) {
                    let part = part.trim();
                    if part.is_empty() {
                        continue;
                    }
                    if let Some(capture) = bare.captures(part) {
                        identifiers.insert(capture[1].to_string());
                    }
                }
            }

            for column in identifiers {
                let lower = column.to_ascii_lowercase();
                if SKIP.contains(&lower.as_str()) || known.iter().any(|item| item == &column) {
                    continue;
                }
                let snippet: String = text
                    .chars()
                    .take(80)
                    .collect::<String>()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                problems.insert(format!(
                    "{name}: {table}.{column} không có trong schema — {snippet}"
                ));
            }
        }
    }

    Ok(problems.into_iter().collect())
}

fn insert_columns(routes: &Path, tables: &Tables) -> Result<Vec<String>> {
    let insert =
        Regex::new(r#"(?i)INSERT INTO\s+(?:public\.)?"?(\w+)"?(?:\s+AS\s+\w+)?\s*\(([^)]*)\)"#)?;
    let mut problems = Vec::new();

    for file in rust_files(routes, false)? {
        let source = std::fs::read_to_string(&file)?;
        let name = file
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("?")
            .to_string();

        for capture in insert.captures_iter(&source) {
            let table = capture[1].to_string();
            let Some(columns) = tables.get(&table) else {
                continue;
            };
            let mut needs = Vec::new();
            if columns.iter().any(|column| column == "id") {
                needs.push("id");
            }
            if columns.iter().any(|column| column == "updated_at") {
                needs.push("updated_at");
            }
            if needs.is_empty() {
                continue;
            }

            let listed: Vec<&str> = capture[2]
                .split(',')
                .map(|part| part.trim().trim_matches('"'))
                .filter(|part| !part.is_empty())
                .collect();
            let missing: Vec<&str> = needs
                .into_iter()
                .filter(|need| !listed.contains(need))
                .collect();
            if missing.is_empty() {
                continue;
            }
            let line = source[..capture.get(0).expect("match").start()]
                .lines()
                .count();
            problems.push(format!(
                "{name}:{line} INSERT {table} thiếu {} (cột: {})",
                missing.join(","),
                listed.join(",")
            ));
        }
    }

    Ok(problems)
}

fn returning_alias(routes: &Path) -> Result<Vec<String>> {
    let constant = Regex::new(r##"const ([A-Z_]+): &str = "([\s\S]*?)";"##)?;
    let aliased = Regex::new(r#"\b([a-z]+)\.[a-z_"\\]"#)?;
    // Câu INSERT/UPDATE có `RETURNING {CONST}` — bắt tên hằng trong group 2.
    let usage = Regex::new(r#""((?:INSERT|UPDATE)[^"]*?RETURNING \{([A-Z_][A-Z0-9_]*)\}[^"]*?)""#)?;
    let target = Regex::new(r"(?is)(?:INSERT INTO|UPDATE)\s+(\w+)(?:\s+AS\s+(\w+)|\s+(\w+))?")?;

    let mut problems = Vec::new();

    for file in rust_files(routes, false)? {
        let source = std::fs::read_to_string(&file)?;
        let name = file
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("?")
            .to_string();

        let mut constants: HashMap<String, BTreeSet<String>> = HashMap::new();
        for capture in constant.captures_iter(&source) {
            let aliases = aliased
                .captures_iter(&capture[2])
                .map(|item| item[1].to_string())
                .collect();
            constants.insert(capture[1].to_string(), aliases);
        }

        for capture in usage.captures_iter(&source) {
            let statement = &capture[1];
            let const_name = &capture[2];
            let Some(aliases) = constants.get(const_name) else {
                continue;
            };
            if aliases.is_empty() {
                continue;
            }

            let Some(caps) = target.captures(statement) else {
                continue;
            };
            let table = caps[1].to_string();
            let candidate = caps
                .get(2)
                .or_else(|| caps.get(3))
                .map(|value| value.as_str());
            if candidate.is_some_and(|value| !value.eq_ignore_ascii_case("SET")) {
                continue;
            }

            let used: Vec<String> = aliases.iter().cloned().collect();
            problems.push(format!(
                "{name}: RETURNING {{{const_name}}} tren \"{table}\" khong co alias (hang dung {}) - {}",
                used.join(","),
                statement.split_whitespace().collect::<Vec<_>>().join(" ")
            ));
        }
    }

    Ok(problems)
}
