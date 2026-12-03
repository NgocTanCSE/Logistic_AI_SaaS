import { Controller, Get, Post, Patch, Body, Param, Query, UseGuards, InternalServerErrorException, NotFoundException, BadRequestException, Logger } from "@nestjs/common";
import { IsString, IsNumber, IsOptional, IsArray, ValidateNested, Min } from "class-validator";
import { Type } from "class-transformer";
import { JwtAuthGuard } from "../../../core/auth/jwt-auth.guard";
import { PermissionsGuard, RequirePermissions, Permissions } from "shared-types";
import { PrismaService } from "../../../core/prisma/prisma.service";
import { OutboxService } from '../../../core/outbox/outbox.service';
import { generateTrackingCode } from '../../../core/utils/tracking-code';
import { ApiTags } from "@nestjs/swagger";

class OrderItemDto {
  @IsString()
  productId!: string;

  @IsNumber()
  @Min(1)
  quantity!: number;
}

class AdvanceStatusDto {
  @IsString()
  status!: string;

  @IsOptional()
  @IsString()
  label?: string;
}

class AssignTripDto {
  @IsArray()
  @IsString({ each: true })
  orderIds!: string[];

  @IsString()
  tripId!: string;
}

class PartialShipmentDto {
  @IsString()
  note!: string;
}

class RescheduleDto {
  @IsString()
  promisedAt!: string;

  @IsOptional()
  @IsString()
  reason?: string;
}

class CreateOrderDto {
  @IsOptional()
  @IsString()
  clientId?: string;

  @IsOptional()
  @IsString()
  clientOrderRef?: string;

  @IsString()
  recipientName!: string;

  @IsString()
  recipientPhone!: string;

  @IsString()
  recipientAddress!: string;

  @IsOptional()
  @IsNumber()
  @Min(0)
  codAmount?: number;

  @IsOptional()
  @IsNumber()
  @Min(0)
  shippingFee?: number;

  @IsArray()
  @ValidateNested({ each: true })
  @Type(() => OrderItemDto)
  items!: OrderItemDto[];
}

@ApiTags("Orders")
@Controller("orders")
@UseGuards(JwtAuthGuard, PermissionsGuard)
export class OrdersController {
  private readonly logger = new Logger('OrdersController');

  constructor(
    private readonly prisma: PrismaService,
    private readonly outbox: OutboxService,
  ) {}

  @Post()
  @RequirePermissions(Permissions.OrdersCreate)
  async createOrder(@Body() body: CreateOrderDto) {
    if (!body.items || body.items.length === 0) {
      throw new BadRequestException("Order must have at least one item");
    }

    // Mã tracking phải duy nhất toàn cục và không đoán được (khách chỉ có
    // mã để tra cứu) => 6 ký tự base32 thay vì 5 chữ số.
    const trackingCode = generateTrackingCode();

    try {
      const createdOrder = await this.prisma.getTenantDb().$transaction(async (tx: any) => {
        const order = await tx.order.create({
          data: {
            trackingCode,
            clientId: body.clientId,
            clientOrderRef: body.clientOrderRef,
            status: "NEW",
            recipientName: body.recipientName,
            recipientPhone: body.recipientPhone,
            recipientAddress: body.recipientAddress,
            codAmount: body.codAmount || 0,
            shippingFee: body.shippingFee || 0,
            items: {
              create: body.items
            }
          }
        });

        await tx.orderTrackingEvent.create({
          data: {
            orderId: order.id,
            status: 'NEW',
            location: 'System',
            description: 'Order created via API',
          }
        });

        // Outbox: event được ghi trong cùng transaction với đơn hàng. Worker
        // gửi đi sau khi commit nên không bao giờ có event cho đơn hàng đã
        // rollback, và cũng không mất event khi commit thành công.
        await this.outbox.enqueue(
          {
            channel: 'KAFKA',
            topic: 'order.created',
            payload: {
              id: order.id,
              trackingCode: order.trackingCode,
              clientId: order.clientId,
              status: order.status,
              recipientName: order.recipientName,
              shippingFee: order.shippingFee,
              createdAt: order.createdAt,
            },
          },
          tx,
        );

        return order;
      });

      return createdOrder;
    } catch (error) {
      this.logger.error(`Failed to create order: ${error instanceof Error ? error.message : 'Unknown'}`);
      throw new InternalServerErrorException('Failed to create order');
    }
  }

