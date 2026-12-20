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

# Chạy E2E trình duyệt bằng Playwright Python trong Docker image chính thức.
# Không cần Node/npm và không ghi browser binary vào repo.
#
#   tests/e2e/run.sh
#   E2E_BASE_URL=http://localhost:4200 tests/e2e/run.sh
#   E2E_TENANT_PASSWORD=... tests/e2e/run.sh
#
# Image mặc định đã cài sẵn Python + package playwright + Chromium/Firefox/WebKit.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
IMAGE="${PLAYWRIGHT_IMAGE:-mcr.microsoft.com/playwright/python:v1.49.1-noble}"
PLAYWRIGHT_VERSION="${PLAYWRIGHT_VERSION:-1.49.1}"
BASE_URL="${E2E_BASE_URL:-http://localhost:4200}"
TENANT_SLUG="${E2E_TENANT_SLUG:-demo-logistics-vn}"
TENANT_EMAIL="${E2E_TENANT_EMAIL:-tenant.admin@smartlogi.vn}"
CUSTOMER_EMAIL="${E2E_CUSTOMER_EMAIL:-client@customer.vn}"
DISPATCH_EMAIL="${E2E_DISPATCH_EMAIL:-dispatch@logistics.vn}"
TENANT_PASSWORD="${E2E_TENANT_PASSWORD:-7AHgzNyszwzxaMlg0G2rQ7lp}"

echo "[e2e] image=${IMAGE} base=${BASE_URL}"

exec docker run --rm \
  --network host \
  -e E2E_BASE_URL="${BASE_URL}" \
  -e E2E_TENANT_SLUG="${TENANT_SLUG}" \
  -e E2E_TENANT_EMAIL="${TENANT_EMAIL}" \
  -e E2E_CUSTOMER_EMAIL="${CUSTOMER_EMAIL}" \
  -e E2E_DISPATCH_EMAIL="${DISPATCH_EMAIL}" \
  -e E2E_TENANT_PASSWORD="${TENANT_PASSWORD}" \
  -e PLAYWRIGHT_VERSION="${PLAYWRIGHT_VERSION}" \
  -e PYTHONDONTWRITEBYTECODE=1 \
  -v "${ROOT}/tests/e2e:/e2e" \
  -w /e2e \
  "${IMAGE}" \
  bash -c 'if ! python -c "import playwright" >/dev/null 2>&1; then pip install --quiet --disable-pip-version-check "playwright==${PLAYWRIGHT_VERSION}"; fi; python portal_smoke.py'
