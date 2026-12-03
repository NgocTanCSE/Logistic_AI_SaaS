import { Controller, Get, Post, Patch, Body, Param, UseGuards, Logger, InternalServerErrorException, NotFoundException, BadRequestException, ConflictException } from "@nestjs/common"
import * as crypto from "crypto"
import { JwtAuthGuard } from "../../../core/auth/jwt-auth.guard"
import { PermissionsGuard, RequirePermissions, Permissions } from "shared-types"
import { PrismaService } from "../../../core/prisma/prisma.service"
import { OutboxService } from '../../../core/outbox/outbox.service';
import { ApiTags } from "@nestjs/swagger"

@ApiTags("Returns")
@Controller()
@UseGuards(JwtAuthGuard, PermissionsGuard)
export class ReturnsController {
  private readonly logger = new Logger("ReturnsController")

  constructor(
    private readonly prisma: PrismaService,
    private readonly outbox: OutboxService,
  ) {}

  /** RMA-YYYYMMDD-XXXXXXXX với hậu tố hex 8 ký tự từ CSPRNG (không dùng Math.random). */
  private generateReturnCode(): string {
    const dateStr = new Date().toISOString().slice(0, 10).replace(/-/g, "")
    const randomSuffix = crypto.randomBytes(4).toString("hex")
    return `RMA-${dateStr}-${randomSuffix}`
  }

  /** Prisma unique violation (P2002) trên returnCode → sinh mã khác và thử lại. */
  private isReturnCodeCollision(error: any): boolean {
    return error?.code === "P2002"
  }

  @Post("orders/:orderId/return-requests")
  @RequirePermissions(Permissions.ReturnsCreate)
  async createReturnRequest(
    @Param("orderId") orderId: string,
    @Body() body: { reasonId?: string; reasonNote?: string; returnType?: string; items: { productId: string; quantity: number }[] }
  ) {
    try {
      const order = await this.prisma.getTenantDb().order.findUnique({
        where: { id: orderId },
        include: { items: true }
      })
      if (!order) throw new NotFoundException(`Order ${orderId} not found`)
      if (order.status === "CANCELLED" || order.status === "RETURNED") {
        throw new BadRequestException(`Cannot create return for order with status ${order.status}`)
      }

      if (!body.items || body.items.length === 0) {
        throw new BadRequestException("Return request must have at least one item")
      }

      // Tối đa 3 lần: hậu tố ngẫu nhiên có thể trùng unique [tenantId, returnCode].
      // Chỉ retry khi đúng lỗi P2002; lỗi khác thoát ngay để không che sự cố.
      for (let attempt = 1; attempt <= 3; attempt++) {
        try {
          return await this.prisma.getTenantDb().$transaction(async (tx: any) => {
            const returnRequest = await tx.returnRequest.create({
              data: {
                returnCode: this.generateReturnCode(),
                orderId,
                reasonId: body.reasonId,
                reasonNote: body.reasonNote,
                returnType: body.returnType || "REFUND",
                status: "PENDING",
                items: {
                  create: body.items.map((item: any) => ({
                    productId: item.productId,
                    quantityRequested: item.quantity,
                  }))
                }
              },
              include: { items: true }
            })

            await tx.orderTrackingEvent.create({
              data: {
                orderId,
                status: "RETURN_REQUESTED",
                description: `Return request ${returnRequest.returnCode} created`
              }
            })

            // Outbox: ghi event trong cùng transaction với yêu cầu trả hàng.
            await this.outbox.enqueue(
              { channel: 'KAFKA', topic: 'return.requested', payload: returnRequest },
              tx,
            )

            return returnRequest
          })
        } catch (error) {
          if (this.isReturnCodeCollision(error) && attempt < 3) {
            this.logger.warn(`Return code collision, retrying (attempt ${attempt})`)
            continue
          }
          throw error
        }
      }

      // Không tới được đây trong luồng bình thường; giữ để TypeScript thấy
      // hàm luôn trả về hoặc ném lỗi.
      throw new ConflictException("Could not allocate a unique return code")
    } catch (error) {
      if (error instanceof NotFoundException || error instanceof BadRequestException || error instanceof ConflictException) throw error
      if (this.isReturnCodeCollision(error)) {
        throw new ConflictException("Could not allocate a unique return code")
      }
      this.logger.error(`Failed to create return request: ${error instanceof Error ? error.message : "Unknown"}`)
      throw new InternalServerErrorException("Failed to create return request")
    }
  }

