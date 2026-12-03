import { Controller, Get, Post, Patch, Body, Param, Delete, UseGuards, Request, NotFoundException, BadRequestException } from "@nestjs/common";
import { JwtAuthGuard } from "../../../core/auth/jwt-auth.guard";
import { PermissionsGuard, RequirePermissions, Permissions } from "shared-types";
import { PrismaService } from "../../../core/prisma/prisma.service";
import { ApiTags } from "@nestjs/swagger";

@ApiTags("Webhooks")
@Controller("webhooks")
@UseGuards(JwtAuthGuard, PermissionsGuard)
export class WebhooksController {
  constructor(private readonly prisma: PrismaService) {}

  @Get()
  @RequirePermissions(Permissions.SettingsManage)
  async listWebhooks(@Request() req: any) {
    const clientId = req.user?.client_id;
    if (!clientId) {
      return this.prisma.getTenantDb().clientWebhook.findMany({
        orderBy: { id: 'desc' },
        take: 50,
      });
    }
    return this.prisma.getTenantDb().clientWebhook.findMany({
      where: { clientId },
      orderBy: { id: 'desc' },
    });
  }

  @Post()
  @RequirePermissions(Permissions.SettingsManage)
  async registerWebhook(@Body() body: { clientId: string, url: string, events: string[] }) {
    if (!body.url || !body.url.startsWith('https://')) {
      throw new NotFoundException("Webhook URL must be a valid HTTPS URL");
    }

    return this.prisma.getTenantDb().clientWebhook.create({
      data: {
        clientId: body.clientId,
        url: body.url,
        events: JSON.stringify(body.events),
        secretToken: `whsec_${Date.now()}_${Math.random().toString(36).substring(2, 15)}`,
        isActive: true,
      }
    });
  }

  @Patch(":id")
  @RequirePermissions(Permissions.SettingsManage)
  async updateWebhook(
    @Param("id") id: string,
    @Body() body: { status?: 'ACTIVE' | 'PAUSED'; url?: string },
  ) {
    const webhook = await this.prisma.getTenantDb().clientWebhook.findUnique({ where: { id } });
    if (!webhook) {
      throw new NotFoundException("Webhook not found");
    }

    if (body.status !== undefined && body.status !== 'ACTIVE' && body.status !== 'PAUSED') {
      throw new BadRequestException("status must be ACTIVE or PAUSED");
    }

    const data: { isActive?: boolean; url?: string } = {};
    if (body.status !== undefined) data.isActive = body.status === 'ACTIVE';
    if (body.url !== undefined) {
      if (!body.url || !body.url.startsWith('https://')) {
        throw new BadRequestException("Webhook URL must be a valid HTTPS URL");
      }
      data.url = body.url;
    }

    if (Object.keys(data).length === 0) {
      throw new BadRequestException("Cần status hoặc url để cập nhật webhook");
    }

    return this.prisma.getTenantDb().clientWebhook.update({ where: { id }, data });
  }

  @Delete(":id")
  @RequirePermissions(Permissions.SettingsManage)
  async removeWebhook(@Param("id") id: string) {
    const webhook = await this.prisma.getTenantDb().clientWebhook.findUnique({ where: { id } });
    if (!webhook) {
      throw new NotFoundException("Webhook not found");
    }
    await this.prisma.getTenantDb().clientWebhook.delete({ where: { id } });
    return { ok: true, message: "Webhook deleted" };
  }
}
