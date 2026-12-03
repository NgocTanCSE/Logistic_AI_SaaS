import type { MockRepository } from './store';
import type { ApiKey, Geofence, OrderRoute, OrderStatus, PackSession, ReportParams, WebhookEndpoint } from './types';
import {
  toOrder,
  toProduct,
  toWarehouse,
  toBin,
  toInventoryItem,
  toMovement,
  toWave,
  toPickTask,
  toCycleCount,
  toEquipment,
  toPackSession,
  toTrip,
  toDriver,
  toVehicle,
  toSosAlert,
  toReturnRequest,
  toRemittance,
  toExpense,
  toInvoice,
  toDashboard,
  toNotification,
  toUserAccount,
} from './mappers';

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

/**
 * Portal phân trang ở client (12–15 dòng/trang). Adapter phải lấy đủ dữ liệu,
 * nếu không trang 2 trở đi sẽ trống dù DB còn bản ghi. 200 là mức tối đa mà
 * các controller list của core-api chấp nhận.
 */
const LIST_LIMIT = 200;
const listQuery = { page: 1, limit: LIST_LIMIT } as const;

/** Error for a method core-api does not expose yet. */
const notExposed = (feature: string, detail: string): never => {
  throw new Error(
    `${feature} chưa có endpoint ở core-api (${detail}). Đang chạy NEXT_PUBLIC_DATA_SOURCE=api.`,
  );
};

