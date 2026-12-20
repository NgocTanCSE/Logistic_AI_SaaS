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

-- 3D - Bổ sung RLS cho các bảng nghiệp vụ tenant còn sót.
--
-- Migration 20240616 chỉ bật RLS cho 51 bảng. Các bảng tenant tạo cùng baseline
-- nhưng bị bỏ sót (feature_flags, invoices, payment_transactions,
-- system_audit_logs, tenant_settings, tenant_ui_configs, api_usage_daily) vẫn
-- cho role ứng dụng đọc/ghi xuyên tenant nếu một handler quên lọc tenant_id.
-- Bảng platform (outbox_events, tenant_api_keys) được giữ ngoài RLS vì
-- dispatcher/auth tra cứu xuyên tenant có chủ đích.

DO $$
DECLARE
  tbl text;
  tables text[] := ARRAY[
    'api_usage_daily',
    'feature_flags',
    'invoices',
    'payment_transactions',
    'system_audit_logs',
    'tenant_settings',
    'tenant_ui_configs'
  ];
BEGIN
  FOREACH tbl IN ARRAY tables LOOP
    EXECUTE format('ALTER TABLE public.%I ENABLE ROW LEVEL SECURITY', tbl);
    EXECUTE format('ALTER TABLE public.%I FORCE ROW LEVEL SECURITY', tbl);
    EXECUTE format('DROP POLICY IF EXISTS tenant_isolation ON public.%I', tbl);
    EXECUTE format(
      'CREATE POLICY tenant_isolation ON public.%I '
      'USING ("tenant_id" = current_setting(''app.tenant_id'', true) '
      'OR current_setting(''app.bypass_rls'', true) = ''on'') '
      'WITH CHECK ("tenant_id" = current_setting(''app.tenant_id'', true) '
      'OR current_setting(''app.bypass_rls'', true) = ''on'')',
      tbl
    );
  END LOOP;
END $$;
