#!/usr/bin/env python3
"""Thêm `id` sinh bởi PostgreSQL cho mọi INSERT thiếu nó.

Prisma sinh UUID ở **client** (`@default(uuid())`), nên schema Postgres không có
DEFAULT cho cột `id`. Code Rust viết tay 68 câu INSERT không truyền `id`, nên
mọi thao tác tạo mới trả 500: `null value in column "id" violates not-null
constraint`.

Cách sửa: thêm `id` vào **cuối** danh sách cột và `gen_random_uuid()` vào **cuối**
VALUES. Không đụng tới tham số `$N` hay chuỗi `.bind(...)`, nên không thể làm
lệch thứ tự tham số — rủi ro duy nhất của việc sửa 68 câu SQL bằng tay.

`gen_random_uuid()` có sẵn từ PostgreSQL 13 (repo chạy 15.4), không cần extension.

Lưu ý khi đọc code: SQL nằm trong string literal của Rust, có thể chứa `\"` cho
tên cột viết hoa (`\"returnType\"`, `\"timestamp\"`). Vì vậy phải parse ranh giới
string literal trước, rồi mới tìm ngoặc trong nội dung SQL.
"""
import re
import sys
from pathlib import Path

ROUTES = Path("backend/rust-api/crates/api/src/routes")

# Bảng khoá phức hợp, không có cột id — lấy từ schema Prisma thật.
sys.path.insert(0, str(Path(__file__).parent))
from importlib import import_module

_schema = import_module("schema-tables")
NO_ID_TABLES = {
    name for name, flags in _schema.tables().items() if not flags["has_id"]
}

INSERT_HEAD = re.compile(r'INSERT INTO\s+(?:public\.)?"?(\w+)"?(?:\s+AS\s+\w+)?\s*\(')


def string_literals(src: str):
    """Sinh (start, end) của nội dung từng string literal Rust trong file.

    Hỗ trợ `"..."` (có escape) và `r#"..."#`/`r"..."`. Trả vị trí **bên trong**
    dấu nháy, để mọi chỉ số tìm được đều dùng trực tiếp trên `src`.
    """
    i = 0
    while i < len(src):
        ch = src[i]
        if ch == "r" and i + 1 < len(src) and src[i + 1] in '#"':
            j = i + 1
            hashes = 0
            while j < len(src) and src[j] == "#":
                hashes += 1
                j += 1
            if j < len(src) and src[j] == '"':
                start = j + 1
                terminator = '"' + "#" * hashes
                end = src.find(terminator, start)
                if end == -1:
                    return
                yield start, end
                i = end + len(terminator)
                continue
        if ch == '"':
            start = i + 1
            j = start
            while j < len(src):
                if src[j] == "\\":
                    j += 2
                    continue
                if src[j] == '"':
                    break
                j += 1
            yield start, j
            i = j + 1
            continue
        i += 1


def match_paren(src: str, open_index: int, limit: int) -> int | None:
    """Chỉ số `)` khớp `(` tại `open_index`, dừng ở `limit`.

    Bên trong SQL, `\"` là escape của Rust (chỉ một dấu `"` thật khi chạy), không
    phải ranh giới chuỗi — nhưng vì ta đã nằm trong nội dung literal, ký tự `\\`
    và `"` đều không ảnh hưởng đếm ngoặc.
    """
    depth = 0
    i = open_index
    while i < limit:
        ch = src[i]
        if ch == "\\":
            i += 2
            continue
        if ch == "(":
            depth += 1
        elif ch == ")":
            depth -= 1
            if depth == 0:
                return i
        i += 1
    return None


def patch_file(path: Path) -> int:
    src = path.read_text()
    inserts: list[tuple[int, str]] = []
    count = 0

    for start, end in list(string_literals(src)):
        content = src[start:end]
        if "INSERT INTO" not in content:
            continue

        for head in INSERT_HEAD.finditer(src, start, end):
            table = head.group(1)
            if table in NO_ID_TABLES:
                continue

            cols_open = head.end() - 1
            cols_close = match_paren(src, cols_open, end)
            if cols_close is None:
                continue

            raw_cols = src[cols_open + 1 : cols_close]
            columns = [
                part.strip().strip('"')
                for part in re.sub(r"\\\s*\n", " ", raw_cols).split(",")
                if part.strip()
            ]
            if "id" in columns:
                continue

            keyword = re.search(r"\bVALUES\b", src[cols_close + 1 : end])
            if keyword is None:
                continue
            cursor = cols_close + 1 + keyword.end()
            while cursor < end and src[cursor] in " \t\r\n\\":
                cursor += 1
            if cursor >= end or src[cursor] != "(":
                continue
            values_close = match_paren(src, cursor, end)
            if values_close is None:
                continue

            inserts.append((values_close, ", gen_random_uuid()"))
            inserts.append((cols_close, ", id"))
            count += 1

    for position, text in sorted(inserts, reverse=True):
        src = src[:position] + text + src[position:]

    if count:
        path.write_text(src)
        print(f"{path.name}: thêm id cho {count} INSERT")
    return count


def main() -> int:
    total = sum(patch_file(path) for path in sorted(ROUTES.glob("*.rs")))
    print(f"\nTổng {total} INSERT đã thêm id.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
