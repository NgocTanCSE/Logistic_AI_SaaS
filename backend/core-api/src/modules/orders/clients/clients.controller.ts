import { Controller, Get, Post, Param, Body, UseGuards, InternalServerErrorException } from "@nestjs/common";
import { JwtAuthGuard } from "../../../core/auth/jwt-auth.guard";
import { PermissionsGuard, RequirePermissions, Permissions } from "shared-types";
import { PrismaService } from "../../../core/prisma/prisma.service";
import { ApiTags } from "@nestjs/swagger";

@ApiTags("Clients")
@Controller("clients")
@UseGuards(JwtAuthGuard, PermissionsGuard)
export class ClientsController {
  constructor(private readonly prisma: PrismaService) {}

  @Post()
  @RequirePermissions(Permissions.ClientsManage)
  async createClient(@Body() body: { name: string }) {
    try {
      return await this.prisma.getTenantDb().client.create({ data: { name: body.name } });
    } catch (error) {
      throw new InternalServerErrorException("Failed to create client");
    }
  }

  @Post(":id/users")
  @RequirePermissions(Permissions.ClientsManage)
  async createClientUser(@Param("id") id: string, @Body() body: { email: string, fullName: string }) {
    try {
      return await this.prisma.getTenantDb().clientUser.create({ data: { clientId: id, ...body } });
    } catch (error) {
      throw new InternalServerErrorException("Failed to create client user");
    }
  }

  @Get()
  // Đọc danh sách khách hàng cần cho ô chọn khi tạo đơn; quyền ghi vẫn là
  // ClientsManage. Trước đây dùng ClientsManage cho cả GET nên điều phối và
  // quản lý kho (không có quyền quản lý khách) mở trang đơn là 403.
  @RequirePermissions(Permissions.ClientsRead)
  async listClients() {
    try {
      return await this.prisma.getTenantDb().client.findMany({ include: { users: true } });
    } catch (error) {
      throw new InternalServerErrorException("Failed to fetch clients");
    }
  }
}