  @Get()
  @RequirePermissions(Permissions.OrdersRead)
  async listOrders(
    @Query("page") page: number = 1,
    @Query("limit") limit: number = 20,
    @Query("status") status?: string,
    @Query("search") search?: string,
  ) {
    try {
      const skip = (Number(page || 1) - 1) * Number(limit || 20);
      const take = Number(limit || 20);

      const where: any = {};
      if (status) where.status = status;
      if (search) {
        where.OR = [
          { trackingCode: { contains: search, mode: "insensitive" } },
          { recipientName: { contains: search, mode: "insensitive" } },
          { recipientPhone: { contains: search } },
        ];
      }

      const [data, total] = await Promise.all([
        this.prisma.getTenantDb().order.findMany({
          where,
          skip,
          take,
          include: {
            items: { include: { product: { select: { sku: true, name: true, weightKg: true, volumeCbm: true } } } },
            client: { select: { id: true, name: true } },
          },
          orderBy: { createdAt: "desc" },
        }),
        this.prisma.getTenantDb().order.count({ where }),
      ]);

      return {
        data,
        meta: {
          total,
          page: Number(page || 1),
          limit: take,
          totalPages: Math.ceil(total / take),
        },
      };
    } catch (error) {
      this.logger.error(`Failed to fetch orders: ${error instanceof Error ? error.message : JSON.stringify(error)}`);
      throw new InternalServerErrorException("Failed to fetch orders");
    }
  }

  @Get(":id")
  @RequirePermissions(Permissions.OrdersRead)
  async getOrder(@Param("id") id: string) {
    try {
      const order = await this.prisma.getTenantDb().order.findUnique({
        where: { id },
        include: {
          items: { include: { product: { select: { sku: true, name: true, weightKg: true, volumeCbm: true } } } },
          client: { select: { id: true, name: true } },
          events: { orderBy: { timestamp: "desc" } },
        },
      });
      if (!order) throw new NotFoundException(`Order ${id} not found`);
      return order;
    } catch (error) {
      if (error instanceof NotFoundException) throw error;
      throw new InternalServerErrorException("Failed to fetch order");
    }
  }

  @Patch(":id")
  @RequirePermissions(Permissions.OrdersCreate)
  async updateOrder(
    @Param("id") id: string,
    @Body() body: { recipientName?: string; recipientPhone?: string; recipientAddress?: string; codAmount?: number; shippingFee?: number; notes?: string },
  ) {
    try {
      const order = await this.prisma.getTenantDb().order.findUnique({ where: { id } });
      if (!order) throw new NotFoundException(`Order ${id} not found`);
      const updated = await this.prisma.getTenantDb().order.update({
        where: { id },
        data: body,
      });
      await this.outbox.enqueue({
        channel: 'KAFKA',
        topic: 'order.updated',
        payload: updated,
      });
      return updated;
    } catch (error) {
      if (error instanceof NotFoundException) throw error;
      throw new InternalServerErrorException("Failed to update order");
    }
  }

  @Post(":id/cancel")
  @RequirePermissions(Permissions.OrdersCreate)
  async cancelOrder(@Param("id") id: string) {
    try {
      const order = await this.prisma.getTenantDb().order.findUnique({ where: { id } });
      if (!order) throw new NotFoundException(`Order ${id} not found`);
      const cancelled = await this.prisma.getTenantDb().order.update({
        where: { id },
        data: { status: 'CANCELLED' }
      });
      await this.outbox.enqueue({
        channel: 'KAFKA',
        topic: 'order.cancelled',
        payload: cancelled,
      });
      return cancelled;
    } catch (error) {
      if (error instanceof NotFoundException) throw error;
      throw new InternalServerErrorException("Failed to cancel order");
    }
  }

  @Get(":id/tracking")
  @RequirePermissions(Permissions.OrdersRead)
  async getTracking(@Param("id") id: string) {
    try {
      const order = await this.prisma.getTenantDb().order.findUnique({
        where: { id },
        select: { id: true }
      });

      if (!order) {
        throw new NotFoundException(`Order with ID ${id} not found.`);
      }

      return this.prisma.getTenantDb().orderTrackingEvent.findMany({ 
        where: { orderId: id }, 
        orderBy: { timestamp: 'desc' } 
      });
    } catch (error) {
      if (error instanceof NotFoundException) throw error;
      throw new InternalServerErrorException("Failed to fetch tracking");
    }
  }

  /** Tra cứu trong tenant scope theo mã vận đơn (route riêng, không phải public). */
  @Get("track/:code")
  @RequirePermissions(Permissions.OrdersRead)
  async byTrackingCode(@Param("code") code: string) {
    const order = await this.prisma.getTenantDb().order.findUnique({
      where: { trackingCode: code },
      include: {
        items: { include: { product: { select: { sku: true, name: true, weightKg: true, volumeCbm: true } } } },
        client: { select: { id: true, name: true } },
        events: { orderBy: { timestamp: "desc" } },
      },
    });
    if (!order) throw new NotFoundException(`Order ${code} not found`);
    return order;
  }

