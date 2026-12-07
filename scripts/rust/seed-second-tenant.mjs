#!/usr/bin/env node
/**
 * Tạo tenant thứ hai trên staging để C2 chứng minh cách ly thật.
 *
 * C2 cần hai tenant: đọc dữ liệu của tenant A bằng token tenant B phải 404.
 * Seed chỉ có tenant demo (`demo-logistics-vn`, schema `public`), nên script
 * này gọi chính API `POST /api/v1/admin/tenants` của core-api — đi đúng đường
 * provision schema + role + user mà Nest dùng, không tự chèn SQL.
 *
 * Dùng:
 *   ADMIN_URL=http://127.0.0.1:8081 \
 *   SUPER_EMAIL=admin@smartlogi.vn SUPER_PASSWORD=... \
 *   node scripts/rust/seed-second-tenant.mjs
 *
 * In ra slug/email/mật khẩu của tenant mới để chạy `security.mjs`.
 */
const ADMIN_URL = (process.env.ADMIN_URL || 'http://127.0.0.1:8081').replace(/\/$/, '');
const SUPER_EMAIL = process.env.SUPER_EMAIL || '';
const SUPER_PASSWORD = process.env.SUPER_PASSWORD || '';
const TENANT_NAME = process.env.TENANT_NAME || 'An Phat Staging';
const TENANT_SLUG = process.env.TENANT_SLUG || 'an-phat-staging';
const TENANT_ADMIN_EMAIL = process.env.TENANT_ADMIN_EMAIL || 'admin@anphat-staging.vn';
const TENANT_ADMIN_PASSWORD = process.env.TENANT_ADMIN_PASSWORD || 'AnPhat@12345';

if (!SUPER_EMAIL || !SUPER_PASSWORD) {
  console.error('[seed-tenant] Thiếu SUPER_EMAIL/SUPER_PASSWORD của super admin staging.');
  process.exit(2);
}

async function json(response) {
  const text = await response.text();
  try {
    return text ? JSON.parse(text) : null;
  } catch {
    return text.slice(0, 300);
  }
}

const login = await fetch(`${ADMIN_URL}/api/v1/admin/auth/login`, {
  method: 'POST',
  headers: { 'content-type': 'application/json' },
  body: JSON.stringify({ email: SUPER_EMAIL, password: SUPER_PASSWORD }),
});
const loginBody = await json(login);
if (login.status !== 200 && login.status !== 201) {
  console.error(`[seed-tenant] login super admin HTTP ${login.status}: ${JSON.stringify(loginBody)}`);
  process.exit(1);
}
const token = loginBody?.accessToken || loginBody?.access_token || loginBody?.data?.accessToken;
if (!token) {
  console.error('[seed-tenant] login không trả accessToken');
  process.exit(1);
}

// Kiểm tra tenant đã tồn tại chưa để chạy lại không tạo trùng.
const list = await fetch(`${ADMIN_URL}/api/v1/admin/tenants?limit=100`, {
  headers: { authorization: `Bearer ${token}` },
});
const listBody = await json(list);
const existing = (listBody?.data || []).find((row) => row.slug === TENANT_SLUG);
if (existing) {
  console.log(JSON.stringify({ status: 'exists', slug: TENANT_SLUG, email: TENANT_ADMIN_EMAIL }, null, 2));
  process.exit(0);
}

const created = await fetch(`${ADMIN_URL}/api/v1/admin/tenants`, {
  method: 'POST',
  headers: { 'content-type': 'application/json', authorization: `Bearer ${token}` },
  body: JSON.stringify({
    name: TENANT_NAME,
    slug: TENANT_SLUG,
    // `plan` là bắt buộc theo `TenantCreateDto`.
    plan: process.env.TENANT_PLAN || 'OPS',
    adminEmail: TENANT_ADMIN_EMAIL,
    adminPassword: TENANT_ADMIN_PASSWORD,
  }),
});
const createdBody = await json(created);
if (created.status !== 200 && created.status !== 201) {
  console.error(`[seed-tenant] tạo tenant HTTP ${created.status}: ${JSON.stringify(createdBody)}`);
  process.exit(1);
}

console.log(
  JSON.stringify(
    {
      status: 'created',
      slug: TENANT_SLUG,
      email: TENANT_ADMIN_EMAIL,
      password: TENANT_ADMIN_PASSWORD,
      tenant: createdBody,
    },
    null,
    2,
  ),
);
