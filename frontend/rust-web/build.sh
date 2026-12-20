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


set -euo pipefail
cd "$(dirname "$0")"
ROOT="$(pwd)"

PORTAL="${1:-tenant}"
CRATE="$ROOT/crates/$PORTAL"

if [ ! -d "$CRATE" ]; then
  echo "portal không tồn tại: $PORTAL (có: $(ls crates | tr '\n' ' '))" >&2
  exit 1
fi

if [ -z "${PUBLIC_URL:-}" ]; then
  case "$PORTAL" in
    tenant) PUBLIC_URL="/ops/" ;;
    customer) PUBLIC_URL="/client/" ;;
    *) PUBLIC_URL="/$PORTAL/" ;;
  esac
fi

export SITE_BASE="${PUBLIC_URL}"

"$ROOT/scripts/tailwind.sh"

cd "$CRATE"
trunk build --release --public-url "$PUBLIC_URL"
echo "→ crates/$PORTAL/dist (public_url=$PUBLIC_URL)"
