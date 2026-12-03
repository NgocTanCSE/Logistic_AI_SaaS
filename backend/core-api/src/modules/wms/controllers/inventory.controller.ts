import { Controller, Get, Post, Body, Param, UseGuards, Request, Query, NotFoundException } from "@nestjs/common"
import { ApiTags } from "@nestjs/swagger"
import { IsString, IsNumber, Min } from "class-validator"
import { JwtAuthGuard } from "../../../core/auth/jwt-auth.guard"
import { PermissionsGuard, RequirePermissions, Permissions } from "shared-types"
import { InventoryService } from "../services/inventory.service"
import { PrismaService } from "../../../core/prisma/prisma.service"

// ValidationPipe toàn cục bật forbidNonWhitelisted nên body phải là class DTO.
class PutawaySuggestionDto {
  @IsString()
  sku!: string

  @IsNumber()
  @Min(1)
  quantity!: number
}

@ApiTags("Inventory")
@Controller("inventory")
@UseGuards(JwtAuthGuard, PermissionsGuard)
export class InventoryController {
  constructor(
    private readonly inventoryService: InventoryService,
    private readonly prisma: PrismaService
  ) {}

  @Get("summary")
  @RequirePermissions(Permissions.InventoryRead)
  async getSummary() {
    return this.inventoryService.getSummary()
  }

  @Get("ledger")
  @RequirePermissions(Permissions.InventoryRead)
  async getLedger(@Query("page") page: number, @Query("limit") limit: number) {
    return this.inventoryService.getLedger({ page: Number(page || 1), limit: Number(limit || 20) })
  }

  @Post("adjust")
  @RequirePermissions(Permissions.InventoryAdjust)
  async adjustStock(@Body() body: { inventoryId?: string, sku?: string, qtyChange: number, reason: string }, @Request() req: any) {
    let inventoryId = body.inventoryId;
    if (!inventoryId && body.sku) {
      const product = await this.prisma.getTenantDb().product.findFirst({
        where: { sku: body.sku, tenantId: this.prisma.currentTenant.tenantId },
      });
      if (!product) throw new NotFoundException(`Product SKU ${body.sku} not found`);
      const inventory = await this.prisma.getTenantDb().inventory.findFirst({ where: { productId: product.id } });
      if (!inventory) throw new NotFoundException(`No inventory record found for SKU ${body.sku}`);
      inventoryId = inventory.id;
    }
    return this.inventoryService.adjustStock(inventoryId!, body.qtyChange, body.reason, req.user?.sub || "00000000-0000-0000-0000-000000000000")
  }

  @Post("receive")
  @RequirePermissions(Permissions.InventoryAdjust)
  async receiveStock(@Body() body: { sku?: string, binBarcode?: string, warehouseId?: string, binId?: string, productId?: string, quantity: number, reason?: string }, @Request() req: any) {
    let { warehouseId, binId, productId } = body;
    
    if (body.sku) {
      const product = await this.prisma.getTenantDb().product.findFirst({
        where: { sku: body.sku, tenantId: this.prisma.currentTenant.tenantId },
      });
      if (!product) throw new NotFoundException(`Product SKU ${body.sku} not found`);
      productId = product.id;
    }
    
    if (body.binBarcode) {
      const bin = await this.prisma.getTenantDb().bin.findFirst({
        where: { barcode: body.binBarcode, tenantId: this.prisma.currentTenant.tenantId },
      });
      if (!bin) throw new NotFoundException(`Bin barcode ${body.binBarcode} not found`);
      binId = bin.id;
      warehouseId = bin.warehouseId;
    }

    if (!warehouseId || !binId || !productId) {
      throw new NotFoundException("Missing required IDs or could not resolve them from SKU/Barcode");
    }

    return this.inventoryService.receiveStock({
      warehouseId, binId, productId, quantity: body.quantity, reason: body.reason || "RECEIVE"
    }, req.user?.sub || "00000000-0000-0000-0000-000000000000");
  }

