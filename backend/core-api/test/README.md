# backend/core-api/test

Test tĩnh chạy bằng Node 20 thuần, không cần `node_modules`, không cần database,
không cần Prisma client.

## Chạy

```bash
node --test backend/core-api/test/*.cjs
```

## Vì sao có bộ test này

Ba lỗi lịch sử của repo đều thuộc loại "lệch giữa hai nguồn sự thật" và không
có cách nào phát hiện nếu chỉ chạy ứng dụng bằng mắt:

1. **Route lệch FE↔BE.** Frontend gọi `/settings`, `/dashboard/summary`,
   `/users`, `/reports/*`… trong khi backend khai báo `/tenant/settings`,
   `/tenant/dashboard/stats`… Gateway không khớp rule nên trả 404. Không ai
   thấy vì mock localStorage vẫn chạy.

   `route-contract.test.cjs` quét mọi `@Controller`/`@Get|Post|Patch|Put|Delete`
   trong `backend/core-api/src` và đối chiếu với mọi lời gọi `request(...)`
   trong 3 adapter REST. Lệch một path là fail.

2. **Ba nguồn phân quyền lệch nhau.** `default-roles.ts`, `seeds/01-roles.ts`,
   `shared-types/role-permission-map.ts` từng mô tả ba bảng quyền khác nhau;
   gateway còn giữ bảng thứ tư không dùng ở đâu. Hệ quả: quản trị tenant đăng
   nhập xong vẫn 403 ở dashboard.

   `permissions.test.cjs` so từng role giữa ba nguồn và fail nếu lệch.

3. **`Permissions.X` không tồn tại.** Thêm route dùng key chưa khai báo trong
   enum sẽ làm guard luôn từ chối (hoặc build fail).

   Cùng file test trên kiểm mọi `Permissions.X` được dùng trong backend.

## Giới hạn

Đây **không** thay thế test tích hợp. Nó không chứng minh:

- route chạy đúng khi có dữ liệu thật;
- RLS chặn đúng tenant (việc đó do `packages/prisma-schemas/prisma/tests/tenant-isolation.sql`
  kiểm trên PostgreSQL thật, chạy trong CI job `rls`);
- kiểu TypeScript biên dịch được (việc đó do CI job `typecheck`).

Repo không có coverage nào cho backend; bộ test này là lưới tối thiểu, không phải
lưới an toàn đầy đủ.
