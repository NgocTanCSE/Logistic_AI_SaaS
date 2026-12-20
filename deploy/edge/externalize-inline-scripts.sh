#!/bin/sh
# Copyright 2026 SmartLogi contributors
#
# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at
#
#     http://www.apache.org/licenses/LICENSE-2.0
#
# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.

# Tách mọi <script> inline trong index.html của portal (đoạn bootstrap do
# Trunk sinh + script đăng ký service worker của app tài xế) ra file .js tĩnh
# cùng thư mục dist, rồi thay bằng <script src="...">. Nhờ vậy CSP chỉ cần
# `script-src 'self' 'wasm-unsafe-eval'`, không phải mở `'unsafe-inline'`.
#
# Idempotent: nếu index.html không còn <script> inline thì thoát 0 và không
# đụng file hiện có. Tên file tách ra có hash nội dung (sha256 12 ký tự) nên
# chạy lại/Docker cache không sinh bản cố định bị stale; file cũ không còn
# được index.html tham chiếu sẽ được dọn sau khi HTML mới đã ghi xong.
#
# Cách dùng: externalize-inline-scripts.sh <index.html> <dist-dir> <public-url>
# Ví dụ:     externalize-inline-scripts.sh /usr/share/nginx/html/index.html \
#              /usr/share/nginx/html /ops/
set -eu

if [ "$#" -ne 3 ]; then
  echo "usage: $0 <index.html> <dist-dir> <public-url>" >&2
  exit 2
fi

html="$1"
dist="$2"
public_url="$3"

[ -f "$html" ] || {
  echo "externalize-inline-scripts: thiếu $html" >&2
  exit 1
}

base="$public_url"
if [ "$base" = "" ] || [ "$base" = "/" ]; then
  base="/"
else
  case "$base" in
    */) ;;
    *) base="${base}/" ;;
  esac
fi

tmpdir="$(mktemp -d "${TMPDIR:-/tmp}/smartlogi-inline.XXXXXX")"
trap 'rm -rf "$tmpdir"' EXIT HUP INT TERM

# Pha 1: tách body/attrs script inline ra $tmpdir, HTML tạm dùng placeholder
# @@TRUNK_INLINE_N@@. Chưa ghi gì vào dist ở bước này.
awk -v tmpdir="$tmpdir" '
function write_body(n, script_body,   f) {
  f = tmpdir "/body-" n ".js"
  printf "%s", script_body > f
  close(f)
}
function write_attrs(n, script_attrs,   f) {
  f = tmpdir "/attrs-" n
  printf "%s", script_attrs > f
  close(f)
}
BEGIN {
  count = 0
  in_script = 0
  body = ""
  prefix = ""
  attrs = ""
}
{
  if (in_script) {
    idx = index($0, "</script>")
    if (idx > 0) {
      seg = substr($0, 1, idx - 1)
      if (body != "" && seg != "") {
        body = body "\n" seg
      } else {
        body = body seg
      }
      trailing = substr($0, idx + 9)
      count++
      write_body(count, body)
      write_attrs(count, attrs)
      printf "%s@@TRUNK_INLINE_%d@@%s\n", prefix, count, trailing
      in_script = 0
      body = ""
      prefix = ""
      attrs = ""
    } else {
      if (body == "") {
        body = $0
      } else {
        body = body "\n" $0
      }
    }
    next
  }

  pos = index($0, "<script")
  if (pos == 0) {
    print
    next
  }
  before = substr($0, 1, pos - 1)
  rest = substr($0, pos)
  gt = index(rest, ">")
  if (gt == 0) {
    print
    next
  }
  tag = substr(rest, 1, gt)
  after = substr(rest, gt + 1)
  attrs = substr(tag, 8, length(tag) - 8)
  if (attrs ~ /(^|[ \t])src[ \t]*=/) {
    print
    next
  }
  close_idx = index(after, "</script>")
  if (close_idx > 0) {
    body = substr(after, 1, close_idx - 1)
    trailing = substr(after, close_idx + 9)
    if (body ~ /[^ \t\r\n]/) {
      count++
      write_body(count, body)
      write_attrs(count, attrs)
      printf "%s@@TRUNK_INLINE_%d@@%s\n", before, count, trailing
    } else {
      print
    }
  } else {
    prefix = before
    body = after
    in_script = 1
  }
}
END {
  if (in_script) {
    print "externalize-inline-scripts: <script> chưa đóng trong " html > "/dev/stderr"
    exit 1
  }
  printf "%d\n", count > (tmpdir "/count")
}
' "$html" > "$tmpdir/index.html"

count="$(cat "$tmpdir/count")"
if [ "$count" -eq 0 ]; then
  # HTML đã được externalize từ trước: giữ nguyên HTML + file hiện có.
  exit 0
fi

# Pha 2: tính hash nội dung, ghi file mới trước khi đổi HTML.
: > "$tmpdir/replace.tsv"
n=1
while [ "$n" -le "$count" ]; do
  body_file="$tmpdir/body-${n}.js"
  hash="$(sha256sum "$body_file" | cut -c1-12)"
  fname="trunk-inline-${hash}.js"
  cat "$body_file" > "$dist/$fname"
  attrs="$(cat "$tmpdir/attrs-${n}")"
  printf '@@TRUNK_INLINE_%s@@\t<script%s src="%s%s"></script>\n' \
    "$n" "$attrs" "$base" "$fname" >> "$tmpdir/replace.tsv"
  n=$((n + 1))
done

# Thay placeholder bằng tag <script src="..."> (không dùng sed để tránh ký tự
# đặc biệt trong attrs/đường dẫn).
awk -F '\t' '
function replace_all(s, tok, val,   out, i) {
  out = ""
  while ((i = index(s, tok)) > 0) {
    out = out substr(s, 1, i - 1) val
    s = substr(s, i + length(tok))
  }
  return out s
}
NR == FNR {
  rep[$1] = $2
  next
}
{
  line = $0
  for (tok in rep) {
    line = replace_all(line, tok, rep[tok])
  }
  print line
}
' "$tmpdir/replace.tsv" "$tmpdir/index.html" > "$html.tmp.$$"

# Ghi HTML mới trước rồi mới dọn file hash cũ không còn được tham chiếu.
mv "$html.tmp.$$" "$html"

for existing in "$dist"/trunk-inline-*.js; do
  [ -e "$existing" ] || continue
  name="$(basename "$existing")"
  if ! grep -Fq "$name" "$html"; then
    rm -f "$existing"
  fi
done
