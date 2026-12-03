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
    const folder = type === 'SIGNATURE' ? 'signatures' : 'pod';
    const result = await this.s3Service.uploadFile(file, folder);

    // 4. Cáº­p nháº­t thĂ´ng tin Delivery
    const updateData: any = {};
    if (type === 'SIGNATURE') {
      updateData.podSignatureUrl = result.url;
    } else {
      updateData.podImageUrl = result.url;
    }

    if (codCollected) {
      updateData.codAmountCollected = parseFloat(codCollected);
    }

    // Náº¿u Ä‘Ă£ cĂ³ cáº£ áº£nh vĂ  chá»¯ kĂ½ (hoáº·c chá»‰ cáº§n 1 tĂ¹y nghiá»‡p vá»¥), Ä‘Ă¡nh dáº¥u thĂ nh cĂ´ng
    // á»ž Ä‘Ă¢y ta giáº£ Ä‘á»‹nh nháº­n Ä‘Æ°á»£c áº£nh lĂ  coi nhÆ° thĂ nh cĂ´ng bÆ°á»›c Ä‘áº§u
    updateData.status = 'DELIVERED';

    await this.prisma.getTenantDb().delivery.update({
      where: { id: deliveryId },
      data: updateData,
    });

    return { ok: true, url: result.url };
  }
}
