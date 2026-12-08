#!/usr/bin/env bash
# Build một portal Leptos.
#   ./build.sh                    -> tenant
#   ./build.sh customer           -> customer
#   ./build.sh pack | admin | driver
#
# Trunk phải chạy BÊN TRONG thư mục crate: nó cần một [package] thật, không
# nhận virtual workspace. Vì vậy index.html và Trunk.toml nằm ở crates/<portal>/.
#
# CSS dùng chung cho cả 4 portal (một file), sinh từ preset của packages/ui-tokens.
set -euo pipefail
cd "$(dirname "$0")"
ROOT="$(pwd)"

PORTAL="${1:-tenant}"
CRATE="$ROOT/crates/$PORTAL"

if [ ! -d "$CRATE" ]; then
  echo "portal không tồn tại: $PORTAL (có: tenant, customer, pack, admin, driver)" >&2
  exit 1
fi

# Nguồn dữ liệu đọc lúc biên dịch (wasm không có process.env). Mặc định API
# đúng như compose của 4 portal Next; đặt mock để chạy demo tĩnh không backend.
export NEXT_PUBLIC_DATA_SOURCE="${NEXT_PUBLIC_DATA_SOURCE:-api}"

TAILWIND="$ROOT/../../node_modules/.bin/tailwindcss"
# Luôn sinh lại CSS: nguồn quyết định nội dung là class trong *.rs, không phải
# tw.css, nên so sánh mtime của tw.css là sai (class mới sẽ không được sinh).
"$TAILWIND" -c "$ROOT/tailwind.config.js" -i "$ROOT/styles/tw.css" -o "$ROOT/styles/app.css" --minify

cd "$CRATE"
trunk build --release
echo "→ crates/$PORTAL/dist"
