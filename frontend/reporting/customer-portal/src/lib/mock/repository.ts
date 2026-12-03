import type { MockRepository, NewReturnInput } from './store';
import type {
  CustomerDashboardSummary,
  CustomerOrder,
  CustomerProfile,
  OrderStatus,
} from './types';

/**
 * REST adapter có cùng bề mặt phương thức với `createMockRepository()`.
 *
 * Prefix `/client/*` phản chiếu controller thật của core-api
 * (`backend/core-api/src/modules/customer/controllers` + iam):
 *   client/orders   GET, GET :id, PATCH :id, POST, POST bulk-upload
 *   client/inventory GET
 *   client/invoices  GET, POST :id/pay
 *   client/returns   GET, GET :id, POST
 *   client/webhooks  GET, POST, DELETE :id
 *   client/auth/profile GET, PATCH
 *   track/:trackingCode được tra qua /orders/track/:code (tenant scope) — route
 *   `/track/:code` là bản công khai, đã che SĐT và không trả items.
 *
 * Method nào chưa có endpoint thật thì ném lỗi nêu rõ. Dữ liệu không tồn tại
 * thì trả rỗng, không bịa.
 */

export type RequestFn = (
  method: 'GET' | 'POST' | 'PATCH' | 'PUT' | 'DELETE',
  path: string,
  body?: unknown,
  query?: Record<string, unknown>,
) => Promise<any>;

const pageOf = (payload: any) => (Array.isArray(payload) ? payload : payload?.data ?? []);

const notExposed = (feature: string, detail: string): never => {
  throw new Error(
    `${feature} chưa có endpoint ở core-api (${detail}). Đang chạy NEXT_PUBLIC_DATA_SOURCE=api.`,
  );
};

const num = (value: unknown, fallback = 0): number => {
  const parsed = Number(value);
  return Number.isFinite(parsed) ? parsed : fallback;
};

const iso = (value: unknown, fallback = ''): string => {
  if (!value) return fallback;
  const date = new Date(value as string);
  return Number.isNaN(date.getTime()) ? fallback : date.toISOString();
};

const LIST_LIMIT = 200;
const listQuery = { page: 1, limit: LIST_LIMIT } as const;

const ORDER_STATUSES: OrderStatus[] = [
  'NEW',
  'UNASSIGNED',
  'PENDING_PICKUP',
  'PICKING',
  'PACKED',
  'IN_TRANSIT',
  'OUT_FOR_DELIVERY',
  'DELIVERED',
  'FAILED',
  'RETURN_REQUESTED',
  'RETURNED',
  'CANCELLED',
];

const toOrderStatus = (value: unknown): OrderStatus =>
  ORDER_STATUSES.includes(value as OrderStatus) ? (value as OrderStatus) : 'NEW';

/** Prisma Order → CustomerOrder. SĐT người nhận không che ở trang client. */
const toCustomerOrder = (row: any): CustomerOrder => {
  const items = pageOf(row.items);
  const weightKg = items.reduce(
    (total: number, item: any) => total + num(item.product?.weightKg) * num(item.quantity),
    0,
  );

  return {
    id: row.id,
    trackingCode: row.trackingCode ?? '',
    status: toOrderStatus(row.status),
    // Order không có cột `service` trong schema; hiển thị STANDARD.
    service: 'STANDARD',
    clientOrderRef: row.clientOrderRef ?? '',
    itemCount: items.reduce((total: number, item: any) => total + num(item.quantity), 0),
    weightKg,
    codAmount: num(row.codAmount),
    shippingFee: num(row.shippingFee),
    recipientName: row.recipientName ?? '',
    recipientPhone: row.recipientPhone ?? '',
    recipientAddress: row.recipientAddress ?? '',
    scheduledDeliverAt: iso(row.estimatedDeliveryDate) || undefined,
    estimatedAt: iso(row.estimatedDeliveryDate) || undefined,
    createdAt: iso(row.createdAt),
    updatedAt: iso(row.updatedAt, iso(row.createdAt)),
    timeline: pageOf(row.events).map((event: any) => ({
      at: iso(event.timestamp),
      label: event.description ?? event.status ?? '',
      actor: event.location ?? '',
    })),
  };
};

