import { Controller, Get, Param, Query, NotFoundException, UseInterceptors } from "@nestjs/common";
import { CacheInterceptor } from "@nestjs/cache-manager";
import { Throttle } from "@nestjs/throttler";
import { PrismaService } from "../../../core/prisma/prisma.service";
import { VerifyTrackingDto } from "../dtos/verify-tracking.dto";
import { ApiTags } from "@nestjs/swagger";

@ApiTags('Public Tracking')
@Controller("public")
export class PublicTrackingController {
  constructor(private readonly prisma: PrismaService) {}

  @Get("track/:trackingCode")
  @UseInterceptors(CacheInterceptor)
  @Throttle({ default: { limit: 20, ttl: 60000 } })
  async track(@Param("trackingCode") trackingCode: string) {
    // Public tracking is a cross-tenant lookup: the visitor only knows the
    // tracking code, not the tenant. It therefore runs on the platform path
    // (row-level security lifted) instead of a tenant scope.
    const order = await this.prisma.runAsPlatform<any>((db) =>
      db.order.findUnique({
        where: { trackingCode },
        include: { events: { orderBy: { timestamp: "desc" } } }
      }),
    );

    if (!order) {
      throw new NotFoundException("Order not found");
    }

    return {
      trackingCode: order.trackingCode,
      status: order.status,
      recipientName: order.recipientName ? order.recipientName.substring(0, 1) + "***" : "***",
      shippingFee: order.shippingFee,
      events: order.events,
    };
  }

  @Get("verify/:trackingCode")
  @Throttle({ default: { limit: 10, ttl: 60000 } })
  async verify(
    @Param("trackingCode") trackingCode: string,
    @Query() query: VerifyTrackingDto,
  ) {
    // Route này KHÔNG cache: cache key mặc định chỉ là URL (không gồm `last4`),
    // nên người gọi sau có thể nhận lại ảnh chữ ký đã xác minh của người trước.
    const { order, delivery } = await this.prisma.runAsPlatform<any>(async (db) => {
      const found = await db.order.findUnique({
        where: { trackingCode },
      });
      if (!found) {
        return { order: null, delivery: null };
      }
      const deliveries = await db.delivery.findMany({
        where: { orderId: found.id },
        orderBy: { syncVersion: "desc" },
        take: 1
      });
      return { order: found, delivery: deliveries[0] ?? null };
    });

    // Xác minh bằng 4 số cuối điện thoại người nhận. Sai thì trả cùng một lỗi
    // với "không tìm thấy" để không ai dò được mã vận đơn hợp lệ.
    if (!order || !order.recipientPhone?.endsWith(query.last4)) {
      throw new NotFoundException("Order not found");
    }

    if (!delivery) {
      return { ok: false, message: "No delivery info found" };
    }

    // Chỉ trả bằng chứng giao hàng (POD, toạ độ check-in) sau khi đã khớp.
    return {
      ok: true,
      podImageUrl: delivery.podImageUrl,
      podSignatureUrl: delivery.podSignatureUrl,
      checkinLat: delivery.checkinLat,
      checkinLng: delivery.checkinLng,
      status: delivery.status,
    };
  }
}

@Controller("track")
@UseInterceptors(CacheInterceptor)
export class TrackingController {
  constructor(private readonly prisma: PrismaService) {}

  @Get(":trackingCode")
  @Throttle({ default: { limit: 20, ttl: 60000 } })
  async track(@Param("trackingCode") trackingCode: string) {
    const order = await this.prisma.runAsPlatform<any>((db) =>
      db.order.findUnique({
        where: { trackingCode },
        include: { events: { orderBy: { timestamp: "desc" } } }
      }),
    );

    if (!order) {
      throw new NotFoundException("Order not found");
    }

    return {
      trackingCode: order.trackingCode,
      status: order.status,
      recipientName: order.recipientName ? order.recipientName.substring(0, 1) + "***" : "***",
      shippingFee: order.shippingFee,
      events: order.events,
    };
  }
}
