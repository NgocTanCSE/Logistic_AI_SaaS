import { Body, Controller, Get, Param, Post, Patch, Query, UseGuards, BadRequestException, NotFoundException } from "@nestjs/common"
import { DispatchTripDto } from "../dtos/dispatch-trip.dto"
import { OptimizeRoutingDto } from "../dtos/optimize-routing.dto"
import { Permissions, PermissionsGuard, RequirePermissions } from "shared-types"
import { JwtAuthGuard } from "../../../core/auth/jwt-auth.guard"
import { LogisticsService } from "../services/logistics.service"
import { PrismaService } from "../../../core/prisma/prisma.service"
import { ApiTags } from "@nestjs/swagger"

@ApiTags('Logistics')
@Controller("logistics")
@UseGuards(JwtAuthGuard, PermissionsGuard)
export class LogisticsController {
  constructor(
    private readonly logisticsService: LogisticsService,
    private readonly prisma: PrismaService,
  ) {}

  /**
   * Admin shipment view. Trips are the transport unit in this system, so
   * expose a flattened shipment shape instead of duplicating a shipment model.
   */
  @Get("shipments")
  @RequirePermissions(Permissions.TripsRead)
  async shipments(
    @Query("status") status?: string,
    @Query("limit") limit: number = 20,
  ) {
    const where: any = {};
    if (status === "ACTIVE") {
      where.status = { in: ["DISPATCHED", "IN_TRANSIT", "STARTED"] };
    } else if (status) {
      where.status = status;
    }

    const trips = await this.prisma.getTenantDb().trip.findMany({
      where,
      take: Math.min(Number(limit) || 20, 100),
      include: {
        driver: { include: { user: true } },
        vehicle: true,
        stops: {
          orderBy: { sequence: "asc" },
          include: {
            order: {
              select: {
                trackingCode: true,
                recipientName: true,
                lat: true,
                lng: true,
                codAmount: true,
              },
            },
          },
        },
      },
      orderBy: { createdAt: "desc" },
    });

    return {
      data: trips.map((trip: any) => {
        const stops = trip.stops || [];
        const origin = stops.find((stop: any) => stop.stopType === "PICKUP") || stops[0];
        const destination =
          [...stops].reverse().find((stop: any) => stop.stopType === "DELIVERY") ||
          stops[stops.length - 1];
        const progress =
          trip.status === "COMPLETED"
            ? 100
            : ["IN_TRANSIT", "STARTED", "IN_PROGRESS", "DISPATCHED"].includes(
                  trip.status,
                )
              ? 60
              : 20;
        return {
          id: trip.id,
          trackingNumber: trip.tripCode,
          driver:
            trip.driver?.user?.fullName ||
            trip.driver?.fullName ||
            "Unassigned",
          vehicle: trip.vehicle?.plateNumber || "—",
          origin: origin?.address || "—",
          destination: destination?.address || "—",
          status: trip.status,
          progress,
          eta: trip.returnTime || trip.departureTime || null,
        };
      }),
    };
  }

  @Get("trips")
  @RequirePermissions(Permissions.TripsRead)
  async list(@Query("page") page: number, @Query("limit") limit: number) {
    return this.logisticsService.listTrips({ page: Number(page || 1), limit: Number(limit || 20) });
  }

  @Post("trips/:id/dispatch")
  @RequirePermissions(Permissions.TripsDispatch)
  async dispatch(@Param("id") id: string, @Body() body: DispatchTripDto) {
    return this.logisticsService.dispatchTrip(id, body.driverId, body.vehicleId);
  }

  @Get("dispatch/unassigned-orders")
  @RequirePermissions(Permissions.TripsRead)
  async unassignedOrders() {
    return this.logisticsService.getUnassignedOrders();
  }

  @Post("routing/optimize-async")
  @RequirePermissions(Permissions.TripsDispatch)
  async optimize(@Body() body: OptimizeRoutingDto) {
    return this.logisticsService.optimizeRouting(body);
  }

  @Get("routing/jobs/:jobId")
  @RequirePermissions(Permissions.TripsRead)
  async routingJob(@Param("jobId") jobId: string) {
    return this.logisticsService.getRoutingJob(jobId);
  }