  @Get("orders/:orderId/return-requests")
  @RequirePermissions(Permissions.ReturnsRead)
  async listReturnRequests(@Param("orderId") orderId: string) {
    try {
      const order = await this.prisma.getTenantDb().order.findUnique({
        where: { id: orderId },
        select: { id: true }
      })
      if (!order) throw new NotFoundException(`Order ${orderId} not found`)

      return this.prisma.getTenantDb().returnRequest.findMany({
        where: { orderId },
        include: { items: true, inspections: true, refunds: true },
        orderBy: { createdAt: "desc" }
      })
    } catch (error) {
      if (error instanceof NotFoundException) throw error
      throw new InternalServerErrorException("Failed to fetch return requests")
    }
  }

  @Get("return-requests/:id")
  @RequirePermissions(Permissions.ReturnsRead)
  async getReturnRequest(@Param("id") id: string) {
    try {
      const request = await this.prisma.getTenantDb().returnRequest.findUnique({
        where: { id },
        include: { items: true, inspections: true, refunds: true, reason: true }
      })
      if (!request) throw new NotFoundException(`Return request ${id} not found`)
      return request
    } catch (error) {
      if (error instanceof NotFoundException) throw error
      throw new InternalServerErrorException("Failed to fetch return request")
    }
  }

  @Patch("return-requests/:id/approve")
  @RequirePermissions(Permissions.ReturnsApprove)
  async approveReturnRequest(
    @Param("id") id: string,
    @Body() body: { approvedItems?: { itemId: string; quantityApproved: number; unitRefundAmount: number }[] }
  ) {
    try {
      const request = await this.prisma.getTenantDb().returnRequest.findUnique({
        where: { id },
        include: { items: true }
      })
      if (!request) throw new NotFoundException(`Return request ${id} not found`)
      if (request.status !== "PENDING") {
        throw new BadRequestException(`Cannot approve return with status ${request.status}`)
      }

      return await this.prisma.getTenantDb().$transaction(async (tx: any) => {
        const updated = await tx.returnRequest.update({
          where: { id },
          data: {
            status: "APPROVED",
            approvedAt: new Date(),
            items: body.approvedItems ? {
              updateMany: body.approvedItems.map((item: any) => ({
                where: { id: item.itemId },
                data: {
                  quantityApproved: item.quantityApproved,
                  unitRefundAmount: item.unitRefundAmount
                }
              }))
            } : undefined
          },
          include: { items: true }
        })

        await tx.orderTrackingEvent.create({
          data: {
            orderId: request.orderId,
            status: "RETURN_APPROVED",
            description: `Return request ${request.returnCode} approved`
          }
        })

        await this.outbox.enqueue(
          { channel: 'KAFKA', topic: 'return.approved', payload: updated },
          tx,
        )

        return updated
      })
    } catch (error) {
      if (error instanceof NotFoundException || error instanceof BadRequestException) throw error
      this.logger.error(`Failed to approve return: ${error instanceof Error ? error.message : "Unknown"}`)
      throw new InternalServerErrorException("Failed to approve return request")
    }
  }