  @Post("transfer")
  @RequirePermissions(Permissions.InventoryAdjust)
  async transferStock(@Body() body: { barcode?: string, sourceBin?: string, destBin?: string, sourceInventoryId?: string, targetBinId?: string, quantity: number, reason?: string }, @Request() req: any) {
    let { sourceInventoryId, targetBinId } = body;

    if (body.barcode && body.sourceBin) {
      // Find inventory by product barcode or SKU in source bin
      const product = await this.prisma.getTenantDb().product.findFirst({
        where: { OR: [{ barcode: body.barcode }, { sku: body.barcode }] }
      });
      if (!product) throw new NotFoundException(`Product ${body.barcode} not found`);

      const srcBin = await this.prisma.getTenantDb().bin.findFirst({
        where: { barcode: body.sourceBin, tenantId: this.prisma.currentTenant.tenantId },
      });
      if (!srcBin) throw new NotFoundException(`Source bin ${body.sourceBin} not found`);

      const inv = await this.prisma.getTenantDb().inventory.findFirst({
        where: { productId: product.id, binId: srcBin.id }
      });
      if (!inv) throw new NotFoundException(`Inventory for ${body.barcode} in ${body.sourceBin} not found`);
      
      sourceInventoryId = inv.id;
    }

    if (body.destBin) {
      const dstBin = await this.prisma.getTenantDb().bin.findFirst({
        where: { barcode: body.destBin, tenantId: this.prisma.currentTenant.tenantId },
      });
      if (!dstBin) throw new NotFoundException(`Destination bin ${body.destBin} not found`);
      targetBinId = dstBin.id;
    }

    if (!sourceInventoryId || !targetBinId) {
      throw new NotFoundException("Missing required IDs or could not resolve them from barcodes");
    }

    return this.inventoryService.transferStock({
      sourceInventoryId, targetBinId, quantity: body.quantity, reason: body.reason || "TRANSFER"
    }, req.user?.sub || "00000000-0000-0000-0000-000000000000");
  }

  /**
   * Gợi ý bin cất hàng: chọn bin còn nhiều sức chứa (kg) nhất trong kho ACTIVE.
   * Tải hiện tại = tồn của chính SKU này trong bin × weightKg đơn vị (schema
   * không có cột tải thực cấp bin để cộng dồn mọi SKU). Bin đầy vẫn được trả
   * về với sufficient = false thay vì ném lỗi.
   */
  @Post("putaway-suggestion")
  @RequirePermissions(Permissions.InventoryRead)
  async putawaySuggestion(@Body() body: PutawaySuggestionDto) {
    const db = this.prisma.getTenantDb()
    const product = await db.product.findFirst({
      where: { sku: body.sku, tenantId: this.prisma.currentTenant.tenantId },
      select: { id: true, sku: true, weightKg: true, volumeCbm: true },
    })
    if (!product) throw new NotFoundException(`Product SKU ${body.sku} not found`)

    const bins = await db.bin.findMany({
      where: { warehouse: { status: "ACTIVE", deletedAt: null } },
      include: {
        warehouse: true,
        rack: { include: { zone: true } },
        // Chỉ lấy tồn của chính SKU đang xét để tính tải hiện tại.
        inventory: { where: { productId: product.id } },
      },
    })

    if (bins.length === 0) {
      return {
        bin: null,
        warehouse: null,
        binCode: "",
        warehouseCode: "",
        zone: "",
        remainingVolume: 0,
        availableWeightKg: 0,
        sufficient: false,
        requestedQuantity: body.quantity,
        reason: "Không có kho ACTIVE nào có bin để cất hàng",
      }
    }

    const unitWeightKg = Number(product.weightKg) || 0
    const unitVolumeCbm = Number(product.volumeCbm) || 0
    const requestedWeightKg = unitWeightKg * body.quantity

    const candidates = bins.map((bin: any) => {
      // Tồn của chính SKU này trong bin × khối lượng/thể tích đơn vị của nó.
      // Bin trống có tải 0 nên bin maxWeightKg lớn nhất sẽ thắng.
      const currentWeightKg = (bin.inventory || []).reduce(
        (total: number, row: any) =>
          total + (Number(row.quantityOnHand) || 0) * unitWeightKg,
        0,
      )
      const currentVolumeCbm = (bin.inventory || []).reduce(
        (total: number, row: any) =>
          total + (Number(row.quantityOnHand) || 0) * unitVolumeCbm,
        0,
      )
      const maxWeightKg = Number(bin.maxWeightKg) || 0
      const maxVolumeCbm = Number(bin.maxVolumeCbm) || 0
      return {
        bin,
        remainingWeightKg: maxWeightKg - currentWeightKg,
        remainingVolumeCbm: maxVolumeCbm - currentVolumeCbm,
      }
    })

    // Sắp giảm dần theo sức chứa còn lại; bin đầy vẫn nằm trong danh sách nên
    // không ném lỗi, chỉ đánh dấu sufficient = false.
    candidates.sort((a, b) => b.remainingWeightKg - a.remainingWeightKg)
    const best = candidates[0]
    const availableWeightKg = Math.max(0, Number(best.remainingWeightKg.toFixed(3)))
    // Đủ chỗ theo tải trọng còn lại của bin tốt nhất; bin đầy thì trả
    // sufficient = false chứ không ném lỗi.
    const sufficient =
      requestedWeightKg > 0
        ? best.remainingWeightKg >= requestedWeightKg
        : availableWeightKg > 0

    return {
      bin: {
        id: best.bin.id,
        code: best.bin.barcode,
        warehouseId: best.bin.warehouseId,
        zone: best.bin.rack?.zone?.code ?? "",
      },
      warehouse: {
        id: best.bin.warehouse.id,
        code: best.bin.warehouse.code,
        name: best.bin.warehouse.name,
      },
      // Bản phẳng để trang putaway hiện tại (đọc binCode/warehouseCode) dùng
      // được ngay khi chuyển sang NEXT_PUBLIC_DATA_SOURCE=api.
      binCode: best.bin.barcode,
      warehouseCode: best.bin.warehouse.code,
      zone: best.bin.rack?.zone?.code ?? "",
      // Trang putaway khai báo remainingVolume; trả sức chứa thể tích còn lại
      // thực tế của bin (cbm), không phải hằng số.
      remainingVolume: Math.max(0, Number(best.remainingVolumeCbm.toFixed(3))),
      availableWeightKg,
      sufficient,
      requestedQuantity: body.quantity,
    }
  }

