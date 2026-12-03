import { Injectable } from '@nestjs/common';

/**
 * Bộ đếm metrics dùng chung cho interceptor (request) và filter (error).
 *
 * Trước đây MetricsController tự giữ bộ đếm nhưng RequestLoggingInterceptor
 * được `new` trong main.ts nên mỗi lần gọi là một instance khác nhau — số
 * request luôn bằng 0. Gom về service singleton để cả hai nơi dùng chung.
 */
@Injectable()
export class MetricsService {
  private requestCount = 0;
  private errorCount = 0;
  private readonly startTime = Date.now();

  incrementRequests(): void {
    this.requestCount++;
  }

  incrementErrors(): void {
    this.errorCount++;
  }

  render(): string {
    const uptime = (Date.now() - this.startTime) / 1000;
    const memUsage = process.memoryUsage();

    return `
# HELP smartlogi_uptime_seconds Uptime in seconds
# TYPE smartlogi_uptime_seconds gauge
smartlogi_uptime_seconds ${uptime}

# HELP smartlogi_memory_rss_bytes Resident Set Size in bytes
# TYPE smartlogi_memory_rss_bytes gauge
smartlogi_memory_rss_bytes ${memUsage.rss}

# HELP smartlogi_memory_heap_used_bytes Heap used in bytes
# TYPE smartlogi_memory_heap_used_bytes gauge
smartlogi_memory_heap_used_bytes ${memUsage.heapUsed}

# HELP smartlogi_memory_heap_total_bytes Heap total in bytes
# TYPE smartlogi_memory_heap_total_bytes gauge
smartlogi_memory_heap_total_bytes ${memUsage.heapTotal}

# HELP smartlogi_requests_total Total number of requests
# TYPE smartlogi_requests_total counter
smartlogi_requests_total ${this.requestCount}

# HELP smartlogi_errors_total Total number of errors
# TYPE smartlogi_errors_total counter
smartlogi_errors_total ${this.errorCount}
`.trim();
  }
}
