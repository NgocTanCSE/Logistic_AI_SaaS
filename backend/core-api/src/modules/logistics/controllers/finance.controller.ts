import { Controller, Get, Post, Patch, Body, UseGuards, Query, Param, UseInterceptors, UploadedFile, BadRequestException, NotFoundException, ConflictException } from "@nestjs/common"
import { FileInterceptor } from "@nestjs/platform-express"
import { JwtAuthGuard } from "../../../core/auth/jwt-auth.guard"
import { PermissionsGuard, RequirePermissions, Permissions } from "shared-types"
import { LogisticsService } from "../services/logistics.service"
import { PrismaService } from "../../../core/prisma/prisma.service"
import * as XLSX from "xlsx"
import { ApiTags } from "@nestjs/swagger"

const ALLOWED_EXCEL_MIMES = [
  'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet',
  'application/vnd.ms-excel',
  'text/csv',
];

const MAX_FILE_SIZE = 10 * 1024 * 1024; // 10MB

@ApiTags('Finance')
@Controller("logistics/finance")
@UseGuards(JwtAuthGuard, PermissionsGuard)
export class FinanceController {
  constructor(
    private readonly logisticsService: LogisticsService,
    private readonly prisma: PrismaService,
  ) {}

  @Get("remittances")
  @RequirePermissions(Permissions.TripsRead)
  async listRemittances(@Query() query: any) {
    return this.logisticsService.getRemittances(query)
  }

  @Patch("remittances/:id/status")
  @RequirePermissions(Permissions.TripsDispatch)
  async approveRemittance(@Param("id") id: string, @Body() body: { status: string }) {
    return this.logisticsService.updateRemittanceStatus(id, body.status)
  }

  @Post("reconcile")
  @RequirePermissions(Permissions.TripsDispatch)
  @UseInterceptors(FileInterceptor('file', {
    limits: { fileSize: MAX_FILE_SIZE },
    fileFilter: (req, file, cb) => {
      if (!ALLOWED_EXCEL_MIMES.includes(file.mimetype)) {
        return cb(new BadRequestException('Only Excel and CSV files are allowed'), false);
      }
      cb(null, true);
    }
  }))
  async reconcileBankStatement(@UploadedFile() file: any) {
    if (!file) {
      throw new BadRequestException("No file uploaded");
    }

    // 1. Äá»c file Excel tá»« ngĂ¢n hĂ ng
    const workbook = XLSX.read(file.buffer, { type: 'buffer' });
    const sheet = workbook.Sheets[workbook.SheetNames[0]];
    const data: any[] = XLSX.utils.sheet_to_json(sheet);

    // 2. Map data sang format chuáº©n (Reference, Amount, Date)
    const entries = data.map(row => ({
      reference: String(row['Reference'] || row['Ná»™i dung'] || ''),
      amount: Number(row['Amount'] || row['Sá»‘ tiá»n'] || 0),
      transactionDate: String(row['Date'] || row['NgĂ y'] || ''),
    }));

    // 3. Thá»±c hiá»‡n Ä‘á»‘i soĂ¡t
    return this.logisticsService.reconcileBankStatement(entries);
  }

  @Get("expenses")
  @RequirePermissions(Permissions.TripsRead)
  async listExpenses(@Query("driverId") driverId?: string) {
    // Portal quản lý chi phí gọi không kèm driverId để xem toàn bộ phiếu chi
    // của tenant; app tài xế gọi kèm driverId để chỉ thấy phiếu của mình.
    return this.logisticsService.getDriverExpenses(driverId)
  }

  @Get("sos")
  @RequirePermissions(Permissions.TripsRead)
  async listSos(@Query("status") status: string) {
    return this.logisticsService.getSosAlerts(status)
  }

  @Patch("sos/:id/resolve")
  @RequirePermissions(Permissions.TripsDispatch)
  async resolveSos(@Param("id") id: string, @Body() body: { status: string }) {
    return this.logisticsService.resolveSos(id, body.status)
  }

  /**
   * Duyệt/từ chối chi phí tài xế. Trạng thái đã quyết định thì không cho đổi
   * lại để tránh ghi đè quyết toán đã chốt.
   */
  @Patch("expenses/:id/decision")
  @RequirePermissions(Permissions.TripsDispatch)
  async decideExpense(
    @Param("id") id: string,
    @Body() body: { decision: "APPROVED" | "REJECTED"; note?: string },
  ) {
    // Chỉ nhận hai quyết định hợp lệ; tránh ghi trạng thái lạ vào cột status.
    if (body.decision !== "APPROVED" && body.decision !== "REJECTED") {
      throw new BadRequestException("decision must be APPROVED or REJECTED")
    }

    const expense = await this.prisma.getTenantDb().driverExpense.findUnique({ where: { id } })
    if (!expense) throw new NotFoundException(`Expense ${id} not found`)
    // Chỉ phiếu đang chờ duyệt mới được quyết định; mọi trạng thái đã chốt
    // (APPROVED/REJECTED...) trả 409 thay vì ghi đè.
    if (expense.status !== "PENDING" && expense.status !== "SUBMITTED") {
      throw new ConflictException(`Expense ${id} already ${expense.status}`)
    }

    const data: { status: string; note?: string } = { status: body.decision }
    if (typeof body.note === "string" && body.note.trim().length > 0) {
      data.note = body.note
    }

    // Trả kèm trip + driver.user để portal map được mã chuyến và tên tài xế.
    return this.prisma.getTenantDb().driverExpense.update({
      where: { id },
      data,
      include: { trip: true, driver: { include: { user: true } } },
    })
  }

  @Post("ai/feedback")
  @RequirePermissions(Permissions.TripsDispatch)
  async submitAiFeedback(@Body() body: any) {
    return this.logisticsService.submitAiFeedback(body)
  }
}
