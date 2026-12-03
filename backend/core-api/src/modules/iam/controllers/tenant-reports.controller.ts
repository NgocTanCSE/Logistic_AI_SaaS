import { BadRequestException, Controller, Get, Query, UseGuards } from "@nestjs/common"
import { ApiTags } from "@nestjs/swagger"
import { Permissions, PermissionsGuard, RequirePermissions } from "shared-types"
import { JwtAuthGuard } from "../../../core/auth/jwt-auth.guard"
import { PrismaService } from "../../../core/prisma/prisma.service"

/**
 * Báo cáo vận hành của tenant.
 *
 * Mọi số liệu lấy trực tiếp từ bảng nghiệp vụ trong tenant scope
 * (`getTenantDb()`), không suy diễn. Thiếu dữ liệu thì trả 0 hoặc mảng rỗng —
 * tuyệt đối không sinh số giả để biểu đồ trông đầy đặn.
 */
@ApiTags('Tenant Reports')
@Controller("tenant/reports")
@UseGuards(JwtAuthGuard, PermissionsGuard)
@RequirePermissions(Permissions.TenantDashboardRead)
export class TenantReportsController {
  constructor(private readonly prisma: PrismaService) {}

  /** Chuẩn hoá `period=YYYY-MM` thành khoảng [start, end) theo UTC. */
  private resolvePeriod(period?: string): { period: string; start: Date; end: Date; days: number } {
    const fallback = new Date()
    const raw = (period || '').trim()
    const match = /^(\d{4})-(\d{2})$/.exec(raw)

    const year = match ? Number(match[1]) : fallback.getUTCFullYear()
    const month = match ? Number(match[2]) : fallback.getUTCMonth() + 1

    if (month < 1 || month > 12) {
      throw new BadRequestException('period phải có dạng YYYY-MM')
    }

    const start = new Date(Date.UTC(year, month - 1, 1, 0, 0, 0, 0))
    const end = new Date(Date.UTC(year, month, 1, 0, 0, 0, 0))
    const days = Math.round((end.getTime() - start.getTime()) / 86400000)

    return {
      period: `${year}-${String(month).padStart(2, '0')}`,
      start,
      end,
      days,
    }
  }

  private isLate(order: any): boolean {
    if (!order.actualDeliveryTime || !order.estimatedDeliveryDate) return false
    return new Date(order.actualDeliveryTime) > new Date(order.estimatedDeliveryDate)
  }

  @Get("summary")
  @RequirePermissions(Permissions.TenantDashboardRead)
  async summary(@Query("period") period?: string) {
    const range = this.resolvePeriod(period)
    const db = this.prisma.getTenantDb()

    const [orders, vehicles, remittances, expenses] = await Promise.all([
      db.order.findMany({
        where: {
          createdAt: { gte: range.start, lt: range.end },
          deletedAt: null,
        },
        select: {
          status: true,
          shippingFee: true,
          codAmount: true,
          actualDeliveryTime: true,
          estimatedDeliveryDate: true,
        },
      }),
      db.vehicle.findMany({
        where: { deletedAt: null },
        select: { status: true },
      }),
      db.codRemittance.findMany({
        where: {
          status: { in: ['PENDING', 'SUBMITTED', 'DISPUTED'] },
        },
        select: { amountRemitted: true },
      }),
      db.driverExpense.findMany({
        where: { createdAt: { gte: range.start, lt: range.end } },
        select: { amount: true },
      }),
    ])

    const deliveredOrders = orders.filter((o: any) => o.status === 'DELIVERED')
    const lateOrders = deliveredOrders.filter((o: any) => this.isLate(o))
    const onTime = deliveredOrders.length - lateOrders.length

    const revenue = orders.reduce((sum: number, o: any) => sum + Number(o.shippingFee || 0), 0)
    const cost = expenses.reduce((sum: number, e: any) => sum + Number(e.amount || 0), 0)
    const codPending = remittances.reduce((sum: number, r: any) => sum + Number(r.amountRemitted || 0), 0)

    const totalVehicles = vehicles.length
    const inUseVehicles = vehicles.filter((v: any) => v.status === 'IN_USE').length

    return {
      period: range.period,
      orders: {
        total: orders.length,
        delivered: deliveredOrders.length,
        late: lateOrders.length,
        onTime,
      },
      revenue,
      cost,
      profit: revenue - cost,
      codPending,
      fleetUtilization: totalVehicles > 0
        ? Number(((inUseVehicles / totalVehicles) * 100).toFixed(1))
        : 0,
      onTimeRate: deliveredOrders.length > 0
        ? Number(((onTime / deliveredOrders.length) * 100).toFixed(1))
        : 0,
    }
  }

