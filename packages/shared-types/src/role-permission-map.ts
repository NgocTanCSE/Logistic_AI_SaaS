import { Roles } from "./roles"

/**
 * Default permission map for each system role.
 *
 * Nguồn chuẩn cho bản seed: `backend/core-api/src/modules/iam/scripts/default-roles.ts`
 * và `packages/prisma-schemas/prisma/seeds/01-roles.ts` dùng cùng nội dung.
 *
 * Bản cũ để TENANT_ADMIN nhiều quyền hơn hẳn vai trò khác nhưng thiếu
 * `tenant-dashboard:read`, `audit-logs:read`, `feature-flags:read`, `mobile:*`
 * và `pack-station:scan` — nghĩa là quản trị tenant đăng nhập xong vẫn 403 ở
 * dashboard và trạm đóng gói. Nay ba vai trò quản lý mỗi vai trò chỉ có đúng
 * phạm vi của mình, không còn dùng chung một mảng quyền.
 *
 * SUPER_ADMIN xử lý riêng (SystemAdmin, không phải CustomRole).
 */
export const RolePermissionMap: Record<string, string[]> = {
  [Roles.TENANT_ADMIN]: [
    "inventory:read",
    "inventory:adjust",
    "warehouses:manage",
    "warehouses:read",
    "tasks:read",
    "tasks:create",
    "tasks:update",
    "orders:read",
    "orders:create",
    "trips:read",
    "trips:dispatch",
    "vehicles:read",
    "vehicles:manage",
    "drivers:manage",
    "users:read",
    "users:invite",
    "roles:manage",
    "settings:manage",
    "audit-logs:read",
    "billing:read",
    "api-keys:manage",
    "notifications:read",
    "mobile:sync:pull",
    "mobile:sync:push",
    "mobile:uploads",
    "mobile:gps:batch",
    "mobile:sos",
    "pack-station:scan",
    "clients:manage",
    "clients:read",
    "returns:read",
    "returns:create",
    "returns:approve",
    "returns:inspect",
    "returns:refund",
    "tenant-dashboard:read",
    "feature-flags:read",
  ],

  [Roles.WAREHOUSE_MANAGER]: [
    "inventory:read",
    "inventory:adjust",
    "warehouses:manage",
    "warehouses:read",
    "tasks:read",
    "tasks:create",
    "tasks:update",
    "orders:read",
    "trips:read",
    "users:read",
    "clients:read",
    "notifications:read",
    "tenant-dashboard:read",
    "feature-flags:read",
    "audit-logs:read",
    "pack-station:scan",
    "returns:read",
    "mobile:sync:pull",
    "mobile:sync:push",
    "mobile:uploads",
  ],

  [Roles.WAREHOUSE_STAFF]: [
    "inventory:read",
    "orders:read",
    "clients:read",
    "tasks:read",
    "tasks:update",
    "pack-station:scan",
    "mobile:sync:pull",
    "mobile:sync:push",
    "notifications:read",
    "feature-flags:read",
    "tenant-dashboard:read",
  ],

  [Roles.LOGISTICS_MANAGER]: [
    "inventory:read",
    "orders:read",
    "orders:create",
    "trips:read",
    "trips:dispatch",
    "vehicles:read",
    "vehicles:manage",
    "drivers:manage",
    "clients:read",
    "warehouses:read",
    "returns:read",
    "returns:approve",
    "returns:inspect",
    "returns:refund",
    "notifications:read",
    "tenant-dashboard:read",
    "feature-flags:read",
    "mobile:sync:pull",
    "mobile:sync:push",
  ],

  [Roles.DRIVER]: [
    "trips:read",
    "mobile:sync:pull",
    "mobile:sync:push",
    "mobile:uploads",
    "mobile:gps:batch",
    "mobile:sos",
    "notifications:read",
    "feature-flags:read",
    "tenant-dashboard:read",
  ],

  [Roles.CUSTOMER_CLIENT]: [
    "orders:read",
    "orders:create",
    "inventory:read",
    "notifications:read",
    "returns:read",
    "returns:create",
    "billing:read",
    "feature-flags:read",
  ],

  [Roles.TENANT_USER]: [
    "inventory:read",
    "orders:read",
    "tasks:read",
    "trips:read",
    "notifications:read",
    "feature-flags:read",
    "tenant-dashboard:read",
  ],
} as const
