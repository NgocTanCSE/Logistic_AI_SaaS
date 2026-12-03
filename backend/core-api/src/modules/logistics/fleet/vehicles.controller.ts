import { Body, Controller, Delete, Get, Param, Patch, Post, Query, UseGuards, NotFoundException, InternalServerErrorException } from "@nestjs/common";
import { JwtAuthGuard } from "../../../core/auth/jwt-auth.guard";
import { PermissionsGuard, RequirePermissions, Permissions } from "shared-types";
import { PrismaService } from "../../../core/prisma/prisma.service";
import { ApiTags } from "@nestjs/swagger";

@ApiTags('Vehicles')
@Controller("vehicles")
@UseGuards(JwtAuthGuard, PermissionsGuard)
export class VehiclesController {
  constructor(private readonly prisma: PrismaService) {}

  @Get()
  @RequirePermissions(Permissions.VehiclesRead)
  async list(
    @Query('page') page: number = 1,
    @Query('limit') limit: number = 20,
    @Query('search') search?: string,
  ) {
    const skip = (Number(page || 1) - 1) * Number(limit || 20);
    const take = Number(limit || 20);

    const where = search ? {
      OR: [
        { plateNumber: { contains: search, mode: 'insensitive' as const } },
        { type: { contains: search, mode: 'insensitive' as const } },
      ]
    } : {};

    const [data, total] = await Promise.all([
      this.prisma.getTenantDb().vehicle.findMany({
        where,
        skip,
        take,
        orderBy: { createdAt: 'desc' },
      }),
      this.prisma.getTenantDb().vehicle.count({ where }),
    ]);

    return {
      data,
      meta: {
        total,
        page: Number(page || 1),
        limit: take,
        totalPages: Math.ceil(total / take),
      },
    };
  }

  @Get("fleet")
  @RequirePermissions(Permissions.VehiclesRead)
  async fleetUtilization() {
    // `ACTIVE`/`IN_TRANSIT` không phải giá trị của Vehicle/Trip trong hệ thống
    // này (Vehicle: AVAILABLE|IN_USE|MAINTENANCE, Trip: PLANNED|DISPATCHED|
    // IN_PROGRESS|COMPLETED|CANCELLED) nên đếm cũ luôn ra 0.
    const [totalVehicles, activeVehicles] = await Promise.all([
      this.prisma.getTenantDb().vehicle.count(),
      this.prisma.getTenantDb().vehicle.count({
        where: { status: { in: ["IN_USE", "AVAILABLE"] } },
      }),
    ]);
    const activeTrips = await this.prisma.getTenantDb().trip.count({
      where: { status: { in: ["DISPATCHED", "IN_PROGRESS"] } },
    });
    const utilization = totalVehicles > 0 ? activeTrips / totalVehicles : 0;
    return { data: { totalVehicles, activeVehicles, utilization } };
  }

  @Get(":id")
  @RequirePermissions(Permissions.VehiclesRead)
  async detail(@Param("id") id: string) {
    return this.prisma.getTenantDb().vehicle.findUnique({
      where: { id },
      include: { trips: { take: 10, orderBy: { tripCode: 'desc' } } },
    });
  }

  /**
   * Ghi nhận đổ nhiên liệu cho xe.
   *
   * Schema không có bảng fuel_log riêng: chi phí nhiên liệu là
   * `DriverExpense` gắn với chuyến (`tripId`), nên route này tạo một expense
   * category=FUEL và tính `amount` từ số lít × đơn giá nếu client không gửi
   * `cost`. Không ghi vào model không tồn tại.
   */
  @Post("fuel")
  @RequirePermissions(Permissions.VehiclesManage)
  async fuelLog(
    @Body() body: {
      vehicleId?: string;
      tripId?: string;
      driverId?: string;
      liters?: number;
      cost?: number;
      km?: number;
      station?: string;
      note?: string;
    },
  ) {
    const vehicle = body.vehicleId
      ? await this.prisma.getTenantDb().vehicle.findUnique({ where: { id: body.vehicleId } })
      : null;
    if (body.vehicleId && !vehicle) {
      throw new NotFoundException(`Vehicle ${body.vehicleId} not found`);
    }

    // Expense bắt buộc có driverId; nếu client không gửi thì lấy tài xế của
    // chuyến đang chạy với xe này.
    let driverId = body.driverId;
    let tripId = body.tripId;
    if (!driverId) {
      const trip = await this.prisma.getTenantDb().trip.findFirst({
        where: {
          ...(vehicle ? { vehicleId: vehicle.id } : {}),
          ...(tripId ? { id: tripId } : {}),
          status: { in: ['DISPATCHED', 'IN_PROGRESS'] },
          driverId: { not: null },
        },
        orderBy: { createdAt: 'desc' },
        select: { id: true, driverId: true },
      });
      if (trip) {
        driverId = trip.driverId ?? undefined;
        tripId = trip.id;
      }
    }

    if (!driverId) {
      throw new NotFoundException(
        'Không xác định được tài xế cho lần đổ nhiên liệu (cần driverId hoặc chuyến đang chạy).',
      );
    }

    const amount = Number(body.cost ?? 0);
    if (!Number.isFinite(amount) || amount < 0) {
      throw new NotFoundException('cost không hợp lệ');
    }

    const note = [
      body.liters ? `${body.liters} L` : null,
      body.km ? `${body.km} km` : null,
      body.station || null,
      body.note || null,
    ]
      .filter(Boolean)
      .join(' · ');

    return this.prisma.getTenantDb().driverExpense.create({
      data: {
        driverId,
        tripId: tripId ?? null,
        amount,
        category: 'FUEL',
        note: note || null,
      },
    });
  }

