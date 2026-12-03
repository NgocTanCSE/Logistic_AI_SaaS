#!/usr/bin/env bash
# Build một portal Leptos.
#   ./build.sh                    -> tenant
#   ./build.sh customer           -> customer
#   ./build.sh pack | admin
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
  echo "portal không tồn tại: $PORTAL (có: tenant, customer, pack, admin)" >&2
  exit 1
fi

TAILWIND="$ROOT/../../node_modules/.bin/tailwindcss"
if [ ! -s "$ROOT/styles/app.css" ] || [ "$ROOT/styles/tw.css" -nt "$ROOT/styles/app.css" ]; then
  "$TAILWIND" -c "$ROOT/tailwind.config.js" -i "$ROOT/styles/tw.css" -o "$ROOT/styles/app.css" --minify
fi

cd "$CRATE"
trunk build --release
echo "→ crates/$PORTAL/dist"
