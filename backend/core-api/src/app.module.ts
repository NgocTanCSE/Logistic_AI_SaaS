import { MiddlewareConsumer, Module, NestModule } from '@nestjs/common';
import { CacheModule } from '@nestjs/cache-manager';
import { ThrottlerModule, ThrottlerGuard } from '@nestjs/throttler';
import { APP_FILTER, APP_INTERCEPTOR, APP_GUARD, Reflector } from '@nestjs/core';
import { PermissionsGuard } from 'shared-types';

import { PrismaModule } from './core/prisma/prisma.module';
import { KafkaModule } from './core/kafka/kafka.module';
import { OutboxModule } from './core/outbox/outbox.module';
import { CoreAuthModule } from './core/auth/auth.module';
import { MetricsModule } from './core/http/metrics.module';
import { LoggerMiddleware } from './core/tenant/logger.middleware';
import { TenantMiddleware } from './core/tenant/tenant.middleware';
import { HttpExceptionFilter } from './core/http/http-exception.filter';
import { RequestLoggingInterceptor } from './core/http/request-logging.interceptor';
import {
  AuditLogInterceptor,
  TenantSchemaInterceptor,
} from './core/tenant/audit-log.interceptor';

import { IamModule } from './modules/iam/iam.module';
import { WmsModule } from './modules/wms/wms.module';
import { OrdersModule } from './modules/orders/orders.module';
import { LogisticsModule } from './modules/logistics/logistics.module';
import { CustomerModule } from './modules/customer/customer.module';
import { NotificationModule } from './modules/notification/notification.module';

/**
 * core-api: modular monolith của SmartLogi.
 *
 * Mỗi service cũ trở thành một module trong `src/modules`. Các route giữ
 * nguyên đường dẫn `/api/v1/*` để gateway và portal không phải đổi.
 */
@Module({
  imports: [
    // isGlobal: các module (Customer/WMS/...) dùng CacheInterceptor nhưng không
    // import CacheModule riêng.
    CacheModule.register({ ttl: 300000, isGlobal: true }),
    ThrottlerModule.forRoot([
      {
        ttl: 60000,
        // 600/phút: portal gọi song song nhiều bảng khi mở dashboard; 10/phút
        // làm cả trang bị 429 ngay sau vài lần tải lại.
        limit: 600,
      },
      {
        name: 'auth',
        ttl: 60000,
        limit: 10,
      },
    ]),
    PrismaModule,
    CoreAuthModule,
    MetricsModule,
    KafkaModule,
    OutboxModule,
    IamModule,
    WmsModule,
    OrdersModule,
    LogisticsModule,
    CustomerModule,
    NotificationModule,
  ],
  providers: [
    Reflector,
    PermissionsGuard,
    // Đăng ký qua DI (không `new` trong main.ts) để MetricsService dùng chung.
    {
      provide: APP_FILTER,
      useClass: HttpExceptionFilter,
    },
    {
      provide: APP_INTERCEPTOR,
      useClass: RequestLoggingInterceptor,
    },
    // Thứ tự QUAN TRỌNG: interceptor đăng ký trước là lớp NGOÀI cùng.
    // AuditLogInterceptor phải đứng TRƯỚC TenantSchemaInterceptor: tap của audit
    // chạy SAU khi transaction tenant commit. Nếu đổi ngược thứ tự, audit ghi
    // SUCCESS ngay bên trong transaction và dư SUCCESS dù transaction rollback.
    {
      provide: APP_INTERCEPTOR,
      useClass: AuditLogInterceptor,
    },
    {
      provide: APP_INTERCEPTOR,
      useClass: TenantSchemaInterceptor,
    },
    {
      provide: APP_GUARD,
      useClass: ThrottlerGuard,
    },
  ],
})
export class AppModule implements NestModule {
  configure(consumer: MiddlewareConsumer) {
    consumer.apply(LoggerMiddleware, TenantMiddleware).forRoutes('*');
  }
}
