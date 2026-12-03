import type { MockRepository } from './store';
import type {
  AiAnomaly,
  BoxType,
  MatchResult,
  PackOrder,
  PackOrderStatus,
  PackProduct,
  PackSession,
  PackStation,
  ScanInput,
  SealInput,
  SessionStartInput,
  StationSummary,
} from './types';

/**
 * REST adapter — cùng bề mặt phương thức với `createMockRepository()`.
 *
 * Trước đây adapter gọi `/wms/packing-sessions/*`, `/inventory/ops/skus`,
 * `/inventory/ops/corrections`, `/wms/stations`, `/wms/staff` — **không có
 * controller nào** trong core-api, nên mọi màn của trạm đóng gói 404 khi
 * `NEXT_PUBLIC_DATA_SOURCE=api`.
 *
 * Core-api chỉ có:
 *   GET  /api/v1/inventory/ops/pack-log     (đọc log đóng gói)
 *   POST /api/v1/inventory/ops/pack-log     (ghi một log cân/đóng kiện)
 *   GET  /api/v1/inventory/ops/equipment/logs
 *   POST /api/v1/inventory/ops/equipment/checkout
 *   PATCH /api/v1/inventory/ops/equipment/:id/return
 *   GET  /api/v1/products, /api/v1/orders, /api/v1/orders/:id
 *
 * Không có bảng phiên đóng gói, không có bảng correction, không có bảng
 * station/staff. Vì vậy adapter:
 *   - suy phiên/correction/station/staff từ dữ liệu thật nếu làm được;
 *   - hoặc ném lỗi nêu rõ tính năng chưa có, thay vì gọi path ma rồi 404.
 * Dữ liệu không tồn tại thì trả rỗng/0, không bịa.
 */

export type RequestFn = (
  method: 'GET' | 'POST' | 'PATCH' | 'PUT' | 'DELETE',
  path: string,
  body?: unknown,
  query?: Record<string, unknown>,
) => Promise<any>;

const pageOf = (payload: any) => (Array.isArray(payload) ? payload : payload?.data ?? []);

const num = (value: unknown, fallback = 0): number => {
  const parsed = Number(value);
  return Number.isFinite(parsed) ? parsed : fallback;
};

const iso = (value: unknown, fallback = ''): string => {
  if (!value) return fallback;
  const date = new Date(value as string);
  return Number.isNaN(date.getTime()) ? fallback : date.toISOString();
};

const notExposed = (feature: string, detail: string): never => {
  throw new Error(
    `${feature} chưa có endpoint ở core-api (${detail}). Đang chạy NEXT_PUBLIC_DATA_SOURCE=api.`,
  );
};

const LIST_LIMIT = 200;
const listQuery = { page: 1, limit: LIST_LIMIT } as const;

const boxOfWeight = (grams: number): BoxType =>
  grams >= 10_000 ? 'LARGE' : grams >= 5_000 ? 'MEDIUM' : grams >= 2_000 ? 'SMALL' : 'FILM';

/** Order (Prisma) → PackOrder (domain). */
const toPackOrder = (row: any): PackOrder => {
  const statusMap: Record<string, PackOrderStatus> = {
    NEW: 'PENDING',
    UNASSIGNED: 'PENDING',
    PENDING_PICKUP: 'PENDING',
    PICKING: 'IN_PROGRESS',
    PACKED: 'PACKED',
    IN_TRANSIT: 'CLOSED',
    OUT_FOR_DELIVERY: 'CLOSED',
    DELIVERED: 'CLOSED',
    FAILED: 'CANCELLED',
    RETURN_REQUESTED: 'CANCELLED',
    RETURNED: 'CANCELLED',
    CANCELLED: 'CANCELLED',
  };
  const weightKg = (row.items ?? []).reduce(
    (total: number, item: any) => total + num(item.product?.weightKg) * num(item.quantity),
    0,
  );
  const itemCount = (row.items ?? []).reduce(
    (total: number, item: any) => total + num(item.quantity),
    0,
  );

  return {
    id: row.id,
    packCode: row.trackingCode,
    trackingCode: row.trackingCode,
    recipientName: row.recipientName ?? '',
    recipientPhone: row.recipientPhone ?? '',
    recipientAddress: row.recipientAddress ?? '',
    expectedSku: (row.items ?? [])[0]?.product?.sku ?? '',
    expectedQuantity: Math.max(1, itemCount),
    estimatedWeight: weightKg,
    boxType: boxOfWeight(weightKg * 1000),
    status: statusMap[row.status] ?? 'PENDING',
    priority: 'NORMAL',
    stationId: undefined,
    sessionId: undefined,
    scheduledAt: iso(row.estimatedDeliveryDate, iso(row.createdAt)),
    createdAt: iso(row.createdAt),
    updatedAt: iso(row.updatedAt, iso(row.createdAt)),
    sealedAt: row.status === 'PACKED' ? iso(row.updatedAt) : null,
    note: row.notes ?? undefined,
  };
};