  /**
   * Chuyển trạng thái đơn. Chỉ cho phép tiến, không lùi; trạng thái kết thúc
   * thì dừng. Ghi một OrderTrackingEvent để timeline của portal có dữ liệu thật.
   */
  @Post(":id/status")
  @RequirePermissions(Permissions.OrdersCreate)
  async advanceStatus(
    @Param("id") id: string,
    @Body() body: AdvanceStatusDto,
  ) {
    // Cùng bảng chuyển trạng thái với portal (`NEXT_STATUS` trong trang đơn).
    // Chỉ cho phép đúng các cạnh này, cộng với CANCELLED từ trạng thái chưa giao.
    const transitions: Record<string, string[]> = {
      NEW: ["UNASSIGNED", "CANCELLED"],
      UNASSIGNED: ["PENDING_PICKUP", "CANCELLED"],
      PENDING_PICKUP: ["PICKING", "CANCELLED"],
      PICKING: ["PACKED"],
      PACKED: ["IN_TRANSIT"],
      IN_TRANSIT: ["OUT_FOR_DELIVERY", "FAILED"],
      OUT_FOR_DELIVERY: ["DELIVERED", "FAILED"],
      FAILED: ["RETURN_REQUESTED"],
      RETURN_REQUESTED: ["RETURNED"],
    };
    const terminal = ["DELIVERED", "RETURNED", "CANCELLED"];

    return this.prisma.getTenantDb().$transaction(async (tx: any) => {
      const order = await tx.order.findUnique({ where: { id } });
      if (!order) throw new NotFoundException(`Order ${id} not found`);
      if (terminal.includes(order.status)) {
        throw new BadRequestException("Order already reached a terminal status");
      }

      const allowed = transitions[order.status] ?? [];
      if (!allowed.includes(body.status)) {
        throw new BadRequestException(
          `Cannot move order from ${order.status} to ${body.status}`,
        );
      }

      const updated = await tx.order.update({
        where: { id },
        data: {
          status: body.status,
          ...(body.status === "DELIVERED" ? { actualDeliveryTime: new Date() } : {}),
        },
      });

      await tx.orderTrackingEvent.create({
        data: {
          orderId: id,
          status: body.status,
          location: "Tenant portal",
          description: body.label || `Order moved to ${body.status}`,
        },
      });

      await this.outbox.enqueue(
        {
          channel: 'KAFKA',
          topic: 'order.status_changed',
          payload: { id: updated.id, trackingCode: updated.trackingCode, status: updated.status },
        },
        tx,
      );

      return updated;
    });
  }

  @Post("assign-trip")
  @RequirePermissions(Permissions.TripsDispatch)
  async assignTrip(@Body() body: AssignTripDto) {
    return this.prisma.getTenantDb().$transaction(async (tx: any) => {
      const trip = await tx.trip.findUnique({ where: { id: body.tripId } });
      if (!trip) throw new NotFoundException(`Trip ${body.tripId} not found`);

      const orders = await tx.order.findMany({
        where: { id: { in: body.orderIds } },
        select: { id: true },
      });
      if (orders.length !== body.orderIds.length) {
        throw new NotFoundException("Some orders were not found in this tenant");
      }

      await tx.order.updateMany({
        where: { id: { in: body.orderIds } },
        data: { driverId: trip.driverId, status: "UNASSIGNED" },
      });

      return { ok: true, assigned: orders.length };
    });
  }

  /**
   * Ghi nhận giao một phần: giữ đơn ở trạng thái hiện tại, thêm sự kiện
   * timeline mô tả phần đã giao. Không tạo bảng order_partials (chưa có trong
   * schema) để tránh ghi vào model không tồn tại.
   */
  @Post(":id/partial")
  @RequirePermissions(Permissions.OrdersCreate)
  async partialShipment(@Param("id") id: string, @Body() body: PartialShipmentDto) {
    const order = await this.prisma.getTenantDb().order.findUnique({ where: { id } });
    if (!order) throw new NotFoundException(`Order ${id} not found`);

    const event = await this.prisma.getTenantDb().orderTrackingEvent.create({
      data: {
        orderId: id,
        status: order.status,
        location: "Tenant portal",
        description: `Giao một phần: ${body.note}`,
      },
    });

    return { ok: true, orderId: id, note: body.note, eventId: event.id };
  }

