import { Injectable, Inject, Logger, OnModuleInit, Optional } from '@nestjs/common';
import { ClientKafka } from '@nestjs/microservices';
import { lastValueFrom } from 'rxjs';

/**
 * Producer Kafka dùng chung (module Orders + outbox dispatcher).
 *
 * `ClientKafka.emit` trả Observable: nếu không subscribe/await thì message
 * KHÔNG được gửi đi. Vì vậy emit là async và ném lỗi khi Kafka chưa kết nối —
 * outbox sẽ giữ event và retry, thay vì buffer im lặng trong RAM.
 */
@Injectable()
export class KafkaEventService implements OnModuleInit {
  private readonly logger = new Logger('KafkaEventService');
  private connected = false;

  constructor(
    @Optional() @Inject('KAFKA_SERVICE') private readonly kafkaClient: ClientKafka | null,
  ) {}

  async onModuleInit() {
    if (!this.kafkaClient) {
      this.logger.warn('Kafka client not registered. Events will fail and be retried by outbox.');
      return;
    }
    try {
      await this.kafkaClient.connect();
      this.connected = true;
      this.logger.log('Kafka producer connected');
    } catch (e) {
      const msg = e instanceof Error ? e.message : 'Unknown error';
      this.logger.warn(`Failed to connect to Kafka: ${msg}. Events will be retried by outbox.`);
    }
  }

  async emit(topic: string, message: any): Promise<void> {
    if (!this.kafkaClient || !this.connected) {
      throw new Error('Kafka not connected');
    }

    const payload = JSON.stringify(message);
    try {
      await lastValueFrom(this.kafkaClient.emit(topic, payload));
    } catch (e) {
      const msg = e instanceof Error ? e.message : 'Unknown error';
      this.logger.error(`Kafka emit failed for topic ${topic}: ${msg}`);
      throw e;
    }
  }

  isConnected(): boolean {
    return this.connected && !!this.kafkaClient;
  }
}
