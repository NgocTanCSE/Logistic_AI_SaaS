<!--
  Copyright 2026 SmartLogi contributors

  Licensed under the Apache License, Version 2.0 (the "License");
  you may not use this file except in compliance with the License.
  You may obtain a copy of the License at

      http://www.apache.org/licenses/LICENSE-2.0

  Unless required by applicable law or agreed to in writing, software
  distributed under the License is distributed on an "AS IS" BASIS,
  WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
  See the License for the specific language governing permissions and
  limitations under the License.
-->

# Todo vòng 2 (12 mục / 5 subagent)

## WS1 — Auth reset + audit + tools/slug
- [x] Reset mật khẩu gửi email thật + token hash + link `APP_BASE_URL` + test
- [x] Audit `tenant_units` + `tenant_notify` writes
- [x] Fix `tools/security.rs` tracking code + báo skip isolation
- [x] `find_tenant` chỉ theo slug + test
- [x] Test focused Docker + báo env names

## WS2 — AI/VRP + external providers
- [x] VRP time windows + capacity kg/m³ + OSRM optional + test
- [x] Audit legacy AI mutations + baseline cải thiện
- [x] Override URL provider + unit test payload/signature/error
- [x] Config fields mới + test
- [x] Test focused Docker + báo env names

## WS3 — Frontend + e2e
- [x] SSE `shared::events::subscribe` nối vào portal + reconnect
- [x] `MAP_TILE_URL` configurable + Leaflet local giữ nguyên
- [x] `tests/e2e/portal_smoke.py` + `tests/e2e/run.sh` Playwright Docker
- [x] Test frontend + tailwind check

## WS4 — Infra TLS/nginx/CSP + CI
- [x] Security headers/CSP edge + portal + driver; tách inline landing
- [x] `docker-compose.tls.yml` + nginx TLS + self-signed test/ignore cert
- [x] `MAP_TILE_URL` build arg Dockerfile/compose
- [x] CI job e2e (compose + e2e script) + coverage cargo-llvm-cov
- [x] `nginx -t`, `docker compose config -q`, YAML valid

## WS5 — SSE backend + worker + docs/env
- [x] Publish SSE từ outbox topic nghiệp vụ
- [x] `--worker` mode + `RUN_BACKGROUND_WORKERS`
- [x] Cập nhật README/AGENTS/docs/.env.example đầy đủ biến + 12 mục
- [x] Báo cáo env names + trạng thái

## Checkpoint cuối (lead)
- [x] fmt/clippy/test backend 302+ + frontend 348+
- [x] DB test thật `TEST_DATABASE_URL`
- [x] build Docker/trunk, migrate, smoke 8 portal + API + audit/API keys/train/SSE/TLS headers/pagination
- [x] chạy e2e Playwright (nếu pull/chạy được) + coverage CI syntax
- [x] cập nhật test counts/coverage/e2e vào docs
- [x] báo cáo cuối + danh sách env user cần điền
