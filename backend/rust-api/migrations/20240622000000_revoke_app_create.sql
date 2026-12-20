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

-- Thu hồi quyền tạo object (DDL) của role ứng dụng `smartlogi_app`.
--
-- Migration 20240616 cấp CREATE trên schema public/database để role có thể
-- chạy bootstrap ở giai đoạn đầu. Role ứng dụng chỉ cần DML + sequence; nếu
-- giữ CREATE, một lỗ hổng SQL injection hoặc handler sai có thể tạo bảng/hàm
-- hoặc ghi đè object trong schema public. Chỉ thu hồi CREATE, giữ nguyên
-- USAGE/SELECT/INSERT/UPDATE/DELETE và quyền sequence.
--
-- Idempotent: chạy lại nhiều lần không đổi trạng thái; an toàn khi role chưa
-- tồn tại (DB mới chưa bootstrap role) và không sửa migration cũ.
DO $$
DECLARE
  app_role text := 'smartlogi_app';
  db_name text := current_database();
BEGIN
  IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = app_role) THEN
    EXECUTE format('REVOKE CREATE ON SCHEMA public FROM %I', app_role);
    EXECUTE format('REVOKE CREATE ON DATABASE %I FROM %I', db_name, app_role);
  END IF;
END $$;
