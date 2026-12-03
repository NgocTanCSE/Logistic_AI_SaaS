import {
  BadRequestException,
  Body,
  Controller,
  Get,
  NotFoundException,
  Param,
  Post,
  Query,
  UseGuards,
} from '@nestjs/common';
import { ApiTags } from '@nestjs/swagger';
import { Permissions, PermissionsGuard, RequirePermissions } from 'shared-types';
import { JwtAuthGuard } from '../../../core/auth/jwt-auth.guard';
import { PrismaService } from '../../../core/prisma/prisma.service';

/**
 * Quản lý cảnh báo SOS của tài xế ở tenant portal.
 *
 * Model SosAlert chỉ có status + updatedAt (không có acknowledgedAt/
 * resolvedAt/resolutionNote), nên chỉ ghi status. Không thêm field thừa.
 */
@ApiTags('Logistics SOS')
@Controller('logistics/sos')
@UseGuards(JwtAuthGuard, PermissionsGuard)
@RequirePermissions(Permissions.TripsRead)
export class SosController {
  constructor(private readonly prisma: PrismaService) {}

  @Get()
  @RequirePermissions(Permissions.TripsRead)
  async list(
    @Query('page') page: number = 1,
    @Query('limit') limit: number = 20,
    @Query('status') status?: string,
  ) {
    const skip = (Number(page || 1) - 1) * Number(limit || 20);
    const take = Number(limit || 20);
    const where: any = {};
    if (status) where.status = status;

    const db = this.prisma.getTenantDb();
    const [data, total] = await Promise.all([
      db.sosAlert.findMany({
        where,
        skip,
        take,
        include: { driver: { include: { user: true } }, trip: true },
        orderBy: { createdAt: 'desc' },
      }),
      db.sosAlert.count({ where }),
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

  @Get(':id')
  @RequirePermissions(Permissions.TripsRead)
  async findOne(@Param('id') id: string) {
    const alert = await this.prisma.getTenantDb().sosAlert.findUnique({
      where: { id },
      include: { driver: { include: { user: true } }, trip: true },
    });
    if (!alert) {
      throw new NotFoundException('SOS alert not found');
    }
    return alert;
  }

  /**
   * Tạo cảnh báo SOS. `Permissions.MobileSos` có trong shared-types và cũng
   * được cấp cho TENANT_ADMIN nên portal tenant gọi được.
   */
  @Post()
  @RequirePermissions(Permissions.MobileSos)
  async create(
    @Body() body: { driverId: string; tripId?: string; message?: string },
  ) {
    const db = this.prisma.getTenantDb();
    if (!body?.driverId) {
      throw new BadRequestException('driverId là bắt buộc');
    }
    const driver = await db.driver.findUnique({ where: { id: body.driverId } });
    if (!driver) {
      throw new NotFoundException(`Driver ${body.driverId} not found`);
    }

    if (body.tripId) {
      const trip = await db.trip.findUnique({ where: { id: body.tripId } });
      if (!trip) {
        throw new NotFoundException(`Trip ${body.tripId} not found`);
      }
      // Trip phải thuộc đúng tài xế gửi SOS, nếu không cảnh báo sẽ gắn sai người.
      if (trip.driverId !== body.driverId) {
        throw new BadRequestException('Trip does not belong to the driver');
      }
    }

    // Schema SosAlert chỉ có driverId/tripId/message/status.
    return db.sosAlert.create({
      data: {
        driverId: body.driverId,
        tripId: body.tripId ?? null,
        message: body.message ?? null,
        status: 'OPEN',
      },
      include: { driver: { include: { user: true } }, trip: true },
    });
  }

  @Post(':id/acknowledge')
  @RequirePermissions(Permissions.TripsRead)
  async acknowledge(@Param('id') id: string) {
    const alert = await this.prisma.getTenantDb().sosAlert.findUnique({ where: { id } });
    if (!alert) {
      throw new NotFoundException('SOS alert not found');
    }
    return this.prisma.getTenantDb().sosAlert.update({
      where: { id },
      data: { status: 'ACKNOWLEDGED' },
    });
  }

  @Post(':id/resolve')
  @RequirePermissions(Permissions.TripsRead)
  async resolve(
    @Param('id') id: string,
    @Body() body: { note?: string },
  ) {
    const alert = await this.prisma.getTenantDb().sosAlert.findUnique({ where: { id } });
    if (!alert) {
      throw new NotFoundException('SOS alert not found');
    }
    // `note` chưa có cột trong schema; chỉ đổi trạng thái để không ghi field ma.
    return this.prisma.getTenantDb().sosAlert.update({
      where: { id },
      data: { status: 'RESOLVED' },
    });
  }
}