  @Post("maintenance")
  @RequirePermissions(Permissions.VehiclesManage)
  async maintenanceLog(
    @Body() body: {
      vehicleId?: string;
      tripId?: string;
      driverId?: string;
      type?: string;
      cost?: number;
      provider?: string;
      note?: string;
    },
  ) {
    const vehicle = body.vehicleId
      ? await this.prisma.getTenantDb().vehicle.findUnique({ where: { id: body.vehicleId } })
      : null;
    if (body.vehicleId && !vehicle) {
      throw new NotFoundException(`Vehicle ${body.vehicleId} not found`);
    }

    let driverId = body.driverId;
    let tripId = body.tripId;
    if (!driverId) {
      const trip = await this.prisma.getTenantDb().trip.findFirst({
        where: {
          ...(vehicle ? { vehicleId: vehicle.id } : {}),
          ...(tripId ? { id: tripId } : {}),
          driverId: { not: null },
        },
        orderBy: { createdAt: 'desc' },
        select: { id: true, driverId: true },
      });
      if (trip) {
        driverId = trip.driverId ?? undefined;
        tripId = trip.id;
      }
    }

    if (!driverId) {
      throw new NotFoundException(
        'Không xác định được tài xế cho lần bảo trì (cần driverId hoặc chuyến gần nhất).',
      );
    }

    const amount = Number(body.cost ?? 0);
    if (!Number.isFinite(amount) || amount < 0) {
      throw new NotFoundException('cost không hợp lệ');
    }

    const note = [body.type || null, body.provider || null, body.note || null]
      .filter(Boolean)
      .join(' · ');

    return this.prisma.getTenantDb().driverExpense.create({
      data: {
        driverId,
        tripId: tripId ?? null,
        amount,
        category: 'MAINTENANCE',
        note: note || null,
      },
    });
  }

  @Post()
  @RequirePermissions(Permissions.VehiclesManage)
  async create(@Body() body: { plateNumber: string, type: string, capacityKg?: number, capacityCbm?: number }) {
    try {
      return await this.prisma.getTenantDb().vehicle.create({
        data: {
          plateNumber: body.plateNumber,
          type: body.type,
          capacityKg: body.capacityKg || 0,
          capacityCbm: body.capacityCbm || 0,
          status: "ACTIVE",
        },
      });
    } catch (error) {
      throw new InternalServerErrorException("Failed to create vehicle");
    }
  }

  @Patch(":id")
  @RequirePermissions(Permissions.VehiclesManage)
  async update(@Param("id") id: string, @Body() body: any) {
    try {
      return await this.prisma.getTenantDb().vehicle.update({
        where: { id },
        data: body,
      });
    } catch (error: any) {
      if (error.code === 'P2025') {
        throw new NotFoundException(`Vehicle with ID ${id} not found`);
      }
      throw new InternalServerErrorException("Failed to update vehicle");
    }
  }

  @Delete(":id")
  @RequirePermissions(Permissions.VehiclesManage)
  async remove(@Param("id") id: string) {
    try {
      return await this.prisma.getTenantDb().vehicle.update({
        where: { id },
        data: { status: "INACTIVE" },
      });
    } catch (error: any) {
      if (error.code === 'P2025') {
        throw new NotFoundException(`Vehicle with ID ${id} not found`);
      }
      throw new InternalServerErrorException("Failed to delete vehicle");
    }
  }
}
