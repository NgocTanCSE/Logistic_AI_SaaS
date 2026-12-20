-- Copyright 2026 SmartLogi contributors

-- Licensed under the Apache License, Version 2.0 (the "License");
-- you may not use this file except in compliance with the License.
-- You may obtain a copy of the License at

--     http://www.apache.org/licenses/LICENSE-2.0

-- Unless required by applicable law or agreed to in writing, software
-- distributed under the License is distributed on an "AS IS" BASIS,
-- WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
-- See the License for the specific language governing permissions and
-- limitations under the License.


-- ---------------------------------------------------------------------------
-- Tenant isolation test (row-level security)
--
-- Proves that a connection of the application role can only read the rows of
-- the tenant carried in the `app.tenant_id` GUC:
--
--   1. tenant A sees its own rows and nothing else
--   2. tenant B does not see the rows of tenant A
--   3. a connection without tenant context sees nothing at all
--   4. the explicit platform path (`app.bypass_rls`) still sees everything
--
-- The test runs inside a transaction that is rolled back at the end, so it
-- never leaves data behind.
--
-- Run it against a database that has been migrated and seeded:
--
--   psql "$DATABASE_URL" -v ON_ERROR_STOP=1 \
--        -f backend/rust-api/tests/tenant-isolation.sql
-- ---------------------------------------------------------------------------
\set ON_ERROR_STOP on

BEGIN;

DO $$
DECLARE
  owner_role text := current_user;
  tenant_a text;
  tenant_b text;
  rows_a bigint;
  rows_b bigint;
  rows_none bigint;
  rows_all bigint;
  rows_total bigint;
  suffix text := substr(md5(random()::text), 1, 10);
  probe_id text := 'rls-test-' || substr(md5(random()::text), 1, 12);
BEGIN
  -- The application role must exist, otherwise the test cannot prove
  -- anything: a superuser bypasses every policy.
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'smartlogi_app') THEN
    RAISE EXCEPTION
      'Role smartlogi_app does not exist - run the database bootstrap first';
  END IF;

  SELECT id INTO tenant_a
  FROM public."Tenant" WHERE db_schema_name = 'public' ORDER BY created_at LIMIT 1;

  IF tenant_a IS NULL THEN
    RAISE EXCEPTION 'No tenant owns the public schema - seed the database first';
  END IF;

  -- A second tenant is created on the fly so that the test also works on a
  -- freshly seeded (single tenant) database.
  -- `updated_at` là cột NOT NULL do Prisma quản lý (@updatedAt) nên raw
  -- INSERT phải tự điền.
  INSERT INTO public."Tenant" (id, name, slug, db_schema_name, status, created_at, updated_at)
  VALUES (
    gen_random_uuid()::text,
    'RLS Test Tenant',
    'rls-test-' || suffix,
    'rls_test_' || suffix,
    'ACTIVE',
    NOW(),
    NOW()
  )
  RETURNING id INTO tenant_b;

  -- Reference number, counted as the owner role (row-level security is
  -- bypassed for superusers, which is what the migrator/seed role is).
  EXECUTE 'SELECT count(*) FROM public."orders"' INTO rows_total;

  -- A row that belongs to tenant B only.
  -- EXECUTE không hỗ trợ $1 => phải nội suy giá trị bằng %L (đã escape).
  EXECUTE format(
    'INSERT INTO public."orders" (id, tenant_id, tracking_code, recipient_name, '
    'recipient_phone, recipient_address, shipping_fee, status, updated_at) '
    'VALUES (%L, %L, %L, %L, %L, %L, 0, ''NEW'', now())',
    probe_id, tenant_b, 'RLS-' || probe_id, 'RLS Probe', '0000000000', 'RLS probe address');
  EXECUTE format('SELECT set_config(''app.tenant_id'', %L, true)', tenant_a);

  -- 1) Tenant A: sees its own rows, not the probe row of tenant B.
  EXECUTE 'SET LOCAL ROLE smartlogi_app';
  EXECUTE 'SELECT count(*) FROM public."orders"' INTO rows_a;
  EXECUTE format('SET LOCAL ROLE %s', quote_ident(owner_role));

  -- 2) Tenant B: sees its own rows, not the rows of tenant A.
  EXECUTE format('SELECT set_config(''app.tenant_id'', %L, true)', tenant_b);
  EXECUTE 'SET LOCAL ROLE smartlogi_app';
  EXECUTE 'SELECT count(*) FROM public."orders"' INTO rows_b;
  EXECUTE format('SET LOCAL ROLE %s', quote_ident(owner_role));

  -- 3) No tenant context: nothing is visible.
  EXECUTE format('SELECT set_config(''app.tenant_id'', %L, true)', '');
  EXECUTE 'SET LOCAL ROLE smartlogi_app';
  EXECUTE 'SELECT count(*) FROM public."orders"' INTO rows_none;
  EXECUTE format('SET LOCAL ROLE %s', quote_ident(owner_role));

  -- 4) Platform path: everything is visible.
  EXECUTE 'SELECT set_config(''app.bypass_rls'', ''on'', true)';
  EXECUTE 'SET LOCAL ROLE smartlogi_app';
  EXECUTE 'SELECT count(*) FROM public."orders"' INTO rows_all;
  EXECUTE format('SET LOCAL ROLE %s', quote_ident(owner_role));

  RAISE NOTICE 'rows: total=% tenant_a=% tenant_b=% without_tenant=% platform=%',
    rows_total, rows_a, rows_b, rows_none, rows_all;

  IF rows_a <> rows_total THEN
    RAISE EXCEPTION
      'Tenant A must see exactly its own rows (expected %, got %)', rows_total, rows_a;
  END IF;

  IF rows_b <> 1 THEN
    RAISE EXCEPTION
      'Tenant B must only see its own probe row (expected 1, got %)', rows_b;
  END IF;

  IF rows_none <> 0 THEN
    RAISE EXCEPTION
      'A connection without tenant context must not see any row (got %)', rows_none;
  END IF;

  IF rows_all <> rows_total + 1 THEN
    RAISE EXCEPTION
      'The platform path must see every row (expected %, got %)', rows_total + 1, rows_all;
  END IF;
