#!/usr/bin/env python3
"""Thêm `updated_at` (và `created_at` khi cần) cho INSERT thiếu cột bắt buộc.

Prisma khai `updatedAt DateTime @updatedAt` nên giá trị do **client** sinh; DB
không có DEFAULT và cột NOT NULL. Code Rust viết tay không truyền cột này ⇒
`null value in column "updated_at" ... violates not-null constraint`.

Cùng với `id` (xem `add-insert-ids.py`), đây là nhóm lỗi chỉ lộ ra khi ghi thật
vào schema thật: GET vẫn xanh, POST/PATCH 500.

Cách sửa: thêm `created_at, updated_at` vào cuối danh sách cột và `now(), now()`
vào cuối VALUES (bảng không có cột `created_at` chỉ thêm `updated_at`).
"""
import re
import sys
from pathlib import Path

ROUTES = Path("backend/rust-api/crates/api/src/routes")
# Bảng không có cột updated_at — lấy từ schema Prisma thật (không đoán).
sys.path.insert(0, str(Path(__file__).parent))
from importlib import import_module

_schema = import_module("schema-tables")
SKIP = {
    name for name, flags in _schema.tables().items() if not flags["has_updated_at"]
}

INSERT_HEAD = re.compile(r'INSERT INTO\s+(?:public\.)?"?(\w+)"?(?:\s+AS\s+\w+)?\s*\(')


def string_literals(src: str):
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
    depth = 0
    i = open_index
    while i < limit:
        if src[i] == "\\":
            i += 2
            continue
        if src[i] == "(":
            depth += 1
        elif src[i] == ")":
            depth -= 1
            if depth == 0:
                return i
        i += 1
    return None


def patch_file(path: Path) -> int:
    src = path.read_text()
    edits: list[tuple[int, str]] = []
    count = 0

    for start, end in list(string_literals(src)):
        if "INSERT INTO" not in src[start:end]:
            continue

        for head in INSERT_HEAD.finditer(src, start, end):
            table = head.group(1)
            if table in SKIP:
                continue

            cols_open = head.end() - 1
            cols_close = match_paren(src, cols_open, end)
            if cols_close is None:
                continue

            columns = {
                part.strip().strip('"')
                for part in re.sub(r"\\\s*\n", " ", src[cols_open + 1 : cols_close]).split(",")
                if part.strip()
            }
            if "updated_at" in columns:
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

            # `created_at` có DEFAULT CURRENT_TIMESTAMP trong schema; chỉ
            # `updated_at` là client-side (`@updatedAt`) nên phải truyền tay.
            value = ", now()"
            column = ", updated_at"

            edits.append((values_close, value))
            edits.append((cols_close, column))
            count += 1

    for position, text in sorted(edits, reverse=True):
        src = src[:position] + text + src[position:]

    if count:
        path.write_text(src)
        print(f"{path.name}: thêm timestamp cho {count} INSERT")
    return count


def main() -> int:
    total = sum(patch_file(path) for path in sorted(ROUTES.glob("*.rs")))
    print(f"\nTổng {total} INSERT đã thêm timestamp.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
