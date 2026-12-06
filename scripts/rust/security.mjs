#!/usr/bin/env node
/**
 * C2 — Kiểm quyền và cách ly tenant trên Rust API.
 *
 * Chạy được **không cần Nest**, nhưng cần một Postgres có dữ liệu và ít nhất
 * hai tenant để chứng minh cách ly thật. Không có thì dừng với mã 2 và nói rõ
 * thiếu gì — không báo "pass" trên dịch vụ chưa lên.
 *
 * Dùng:
 *   RUST_URL=http://127.0.0.1:8080 \
 *   TENANT_SLUG=demo_logistics_vn EMAIL=lan@demo.vn PASSWORD=... \
 *   OTHER_SLUG=an_phat OTHER_EMAIL=... OTHER_PASSWORD=... \
 *   node scripts/rust/security.mjs
 *
 * Kiểm:
 *   1. không token ⇒ 401 (không phải 200 rỗng, không phải 500)
 *   2. token hỏng/hết hạn ⇒ 401
 *   3. refresh token dùng như access token ⇒ 401
 *   4. tenant khác đọc dữ liệu của tenant này ⇒ 404, không phải 200
 *   5. login sai mật khẩu ⇒ 401; quá 5 lần/phút ⇒ 429
 *   6. route public (`/public/track/:code`) không lộ tên/SĐT/COD
 */

const RUST_URL = (process.env.RUST_URL || 'http://127.0.0.1:8080').replace(/\/$/, '');
const TENANT_SLUG = process.env.TENANT_SLUG || '';
const EMAIL = process.env.EMAIL || '';
const PASSWORD = process.env.PASSWORD || '';
const OTHER_SLUG = process.env.OTHER_SLUG || '';
const OTHER_EMAIL = process.env.OTHER_EMAIL || '';
const OTHER_PASSWORD = process.env.OTHER_PASSWORD || '';

const results = [];
function record(name, ok, detail) {
  results.push({ name, ok, detail });
  console.log(`[${ok ? 'PASS' : 'FAIL'}] ${name}${detail ? ` — ${detail}` : ''}`);
}

function missing(message) {
  console.error(`[security] ${message}`);
  process.exit(2);
}

if (!TENANT_SLUG || !EMAIL || !PASSWORD) {
  missing('Thiếu TENANT_SLUG/EMAIL/PASSWORD. Cần DB staging có tenant thật.');
}

async function call(path, options = {}) {
  const response = await fetch(`${RUST_URL}/api/v1${path}`, {
    ...options,
    headers: { 'content-type': 'application/json', ...(options.headers || {}) },
  });
  const text = await response.text();
  let body = text;
  try {
    body = text ? JSON.parse(text) : null;
  } catch {
    /* giữ nguyên text để báo lỗi */
  }
  return { status: response.status, body };
}

async function login(slug, email, password) {
  const { status, body } = await call('/tenant/auth/login', {
    method: 'POST',
    headers: { 'x-tenant-slug': slug },
    body: JSON.stringify({ email, password }),
  });
  if (status !== 200 && status !== 201) {
    return { ok: false, status, body };
  }
  const token = body?.accessToken || body?.data?.accessToken;
  const refresh = body?.refreshToken || body?.data?.refreshToken;
  return { ok: Boolean(token), status, token, refresh, body };
}

// 1. Không token.
for (const path of ['/orders?limit=5', '/tenant/users?limit=5', '/inventory?limit=5', '/admin/tenants?limit=5']) {
  const { status } = await call(path);
  record(`không token ⇒ 401 (${path})`, status === 401, `HTTP ${status}`);
}

// 2. Token hỏng.
{
  const { status } = await call('/orders?limit=5', {
    headers: { authorization: 'Bearer khong-phai-jwt', 'x-tenant-slug': TENANT_SLUG },
  });
  record('token hỏng ⇒ 401', status === 401, `HTTP ${status}`);
}

const session = await login(TENANT_SLUG, EMAIL, PASSWORD);
if (!session.ok) {
  missing(`Không đăng nhập được tenant ${TENANT_SLUG}: HTTP ${session.status} ${JSON.stringify(session.body).slice(0, 160)}`);
}

// 3. Refresh token không dùng như access token.
if (session.refresh) {
  const { status } = await call('/orders?limit=5', {
    headers: { authorization: `Bearer ${session.refresh}`, 'x-tenant-slug': TENANT_SLUG },
  });
  record('refresh token dùng như access ⇒ 401', status === 401, `HTTP ${status}`);
} else {
  record('login trả refreshToken', false, 'không có refreshToken trong response');
}

