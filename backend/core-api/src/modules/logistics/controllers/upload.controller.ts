import { Controller, Post, UseInterceptors, UploadedFile, UseGuards, Param, Body, BadRequestException, Request, NotFoundException, ForbiddenException } from '@nestjs/common';
import { FileInterceptor } from '@nestjs/platform-express';
import { JwtAuthGuard } from '../../../core/auth/jwt-auth.guard';
import { Permissions, PermissionsGuard, RequirePermissions } from 'shared-types';
import { S3Service } from '../services/s3.service';
import { PrismaService } from '../../../core/prisma/prisma.service';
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
    // 1. Xác nhận delivery tồn tại trong tenant hiện tại trước khi ghi.
    //    getTenantDb() chạy trong transaction của request nên RLS + search_path
    //    đã chặn delivery của tenant khác; không thấy nghĩa là không có quyền.
    const delivery = await this.prisma.getTenantDb().delivery.findUnique({
      where: { id: deliveryId },
      select: { id: true, driverId: true },
    });
    if (!delivery) {
      throw new NotFoundException('Delivery not found');
    }

    // 2. Tài xế chỉ được upload POD cho delivery của chính mình.
    if (req.user?.role === 'DRIVER') {
      const driver = await this.prisma.getTenantDb().driver.findFirst({
        where: { userId: req.user.sub },
      });
      if (!driver || delivery.driverId !== driver.id) {
        throw new ForbiddenException('You can only upload proof for your own deliveries');
      }
    }

    // 3. Upload to S3/MinIO
    // Kiểm tra file có thực sự đi kèm request; thiếu file sẽ khiến
    // s3Service.uploadFile(undefined, ...) ném lỗi mơ hồ bên trong transaction.
    if (!file) {
      throw new BadRequestException('file is required');
    }
    const folder = type === 'SIGNATURE' ? 'signatures' : 'pod';
    // Lưu ý: S3 upload nằm trong transaction của TenantSchemaInterceptor; nếu P99 tăng, tách route này sang platform path.
    const result = await this.s3Service.uploadFile(file, folder);

    // 4. Cập nhật thông tin Delivery (viết trong transaction của TenantSchemaInterceptor);
    const updateData: any = {};
    if (type === 'SIGNATURE') {
      updateData.podSignatureUrl = result.url;
    } else {
      updateData.podImageUrl = result.url;
    }

    if (codCollected) {
      const cod = parseFloat(codCollected);
      // parseFloat không validate; NaN hoặc giá trị âm là dữ liệu sai nghiệp vụ.
      if (isNaN(cod) || cod < 0) {
        throw new BadRequestException('codCollected không hợp lệ');
      }
      updateData.codAmountCollected = cod;
    }

    // Nếu đã có cả ảnh và chữ ký (hoặc chỉ cần 1 trong 2) thì đánh dấu thành công;
    // ảnh POD đủ coi như thành công bước đầu.
    updateData.status = 'DELIVERED';

    await this.prisma.getTenantDb().delivery.update({
      where: { id: deliveryId },
      data: updateData,
    });

    return { ok: true, url: result.url };
  }
}