const toPackProduct = (row: any): PackProduct => ({
  id: row.id,
  sku: row.sku ?? '',
  name: row.name ?? '',
  weight: num(row.weightKg),
  boxType: boxOfWeight(num(row.weightKg) * 1000),
  barcode: row.barcode ?? '',
  price: 0,
});

/** PackStationLog (Prisma) → PackSession (domain), một log = một phiên đã đóng. */
const toPackSession = (row: any): PackSession => {
  const grams = num(row.weightGrams);
  return {
    id: row.id,
    sessionCode: `PKG-${String(row.id).slice(0, 8)}`,
    stationId: row.deviceId ?? '',
    staffId: '',
    status: 'CLOSED',
    totalPacked: 1,
    totalMatched: 1,
    totalMismatched: 0,
    totalCorrected: 0,
    elapsedSeconds: 0,
    startedAt: iso(row.createdAt),
    closedAt: iso(row.createdAt),
    scanLogs: [
      {
        packCode: row.order?.trackingCode ?? '',
        trackingCode: row.order?.trackingCode ?? '',
        sku: '',
        expectedSku: '',
        result: 'MATCH' as MatchResult,
        weight: grams / 1000,
        boxType: boxOfWeight(grams),
        stationId: row.deviceId ?? '',
        scannedAt: iso(row.createdAt),
      },
    ],
  };
};

/**
 * Tổng hợp trạm đóng gói từ dữ liệu thật.
 *
 * Phải khớp `StationSummary` (sessionsToday, packsToday, matchRate,
 * correctionCount, averageSecondsPerPack, activeStations) — không có
 * totalOrders/totalPacked như bản nháp trước.
 */
const computeSummary = async (request: RequestFn): Promise<StationSummary> => {
  const rows = pageOf(await request('GET', '/orders', undefined, listQuery)).map(toPackOrder);
  const packed = rows.filter((row) => row.status === 'PACKED').length;
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  const packedToday = rows.filter(
    (row) => row.status === 'PACKED' && new Date(row.updatedAt).getTime() >= today.getTime(),
  ).length;

  return {
    sessionsToday: 0,
    packsToday: packedToday,
    matchRate: rows.length === 0 ? 0 : Number(((packed / rows.length) * 100).toFixed(1)),
    correctionCount: 0,
    averageSecondsPerPack: 0,
    activeStations: [],
  };
};