  @Post("routing/jobs/:jobId/apply")
  @RequirePermissions(Permissions.TripsDispatch)
  async applyRouting(@Param("jobId") jobId: string) {
    return this.logisticsService.applyRoutingJob(jobId);
  }

  @Post("trips/:id/start")
  @RequirePermissions(Permissions.TripsDispatch)
  async startTrip(@Param("id") id: string) {
    return this.logisticsService.startTrip(id);
  }

  @Post("trips/:id/complete")
  @RequirePermissions(Permissions.TripsDispatch)
  async completeTrip(@Param("id") id: string) {
    return this.logisticsService.completeTrip(id);
  }

  @Patch("trips/:id/status")
  @RequirePermissions(Permissions.TripsDispatch)
  async updateTripStatus(@Param("id") id: string, @Body() body: { status: string }) {
    return this.logisticsService.updateTripStatus(id, body.status);
  }

  @Get("reports/trips")
  @RequirePermissions(Permissions.TripsRead)
  async tripReport(@Query("range") range: string = "7d") {
    return this.logisticsService.getTripReport(range);
  }

  @Get("reports/fleet")
  @RequirePermissions(Permissions.TripsRead)
  async fleetReport(@Query("range") range: string = "7d") {
    return this.logisticsService.getFleetReport(range);
  }

