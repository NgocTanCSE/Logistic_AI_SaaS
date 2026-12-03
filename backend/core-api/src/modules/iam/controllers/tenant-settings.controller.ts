import { Body, Controller, Get, Patch, UseGuards, Request } from "@nestjs/common";
import { PrismaService } from "../../../core/prisma/prisma.service";
import { JwtAuthGuard } from "../../../core/auth/jwt-auth.guard";
import { PermissionsGuard, RequirePermissions, Permissions } from "../../../core/types/shared-types";
import { ApiTags } from '@nestjs/swagger';

/**
 * Hợp đồng cấu hình tenant trả về object phẳng. Trước đây getSettings trả
 * `{ tenantName, ...settings }` còn updateSettings trả `{ ok: true }`, nên FE
 * phải tự suy ra shape và không biết giá trị mặc định. Nay hai đầu cùng shape.
 */
interface TenantSettings {
  timezone: string;
  currency: string;
  locale: string;
  address: string;
  contactName: string;
  contactEmail: string;
  autoAllocateStrategy: string;
  codCutoffHour: number;
  lowStockThreshold: number;
  notifyChannels: string[];
}

const DEFAULT_SETTINGS: TenantSettings = {
  timezone: 'Asia/Ho_Chi_Minh',
  currency: 'VND',
  locale: 'vi-VN',
  address: '',
  contactName: '',
  contactEmail: '',
  autoAllocateStrategy: 'FEFO',
  codCutoffHour: 17,
  lowStockThreshold: 20,
  notifyChannels: ['email'],
};

@ApiTags('Tenant Settings')
@Controller("tenant/settings")
@UseGuards(JwtAuthGuard, PermissionsGuard)
export class TenantSettingsController {
  constructor(private readonly prisma: PrismaService) {}

  private parseSettings(settingsJson?: string | null): TenantSettings {
    if (!settingsJson) return { ...DEFAULT_SETTINGS };
    try {
      const parsed = JSON.parse(settingsJson) || {};
      return {
        timezone: typeof parsed.timezone === 'string' ? parsed.timezone : DEFAULT_SETTINGS.timezone,
        currency: typeof parsed.currency === 'string' ? parsed.currency : DEFAULT_SETTINGS.currency,
        locale: typeof parsed.locale === 'string' ? parsed.locale : DEFAULT_SETTINGS.locale,
        address: typeof parsed.address === 'string' ? parsed.address : DEFAULT_SETTINGS.address,
        contactName: typeof parsed.contactName === 'string' ? parsed.contactName : DEFAULT_SETTINGS.contactName,
        contactEmail: typeof parsed.contactEmail === 'string' ? parsed.contactEmail : DEFAULT_SETTINGS.contactEmail,
        autoAllocateStrategy: typeof parsed.autoAllocateStrategy === 'string'
          ? parsed.autoAllocateStrategy
          : DEFAULT_SETTINGS.autoAllocateStrategy,
        codCutoffHour: Number.isFinite(Number(parsed.codCutoffHour))
          ? Number(parsed.codCutoffHour)
          : DEFAULT_SETTINGS.codCutoffHour,
        lowStockThreshold: Number.isFinite(Number(parsed.lowStockThreshold))
          ? Number(parsed.lowStockThreshold)
          : DEFAULT_SETTINGS.lowStockThreshold,
        notifyChannels: Array.isArray(parsed.notifyChannels)
          ? parsed.notifyChannels.filter((c: unknown) => typeof c === 'string')
          : [...DEFAULT_SETTINGS.notifyChannels],
      };
    } catch {
      return { ...DEFAULT_SETTINGS };
    }
  }

  private buildResponse(tenant: any): TenantSettings & {
    id: string;
    name: string;
    slug: string;
    updatedAt: string;
  } {
    return {
      id: 'tenant-settings',
      name: tenant?.name || '',
      slug: tenant?.slug || '',
      ...this.parseSettings(tenant?.settingsJson),
      updatedAt: tenant?.updatedAt ? new Date(tenant.updatedAt).toISOString() : new Date().toISOString(),
    };
  }

  @Get()
  @RequirePermissions(Permissions.SettingsManage)
  async getSettings(@Request() req: any) {
    const tenantId = req.user.tenant_id;
    const tenant = await this.prisma.tenant.findUnique({
      where: { id: tenantId },
      select: { name: true, slug: true, settingsJson: true, updatedAt: true }
    });

    return this.buildResponse(tenant);
  }

  @Patch()
  @RequirePermissions(Permissions.SettingsManage)
  async updateSettings(@Request() req: any, @Body() body: any) {
    const tenantId = req.user.tenant_id;

    const current = await this.prisma.tenant.findUnique({
      where: { id: tenantId },
      select: { settingsJson: true }
    });

    const merged: TenantSettings = {
      ...this.parseSettings(current?.settingsJson),
      ...(typeof body.timezone === 'string' ? { timezone: body.timezone } : {}),
      ...(typeof body.currency === 'string' ? { currency: body.currency } : {}),
      ...(typeof body.locale === 'string' ? { locale: body.locale } : {}),
      ...(typeof body.address === 'string' ? { address: body.address } : {}),
      ...(typeof body.contactName === 'string' ? { contactName: body.contactName } : {}),
      ...(typeof body.contactEmail === 'string' ? { contactEmail: body.contactEmail } : {}),
      ...(typeof body.autoAllocateStrategy === 'string' ? { autoAllocateStrategy: body.autoAllocateStrategy } : {}),
      ...(Number.isFinite(Number(body.codCutoffHour)) ? { codCutoffHour: Number(body.codCutoffHour) } : {}),
      ...(Number.isFinite(Number(body.lowStockThreshold)) ? { lowStockThreshold: Number(body.lowStockThreshold) } : {}),
      ...(Array.isArray(body.notifyChannels)
        ? { notifyChannels: body.notifyChannels.filter((c: unknown) => typeof c === 'string') }
        : {}),
    };

    const dataToUpdate: any = {
      settingsJson: JSON.stringify(merged)
    };

    if (typeof body.name === 'string' && body.name.trim()) {
      dataToUpdate.name = body.name.trim();
    }

    const updated = await this.prisma.tenant.update({
      where: { id: tenantId },
      data: dataToUpdate,
      select: { name: true, slug: true, settingsJson: true, updatedAt: true }
    });

    return this.buildResponse(updated);
  }
}
