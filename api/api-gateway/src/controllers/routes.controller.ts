import { Controller, Get } from '@nestjs/common';
import { SERVICES } from '../config/services.config';
import { ApiTags } from '@nestjs/swagger';

@ApiTags('Routes')
@Controller('routes')
export class RoutesController {
  @Get()
  list() {
    return {
      gateway: 'SmartLogi API Gateway v1.0',
      services: SERVICES.map((s) => ({
        name: s.name,
        prefix: s.prefix,
      })),
      endpoints: {
        auth: '/api/v1/tenant/auth/login',
        authRefresh: '/api/v1/auth/refresh-token; portal-specific: /api/v1/{tenant|admin|client|mobile}/auth/refresh',
        admin: '/api/v1/admin',
        tenant: '/api/v1/tenant',
        branches: '/api/v1/branches',
        inventory: '/api/v1/inventory',
        wms: '/api/v1/wms (alias -> /api/v1)',
        orders: '/api/v1/orders',
        returns: '/api/v1/return-requests, /api/v1/return-reasons',
        logistics: '/api/v1/logistics',
        customers: '/api/v1/client',
        client: '/api/v1/clients',
        publicTracking: '/api/v1/public/track, /api/v1/track',
        notifications: '/api/v1/notifications',
        ai: '/api/v1/ai',
        gps: '/api/v1/gps',
        gpsIngest: '/api/v1/gps/ingest (rewrite to gps-ingestion :8090/gps/batch)',
        webhooks: '/api/v1/webhooks',
        apiKeys: '/api/v1/api-keys',
      },
    };
  }
}
