import { Controller, Post, Get, Put, Body, Request, UseGuards, BadRequestException, InternalServerErrorException } from "@nestjs/common";
import { IsString, IsArray } from "class-validator";
import { NotificationService } from "../services/notification.service";
import { PrismaService } from "../../../core/prisma/prisma.service";
import { JwtAuthGuard } from "../../../core/auth/jwt-auth.guard";
import { Permissions, PermissionsGuard, RequirePermissions } from "shared-types";
import { ApiTags } from "@nestjs/swagger";

class SendNotificationDto {
  @IsString()
  type!: string;

  payload: any;
}

class MarkAsReadDto {
  @IsArray()
  notificationIds!: string[];
}

@ApiTags('Notifications')
@Controller("notifications")
@UseGuards(JwtAuthGuard, PermissionsGuard)
export class NotificationsController {
  constructor(
    private readonly notificationService: NotificationService,
    private readonly prisma: PrismaService
  ) {}

  @Post("send")
  // Gửi thông báo là thao tác quản trị; trước đây chỉ cần JWT nên mọi tài khoản
  // gửi được email/SMS/push tuỳ ý.
  @RequirePermissions(Permissions.NotificationsRead)
  async sendNotification(@Body() body: SendNotificationDto) {
    try {
      // `WEBHOOK` nhận URL tuỳ ý từ body = SSRF vào mạng nội bộ/metadata cloud.
      // Webhook nghiệp vụ đi qua webhook-service + outbox, không qua route này.
      if (body.type === "WEBHOOK") {
        throw new BadRequestException(
          "Webhook được gửi qua webhook-service, không nhận URL tuỳ ý ở endpoint này.",
        );
      }

      if (body.type === "EMAIL") {
        return await this.notificationService.sendEmail(body.payload.to, body.payload.subject, body.payload.body, body.payload.userId);
      }
      else if (body.type === "SMS") {
        return await this.notificationService.sendSms(body.payload.phone, body.payload.message, body.payload.userId);
      }
      else if (body.type === "PUSH") {
        return await this.notificationService.sendPush(body.payload.userId, body.payload.title, body.payload.body);
      }

      return { ok: false, error: "Unsupported notification type" };
    } catch (error) {
      if (error instanceof BadRequestException) throw error;
      throw new InternalServerErrorException("Failed to send notification");
    }
  }

  @Get()
  async getMyNotifications(@Request() req: any) {
    const userId = req.user?.sub;
    if (!userId) {
      throw new BadRequestException("Missing user context in token");
    }

    try {
      const notifications = await this.prisma.getTenantDb().notification.findMany({
        where: { userId },
        orderBy: { createdAt: 'desc' },
        take: 50
      });

      return { ok: true, data: notifications };
    } catch (error) {
      throw new InternalServerErrorException("Failed to fetch notifications");
    }
  }

  @Get("unread-count")
  async getUnreadCount(@Request() req: any) {
    const userId = req.user?.sub;
    if (!userId) {
      throw new BadRequestException("Missing user context in token");
    }

    try {
      const count = await this.prisma.getTenantDb().notification.count({
        where: { userId, isRead: false }
      });

      return { ok: true, count };
    } catch (error) {
      throw new InternalServerErrorException("Failed to fetch unread count");
    }
  }

  @Put("read")
  async markAsRead(@Body() body: MarkAsReadDto, @Request() req: any) {
    const userId = req.user?.sub;
    if (!userId) {
      throw new BadRequestException("Missing user context in token");
    }

    if (!body.notificationIds || body.notificationIds.length === 0) {
      throw new BadRequestException("notificationIds array is required");
    }

    try {
      const result = await this.prisma.getTenantDb().notification.updateMany({
        where: {
          id: { in: body.notificationIds },
          userId: userId
        },
        data: {
          isRead: true,
          readAt: new Date()
        }
      });

      return { ok: true, message: `Marked ${result.count} notifications as read` };
    } catch (error) {
      throw new InternalServerErrorException("Failed to mark notifications as read");
    }
  }

  @Put("read-all")
  async markAllAsRead(@Request() req: any) {
    const userId = req.user?.sub;
    if (!userId) {
      throw new BadRequestException("Missing user context in token");
    }

    try {
      const result = await this.prisma.getTenantDb().notification.updateMany({
        where: { userId, isRead: false },
        data: {
          isRead: true,
          readAt: new Date()
        }
      });

      return { ok: true, message: `Marked ${result.count} notifications as read` };
    } catch (error) {
      throw new InternalServerErrorException("Failed to mark all notifications as read");
    }
  }
}