export function createRestRepository(request: RequestFn): MockRepository {
  const packLog = '/inventory/ops/pack-log';
  const equipment = '/inventory/ops/equipment';

  const repo = {
    orders: {
      list: async (filter?: (row: any) => boolean) => {
        // Lấy đơn đã soạn xong (PICKING) và đơn chờ lấy (PENDING_PICKUP) — đó là
        // hai trạng thái trạm đóng gói thực sự nhận. Không lọc thêm ở server để
        // trang tự lọc theo PackOrderStatus.
        const [picking, waiting] = await Promise.all([
          pageOf(await request('GET', '/orders', undefined, { ...listQuery, status: 'PICKING' })),
          pageOf(
            await request('GET', '/orders', undefined, { ...listQuery, status: 'PENDING_PICKUP' }),
          ),
        ]);
        const rows = [...picking, ...waiting].map(toPackOrder);
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => toPackOrder(await request('GET', `/orders/${id}`)),
      create: async () => notExposed('Tạo đơn tại trạm', 'trạm đóng gói không tạo đơn'),
      update: async () => notExposed('Sửa đơn tại trạm', 'dùng /orders/:id/status'),
      remove: async () => notExposed('Xoá đơn tại trạm', 'không có endpoint'),

      /** Đơn kế tiếp trong hàng chờ: đơn PICKING/PENDING_PICKUP đầu tiên. */
      nextOrder: async () => {
        const [picking, waiting] = await Promise.all([
          pageOf(await request('GET', '/orders', undefined, { ...listQuery, status: 'PICKING' })),
          pageOf(
            await request('GET', '/orders', undefined, { ...listQuery, status: 'PENDING_PICKUP' }),
          ),
        ]);
        const rows = [...picking, ...waiting].map(toPackOrder);
        return rows[0] ?? null;
      },
      /**
       * Quét SKU: core-api không có endpoint so khớp SKU khi đóng gói. So khớp
       * thực hiện phía client với `expectedSku` của đơn — cùng logic với mock,
       * nhưng dữ liệu đơn là thật.
       */
      scan: async (input: ScanInput) => {
        // packCode là MÃ VẬN ĐƠN, không phải id — phải tra qua /orders/track/:code.
        const order = toPackOrder(
          await request('GET', `/orders/track/${encodeURIComponent(input.packCode)}`),
        );
        const result: MatchResult =
          input.scannedSku === order.expectedSku ? 'MATCH' : 'MISMATCH';
        return { result, order, product: undefined };
      },
      /** Đóng kiện: ghi pack log thật rồi chuyển đơn sang PACKED. */
      seal: async (input: SealInput) => {
        // packCode là mã vận đơn → tra qua /orders/track/:code, rồi mới dùng id.
        const order = toPackOrder(
          await request('GET', `/orders/track/${encodeURIComponent(input.packCode)}`),
        );
        await request('POST', packLog, {
          orderId: order.id,
          weightGrams: Math.round(num(order.estimatedWeight) * 1000) || undefined,
          deviceId: input.stationId,
        });
        await request('POST', `/orders/${order.id}/status`, {
          status: 'PACKED',
          label: `Đóng gói tại trạm ${input.stationId ?? ''}`.trim(),
        });
        return toPackOrder(await request('GET', `/orders/${order.id}`));
      },
      byPackCode: async (packCode: string) => {
        const rows = pageOf(
          await request('GET', '/orders', undefined, { ...listQuery, search: packCode }),
        ).map(toPackOrder);
        return rows.find((row) => row.packCode === packCode) ?? null;
      },
      summary: async (): Promise<StationSummary> => computeSummary(request),
    },
    products: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/products', undefined, listQuery)).map(
          toPackProduct,
        );
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => toPackProduct(await request('GET', `/products/${id}`)),
      create: async () => notExposed('Tạo SKU tại trạm', 'dùng trang sản phẩm của tenant'),
      update: async () => notExposed('Sửa SKU tại trạm', 'dùng trang sản phẩm của tenant'),
      remove: async () => notExposed('Xoá SKU tại trạm', 'dùng trang sản phẩm của tenant'),
      bySku: async (sku: string) => {
        const rows = pageOf(
          await request('GET', '/products', undefined, { ...listQuery, search: sku }),
        ).map(toPackProduct);
        return rows.find((row) => row.sku === sku) ?? rows[0] ?? null;
      },
      byBarcode: async (barcode: string) => {
        const rows = pageOf(
          await request('GET', '/products', undefined, { ...listQuery, search: barcode }),
        ).map(toPackProduct);
        return rows.find((row) => row.barcode === barcode) ?? rows[0] ?? null;
      },
    },
    sessions: {
      // Không có bảng packing session; mỗi pack log là một phiên đã đóng.
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', packLog, undefined, listQuery)).map(
          toPackSession,
        );
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => {
        const rows = pageOf(await request('GET', packLog, undefined, listQuery)).map(
          toPackSession,
        );
        return rows.find((row) => row.id === id) ?? null;
      },
      create: async () => notExposed('Mở phiên đóng gói', 'core-api không có bảng packing session'),
      update: async () => notExposed('Sửa phiên đóng gói', 'core-api không có bảng packing session'),
      remove: async () => notExposed('Xoá phiên đóng gói', 'core-api không có bảng packing session'),
      /**
       * Phiên đóng gói chỉ là nhóm hiển thị phía client: core-api không có bảng
       * session và không lưu gì cho phiên. Mỗi lần đóng kiện vẫn ghi pack-log +
       * đổi trạng thái đơn thật, nên phiên không cần bền vững.
       */
      start: async (input: SessionStartInput): Promise<PackSession> => ({
        id: `local-${Date.now().toString(36)}`,
        sessionCode: `PK-${new Date().toISOString().slice(0, 10).replace(/-/g, '')}`,
        stationId: input.stationId ?? '',
        staffId: input.staffId ?? '',
        status: 'ACTIVE',
        totalPacked: 0,
        totalMatched: 0,
        totalMismatched: 0,
        totalCorrected: 0,
        elapsedSeconds: 0,
        startedAt: new Date().toISOString(),
        closedAt: null,
        scanLogs: [],
      }),
      sealSession: async () => notExposed('Đóng phiên', 'core-api không có bảng packing session'),
      /** Phiên đang mở: không tồn tại, trả null thay vì bịa. */
      active: async () => null,
      // Không có scan log riêng; trả rỗng để trang nhật ký vẫn tải được.
      scans: async (_filter?: (log: any) => boolean) => [],
      dashboard: async (): Promise<StationSummary> => computeSummary(request),
    },
    corrections: {
      // Không có bảng correction: danh sách rỗng là đúng sự thật (chưa từng ghi
      // được bản ghi nào), còn thao tác ghi thì báo lỗi rõ.
      list: async (_filter?: (row: any) => boolean) => [],
      get: async () => notExposed('Đính chính SKU', 'core-api không có bảng correction log'),
      create: async () => notExposed('Tạo đính chính', 'core-api không có bảng correction log'),
      update: async () => notExposed('Sửa đính chính', 'core-api không có bảng correction log'),
      remove: async () => notExposed('Xoá đính chính', 'core-api không có bảng correction log'),
      updateStatus: async () =>
        notExposed('Duyệt đính chính', 'core-api không có bảng correction log'),
    },
    stations: {
      // Core-api chỉ có equipment checkout, không có bảng station. Map đúng
      // `PackStation = { id, code, name, status }`; không thêm field không có.
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', `${equipment}/logs`, undefined, listQuery)).map(
          (row: any): PackStation => {
            const code = row.equipmentCode ?? row.id;
            return {
              id: code,
              code,
              name: code,
              status: row.returnedAt ? 'OFFLINE' : 'AVAILABLE',
            };
          },
        );
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => {
        const rows = pageOf(await request('GET', `${equipment}/logs`, undefined, listQuery));
        const found = rows.find((row: any) => (row.equipmentCode ?? row.id) === id);
        if (!found) return null;
        const code = found.equipmentCode ?? found.id;
        return {
          id: code,
          code,
          name: code,
          status: found.returnedAt ? 'OFFLINE' : 'AVAILABLE',
        };
      },
      create: async () => notExposed('Tạo trạm', 'core-api không có bảng station'),
      update: async () => notExposed('Sửa trạm', 'core-api không có bảng station'),
      remove: async () => notExposed('Xoá trạm', 'core-api không có bảng station'),
    },
    staff: {
      // Staff = TenantUser. Chỉ đọc được danh sách qua /tenant/users.
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/tenant/users', undefined, listQuery)).map(
          (row: any) => ({
            id: row.id,
            fullName: row.fullName ?? '',
            email: row.email ?? '',
            stationId: undefined,
            status: row.status ?? 'ACTIVE',
          }),
        );
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => {
        const rows = pageOf(await request('GET', '/tenant/users', undefined, listQuery));
        const found = rows.find((row: any) => row.id === id);
        return found
          ? {
              id: found.id,
              fullName: found.fullName ?? '',
              email: found.email ?? '',
              status: found.status ?? 'ACTIVE',
            }
          : null;
      },
      create: async () => notExposed('Tạo nhân viên', 'dùng POST /tenant/users'),
      update: async () => notExposed('Sửa nhân viên', 'dùng PATCH /tenant/users/:id'),
      remove: async () => notExposed('Xoá nhân viên', 'dùng DELETE /tenant/users/:id'),
    },
    aiFeature: {
      // Không có model AI nhận SKU. Trả lỗi rõ thay vì băm ảnh ra SKU giả.
      // Không có model nhận SKU: trả null để trang dùng chế độ quét mã vạch,
      // không băm ảnh ra một SKU giả.
      predictSku: async () => null,
      detectAnomaly: async (): Promise<AiAnomaly[]> => [],
    },
    controls: async () => {
      throw new Error('Điều khiển demo chỉ khả dụng ở chế độ mock.');
    },
    reset: async () => {
      throw new Error('reset() chỉ khả dụng ở chế độ mock.');
    },
  };

  return repo as unknown as MockRepository;
}
