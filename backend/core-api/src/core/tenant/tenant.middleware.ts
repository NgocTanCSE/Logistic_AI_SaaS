import { Injectable, NestMiddleware, UnauthorizedException, ForbiddenException } from '@nestjs/common';
import { jwtSecret } from 'shared-types';
import { Request, Response, NextFunction } from 'express';
import * as jwt from 'jsonwebtoken';
import { PrismaService } from '../prisma/prisma.service';

@Injectable()
export class TenantMiddleware implements NestMiddleware {
  constructor(private readonly prisma: PrismaService) {}

  async use(req: Request | any, res: Response, next: NextFunction) {
    // Tenant CHỈ lấy từ JWT đã verify. Header `x-tenant-id` do client gửi
    // không bao giờ được tin: gateway tự set lại header từ JWT, nhưng core-api
    // không phụ thuộc header để tránh bị đổi tenant bằng tay.
    const tenantId = this.tenantIdFromBearer(req.headers.authorization);

    if (!tenantId) {
      // Route public (tracking, webhook, login) tự xử lý khi không có tenant.
      return next();
    }

    // SQLite mode: skip tenant validation
    if (PrismaService.isSqlite) {
      req.tenantId = tenantId;
      req.schemaName = 'public';
      return next();
    }

    try {
      const tenant = await this.prisma.tenant.findFirst({
        where: { id: tenantId },
      });

      if (!tenant) {
        throw new UnauthorizedException('Tenant not found');
      }

      if (tenant.status !== 'ACTIVE') {
        throw new ForbiddenException('Tenant suspended');
      }

      req.tenantId = tenant.id;
      req.schemaName = tenant.dbSchemaName;

      // The request-scoped transaction is opened by TenantSchemaInterceptor,
      // after guards have resolved req.user. Do not open it here: next() only
      // schedules the handler, so the transaction would commit too early.
      return next();
    } catch (error) {
      next(error);
    }
  }

  private tenantIdFromBearer(authorization?: string): string | null {
    if (!authorization || !authorization.startsWith('Bearer ')) {
      return null;
    }
    try {
      const decoded: any = jwt.verify(authorization.slice(7), jwtSecret());
      return decoded?.tenant_id || null;
    } catch {
      return null;
    }
  }
}
