#!/usr/bin/env node
/**
 * Quét mọi route GET của hợp đồng trên một backend thật, báo route trả 5xx.
 *
 * Vì sao cần: `cargo check` và test Rust dựng router bằng `PgPool::connect_lazy`
 * nên **không chạy câu SELECT nào**. Lỗi kiểu "cột TIMESTAMP decode thành
 * TIMESTAMPTZ", "cột `d.full_name` không tồn tại", "LIMIT $2 nhưng chỉ bind 1"
 * chỉ lộ ra khi có schema thật. Lần chạy đầu phát hiện 19 route GET trả 500
 * dù 168 test đơn vị vẫn xanh.
 *
 * Dùng (staging hoặc compose local):
 *   BASE=http://127.0.0.1:8082 TOKEN=<access token> node scripts/rust/sweep.mjs
 *
 * Tuỳ chọn:
 *   CONTRACT=...   đường dẫn contract.rs (mặc định trong repo)
 *   ONLY=/orders,/inventory   giới hạn path
 *   EXPECT_4XX=1   coi 4xx là lỗi (mặc định: chỉ 5xx)
 *
 * Mã thoát: 0 khi không có lỗi, 1 khi có route 5xx.
 */
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const CONTRACT = process.env.CONTRACT || join(HERE, '../../backend/rust-api/crates/api/src/routes/contract.rs');
const BASE = (process.env.BASE || 'http://127.0.0.1:8082').replace(/\/$/, '');
const TOKEN = process.env.TOKEN || '';
const ONLY = (process.env.ONLY || '')
  .split(',')
  .map((value) => value.trim())
  .filter(Boolean);
const EXPECT_4XX = process.env.EXPECT_4XX === '1';

const source = readFileSync(CONTRACT, 'utf8');
const routes = [...source.matchAll(/method:\s*"GET",\s*\n\s*path:\s*"([^"]+)"/g)].map((match) => match[1]);

/**
 * Tham số đường dẫn phải là giá trị có thật, nếu không route trả 404 và không
 * kiểm được câu SELECT. Các mã dưới đây khớp dữ liệu seed của repo.
 */
const SAMPLE = {
  '{id}': '00000000-0000-0000-0000-000000000000',
  '{deliveryId}': '00000000-0000-0000-0000-000000000000',
  '{jobId}': '00000000-0000-0000-0000-000000000000',
  '{driverId}': '00000000-0000-0000-0000-000000000000',
  '{trackingCode}': 'SLG-20261205-000101',
  '{code}': 'SLG-20261205-000101',
};

const results = [];
for (const raw of routes) {
  if (raw.startsWith('/api/v1/meta') || raw === '/api/v1/health') continue;

  let path = raw.replace(/^\/api\/v1/, '');
  for (const [key, value] of Object.entries(SAMPLE)) path = path.split(key).join(value);
  if (path.includes('{')) continue; // tham số chưa biết mẫu

  if (ONLY.length > 0 && !ONLY.some((prefix) => path === prefix || path.startsWith(`${prefix}/`))) {
    continue;
  }

  let status = 0;
  let message = '';
  try {
    const response = await fetch(`${BASE}/api/v1${path}`, {
      headers: TOKEN ? { authorization: `Bearer ${TOKEN}` } : {},
    });
    status = response.status;
    if (status >= 500 || (EXPECT_4XX && status >= 400)) {
      message = (await response.text()).slice(0, 160).replace(/\s+/g, ' ');
    }
  } catch (error) {
    status = -1;
    message = error.message;
  }
  results.push({ path, status, message });
}

const failures = results.filter(
  (row) => row.status >= 500 || row.status === -1 || (EXPECT_4XX && row.status >= 400),
);

for (const { path, status, message } of results) {
  const flagged = failures.includes(results.find((row) => row.path === path && row.status === status));
  console.log(`${flagged ? 'FAIL' : 'ok  '} ${String(status).padStart(3)} ${path}${message ? `  ${message}` : ''}`);
}

console.log(`\nTổng ${results.length} route GET, ${failures.length} lỗi.`);
process.exit(failures.length > 0 ? 1 : 0);
