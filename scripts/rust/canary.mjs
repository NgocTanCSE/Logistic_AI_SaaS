#!/usr/bin/env node
/**
 * C3 — Kiểm canary thật qua gateway.
 *
 * Không chỉ kiểm hàm `shouldUseRust` (đã có unit test Jest): script này gọi
 * **gateway thật** ở ba mức canary và xác nhận request thực sự đi tới backend
 * mong muốn bằng cách so dữ liệu với hai backend trực tiếp.
 *
 * Dùng:
 *   GATEWAY_URL=http://127.0.0.1:3001 \
 *   NEST_URL=http://127.0.0.1:8081 RUST_URL=http://127.0.0.1:8082 \
 *   TENANT_SLUG=demo-logistics-vn EMAIL=... PASSWORD=... \
 *   node scripts/rust/canary.mjs
 *
 * Kiểm:
 *   1. canary 0   ⇒ gateway trả đúng dữ liệu Nest (so từng key)
 *   2. canary 100 ⇒ gateway trả đúng dữ liệu Rust
 *   3. rollback   ⇒ từ 100 về 0, gateway trả lại dữ liệu Nest trong < 60s
 *   4. hash ổn định ⇒ cùng tenant, cùng path luôn cùng backend (không nhảy)
 *
 * Script **không** tự đổi cấu hình gateway (cần quyền docker). Người chạy
 * khởi động lại gateway giữa các bước bằng `pause()` — script nói rõ cần làm gì
 * và chờ Enter. Với `AUTO=1` và `COMPOSE` đặt sẵn, script tự chạy compose.
 */

import { execFile } from 'node:child_process';
import { createInterface } from 'node:readline/promises';
import { stdin, stdout } from 'node:process';

const GATEWAY_URL = (process.env.GATEWAY_URL || 'http://127.0.0.1:3001').replace(/\/$/, '');
const NEST_URL = (process.env.NEST_URL || 'http://127.0.0.1:8081').replace(/\/$/, '');
const RUST_URL = (process.env.RUST_URL || 'http://127.0.0.1:8082').replace(/\/$/, '');
const TENANT_SLUG = process.env.TENANT_SLUG || 'demo-logistics-vn';
const EMAIL = process.env.EMAIL || '';
const PASSWORD = process.env.PASSWORD || '';
const COMPOSE = process.env.COMPOSE || '';
const AUTO = process.env.AUTO === '1';

const PATHS = [
  '/orders?limit=20',
  '/inventory?limit=20',
  '/trips?limit=20',
  '/tenant/dashboard/stats',
  '/logistics/returns?limit=20',
];

if (!EMAIL || !PASSWORD) {
  console.error('[canary] Thiếu EMAIL/PASSWORD của tài khoản tenant.');
  process.exit(2);
}

let passed = 0;
let failed = 0;

function record(name, ok, detail = '') {
  console.log(`[${ok ? 'PASS' : 'FAIL'}] ${name}${detail ? ` — ${detail}` : ''}`);
  if (ok) passed += 1;
  else failed += 1;
}

async function login(base) {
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
    return body?.accessToken || body?.access_token;
  }
  throw new Error(`login ${base} bị giới hạn tần suất`);
}

async function get(base, token, path) {
  const response = await fetch(`${base}/api/v1${path}`, {
    headers: { authorization: `Bearer ${token}`, 'x-tenant-slug': TENANT_SLUG },
  });
  return { status: response.status, body: await response.json().catch(() => null) };
}

/** Đếm số key giống nhau — đủ để biết gateway phục vụ backend nào. */
function fingerprint(value) {
  return JSON.stringify(value ?? null);
}

function runCompose(env) {
  return new Promise((resolve, reject) => {
    const [command, ...args] = COMPOSE.split(' ');
    execFile(
      command,
      args,
      { env: { ...process.env, ...env }, maxBuffer: 8 * 1024 * 1024 },
      (error, out, err) => (error ? reject(new Error(err || out)) : resolve(out)),
    );
  });
}

async function pause(message) {
  if (AUTO && COMPOSE) return;
  console.log(`\n[canary] ${message}`);
  const rl = createInterface({ input: stdin, output: stdout });
  await rl.question('[canary] Enter khi xong… ');
  rl.close();
  // Đợi gateway qua healthcheck và ổn định kết nối.
  await new Promise((resolve) => setTimeout(resolve, 12_000));
}

