#!/usr/bin/env node
/**
 * C4a — Đo tải: p50/p95/p99 + error rate trên rust-api.
 *
 * Chạy một tập route đọc đại diện với `CONCURRENCY` worker trong `DURATION`
 * giây, rồi in phân vị + error rate. Dùng làm cổng hiệu năng tuyệt đối sau
 * khi Nest đã bị xoá: ngưỡng là `MAX_P95_MS`, không so với backend khác.
 *
 * Dùng:
 *   RUST_URL=http://127.0.0.1:8082 \
 *   TENANT_SLUG=demo-logistics-vn EMAIL=... PASSWORD=... \
 *   node scripts/rust/load.mjs
 *
 * Tuỳ chọn:
 *   DURATION=30        giây
 *   CONCURRENCY=8      số request song song
 *   ONLY=/orders,/inventory
 *   OUT=/tmp/load.json
 *   MAX_P95_MS=2000    ngưỡng p95 tuyệt đối; vượt thì exit 1
 *   MAX_ERROR_RATE=0.01
 */

import { writeFileSync } from 'node:fs';

const RUST_URL = (process.env.RUST_URL || 'http://127.0.0.1:8082').replace(/\/$/, '');
const TENANT_SLUG = process.env.TENANT_SLUG || 'demo-logistics-vn';
const EMAIL = process.env.EMAIL || '';
const PASSWORD = process.env.PASSWORD || '';
const DURATION = Number(process.env.DURATION || 30) * 1000;
const CONCURRENCY = Number(process.env.CONCURRENCY || 8);
const MAX_P95_MS = Number(process.env.MAX_P95_MS || 2000);
const MAX_ERROR_RATE = Number(process.env.MAX_ERROR_RATE || 0.01);

/** Route đọc đại diện: list lớn, list lồng quan hệ, tổng hợp, chi tiết nhẹ. */
const ALL_PATHS = [
  '/orders?limit=20',
  '/products?limit=50',
  '/inventory?limit=50',
  '/trips?limit=20',
  '/logistics/shipments?limit=20',
  '/logistics/returns?limit=20',
  '/inventory/ledger?limit=20',
  '/tenant/users?limit=20',
  '/tenant/dashboard/stats',
  '/logistics/finance/remittances?limit=20',
  '/bins?limit=50',
  '/warehouses?limit=20',
];

const ONLY = (process.env.ONLY || '')
  .split(',')
  .map((value) => value.trim())
  .filter(Boolean);

const paths = ONLY.length
  ? ALL_PATHS.filter((path) => ONLY.some((needle) => path.startsWith(needle)))
  : ALL_PATHS;

if (!EMAIL || !PASSWORD) {
  console.error('[load] Thiếu EMAIL/PASSWORD của tài khoản tenant.');
  process.exit(2);
}

/** Token đăng nhập một lần (rate limit 5/phút mỗi IP). */
let token = '';

