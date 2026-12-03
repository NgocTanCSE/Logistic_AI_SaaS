import { Controller, Get, Post, Body, UseGuards, Request, NotFoundException } from "@nestjs/common";
import { JwtAuthGuard } from "../../../core/auth/jwt-auth.guard";
import { PermissionsGuard, RequirePermissions, Permissions } from "shared-types";
import { PrismaService } from "../../../core/prisma/prisma.service";
import { OutboxService } from "../../../core/outbox/outbox.service";
import { StripeService } from "../payments/stripe.service";
import { ApiTags } from '@nestjs/swagger';

@ApiTags('Tenant Billing')
@Controller("tenant/billing")
@UseGuards(JwtAuthGuard, PermissionsGuard)
export class TenantBillingController {
  constructor(
    private readonly prisma: PrismaService,
    private readonly stripeService: StripeService,
    private readonly outbox: OutboxService,
  ) {}

  @Get("plan")
  @RequirePermissions(Permissions.BillingRead)
  async getPlan(@Request() req: any) {
    const tenant = await this.prisma.tenant.findUnique({
      where: { id: req.tenantId },
      select: { planId: true },
    });
    if (!tenant?.planId) {
      return { plan: null };
    }
    const plan = await this.prisma.subscriptionPlan.findUnique({
      where: { id: tenant.planId },
      select: {
        id: true,
        name: true,
        code: true,
        priceMonthly: true,
        maxUsers: true,
        maxWarehouses: true,
        maxVehicles: true,
        featuresJson: true,
        isActive: true,
        // description omitted for compatibility
      },
    });
    return { plan: plan ?? null };
  }

   @Get("invoices")
   @RequirePermissions(Permissions.BillingRead)
   async getInvoices(@Request() req: any) {
    // `req.tenantId` do TenantMiddleware gắn từ JWT; fallback sang payload để
    // route vẫn đúng nếu middleware bị bỏ qua ở test.
    const tenantId = req.tenantId ?? req.user?.tenant_id;
    if (!tenantId) {
      throw new NotFoundException("Tenant context is required")
    }

    const tenant = await this.prisma.tenant.findUnique({
      where: { id: tenantId },
      select: { planId: true },
    });
    let planName: string | null = null;
    if (tenant?.planId) {
      const planRec = await this.prisma.subscriptionPlan.findUnique({
        where: { id: tenant.planId },
        select: { name: true },
      });
      planName = planRec?.name ?? null;
    }

    const invoices = await this.prisma.getTenantDb().invoice.findMany({
      where: { tenantId },
      include: { client: { select: { id: true, name: true } } },
      orderBy: { issuedAt: "desc" },
    });

    // Shape mà portal đang đọc (Invoice): cần invoiceNumber/issuedAt/client.
    return invoices.map(inv => ({
      id: inv.id,
      invoiceNumber: inv.invoiceNumber,
      planName,
      clientName: inv.client?.name ?? null,
      amount: Number(inv.totalAmount),
      issuedAt: inv.issuedAt,
      dueDate: inv.dueAt,
      status: inv.status,
    }));
    }
    @Post("payments")
    @RequirePermissions(Permissions.BillingRead)
    async payInvoice(@Request() req: any, @Body() body: any) {
        const { invoiceId, amount, method, transactionId } = body;
        const tenantId = req.tenantId;
        const payment = await this.prisma.getTenantDb().paymentTransaction.create({
            data: { tenantId, invoiceId, amount, method, transactionId, status: "INITIATED" },
        });
        const invoice = await this.prisma.getTenantDb().invoice.findUnique({ where: { id: invoiceId } });
        if (invoice && Number(amount) >= Number(invoice.totalAmount)) {
            await this.prisma.getTenantDb().invoice.update({
                where: { id: invoiceId },
                data: { status: "PAID", paidAt: new Date() },
            });
            // Outbox: sự kiện thanh toán được gửi đi sau khi giao dịch ghi
            // nhận, không phát tay trong transaction.
            await this.outbox.enqueue({
                channel: 'KAFKA',
                topic: 'payment.recorded',
                payload: {
                    paymentId: payment.id,
                    invoiceId,
                    tenantId,
                    amount: Number(amount),
                    method,
                    status: 'COMPLETED',
                },
            });
        }
        return payment;
    }
    @Post("payment-intent")
    @RequirePermissions(Permissions.BillingRead)
    async createPaymentIntent(@Request() req: any, @Body() body: any) {
        const { invoiceId } = body;
        const invoice = await this.prisma.getTenantDb().invoice.findUnique({ where: { id: invoiceId } });
        if (!invoice) {
            throw new NotFoundException('Invoice not found');
        }
        const amountCents = Math.round(Number(invoice.totalAmount) * 100);
        const clientSecret = await this.stripeService.createPaymentIntent(amountCents, 'usd', {
            invoiceId,
            tenantId: req.tenantId,
        });
        return { clientSecret };
    }
}
