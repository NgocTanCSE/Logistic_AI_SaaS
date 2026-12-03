/**
 * Default roles and permissions for a freshly provisioned tenant.
 *
 * Kept in sync with `packages/prisma-schemas/prisma/seeds/01-roles.ts`.
 * Provisioning used to create a TENANT_ADMIN role with no permissions, so the
 * first tenant admin could log in but every guarded endpoint returned 403.
 *
 * Each role gets the permissions its screens actually call. Trước đây
 * TENANT_ADMIN, WAREHOUSE_MANAGER và LOGISTICS_MANAGER dùng chung một mảng
 * ADMIN_PERMISSIONS (36 quyền), nghĩa là quản lý kho và điều phối đều có
 * quyền xoá người dùng, sửa vai trò, quản lý API key — không phải RBAC.
 */

export const DEFAULT_ROLES = [
  'TENANT_ADMIN',
  'WAREHOUSE_MANAGER',
  'WAREHOUSE_STAFF',
  'LOGISTICS_MANAGER',
  'DRIVER',
  'CUSTOMER_CLIENT',
  'TENANT_USER',
] as const;

/** Quyền dùng chung cho mọi vai trò nội bộ: đọc dữ liệu nền + cờ tính năng. */
const BASE_READ = [
  'inventory:read',
  'orders:read',
  'notifications:read',
  'tenant-dashboard:read',
  'feature-flags:read',
];

/** Nghiệp vụ kho: nhận/điều chỉnh tồn, wave, picking, kiểm kê, trạm đóng gói. */
const WAREHOUSE_OPERATIONS = [
  ...BASE_READ,
  'inventory:adjust',
  'warehouses:manage', 'warehouses:read',
  // Ô chọn khách hàng khi tạo đơn cần danh sách client (GET /clients).
  'clients:read',
  'tasks:read',
  'tasks:create',
  'tasks:update',
  'pack-station:scan',
  'mobile:sync:pull',
  'mobile:sync:push',
  'mobile:uploads',
  'audit-logs:read',
  // Trang trả hàng hiển thị cho quản lý kho; cần đọc phiếu RMA.
  'returns:read',
];

/** Nghiệp vụ vận tải: chuyến, tài xế, xe, geofence, SOS, trả hàng. */
const TRANSPORT_OPERATIONS = [
  ...BASE_READ,
  'orders:create',
  'trips:read',
  'trips:dispatch',
  'vehicles:read',
  'vehicles:manage',
  'drivers:manage',
  'clients:read',
  // Portal cho điều phối xem danh sách kho để đối chiếu điểm lấy hàng.
  'warehouses:read',
  'returns:read',
  'returns:approve',
  'returns:inspect',
  'returns:refund',
  'mobile:sync:pull',
  'mobile:sync:push',
];

export const ADMIN_PERMISSIONS = [
  'inventory:read', 'inventory:adjust', 'warehouses:manage', 'warehouses:read', 'tasks:read', 'tasks:create', 'tasks:update',
  'orders:read', 'orders:create', 'trips:read', 'trips:dispatch', 'vehicles:read', 'vehicles:manage',
  'drivers:manage', 'users:read', 'users:invite', 'roles:manage', 'settings:manage', 'audit-logs:read',
  'billing:read', 'api-keys:manage', 'notifications:read', 'mobile:sync:pull', 'mobile:sync:push',
  'mobile:uploads', 'mobile:gps:batch', 'mobile:sos', 'pack-station:scan', 'clients:manage', 'clients:read',
  'returns:read', 'returns:create', 'returns:approve', 'returns:inspect', 'returns:refund', 'tenant-dashboard:read',
  'feature-flags:read',
];

export const ROLE_PERMISSION_MAP: Record<string, string[]> = {
  // Chủ tenant: toàn quyền trong tenant, gồm quản trị người dùng/vai trò/billing.
  TENANT_ADMIN: ADMIN_PERMISSIONS,

  // Quản lý kho: vận hành kho + đọc người dùng để phân công, không sửa vai trò,
  // không quản lý API key, không xem billing.
  WAREHOUSE_MANAGER: [
    ...WAREHOUSE_OPERATIONS,
    'users:read',
    'tasks:create',
    'trips:read',
  ],

  // Nhân viên kho: chỉ thao tác được giao, không điều chỉnh tồn tuỳ ý.
  WAREHOUSE_STAFF: [
    'inventory:read',
    'tasks:read',
    'tasks:update',
    'pack-station:scan',
    'mobile:sync:pull',
    'mobile:sync:push',
    'notifications:read',
    'feature-flags:read',
    'tenant-dashboard:read',
    'orders:read',
    // Nhân viên kho vẫn mở trang đơn để soạn hàng, cần danh sách khách.
    'clients:read',
  ],

  // Điều phối vận tải: chuyến/xe/tài xế/trả hàng, không đụng kho hay người dùng.
  LOGISTICS_MANAGER: TRANSPORT_OPERATIONS,

  // Tài xế: chỉ dữ liệu của mình qua app di động.
  DRIVER: [
    'trips:read',
    'mobile:sync:pull',
    'mobile:sync:push',
    'mobile:uploads',
    'mobile:gps:batch',
    'mobile:sos',
    'notifications:read',
    'feature-flags:read',
    'tenant-dashboard:read',
  ],

  // Khách hàng B2B: chỉ đơn và hoá đơn của mình.
  CUSTOMER_CLIENT: [
    'orders:read',
    'orders:create',
    'inventory:read',
    'notifications:read',
    'returns:read',
    'returns:create',
    'billing:read',
    'feature-flags:read',
  ],

  // Người dùng chỉ xem.
  TENANT_USER: [
    'inventory:read',
    'orders:read',
    'tasks:read',
    'trips:read',
    'notifications:read',
    'feature-flags:read',
    'tenant-dashboard:read',
  ],
};

export function permissionRows(roleId: string, permissions: string[]) {
  return permissions.map((permission) => {
    const [resource, action] = permission.split(':');
    return { roleId, resource, action };
  });
}
