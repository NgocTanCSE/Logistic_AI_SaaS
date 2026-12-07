export interface ServiceConfig {
  name: string;
  url: string;
  prefix: string;
  healthPath: string;
}

/**
 * 3B - modular monolith: toàn bộ API NestJS đã gộp vào `core-api`.
 *
 * Gateway chỉ còn làm BFF: xác thực ở edge, gom/chuẩn hoá response, rồi
 * chuyển tiếp xuống core-api (hoặc service Go / AI worker độc lập).
 */
export const CORE_API_URL = process.env.CORE_API_URL || 'http://core-api:8081';

/**
 * Rust API thay thế dần core-api.
 *
 * `RUST_API_URL` trỏ tới binary Rust. `RUST_PREFIXES` là danh sách tiền tố
 * (phân tách bằng dấu phẩy, khớp trên ranh giới segment) được chuyển sang Rust;
 * mọi path khác vẫn về core-api. Nhờ vậy canary 10% → 50% → 100% chỉ là đổi
 * biến môi trường, không sửa code và rollback là bỏ tiền tố khỏi danh sách.
 *
 * `RUST_CANARY_PERCENT` (0–100) chia theo hash ổn định của

 * `tenantSlug + path`, nên cùng một tenant luôn đi cùng một backend — không
 * nhảy qua lại giữa hai nguồn dữ liệu trong một phiên.
 */
export const RUST_API_URL = process.env.RUST_API_URL || 'http://rust-api:8080';

export const RUST_PREFIXES: string[] = (process.env.RUST_PREFIXES || '')
  .split(',')
  .map((value) => value.trim())
  .filter(Boolean);

export const RUST_CANARY_PERCENT = Math.max(
  0,
  Math.min(100, parseInt(process.env.RUST_CANARY_PERCENT || '0', 10) || 0),
);

/** Hash FNV-1a 32-bit — ổn định giữa các tiến trình, không cần crypto. */
function stableHash(value: string): number {
  let hash = 0x811c9dc5;
  for (let index = 0; index < value.length; index += 1) {
    hash ^= value.charCodeAt(index);
    hash = Math.imul(hash, 0x01000193) >>> 0;
  }
  return hash;
}

/**
 * Path này có đi sang Rust không.
 *
 * Chỉ chuyển khi **cả** tiền tố khớp **và** tenant rơi vào phần trăm canary.
 * Không có tenant (super admin) thì dùng chính path làm khoá để vẫn phân bổ
 * ổn định.
 */
export function shouldUseRust(path: string, tenantSlug?: string): boolean {
  if (RUST_PREFIXES.length === 0 || RUST_CANARY_PERCENT <= 0) return false;
  const matches = RUST_PREFIXES.some(
    (prefix) => path === prefix || path.startsWith(`${prefix}/`),
  );
  if (!matches) return false;
  if (RUST_CANARY_PERCENT >= 100) return true;
  const bucket = stableHash(`${tenantSlug || 'platform'}:${path}`) % 100;
  return bucket < RUST_CANARY_PERCENT;
}

export const SERVICES: ServiceConfig[] = [
  {
    name: 'core-api',
    url: CORE_API_URL,
    prefix: '/api/v1',
    healthPath: '/health',
  },
  // AI đã gộp vào rust-api (module `routes/ai.rs`). Giữ tên service để
  // `ROUTE_RULES` và health aggregation không phải đổi.
  {
    name: 'ai-worker',
    url: process.env.RUST_API_URL || 'http://rust-api:8080',
    prefix: '/api/v1',
    healthPath: '/api/v1/health',
  },
  // GPS + webhook đã gộp vào rust-api (xem `backend/rust-api/.../routes/gps.rs`
  // và `routes/webhook.rs`) — không còn service Go riêng để trỏ tới.
  {
    name: 'gps-ingestion',
    url: process.env.RUST_API_URL || 'http://rust-api:8080',
    prefix: '/api/v1',
    healthPath: '/api/v1/gps/health',
  },
  {
    name: 'webhook-service',
    url: process.env.RUST_API_URL || 'http://rust-api:8080',
    prefix: '/api/v1',
    healthPath: '/api/v1/inbound/webhooks/health',
  },
];

export const RATE_LIMIT = {
  global: parseInt(process.env.GATEWAY_RATE_LIMIT || '1000', 10),
  windowMs: 60 * 1000,
};

export function getJwtSecret(): string {
  const secret = process.env.JWT_SECRET;
  if (!secret) {
    throw new Error('JWT_SECRET environment variable is required. Set JWT_SECRET in your environment or .env file.');
  }
  return secret;
}

export const JWT_SECRET = process.env.JWT_SECRET || '';

