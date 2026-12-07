#!/usr/bin/env python3
"""Danh sách bảng theo schema Prisma thật — nguồn cho các script sửa SQL.

Vì sao cần: Prisma sinh `id` (`@default(uuid())`) và `updatedAt` (`@updatedAt`)
ở **client**, nên schema Postgres không có DEFAULT cho hai cột này. Code Rust
viết tay dễ bỏ sót; script sửa mù (thêm `updated_at` cho bảng không có cột đó)
đã từng làm `order_items` hỏng.

Danh sách dưới đây đọc từ `packages/prisma-schemas/prisma/schema.prisma` để
không phải chép tay và không lệch khi schema thêm bảng.
"""
import re
import sys
from pathlib import Path

SCHEMA = Path("packages/prisma-schemas/prisma/schema.prisma")

MAP_RE = re.compile(r'@@map\("([^"]+)"\)')
MODEL_START = re.compile(r"^model\s+(\w+)\s*\{")


def tables() -> dict[str, dict[str, bool]]:
    """tên bảng DB → {has_id, has_updated_at}.

    Đọc theo dòng (không regex cả khối) vì giá trị mặc định có thể chứa `{}`;
    ví dụ `settingsJson String @default("{}")` từng làm regex khối cắt sớm và
    bỏ sót `updatedAt` của `Tenant`.
    """
    result: dict[str, dict[str, bool]] = {}
    name: str | None = None
    fields: set[str] = set()
    mapped: str | None = None

    def flush() -> None:
        if name is None:
            return
        result[mapped or name] = {
            "has_id": "id" in fields,
            "has_updated_at": "updatedAt" in fields,
        }

    for line in SCHEMA.read_text().splitlines():
        stripped = line.strip()
        if name is None:
            match = MODEL_START.match(stripped)
            if match:
                name = match.group(1)
                fields = set()
                mapped = None
            continue

        if stripped == "}":
            flush()
            name = None
            continue

        map_match = MAP_RE.search(stripped)
        if map_match:
            mapped = map_match.group(1)
            continue
        if stripped and not stripped.startswith("@@") and not stripped.startswith("///"):
            fields.add(stripped.split()[0])

    return result


def main() -> int:
    info = tables()
    no_id = sorted(name for name, flags in info.items() if not flags["has_id"])
    no_updated = sorted(name for name, flags in info.items() if not flags["has_updated_at"])
    print(f"{len(info)} bảng")
    print(f"không có cột id: {', '.join(no_id) or '(không)'}")
    print(f"không có cột updated_at: {', '.join(no_updated) or '(không)'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