export function createRestRepository(request: RequestFn): MockRepository {
  /**
   * Phiên đóng gói đang mở. Core-api không có bảng session nên nhóm này chỉ
   * sống trong bộ nhớ của tab hiện tại; đóng kiện vẫn ghi pack-log + PACKED.
   */
  const openSessions = new Map<string, any>();

  const repo = {
    orders: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/orders', undefined, listQuery)).map(toOrder);
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => toOrder(await request('GET', `/orders/${id}`)),
      create: async (input: any) =>
        toOrder(
          await request('POST', '/orders', {
            clientId: input.clientId,
            clientOrderRef: input.clientOrderRef,
            recipientName: input.customer?.name ?? input.recipientName,
            recipientPhone: input.customer?.phone ?? input.recipientPhone,
            recipientAddress: input.customer?.address ?? input.recipientAddress,
            codAmount: input.codAmount,
            shippingFee: input.shippingFee,
            items: input.items ?? [],
          }),
        ),
      update: async (id: string, patch: any) =>
        toOrder(
          await request('PATCH', `/orders/${id}`, {
            recipientName: patch?.customer?.name ?? patch?.recipientName,
            recipientPhone: patch?.customer?.phone ?? patch?.recipientPhone,
            recipientAddress: patch?.customer?.address ?? patch?.recipientAddress,
            codAmount: patch?.codAmount,
            shippingFee: patch?.shippingFee,
            notes: patch?.notes,
          }),
        ),
      remove: async () => notExposed('Xoá đơn hàng', 'chỉ có POST /orders/:id/cancel'),

      createOrder: async (input: any) =>
        toOrder(
          await request('POST', '/orders', {
            clientId: input.clientId,
            clientOrderRef: input.clientOrderRef,
            recipientName: input.customer?.name,
            recipientPhone: input.customer?.phone,
            recipientAddress: input.customer?.address,
            codAmount: input.codAmount,
            shippingFee: input.shippingFee,
            items: (input.items ?? []).map((item: any) => ({
              productId: item.productId,
              quantity: item.quantity,
            })),
          }),
        ),
      advanceStatus: async (id: string, status: OrderStatus, label: string) =>
        toOrder(await request('POST', `/orders/${id}/status`, { status, label })),
      assignTrip: (orderIds: string[], tripId: string) =>
        request('POST', '/orders/assign-trip', { orderIds, tripId }),
      byTrackingCode: async (code: string) =>
        toOrder(await request('GET', `/orders/track/${encodeURIComponent(code)}`)),
      partialShipment: async (orderId: string, note: string) => {
        const result = await request('POST', `/orders/${orderId}/partial`, { note });
        return {
          id: result.eventId ?? result.id,
          trackingCode: '',
          partialCode: '',
          reason: note,
          status: 'PARTIAL',
          quantities: [],
          createdAt: new Date().toISOString(),
          updatedAt: new Date().toISOString(),
          note,
        };
      },
      reschedule: async (orderId: string, promisedAt: string, reason: string) =>
        toOrder(await request('PATCH', `/orders/${orderId}/reschedule`, { promisedAt, reason })),
      live: async (trackingCode: string): Promise<OrderRoute> =>
        request('GET', `/orders/${encodeURIComponent(trackingCode)}/live`),
      sla: async (trackingCode: string) => request('GET', `/orders/${encodeURIComponent(trackingCode)}/sla`),
    },
    products: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/products', undefined, listQuery)).map(toProduct);
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => toProduct(await request('GET', `/products/${id}`)),
      create: (input: any) =>
        request('POST', '/products', {
          sku: input.sku,
          name: input.name,
          barcode: input.barcode || input.sku,
          weightKg: input.weightKg,
          volumeCbm: input.volumeCbm,
        }),
      update: (id: string, patch: any) =>
        request('PATCH', `/products/${id}`, {
          sku: patch?.sku,
          name: patch?.name,
          barcode: patch?.barcode,
          weightKg: patch?.weightKg,
          volumeCbm: patch?.volumeCbm,
          // Portal có công tắc "đang bán"; core-api lưu ý nghĩa đó ở `status`.
          ...(typeof patch?.active === 'boolean'
            ? { status: patch.active ? 'ACTIVE' : 'INACTIVE' }
            : {}),
        }),
      remove: (id: string) => request('DELETE', `/products/${id}`),
    },
    warehouses: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/warehouses', undefined, listQuery)).map(toWarehouse);
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => toWarehouse(await request('GET', `/warehouses/${id}`)),
      create: (input: unknown) => request('POST', '/warehouses', input),
      update: (id: string, patch: unknown) => request('PATCH', `/warehouses/${id}`, patch),
      remove: (id: string) => request('PATCH', `/warehouses/${id}/soft-delete`),
    },
    bins: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/bins', undefined, listQuery)).map(toBin);
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => toBin(await request('GET', `/bins/${id}`)),
      create: (input: unknown) => request('POST', '/bins', input),
      update: (id: string, patch: unknown) => request('PATCH', `/bins/${id}`, patch),
      remove: async () => notExposed('Xoá bin', 'chưa có DELETE /bins/:id'),
    },
    inventory: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/inventory', undefined, listQuery)).map(toInventoryItem);
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => toInventoryItem(await request('GET', `/inventory/${id}`)),
      create: async () => notExposed('Tạo tồn kho trực tiếp', 'dùng POST /inventory/receive'),
      update: async (id: string, patch: any) =>
        request('POST', '/inventory/adjust', {
          inventoryId: id,
          qtyChange: patch?.quantity ?? patch?.qtyChange,
          reason: patch?.reason ?? 'ADJUST',
        }),
      remove: async () => notExposed('Xoá tồn kho', 'chưa có DELETE /inventory/:id'),
      adjust: (input: any) =>
        request('POST', '/inventory/adjust', {
          inventoryId: input.inventoryId,
          sku: input.sku,
          qtyChange: input.quantity,
          reason: input.reason,
        }),
      receive: (input: any) =>
        request('POST', '/inventory/receive', {
          sku: input.sku,
          binBarcode: input.binCode,
          // Truyền warehouseCode sẽ bị ValidationPipe loại (không có trong DTO);
          // controller tự suy warehouseId từ binBarcode nên vẫn đúng.
          quantity: input.quantity,
          reason: input.reason ?? 'RECEIVE',
        }),
      putawaySuggestion: (sku: string, quantity: number) =>
        request('POST', '/inventory/putaway-suggestion', { sku, quantity }),
    },
    movements: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/inventory/ledger', undefined, listQuery)).map(toMovement);
        return filter ? rows.filter(filter) : rows;
      },
      get: async () => notExposed('Chi tiết bút toán kho', 'chưa có GET /inventory/ledger/:id'),
      create: async () => notExposed('Tạo bút toán kho', 'bút toán sinh từ nhập/điều chỉnh'),
      update: async () => notExposed('Sửa bút toán kho', 'bút toán là append-only'),
      remove: async () => notExposed('Xoá bút toán kho', 'bút toán là append-only'),
    },
    waves: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/waves', undefined, listQuery)).map(toWave);
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => toWave(await request('GET', `/waves/${id}`)),
      create: async () => notExposed('Tạo wave rỗng', 'dùng POST /waves/generate'),
      update: async () => notExposed('Sửa wave', 'chưa có PATCH /waves/:id'),
      remove: async () => notExposed('Xoá wave', 'chưa có DELETE /waves/:id'),
      allocate: (input: any) =>
        request('POST', '/waves/generate', {
          warehouseId: input.warehouseId,
          orderIds: input.orderIds ?? [],
          strategy: input.strategy,
        }),
    },
    pickTasks: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/tasks', undefined, listQuery)).map(toPickTask);
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => toPickTask(await request('GET', `/tasks/${id}`)),
      create: (input: unknown) => request('POST', '/tasks', input),
      update: async () => notExposed('Sửa tác vụ', 'dùng POST /tasks/:id/assign hoặc /complete'),
      remove: async () => notExposed('Xoá tác vụ', 'chưa có DELETE /tasks/:id'),
      confirm: (id: string, pickedQuantity: number) =>
        request('POST', `/tasks/${id}/complete`, { actualQty: pickedQuantity }),
    },
    cycleCounts: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/inventory/cycle-counts', undefined, listQuery)).map(toCycleCount);
        return filter ? rows.filter(filter) : rows;
      },
      get: async () => notExposed('Chi tiết phiếu kiểm kê', 'chưa có GET /inventory/cycle-counts/:id'),
      create: (input: unknown) => request('POST', '/inventory/cycle-counts', input),
      update: async () => notExposed('Sửa phiếu kiểm kê', 'dùng PATCH :id/status'),
      remove: async () => notExposed('Xoá phiếu kiểm kê', 'chưa có DELETE'),
      submit: (id: string) =>
        request('PATCH', `/inventory/cycle-counts/${id}/status`, { status: 'COUNTING' }),
      approve: (id: string) =>
        request('PATCH', `/inventory/cycle-counts/${id}/status`, { status: 'APPROVED' }),
    },
    equipment: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/inventory/ops/equipment/logs')).map(toEquipment);
        return filter ? rows.filter(filter) : rows;
      },
      get: async () => notExposed('Chi tiết thiết bị', 'chưa có endpoint'),
      create: (input: any) =>
        request('POST', '/inventory/ops/equipment/checkout', {
          warehouseId: input.warehouseId,
          equipmentCode: input.code ?? input.equipmentCode,
        }),
      update: (id: string) => request('PATCH', `/inventory/ops/equipment/${id}/return`),
      remove: async () => notExposed('Xoá thiết bị', 'chỉ có checkout/return'),
    },
    packSessions: {
      /**
       * `pack_station_logs` chỉ là log cân/đóng kiện; schema KHÔNG có bảng
       * packing session. Phiên đang mở là nhóm hiển thị phía client (giữ trong
       * bộ nhớ trang) — mọi thao tác ghi thật vẫn là pack-log + đổi trạng thái
       * đơn. Danh sách = phiên đang mở + log đã đóng từ server.
       */
      list: async (filter?: (row: any) => boolean) => {
        const rows = [
          ...Array.from(openSessions.values()),
          ...pageOf(await request('GET', '/inventory/ops/pack-log')).map(toPackSession),
        ];
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => {
        const local = openSessions.get(id);
        if (local) return local;
        const rows = pageOf(await request('GET', '/inventory/ops/pack-log')).map(toPackSession);
        return rows.find((row: any) => row.id === id) ?? null;
      },
      create: async (input: any): Promise<PackSession> => {
        const session: PackSession = {
          id: `local-${Date.now().toString(36)}`,
          code: input.code,
          orderTrackingCode: input.orderTrackingCode,
          station: input.station ?? '',
          operator: input.operator ?? '',
          expectedSku: input.expectedSku ?? '',
          scannedSku: null,
          match: input.match ?? 'MATCH',
          confidence: Number(input.confidence ?? 0),
          weightKg: Number(input.weightKg ?? 0),
          boxSize: input.boxSize ?? 'S',
          status: 'OPEN' as const,
          createdAt: new Date().toISOString(),
        };
        openSessions.set(session.id, session);
        return session;
      },
      update: async (id: string, patch: any) => {
        const session = openSessions.get(id);
        if (!session) {
          throw new Error('Chỉ huỷ được phiên đang mở trong phiên làm việc này.');
        }
        const next = { ...session, ...patch };
        if (next.status === 'VOID') openSessions.delete(id);
        else openSessions.set(id, next);
        return next;
      },
      remove: async () => notExposed('Xoá phiên đóng gói', 'chưa có endpoint'),
      seal: async (id: string, scannedSku: string) => {
        const session = openSessions.get(id);
        if (!session) {
          throw new Error('Không tìm thấy phiên đóng gói đang mở.');
        }
        // Tra đơn theo mã vận đơn (tenant scope) để lấy id thật.
        const order = await request(
          'GET',
          `/orders/track/${encodeURIComponent(session.orderTrackingCode)}`,
        );
        if (!order?.id) {
          throw new Error(`Không tìm thấy đơn ${session.orderTrackingCode}.`);
        }
        // Ghi pack log thật (cân/đóng kiện) trong bảng pack_station_logs.
        await request('POST', '/inventory/ops/pack-log', {
          orderId: order.id,
          weightGrams: Math.round(Number(session.weightKg) * 1000) || undefined,
          deviceId: session.station,
        });
        // Chuyển đơn sang PACKED — đây là trạng thái nghiệp vụ thật.
        await request('POST', `/orders/${order.id}/status`, {
          status: 'PACKED',
          label: `Đóng kiện tại trạm ${session.station}`.trim(),
        });
        const sealed = {
          ...session,
          scannedSku,
          match: scannedSku === session.expectedSku ? 'MATCH' : 'MISMATCH',
          status: 'SEALED' as const,
        };
        openSessions.delete(id);
        return sealed;
      },
    },
    trips: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/trips')).map((row: any) => toTrip(row));
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => {
        const trip = await request('GET', `/trips/${id}`);
        return toTrip(trip, trip?.driver);
      },
      create: async (input: any) =>
        toTrip(
          await request('POST', '/trips', {
            vehicleId: input.vehicleId,
            driverId: input.driverId,
            plannedRouteGeometry: input.plannedRouteGeometry,
          }),
        ),
      update: async (id: string, patch: any) => toTrip(await request('PATCH', `/trips/${id}`, patch)),
      remove: async (id: string) => request('POST', `/trips/${id}/cancel`),
      assign: async (input: any) =>
        toTrip(
          await request('POST', `/trips/${input.tripId}/assign`, {
            driverId: input.driverId,
            vehicleId: input.vehicleId,
          }),
        ),
      optimize: async (tripId: string) => {
        // core-api chỉ có endpoint tối ưu theo danh sách đơn, không phải theo
        // trip. Lấy order của các stop thuộc trip rồi gọi đúng endpoint đó.
        const trip = await request('GET', `/trips/${tripId}`);
        const orderIds = pageOf(trip?.stops)
          .map((stop: any) => stop?.orderId ?? stop?.order?.id)
          .filter(Boolean);
        if (orderIds.length === 0) {
          throw new Error(`Chuyến ${tripId} không có đơn nào để tối ưu.`);
        }
        return request('POST', '/logistics/routing/optimize-async', { orderIds });
      },
      start: async (tripId: string) => toTrip(await request('POST', `/trips/${tripId}/start`)),
      complete: async (tripId: string) => toTrip(await request('POST', `/trips/${tripId}/complete`)),
      submitPOD: (input: any) =>
        request('POST', `/driver-app/deliveries/${input.tripId}/complete`, {
          codCollected: input.codCollected ?? 0,
          podUrl: input.photo,
          syncVersion: input.syncVersion ?? 1,
        }),
      pod: async (tripId: string) => {
        const trip = await request('GET', `/trips/${tripId}`);
        const deliveries = pageOf(trip?.deliveries);
        return deliveries
          .filter((delivery: any) => delivery.podImageUrl || delivery.podSignatureUrl)
          .map((delivery: any) => ({
            id: delivery.id,
            tripId,
            tripCode: trip?.tripCode ?? '',
            driverId: delivery.driverId ?? '',
            driverName: trip?.driver?.user?.fullName ?? '',
            customerName: delivery.customerName ?? '',
            contactPhone: delivery.customerPhone ?? '',
            photo: delivery.podImageUrl ?? '',
            signature: delivery.podSignatureUrl ?? '',
            deliveredAt: iso(delivery.updatedAt ?? delivery.createdAt),
            recipient: delivery.customerName ?? '',
            createdAt: iso(delivery.createdAt),
          }));
      },
    },
    drivers: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/drivers', undefined, listQuery)).map(toDriver);
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => toDriver(await request('GET', `/drivers/${id}`)),
      create: (input: unknown) => request('POST', '/drivers', input),
      update: (id: string, patch: unknown) => request('PATCH', `/drivers/${id}`, patch),
      remove: async () => notExposed('Xoá tài xế', 'chưa có DELETE /drivers/:id'),
      ranking: (input?: { period?: string }) =>
        request('GET', '/logistics/drivers/ranking', undefined, input),
      tripLog: (input: { driverId: string }) =>
        request('GET', `/logistics/drivers/${input.driverId}/trip-log`, undefined, input),
    },
    vehicles: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/vehicles', undefined, listQuery)).map(toVehicle);
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => toVehicle(await request('GET', `/vehicles/${id}`)),
      create: (input: unknown) => request('POST', '/vehicles', input),
      update: (id: string, patch: unknown) => request('PATCH', `/vehicles/${id}`, patch),
      remove: (id: string) => request('DELETE', `/vehicles/${id}`),
      fuelLog: (input: unknown) => request('POST', '/vehicles/fuel', input),
      maintenanceLog: (input: unknown) => request('POST', '/vehicles/maintenance', input),
    },
    geofences: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/geofences')).map(
          (row: any): Geofence => ({
            id: row.id,
            name: row.name ?? '',
            kind: row.zoneType === 'RESTRICTED' ? 'RESTRICTED' : 'SAFE',
            centerLat: 0,
            centerLng: 0,
            radiusM: 0,
            province: '',
            active: Boolean(row.isActive),
            alerts24h: 0,
            note: row.polygon ? 'Vùng polygon (PostGIS)' : undefined,
          }),
        );
        return filter ? rows.filter(filter) : rows;
      },
      get: async () => notExposed('Chi tiết geofence', 'chưa có GET /geofences/:id'),
      create: (input: any) =>
        request('POST', '/geofences', {
          name: input.name,
          zoneType: input.kind === 'RESTRICTED' ? 'RESTRICTED' : 'SAFE',
          // core-api nhận polygon WKT (PostGIS). Portal chỉ có tâm + bán kính,
          // nên dựng hình vuông quanh tâm; không giả vờ đó là đa giác thật.
          polygonWkt: (() => {
            const lat = Number(input.centerLat) || 0
            const lng = Number(input.centerLng) || 0
            const d = Math.max(0.0005, (Number(input.radiusM) || 0) / 111_320)
            return `POLYGON((${lng - d} ${lat - d}, ${lng + d} ${lat - d}, ${lng + d} ${lat + d}, ${lng - d} ${lat + d}, ${lng - d} ${lat - d}))`
          })(),
        }),
      update: (id: string, patch: any) =>
        request('PATCH', `/geofences/${id}`, {
          name: patch?.name,
          zoneType: patch?.kind,
          isActive: patch?.active,
        }),
      remove: (id: string) => request('DELETE', `/geofences/${id}`),
    },
    sosAlerts: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/logistics/sos', undefined, listQuery)).map(toSosAlert);
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => toSosAlert(await request('GET', `/logistics/sos/${id}`)),
      create: async (input: any) => {
        if (!input?.driverId) {
          // Trang geofences tạo cảnh báo mô phỏng và không có tài xế thật; core-api
          // bắt buộc driverId nên phải nói rõ thay vì để server trả 400.
          throw new Error(
            'Tạo cảnh báo SOS cần driverId thật (POST /logistics/sos). Cảnh báo mô phỏng từ trang geofence chỉ chạy ở chế độ mock.',
          );
        }
        return toSosAlert(
          await request('POST', '/logistics/sos', {
            driverId: input.driverId,
            tripId: input.tripId,
            message: input.note ?? input.message,
          }),
        );
      },
      update: async () => notExposed('Sửa SOS', 'dùng acknowledge/resolve'),
      remove: async () => notExposed('Xoá SOS', 'chưa có DELETE'),
      acknowledge: async (id: string) =>
        toSosAlert(await request('POST', `/logistics/sos/${id}/acknowledge`)),
      resolve: async (id: string, note: string) =>
        toSosAlert(await request('POST', `/logistics/sos/${id}/resolve`, { note })),
    },
    returns: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/logistics/returns', undefined, listQuery)).map(toReturnRequest);
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => toReturnRequest(await request('GET', `/logistics/returns/${id}`)),
      create: async () => notExposed('Tạo yêu cầu trả', 'dùng POST /orders/:orderId/return-requests'),
      update: async () => notExposed('Sửa yêu cầu trả', 'dùng inspect/refund'),
      remove: async () => notExposed('Xoá yêu cầu trả', 'chưa có DELETE'),
      inspect: async (id: string, input: any) => {
        await request('POST', `/return-requests/${id}/inspect`, {
          condition: input?.inspection,
          damageNotes: input?.note,
        });
        return toReturnRequest(await request('GET', `/logistics/returns/${id}`));
      },
      refund: async (id: string, reason: string) => {
        const detail = await request('GET', `/logistics/returns/${id}`);
        const eligible = pageOf(detail?.items).reduce(
          (total: number, item: any) =>
            total + num(item.unitRefundAmount) * num(item.quantityApproved ?? item.quantityRequested),
          0,
        );
        if (eligible <= 0) {
          throw new Error('Yêu cầu trả chưa có số tiền được duyệt để hoàn.');
        }
        await request('POST', `/return-requests/${id}/refund`, { amount: eligible });
        return toReturnRequest(await request('GET', `/logistics/returns/${id}`));
      },
    },
    remittances: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/finance/cod', undefined, listQuery)).map(toRemittance);
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => toRemittance(await request('GET', `/finance/cod/${id}`)),
      create: async () => notExposed('Tạo quyết toán COD', 'chưa có POST /finance/cod'),
      update: async () => notExposed('Sửa quyết toán COD', 'dùng approve/reject'),
      remove: async () => notExposed('Xoá quyết toán COD', 'chưa có DELETE'),
      submit: async (id: string, submittedAmount: number) =>
        toRemittance(
          await request('PATCH', `/finance/cod/${id}/submit`, { submittedAmount }),
        ),
      reconcile: async (id: string, bankTransactionId: string) =>
        toRemittance(
          await request('PATCH', `/finance/cod/${id}/reconcile`, { bankTransactionId }),
        ),
    },
    bankTransactions: {
      // core-api không có bảng sao kê ngân hàng (chỉ POST /logistics/finance/
      // reconcile nhận file Excel). Trả rỗng để trang COD vẫn tải được; không
      // bịa giao dịch.
      list: async () => [],
      get: async () => null,
      create: async () => notExposed('Sao kê ngân hàng', 'chưa có endpoint'),
      update: async () => notExposed('Sao kê ngân hàng', 'chưa có endpoint'),
      remove: async () => notExposed('Sao kê ngân hàng', 'chưa có endpoint'),
    },
    expenses: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/logistics/finance/expenses')).map(toExpense);
        return filter ? rows.filter(filter) : rows;
      },
      get: async () => notExposed('Chi tiết chi phí', 'chưa có endpoint'),
      create: async () => notExposed('Tạo chi phí', 'tài xế ghi qua POST /driver-app/expenses'),
      update: async () => notExposed('Sửa chi phí', 'chưa có endpoint'),
      remove: async () => notExposed('Xoá chi phí', 'chưa có endpoint'),
      decide: async (id: string, decision: string, note?: string) =>
        toExpense(
          await request('PATCH', `/logistics/finance/expenses/${id}/decision`, { decision, note }),
        ),
    },
    clients: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/clients', undefined, listQuery)).map((row: any) => ({
          id: row.id,
          code: String(row.id).slice(0, 8),
          name: row.name ?? '',
          contactName: pageOf(row.users)[0]?.fullName ?? '',
          email: pageOf(row.users)[0]?.email ?? '',
          phone: pageOf(row.users)[0]?.phone ?? '',
          address: '',
          status: row.status === 'PAUSED' || row.status === 'CHURNED' ? row.status : 'ACTIVE',
          creditLimit: num(row.creditLimit),
          ordersThisMonth: num(row.ordersThisMonth),
          codOutstanding: num(row.codOutstanding),
          monthlyVolume: num(row.monthlyVolume),
          apiKeyCount: pageOf(row.apiKeys).length,
          joinedAt: iso(row.createdAt),
        }));
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => {
        const rows = pageOf(await request('GET', '/clients', undefined, listQuery));
        return rows.find((row: any) => row.id === id) ?? null;
      },
      create: (input: unknown) => request('POST', '/clients', input),
      update: async () => notExposed('Sửa khách hàng', 'chưa có PATCH /clients/:id'),
      remove: async () => notExposed('Xoá khách hàng', 'chưa có DELETE /clients/:id'),
      credit: async () => notExposed('Tăng hạn mức', 'chưa có PATCH /clients/:id/credit'),
    },
    customers: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/clients', undefined, listQuery));
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => {
        const rows = pageOf(await request('GET', '/clients', undefined, listQuery));
        return rows.find((row: any) => row.id === id) ?? null;
      },
      stat: async () => notExposed('Thống kê khách hàng', 'chưa có model review/stat'),
      reviews: async () => notExposed('Đánh giá khách hàng', 'chưa có model review'),
    },
    orderPartials: {
      list: async () => notExposed('Đơn chia kèm', 'chưa có bảng order_partials'),
      get: async () => notExposed('Đơn chia kèm', 'chưa có bảng order_partials'),
      update: async () => notExposed('Đơn chia kèm', 'chưa có bảng order_partials'),
    },
    reports: {
      summary: async (params: ReportParams) =>
        request('GET', '/tenant/reports/summary', undefined, params),
      onTime: async (params: ReportParams) =>
        request('GET', '/tenant/reports/on-time', undefined, params),
      costs: async (params: ReportParams) =>
        request('GET', '/tenant/reports/costs', undefined, params),
      fleet: async (params: ReportParams) =>
        request('GET', '/tenant/reports/fleet', undefined, params),
    },
    invoices: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/tenant/billing/invoices')).map(toInvoice);
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => {
        const rows = pageOf(await request('GET', '/tenant/billing/invoices')).map(toInvoice);
        return rows.find((row: any) => row.id === id) ?? null;
      },
      create: async () => notExposed('Tạo hoá đơn', 'tenant chỉ đọc hoá đơn của mình'),
      update: async () => notExposed('Sửa hoá đơn', 'tenant chỉ đọc hoá đơn của mình'),
      remove: async () => notExposed('Xoá hoá đơn', 'tenant chỉ đọc hoá đơn của mình'),
      recordPayment: (id: string, amount: number) =>
        request('POST', '/tenant/billing/payments', { invoiceId: id, amount }),
    },
    aiInsights: {
      // core-api không có endpoint khuyến nghị AI. Trả mảng rỗng để trang vẫn
      // hiển thị được các biểu đồ tự tính từ đơn/chi phí thật, thay vì làm cả
      // trang lỗi. Không sinh khuyến nghị giả.
      list: async () => [],
      get: async () => null,
      create: async () => notExposed('Khuyến nghị AI', 'chưa có endpoint insights'),
      update: async () => notExposed('Khuyến nghị AI', 'chưa có endpoint insights'),
      remove: async () => notExposed('Khuyến nghị AI', 'chưa có endpoint insights'),
      decide: async () => notExposed('Duyệt khuyến nghị AI', 'chưa có endpoint insights'),
    },
    apiKeys: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/api-keys', undefined, listQuery)).map(
          (row: any): ApiKey => ({
            id: row.id,
            name: row.name ?? '',
            prefix: row.prefix ?? String(row.id).slice(0, 8),
            scopes: row.scopes ?? [],
            status: row.revokedAt ? 'REVOKED' : 'ACTIVE',
            createdAt: iso(row.createdAt),
            lastUsedAt: row.lastUsedAt ? iso(row.lastUsedAt) : null,
            createdBy: row.createdBy ?? '',
          }),
        );
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => {
        const rows = pageOf(await request('GET', '/api-keys', undefined, listQuery));
        return rows.find((row: any) => row.id === id) ?? null;
      },
      create: (input: any) => request('POST', '/api-keys', input),
      update: async () => notExposed('Sửa API key', 'chỉ có tạo và thu hồi'),
      remove: (id: string) => request('DELETE', `/api-keys/${id}`),
      issue: async (input: any) => {
        const created = await request('POST', '/api-keys', {
          name: input.name,
          scopes: input.scopes ?? [],
        });
        const secret: string = created?.key ?? created?.secret ?? '';
        const record: ApiKey = {
          // Backend trả kèm id thật (và secret đúng một lần) để thu hồi được ngay.
          id: created?.id ?? secret.slice(0, 8),
          name: input.name,
          prefix: secret.slice(0, 8),
          scopes: input.scopes ?? [],
          status: 'ACTIVE',
          createdAt: created?.createdAt ? iso(created.createdAt) : new Date().toISOString(),
          lastUsedAt: null,
          createdBy: '',
        };
        return { record, secret };
      },
      revoke: (id: string) => request('DELETE', `/api-keys/${id}`),
    },
    auditLogs: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/tenant/audit-logs', undefined, listQuery)).map((row: any) => ({
          id: row.id,
          at: iso(row.createdAt),
          actor: row.actorEmail ?? row.actorId ?? '',
          action: row.action ?? '',
          entity: row.resourceType ?? '',
          entityRef: row.resourceId ?? '',
          ip: row.ipAddress ?? '',
          result:
            row.resourceId === 'FAILED'
              ? 'ERROR'
              : row.action === 'DENIED'
                ? 'DENIED'
                : 'SUCCESS',
        }));
        return filter ? rows.filter(filter) : rows;
      },
      get: async () => notExposed('Chi tiết audit log', 'chưa có GET /tenant/audit-logs/:id'),
      create: async () => notExposed('Ghi audit log', 'audit do interceptor phía server ghi'),
      update: async () => notExposed('Sửa audit log', 'audit log là append-only'),
      remove: async () => notExposed('Xoá audit log', 'audit log là append-only'),
    },
    users: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/tenant/users', undefined, listQuery)).map(toUserAccount);
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => toUserAccount(await request('GET', `/tenant/users/${id}`)),
      create: (input: unknown) => request('POST', '/tenant/users', input),
      update: (id: string, patch: any) =>
        request('PATCH', `/tenant/users/${id}`, {
          fullName: patch?.name,
          status: patch?.status,
        }),
      remove: (id: string) => request('DELETE', `/tenant/users/${id}`),
      invite: async (input: any) => {
        const roles = pageOf(await request('GET', '/tenant/roles', undefined, listQuery));
        const role = roles.find((row: any) => row.name === input.role);
        if (!role) {
          throw new Error(`Vai trò ${input.role} không tồn tại trong tenant này.`);
        }
        // core-api tự sinh mật khẩu tạm khi client không gửi `password`, và trả
        // `temporaryPassword` đúng một lần.
        const created = await request('POST', '/tenant/users', {
          email: input.email,
          fullName: input.name,
          roleId: role.id,
          ...(input.password ? { password: input.password } : {}),
        });
        return toUserAccount(created);
      },
      setStatus: (id: string, status: string) =>
        request('PATCH', `/tenant/users/${id}`, { status }),
    },
    roles: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/tenant/roles', undefined, listQuery)).map((row: any) => ({
          id: row.id,
          key: row.name ?? '',
          name: row.name ?? '',
          description: row.description ?? '',
          permissions: pageOf(row.permissions).map((p: any) => `${p.resource}:${p.action}`),
          builtin: Boolean(row.isSystemDefault),
          memberCount: num(row._count?.users),
        }));
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => {
        const rows = pageOf(await request('GET', '/tenant/roles', undefined, listQuery));
        return rows.find((row: any) => row.id === id) ?? null;
      },
      create: (input: any) =>
        request('POST', '/tenant/roles', {
          name: input.name,
          permissions: (input.permissions ?? []).map((perm: string) => {
            const [resource, action] = perm.split(':');
            return { resource, action };
          }),
        }),
      update: (id: string, patch: any) =>
        request('PATCH', `/tenant/roles/${id}`, {
          name: patch?.name,
          permissions: patch?.permissions
            ? patch.permissions.map((perm: string) => {
                const [resource, action] = perm.split(':');
                return { resource, action };
              })
            : undefined,
        }),
      remove: (id: string) => request('DELETE', `/tenant/roles/${id}`),
    },
    webhooks: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/webhooks', undefined, listQuery)).map((row: any) => {
          let events: string[] = [];
          try {
            const parsed = JSON.parse(row.events ?? '[]');
            events = Array.isArray(parsed) ? parsed : [];
          } catch {
            events = [];
          }
          const raw = String(row.events ?? '').toUpperCase();
          const failing = raw.includes('FAIL') || raw.includes('ERROR');
          return {
            id: row.id,
            url: row.url ?? '',
            events,
            status: (failing
              ? 'FAILING'
              : row.isActive
                ? 'ACTIVE'
                : 'PAUSED') as WebhookEndpoint['status'],
            secretPrefix: row.secretToken ? `${String(row.secretToken).slice(0, 8)}…` : '',
            successRate: 0,
            lastDeliveryAt: null,
          };
        });
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => {
        const rows = pageOf(await request('GET', '/webhooks', undefined, listQuery));
        return rows.find((row: any) => row.id === id) ?? null;
      },
      create: async (input: any) => {
        // `POST /webhooks` bắt buộc clientId; trang tenant không có client để
        // chọn nên phải nói rõ thay vì để server trả lỗi khoá ngoại.
        if (!input?.clientId) {
          throw new Error(
            'Tạo webhook cần clientId (POST /webhooks). Chọn khách hàng B2B trước khi đăng ký webhook.',
          );
        }
        return request('POST', '/webhooks', {
          clientId: input.clientId,
          url: input.url,
          events: input.events ?? [],
        });
      },
      update: (id: string, patch: any) =>
        request('PATCH', `/webhooks/${id}`, {
          url: patch?.url,
          status: patch?.status,
        }),
      remove: (id: string) => request('DELETE', `/webhooks/${id}`),
      setStatus: (id: string, status: string) =>
        // Backend chỉ nhận ACTIVE|PAUSED; FAILING là trạng thái suy ra từ thống
        // kê gửi, không ghi được.
        request('PATCH', `/webhooks/${id}`, { status: status === 'FAILING' ? 'PAUSED' : status }),
    },
    notifications: {
      list: async (filter?: (row: any) => boolean) => {
        const rows = pageOf(await request('GET', '/notifications', undefined, listQuery)).map(toNotification);
        return filter ? rows.filter(filter) : rows;
      },
      get: async (id: string) => {
        const rows = pageOf(await request('GET', '/notifications', undefined, listQuery)).map(toNotification);
        return rows.find((row: any) => row.id === id) ?? null;
      },
      create: (input: unknown) => request('POST', '/notifications/send', input),
      update: async () => notExposed('Sửa thông báo', 'chỉ có đánh dấu đã đọc'),
      remove: async () => notExposed('Xoá thông báo', 'chưa có DELETE /notifications/:id'),
      markAllRead: () => request('PUT', '/notifications/read-all'),
      send: (input: unknown) => request('POST', '/notifications/send', input),
      events: async () =>
        notExposed(
          'Nhật ký gửi thông báo',
          'chưa có GET /notifications/events; Kafka consumer không phải HTTP',
        ),
    },
    settings: {
      get: () => request('GET', '/tenant/settings'),
      update: (patch: unknown) => request('PATCH', '/tenant/settings', patch),
    },
    dashboard: async () => toDashboard(await request('GET', '/tenant/dashboard/stats')),
    controls: async () => {
      throw new Error('Điều khiển demo chỉ khả dụng ở chế độ mock.');
    },
    reset: async () => {
      throw new Error('reset() chỉ khả dụng ở chế độ mock.');
    },
  };

  return repo as unknown as MockRepository;
}
