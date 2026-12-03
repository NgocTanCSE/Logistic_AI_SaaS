import { Controller, Get, Post, Put, Delete, Param, Query, Body, Request, UseGuards, NotFoundException, BadRequestException, ForbiddenException } from "@nestjs/common";
import { IsString, IsNumber, IsOptional, IsArray, ValidateNested, Min } from "class-validator";
import { Type } from "class-transformer";
import { JwtAuthGuard } from "../../../core/auth/jwt-auth.guard";
import { PermissionsGuard, RequirePermissions, Permissions } from "shared-types";
import { PrismaService } from "../../../core/prisma/prisma.service";
import { ApiTags } from '@nestjs/swagger';

class PlanDto {
  @IsString()
  name: string;

  @IsString()
  code: string;

  @IsNumber()
  priceMonthly: number;

  @IsNumber()
  maxUsers: number;

  @IsNumber()
  maxWarehouses: number;

  @IsNumber()
  maxVehicles: number;

  @IsOptional()
  @IsString()
  featuresJson?: string;

  @IsOptional()
  @IsString()
  priceCurrency?: string;

  @IsOptional()
  @IsString()
  description?: string;
}

class InvoiceLineItemDto {
  @IsString()
  description: string;

  @IsNumber()
  @Min(1)
  quantity: number;

  @IsNumber()
  @Min(0)
  unitPrice: number;
}

class CreateInvoiceDto {
  @IsString()
  tenantId: string;

  @IsOptional()
  @IsString()
  clientId?: string;

  @IsArray()
  @ValidateNested({ each: true })
  @Type(() => InvoiceLineItemDto)
  items: InvoiceLineItemDto[];
}

class CreatePaymentDto {
  @IsString()
  tenantId: string;

  @IsString()
  invoiceId: string;

  @IsNumber()
  @Min(0)
  amount: number;

  @IsString()
  method: string;

  @IsOptional()
  @IsString()
  transactionId?: string;
}

@ApiTags('Admin Billing')
@Controller("admin/billing")
@UseGuards(JwtAuthGuard, PermissionsGuard)
export class AdminBillingController {
  constructor(private readonly prisma: PrismaService) {}

  @Get()
  @RequirePermissions(Permissions.BillingRead)
  async listInvoicesPaginated(
    @Request() req: any,
    @Query("page") page: number = 1,
    @Query("limit") limit: number = 15,
  ) {
    try {
      const skip = (Number(page || 1) - 1) * Number(limit || 20)
      const take = Number(limit || 20)

      // Super admin xem toàn bộ; mọi role khác chỉ xem hoá đơn của tenant mình.
      const where: any = {}
      if (req.user?.role !== 'SUPER_ADMIN') {
        if (!req.user?.tenant_id) {
          throw new ForbiddenException('Tenant context is required')
        }
        where.tenantId = req.user.tenant_id
      }

      const [data, total] = await Promise.all([
        this.prisma.invoice.findMany({
          where,
          skip,
          take,
          include: { items: true, tenant: { select: { id: true, name: true } }, client: { select: { id: true, name: true } } },
          orderBy: { issuedAt: "desc" },
        }),
        this.prisma.invoice.count({ where }),
      ])

      const totalAmount = data.reduce((sum, inv) => sum + Number(inv.totalAmount), 0)

      return {
        data: data.map(inv => ({
          id: inv.id,
          tenant: inv.tenant?.name || "N/A",
          plan: "â€”",
          amount: `$${Number(inv.totalAmount).toFixed(2)}`,
          issuedAt: inv.issuedAt?.toISOString().split("T")[0] || "â€”",
          status: inv.status,
        })),
        meta: {
          total,
          page: Number(page || 1),
          limit: take,
          totalPages: Math.ceil(total / take),
          mrr: totalAmount,
        },
      }
    } catch (error) {
      if (error instanceof ForbiddenException) throw error
      throw new BadRequestException("Failed to fetch invoices")
    }
  }

  @Get("plans")
  @RequirePermissions(Permissions.BillingRead)
  async listPlans() {
    try {
      return await this.prisma.subscriptionPlan.findMany();
    } catch (error) {
      throw new BadRequestException("Failed to fetch plans");
    }
  }

