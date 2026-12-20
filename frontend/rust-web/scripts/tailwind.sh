#!/usr/bin/env bash
# Copyright 2026 SmartLogi contributors

# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at

#     http://www.apache.org/licenses/LICENSE-2.0

# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.


# Sinh `styles/app.css` từ `styles/tw.css` + class trong mã Rust.
#
# Không dùng Node/npm/pnpm: Tailwind phát hành binary độc lập (ELF, tĩnh) cho
# từng nền tảng. Lần đầu chạy cần mạng để tải; sau đó dùng lại bản trong cache
# `frontend/rust-web/.tools` (đã nằm trong `.gitignore`).
#
# Dùng:
#   ./scripts/tailwind.sh          # sinh lại app.css
#   ./scripts/tailwind.sh --check  # chỉ kiểm tra app.css có khớp nguồn
#
# Biến môi trường:
#   TAILWIND_VERSION  mặc định 3.4.17 (khớp `package.json` cũ)
#   TAILWIND_BIN      trỏ tới binary có sẵn (bỏ qua bước tải)
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
LICENSE_HEADER='/*!
 * Copyright 2026 SmartLogi contributors
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */'
VERSION="${TAILWIND_VERSION:-3.4.17}"
TOOLS="$ROOT/.tools"
CHECK=0
[ "${1:-}" = "--check" ] && CHECK=1

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) ASSET="tailwindcss-linux-x64" ;;
  Linux-aarch64) ASSET="tailwindcss-linux-arm64" ;;
  Darwin-x86_64) ASSET="tailwindcss-macos-x64" ;;
  Darwin-arm64) ASSET="tailwindcss-macos-arm64" ;;
  *)
    echo "nền tảng chưa hỗ trợ: $(uname -s)-$(uname -m)" >&2
    echo "tải tay từ https://github.com/tailwindlabs/tailwindcss/releases/tag/v$VERSION" >&2
    exit 1
    ;;
esac

BIN="${TAILWIND_BIN:-$TOOLS/tailwindcss-v$VERSION-$ASSET}"

if [ ! -x "$BIN" ]; then
  echo "[tw] tải Tailwind $VERSION ($ASSET) → $BIN"
  mkdir -p "$TOOLS"
  curl --fail --location --retry 5 --retry-all-errors --retry-delay 3 \
    --connect-timeout 20 --max-time 600 \
    -o "$BIN" \
    "https://github.com/tailwindlabs/tailwindcss/releases/download/v$VERSION/$ASSET"
  chmod +x "$BIN"
fi

cd "$ROOT"

if [ "$CHECK" = "1" ]; then
  # Sinh vào file tạm rồi so: `app.css` được commit nên phải khớp nguồn, nếu
  # không thì bản deploy dùng CSS cũ hơn mã Rust (class mới mất style).
  TMP="$(mktemp)"
  OUT="$(mktemp)"
  trap 'rm -f "$TMP" "$OUT"' EXIT
  "$BIN" -c tailwind.config.js -i styles/tw.css -o "$TMP" --minify >/dev/null 2>&1
  { printf '%s\n' "$LICENSE_HEADER"; cat "$TMP"; } > "$OUT"
  if ! diff -q styles/app.css "$OUT" >/dev/null; then
    echo "app.css KHÔNG khớp styles/tw.css + class trong *.rs" >&2
    echo "chạy: frontend/rust-web/scripts/tailwind.sh" >&2
    exit 1
  fi
  echo "[tw] app.css khớp nguồn"
  exit 0
fi

TMP="$(mktemp)"
trap 'rm -f "$TMP"' EXIT
"$BIN" -c tailwind.config.js -i styles/tw.css -o "$TMP" --minify
{ printf '%s\n' "$LICENSE_HEADER"; cat "$TMP"; } > styles/app.css
echo "[tw] → styles/app.css"