  @Patch(":id/reschedule")
  @RequirePermissions(Permissions.OrdersCreate)
  async reschedule(@Param("id") id: string, @Body() body: RescheduleDto) {
    const promisedAt = new Date(body.promisedAt);
    if (Number.isNaN(promisedAt.getTime())) {
      throw new BadRequestException("promisedAt is not a valid date");
    }

    const updated = await this.prisma.getTenantDb().$transaction(async (tx: any) => {
      const order = await tx.order.findUnique({ where: { id } });
      if (!order) throw new NotFoundException(`Order ${id} not found`);

      const result = await tx.order.update({
        where: { id },
        data: { estimatedDeliveryDate: promisedAt },
      });

      await tx.orderTrackingEvent.create({
        data: {
          orderId: id,
          status: order.status,
          location: "Tenant portal",
          description: `Đổi hẹn giao sang ${promisedAt.toISOString()}${body.reason ? ` — ${body.reason}` : ""}`,
        },
      });

      return result;
    });

    return updated;
  }

  /**
   * Vị trí hiện tại của đơn: điểm cuối cùng trong GPS log của chuyến chở đơn,
   * hoặc toạ độ người nhận khi chưa có log. Không sinh toạ độ giả.
   */
  @Get(":code/live")
  @RequirePermissions(Permissions.OrdersRead)
  async live(@Param("code") code: string) {
    const order = await this.prisma.getTenantDb().order.findUnique({
      where: { trackingCode: code },
      include: {
        driver: { include: { user: { select: { id: true, fullName: true, phone: true } } } },
        deliveries: {
          select: {
            tripId: true,
            trip: { select: { vehicle: { select: { plateNumber: true } } } },
          },
        },
      },
    });
    if (!order) throw new NotFoundException(`Order ${code} not found`);

    const tripId = order.deliveries?.[0]?.tripId ?? null;
    const lastPoint = tripId
      ? await this.prisma.getTenantDb().gpsTrackingLog.findFirst({
          where: { tripId },
          orderBy: { timestamp: "desc" },
          select: { lat: true, lng: true, timestamp: true },
        })
      : null;

    return {
      trackingCode: order.trackingCode,
      status: order.status,
      from: {
        name: "Kho",
        address: "",
        lat: Number(lastPoint?.lat ?? order.lat ?? 0),
        lng: Number(lastPoint?.lng ?? order.lng ?? 0),
      },
      to: {
        name: order.recipientName,
        address: order.recipientAddress,
        lat: Number(order.lat ?? 0),
        lng: Number(order.lng ?? 0),
      },
      current: {
        name: order.driver?.user?.fullName ?? "",
        address: order.recipientAddress,
        lat: Number(lastPoint?.lat ?? order.lat ?? 0),
        lng: Number(lastPoint?.lng ?? order.lng ?? 0),
      },
      eta: order.estimatedDeliveryDate ?? null,
      driver: {
        id: order.driver?.id ?? "",
        name: order.driver?.user?.fullName ?? "",
        phone: order.driver?.user?.phone ?? "",
        plate: order.deliveries?.[0]?.trip?.vehicle?.plateNumber ?? "",
      },
      service: "STANDARD",
      promotionalAt: order.estimatedDeliveryDate ?? undefined,
    };
  }

  /**
   * SLA: so hẹn giao với thời điểm giao thật. Chỉ trả dữ liệu suy ra từ
   * estimatedDeliveryDate/actualDeliveryTime, không gán nhãn "đạt" khi thiếu dữ liệu.
   */
  @Get(":code/sla")
  @RequirePermissions(Permissions.OrdersRead)
  async sla(@Param("code") code: string) {
    const order = await this.prisma.getTenantDb().order.findUnique({
      where: { trackingCode: code },
      select: {
        trackingCode: true,
        status: true,
        estimatedDeliveryDate: true,
        actualDeliveryTime: true,
      },
    });
    if (!order) throw new NotFoundException(`Order ${code} not found`);

    const promised = order.estimatedDeliveryDate ? new Date(order.estimatedDeliveryDate) : null;
    const actual = order.actualDeliveryTime ? new Date(order.actualDeliveryTime) : null;
    const delivered = order.status === "DELIVERED" && actual !== null;

    const satisfied = promised && actual ? actual.getTime() <= promised.getTime() : null;

    return {
      trackingCode: order.trackingCode,
      status: order.status,
      sla: "STANDARD",
      promisedAt: promised ? promised.toISOString() : null,
      actualAt: actual ? actual.toISOString() : null,
      satisfied,
      reason:
        satisfied === null
          ? "Chưa đủ dữ liệu hẹn giao/thực tế để kết luận SLA"
          : satisfied
            ? "Giao trong hạn"
            : "Giao trễ hạn",
      delivered,
    };
  }
}
