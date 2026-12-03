import { Injectable, CanActivate, ExecutionContext, UnauthorizedException, Logger } from '@nestjs/common';
import { Request } from 'express';
import { getJwtSecret } from '../config/services.config';
import { isPublicPath, verifyBearerToken } from '../auth/token-verifier';

/**
 * Phân quyền KHÔNG nằm ở gateway. Gateway chỉ verify chữ ký JWT rồi chuyển tiếp;
 * quyền thật do PermissionsGuard trong core-api quyết định theo bảng
 * `packages/shared-types/src/role-permission-map.ts`. Trước đây file này giữ
 * một bảng quyền riêng không được dùng ở đâu, chỉ tạo thêm nguồn sai lệch.
 */

@Injectable()
export class JwtGatewayGuard implements CanActivate {
  private readonly logger = new Logger(JwtGatewayGuard.name);
  private readonly jwtSecret: string;

  constructor() {
    try {
      this.jwtSecret = getJwtSecret();
    } catch (error) {
      this.logger.error('JWT_SECRET is not configured. Set JWT_SECRET environment variable.');
      throw error;
    }
  }

  canActivate(context: ExecutionContext): boolean {
    const request = context.switchToHttp().getRequest<Request>();
    const path = request.originalUrl;

    if (isPublicPath(path)) {
      return true;
    }

    const result = verifyBearerToken(request);
    if (!result.ok) {
      throw new UnauthorizedException(
        result.reason === 'missing'
          ? 'Missing or invalid authorization header'
          : 'Invalid or expired token',
      );
    }

    (request as any).user = result.user;
    return true;
  }
}
