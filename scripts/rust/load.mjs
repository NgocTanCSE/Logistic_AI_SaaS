#!/usr/bin/env node
/**
 * C4a — Đo tải: p50/p95/p99 + error rate cho Nest và Rust trên cùng dữ liệu.
 *
 * Mục đích: điều kiện cutover trong `tasks/plan-full-cutover.md` yêu cầu
 * `p95 ≤ 1,5 × Nest`. Harness này chạy cùng một tập route đọc trên cả hai
 * backend, cùng concurrency, và in bảng so sánh.
 *
 * Chạy tuần tự từng backend để hai bên không giành CPU của nhau — đây là phép
 * đo *so sánh*, không phải đo tuyệt đối trên máy rảnh.
 *
 * Dùng:
 *   NEST_URL=http://127.0.0.1:8081 RUST_URL=http://127.0.0.1:8082 \
 *   TENANT_SLUG=demo-logistics-vn EMAIL=... PASSWORD=... \
 *   node scripts/rust/load.mjs
 *
 * Tuỳ chọn:
 *   DURATION=30        giây mỗi backend
 *   CONCURRENCY=8      số request song song
 *   ONLY=/orders,/inventory
 *   OUT=/tmp/load.json
 *   MAX_RATIO=1.5      ngưỡng p95 so Nest; vượt thì exit 1
 */

import { writeFileSync } from 'node:fs';

const NEST_URL = (process.env.NEST_URL || 'http://127.0.0.1:8081').replace(/\/$/, '');
const RUST_URL = (process.env.RUST_URL || 'http://127.0.0.1:8082').replace(/\/$/, '');
const TENANT_SLUG = process.env.TENANT_SLUG || 'demo-logistics-vn';
const EMAIL = process.env.EMAIL || '';
const PASSWORD = process.env.PASSWORD || '';
const DURATION = Number(process.env.DURATION || 30) * 1000;
const CONCURRENCY = Number(process.env.CONCURRENCY || 8);
const MAX_RATIO = Number(process.env.MAX_RATIO || 1.5);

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

/** Token theo backend — đăng nhập một lần cho mỗi `base` (rate limit 5/phút). */
const tokens = new Map();

async function login(base) {
  if (tokens.has(base)) return tokens.get(base);

  // Backend giới hạn 5 lần đăng nhập/phút; đo hai lượt liền nhau trên cùng một
  // backend (vd cùng đi qua gateway) sẽ chạm 429. Chờ đúng cửa sổ rồi thử lại.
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
async function measure(base, token) {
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
            authorization: `Bearer ${token}`,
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

// `SINGLE=1`: chỉ đo `RUST_URL`. Dùng khi so hai lượt canary (0% và 100%) —
// cả hai đều đi qua gateway nên phép đo công bằng, không phải so
// "Nest trực tiếp" với "Rust sau proxy".
const SINGLE = process.env.SINGLE === '1';

if (SINGLE) {
  const token = await login(RUST_URL);
  console.log(`[load] ${RUST_URL} — ${CONCURRENCY} song song, ${DURATION / 1000}s`);
  const result = await measure(RUST_URL, token);
  console.log(
    `[load] ${RUST_URL} req=${result.requests} lỗi=${result.errors} ` +
      `p50=${round(result.p50)}ms p95=${round(result.p95)}ms p99=${round(result.p99)}ms`,
  );
  if (process.env.OUT) {
    writeFileSync(
      process.env.OUT,
      JSON.stringify({ generatedAt: new Date().toISOString(), single: true, result }, null, 2),
    );
  }
  process.exit(0);
}

const nestToken = await login(NEST_URL);
console.log(`[load] Nest ${NEST_URL} — ${CONCURRENCY} song song, ${DURATION / 1000}s`);
const nest = await measure(NEST_URL, nestToken);

// Nghỉ giữa hai lượt để pool/kết nối của backend trước lắng xuống.
await new Promise((resolve) => setTimeout(resolve, 3000));

const rustToken = await login(RUST_URL);
console.log(`[load] Rust ${RUST_URL} — ${CONCURRENCY} song song, ${DURATION / 1000}s`);
const rust = await measure(RUST_URL, rustToken);

console.log('');
console.log('backend  request   lỗi    p50      p95      p99      mean');
for (const row of [nest, rust]) {
  console.log(
    `${row.base.padEnd(24)} ${String(row.requests).padStart(6)} ` +
      `${String(row.errors).padStart(4)}  ` +
      `${String(round(row.p50)).padStart(7)}ms ${String(round(row.p95)).padStart(7)}ms ` +
      `${String(round(row.p99)).padStart(7)}ms ${String(round(row.mean)).padStart(7)}ms`,
  );
}

const ratio = nest.p95 === 0 ? Infinity : rust.p95 / nest.p95;
console.log('');
console.log(
  `[load] p95 Rust/Nest = ${Number.isFinite(ratio) ? ratio.toFixed(2) : '∞'} ` +
    `(ngưỡng ${MAX_RATIO})`,
);
console.log(
  `[load] error rate: Nest ${(nest.errorRate * 100).toFixed(2)}% · ` +
    `Rust ${(rust.errorRate * 100).toFixed(2)}%`,
);

// Route lệch nhiều nhất — để biết nếu có route nào chậm bất thường.
const slowest = rust.perRoute
  .map((route) => {
    const nestRoute = nest.perRoute.find((item) => item.path === route.path);
    return {
      path: route.path,
      rust: route.p95,
      nest: nestRoute ? nestRoute.p95 : 0,
      ratio: nestRoute && nestRoute.p95 > 0 ? route.p95 / nestRoute.p95 : 0,
    };
  })
  .sort((a, b) => b.ratio - a.ratio);

console.log('[load] route có p95 chậm nhất so Nest:');
for (const route of slowest.slice(0, 5)) {
  console.log(
    `        ${route.path.padEnd(42)} Rust ${String(round(route.rust)).padStart(7)}ms · ` +
      `Nest ${String(round(route.nest)).padStart(7)}ms · x${route.ratio.toFixed(2)}`,
  );
}

const report = {
  generatedAt: new Date().toISOString(),
  concurrency: CONCURRENCY,
  durationMs: DURATION,
  maxRatio: MAX_RATIO,
  nest,
  rust,
  p95Ratio: Number.isFinite(ratio) ? Number(ratio.toFixed(3)) : null,
  routes: slowest,
};

if (process.env.OUT) {
  writeFileSync(process.env.OUT, JSON.stringify(report, null, 2));
  console.log(`[load] báo cáo: ${process.env.OUT}`);
}

const errorRateOk = rust.errorRate <= Math.max(nest.errorRate, 0.005);
const p95Ok = ratio <= MAX_RATIO;
if (!errorRateOk || !p95Ok) {
  console.error('[load] KHÔNG đạt điều kiện cutover.');
  process.exit(1);
}
console.log('[load] đạt điều kiện cutover (p95 và error rate).');