export const REDIS_CONFIG = {
  host: process.env.REDIS_HOST || 'localhost',
  port: parseInt(process.env.REDIS_PORT || '6379', 10),
  password: process.env.REDIS_PASSWORD || undefined,
};

export interface RouteRule {
  /** Full path prefix, matched on a segment boundary (not a raw startsWith). */
  prefix: string;
  service: string;
  /** Optional rewrite applied to the path before forwarding. */
  mapPath?: (path: string) => string;
  /** Upstream timeout in milliseconds. */
  timeoutMs?: number;
}

/**
 * Routing table.
 *
 * Rules are matched longest-prefix-first on a segment boundary, so
 * `/api/v1/gps/batch` can never be swallowed by `/api/v1/gps`.
 */
export const ROUTE_RULES: RouteRule[] = [
  // --- Edge / infrastructure services (no Nest global prefix) ---
  // Driver GPS batches are handled by core-api (`POST /gps/batch`);
  // the Go ingestion service is exposed at a distinct path for devices.
  // Rust phục vụ đúng path gốc (`/api/v1/gps/ingest`, `/api/v1/inbound/webhooks/*`)
  // nên không cần `mapPath` nữa.
  { prefix: '/api/v1/gps/ingest', service: 'gps-ingestion', timeoutMs: 60000 },
  { prefix: '/api/v1/inbound/webhooks', service: 'webhook-service', timeoutMs: 15000 },
  // Rust phục vụ đúng path (`POST /api/v1/routing/solve`) nên bỏ `mapPath`.
  { prefix: '/api/v1/routing', service: 'ai-worker', timeoutMs: 120000 },

  // --- AI (rust-api, module `routes/ai.rs`) ---
  // `/api/v1/ai/models` là route hợp đồng Nest (bảng ai_models trong schema
  // tenant) — rule dài hơn phải đứng trước để không bị `/api/v1/ai` nuốt.
  { prefix: '/api/v1/ai/models', service: 'core-api' },
  { prefix: '/api/v1/ai/v1', service: 'ai-worker', timeoutMs: 60000 },
  { prefix: '/api/v1/ai', service: 'ai-worker', timeoutMs: 60000 },

  // --- Auth endpoints (most specific first) ---
  { prefix: '/api/v1/webhooks/stripe', service: 'core-api' },
  { prefix: '/api/v1/mobile/auth', service: 'core-api' },
  { prefix: '/api/v1/client/auth', service: 'core-api' },
  { prefix: '/api/v1/tenant/auth', service: 'core-api' },
  // Neutral refresh-token endpoint (`POST /auth/refresh-token`, orders module).
  // `/auth/login` in iam is a 410 Gone stub, so this rule only forwards.
  { prefix: '/api/v1/auth', service: 'core-api' },

  // --- Mobile: each sub-resource lives in a different service ---
  { prefix: '/api/v1/mobile/trips', service: 'core-api' },
  { prefix: '/api/v1/mobile/uploads', service: 'core-api', timeoutMs: 120000 },
  { prefix: '/api/v1/mobile/wallet', service: 'core-api' },
  // Batch GPS của app tài xế nằm ở module Logistics (core-api); rule
  // `/api/v1/mobile` sẽ nuốt mất nếu không khai báo riêng.
  { prefix: '/api/v1/mobile/gps-batch', service: 'core-api' },
  { prefix: '/api/v1/mobile', service: 'core-api' },

  // --- IAM ---
  { prefix: '/api/v1/admin', service: 'core-api' },
  { prefix: '/api/v1/tenant', service: 'core-api' },
  { prefix: '/api/v1/branches', service: 'core-api' },
  { prefix: '/api/v1/api-keys', service: 'core-api' },
  { prefix: '/api/v1/metrics', service: 'core-api' },

  // --- Order service ---
  { prefix: '/api/v1/orders', service: 'core-api', timeoutMs: 120000 },
  { prefix: '/api/v1/clients', service: 'core-api' },
  { prefix: '/api/v1/tracking', service: 'core-api' },
  { prefix: '/api/v1/webhooks', service: 'core-api' },
  // RMA controller is declared with an empty `@Controller()` and puts the
  // resource in the method path (`return-requests/:id/...`, `return-reasons`).
  // Without these two rules the requests never matched any prefix and fell
  // through the proxy, so the tenant portal saw a 404 on every RMA action.
  { prefix: '/api/v1/return-requests', service: 'core-api' },
  { prefix: '/api/v1/return-reasons', service: 'core-api' },

  // --- Inventory / WMS ---
  // `inventory/putaway-suggestion` nằm dưới `/api/v1/inventory` (core-api WMS).
  // Không có route putaway riêng ở path gốc, nên không thêm rule mới.
  { prefix: '/api/v1/inventory', service: 'core-api' },
  { prefix: '/api/v1/products', service: 'core-api', timeoutMs: 120000 },
  { prefix: '/api/v1/warehouses', service: 'core-api' },
  { prefix: '/api/v1/bins', service: 'core-api' },
  { prefix: '/api/v1/locations', service: 'core-api' },
  { prefix: '/api/v1/tasks', service: 'core-api' },
  { prefix: '/api/v1/waves', service: 'core-api' },
  // Legacy alias used by the tenant portal sidebar (`/wms/*`).
  // Rule này chỉ khớp đúng segment `/api/v1/wms` (và con của nó) rồi bỏ tiền tố;
  // `/api/v1/wmsx` không khớp vì matchRoute yêu cầu ranh giới segment. Vì vậy
  // nó không thể nuốt `/api/v1/waves`, `/api/v1/bins`... — những path đó có rule
  // riêng dưới đây.
  {
    prefix: '/api/v1/wms',
    service: 'core-api',
    mapPath: (path) => path.replace(/^\/api\/v1\/wms/, '/api/v1'),
  },

  // --- Logistics ---
  // `/api/v1/logistics/finance/*` (chi phí, SOS góc nhìn tài chính) và
  // `/api/v1/logistics/sos`, `/api/v1/logistics/returns` đều nằm dưới rule cha
  // `/api/v1/logistics`, nên không khai báo rule riêng cho chúng.
  { prefix: '/api/v1/logistics', service: 'core-api' },
  { prefix: '/api/v1/finance', service: 'core-api' },
  { prefix: '/api/v1/trips', service: 'core-api' },
  { prefix: '/api/v1/drivers', service: 'core-api' },
  { prefix: '/api/v1/vehicles', service: 'core-api' },
  { prefix: '/api/v1/geofences', service: 'core-api' },
  { prefix: '/api/v1/gps', service: 'core-api' },
  { prefix: '/api/v1/driver-app', service: 'core-api' },

  // --- Customer / public ---
  { prefix: '/api/v1/public', service: 'core-api' },
  { prefix: '/api/v1/track', service: 'core-api' },
  { prefix: '/api/v1/client', service: 'core-api' },

  // --- Notifications ---
  { prefix: '/api/v1/notifications', service: 'core-api' },

  // --- Health ---
  { prefix: '/api/v1/health', service: 'core-api' },
];

