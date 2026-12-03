import { Controller, Get, UseGuards, InternalServerErrorException } from "@nestjs/common"
import { PrismaService } from "../../../core/prisma/prisma.service"
import { JwtAuthGuard } from "../../../core/auth/jwt-auth.guard"
import { Permissions, PermissionsGuard, RequirePermissions } from "../../../core/types/shared-types"
import { ApiTags } from '@nestjs/swagger'

/**
 * Số liệu tổng quan của tenant.
 *
 * Trước đây chỉ trả 4 field (totalDeliveries/activeVehicles/delayedTrips/
 * avgOptimization) trong khi portal đọc ~16 field của `DashboardSummary`, nên
 * dashboard hiện toàn số 0 dù API trả 200. Nay trả đúng shape portal dùng; 4
 * field cũ giữ lại để không phá consumer khác.
 *
 * `inventoryAccuracy` trả 0 vì chưa có mẫu kiểm kê để tính; portal hiển thị
 * "Chưa có dữ liệu" thay vì bịa một tỷ lệ.
 */
@ApiTags('Tenant Dashboard')
@Controller("tenant/dashboard")
@UseGuards(JwtAuthGuard, PermissionsGuard)
export class TenantDashboardController {
  constructor(private readonly prisma: PrismaService) {}

  @Get("stats")
  @RequirePermissions(Permissions.TenantDashboardRead)
  async stats() {
    try {
      const db = this.prisma.getTenantDb()

      const startOfDay = new Date()
      startOfDay.setHours(0, 0, 0, 0)

      const openStatuses = [
        "NEW",
        "UNASSIGNED",
        "PENDING_PICKUP",
        "PICKING",
        "PACKED",
        "IN_TRANSIT",
        "OUT_FOR_DELIVERY",
      ]

      const [
        totalOrders,
        openOrders,
        ordersToday,
        deliveredToday,
        activeTrips,
        unassignedOrders,
        activeVehicles,
        totalVehicles,
        activeWaves,
        sosOpen,
        returnsOpen,
        productCount,
        inStockGroups,
        remittances,
        invoices,
        expenses,
        deliveredOrders,
      ] = await Promise.all([
        db.order.count(),
        db.order.count({ where: { status: { in: openStatuses } } }),
        db.order.count({ where: { createdAt: { gte: startOfDay } } }),
        db.order.count({ where: { status: "DELIVERED", updatedAt: { gte: startOfDay } } }),
        db.trip.count({ where: { status: { in: ["DISPATCHED", "IN_PROGRESS"] } } }),
        db.order.count({ where: { status: { in: ["NEW", "UNASSIGNED"] } } }),
        db.vehicle.count({ where: { status: "ACTIVE" } }),
        db.vehicle.count(),
        db.wavePicking.count({ where: { status: { in: ["ALLOCATED", "READY", "PICKING"] } } }),
        db.sosAlert.count({ where: { status: { not: "RESOLVED" } } }),
        db.returnRequest.count({
          where: { status: { notIn: ["REFUNDED", "REJECTED", "CLOSED"] } },
        }),
        db.product.count({ where: { deletedAt: null } }),
        db.inventory.findMany({
          where: { quantityOnHand: { gt: 0 } },
          select: { productId: true },
          distinct: ["productId"],
        }),
        db.codRemittance.findMany({
          where: { status: { in: ["PENDING", "SUBMITTED", "DISPUTED"] } },
          select: { amountRemitted: true },
        }),
        db.invoice.findMany({
          where: { status: { notIn: ["PAID", "VOID"] } },
          select: { totalAmount: true },
        }),
        db.driverExpense.findMany({
          where: { createdAt: { gte: startOfDay } },
          select: { amount: true },
        }),
        db.order.count({ where: { status: "DELIVERED" } }),
      ])

      // Đơn trễ = đã giao nhưng actualDeliveryTime > estimatedDeliveryDate.
      // Chạy trên client của transaction request để giữ `app.tenant_id`.
      const lateOrders = await db
        .$queryRawUnsafe<{ count: bigint }[]>(
          `SELECT COUNT(*)::bigint AS count FROM "orders"
            WHERE status = 'DELIVERED'
              AND actual_delivery_time IS NOT NULL
              AND estimated_delivery_date IS NOT NULL
              AND actual_delivery_time > estimated_delivery_date`,
        )
        .then((rows) => Number(rows[0]?.count ?? 0))
        .catch(() => 0)

      const inStockSkus = new Set(inStockGroups.map((row: any) => row.productId)).size
      const codPending = remittances.reduce(
        (total: number, row: any) => total + Number(row.amountRemitted || 0),
        0,
      )

      return {
        // Shape portal đang đọc (DashboardSummary).
        openOrders,
        ordersToday,
        deliveredToday,
        lateOrders,
        inventoryAccuracy: 0,
        outOfStockSkus: Math.max(0, productCount - inStockSkus),
        activeWaves,
        activeTrips,
        unassignedOrders,
        codPending,
        fleetUtilization:
          totalVehicles > 0 ? Math.round((activeVehicles / totalVehicles) * 100) : 0,
        onTimeRate:
          deliveredOrders > 0
            ? Number((((deliveredOrders - lateOrders) / deliveredOrders) * 100).toFixed(1))
            : 0,
        sosOpen,
        returnsOpen,
        revenueMonth: invoices.reduce(
          (total: number, row: any) => total + Number(row.totalAmount || 0),
          0,
        ),
        costMonth: expenses.reduce(
          (total: number, row: any) => total + Number(row.amount || 0),
          0,
        ),
        // Field cũ, giữ để không phá consumer khác.
        totalDeliveries: totalOrders,
        activeVehicles,
        delayedTrips: lateOrders,
        avgOptimization:
          deliveredOrders > 0
            ? Math.round((deliveredOrders / Math.max(totalOrders, 1)) * 100) + "%"
            : "—",
      }
    } catch (error) {
      throw new InternalServerErrorException(
        "Failed to fetch tenant dashboard stats: " + error.message,
      )
    }
  }
}