const toCustomerInvoice = (row: any) => ({
  id: row.id,
  invoiceNumber: row.invoiceNumber ?? row.id,
  totalAmount: num(row.totalAmount),
  paidAmount: pageOf(row.payments).reduce((total: number, p: any) => total + num(p.amount), 0),
  status: row.status ?? 'DRAFT',
  issuedAt: iso(row.issuedAt, iso(row.createdAt)),
  dueAt: iso(row.dueAt, iso(row.issuedAt)),
  note: row.note ?? undefined,
});

const RETURN_REASON_VALUES = ['DAMAGED', 'WRONG_ITEM', 'REFUSED', 'NOT_DELIVERED', 'OTHER'];

const toReturnReason = (value: unknown): 'DAMAGED' | 'WRONG_ITEM' | 'REFUSED' | 'NOT_DELIVERED' | 'OTHER' =>
  RETURN_REASON_VALUES.includes(String(value ?? '').toUpperCase())
    ? (String(value).toUpperCase() as 'DAMAGED' | 'WRONG_ITEM' | 'REFUSED' | 'NOT_DELIVERED' | 'OTHER')
    : 'OTHER';

const RETURN_STATUS_VALUES = [
  'REQUESTED',
  'APPROVED',
  'IN_TRANSIT',
  'INSPECTING',
  'REFUNDED',
  'REJECTED',
  'CLOSED',
];

const RETURN_STATUS_MAP: Record<string, string> = {
  PENDING: 'REQUESTED',
  APPROVED: 'APPROVED',
  PICKUP_SCHEDULED: 'APPROVED',
  PICKED_UP: 'IN_TRANSIT',
  IN_TRANSIT: 'IN_TRANSIT',
  INSPECTED: 'INSPECTING',
  CLOSED: 'CLOSED',
  REFUNDED: 'REFUNDED',
  REJECTED: 'REJECTED',
};

const toReturnStatus = (value: unknown) => {
  const raw = String(value ?? '').toUpperCase();
  const mapped = RETURN_STATUS_MAP[raw] ?? raw;
  return (RETURN_STATUS_VALUES.includes(mapped) ? mapped : 'REQUESTED') as
    | 'REQUESTED'
    | 'APPROVED'
    | 'IN_TRANSIT'
    | 'INSPECTING'
    | 'REFUNDED'
    | 'REJECTED'
    | 'CLOSED';
};

const toCustomerReturn = (row: any) => ({
  id: row.id,
  returnCode: row.returnCode ?? '',
  orderTrackingCode: row.order?.trackingCode ?? '',
  // `reason` là quan hệ ReturnReason, không phải chuỗi enum.
  reason: toReturnReason(row.reason?.code),
  status: toReturnStatus(row.status),
  estimatedRefund: pageOf(row.refunds).reduce(
    (total: number, refund: any) => total + num(refund.amount),
    0,
  ),
  createdAt: iso(row.createdAt),
  resolvedAt: row.updatedAt ? iso(row.updatedAt) : null,
  note: row.notes ?? row.reasonNote ?? undefined,
  inspection: (pageOf(row.inspections)[0]?.condition ?? 'PENDING') as
    | 'PENDING'
    | 'SELLABLE'
    | 'DAMAGED'
    | 'SCRAP',
});

const toWebhookEndpoint = (row: any) => {
  let events: string[] = [];
  try {
    const parsed = JSON.parse(row.events ?? '[]');
    events = Array.isArray(parsed) ? parsed : [];
  } catch {
    events = [];
  }
  return {
    id: row.id,
    url: row.url ?? '',
    events,
    status: (row.isActive ? 'ACTIVE' : 'PAUSED') as 'ACTIVE' | 'PAUSED' | 'FAILING',
    secretPrefix: row.secretToken ? `${String(row.secretToken).slice(0, 8)}…` : '',
    // core-api không lưu thống kê gửi webhook; trả 0 thay vì bịa tỷ lệ.
    successRate: 0,
    lastDeliveryAt: null,
  };
};

