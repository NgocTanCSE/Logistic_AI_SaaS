import { Global, Module } from '@nestjs/common';
import { MetricsService } from './metrics.service';

/**
 * Global để MetricsController (IamModule) và RequestLoggingInterceptor /
 * HttpExceptionFilter (AppModule) dùng chung đúng một counter.
 */
@Global()
@Module({
  providers: [MetricsService],
  exports: [MetricsService],
})
export class MetricsModule {}