  /**
   * Danh sách tồn kho của tenant. Portal gọi `GET /inventory` cho bảng tồn và
   * trang điều chỉnh; trước đây chỉ có `/inventory/summary` và `/inventory/ledger`
   * nên bảng chính 404.
   */
  @Get()
  @RequirePermissions(Permissions.InventoryRead)
  async list(
    @Query("page") page: number = 1,
    @Query("limit") limit: number = 50,
    @Query("warehouseId") warehouseId?: string,
    @Query("sku") sku?: string,
    @Query("search") search?: string,
  ) {
    const skip = (Number(page || 1) - 1) * Number(limit || 50)
    const take = Math.min(Number(limit) || 50, 200)

    const where: any = {}
    if (warehouseId) where.warehouseId = warehouseId
    if (sku || search) {
      const term = (sku || search) as string
      where.product = {
        OR: [
          { sku: { contains: term, mode: 'insensitive' } },
          { name: { contains: term, mode: 'insensitive' } },
          { barcode: { contains: term, mode: 'insensitive' } },
        ],
      }
    }

    const db = this.prisma.getTenantDb()
    const [data, total] = await Promise.all([
      db.inventory.findMany({
        where,
        skip,
        take,
        include: { product: true, bin: true, warehouse: true },
        orderBy: [{ warehouseId: 'asc' }, { productId: 'asc' }],
      }),
      db.inventory.count({ where }),
    ])

    return {
      data,
      meta: {
        total,
        page: Number(page || 1),
        limit: take,
        totalPages: Math.ceil(total / take),
      },
    }
  }

  @Get(":id")
  @RequirePermissions(Permissions.InventoryRead)
  async detail(@Param("id") id: string) {
    const record = await this.prisma.getTenantDb().inventory.findUnique({
      where: { id },
      include: { product: true, bin: true, warehouse: true },
    })
    if (!record) throw new NotFoundException(`Inventory ${id} not found`)
    return record
  }
}
