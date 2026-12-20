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

# Contributing to SmartLogi SaaS

Thank you for your interest in contributing to SmartLogi SaaS! This document provides guidelines
and information about contributing to this project.

## Table of Contents

- [Code of Conduct](#code-of-conduct)
- [Getting Started](#getting-started)
- [Development Setup](#development-setup)
- [How to Contribute](#how-to-contribute)
- [Pull Request Process](#pull-request-process)
- [Coding Standards](#coding-standards)
- [Testing](#testing)
- [Documentation](#documentation)

## Code of Conduct

This project and everyone participating in it is governed by our
[Code of Conduct](CODE_OF_CONDUCT.md). By participating, you are expected to uphold this code.

## Getting Started

### Prerequisites

- Rust toolchain (`rust-toolchain.toml` pins the version) + `trunk` 0.22.2 + target
  `wasm32-unknown-unknown` for the web portals
- Docker and Docker Compose (or a local PostgreSQL 15+ with PostGIS)
- Không cần Node/npm hay Python: cổng tĩnh SQL nằm trong crate `tools` (Rust)

### Development Setup

1. **Clone the repository**
   ```bash
   git clone https://github.com/your-username/smartlogi-saas.git
   cd smartlogi-saas
   ```

2. **Set up environment variables**
   ```bash
   cp .env.example .env
   # Fill in POSTGRES_PASSWORD, JWT_SECRET, ...
   ```

3. **Start the stack**
   ```bash
   docker compose up -d --build
   ```

   This brings up Postgres/PostGIS, S3 (LocalStack), the Rust `db-migrator`
   (`smartlogi-api --migrate`), `rust-api`, the 8 Leptos portals
   (tenant/warehouse/logistics/accounting/pack/customer/admin/driver) and edge nginx (`:4200`).
   Set `SEED_ON_START=true` (plus the seed passwords) to load demo data.

4. **Build a portal wasm locally** (allowed by AGENTS.md inside `frontend/rust-web/**`)
   ```bash
   cd frontend/rust-web && ./build.sh tenant
   ```

## How to Contribute

### Reporting Bugs

Before creating bug reports, please check existing issues to avoid duplicates.

When creating a bug report, include:
- A clear and descriptive title
- Steps to reproduce the issue
- Expected behavior
- Actual behavior
- Environment details (OS, Rust version, etc.)

### Suggesting Enhancements

Enhancement suggestions are welcome! Please provide:
- A clear description of the proposed enhancement
- Any relevant use cases
- How this enhancement would benefit users

### Pull Requests

1. Fork the repository
2. Create a feature branch (`git checkout -b feature/amazing-feature`)
3. Commit your changes (`git commit -m 'Add amazing feature'`)
4. Push to the branch (`git push origin feature/amazing-feature`)
5. Open a Pull Request

## Pull Request Process

1. **Update documentation** if needed
2. **Add tests** for new features or bug fixes
3. **Ensure all tests pass** before submitting
4. **Follow the coding standards** outlined below
5. **Request review** from at least one maintainer

### PR Title Format

Use conventional commits format:
- `feat: add new feature`
- `fix: bug fix`
- `docs: documentation changes`
- `style: formatting changes`
- `refactor: code refactoring`
- `test: adding tests`
- `chore: maintenance tasks`

## Coding Standards

### Rust backend (`backend/rust-api`)

- Keep the response envelope stable: `{ data, meta }` for lists, `{ data }` for one record,
  `{ error, message, statusCode }` for errors.
- Tenant data lives in one `public` schema with RLS on `tenant_id` + GUC `app.tenant_id`;
  schema names (when used) must pass `infra::safe_schema_name` before any SQL.
- Business tables are managed by `backend/rust-api/migrations/*.sql` (sqlx); only idempotent
  platform DDL belongs in `bootstrap.rs`.
- Run `cargo fmt`, `cargo clippy -- -D warnings`, `cargo test` before opening a PR.

### Rust web (`frontend/rust-web`)

- Leptos CSR, one crate per portal; shared primitives live in `crates/ui`, `crates/shell`,
  `crates/shared`. Do not import across portal crates.
- Reuse the editorial primitives instead of rebuilding tables/forms/headers.
- `trunk build --release` for the portal you touched must succeed.

### Schema / SQL

- Schema changes go through `backend/rust-api/migrations/*.sql` (applied by
  `smartlogi-api --migrate`, sqlx embedded migrations). Migrations are immutable once applied —
  add a new file instead of editing an old one.
- Follow snake_case column naming and add indexes for hot paths.
- Row-level-security policies live in the migrations; never bypass RLS in application code
  except explicit platform paths (`app.bypass_rls` transaction-local, e.g. public tracking,
  GPS/webhook tenant lookup, outbox cross-tenant).
- Seed data lives in `backend/rust-api/crates/api/src/seed.rs` (`smartlogi-api --seed`).

### Permission contract

- `backend/rust-api/crates/domain/src/auth.rs` is the single source of truth for roles and
  permissions (`Role::default_permissions`, `Permission`). Adding a permission means editing that
  enum plus `Permission::ALL`; unit tests fail if a role grants an unknown string.

## Testing

### Running Tests

```bash
# Rust backend: fmt + clippy + unit/integration tests
cargo fmt --manifest-path backend/rust-api/Cargo.toml --all -- --check
cargo clippy --manifest-path backend/rust-api/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path backend/rust-api/Cargo.toml

# Static SQL ↔ migration checks (no DB needed; Rust tool reads the SQL files)
cargo run --manifest-path backend/rust-api/Cargo.toml -p tools -- sql-check

# Row-level-security test on a migrated + seeded database
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -f backend/rust-api/tests/tenant-isolation.sql

# Rust web workspace: fmt + clippy + test + build một portal
cd frontend/rust-web
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
./build.sh tenant
```

CI (`.github/workflows/verify.yml`) runs the Rust jobs, the wasm portal builds, the static SQL
checks and the RLS test.

### Writing Tests

- Write unit tests for business logic and status transitions
- Write router-level tests with `tower::ServiceExt::oneshot` (no port binding)
- Use descriptive test names
- Mock external dependencies (S3, webhook targets, LLM)

## Documentation

- Update `README.md` and `docs/README.md` for significant changes
- Add doc comments (`///`, `//!`) for public handlers and invariants
- Keep architecture docs aligned with the Rust codebase (no Node/Nest/Prisma/Redis/Kafka).

## Questions?

If you have questions, feel free to:
- Open an issue
- Contact the maintainers

Thank you for contributing to SmartLogi SaaS!
