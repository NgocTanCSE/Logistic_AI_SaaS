import {
  Controller,
  Post,
  UseInterceptors,
  UploadedFile,
  UseGuards,
  Param,
  Body,
  BadRequestException,
  Request,
  NotFoundException,
  ForbiddenException,
} from '@nestjs/common';
import { FileInterceptor } from '@nestjs/platform-express';
import { JwtAuthGuard } from '../../../core/auth/jwt-auth.guard';
import { Permissions, PermissionsGuard, RequirePermissions } from 'shared-types';
import { S3Service } from '../services/s3.service';
import { PrismaService } from '../../../core/prisma/prisma.service';
import { SkipTenantTransaction } from '../../../core/tenant/skip-tenant-transaction.decorator';
import { ApiTags } from '@nestjs/swagger';

const ALLOWED_IMAGE_MIMES = ['image/jpeg', 'image/png', 'image/webp'];
const MAX_FILE_SIZE = 10 * 1024 * 1024; // 10MB

@ApiTags('Upload')
@Controller('mobile/uploads')
@UseGuards(JwtAuthGuard, PermissionsGuard)
export class UploadController {
  constructor(
    private readonly s3Service: S3Service,
    private readonly prisma: PrismaService,
  ) {}

  @Post('pod/:deliveryId')
  @SkipTenantTransaction()
  @RequirePermissions(Permissions.MobileUploads)
  @UseInterceptors(FileInterceptor('file', {
    limits: { fileSize: MAX_FILE_SIZE },
    fileFilter: (req, file, cb) => {
      if (!ALLOWED_IMAGE_MIMES.includes(file.mimetype)) {
        return cb(new BadRequestException('Only JPEG, PNG, and WebP images are allowed'), false);
      }
      cb(null, true);
    }
  }))
  async uploadPOD(
    @Param('deliveryId') deliveryId: string,
    @UploadedFile() file: any,
    @Body('type') type: 'IMAGE' | 'SIGNATURE',
    @Request() req: any,
    @Body('codCollected') codCollected?: string,
  ) {
    // Route này bỏ transaction tenant (xem @SkipTenantTransaction) vì có lời gọi
    // S3 có thể chạy lâu. Đổi lại, mọi truy vấn phải tự lọc tenantId: bypass RLS
    // nghĩa là DB không lọc hộ nữa.
    const tenantId = req.user?.tenant_id;
    if (!tenantId) {
      throw new ForbiddenException('Tenant context is required');
    }

    if (!file) {
      throw new BadRequestException('file is required');
    }

    if (type !== 'IMAGE' && type !== 'SIGNATURE') {
      throw new BadRequestException("type must be 'IMAGE' or 'SIGNATURE'");
    }

    // 1. Xác nhận delivery thuộc đúng tenant trước khi ghi.
    const delivery = await this.prisma.runAsPlatform<any>((db) =>
      db.delivery.findFirst({
        where: { id: deliveryId, tenantId },
        select: { id: true, driverId: true },
      }),
    );
    if (!delivery) {
      throw new NotFoundException('Delivery not found');
    }

    // 2. Tài xế chỉ được upload POD cho delivery của chính mình.
    if (req.user?.role === 'DRIVER') {
      const driver = await this.prisma.runAsPlatform<any>((db) =>
        db.driver.findFirst({ where: { userId: req.user.sub, tenantId }, select: { id: true } }),
      );
      if (!driver || delivery.driverId !== driver.id) {
        throw new ForbiddenException('You can only upload proof for your own deliveries');
      }
    }

    // 3. Upload S3 ngoài transaction.
    const folder = type === 'SIGNATURE' ? 'signatures' : 'pod';
    const result = await this.s3Service.uploadFile(file, folder);

    const updateData: any = {};
    if (type === 'SIGNATURE') {
      updateData.podSignatureUrl = result.url;
    } else {
      updateData.podImageUrl = result.url;
    }

    if (codCollected !== undefined && codCollected !== '') {
      const cod = Number(codCollected);
      // Number('12abc') là NaN; parseFloat('12abc') là 12 — chấp nhận số âm/NaN
      // ở đây là ghi sai tiền.
      if (!Number.isFinite(cod) || cod < 0) {
        throw new BadRequestException('codCollected không hợp lệ');
      }
      updateData.codAmountCollected = cod;
    }

    // Ảnh POD đủ để coi là giao thành công bước đầu (giữ hành vi cũ).
    updateData.status = 'DELIVERED';

    // 4. Ghi có điều kiện theo tenant: updateMany + where tenantId để không thể
    //    ghi sang delivery của tenant khác khi RLS đang bị bypass.
    await this.prisma.runAsPlatform<any>((db) =>
      db.delivery.updateMany({
        where: { id: deliveryId, tenantId },
        data: updateData,
      }),
    );

    return { ok: true, url: result.url };
  }
}
