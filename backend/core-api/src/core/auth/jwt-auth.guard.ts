import {
  Injectable,
  CanActivate,
  ExecutionContext,
  UnauthorizedException,
  ServiceUnavailableException,
  Logger,
} from '@nestjs/common';
import { jwtSecret } from 'shared-types';
import { JwtService } from '@nestjs/jwt';
import { PrismaService } from '../prisma/prisma.service';

@Injectable()
export class JwtAuthGuard implements CanActivate {
  private readonly logger = new Logger(JwtAuthGuard.name);
  private jwtService: JwtService;

  constructor(private readonly prisma: PrismaService) {
    this.jwtService = new JwtService({ secret: jwtSecret() });
  }

  async canActivate(context: ExecutionContext): Promise<boolean> {
    const request = context.switchToHttp().getRequest();
    const authHeader = request.headers.authorization;

    if (!authHeader) {
      throw new UnauthorizedException('Missing authorization header');
    }

    const [type, token] = authHeader.split(' ');
    if (type !== 'Bearer' || !token) {
      throw new UnauthorizedException('Invalid authorization header format');
    }

    // Tách lỗi verify token khỏi lỗi hạ tầng: nếu DB lỗi mà vẫn trả 401 thì FE
    // sẽ xoá token và đăng nhập lại liên tục dù token còn hạn.
    let payload: any;
    try {
      payload = await this.jwtService.verifyAsync(token);
    } catch (e: any) {
      this.logger.warn(`JWT verification failed: ${e?.message || 'unknown'}`);
      throw new UnauthorizedException('Invalid token');
    }

    if (!payload || !payload.sub) {
      throw new UnauthorizedException('Invalid token payload');
    }

    if (payload.tenant_id) {
      let tenant: any;
      try {
        tenant = await this.prisma.tenant.findUnique({
          where: { id: payload.tenant_id },
        });
      } catch (e: any) {
        this.logger.warn(
          `Tenant lookup failed for tenant ${payload.tenant_id}: ${e?.message || 'unknown'}`,
        );
        throw new ServiceUnavailableException('Authentication temporarily unavailable');
      }

      if (!tenant || tenant.status !== 'ACTIVE') {
        throw new UnauthorizedException('Tenant is inactive or deleted');
      }
    }

    request.user = { ...payload, schemaName: payload.schema_name || 'public' };
    return true;
  }
}
