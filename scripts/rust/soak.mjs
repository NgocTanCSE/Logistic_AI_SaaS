#!/usr/bin/env node
/**
 * C4b — Soak: chạy tải liên tục trong nhiều giờ và ghi lại error rate / p95
 * theo từng cửa sổ thời gian, để thấy xu hướng (rò rỉ bộ nhớ, connection pool
 * cạn, RLS sai sau khi transaction bị rollback…) mà một lần đo tải ngắn không
 * thấy.
 *
 * Chạy *song song* cả hai backend để phát hiện một bên chết mà bên kia vẫn
 * sống — đúng tình huống canary 100%.
 *
 * Dùng:
 *   RUST_URL=http://127.0.0.1:8082 TENANT_SLUG=... EMAIL=... PASSWORD=... \
 *   node scripts/rust/soak.mjs
 *
 * Tuỳ chọn:
 *   HOURS=168         thời gian soak (mặc định 7 ngày = 168h)
 *   WINDOW=300        giây mỗi cửa sổ báo cáo
 *   CONCURRENCY=4
 *   OUT=/tmp/soak.jsonl   ghi JSONL, mỗi cửa sổ một dòng (append)
 *   MAX_ERROR_RATE=0.01   ngưỡng error rate của Rust
 *   MAX_P95_MS=2000       ngưỡng tuyệt đối p95 (chống chậm dần)
 *   RPS=10                số request/giây (phải dưới rate limit gateway)
 *
 * Lưu ý rate limit: gateway mặc định chặn 1000 request/phút cho mỗi IP. Soak
 * chạy nhanh hơn ngưỡng đó sẽ tự tạo ra 429 và báo "lỗi" giả. `RPS` mặc định
 * 10 (600/phút) để đo xu hướng dài hạn mà không tự bắn vào giới hạn. Muốn đo
 * năng lực thật thì dùng `load.mjs`, nơi gọi thẳng backend.
 *
 * Soak 7 ngày thật sự cần một máy chạy liên tục; script này chạy được cả bản
 * ngắn (HOURS=0.05) để kiểm cơ chế, và bản dài để nghiệm thu C4.
 */

import { appendFileSync } from 'node:fs';

const RUST_URL = (process.env.RUST_URL || 'http://127.0.0.1:8082').replace(/\/$/, '');
const NEST_URL = (process.env.NEST_URL || '').replace(/\/$/, '');
const TENANT_SLUG = process.env.TENANT_SLUG || 'demo-logistics-vn';
const EMAIL = process.env.EMAIL || '';
const PASSWORD = process.env.PASSWORD || '';
const HOURS = Number(process.env.HOURS || 168);
const WINDOW_MS = Number(process.env.WINDOW || 300) * 1000;
const CONCURRENCY = Number(process.env.CONCURRENCY || 4);
const MAX_ERROR_RATE = Number(process.env.MAX_ERROR_RATE || 0.01);
const MAX_P95_MS = Number(process.env.MAX_P95_MS || 2000);
const OUT = process.env.OUT || '';
const RPS = Number(process.env.RPS || 10);

if (!EMAIL || !PASSWORD) {
  console.error('[soak] Thiếu EMAIL/PASSWORD của tài khoản tenant.');
  process.exit(2);
}

/** Route bao phủ cả list lớn, list lồng, tổng hợp và chi tiết. */
const PATHS = [
  '/orders?limit=20',
  '/inventory?limit=50',
  '/trips?limit=20',
  '/inventory/ledger?limit=20',
  '/tenant/dashboard/stats',
  '/tenant/users?limit=20',
  '/logistics/returns?limit=20',
  '/warehouses?limit=20',
];

/**
 * Token dùng lại giữa các cửa sổ.
 *
 * Đăng nhập lại mỗi cửa sổ sẽ chạm giới hạn 5 lần/phút của chính endpoint login
 * (và biến soak thành phép thử rate limit, không phải phép thử ổn định). Chỉ
 * đăng nhập lại khi backend trả 401 — đó mới là hồi quy cần bắt.
 */
const tokens = new Map();

async function login(base, force = false) {
  if (!force && tokens.has(base)) return tokens.get(base);

  for (let attempt = 0; attempt < 3; attempt += 1) {
    const response = await fetch(`${base}/api/v1/tenant/auth/login`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-tenant-slug': TENANT_SLUG },
      body: JSON.stringify({ email: EMAIL, password: PASSWORD }),
    });
    if (response.status === 429) {
      await new Promise((resolve) => setTimeout(resolve, 65_000));
      continue;
    }
    const body = await response.json().catch(() => null);
    if (response.status !== 200 && response.status !== 201) {
      throw new Error(`login ${base} HTTP ${response.status}`);
    }
    const token = body?.accessToken || body?.access_token;
    if (!token) throw new Error(`login ${base} không trả accessToken`);
    tokens.set(base, token);
    return token;
  }
  throw new Error(`login ${base} bị giới hạn tần suất`);
}

function percentile(sorted, fraction) {
  if (sorted.length === 0) return 0;
  const index = (sorted.length - 1) * fraction;
  const low = Math.floor(index);
  const high = Math.ceil(index);
  if (low === high) return sorted[low];
  return sorted[low] + (sorted[high] - sorted[low]) * (index - low);
}