  /**
   * Bảng xếp hạng tài xế theo tháng. Mọi số liệu suy ra từ trip/delivery/
   * driver_expense; không có model đánh giá nên rating/complained để 0.
   */
  @Get("drivers/ranking")
  @RequirePermissions(Permissions.TripsRead)
  async driversRanking(@Query("period") period?: string) {
    const month = period || new Date().toISOString().slice(0, 7);
    const match = /^(\d{4})-(\d{2})$/.exec(month);
    if (!match) {
      throw new BadRequestException("period phải có dạng YYYY-MM");
    }
    const year = Number(match[1]);
    const monthIndex = Number(match[2]);
    if (monthIndex < 1 || monthIndex > 12) {
      throw new BadRequestException("period phải có dạng YYYY-MM");
    }

    const rangeStart = new Date(Date.UTC(year, monthIndex - 1, 1));
    const rangeEnd = new Date(Date.UTC(year, monthIndex, 1));

    const db = this.prisma.getTenantDb();
    const drivers = await db.driver.findMany({
      select: {
        id: true,
        status: true,
        user: { select: { fullName: true, phone: true } },
      },
      orderBy: { createdAt: "desc" },
    });
    if (drivers.length === 0) return [];

    const driverIds = drivers.map((driver: any) => driver.id);

    const trips = await db.trip.findMany({
      where: {
        driverId: { in: driverIds },
        // Có departureTime thì tính theo lúc xuất bến, chưa có thì theo createdAt.
        OR: [
          { departureTime: { gte: rangeStart, lt: rangeEnd } },
          { departureTime: null, createdAt: { gte: rangeStart, lt: rangeEnd } },
        ],
      },
      select: {
        id: true,
        driverId: true,
        actualDistanceKm: true,
        estimatedDistanceKm: true,
      },
    });

    const tripIds = trips.map((trip: any) => trip.id);
    const [deliveries, stops, fuelExpenses, fineExpenses] = await Promise.all([
      tripIds.length
        ? db.delivery.findMany({
            where: { tripId: { in: tripIds }, deletedAt: null },
            select: {
              tripId: true,
              orderId: true,
              status: true,
              updatedAt: true,
            },
          })
        : Promise.resolve([]),
      tripIds.length
        ? db.tripStop.findMany({
            where: {
              tripId: { in: tripIds },
              stopType: "DELIVERY",
              plannedEta: { not: null },
            },
            select: { tripId: true, orderId: true, plannedEta: true },
          })
        : Promise.resolve([]),
      // Xăng: chỉ chi phí gắn chuyến trong kỳ.
      tripIds.length
        ? db.driverExpense.findMany({
            where: {
              driverId: { in: driverIds },
              category: "FUEL",
              tripId: { in: tripIds },
            },
            select: { driverId: true, amount: true },
          })
        : Promise.resolve([]),
      // Phạt: lấy theo tháng phát sinh vì phạt hành chính thường không gắn trip.
      db.driverExpense.findMany({
        where: {
          driverId: { in: driverIds },
          category: "FINE",
          createdAt: { gte: rangeStart, lt: rangeEnd },
        },
        select: { driverId: true },
      }),
    ]);

    const tripDriver = new Map<string, string>();
    const tripsByDriver = new Map<string, string[]>();
    const distanceByDriver = new Map<string, number>();

    for (const trip of trips as any[]) {
      if (!trip.driverId) continue;
      tripDriver.set(trip.id, trip.driverId);
      const list = tripsByDriver.get(trip.driverId) || [];
      list.push(trip.id);
      tripsByDriver.set(trip.driverId, list);
      const distance =
        Number(trip.actualDistanceKm ?? trip.estimatedDistanceKm ?? 0) || 0;
      distanceByDriver.set(
        trip.driverId,
        (distanceByDriver.get(trip.driverId) || 0) + distance,
      );
    }

    // plannedEta nằm ở TripStop (Delivery không có cột này), ghép theo
    // tripId + orderId để tính đúng giờ thay vì bịa một con số.
    const plannedEtaByStop = new Map<string, Date>();
    for (const stop of stops as any[]) {
      if (!stop.orderId || !stop.plannedEta) continue;
      plannedEtaByStop.set(`${stop.tripId}:${stop.orderId}`, stop.plannedEta);
    }

    const ordersByDriver = new Map<string, number>();
    const onTimeByDriver = new Map<string, { total: number; onTime: number }>();

    for (const delivery of deliveries as any[]) {
      const driverId = tripDriver.get(delivery.tripId);
      if (!driverId) continue;

      ordersByDriver.set(driverId, (ordersByDriver.get(driverId) || 0) + 1);

      if (delivery.status === "DELIVERED") {
        const plannedEta = plannedEtaByStop.get(
          `${delivery.tripId}:${delivery.orderId}`,
        );
        // Chỉ tính đúng giờ khi có plannedEta; thiếu mốc kế hoạch thì không
        // đưa vào mẫu số để tỷ lệ không bị hạ oan.
        if (plannedEta) {
          const counter = onTimeByDriver.get(driverId) || { total: 0, onTime: 0 };
          counter.total += 1;
          if (
            new Date(delivery.updatedAt).getTime() <= new Date(plannedEta).getTime()
          ) {
            counter.onTime += 1;
          }
          onTimeByDriver.set(driverId, counter);
        }
      }
    }

    const fuelByDriver = new Map<string, number>();
    const finesByDriver = new Map<string, number>();

    for (const expense of fuelExpenses as any[]) {
      fuelByDriver.set(
        expense.driverId,
        (fuelByDriver.get(expense.driverId) || 0) + (Number(expense.amount) || 0),
      );
    }

    for (const fine of fineExpenses as any[]) {
      finesByDriver.set(fine.driverId, (finesByDriver.get(fine.driverId) || 0) + 1);
    }

    return (drivers as any[])
      .map((driver: any) => {
        const driverTrips = tripsByDriver.get(driver.id) || [];
        const onTime = onTimeByDriver.get(driver.id);
        return {
          driverId: driver.id,
          driverName: driver.user?.fullName ?? "",
          status: driver.status,
          phone: driver.user?.phone ?? "",
          month,
          trips: driverTrips.length,
          orders: ordersByDriver.get(driver.id) || 0,
          distanceKm: Number((distanceByDriver.get(driver.id) || 0).toFixed(2)),
          fuelCost: fuelByDriver.get(driver.id) || 0,
          onTimeRate: onTime && onTime.total > 0
            ? Math.round((onTime.onTime / onTime.total) * 100)
            : 0,
          rating: 0,
          incidents: finesByDriver.get(driver.id) || 0,
          complained: 0,
        };
      })
      .sort((a: any, b: any) => b.trips - a.trips || b.distanceKm - a.distanceKm);
  }