const toStockItem = (row: any) => ({
  id: row.id,
  sku: row.product?.sku ?? row.sku ?? '',
  name: row.product?.name ?? row.name ?? '',
  warehouseCode: row.warehouse?.code ?? row.warehouseCode ?? '',
  warehouseName: row.warehouse?.name ?? '',
  quantity: num(row.quantityOnHand ?? row.quantity),
  reserved: num(row.quantityAllocated ?? row.reserved),
  available:
    num(row.quantityOnHand ?? row.quantity) - num(row.quantityAllocated ?? row.reserved),
  expiryDate: row.expiryDate ? iso(row.expiryDate) : null,
  // Product không có reorderPoint/unitPrice trong schema; để 0.
  reorderPoint: num(row.product?.reorderPoint),
  priceVnd: num(row.product?.unitPrice),
  updatedAt: iso(row.updatedAt, iso(row.createdAt)),
});

/** AI phía khách không có endpoint thật; trả null/rỗng thay vì bịa. */
const aiFeatures = {
  predictETA: () => null,
  deliverySuggestions: () => [],
  anomalyForecast: () => [],
  profileInsights: () => [],
  chatReply: () => [],
  feedback: () => null,
};


/**
 * core-api nhận orderId + items (productId/quantity), không nhận
 * orderTrackingCode. Tra đơn trong tenant scope rồi map sang body thật.
 * Đặt ngoài object literal để không tự tham chiếu `repo` (TS7022).
 */
const createReturn = async (request: RequestFn, input: NewReturnInput) => {
  const order = await request('GET', `/orders/track/${encodeURIComponent(input.orderTrackingCode)}`);
  if (!order?.id) {
    throw new Error(`Không tìm thấy đơn ${input.orderTrackingCode}.`);
  }
  const items = pageOf(order.items)
    .map((item: any) => ({ productId: item.productId, quantity: num(item.quantity) }))
    .filter((item: any) => item.productId && item.quantity > 0);
  if (items.length === 0) {
    throw new Error('Đơn chưa có hàng hoá để tạo yêu cầu trả.');
  }
  return toCustomerReturn(
    await request('POST', `/client/returns`, {
      orderId: order.id,
      reasonNote: input.reason,
      items,
    }),
  );
};