  @Post("plans")
  @RequirePermissions(Permissions.PlansManage)
  async createPlan(@Body() body: PlanDto) {
    try {
      return await this.prisma.subscriptionPlan.create({ data: body });
    } catch (error) {
      throw new BadRequestException("Failed to create plan");
    }
  }

  @Put("plans/:id")
  @RequirePermissions(Permissions.PlansManage)
  async updatePlan(@Param("id") id: string, @Body() body: Partial<PlanDto>) {
    try {
      return await this.prisma.subscriptionPlan.update({ where: { id }, data: body });
    } catch (error) {
      throw new NotFoundException("Plan not found");
    }
  }

  @Delete("plans/:id")
  @RequirePermissions(Permissions.PlansManage)
  async deletePlan(@Param("id") id: string) {
    try {
      return await this.prisma.subscriptionPlan.delete({ where: { id } });
    } catch (error) {
      throw new NotFoundException("Plan not found");
    }
  }

  @Get("invoices")
  @RequirePermissions(Permissions.BillingRead)
  async listInvoices() {
    try {
      return await this.prisma.invoice.findMany({ include: { items: true, tenant: true, client: true } });
    } catch (error) {
      throw new BadRequestException("Failed to fetch invoices");
    }
  }

  @Post("invoices")
  @RequirePermissions(Permissions.BillingRead)
  async createInvoice(@Body() body: CreateInvoiceDto) {
    if (!body.items || body.items.length === 0) {
      throw new BadRequestException("Invoice must have at least one item");
    }

    try {
      // Route super-admin ghi xuyên tenant nên phải bypass RLS qua runAsPlatform.
      // InvoiceLineItem.tenantId là NOT NULL: mỗi dòng phải set rõ tenantId
      // thay vì để default dbgenerated (không đảm bảo khớp tenant đích).
      return await this.prisma.runAsPlatform(async (db) => {
        const lineItems = body.items.map(i => ({
          tenantId: body.tenantId,
          description: i.description,
          quantity: i.quantity,
          unitPrice: i.unitPrice,
          lineTotal: Number(i.unitPrice) * i.quantity,
        }));
        const totalAmount = lineItems.reduce((sum, li) => sum + Number(li.lineTotal), 0);

        return db.invoice.create({
          data: {
            tenantId: body.tenantId,
            clientId: body.clientId,
            invoiceNumber: `INV-${Date.now()}`,
            totalAmount,
            status: "UNPAID",
            items: { create: lineItems },
          },
          include: { items: true },
        });
      });
    } catch (error) {
      throw new BadRequestException("Failed to create invoice");
    }
  }

  @Post("payments")
  @RequirePermissions(Permissions.BillingRead)
  async createPayment(@Request() req: any, @Body() body: CreatePaymentDto) {
    // Tenant ngữ cảnh bắt buộc: ngoài super-admin (dùng body.tenantId) phải lấy
    // từ token, ngăn ghi thanh toán sang tenant khác.
    let tenantId: string;
    if (req.user?.role === 'SUPER_ADMIN') {
      tenantId = body.tenantId;
    } else {
      tenantId = req.user?.tenant_id;
      if (!tenantId) {
        throw new ForbiddenException('Tenant context is required');
      }
    }

    try {
      // Super-admin không có tenant scope: ghi qua runAsPlatform (bypass RLS),
      // nhưng vẫn kiểm invoice.tenantId khớp tenant đang ghi.
      return await this.prisma.runAsPlatform(async (db) => {
        const payment = await db.paymentTransaction.create({
          data: {
            tenantId,
            invoiceId: body.invoiceId,
            amount: body.amount,
            method: body.method,
            transactionId: body.transactionId,
            status: "INITIATED"
          },
        });

        const invoice = await db.invoice.findUnique({ where: { id: body.invoiceId } });
        // Mismatch hoặc không tồn tại đều trả NotFound: không tiết lộ invoice
        // của tenant khác tồn tại.
        if (!invoice || invoice.tenantId !== tenantId) {
          throw new NotFoundException('Invoice not found');
        }
        if (Number(body.amount) >= Number(invoice.totalAmount)) {
          await db.invoice.update({
            where: { id: body.invoiceId },
            data: { status: "PAID", paidAt: new Date() }
          });
        }

        return payment;
      });
    } catch (error) {
      if (error instanceof NotFoundException) throw error;
      throw new BadRequestException("Failed to create payment");
    }
  }
}