  /**
   * Nhật ký hoạt động tài xế, suy ra từ trip + delivery + driver_expense.
   * Không sinh sự kiện giả; chỉ những bản ghi thật mới thành một dòng.
   */
  @Get("drivers/:id/trip-log")
  @RequirePermissions(Permissions.TripsRead)
  async driverTripLog(@Param("id") driverId: string) {
    const db = this.prisma.getTenantDb();
    const driver = await db.driver.findUnique({
      where: { id: driverId },
      select: { id: true, user: { select: { fullName: true } } },
    });
    if (!driver) {
      throw new NotFoundException(`Driver ${driverId} not found`);
    }

    const driverName = (driver as any).user?.fullName ?? "";

    const trips = await db.trip.findMany({
      where: { driverId },
      select: {
        id: true,
        tripCode: true,
        departureTime: true,
        returnTime: true,
      },
      orderBy: { createdAt: "desc" },
    });
    const tripIds = trips.map((trip: any) => trip.id);
    const tripCodeById = new Map(trips.map((trip: any) => [trip.id, trip.tripCode]));

    const [deliveries, expenses] = await Promise.all([
      tripIds.length
        ? db.delivery.findMany({
            where: { tripId: { in: tripIds }, deletedAt: null },
            select: {
              id: true,
              tripId: true,
              status: true,
              lat: true,
              lng: true,
              checkinLat: true,
              checkinLng: true,
              createdAt: true,
              updatedAt: true,
              customerName: true,
            },
          })
        : Promise.resolve([]),
      db.driverExpense.findMany({
        where: { driverId, category: { in: ["FUEL", "MAINTENANCE"] } },
        select: {
          id: true,
          tripId: true,
          category: true,
          note: true,
          createdAt: true,
        },
      }),
    ]);

    const activities: any[] = [];

    for (const trip of trips as any[]) {
      if (trip.departureTime) {
        activities.push({
          id: `${trip.id}:check-in`,
          driverId,
          driverName,
          tripId: trip.id,
          tripCode: trip.tripCode,
          kind: "CHECK_IN",
          at: trip.departureTime,
          note: "Xuất bến",
        });
      }
      if (trip.returnTime) {
        activities.push({
          id: `${trip.id}:check-out`,
          driverId,
          driverName,
          tripId: trip.id,
          tripCode: trip.tripCode,
          kind: "CHECK_OUT",
          at: trip.returnTime,
          note: "Về bến",
        });
      }
    }

    for (const delivery of deliveries as any[]) {
      const kind =
        delivery.status === "ARRIVED"
          ? "STOP_ARRIVE"
          : delivery.status === "DELIVERED"
            ? "STOP_DELIVER"
            : delivery.status === "FAILED"
              ? "STOP_FAIL"
              : null;
      if (!kind) continue;

      activities.push({
        id: `${delivery.id}:${kind}`,
        driverId,
        driverName,
        tripId: delivery.tripId,
        tripCode: tripCodeById.get(delivery.tripId),
        kind,
        // Delivery không có cột thời điểm đến riêng; updatedAt là lúc trạng thái
        // cuối được ghi (check-in/giao/thất bại), createdAt chỉ là lúc tạo.
        at: delivery.updatedAt,
        location: {
          lat: Number(delivery.checkinLat ?? delivery.lat) || 0,
          lng: Number(delivery.checkinLng ?? delivery.lng) || 0,
        },
        note: delivery.customerName,
      });
    }

    for (const expense of expenses as any[]) {
      activities.push({
        id: expense.id,
        driverId,
        driverName,
        tripId: expense.tripId ?? undefined,
        tripCode: expense.tripId ? tripCodeById.get(expense.tripId) : undefined,
        kind: expense.category === "FUEL" ? "REFUEL" : "MAINTENANCE",
        at: expense.createdAt,
        note: expense.note ?? undefined,
      });
    }

    return activities
      .filter((activity) => activity.at)
      .sort((a, b) => new Date(b.at).getTime() - new Date(a.at).getTime())
      .slice(0, 200);
  }
}