export function createRestRepository(request: RequestFn): MockRepository {
  const client = '/client';

  const fetchOrders = async (): Promise<CustomerOrder[]> =>
    pageOf(await request('GET', `${client}/orders`, undefined, listQuery)).map(toCustomerOrder);

  /** Đọc hồ sơ khách từ IAM; trả mảng để khớp `Collection.list`. */
  const fetchProfiles = async (): Promise<CustomerProfile[]> => {
    const profile = await request('GET', `${client}/auth/profile`);
    if (!profile) return [];
    return [
      {
        id: profile.id,
        company: profile.company ?? '',
        contactName: profile.fullName ?? '',
        email: profile.email ?? '',
        phone: profile.phone ?? '',
        address: profile.address ?? '',
        province: profile.province ?? '',
        district: profile.district ?? '',
        taxCode: profile.taxCode ?? '',
        role: 'CLIENT',
      },
    ];
  };

  /** UpdateProfileDto chỉ nhận fullName/phone; trường khác chưa có cột. */
  const saveProfile = async (patch: Partial<CustomerProfile>): Promise<CustomerProfile> => {
    await request('PATCH', `${client}/auth/profile`, {
      ...(patch.contactName ? { fullName: patch.contactName } : {}),
      ...(patch.phone ? { phone: patch.phone } : {}),
    });
    const rows = await fetchProfiles();
    return rows[0];
  };

  const repo = {
    orders: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = await fetchOrders();
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => toCustomerOrder(await request('GET', `${client}/orders/${id}`)),
      create: async (input: any) =>
        toCustomerOrder(
          await request('POST', `${client}/orders`, {
            recipientName: input.recipientName,
            recipientPhone: input.recipientPhone,
            recipientAddress: input.recipientAddress,
            clientOrderRef: input.clientOrderRef,
            // DTO của core-api nhận items (productId, quantity).
            items: input.items ?? [],
            codAmount: input.codAmount,
            shippingFee: input.shippingFee,
          }),
        ),
      update: async (id: string, patch: any) =>
        toCustomerOrder(
          await request('PATCH', `${client}/orders/${id}`, {
            recipientName: patch?.recipientName,
            recipientPhone: patch?.recipientPhone,
            recipientAddress: patch?.recipientAddress,
            notes: patch?.note,
          }),
        ),
      remove: async () => notExposed('Xoá đơn', 'khách hàng không có quyền xoá đơn'),

      createOrder: async (input: any) =>
        toCustomerOrder(
          await request('POST', `${client}/orders`, {
            recipientName: input.recipientName,
            recipientPhone: input.recipientPhone,
            recipientAddress: input.recipientAddress,
            clientOrderRef: input.clientOrderRef,
            items: input.items ?? [],
            codAmount: input.codAmount,
            shippingFee: input.shippingFee,
          }),
        ),
      cancelOrder: async (id: string) => {
        // Khách huỷ bằng cách đổi trạng thái; không có endpoint /cancel riêng.
        await request('PATCH', `${client}/orders/${id}`, { status: 'CANCELLED' });
      },
      /**
       * Public tracking: `/orders/track/:code` nằm trong tenant scope nên cần
       * JWT (portal khách đã đăng nhập). Route `/track/:code` công khai đã che
       * SĐT và không trả items, nên dùng route này cho trang chi tiết.
       */
      byTrackingCode: async (code: string) =>
        toCustomerOrder(await request('GET', `/orders/track/${encodeURIComponent(code)}`)),
      // Dữ liệu phụ của trang tra cứu: thiếu thì trả null để trang vẫn hiện
      // thông tin đơn, không làm hỏng cả trang chỉ vì endpoint chưa có.
      live: async () => null,
      sla: async () => null,
      summary: async (): Promise<CustomerDashboardSummary> => {
        const rows = await fetchOrders();
        const startOfDay = new Date();
        startOfDay.setHours(0, 0, 0, 0);
        const isToday = (value: string) => new Date(value).getTime() >= startOfDay.getTime();
        const delivered = rows.filter((row) => row.status === 'DELIVERED');
        const deliveredOnTime = delivered.filter(
          (row) =>
            !row.scheduledDeliverAt ||
            new Date(row.updatedAt).getTime() <= new Date(row.scheduledDeliverAt).getTime(),
        );

        return {
          ordersToday: rows.filter((row) => isToday(row.createdAt)).length,
          inTransit: rows.filter((row) =>
            ['IN_TRANSIT', 'OUT_FOR_DELIVERY'].includes(row.status),
          ).length,
          onTimeRate:
            delivered.length === 0
              ? 0
              : Number(((deliveredOnTime.length / delivered.length) * 100).toFixed(1)),
          outstandingAmount: rows
            .filter((row) => !['DELIVERED', 'CANCELLED', 'RETURNED'].includes(row.status))
            .reduce((total, row) => total + num(row.shippingFee), 0),
          deliveredToday: delivered.filter((row) => isToday(row.updatedAt)).length,
          // Không có endpoint đếm RMA/tồn riêng cho khách; trả 0 thay vì đoán.
          openReturns: 0,
          lowStockCount: 0,
          recentOrders: rows.slice(0, 5),
        };
      },
    },
    invoices: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(
          await request('GET', `${client}/invoices`, undefined, listQuery),
        ).map(toCustomerInvoice);
        return filter ? rows.filter(filter) : rows;
      },
      get: async () => notExposed('Chi tiết hoá đơn', 'chưa có GET /client/invoices/:id'),
      create: async () => notExposed('Tạo hoá đơn', 'khách hàng không tạo hoá đơn'),
      update: async () => notExposed('Sửa hoá đơn', 'khách hàng không sửa hoá đơn'),
      remove: async () => notExposed('Xoá hoá đơn', 'khách hàng không xoá hoá đơn'),
      recordPayment: async (id: string) => {
        const result = await request('POST', `${client}/invoices/${id}/pay`);
        // Controller trả `{ ok, payment }`; hoá đơn đã chuyển PAID nên đọc lại
        // để portal hiển thị trạng thái thật thay vì tự đoán.
        const rows = pageOf(await request('GET', `${client}/invoices`, undefined, listQuery));
        const found = rows.map(toCustomerInvoice).find((row) => row.id === id);
        return found ?? toCustomerInvoice({ id, status: 'PAID', ...result });
      },
    },
    returns: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(
          await request('GET', `${client}/returns`, undefined, listQuery),
        ).map(toCustomerReturn);
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => toCustomerReturn(await request('GET', `${client}/returns/${id}`)),
      create: async (input: any) => createReturn(request, input),
      update: async () => notExposed('Sửa yêu cầu trả', 'chưa có PATCH /client/returns/:id'),
      remove: async () => notExposed('Xoá yêu cầu trả', 'chưa có DELETE /client/returns/:id'),
      requestReturn: async (input: any) => createReturn(request, input),
    },
    webhooks: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(
          await request('GET', `${client}/webhooks`, undefined, listQuery),
        ).map(toWebhookEndpoint);
        return filter ? rows.filter(filter) : rows;
      },
      get: async () => notExposed('Chi tiết webhook', 'chưa có GET /client/webhooks/:id'),
      create: async (input: any) =>
        toWebhookEndpoint(
          await request('POST', `${client}/webhooks`, {
            url: input.url,
            // WebhookCreateDto yêu cầu mảng event không rỗng.
            events: Array.isArray(input.events) && input.events.length > 0
              ? input.events
              : ['ALL_EVENTS'],
          }),
        ),
      update: async () => notExposed('Sửa webhook', 'chưa có PATCH /client/webhooks/:id'),
      remove: async (id: string) => request('DELETE', `${client}/webhooks/${id}`),
      toggleWebhook: async () =>
        notExposed('Bật/tắt webhook', 'chưa có PATCH /client/webhooks/:id/status'),
    },
    stock: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(
          await request('GET', `${client}/inventory`, undefined, listQuery),
        ).map(toStockItem);
        return filter ? rows.filter(filter) : rows;
      },
      get: async () => notExposed('Chi tiết tồn kho', 'chưa có GET /client/inventory/:id'),
      create: async () => {
        throw new Error('Khách hàng không được tạo bản ghi tồn kho.');
      },
      update: async () => {
        throw new Error('Khách hàng không được sửa bản ghi tồn kho.');
      },
      remove: async () => {
        throw new Error('Khách hàng không được xoá bản ghi tồn kho.');
      },
    },
    profiles: {
      // Hồ sơ khách nằm ở /client/auth/profile (IAM), không phải /client/profile.
      list: fetchProfiles,
      get: async () => {
        const rows = await fetchProfiles();
        return rows[0] ?? null;
      },
      create: async () => notExposed('Tạo hồ sơ', 'hồ sơ do backend tạo khi đăng ký'),
      update: async (_id: string, patch: Partial<CustomerProfile>) => saveProfile(patch),
      remove: async () => notExposed('Xoá hồ sơ', 'chưa có endpoint'),
      saveProfile,
    },
    aiFeature: aiFeatures,
    controls: async (input) => {
      if (input.reset || typeof input.failureRate === 'number' || input.latency) {
        throw new Error('Điều khiển demo chỉ khả dụng ở chế độ mock.');
      }
      return { latencyMs: [0, 0] as [number, number], failureRate: 0 };
    },
    reset: async () => {
      throw new Error('reset() chỉ khả dụng ở chế độ mock.');
    },
  };

  return repo as unknown as MockRepository;
}
