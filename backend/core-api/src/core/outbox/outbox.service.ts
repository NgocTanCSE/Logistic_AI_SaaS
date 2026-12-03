import { randomUUID } from 'crypto';
import { Injectable, Logger } from '@nestjs/common';
import { PrismaService } from '../prisma/prisma.service';

export type OutboxChannel = 'KAFKA' | 'WEBHOOK';

export interface OutboxMessage {
  channel: OutboxChannel;
  topic: string;
  payload: any;
}

/**
 * Ghi sự kiện nghiệp vụ vào outbox.
 *
 * Event được ghi CÙNG transaction với thay đổi dữ liệu, nên không bao giờ
 * xảy ra tình trạng "đơn hàng đã tạo nhưng event chưa phát" hoặc ngược lại.
 */
@Injectable()
export class OutboxService {
  private readonly logger = new Logger(OutboxService.name);

  constructor(private readonly prisma: PrismaService) {}

  /**
   * @param tx transaction đang chạy; nếu không truyền thì dùng transaction
   *             của request hiện tại (nếu có) để event nằm chung transaction.
   */
  async enqueue(message: OutboxMessage, tx?: any): Promise<void> {
    const store = this.prisma.currentTenant;
    const tenantId = store.tenantId ?? null;
    const body = message.payload ?? {};

    try {
      const client = tx ?? (store.tx ? this.prisma.getTenantDb() : null);

      if (client) {
        // Trong transaction của request: ghi cùng transaction để event không
        // lệch với dữ liệu nghiệp vụ. Bảng outbox là platform nên trên
        // PostgreSQL phải ghi đích danh `public` — nếu để Prisma bỏ trống
        // schema, search_path đang là schema tenant và event sẽ rơi vào bản
        // sao `outbox_events` của tenant, dispatcher (đọc public) không thấy.
        if (PrismaService.isSqlite) {
          await client.outboxEvent.create({
            data: {
              channel: message.channel,
              topic: message.topic,
              payload: body,
              tenantId,
            },
          });
        } else {
          await client.$executeRawUnsafe(
            `INSERT INTO public."outbox_events"
               ("id", "tenant_id", "channel", "topic", "payload", "status", "attempts", "created_at", "updated_at")
             VALUES ($1, $2, $3, $4, $5::jsonb, 'PENDING', 0, NOW(), NOW())`,
            randomUUID(),
            tenantId,
            message.channel,
            message.topic,
            JSON.stringify(body),
          );
        }
        return;
      }

      // Ngoài request (cron, worker, platform job): getTenantDb() fail-closed,
      // phải mở platform context tường minh. Bảng outbox thuộc lớp platform.
      await this.prisma.runAsPlatform(async (db) => {
        if (PrismaService.isSqlite) {
          await db.outboxEvent.create({
            data: {
              channel: message.channel,
              topic: message.topic,
              payload: body,
              tenantId,
            },
          });
          return;
        }
        await db.$executeRawUnsafe(
          `INSERT INTO public."outbox_events"
             ("id", "tenant_id", "channel", "topic", "payload", "status", "attempts", "created_at", "updated_at")
           VALUES ($1, $2, $3, $4, $5::jsonb, 'PENDING', 0, NOW(), NOW())`,
          randomUUID(),
          tenantId,
          message.channel,
          message.topic,
          JSON.stringify(body),
        );
      });
    } catch (error: any) {
      // Không được phép làm hỏng nghiệp vụ chỉ vì ghi outbox lỗi, nhưng phải
      // để lại dấu vết để cảnh báo.
      this.logger.error(
        `Failed to enqueue outbox event ${message.topic}: ${error?.message || error}`,
      );
      throw error;
    }
  }
}
