-- 3C - Một schema `public` + RLS cho mọi tenant
--
-- Toàn bộ bảng nghiệp vụ nằm trong `public` và cách ly bằng policy
-- `tenant_id` + GUC `app.tenant_id`. Trước đây `Tenant.db_schema_name` vẫn
-- lưu tên schema riêng (không được tạo) nên các truy vấn schema-qualified
-- (`"{schema}".table`) hoặc bỏ qua hoặc lỗi với tenant tạo mới.
--
-- Chuẩn hoá dữ liệu cũ về `public`; đây là idempotent và không làm mất dữ
-- liệu (các bảng vốn đã nằm ở `public`).
UPDATE public."Tenant"
   SET "db_schema_name" = 'public',
       "updated_at" = CURRENT_TIMESTAMP
 WHERE "db_schema_name" IS DISTINCT FROM 'public';

-- Outbox trước đây ghi channel `KAFKA` cho consumer nội bộ (đã xử lý ngay
-- trong tiến trình, không có broker Kafka). Đổi sang `EVENT` cho đúng bản
-- chất; nhánh xử lý mới nhận `EVENT`.
UPDATE public."outbox_events"
   SET "channel" = 'EVENT',
       "updated_at" = CURRENT_TIMESTAMP
 WHERE "channel" = 'KAFKA';