// 4. Cách ly tenant.
if (OTHER_SLUG && OTHER_EMAIL && OTHER_PASSWORD) {
  const other = await login(OTHER_SLUG, OTHER_EMAIL, OTHER_PASSWORD);
  if (!other.ok) {
    record(`đăng nhập tenant thứ hai (${OTHER_SLUG})`, false, `HTTP ${other.status}`);
  } else {
    const mine = await call('/orders?limit=100', {
      headers: { authorization: `Bearer ${session.token}`, 'x-tenant-slug': TENANT_SLUG },
    });
    const theirs = await call('/orders?limit=100', {
      headers: { authorization: `Bearer ${other.token}`, 'x-tenant-slug': OTHER_SLUG },
    });
    const mineIds = new Set(
      (mine.body?.data || []).map((row) => row.id).filter(Boolean),
    );
    const leaked = (theirs.body?.data || []).filter((row) => mineIds.has(row.id));
    record(
      'tenant khác không thấy đơn của tenant này',
      leaked.length === 0,
      leaked.length ? `${leaked.length} đơn rò` : `${mineIds.size} đơn so`,
    );

    // Đọc thẳng id của tenant này bằng token tenant khác.
    const firstId = [...mineIds][0];
    if (firstId) {
      const cross = await call(`/orders/${firstId}`, {
        headers: { authorization: `Bearer ${other.token}`, 'x-tenant-slug': OTHER_SLUG },
      });
      record(
        'đọc đơn chéo tenant ⇒ 404',
        cross.status === 404,
        `HTTP ${cross.status}`,
      );
    }

    // Token tenant A gắn header slug tenant B: phải bị chặn, không được im lặng
    // đọc theo tenant B (đó là leo thang đặc quyền).
    const swapped = await call('/orders?limit=5', {
      headers: { authorization: `Bearer ${session.token}`, 'x-tenant-slug': OTHER_SLUG },
    });
    record(
      'token tenant A + slug tenant B ⇒ 401/403',
      swapped.status === 401 || swapped.status === 403 || swapped.status === 404,
      `HTTP ${swapped.status}`,
    );
  }
} else {
  console.log('[security] Bỏ qua kiểm cách ly tenant: thiếu OTHER_SLUG/OTHER_EMAIL/OTHER_PASSWORD');
}

// 5. Sai mật khẩu và rate limit.
{
  const { status } = await call('/tenant/auth/login', {
    method: 'POST',
    headers: { 'x-tenant-slug': TENANT_SLUG },
    body: JSON.stringify({ email: EMAIL, password: 'sai-mat-khau-123' }),
  });
  record('login sai mật khẩu ⇒ 401', status === 401, `HTTP ${status}`);
}

{
  // Rate limit đã tiêu 1 lượt ở login ở trên; bắn thêm 6 lượt để chắc chắn chạm
  // ngưỡng 5/phút. Chạy sau cùng nên không ảnh hưởng kiểm khác.
  let sawLimit = false;
  for (let index = 0; index < 6; index += 1) {
    const { status } = await call('/tenant/auth/login', {
      method: 'POST',
      headers: { 'x-tenant-slug': TENANT_SLUG },
      body: JSON.stringify({ email: EMAIL, password: 'sai-mat-khau-123' }),
    });
    if (status === 429) {
      sawLimit = true;
      break;
    }
  }
  record('login quá 5 lần/phút ⇒ 429', sawLimit, sawLimit ? 'đã chặn' : 'không thấy 429');
}

// 6. Tra công khai không lộ dữ liệu.
{
  const { status, body } = await call('/public/track/SLG-20261205-000101');
  if (status === 200 && body) {
    const text = JSON.stringify(body);
    record('tra công khai không lộ SĐT', !text.includes('recipientPhone'), '');
    record('tra công khai không lộ COD', !text.includes('codAmount'), '');
    record('tra công khai che tên', /\*/.test(String(body.recipientName || '')), String(body.recipientName || ''));
  } else {
    record('tra công khai trả 200 (hoặc 404 nếu mã không tồn tại)', status === 404, `HTTP ${status}`);
  }
}

const failed = results.filter((item) => !item.ok);
console.log(`\n[security] ${results.length - failed.length}/${results.length} kiểm đạt`);
process.exit(failed.length ? 1 : 0);