  @Patch("return-requests/:id/reject")
  @RequirePermissions(Permissions.ReturnsApprove)
  async rejectReturnRequest(
    @Param("id") id: string,
    @Body() body: { rejectionReason: string }
  ) {
    if (!body.rejectionReason) {
      throw new BadRequestException("Rejection reason is required")
    }

    try {
      const request = await this.prisma.getTenantDb().returnRequest.findUnique({
        where: { id }
      })
      if (!request) throw new NotFoundException(`Return request ${id} not found`)
      if (request.status !== "PENDING") {
        throw new BadRequestException(`Cannot reject return with status ${request.status}`)
      }

      return await this.prisma.getTenantDb().$transaction(async (tx: any) => {
        const updated = await tx.returnRequest.update({
          where: { id },
          data: {
            status: "REJECTED",
            rejectionReason: body.rejectionReason
          }
        })

        await tx.orderTrackingEvent.create({
          data: {
            orderId: request.orderId,
            status: "RETURN_REJECTED",
            description: `Return request ${request.returnCode} rejected: ${body.rejectionReason}`
          }
        })

        await this.outbox.enqueue(
          { channel: 'KAFKA', topic: 'return.rejected', payload: updated },
          tx,
        )

        return updated
      })
    } catch (error) {
      if (error instanceof NotFoundException || error instanceof BadRequestException) throw error
      this.logger.error(`Failed to reject return: ${error instanceof Error ? error.message : "Unknown"}`)
      throw new InternalServerErrorException("Failed to reject return request")
    }
  }

  @Post("return-requests/:id/pickup")
  @RequirePermissions(Permissions.ReturnsApprove)
  async assignReturnPickup(
    @Param("id") id: string,
    @Body() body: { pickupAddress: string; pickupLat?: number; pickupLng?: number; pickupDriverId: string; pickupScheduledAt: string }
  ) {
    try {
      const request = await this.prisma.getTenantDb().returnRequest.findUnique({
        where: { id }
      })
      if (!request) throw new NotFoundException(`Return request ${id} not found`)
      if (request.status !== "APPROVED") {
        throw new BadRequestException(`Cannot schedule pickup for return with status ${request.status}`)
      }

      const updated = await this.prisma.getTenantDb().returnRequest.update({
        where: { id },
        data: {
          status: "PICKUP_SCHEDULED",
          pickupAddress: body.pickupAddress,
          pickupLat: body.pickupLat,
          pickupLng: body.pickupLng,
          pickupDriverId: body.pickupDriverId,
          pickupScheduledAt: new Date(body.pickupScheduledAt)
        }
      })

      await this.outbox.enqueue({
        channel: 'KAFKA',
        topic: 'return.pickup_scheduled',
        payload: updated,
      });

      return updated
    } catch (error) {
      if (error instanceof NotFoundException || error instanceof BadRequestException) throw error
      this.logger.error(`Failed to assign pickup: ${error instanceof Error ? error.message : "Unknown"}`)
      throw new InternalServerErrorException("Failed to assign return pickup")
    }
  }

  @Post("return-requests/:id/inspect")
  @RequirePermissions(Permissions.ReturnsInspect)
  async inspectReturn(
    @Param("id") id: string,
    @Body() body: { condition: string; damageNotes?: string; imagesJson?: string; approvedRefund?: number; warehouseId?: string; binId?: string }
  ) {
    try {
      const request = await this.prisma.getTenantDb().returnRequest.findUnique({
        where: { id }
      })
      if (!request) throw new NotFoundException(`Return request ${id} not found`)
      const allowedStatuses = ["PICKED_UP", "IN_TRANSIT"]
      if (!allowedStatuses.includes(request.status)) {
        throw new BadRequestException(`Cannot inspect return with status ${request.status}`)
      }

      return await this.prisma.getTenantDb().$transaction(async (tx: any) => {
        await tx.returnInspection.create({
          data: {
            returnRequestId: id,
            condition: body.condition,
            damageNotes: body.damageNotes,
            imagesJson: body.imagesJson,
            approvedRefund: body.approvedRefund,
            warehouseId: body.warehouseId,
            binId: body.binId
          }
        })

        const updated = await tx.returnRequest.update({
          where: { id },
          data: { status: "INSPECTED" },
          include: { items: true, inspections: true }
        })

        await tx.orderTrackingEvent.create({
          data: {
            orderId: request.orderId,
            status: "RETURN_INSPECTED",
            description: `Return ${request.returnCode} inspected: ${body.condition}`
          }
        })

        return updated
      })
    } catch (error) {
      if (error instanceof NotFoundException || error instanceof BadRequestException) throw error
      this.logger.error(`Failed to inspect return: ${error instanceof Error ? error.message : "Unknown"}`)
      throw new InternalServerErrorException("Failed to inspect return")
    }
  }