async function login() {
  if (token) return token;

  for (let attempt = 0; attempt < 3; attempt += 1) {
    const response = await fetch(`${RUST_URL}/api/v1/tenant/auth/login`, {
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
      throw new Error(`login ${RUST_URL} HTTP ${response.status}`);
    }
    const accessToken = body?.accessToken || body?.access_token;
    if (!accessToken) throw new Error(`login ${RUST_URL} không trả accessToken`);
    token = accessToken;
    return token;
  }
  throw new Error(`login ${RUST_URL} bị giới hạn tần suất`);
}

/** Phân vị trên mảng đã sắp xếp tăng dần (nội suy tuyến tính). */
function percentile(sorted, fraction) {
  if (sorted.length === 0) return 0;
  const index = (sorted.length - 1) * fraction;
  const low = Math.floor(index);
  const high = Math.ceil(index);
  if (low === high) return sorted[low];
  return sorted[low] + (sorted[high] - sorted[low]) * (index - low);
}

/**
 * Chạy tải trong `DURATION` ms với `CONCURRENCY` worker.
 *
 * Mỗi worker lặp qua danh sách route theo vòng tròn để mọi route được gọi đều
 * nhau; đo theo từng route **và** tổng.
 */
async function measure(base, accessToken) {
  const perRoute = new Map(paths.map((path) => [path, { latencies: [], errors: 0 }]));
  const all = [];
  let errors = 0;
  let cursor = 0;
  const deadline = Date.now() + DURATION;

  const worker = async () => {
    while (Date.now() < deadline) {
      const path = paths[cursor % paths.length];
      cursor += 1;
      const started = performance.now();
      let status = 0;
      try {
        const response = await fetch(`${base}/api/v1${path}`, {
          headers: {
            authorization: `Bearer ${accessToken}`,
            'x-tenant-slug': TENANT_SLUG,
          },
        });
        status = response.status;
        // Đọc hết body: bỏ đọc thì không đo được chi phí serialize.
        await response.arrayBuffer();
      } catch {
        status = 0;
      }
      const elapsed = performance.now() - started;
      const bucket = perRoute.get(path);
      bucket.latencies.push(elapsed);
      all.push(elapsed);
      if (status === 0 || status >= 500) {
        errors += 1;
        bucket.errors += 1;
      }
    }
  };

  await Promise.all(Array.from({ length: CONCURRENCY }, worker));

  const sorted = [...all].sort((a, b) => a - b);
  return {
    base,
    requests: all.length,
    errors,
    errorRate: all.length === 0 ? 0 : errors / all.length,
    p50: percentile(sorted, 0.5),
    p95: percentile(sorted, 0.95),
    p99: percentile(sorted, 0.99),
    mean: all.reduce((sum, value) => sum + value, 0) / Math.max(all.length, 1),
    perRoute: [...perRoute].map(([path, bucket]) => {
      const routeSorted = [...bucket.latencies].sort((a, b) => a - b);
      return {
        path,
        requests: bucket.latencies.length,
        errors: bucket.errors,
        p95: percentile(routeSorted, 0.95),
      };
    }),
  };
}

const round = (value) => Math.round(value * 10) / 10;

const accessToken = await login();
console.log(`[load] ${RUST_URL} — ${CONCURRENCY} song song, ${DURATION / 1000}s`);
const result = await measure(RUST_URL, accessToken);

console.log('');
console.log('backend  request   lỗi    p50      p95      p99      mean');
console.log(
  `${result.base.padEnd(24)} ${String(result.requests).padStart(6)} ` +
    `${String(result.errors).padStart(4)}  ` +
    `${String(round(result.p50)).padStart(7)}ms ${String(round(result.p95)).padStart(7)}ms ` +
    `${String(round(result.p99)).padStart(7)}ms ${String(round(result.mean)).padStart(7)}ms`,
);

const slowest = [...result.perRoute].sort((a, b) => b.p95 - a.p95);
console.log('[load] route p95 chậm nhất:');
for (const route of slowest.slice(0, 5)) {
  console.log(
    `        ${route.path.padEnd(42)} p95 ${String(round(route.p95)).padStart(7)}ms ` +
      `· lỗi ${route.errors}/${route.requests}`,
  );
}

const report = {
  generatedAt: new Date().toISOString(),
  concurrency: CONCURRENCY,
  durationMs: DURATION,
  maxP95Ms: MAX_P95_MS,
  maxErrorRate: MAX_ERROR_RATE,
  result,
  slowest,
};

if (process.env.OUT) {
  writeFileSync(process.env.OUT, JSON.stringify(report, null, 2));
  console.log(`[load] báo cáo: ${process.env.OUT}`);
}

const errorRateOk = result.errorRate <= MAX_ERROR_RATE;
const p95Ok = result.p95 <= MAX_P95_MS;
if (!errorRateOk || !p95Ok) {
  console.error(
    `[load] KHÔNG đạt ngưỡng: p95 ${round(result.p95)}ms (≤ ${MAX_P95_MS}) ` +
      `· error rate ${(result.errorRate * 100).toFixed(2)}% (≤ ${MAX_ERROR_RATE * 100}%)`,
  );
  process.exit(1);
}
console.log('[load] đạt ngưỡng p95 và error rate.');
