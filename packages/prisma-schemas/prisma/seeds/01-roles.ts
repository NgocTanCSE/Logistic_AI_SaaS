import { PrismaClient } from '@prisma/client';

export async function seedRoles(prisma: PrismaClient) {
  console.log('--- Seeding Roles and Permissions ---');

  const roles = [
    'TENANT_ADMIN',
    'WAREHOUSE_MANAGER',
    'WAREHOUSE_STAFF',
    'LOGISTICS_MANAGER',
    'DRIVER',
    'CUSTOMER_CLIENT',
    'TENANT_USER'
  ];

  // Nguồn chuẩn: backend/core-api/src/modules/iam/scripts/default-roles.ts
  // Ba vai trò quản lý trước đây dùng chung một mảng quyền; nay tách theo đúng
  // phạm vi từng vai trò để RBAC có nghĩa.
  const adminPerms = [
    'inventory:read', 'inventory:adjust', 'warehouses:manage', 'warehouses:read', 'tasks:read', 'tasks:create', 'tasks:update',
    'orders:read', 'orders:create', 'trips:read', 'trips:dispatch', 'vehicles:read', 'vehicles:manage',
    'drivers:manage', 'users:read', 'users:invite', 'roles:manage', 'settings:manage', 'audit-logs:read',
    'billing:read', 'api-keys:manage', 'notifications:read', 'mobile:sync:pull', 'mobile:sync:push',
    'mobile:uploads', 'mobile:gps:batch', 'mobile:sos', 'pack-station:scan', 'clients:manage', 'clients:read',
    'returns:read', 'returns:create', 'returns:approve', 'returns:inspect', 'returns:refund', 'tenant-dashboard:read',
    'feature-flags:read'
  ];

  const roleIds: Record<string, string> = {};

  /** Quyền riêng của từng vai trò, không dùng chung với TENANT_ADMIN. */
  const rolePermissionMap: Record<string, string[]> = {
    // Quản lý kho: vận hành kho + đọc người dùng để phân công.
    'WAREHOUSE_MANAGER': [
      'inventory:read', 'inventory:adjust', 'warehouses:manage', 'warehouses:read',
      'tasks:read', 'tasks:create', 'tasks:update',
      'orders:read', 'trips:read', 'users:read', 'clients:read',
      'notifications:read', 'tenant-dashboard:read', 'feature-flags:read',
      'audit-logs:read', 'pack-station:scan', 'returns:read',
      'mobile:sync:pull', 'mobile:sync:push', 'mobile:uploads',
    ],
    // Điều phối vận tải: chuyến/xe/tài xế/trả hàng, không đụng kho.
    'LOGISTICS_MANAGER': [
      'inventory:read', 'orders:read', 'orders:create',
      'trips:read', 'trips:dispatch', 'vehicles:read', 'vehicles:manage', 'drivers:manage',
      'clients:read', 'warehouses:read', 'returns:read', 'returns:approve', 'returns:inspect', 'returns:refund',
      'notifications:read', 'tenant-dashboard:read', 'feature-flags:read',
      'mobile:sync:pull', 'mobile:sync:push',
    ],
    'WAREHOUSE_STAFF': [
      'inventory:read', 'tasks:read', 'tasks:update', 'pack-station:scan',
      'mobile:sync:pull', 'mobile:sync:push', 'notifications:read', 'feature-flags:read',
      'orders:read', 'clients:read', 'tenant-dashboard:read',
    ],
    'DRIVER': [
      'trips:read', 'mobile:sync:pull', 'mobile:sync:push', 'mobile:uploads',
      'mobile:gps:batch', 'mobile:sos', 'notifications:read', 'feature-flags:read',
      'tenant-dashboard:read',
    ],
    'CUSTOMER_CLIENT': [
      'orders:read', 'orders:create', 'inventory:read', 'notifications:read',
      'returns:read', 'returns:create', 'billing:read', 'feature-flags:read',
    ],
    'TENANT_USER': [
      'inventory:read', 'orders:read', 'tasks:read', 'trips:read',
      'notifications:read', 'feature-flags:read', 'tenant-dashboard:read',
    ],
  };

  for (const roleName of roles) {
    let role = await prisma.customRole.findFirst({ where: { name: roleName } });
    if (!role) {
      role = await prisma.customRole.create({
        data: { name: roleName, isSystemDefault: true }
      });
    }
    roleIds[roleName] = role.id;

    const perms = roleName === 'TENANT_ADMIN' ? adminPerms : rolePermissionMap[roleName] ?? [];
    for (const p of perms) {
      const [resource, actionName] = p.split(':');

      const existingPerm = await prisma.rolePermission.findFirst({
        where: { roleId: role.id, resource, action: actionName }
      });

      if (!existingPerm) {
        await prisma.rolePermission.create({
          data: { roleId: role.id, resource, action: actionName }
        });
      }
    }
  }

  return roleIds;
}