const gatewayToken = await login(GATEWAY_URL);
const nestToken = await login(NEST_URL);
const rustToken = await login(RUST_URL);

/** Phục vụ backend nào: so khớp từng route với hai backend trực tiếp. */
async function whichBackend() {
  let nestMatches = 0;
  let rustMatches = 0;
  for (const path of PATHS) {
    const [viaGateway, directNest, directRust] = await Promise.all([
      get(GATEWAY_URL, gatewayToken, path),
      get(NEST_URL, nestToken, path),
      get(RUST_URL, rustToken, path),
    ]);
    const via = fingerprint(viaGateway.body);
    if (via === fingerprint(directNest.body)) nestMatches += 1;
    if (via === fingerprint(directRust.body)) rustMatches += 1;
  }
  return { nestMatches, rustMatches, total: PATHS.length };
}

// 1. Canary 0 ⇒ Nest.
if (AUTO && COMPOSE) {
  await runCompose({ RUST_CANARY_PERCENT: '0', RUST_PREFIXES: '/api/v1' });
  await new Promise((resolve) => setTimeout(resolve, 15_000));
} else {
  await pause('Bật gateway ở canary 0: RUST_PREFIXES=/api/v1 RUST_CANARY_PERCENT=0');
}
let verdict = await whichBackend();
record(
  'canary 0 ⇒ gateway phục vụ Nest',
  verdict.nestMatches === verdict.total,
  `${verdict.nestMatches}/${verdict.total} route khớp Nest, ${verdict.rustMatches}/${verdict.total} khớp Rust`,
);

// 2. Canary 100 ⇒ Rust.
if (AUTO && COMPOSE) {
  await runCompose({ RUST_CANARY_PERCENT: '100', RUST_PREFIXES: '/api/v1' });
  await new Promise((resolve) => setTimeout(resolve, 15_000));
} else {
  await pause('Bật gateway ở canary 100: RUST_PREFIXES=/api/v1 RUST_CANARY_PERCENT=100');
}
verdict = await whichBackend();
record(
  'canary 100 ⇒ gateway phục vụ Rust',
  verdict.rustMatches === verdict.total,
  `${verdict.rustMatches}/${verdict.total} route khớp Rust, ${verdict.nestMatches}/${verdict.total} khớp Nest`,
);

// 3. Hash ổn định: nhiều lần gọi cùng tenant + path phải về cùng backend.
{
  const rounds = [];
  for (let index = 0; index < 3; index += 1) {
    const path = '/orders?limit=20';
    const viaGateway = await get(GATEWAY_URL, gatewayToken, path);
    rounds.push(fingerprint(viaGateway.body));
  }
  const stable = new Set(rounds).size === 1;
  record('canary 100: cùng tenant luôn cùng backend (hash ổn định)', stable);
}

// 4. Rollback về 0 trong thời gian chấp nhận được.
{
  const started = Date.now();
  if (AUTO && COMPOSE) {
    await runCompose({ RUST_CANARY_PERCENT: '0', RUST_PREFIXES: '/api/v1' });
  } else {
    await pause('Rollback: đặt lại RUST_CANARY_PERCENT=0');
  }
  // Chờ tới khi gateway thật sự phục vụ Nest (healthcheck 10s + khởi động).
  let back = null;
  for (let attempt = 0; attempt < 12; attempt += 1) {
    try {
      const current = await whichBackend();
      if (current.nestMatches === current.total) {
        back = current;
        break;
      }
    } catch {
      // gateway đang khởi động lại
    }
    await new Promise((resolve) => setTimeout(resolve, 5_000));
  }
  const seconds = (Date.now() - started) / 1000;
  record(
    'rollback 100 → 0 phục vụ lại Nest trong < 60s',
    back !== null && seconds < 60,
    back ? `${seconds.toFixed(0)}s` : 'quá 60s hoặc không trả về Nest',
  );
}

console.log('');
if (failed > 0) {
  console.error(`[canary] ${passed} đạt, ${failed} lỗi.`);
  process.exit(1);
}
console.log(`[canary] ${passed}/${
  passed + failed
} kiểm đạt.`);
