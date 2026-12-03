import { Controller, Get, Query, Request, UseGuards, InternalServerErrorException, ForbiddenException } from "@nestjs/common"
import { PrismaService } from "../../../core/prisma/prisma.service"
import { JwtAuthGuard } from "../../../core/auth/jwt-auth.guard"
import { Permissions, PermissionsGuard, RequirePermissions } from "../../../core/types/shared-types"
import { ApiTags } from '@nestjs/swagger'

@ApiTags('Tenant Audit Logs')
@Controller("tenant/audit-logs")
@UseGuards(JwtAuthGuard, PermissionsGuard)
export class TenantAuditLogsController {
  constructor(private readonly prisma: PrismaService) {}

  @Get()
  @RequirePermissions(Permissions.AuditLogsRead)
  async list(
    @Request() req: any,
    @Query("page") page: number = 1,
    @Query("limit") limit: number = 20,
    @Query("action") action?: string,
    @Query("actorEmail") actorEmail?: string,
  ) {
    try {
      const skip = (Number(page || 1) - 1) * Number(limit || 20)
      const take = Number(limit || 20)

      // Audit log luôn gắn tenant: thiếu tenant_id là lỗi phiên, không phải
      // "không có dữ liệu" — trả rỗng sẽ che mất sự cố phân quyền.
      const tenantId = req.user?.tenant_id
      if (!tenantId) {
        throw new ForbiddenException("Tenant context is required")
      }

      const where: any = { tenantId }
      if (action) where.action = action
      if (actorEmail) where.actorEmail = { contains: actorEmail, mode: "insensitive" }

      const [data, total] = await Promise.all([
        this.prisma.systemAuditLog.findMany({
          where,
          skip,
          take,
          orderBy: { createdAt: "desc" },
        }),
        this.prisma.systemAuditLog.count({ where }),
      ])

      return {
        data,
        meta: {
          total,
          page: Number(page || 1),
          limit: take,
          totalPages: Math.ceil(total / take),
        },
      }
    } catch (error) {
      if (error instanceof ForbiddenException) throw error
      throw new InternalServerErrorException("Failed to fetch audit logs")
    }
  }

  @Get("actions")
  @RequirePermissions(Permissions.AuditLogsRead)
  async distinctActions() {
    const results: any[] = await this.prisma.$queryRaw`
      SELECT DISTINCT action FROM system_audit_logs ORDER BY action
    `
    return results.map((r: any) => r.action)
  }
}
