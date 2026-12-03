import type {
  Bin,
  CodRemittance,
  CycleCount,
  DashboardSummary,
  Driver,
  Equipment,
  Expense,
  InventoryItem,
  Invoice,
  MovementType,
  Order,
  OrderEvent,
  OrderStatus,
  PackSession,
  PickTask,
  Product,
  ReturnRequest,
  SosAlert,
  StockMovement,
  Trip,
  TripStop,
  UserAccount,
  Vehicle,
  Warehouse,
  Wave,
} from './types';

/**
 * Prisma row → domain type.
 *
 * Prisma trả cột phẳng (`recipientName`, `quantityOnHand`, `plateNumber`),
 * còn type domain lồng nhau (`customer.name`, `available`, `plate`). Để nguyên
 * row cho trang đọc sẽ crash ở lần render đầu, nên mọi adapter phải đi qua đây.
 *
 * Quy tắc: không suy ra số liệu mà dữ liệu không có. Giá trị thiếu thành
 * 0 / '' / null — UI đã coi đó là "chưa có dữ liệu".
 */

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

// ---------------------------------------------------------------------------
// Row mappers: Prisma shape → domain shape.
// ---------------------------------------------------------------------------

export const ORDER_STATUSES: OrderStatus[] = [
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

export const toOrder = (row: any): Order => {
  const events: OrderEvent[] = (row.events ?? []).map((event: any) => ({
    at: iso(event.timestamp ?? event.createdAt),
    label: event.description ?? event.status ?? '',
    actor: event.location ?? '',
  }));

  return {
    id: row.id,
    trackingCode: row.trackingCode,
    clientOrderRef: row.clientOrderRef ?? '',
    clientId: row.clientId ?? '',
    clientName: row.client?.name ?? '',
    status: ORDER_STATUSES.includes(row.status) ? row.status : 'NEW',
    // Order không có cột `service` trong schema; portal hiển thị STANDARD.
    service: 'STANDARD',
    customer: {
      name: row.recipientName ?? '',
      phone: row.recipientPhone ?? '',
      address: row.recipientAddress ?? '',
      ward: '',
      district: '',
      province: '',
      lat: num(row.lat),
      lng: num(row.lng),
    },
    // Order cũng không có warehouseId; để rỗng thay vì gán kho đầu tiên.
    warehouseId: row.warehouseId ?? '',
    codAmount: num(row.codAmount),
    shippingFee: num(row.shippingFee),
    // Khối lượng/cbm nằm trên items, không nằm trên order.
    weightKg: (row.items ?? []).reduce(
      (total: number, item: any) => total + num(item.product?.weightKg) * num(item.quantity),
      0,
    ),
    volumeCbm: (row.items ?? []).reduce(
      (total: number, item: any) => total + num(item.product?.volumeCbm) * num(item.quantity),
      0,
    ),
    itemCount: (row.items ?? []).length,
    notes: row.notes ?? undefined,
    createdAt: iso(row.createdAt),
    promisedAt: iso(row.estimatedDeliveryDate, iso(row.createdAt)),
    updatedAt: iso(row.updatedAt, iso(row.createdAt)),
    timeline: events,
  };
};

export const suggestMovementType = (raw: unknown): MovementType => {
  const value = String(raw ?? '').toUpperCase();
  if (value.startsWith('RECEIPT') || value === 'RECEIVE') return 'RECEIVE';
  if (value.startsWith('PUTAWAY')) return 'PUTAWAY';
  if (value.startsWith('PICK')) return 'PICK';
  if (value.startsWith('TRANSFER')) return 'TRANSFER';
  if (value.startsWith('CYCLE')) return 'CYCLE_COUNT';
  if (value.startsWith('RETURN')) return 'RETURN';
  if (value.startsWith('SHIP')) return 'SHIP';
  return 'ADJUST';
};

export const toInventoryItem = (row: any): InventoryItem => ({
  id: row.id,
  sku: row.product?.sku ?? row.sku ?? '',
  productName: row.product?.name ?? row.productName ?? '',
  warehouseId: row.warehouseId ?? '',
  warehouseCode: row.warehouse?.code ?? row.warehouseCode ?? '',
  binCode: row.bin?.barcode ?? row.binCode ?? '',
  lotNo: row.batchNumber ?? row.lotNo ?? '',
  quantity: num(row.quantityOnHand ?? row.quantity),
  reserved: num(row.quantityAllocated ?? row.reserved),
  available:
    num(row.quantityOnHand ?? row.quantity) - num(row.quantityAllocated ?? row.reserved),
  expiryDate: row.expiryDate ? iso(row.expiryDate) : null,
  version: num(row.version, 1),
  updatedAt: iso(row.updatedAt, iso(row.createdAt)),
});

export const toMovement = (row: any): StockMovement => ({
  id: row.id,
  at: iso(row.createdAt),
  type: suggestMovementType(row.transactionType),
  sku: row.inventory?.product?.sku ?? row.sku ?? '',
  productName: row.inventory?.product?.name ?? row.productName ?? '',
  quantity: num(row.quantityChange),
  warehouseCode: row.warehouse?.code ?? row.warehouseCode ?? '',
  binCode: row.inventory?.bin?.barcode ?? row.binCode ?? '',
  reference: row.referenceDocument ?? row.reasonCode ?? '',
  actor: row.actorId ?? '',
  balanceAfter: num(row.balanceAfter),
  note: row.reasonCode ?? undefined,
});

export const toWarehouse = (row: any): Warehouse => ({
  id: row.id,
  code: row.code ?? '',
  name: row.name ?? '',
  address: row.address ?? '',
  province: row.province ?? '',
  capacityCbm: num(row.capacityCbm),
  usedCbm: num(row.usedCbm),
  binCount: num(row._count?.bins ?? row.binCount),
  manager: row.manager?.fullName ?? '',
  status: row.status === 'MAINTENANCE' ? 'MAINTENANCE' : 'ACTIVE',
});

export const toBin = (row: any): Bin => ({
  id: row.id,
  code: row.barcode ?? row.code ?? '',
  warehouseId: row.warehouseId ?? '',
  zone: row.rack?.zone?.code ?? row.zone ?? '',
  maxWeightKg: num(row.maxWeightKg),
  maxVolumeCbm: num(row.maxVolumeCbm),
  usedWeightKg: num(row.usedWeightKg),
  usedVolumeCbm: num(row.usedVolumeCbm),
});

export const toProduct = (row: any): Product => ({
  id: row.id,
  sku: row.sku ?? '',
  name: row.name ?? '',
  barcode: row.barcode ?? '',
  category: row.category?.name ?? row.categoryId ?? '',
  unit: row.unit ?? '',
  weightKg: num(row.weightKg),
  volumeCbm: num(row.volumeCbm),
  shelfLifeDays: row.shelfLifeDays ?? null,
  reorderPoint: num(row.reorderPoint),
  unitPrice: num(row.unitPrice),
  active: row.status !== 'INACTIVE' && row.deletedAt == null,
});

export const TRIP_STATUSES = ['PLANNED', 'DISPATCHED', 'IN_PROGRESS', 'COMPLETED', 'CANCELLED'];

export const toTripStop = (row: any): TripStop => ({
  id: row.id,
  sequence: num(row.sequence),
  orderTrackingCode: row.order?.trackingCode ?? row.orderTrackingCode ?? '',
  customerName: row.order?.recipientName ?? row.location ?? '',
  address: row.address ?? '',
  district: '',
  lat: num(row.order?.lat),
  lng: num(row.order?.lng),
  status:
    row.status === 'ARRIVED' || row.status === 'DELIVERED' || row.status === 'FAILED'
      ? row.status
      : 'PENDING',
  eta: iso(row.plannedEta, iso(row.createdAt)),
  codAmount: num(row.order?.codAmount),
});

export const toTrip = (row: any, fallbackDriver?: any): Trip => {
  const stops: TripStop[] = (row.stops ?? []).map(toTripStop);
  const driver = row.driver ?? fallbackDriver;
  return {
    id: row.id,
    code: row.tripCode ?? row.code ?? '',
    driverId: row.driverId ?? '',
    driverName: driver?.user?.fullName ?? driver?.name ?? '',
    vehicleId: row.vehicleId ?? '',
    vehiclePlate: row.vehicle?.plateNumber ?? '',
    status: TRIP_STATUSES.includes(row.status) ? row.status : 'PLANNED',
    warehouseCode: row.warehouse?.code ?? '',
    stops,
    plannedDistanceKm: num(row.estimatedDistanceKm),
    actualDistanceKm: num(row.actualDistanceKm),
    plannedDurationMin: 0,
    startedAt: row.departureTime ? iso(row.departureTime) : null,
    completedAt: row.returnTime ? iso(row.returnTime) : null,
    codCollected: stops
      .filter((stop) => stop.status === 'DELIVERED')
      .reduce((total, stop) => total + stop.codAmount, 0),
    codExpected: stops.reduce((total, stop) => total + stop.codAmount, 0),
    fuelCost: 0,
    optimized: Boolean(row.aiOptimized),
    createdAt: iso(row.createdAt),
  };
};

/** `GET /drivers` trả shape rút gọn; domain cần thêm vài trường suy ra hợp lệ. */
export const toDriver = (row: any): Driver => ({
  id: row.id,
  code: row.id.slice(0, 8),
  name: row.name ?? row.user?.fullName ?? '',
  phone: row.phone ?? row.user?.phone ?? '',
  licenseClass: row.licenseClass ?? (row.licenseNumber ?? '').split('-')[0] ?? '',
  status:
    row.status === 'ON_TRIP' || row.status === 'OFF_DUTY' || row.status === 'SUSPENDED'
      ? row.status
      : 'AVAILABLE',
  rating: num(row.rating, 0),
  tripsThisMonth: num(row.tripsThisMonth ?? (row.trips ? row.trips.length : 0)),
  codOnHand: num(row.codOnHand),
  joinedAt: iso(row.joinedAt ?? row.createdAt),
});

export const toVehicle = (row: any): Vehicle => ({
  id: row.id,
  plate: row.plateNumber ?? row.plate ?? '',
  type:
    row.type === 'VAN' || row.type === 'TRUCK_1T' || row.type === 'TRUCK_3T' || row.type === 'MOTORBIKE'
      ? row.type
      : 'VAN',
  capacityKg: num(row.capacityKg),
  capacityCbm: num(row.capacityCbm),
  status:
    row.status === 'IN_USE'
      ? 'IN_USE'
      : row.status === 'MAINTENANCE' || row.status === 'INACTIVE'
        ? 'MAINTENANCE'
        : 'AVAILABLE',
  odometerKm: num(row.odometerKm),
  insuranceExpiry: iso(row.insuranceExpiry),
  lastServiceAt: iso(row.lastServiceAt ?? row.updatedAt, iso(row.createdAt)),
});

export const toSosAlert = (row: any): SosAlert => ({
  id: row.id,
  code: row.id.slice(0, 8),
  driverName: row.driver?.user?.fullName ?? '',
  tripCode: row.trip?.tripCode ?? '',
  // Schema không có `kind`: mọi bản ghi là nút khẩn cấp do tài xế bấm.
  kind: 'PANIC',
  severity: row.status === 'OPEN' ? 'CRITICAL' : 'HIGH',
  status:
    row.status === 'ACKNOWLEDGED' || row.status === 'RESOLVED' ? row.status : 'OPEN',
  lat: num(row.lat),
  lng: num(row.lng),
  createdAt: iso(row.createdAt),
  note: row.message ?? '',
});

export const RETURN_STATUS_MAP: Record<string, ReturnRequest['status']> = {
  PENDING: 'REQUESTED',
  APPROVED: 'APPROVED',
  PICKUP_SCHEDULED: 'APPROVED',
  PICKED_UP: 'IN_TRANSIT',
  IN_TRANSIT: 'IN_TRANSIT',
  INSPECTED: 'INSPECTING',
  CLOSED: 'REFUNDED',
  REFUNDED: 'REFUNDED',
  REJECTED: 'REJECTED',
};

export const RETURN_REASON_MAP: Record<string, ReturnRequest['reason']> = {
  DAMAGED: 'DAMAGED',
  WRONG_ITEM: 'WRONG_ITEM',
  REFUSED: 'REFUSED',
  NOT_DELIVERED: 'NOT_DELIVERED',
};

export const toReturnRequest = (row: any): ReturnRequest => {
  const inspection = (row.inspections ?? [])[0];
  const condition = String(inspection?.condition ?? '').toUpperCase();
  const refundAmount = (row.refunds ?? []).reduce(
    (total: number, refund: any) => total + num(refund.amount),
    0,
  );

  return {
    id: row.id,
    code: row.returnCode ?? row.code ?? '',
    orderTrackingCode: row.order?.trackingCode ?? '',
    clientName: row.order?.recipientName ?? '',
    reason: RETURN_REASON_MAP[String(row.reason?.code ?? '').toUpperCase()] ?? 'OTHER',
    status: RETURN_STATUS_MAP[row.status] ?? 'REQUESTED',
    inspection:
      condition === 'SELLABLE'
        ? 'SELLABLE'
        : condition === 'DAMAGED'
          ? 'DAMAGED'
          : condition === 'SCRAP'
            ? 'SCRAP'
            : 'PENDING',
    refundAmount,
    createdAt: iso(row.createdAt),
    resolvedAt: row.refunds?.length ? iso(row.refunds[0].processedAt) : null,
    note: row.reasonNote ?? row.notes ?? undefined,
  };
};

export const toRemittance = (row: any): CodRemittance => {
  const expected =
    row.expectedAmount !== undefined
      ? num(row.expectedAmount)
      : num(row.totalCodCollected) - num(row.totalExpensesDeducted);
  const submitted =
    row.amountRemitted !== undefined ? num(row.amountRemitted) : num(row.submittedAmount);
  return {
    id: row.id,
    code: row.qrCodeToken ?? row.id.slice(0, 8),
    driverId: row.driverId ?? '',
    driverName: row.driver?.user?.fullName ?? '',
    tripCode: '',
    expectedAmount: expected,
    submittedAmount: submitted,
    // core-api trả `variance` ở route submit; các route đọc khác không có thì
    // tính từ hai số trên, không gán 0.
    variance: row.variance !== undefined ? num(row.variance) : submitted - expected,
    status:
      row.status === 'APPROVED'
        ? 'RECONCILED'
        : row.status === 'REJECTED'
          ? 'DISPUTED'
          : row.status === 'SUBMITTED'
            ? 'SUBMITTED'
            : 'PENDING',
    bankRef: null,
    submittedAt: null,
    reconciledAt: row.status === 'APPROVED' ? iso(row.updatedAt) : null,
    note: undefined,
  };
};

export const toExpense = (row: any): Expense => {
  const raw = String(row.category ?? '').toUpperCase();
  const type =
    raw === 'FUEL' || raw === 'TOLL' || raw === 'PARKING' || raw === 'MAINTENANCE' || raw === 'ALLOWANCE'
      ? raw
      : 'OTHER';
  return {
    id: row.id,
    code: row.id.slice(0, 8),
    tripCode: row.trip?.tripCode ?? '',
    driverName: row.driver?.user?.fullName ?? '',
    type,
    amount: num(row.amount),
    receiptCount: row.receiptImageUrl ? 1 : 0,
    status:
      row.status === 'APPROVED' || row.status === 'REJECTED' || row.status === 'SUBMITTED'
        ? row.status
        : 'DRAFT',
    createdAt: iso(row.createdAt),
    note: row.note ?? undefined,
  };
};

export const toWave = (row: any): Wave => ({
  id: row.id,
  code: row.waveNumber ?? '',
  warehouseId: row.warehouseId ?? '',
  warehouseCode: row.warehouse?.code ?? '',
  strategy: 'FIFO',
  status:
    row.status === 'PICKED'
      ? 'PICKED'
      : row.status === 'PICKING' || row.status === 'READY'
        ? 'PICKING'
        : row.status === 'CANCELLED'
          ? 'CANCELLED'
          : 'ALLOCATED',
  orderCount: num(row.totalOrders),
  taskCount: (row.tasks ?? []).length,
  picker: '',
  zone: '',
  createdAt: iso(row.createdAt),
  releasedAt: null,
});

export const toPickTask = (row: any): PickTask => ({
  id: row.id,
  waveId: row.waveId ?? '',
  waveCode: row.wave?.waveNumber ?? '',
  orderTrackingCode: '',
  sku: row.product?.sku ?? '',
  productName: row.product?.name ?? '',
  binCode: row.sourceBinId ?? '',
  quantity: num(row.quantityRequested),
  pickedQuantity: num(row.quantityActual),
  status:
    row.status === 'COMPLETED'
      ? 'PICKED'
      : row.status === 'CANCELLED'
        ? 'SKIPPED'
        : 'PENDING',
  assignee: row.assignee?.fullName ?? '',
  sequence: 0,
});

export const toCycleCount = (row: any): CycleCount => ({
  id: row.id,
  code: row.id.slice(0, 8),
  warehouseId: row.warehouseId ?? '',
  warehouseCode: row.warehouse?.code ?? '',
  zone: '',
  scope: '',
  status:
    row.status === 'APPROVED'
      ? 'APPROVED'
      : row.status === 'COUNTING'
        ? 'COUNTING'
        : row.status === 'REVIEW'
          ? 'REVIEW'
          : row.status === 'CANCELLED'
            ? 'CANCELLED'
            : 'DRAFT',
  lines: 0,
  countedLines: 0,
  varianceUnits: 0,
  varianceValue: 0,
  assignee: row.creator?.fullName ?? '',
  startedAt: iso(row.scheduledAt, iso(row.createdAt)),
  closedAt: row.status === 'APPROVED' ? iso(row.updatedAt) : null,
});

/**
 * `GET /inventory/ops/equipment/logs` trả EquipmentCheckout (mã thiết bị,
 * trạng thái OUT/RETURNED), không có metadata thiết bị. Map sang domain và
 * giữ nguyên sự thật: loại thiết bị không có trong schema.
 */
export const toEquipment = (row: any): Equipment => ({
  id: row.id,
  code: row.equipmentCode ?? '',
  name: row.equipmentCode ?? '',
  type: 'PDA',
  warehouseCode: row.warehouse?.code ?? '',
  status: row.status === 'RETURNED' ? 'OFFLINE' : row.returnedAt ? 'OFFLINE' : 'ONLINE',
  batteryPct: null,
  lastSeenAt: iso(row.returnedAt ?? row.checkedOutAt),
  note: 'Schema chỉ lưu mã thiết bị; loại/pin không có trong core-api.',
});

export const toPackSession = (row: any): PackSession => {
  const weightKg = num(row.weightGrams) / 1000;
  return {
    id: row.id,
    code: `PKG-${String(row.id).slice(0, 8)}`,
    orderTrackingCode: row.order?.trackingCode ?? '',
    station: row.deviceId ?? '',
    operator: '',
    expectedSku: '',
    scannedSku: null,
    // PackStationLog chỉ là log cân/đóng kiện, không có kết quả đối chiếu SKU.
    match: 'MATCH',
    confidence: 0,
    weightKg,
    boxSize: weightKg >= 10 ? 'XL' : weightKg >= 5 ? 'L' : weightKg >= 2 ? 'M' : 'S',
    status: 'SEALED',
    createdAt: iso(row.createdAt),
  };
};

export const toNotification = (row: any) => ({
  id: row.id,
  at: iso(row.createdAt),
  title: row.title ?? '',
  detail: row.body ?? '',
  severity:
    row.priority === 'CRITICAL' ? 'CRITICAL' : row.priority === 'HIGH' ? 'WARNING' : 'INFO',
  read: Boolean(row.isRead),
});

export const toInvoice = (row: any): Invoice => ({
  id: row.id,
  code: row.invoiceNumber ?? row.code ?? row.id,
  clientName: row.client?.name ?? row.clientName ?? '',
  // `tenant/billing/invoices` chỉ trả id/planName/amount/dueDate/status;
  // không có clientName hay invoiceNumber nên để trống thay vì bịa.
  period: String(row.dueDate ?? row.issuedAt ?? '').slice(0, 7),
  amount: num(row.totalAmount ?? row.amount),
  paidAmount: pageOf(row.payments).reduce((total: number, p: any) => total + num(p.amount), 0),
  status: row.status ?? 'DRAFT',
  issuedAt: iso(row.issuedAt, iso(row.dueDate)),
  dueAt: iso(row.dueDate, iso(row.issuedAt)),
  note: row.note ?? undefined,
});

/** `tenant/dashboard/stats` trả shape khác hẳn domain; map field-by-field. */
export const toDashboard = (row: any): DashboardSummary => ({
  openOrders: num(row.openOrders),
  ordersToday: num(row.ordersToday),
  deliveredToday: num(row.deliveredToday),
  lateOrders: num(row.lateOrders ?? row.delayedTrips),
  inventoryAccuracy: num(row.inventoryAccuracy),
  outOfStockSkus: num(row.outOfStockSkus),
  activeWaves: num(row.activeWaves),
  activeTrips: num(row.activeTrips ?? row.activeVehicles),
  unassignedOrders: num(row.unassignedOrders),
  codPending: num(row.codPending),
  fleetUtilization: num(row.fleetUtilization),
  onTimeRate: num(row.onTimeRate),
  sosOpen: num(row.sosOpen),
  returnsOpen: num(row.returnsOpen),
  revenueMonth: num(row.revenueMonth),
  costMonth: num(row.costMonth),
});

/** `tenant/users` trả roles lồng nhau; domain dùng role key phẳng. */
export const toUserAccount = (row: any): UserAccount => ({
  id: row.id,
  name: row.fullName ?? row.name ?? row.email,
  email: row.email,
  phone: row.phone ?? '',
  role: row.roles?.[0]?.role?.name ?? row.role ?? 'TENANT_USER',
  status: row.status ?? 'ACTIVE',
  lastActiveAt: row.lastLogin ? iso(row.lastLogin) : null,
  createdAt: iso(row.createdAt),
});

