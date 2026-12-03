import {
  Injectable,
  NestInterceptor,
  ExecutionContext,
  CallHandler,
  Logger,
} from '@nestjs/common';
import { Reflector } from '@nestjs/core';
import { SKIP_TENANT_TRANSACTION } from './skip-tenant-transaction.decorator';
import { Observable, defer, from, lastValueFrom } from 'rxjs';
import { PrismaService } from '../prisma/prisma.service';
import { concatMap, catchError } from 'rxjs/operators';

const SENSITIVE_FIELDS = ['password', 'passwordHash', 'token', 'secret', 'apiKey', 'secretToken', 'accessToken', 'refreshToken'];

function filterSensitiveData(data: any): any {
  if (!data || typeof data !== 'object') return data;
  
  const filtered = { ...data };
  for (const key of Object.keys(filtered)) {
    if (SENSITIVE_FIELDS.some(field => key.toLowerCase().includes(field.toLowerCase()))) {
      filtered[key] = '[REDACTED]';
    } else if (typeof filtered[key] === 'object' && filtered[key] !== null) {
      filtered[key] = filterSensitiveData(filtered[key]);
    }
  }
  return filtered;
}

@Injectable()
export class AuditLogInterceptor implements NestInterceptor {
  private readonly logger = new Logger('AuditLogInterceptor');

  constructor(private readonly prisma: PrismaService) {}

  intercept(context: ExecutionContext, next: CallHandler): Observable<any> {
    const ctx = context.switchToHttp();
    const request = ctx.getRequest();
    
    if (request.method === 'GET' || request.method === 'OPTIONS') {
      return next.handle();
    }

    const { method, originalUrl, ip } = request;
    const user = request.user;
    const actorId = user?.sub || user?.id || 'anonymous';
    const actorEmail = user?.email || 'unknown@example.com';
    
    let action = 'UNKNOWN';
    if (method === 'POST') action = 'CREATE';
    if (method === 'PUT' || method === 'PATCH') action = 'UPDATE';
    if (method === 'DELETE') action = 'DELETE';
    if (originalUrl.includes('/login')) action = 'LOGIN';

    const resourceType = originalUrl.split('/')[3]?.toUpperCase() || 'SYSTEM';

    return next.handle().pipe(
      // Ghi audit trước khi phát giá trị: AuditLogInterceptor đăng ký TRƯỚC
      // TenantSchemaInterceptor (lớp ngoài) nên transaction tenant đã commit —
      // audit không ghi SUCCESS khi transaction rollback.
      concatMap(async (value) => {
        // Audit gắn tenant để tenant portal chỉ đọc được log của mình.
        await this.writeAudit({
          tenantId: user?.tenant_id ?? null,
          actorId,
          actorEmail,
          action,
          resourceType,
          resourceId: 'SUCCESS',
          ipAddress: ip || 'unknown',
          newValues: JSON.stringify({ body: filterSensitiveData(request.body), query: request.query }),
        });
        return value;
      }),
      // Dùng `throw error` (không `return throwError(...)`): catchError nhận
      // ObservableInput, mà async function trả Promise. Trả throwError() trong
      // async sẽ biến Observable thành *giá trị* phát ra và nuốt mất lỗi.
      catchError(async (error) => {
        await this.writeAudit({
          tenantId: user?.tenant_id ?? null,
          actorId,
          actorEmail,
          action,
          resourceType,
          resourceId: 'FAILED',
          ipAddress: ip || 'unknown',
          newValues: JSON.stringify({ error: error.message, status: error.status }),
        });
        throw error;
      }),
    );
  }

  // system_audit_logs không có RLS; runAsPlatform chỉ để có client hợp lệ
  // (getTenantDb() fail-closed ngoài request). Ghi lỗi chỉ log warn, không
  // làm fail request.
  private async writeAudit(data: any): Promise<void> {
    try {
      await this.prisma.runAsPlatform((db) => db.systemAuditLog.create({ data }));
    } catch (err) {
      this.logger.warn(`Audit log write failed: ${(err as Error)?.message ?? err}`);
    }
  }
}

@Injectable()
export class TenantSchemaInterceptor implements NestInterceptor {
  constructor(
    private readonly prisma: PrismaService,
    private readonly reflector: Reflector,
  ) {}

  intercept(context: ExecutionContext, next: CallHandler): Observable<any> {
    const handler = context.getHandler();

    // Handler tự khai báo nó không được bọc transaction (upload S3/gọi mạng
    // dài): nó phải tự dùng runAsPlatform + lọc tenantId. Bọc transaction ở
    // đây sẽ giữ connection pool suốt thời gian chờ mạng.
    const skip = this.reflector.getAllAndOverride<boolean>(SKIP_TENANT_TRANSACTION, [
      handler,
      context.getClass(),
    ]);
    if (skip) {
      return next.handle();
    }

    const request = context.switchToHttp().getRequest();
    const user = request.user || {};
    const tenantId: string | undefined = user.tenant_id || request.tenantId;
    const schemaName: string | undefined =
      user.schemaName || user.schema_name || request.schemaName;

    // Platform/super-admin requests have no tenant context.
    if (!tenantId && (!schemaName || schemaName === 'public')) {
      return next.handle();
    }

    return defer(() =>
      from(
        this.prisma.runWithTenantRequest(tenantId, schemaName, () =>
          lastValueFrom(next.handle(), { defaultValue: undefined }),
        ),
      ),
    );
  }
}
