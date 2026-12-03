import { Controller, Post, Body, UseGuards, Logger } from "@nestjs/common";
import { JwtAuthGuard } from "../../../core/auth/jwt-auth.guard";
import { PermissionsGuard, RequirePermissions, Permissions } from "shared-types";
import { PrismaService } from "../../../core/prisma/prisma.service";
import { HttpService } from "@nestjs/axios";
import { firstValueFrom } from "rxjs";
import { ApiTags } from "@nestjs/swagger";

@ApiTags("Tracking")
@Controller("tracking")
@UseGuards(JwtAuthGuard, PermissionsGuard)
export class TrackingController {
  private readonly logger = new Logger(TrackingController.name);

  constructor(
    private readonly prisma: PrismaService,
    private readonly httpService: HttpService
  ) {}

  @Post("events")
  @RequirePermissions(Permissions.OrdersCreate)
  async addEvent(@Body() body: { orderId: string, status: string, location: string, description: string }) {
    // Webhook phải gọi SAU transaction, không gọi bên trong $transaction:
    // HTTP ngoài giữ connection pool suốt thời gian chờ, và nếu transaction
    // rollback thì webhook đã gửi sai dữ liệu rồi.
    const result = await this.prisma.getTenantDb().$transaction(async (tx: any) => {
      // 1. Tạo sự kiện tracking
      const event = await tx.orderTrackingEvent.create({ data: body });

      // 2. Cập nhật trạng thái đơn hàng
      const order = await tx.order.update({
        where: { id: body.orderId },
        data: { status: body.status }
      });

      return { event, clientId: order.clientId };
    });

    // Gọi webhook sau khi transaction commit; await + try/catch vì lỗi
    // webhook không được làm fail request đã ghi thành công.
    try {
      await this.dispatchWebhooks(result.clientId, result.event);
    } catch (error: any) {
      this.logger.warn(`Webhook dispatch failed for order ${body.orderId}: ${error.message}`);
    }

    return result.event;
  }

  private async dispatchWebhooks(clientId: string, event: any) {
    if (!clientId) return;

    // Tìm các webhook đăng ký cho client này
    const webhooks = await this.prisma.getTenantDb().clientWebhook.findMany({
      where: { clientId, isActive: true }
    });

    for (const webhook of webhooks) {
      // Kiểm tra sự kiện có nằm trong danh sách đăng ký không
      if (webhook.events.includes(event.status) || webhook.events.includes('*')) {
        try {
          this.logger.log(`Dispatching webhook to ${webhook.url} for Order ${event.orderId}`);

          // Gọi request HTTP thực tế
          await firstValueFrom(
            this.httpService.post(webhook.url, {
              trackingCode: event.orderId, // Nên dùng trackingCode từ order thay vì orderId
              status: event.status,
              location: event.location,
              description: event.description,
              timestamp: event.timestamp
            }, {
              headers: { 'X-SLG-Signature': webhook.secretToken || 'unsigned' }
            })
          );
        } catch (error: any) {
          this.logger.error(`Webhook dispatch failed for ${webhook.url}: ${error.message}`);
          // Trong thực tế nên lưu vào bảng WebhookLogs để retry
        }
      }
    }
  }
}
