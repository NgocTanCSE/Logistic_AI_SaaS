import { Controller, Get, Patch, Param, Body, UseGuards, Query, NotFoundException, InternalServerErrorException, BadRequestException } from "@nestjs/common";
import { JwtAuthGuard } from "../../../core/auth/jwt-auth.guard";
import { PermissionsGuard, RequirePermissions, Permissions } from "shared-types";
import { PrismaService } from "../../../core/prisma/prisma.service";
import { ApiTags } from "@nestjs/swagger";

@ApiTags('COD Remittances')
@Controller("finance/cod")
@UseGuards(JwtAuthGuard, PermissionsGuard)
export class CodRemittancesController {
  constructor(private readonly prisma: PrismaService) {}

  @Get()
  @RequirePermissions(Permissions.OrdersRead)
  async listRemittances(
    @Query('driverId') driverId?: string,
    @Query('status') status?: string,
    @Query('page') page: number = 1,
    @Query('limit') limit: number = 20
  ) {
    try {
      const skip = (Number(page || 1) - 1) * Number(limit || 20);
      const take = Number(limit || 20);
      
      const where: any = {};
      if (driverId) where.driverId = driverId;
      if (status) where.status = status;

      const [data, total] = await Promise.all([
        this.prisma.getTenantDb().codRemittance.findMany({
          where,
          skip,
          take,
          include: {
            driver: {
              include: {
                user: {
                  select: { id: true, fullName: true, email: true }
                }
              }
            }
          },
          orderBy: { createdAt: 'desc' }
        }),
        this.prisma.getTenantDb().codRemittance.count({ where })
      ]);

      return {
        data,
        meta: {
          total,
          page: Number(page || 1),
          limit: take,
          totalPages: Math.ceil(total / take)
        }
      };
    } catch (error) {
      throw new InternalServerErrorException("Failed to fetch COD remittances");
    }
  }

  @Get(":id")
  @RequirePermissions(Permissions.OrdersRead)
  async getRemittance(@Param("id") id: string) {
    try {
      const remittance = await this.prisma.getTenantDb().codRemittance.findUnique({
        where: { id },
        include: {
          driver: {
            include: {
              user: {
                select: { id: true, fullName: true, email: true }
              }
            }
          }
        }
      });
      if (!remittance) throw new NotFoundException(`Remittance with ID ${id} not found`);
      return remittance;
    } catch (error) {
      if (error instanceof NotFoundException) throw error;
      throw new InternalServerErrorException("Failed to fetch COD remittance");
    }
  }

  @Patch(":id/submit")
  @RequirePermissions(Permissions.OrdersCreate)
  async submitRemittance(
    @Param("id") id: string,
    @Body() body: { submittedAmount?: number; note?: string },
  ) {
    const remittance = await this.prisma.getTenantDb().codRemittance.findUnique({ where: { id } });
    if (!remittance) throw new NotFoundException(`Remittance with ID ${id} not found`);

    const submitted = Number(body.submittedAmount);
    if (!Number.isFinite(submitted) || submitted <= 0) {
      throw new BadRequestException('submittedAmount phải lớn hơn 0');
    }
    if (remittance.status === 'APPROVED' || remittance.status === 'REJECTED') {
      throw new BadRequestException(`Phiếu đã ở trạng thái ${remittance.status}`);
    }

    // `amountRemitted` là số tài xế thực nộp. Số PHẢI nộp = COD thu được trừ
    // chi phí, nên phải giữ riêng để tính lệch. Ghi đè `totalCodCollected`
    // hoặc coi amountRemitted là số phải nộp sẽ làm variance luôn bằng 0.
    const expected =
      Number(remittance.totalCodCollected) - Number(remittance.totalExpensesDeducted);
    const variance = Math.abs(submitted - expected);
    const status = variance > 1000 ? 'DISPUTED' : 'SUBMITTED';

    const updated = await this.prisma.getTenantDb().codRemittance.update({
      where: { id },
      data: { amountRemitted: submitted, status },
    });

    // Trả kèm số phải nộp + lệch để portal hiển thị đúng, không phải suy lại
    // từ một cột đã bị ghi đè.
    return { ...updated, expectedAmount: expected, variance };
  }

  @Patch(":id/reconcile")
  @RequirePermissions(Permissions.OrdersCreate)
  async reconcileRemittance(
    @Param("id") id: string,
    @Body() body: { bankTransactionId?: string },
  ) {
    const remittance = await this.prisma.getTenantDb().codRemittance.findUnique({ where: { id } });
    if (!remittance) throw new NotFoundException(`Remittance with ID ${id} not found`);
    if (remittance.status === 'APPROVED') {
      throw new BadRequestException('Phiếu đã được đối soát');
    }

    // Schema CodRemittance không có cột tham chiếu ngân hàng; chỉ ghi trạng
    // thái. `bankTransactionId` được chấp nhận để không phá hợp đồng client
    // nhưng không lưu bừa vào cột khác.
    return this.prisma.getTenantDb().codRemittance.update({
      where: { id },
      data: { status: 'APPROVED' },
    });
  }

  @Patch(":id/approve")
  @RequirePermissions(Permissions.OrdersCreate)
  async approveRemittance(@Param("id") id: string) {
    try {
      const remittance = await this.prisma.getTenantDb().codRemittance.findUnique({ where: { id } });
      if (!remittance) throw new NotFoundException(`Remittance with ID ${id} not found`);
      
      return await this.prisma.getTenantDb().codRemittance.update({
        where: { id },
        data: { status: 'APPROVED' }
      });
    } catch (error) {
      if (error instanceof NotFoundException) throw error;
      throw new InternalServerErrorException("Failed to approve remittance");
    }
  }

  @Patch(":id/reject")
  @RequirePermissions(Permissions.OrdersCreate)
  async rejectRemittance(@Param("id") id: string) {
    try {
      const remittance = await this.prisma.getTenantDb().codRemittance.findUnique({ where: { id } });
      if (!remittance) throw new NotFoundException(`Remittance with ID ${id} not found`);
      
      return await this.prisma.getTenantDb().codRemittance.update({
        where: { id },
        data: { status: 'REJECTED' }
      });
    } catch (error) {
      if (error instanceof NotFoundException) throw error;
      throw new InternalServerErrorException("Failed to reject remittance");
    }
  }
}