  @Post("return-requests/:id/refund")
  @RequirePermissions(Permissions.ReturnsRefund)
  async processRefund(
    @Param("id") id: string,
    @Body() body: { amount: number; method?: string; invoiceId?: string; transactionId?: string }
  ) {
    try {
      const request = await this.prisma.getTenantDb().returnRequest.findUnique({
        where: { id },
        // Phải kèm `items`: số tiền được hoàn tối đa được tính từ items,
        // thiếu `items` thì mọi khoản hoàn đều bị từ chối.
        include: { items: true, refunds: true }
      })
      if (!request) throw new NotFoundException(`Return request ${id} not found`)
      if (request.status !== "INSPECTED" && request.status !== "APPROVED") {
        throw new BadRequestException(`Cannot process refund for return with status ${request.status}`)
      }

      if (!body.amount || body.amount <= 0) {
        throw new BadRequestException("Refund amount must be greater than 0")
      }

      const existingRefunds = request.refunds || []
      const totalRefunded = existingRefunds.reduce((sum: number, r: any) => sum + Number(r.amount), 0)
      if (totalRefunded + body.amount > Number(request.items?.reduce((sum: number, i: any) => sum + (Number(i.unitRefundAmount) * (i.quantityApproved || i.quantityRequested)), 0) || 0)) {
        throw new BadRequestException("Total refund amount exceeds eligible refund amount")
      }

      return await this.prisma.getTenantDb().$transaction(async (tx: any) => {
        const refund = await tx.refund.create({
          data: {
            returnRequestId: id,
            invoiceId: body.invoiceId,
            amount: body.amount,
            method: body.method || "ORIGINAL",
            status: "PROCESSED",
            transactionId: body.transactionId,
            processedAt: new Date()
          }
        })

        const allRefunds = await tx.refund.findMany({ where: { returnRequestId: id } })
        const totalRefundedAfter = allRefunds.reduce((sum: number, r: any) => sum + Number(r.amount), 0)
        const eligibleAmount = Number(request.items?.reduce((sum: number, i: any) => sum + (Number(i.unitRefundAmount) * (i.quantityApproved || i.quantityRequested)), 0) || 0)

        if (totalRefundedAfter >= eligibleAmount) {
          await tx.returnRequest.update({
            where: { id },
            data: {
              status: "REFUNDED"
            }
          })
        }

        await tx.orderTrackingEvent.create({
          data: {
            orderId: request.orderId,
            status: "REFUND_PROCESSED",
            description: `Refund of ${body.amount} processed for return ${request.returnCode}`
          }
        })

        return refund
      })
    } catch (error) {
      if (error instanceof NotFoundException || error instanceof BadRequestException) throw error
      this.logger.error(`Failed to process refund: ${error instanceof Error ? error.message : "Unknown"}`)
      throw new InternalServerErrorException("Failed to process refund")
    }
  }

  @Get("return-reasons")
  async listReturnReasons() {
    try {
      return this.prisma.getTenantDb().returnReason.findMany({
        where: { isActive: true },
        orderBy: { name: "asc" }
      })
    } catch (error) {
      throw new InternalServerErrorException("Failed to fetch return reasons")
    }
  }
}