END $$;

-- ---------------------------------------------------------------------------
-- Write-side isolation.
--
-- The read-side block above proves SELECT is scoped. It says nothing about
-- INSERT/UPDATE/DELETE, which is where a missing WITH CHECK or a handler that
-- forgets to set tenant_id fails loudest in production. This block proves:
--   5. INSERT under tenant A stamps tenant_id = A
--   6. UPDATE of a tenant-B row under tenant A affects 0 rows
--   7. DELETE of a tenant-B row under tenant A affects 0 rows
--
-- Same shape as above: run as the owner role, switch to smartlogi_app for the
-- statements under test, then switch back.
-- ---------------------------------------------------------------------------
DO $$
DECLARE
  owner_role text := current_user;
  tenant_a text;
  tenant_b text;
  created_id text := 'rls-write-' || substr(md5(random()::text), 1, 12);
  stamped_tenant text;
  updated_rows bigint;
  deleted_rows bigint;
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'smartlogi_app') THEN
    RAISE EXCEPTION
      'Role smartlogi_app does not exist - run the database bootstrap first';
  END IF;

  -- Block đọc phía trên để `app.bypass_rls = 'on'` (transaction-local) mà không
  -- reset. Nếu không tắt ở đây, mọi câu dưới sẽ bypass RLS và test ghi sẽ pass
  -- một cách vô nghĩa.
  EXECUTE 'SELECT set_config(''app.bypass_rls'', ''off'', true)';

  SELECT id INTO tenant_a
  FROM public."Tenant" WHERE db_schema_name = 'public' ORDER BY created_at LIMIT 1;
  IF tenant_a IS NULL THEN
    RAISE EXCEPTION 'No tenant owns the public schema - seed the database first';
  END IF;

  -- Reuse the probe tenant created by the read block when present; create one
  -- otherwise so this block can also run on its own.
  SELECT id INTO tenant_b
  FROM public."Tenant"
  WHERE slug LIKE 'rls-test-%'
  ORDER BY created_at DESC
  LIMIT 1;

  IF tenant_b IS NULL THEN
    INSERT INTO public."Tenant" (id, name, slug, db_schema_name, status, created_at, updated_at)
    VALUES (
      gen_random_uuid()::text,
      'RLS Write Tenant',
      'rls-write-' || substr(md5(random()::text), 1, 10),
      'rls_write_' || substr(md5(random()::text), 1, 10),
      'ACTIVE',
      NOW(),
      NOW()
    )
    RETURNING id INTO tenant_b;
  END IF;

  -- 5) INSERT as tenant A: the column default must stamp A, and WITH CHECK
  --    must accept the row.
  EXECUTE format('SELECT set_config(''app.tenant_id'', %L, true)', tenant_a);
  EXECUTE 'SET LOCAL ROLE smartlogi_app';
  EXECUTE format(
    'INSERT INTO public."orders" (id, tracking_code, recipient_name, recipient_phone, '
    'recipient_address, shipping_fee, status, updated_at) '
    'VALUES (%L, %L, %L, %L, %L, 0, ''NEW'', now())',
    created_id, 'RLSW-' || created_id, 'RLS Write Probe', '0000000000', 'RLS write probe');
  EXECUTE format('SELECT tenant_id FROM public."orders" WHERE id = %L', created_id)
    INTO stamped_tenant;
  EXECUTE format('SET LOCAL ROLE %s', quote_ident(owner_role));

  IF stamped_tenant IS DISTINCT FROM tenant_a THEN
    RAISE EXCEPTION
      'INSERT must stamp tenant_id of the current tenant (expected %, got %)',
      tenant_a, stamped_tenant;
  END IF;

  -- 6) UPDATE of a tenant-B row while scoped to tenant A must match 0 rows.
  EXECUTE format('SELECT set_config(''app.tenant_id'', %L, true)', tenant_b);
  EXECUTE format(
    'INSERT INTO public."orders" (id, tenant_id, tracking_code, recipient_name, '
    'recipient_phone, recipient_address, shipping_fee, status, updated_at) '
    'VALUES (%L, %L, %L, %L, %L, %L, 0, ''NEW'', now())',
    'rls-foreign-' || substr(md5(random()::text), 1, 12),
    tenant_b, 'RLSF-' || substr(md5(random()::text), 1, 12), 'Foreign row',
    '0000000000', 'Foreign row address');
  EXECUTE format('SELECT set_config(''app.tenant_id'', %L, true)', tenant_a);
  EXECUTE 'SET LOCAL ROLE smartlogi_app';
  EXECUTE format(
    'UPDATE public."orders" SET recipient_name = ''HACKED'' WHERE tenant_id = %L',
    tenant_b);
  GET DIAGNOSTICS updated_rows = ROW_COUNT;
  EXECUTE format('SET LOCAL ROLE %s', quote_ident(owner_role));

  IF updated_rows <> 0 THEN
    RAISE EXCEPTION
      'UPDATE across tenants must affect 0 rows (affected %)', updated_rows;
  END IF;

  -- 7) DELETE of a tenant-B row while scoped to tenant A must match 0 rows.
  EXECUTE 'SET LOCAL ROLE smartlogi_app';
  EXECUTE format('DELETE FROM public."orders" WHERE tenant_id = %L', tenant_b);
  GET DIAGNOSTICS deleted_rows = ROW_COUNT;
  EXECUTE format('SET LOCAL ROLE %s', quote_ident(owner_role));

  IF deleted_rows <> 0 THEN
    RAISE EXCEPTION
      'DELETE across tenants must affect 0 rows (affected %)', deleted_rows;
  END IF;

  RAISE NOTICE 'write isolation: stamped=% updated=%, deleted=%',
    stamped_tenant, updated_rows, deleted_rows;
END $$;

-- ---------------------------------------------------------------------------
-- 8) Every table that carries tenant_id must enforce RLS. Only the documented
--    platform tables (outbox_events, tenant_api_keys) are intentionally exempt:
--    outbox dispatcher and API-key authentication look up across tenants.
-- ---------------------------------------------------------------------------
DO $$
DECLARE
  missing text;
BEGIN
  SELECT string_agg(c.relname, ', ' ORDER BY c.relname) INTO missing
  FROM pg_class c
  JOIN pg_namespace n ON n.oid = c.relnamespace
  WHERE n.nspname = 'public'
    AND c.relkind = 'r'
    AND NOT c.relrowsecurity
    AND c.relname NOT IN ('outbox_events', 'tenant_api_keys')
    AND EXISTS (
      SELECT 1 FROM information_schema.columns col
      WHERE col.table_schema = 'public'
        AND col.table_name = c.relname
        AND col.column_name = 'tenant_id'
    );

  IF missing IS NOT NULL THEN
    RAISE EXCEPTION
      'Tenant tables missing row-level security: %', missing;
  END IF;
END $$;

ROLLBACK;

\echo 'Tenant isolation test PASSED'