const SORTED_ROUTE_RULES = [...ROUTE_RULES].sort((a, b) => b.prefix.length - a.prefix.length);

/** Longest-prefix match on a path-segment boundary. */
export function matchRoute(path: string): RouteRule | null {
  for (const rule of SORTED_ROUTE_RULES) {
    if (path === rule.prefix || path.startsWith(`${rule.prefix}/`)) {
      return rule;
    }
  }
  return null;
}

/**
 * Paths that skip authentication (matched on a segment boundary).
 * Everything else must present a valid Bearer token at the edge.
 */
export const PUBLIC_PATHS = [
  '/health',
  '/api/health',
  '/routes',
  '/api/docs',
  '/api/gateway/health',
  // Public tracking + partner callbacks.
  '/api/v1/public',
  // Thiết bị GPS dùng GPS_AUTH_TOKEN và webhook dùng WEBHOOK_AUTH_TOKEN
  // (xác thực ngay trong rust-api) nên không được chặn bằng JWT ở edge.
  '/api/v1/gps/ingest',
  '/api/v1/track',
  '/api/v1/health',
  '/api/v1/webhooks/stripe',
  '/api/v1/inbound/webhooks',
  // Login / password recovery must be reachable before a token exists.
  '/api/v1/tenant/auth',
  '/api/v1/admin/auth',
  '/api/v1/client/auth',
  '/api/v1/mobile/auth',
  // `POST /api/v1/auth/refresh-token` is reached *because* the access token
  // expired, so it cannot require one; core-api verifies the refresh token with
  // the separate refresh secret. `POST /api/v1/auth/login` stays reachable too
  // so the deprecated endpoint can answer with its 410 Gone hint instead of a
  // misleading 401. No other path under `/api/v1/auth` exists.
  '/api/v1/auth/refresh-token',
  '/api/v1/auth/login',
];

/**
 * Paths handled by the gateway itself that must NOT be forwarded
 * to downstream services (exact-match check in ProxyMiddleware).
 */
export const PROXY_SKIP_PATHS = [
  '/health',
  '/api/health',
  '/routes',
  '/api/gateway/health',
  '/api/gateway/metrics',
  '/api/docs',
];
