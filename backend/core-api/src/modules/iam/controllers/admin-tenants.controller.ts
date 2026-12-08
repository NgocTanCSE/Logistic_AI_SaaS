import { Body, Controller, Delete, Get, Param, Patch, Post, Query, UseGuards, InternalServerErrorException, NotFoundException, BadRequestException, Logger } from "@nestjs/common"
import { TenantCreateDto } from "../dtos/tenant-create.dto"
import { UpdateTenantDto } from "../dtos/tenant-update.dto"
import { Permissions, PermissionsGuard, RequirePermissions } from "../../../core/types/shared-types"
import { JwtAuthGuard } from "../../../core/auth/jwt-auth.guard"
import { PrismaService } from "../../../core/prisma/prisma.service"
import { DEFAULT_ROLES, ROLE_PERMISSION_MAP, permissionRows } from "../scripts/default-roles"
import * as bcrypt from "bcrypt"
import { ApiTags } from '@nestjs/swagger'

@ApiTags('Admin Tenants')
@Controller("admin/tenants")
@UseGuards(JwtAuthGuard, PermissionsGuard)
export class AdminTenantsController {
  private readonly logger = new Logger('AdminTenantsController');

  constructor(private readonly prisma: PrismaService) {}

  @Get()
  @RequirePermissions(Permissions.TenantsManage)
  async list(
    @Query('page') page: number = 1,
    @Query('limit') limit: number = 20,
    @Query('sort') sort: string = 'createdAt',
    @Query('order') order: 'asc' | 'desc' = 'desc',
  ) {
    try {
      const skip = (Number(page || 1) - 1) * Number(limit || 20);
      const take = Number(limit || 20);

      // Validate sort field to prevent injection
      const allowedSortFields = ['createdAt', 'name', 'status', 'slug'];
      const safeSort = allowedSortFields.includes(sort) ? sort : 'createdAt';
      const safeOrder = order === 'asc' ? 'asc' : 'desc';

      const [data, total] = await Promise.all([
        this.prisma.tenant.findMany({
          skip,
          take,
          orderBy: { [safeSort]: safeOrder },
          include: { plan: true },
        }),
        this.prisma.tenant.count(),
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
      throw new InternalServerErrorException("Failed to fetch tenants");
    }
  }

  @Get(":id")
  @RequirePermissions(Permissions.TenantsManage)
  async detail(@Param("id") id: string) {
    const tenant = await this.prisma.tenant.findUnique({ where: { id }, include: { plan: true } });
    if (!tenant) {
      throw new NotFoundException(`Tenant with ID ${id} not found`);
    }

    // Usage figures live in the tenant schema, so they are best-effort: a
    // provisioning problem must not make the tenant profile unreadable.
    let usersCount = 0;
    let ordersMonthly = 0;
    try {
      const startOfMonth = new Date();
      startOfMonth.setDate(1);
      startOfMonth.setHours(0, 0, 0, 0);

      await this.prisma.runWithSchema(tenant.dbSchemaName, async () => {
        const db = this.prisma.getTenantDb();
        const [users, orders] = await Promise.all([
          db.tenantUser.count().catch(() => 0),
          db.order.count({ where: { createdAt: { gte: startOfMonth } } }).catch(() => 0),
        ]);
        usersCount = users;
        ordersMonthly = orders;
      }, tenant.id);
    } catch (error: any) {
      this.logger.warn(`Could not read usage for tenant ${id}: ${error.message}`);
    }

    return {
      ...tenant,
      plan: tenant.plan?.name ?? 'Free',
      planDetails: tenant.plan,
      usersCount,
      ordersMonthly,
      domain: `${tenant.slug}.${process.env.TENANT_BASE_DOMAIN || 'smartlogi.vn'}`,
    };
  }

  /**
   * Tạo tenant mới.
   *
   * Kiến trúc là **một schema `public` + row-level security**, không phải
   * schema-per-tenant: `schema.prisma` không khai `multiSchema` nên mọi lệnh
   * Prisma sinh ra đều ghi `"public"."<table>"` cứng, và `SET LOCAL search_path`
   * chỉ ảnh hưởng SQL viết tay chứ không ảnh hưởng Prisma. Cách ly tenant nằm ở
   * `tenant_id` + policy RLS (migration `20240618000000_tenant_scoped_unique`
   * đã đổi mọi unique nghiệp vụ sang `(tenant_id, cột)`).
   *
   * Trước đây hàm này tạo schema riêng rồi chèn role/user vào đó, trong khi
   * Prisma vẫn chèn vào `public` ⇒ tenant mới có schema rỗng, `public` có dữ
   * liệu nhưng `db_schema_name` trỏ schema rỗng, nên **không đăng nhập được**
   * (đã gặp thật khi kiểm cách ly tenant). Tenant demo chạy được vì
   * `dbSchemaName = "public"`.
   */
  @Post()
  @RequirePermissions(Permissions.TenantsManage)
  async create(@Body() body: TenantCreateDto & { adminEmail?: string, adminPassword?: string }) {
    const dbSchemaName = 'public';

    return await this.prisma.$transaction(async (tx) => {
      // 1. Tenant record trong `public` (bảng platform, không RLS).
      const tenant = await tx.tenant.create({
        data: {
          name: body.name,
          slug: body.slug || body.name.toLowerCase().replace(/[^a-z0-9]/g, '-'),
          dbSchemaName,
          status: "ACTIVE",
          planId: body.planId,
        },
      });

      try {
        // 2. Gắn tenant context: `app.tenant_id` là giá trị mặc định của cột
        // `tenant_id` và điều kiện của policy RLS. Bảng đã tồn tại trong
        // `public` (db-migrator tạo) nên không chạy DDL ở đây.
        await tx.$executeRawUnsafe(
          `SELECT set_config('app.tenant_id', $1, true)`,
          tenant.id,
        );

        // 3. Seed role + permission mặc định, lọc theo tenant_id tường minh.
        const roleIds: Record<string, string> = {};
        for (const roleName of DEFAULT_ROLES) {
          const roleRows = await tx.$queryRawUnsafe<{ id: string }[]>(
            `INSERT INTO public.custom_roles
               (id, tenant_id, name, is_system_default, created_at, updated_at)
             VALUES (gen_random_uuid(), $1, $2, true, now(), now())
             RETURNING id`,
            tenant.id,
            roleName,
          );
          const roleId = roleRows[0].id;
          roleIds[roleName] = roleId;

          const permissions = ROLE_PERMISSION_MAP[roleName] || [];
          if (permissions.length > 0) {
            // Một lệnh cho cả lô: `$1` tenant, `$2` role, rồi (resource, action).
            const values: string[] = [];
            const params: unknown[] = [tenant.id, roleId];
            for (const [index, permission] of permissions.entries()) {
              const [resource, action] = permission.split(':');
              const base = index * 2;
              values.push(`($1, $2, $${base + 3}, $${base + 4})`);
              params.push(resource, action);
            }
            await tx.$executeRawUnsafe(
              `INSERT INTO public.role_permissions (tenant_id, role_id, resource, action)
               VALUES ${values.join(', ')}
               ON CONFLICT DO NOTHING`,
              ...params,
            );
          }
        }

        // 4. Admin đầu tiên của tenant.
        if (body.adminEmail && body.adminPassword) {
          if (body.adminPassword.length < 8) {
            throw new BadRequestException(
              'Password must be at least 8 characters long',
            );
          }
          const passwordHash = await bcrypt.hash(body.adminPassword, 10);

          const userRows = await tx.$queryRawUnsafe<{ id: string }[]>(
            `INSERT INTO public.tenant_users
               (id, tenant_id, email, password_hash, full_name, status,
                created_at, updated_at, sync_version)
             VALUES (gen_random_uuid(), $1, $2, $3, $4, 'ACTIVE', now(), now(), 1)
             RETURNING id`,
            tenant.id,
            body.adminEmail,
            passwordHash,
            `Admin ${body.name}`,
          );
          const userId = userRows[0].id;

          await tx.$executeRawUnsafe(
            `INSERT INTO public.user_roles (tenant_id, user_id, role_id)
             VALUES ($1, $2, $3)
             ON CONFLICT DO NOTHING`,
            tenant.id,
            userId,
            roleIds.TENANT_ADMIN,
          );
        }

        return tenant;
      } catch (error) {
        this.logger.error(`Provisioning failed: ${error.message}`);
        throw new InternalServerErrorException(
          `Failed to provision tenant database: ${error.message}`,
        );
      }
    }, { timeout: 120000, maxWait: 15000 });
  }

  @Patch(":id")
  @RequirePermissions(Permissions.TenantsManage)
  async update(@Param("id") id: string, @Body() body: UpdateTenantDto) {
    try {
      return await this.prisma.tenant.update({
        where: { id },
        data: body,
      });
    } catch (error: any) {
      if (error.code === 'P2025') {
        throw new NotFoundException(`Tenant with ID ${id} not found`);
      }
      throw new InternalServerErrorException(`Failed to update tenant: ${error.message}`);
    }
  }

  @Delete(":id")
  @RequirePermissions(Permissions.TenantsManage)
  async remove(@Param("id") id: string) {
    try {
      return await this.prisma.tenant.update({
        where: { id },
        data: { status: 'DELETED', deletedAt: new Date() }
      });
    } catch (error: any) {
      if (error.code === 'P2025') {
        throw new NotFoundException(`Tenant with ID ${id} not found`);
      }
      throw new InternalServerErrorException("Failed to delete tenant");
    }
  }
}