  @Get("on-time")
  @RequirePermissions(Permissions.TenantDashboardRead)
  async onTime(
    @Query("period") period?: string,
    @Query("groupBy") groupBy?: string,
  ) {
    const range = this.resolvePeriod(period)
    const group = groupBy === 'driver' || groupBy === 'vehicle' ? groupBy : 'warehouse'
    const db = this.prisma.getTenantDb()

    const orders = await db.order.findMany({
      where: {
        status: 'DELIVERED',
        createdAt: { gte: range.start, lt: range.end },
        deletedAt: null,
      },
      select: {
        id: true,
        actualDeliveryTime: true,
        estimatedDeliveryDate: true,
        driver: { select: { id: true, user: { select: { fullName: true } } } },
        deliveries: {
          select: {
            trip: {
              select: {
                vehicle: { select: { id: true, plateNumber: true } },
              },
            },
          },
        },
      },
    })

    // Kho gắn với đơn qua bin/product nên không có quan hệ trực tiếp order →
    // warehouse trong schema. Chỉ gom theo kho khi schema có đường dẫn; nếu
    // không, trả một nhóm duy nhất để không bịa phân bổ.
    const buckets = new Map<string, { id: string; name: string; onTime: number; late: number; total: number }>()

    const pushToBucket = (id: string, name: string, late: boolean) => {
      const key = id || 'unknown'
      const bucket = buckets.get(key) ?? { id: key, name: name || key, onTime: 0, late: 0, total: 0 }
      bucket.total += 1
      if (late) bucket.late += 1
      else bucket.onTime += 1
      buckets.set(key, bucket)
    }

    for (const order of orders) {
      const late = this.isLate(order)

      if (group === 'driver') {
        const driver = (order as any).driver
        pushToBucket(driver?.id ?? 'unassigned', driver?.user?.fullName ?? 'Chưa gán tài xế', late)
        continue
      }

      if (group === 'vehicle') {
        const vehicles: any[] = []
        for (const delivery of (order as any).deliveries ?? []) {
          const vehicle = delivery?.trip?.vehicle
          if (vehicle?.id && !vehicles.some((v) => v.id === vehicle.id)) {
            vehicles.push(vehicle)
          }
        }
        if (vehicles.length === 0) {
          pushToBucket('unassigned', 'Chưa gán xe', late)
        } else {
          for (const vehicle of vehicles) {
            pushToBucket(vehicle.id, vehicle.plateNumber ?? vehicle.id, late)
          }
        }
        continue
      }

      // groupBy=warehouse: order không có warehouseId, dùng nhóm 'all'.
      pushToBucket('all', 'Tất cả kho', late)
    }

    const groups = Array.from(buckets.values())
      .map((b) => ({
        ...b,
        rate: b.total > 0 ? Number(((b.onTime / b.total) * 100).toFixed(1)) : 0,
      }))
      .sort((a, b) => b.total - a.total)

    return { period: range.period, groupBy: group, groups }
  }

  @Get("costs")
  @RequirePermissions(Permissions.TenantDashboardRead)
  async costs(@Query("period") period?: string) {
    const range = this.resolvePeriod(period)
    const db = this.prisma.getTenantDb()

    const expenses = await db.driverExpense.findMany({
      where: { createdAt: { gte: range.start, lt: range.end } },
      select: { amount: true, category: true },
    })

    const allowed = ['FUEL', 'TOLL', 'PARKING', 'MAINTENANCE', 'ALLOWANCE', 'OTHER']
    const byCategoryMap = new Map<string, number>()
    for (const category of allowed) byCategoryMap.set(category, 0)

    let total = 0
    for (const expense of expenses) {
      const raw = String(expense.category || '').toUpperCase()
      // Schema dùng `category` (không phải `type`); giá trị lạ gom vào OTHER.
      const category = allowed.includes(raw) ? raw : 'OTHER'
      const amount = Number(expense.amount || 0)
      total += amount
      byCategoryMap.set(category, (byCategoryMap.get(category) ?? 0) + amount)
    }

    return {
      period: range.period,
      total,
      byCategory: allowed.map((category) => ({
        category,
        amount: byCategoryMap.get(category) ?? 0,
      })),
    }
  }

