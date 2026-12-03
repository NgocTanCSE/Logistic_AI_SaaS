import { Controller, Get, Header } from "@nestjs/common"
import { ApiTags } from '@nestjs/swagger'
import { MetricsService } from "../../../core/http/metrics.service"

@ApiTags('Metrics')
@Controller("metrics")
export class MetricsController {
  constructor(private readonly metrics: MetricsService) {}

  @Get()
  @Header('Content-Type', 'text/plain')
  metricsText() {
    return this.metrics.render()
  }
}