/**
 * Một cửa sổ đo trên một backend. Đăng nhập lại mỗi cửa sổ để bắt được lỗi
 * "token hết hạn nhưng refresh hỏng" — đúng thứ soak phải phát hiện.
 */
async function window(base, label) {
  let token;
  try {
    token = await login(base);
  } catch (error) {
    // Không đăng nhập được thì vẫn phải chiếm đúng một cửa sổ thời gian; nếu
    // trả về ngay, vòng lặp ngoài sẽ quay cuồng hàng nghìn lần và che mất sự
    // cố thay vì báo cáo nó.
    await new Promise((resolve) => setTimeout(resolve, WINDOW_MS));
    return {
      at: new Date().toISOString(),
      backend: label,
      requests: 0,
      errors: 0,
      throttled: 0,
      errorRate: 1,
      p50: 0,
      p95: 0,
      p99: 0,
      loginFailed: String(error.message).slice(0, 160),
    };
  }

  const latencies = [];
  let errors = 0;
  let throttled = 0;
  let cursor = 0;
  const deadline = Date.now() + WINDOW_MS;
  // Nhịp đều để không tự vượt rate limit của gateway (mặc định 1000/phút).
  const gap = RPS > 0 ? Math.max(1, Math.round((1000 / RPS) * CONCURRENCY)) : 0;

  const worker = async () => {
    while (Date.now() < deadline) {
      const path = PATHS[cursor % PATHS.length];
      cursor += 1;
      const started = performance.now();
      let status = 0;
      try {
        const response = await fetch(`${base}/api/v1${path}`, {
          headers: { authorization: `Bearer ${token}`, 'x-tenant-slug': TENANT_SLUG },
        });
        status = response.status;
        await response.arrayBuffer();
        if (status === 401) {
          // Access token 15 phút: 401 giữa phiên là hồi quy (hoặc hết hạn);
          // đăng nhập lại một lần rồi đếm là lỗi để vẫn nhìn thấy tín hiệu.
          token = await login(base, true).catch(() => token);
        }
      } catch {
        status = 0;
      }
      latencies.push(performance.now() - started);
      // 429 là do chính soak vượt rate limit, không phải backend hỏng — đếm
      // riêng để không báo động giả.
      if (status === 429) throttled += 1;
      else if (status === 0 || status >= 400) errors += 1;

      if (gap > 0) await new Promise((resolve) => setTimeout(resolve, gap));
    }
  };

  await Promise.all(Array.from({ length: CONCURRENCY }, worker));

  const sorted = [...latencies].sort((a, b) => a - b);
  const counted = Math.max(latencies.length - throttled, 1);
  return {
    at: new Date().toISOString(),
    backend: label,
    requests: latencies.length,
    errors,
    throttled,
    errorRate: latencies.length === 0 ? 0 : errors / counted,
    p50: Math.round(percentile(sorted, 0.5) * 10) / 10,
    p95: Math.round(percentile(sorted, 0.95) * 10) / 10,
    p99: Math.round(percentile(sorted, 0.99) * 10) / 10,
  };
}

const deadline = Date.now() + HOURS * 3600 * 1000;
console.log(
  `[soak] ${HOURS}h, cửa sổ ${WINDOW_MS / 1000}s, ${CONCURRENCY} song song — Rust ${RUST_URL}` +
    (NEST_URL ? ` · Nest ${NEST_URL}` : ''),
);
console.log('[soak] lúc      backend  req    lỗi  chặn   tỉ lệ    p50      p95      p99');

let windows = 0;
let failures = 0;

while (Date.now() < deadline) {
  const results = await Promise.all([
    window(RUST_URL, 'rust'),
    ...(NEST_URL ? [window(NEST_URL, 'nest')] : []),
  ]);

  for (const result of results) {
    windows += 1;
    if (OUT) appendFileSync(OUT, `${JSON.stringify(result)}\n`);
    console.log(
      `        ${result.at.slice(11, 19)}  ${result.backend.padEnd(6)} ` +
        `${String(result.requests).padStart(5)} ${String(result.errors).padStart(5)} ` +
        `${String(result.throttled ?? 0).padStart(5)}  ` +
        `${(result.errorRate * 100).toFixed(2).padStart(6)}% ` +
        `${String(result.p50).padStart(7)}ms ${String(result.p95).padStart(7)}ms ` +
        `${String(result.p99).padStart(7)}ms` +
        (result.loginFailed ? `  login: ${result.loginFailed}` : ''),
    );

    // Chỉ Rust phải đạt ngưỡng; Nest là mốc so sánh.
    if (result.backend === 'rust') {
      if (result.errorRate > MAX_ERROR_RATE || result.p95 > MAX_P95_MS) {
        failures += 1;
        console.error(
          `[soak] cửa sổ vượt ngưỡng (error ${(result.errorRate * 100).toFixed(2)}% > ` +
            `${(MAX_ERROR_RATE * 100).toFixed(2)}% hoặc p95 ${result.p95}ms > ${MAX_P95_MS}ms)`,
        );
      }
    }
  }
}

console.log('');
if (failures > 0) {
  console.error(`[soak] KHÔNG đạt: ${failures} cửa sổ vượt ngưỡng trên ${windows} cửa sổ.`);
  process.exit(1);
}
console.log(`[soak] đạt: ${windows} cửa sổ, không cửa sổ nào vượt ngưỡng.`);