  @Get("fleet")
  @RequirePermissions(Permissions.TenantDashboardRead)
  async fleet(@Query("period") period?: string) {
    const range = this.resolvePeriod(period)
    const db = this.prisma.getTenantDb()

    const vehicles = await db.vehicle.findMany({
      where: { deletedAt: null },
      select: { id: true, plateNumber: true, type: true },
    })

    const trips = await db.trip.findMany({
      where: { createdAt: { gte: range.start, lt: range.end } },
      select: { id: true, vehicleId: true, actualDistanceKm: true, estimatedDistanceKm: true, createdAt: true },
    })

    const tripIds = trips.map((t: any) => t.id)

    const expenses = tripIds.length > 0
      ? await db.driverExpense.findMany({
          where: { tripId: { in: tripIds } },
          select: { tripId: true, amount: true, category: true },
        })
      : []

    // Doanh thu: order thuộc trip của xe, qua bảng deliveries (order không có tripId).
    const deliveries = tripIds.length > 0
      ? await db.delivery.findMany({
          where: { tripId: { in: tripIds } },
          select: {
            tripId: true,
            order: { select: { shippingFee: true, codAmount: true } },
          },
        })
      : []

    const tripToVehicle = new Map<string, string | null>()
    for (const trip of trips) tripToVehicle.set(trip.id, trip.vehicleId ?? null)

    const perVehicle = new Map<string, {
      trips: number
      distanceKm: number
      fuelCost: number
      maintenanceCost: number
      revenue: number
      daysWithTrip: Set<string>
    }>()

    const ensure = (vehicleId: string) => {
      const existing = perVehicle.get(vehicleId)
      if (existing) return existing
      const created = {
        trips: 0,
        distanceKm: 0,
        fuelCost: 0,
        maintenanceCost: 0,
        revenue: 0,
        daysWithTrip: new Set<string>(),
      }
      perVehicle.set(vehicleId, created)
      return created
    }

    for (const trip of trips) {
      if (!trip.vehicleId) continue
      const bucket = ensure(trip.vehicleId)
      bucket.trips += 1
      bucket.distanceKm += Number(trip.actualDistanceKm ?? trip.estimatedDistanceKm ?? 0)
      // Ngày có trip: dùng createdAt để tính tỷ lệ ngày xe được huy động.
      bucket.daysWithTrip.add(new Date(trip.createdAt).toISOString().slice(0, 10))
    }

    for (const expense of expenses) {
      const vehicleId = expense.tripId ? tripToVehicle.get(expense.tripId) : null
      if (!vehicleId) continue
      const bucket = ensure(vehicleId)
      const amount = Number(expense.amount || 0)
      const category = String(expense.category || '').toUpperCase()
      if (category === 'FUEL') bucket.fuelCost += amount
      else if (category === 'MAINTENANCE') bucket.maintenanceCost += amount
    }

    for (const delivery of deliveries) {
      const vehicleId = delivery.tripId ? tripToVehicle.get(delivery.tripId) : null
      if (!vehicleId) continue
      const order = (delivery as any).order
      ensure(vehicleId).revenue += Number(order?.shippingFee || 0) + Number(order?.codAmount || 0)
    }

    const byVehicle = vehicles.map((vehicle: any) => {
      const bucket = perVehicle.get(vehicle.id)
      const daysWithTrip = bucket?.daysWithTrip.size ?? 0
      return {
        id: vehicle.id,
        plate: vehicle.plateNumber,
        // Vehicle.type là chuỗi tự do trong schema, giữ nguyên giá trị.
        type: vehicle.type ?? '',
        trips: bucket?.trips ?? 0,
        distanceKm: bucket?.distanceKm ?? 0,
        fuelCost: bucket?.fuelCost ?? 0,
        maintenanceCost: bucket?.maintenanceCost ?? 0,
        revenue: bucket?.revenue ?? 0,
        utilizableDays: range.days,
        downtimeDays: 0,
        rate: range.days > 0 ? Number(((daysWithTrip / range.days) * 100).toFixed(1)) : 0,
      }
    })

    return { period: range.period, byVehicle }
  }
}
