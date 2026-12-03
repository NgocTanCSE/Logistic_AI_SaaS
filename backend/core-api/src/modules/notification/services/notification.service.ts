import { Injectable, Logger } from '@nestjs/common';
import { PrismaService } from '../../../core/prisma/prisma.service';
import { HttpService } from '@nestjs/axios';
import { firstValueFrom } from 'rxjs';
import { ProviderFactory } from '../providers/provider.factory';
import { NotificationGateway } from '../gateways/notification.gateway';

@Injectable()
export class NotificationService {
  private readonly logger = new Logger(NotificationService.name);

  constructor(
    private readonly prisma: PrismaService,
    private readonly httpService: HttpService,
    private readonly providerFactory: ProviderFactory,
    private readonly gateway: NotificationGateway,
  ) {}

  /**
   * Ghi log notification.
   *
   * `tenantId` là ngữ cảnh tuỳ chọn cho nơi gọi ngoài HTTP request (Kafka
   * consumer, worker) đã biết tenant; nơi gọi trong request giữ nguyên chữ ký
   * cũ và tenant được lấy từ context.
   */
  private async logNotification(
    userId: string,
    type: string,
    subject: string,
    body: string,
    tenantId?: string,
  ) {
    if (!userId) {
      this.logger.warn(`Cannot log notification: userId is missing (Type: ${type}, Subject: ${subject})`);
      return;
    }

    try {
      const store = this.prisma.currentTenant;
      const knownTenantId = tenantId ?? store.tenantId;

      // Trong HTTP request: ghi qua transaction của request để giữ tenant_id.
      // Khi đang ở platform context thì phải đi tiếp xuống nhánh runAsPlatform,
      // vì default tenant_id của bảng là NULL ngoài tenant scope.
      if (store.tx && !store.platform) {
        await this.prisma.getTenantDb().notification.create({
          data: {
            userId, type, title: subject, body,
            ...(knownTenantId ? { tenantId: knownTenantId } : {}),
          },
        });
        return;
      }

      // Ngoài request (consumer Kafka, worker): getTenantDb() fail-closed, phải
      // mở platform context tường minh. Notification có tenant_id NOT NULL nên
      // tra tenant sở hữu user để gán, không để default() trả NULL.
      await this.prisma.runAsPlatform(async (db) => {
        // Kafka event `delivery.completed` mang driverId chứ không phải userId;
        // notification được đọc theo userId nên phải quy đổi qua Driver.userId.
        let targetUserId = userId;
        let ownerTenantId = knownTenantId;

        const owner = await db.tenantUser.findFirst({
          where: { id: userId },
          select: { tenantId: true },
        });
        if (owner?.tenantId) {
          ownerTenantId = ownerTenantId ?? owner.tenantId;
        } else {
          const driver = await db.driver.findUnique({
            where: { id: userId },
            select: { userId: true, tenantId: true },
          });
          if (driver) {
            targetUserId = driver.userId;
            ownerTenantId = ownerTenantId ?? driver.tenantId;
          }
        }

        if (!ownerTenantId) {
          throw new Error(`Cannot resolve tenant for user ${userId}`);
        }
        await db.notification.create({
          data: { userId: targetUserId, tenantId: ownerTenantId, type, title: subject, body },
        });
      });
    } catch (error: any) {
      this.logger.error(`Failed to save notification to DB: ${error.message}`);
    }
  }

  async sendEmail(to: string, subject: string, body: string, userId?: string, tenantId?: string) {
    this.logger.log(`Sending Email to ${to}: [${subject}]`);

    const emailProvider = this.providerFactory.getEmailProvider();
    const sent = await emailProvider.send(to, subject, body);

    if (userId) {
      await this.logNotification(userId, 'EMAIL', subject, body, tenantId);
      this.gateway.sendToUser(userId, 'notification', {
        type: 'EMAIL',
        title: subject,
        body,
        timestamp: new Date().toISOString(),
      });
    }

    return {
      success: sent,
      provider: process.env.EMAIL_PROVIDER || 'console',
      simulated: !this.providerFactory.isConfigured('email'),
    };
  }

  async sendSms(phone: string, message: string, userId?: string, tenantId?: string) {
    this.logger.log(`Sending SMS to ${phone}: ${message}`);

    const smsProvider = this.providerFactory.getSmsProvider();
    const sent = await smsProvider.send(phone, message);

    if (userId) {
      await this.logNotification(userId, 'SMS', 'SMS Notification', message, tenantId);
      this.gateway.sendToUser(userId, 'notification', {
        type: 'SMS',
        title: 'SMS Notification',
        body: message,
        timestamp: new Date().toISOString(),
      });
    }

    return {
      success: sent,
      provider: process.env.SMS_PROVIDER || 'console',
      simulated: !this.providerFactory.isConfigured('sms'),
    };
  }

  async sendPush(userId: string, title: string, body: string, tenantId?: string) {
    this.logger.log(`Sending Push to User ${userId}: ${title}`);

    const pushProvider = this.providerFactory.getPushProvider();
    const sent = await pushProvider.send(userId, title, body);
    await this.logNotification(userId, 'PUSH', title, body, tenantId);

    this.gateway.sendToUser(userId, 'notification', {
      type: 'PUSH',
      title,
      body,
      timestamp: new Date().toISOString(),
    });

    return {
      success: sent,
      provider: process.env.PUSH_PROVIDER || 'console',
      simulated: !this.providerFactory.isConfigured('push'),
    };
  }

  async triggerWebhook(url: string, event: string, payload: any, secretToken?: string) {
    const webhookServiceUrl = process.env.WEBHOOK_SERVICE_URL || 'http://webhook-service:8092';
    this.logger.log(`Triggering external webhook: ${event} -> ${url}`);

    try {
      const response = await firstValueFrom(
        this.httpService.post(`${webhookServiceUrl}/deliver`, {
          url,
          event,
          secretToken,
          body: payload,
        })
      );
      return response.status >= 200 && response.status < 300;
    } catch (error: any) {
      this.logger.error(`Webhook delivery failed: ${error.message}`);
      return false;
    }
  }
}
