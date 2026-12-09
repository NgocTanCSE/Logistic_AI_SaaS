# Migrations

Đây là **nguồn chuẩn schema** của SmartLogi, chạy bằng `sqlx::migrate!` trong
`tiny` binary `smartlogi-api` (`--migrate`). Không còn Prisma/Node ở đường tạo DB.

- Tên file: `<version>_<description>.sql`, `version` là số nguyên tăng dần
  (giữ nguyên timestamp của migration Prisma cũ để DB đang chạy adopt được).
- Migration phải **idempotent** (`IF NOT EXISTS`): chạy lại không đổi dữ liệu.
- Không sửa nội dung migration đã áp: sqlx lưu checksum và sẽ từ chối chạy tiếp
  nếu file thay đổi (`VersionMismatch`). Cần đổi thì thêm migration mới.
- Không tạo bảng nghiệp vụ trong handler. Bảng platform do `bootstrap.rs` tạo
  idempotent khi khởi động; bảng nghiệp vụ nằm ở đây.

## DB đã tạo bởi Prisma

`bootstrap::run_migrations` tự **adopt** lịch sử Prisma: nếu `_prisma_migrations`
có version tương ứng mà `_sqlx_migrations` chưa có, nó ghi version đó là đã áp
(checksum lấy từ chính file SQL nhúng trong binary). Nhờ vậy DB staging/production
không bị chạy lại baseline (sẽ lỗi `relation already exists`).
