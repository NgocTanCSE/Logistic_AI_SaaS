#!/usr/bin/env node
/**
 * Quét thao tác ghi (POST/PATCH/PUT/DELETE) trên backend thật.
 *
 * GET sweep (`sweep.mjs`) không chạm tới `INSERT`/`UPDATE`. Lần chạy đầu phát
 * hiện 68 câu INSERT thiếu `id` (Prisma sinh UUID ở client nên DB không có
 * DEFAULT) — mọi thao tác tạo mới trả 500 dù GET vẫn xanh.
 *
 * Script gọi các route có sẵn body mẫu hợp lệ, rồi kiểm tra **dữ liệu thật sự
 * đổi**: tạo xong phải đọc lại được bằng GET.
 *
 * Dùng:
 *   BASE=http://127.0.0.1:8082 TOKEN=<token> node scripts/rust/write-sweep.mjs
 *
 * Tuỳ chọn:
 *   ONLY=orders,products   chỉ chạy nhóm đó
 *
 * Mã thoát: 0 khi mọi bước xanh.
 */
const BASE = (process.env.BASE || 'http://127.0.0.1:8082').replace(/\/$/, '');
const TOKEN = process.env.TOKEN || '';
const ONLY = (process.env.ONLY || '').split(',').map((v) => v.trim()).filter(Boolean);

const headers = {
  'content-type': 'application/json',
  ...(TOKEN ? { authorization: `Bearer ${TOKEN}` } : {}),
};

async function call(method, path, body) {
  const response = await fetch(`${BASE}/api/v1${path}`, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await response.text();
  let json = null;
  try {
    json = text ? JSON.parse(text) : null;
  } catch {
    json = text;
  }
  return { status: response.status, json };
}

const results = [];
function record(name, ok, detail) {
  results.push({ name, ok, detail });
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${detail ? `  ${detail}` : ''}`);
}

const steps = {
  async orders() {
    const products = await call('GET', '/products?limit=1');
    const productId = products.json?.data?.[0]?.id;
    if (!productId) return record('orders', false, 'không có product để tạo đơn');

    const created = await call('POST', '/orders', {
      recipientName: 'Nguyễn Văn Kiểm',
      recipientPhone: '0901234567',
      recipientAddress: '12 Lê Lợi, Quận 1, TP.HCM',
      codAmount: 450000,
      items: [{ productId, quantity: 2 }],
    });
    const id = created.json?.id;
    record('orders.create', created.status === 201 || created.status === 200, `HTTP ${created.status} id=${id ?? '-'}`);
    if (!id) return;

    // Hợp đồng Nest khai `POST /orders/{id}/status` (không phải PATCH).
    // State machine: NEW → UNASSIGNED → PENDING_PICKUP → PICKING. Nhảy cóc bị
    // chặn 400, nên đi đúng từng bước và kiểm cả trường hợp nhảy cóc.
    const skip = await call('POST', `/orders/${id}/status`, { status: 'PICKING' });
    record('orders.status.skipBlocked', skip.status === 400, `HTTP ${skip.status}`);

    const status = await call('POST', `/orders/${id}/status`, { status: 'UNASSIGNED' });
    record('orders.status', status.status === 200, `HTTP ${status.status}`);

    const updated = await call('PATCH', `/orders/${id}`, { notes: 'Giao giờ hành chính' });
    record('orders.update', updated.status === 200, `HTTP ${updated.status}`);

    const readBack = await call('GET', `/orders/${id}`);
    record(
      'orders.readBack',
      readBack.status === 200 && readBack.json?.notes === 'Giao giờ hành chính',
      `HTTP ${readBack.status} notes=${readBack.json?.notes ?? '-'}`,
    );

    const cancelled = await call('POST', `/orders/${id}/cancel`, { reason: 'Khách đổi ý' });
    record('orders.cancel', cancelled.status === 200, `HTTP ${cancelled.status}`);
  },

  async products() {
    const sku = `TEST-${Date.now()}`;
    const created = await call('POST', '/products', {
      sku,
      name: 'Sản phẩm kiểm thử',
      weightKg: 1.5,
      volumeCbm: 0.002,
    });
    const id = created.json?.id;
    record('products.create', created.status === 201 || created.status === 200, `HTTP ${created.status}`);

    const list = await call('GET', `/products?q=${encodeURIComponent(sku)}&limit=5`);
    const found = (list.json?.data || []).some((row) => row.sku === sku);
    record('products.readBack', found, `found=${found}`);
    if (id) {
      const removed = await call('DELETE', `/products/${id}`);
      record('products.delete', removed.status === 200 || removed.status === 204, `HTTP ${removed.status}`);
    }
  },

  async warehouse() {
    const code = `WH-T${Date.now() % 100000}`;
    const created = await call('POST', '/warehouses', {
      code,
      name: 'Kho kiểm thử',
      address: '1 Nguyễn Huệ, Quận 1, TP.HCM',
    });
    record('warehouses.create', created.status === 201 || created.status === 200, `HTTP ${created.status}`);

    const list = await call('GET', `/warehouses?q=${encodeURIComponent(code)}&limit=5`);
    // `GET /warehouses` trả **mảng trần** (Nest `warehouse.findMany` không bọc
    // `{data, meta}`), trong khi phần lớn bảng khác có envelope. Chấp nhận cả
    // hai để script không báo lỗi giả.
    const rows = Array.isArray(list.json) ? list.json : list.json?.data || [];
    const found = rows.some((row) => row.code === code);
    record('warehouses.readBack', found, `found=${found}`);
  },

  async iam() {
    const email = `test.user.${Date.now()}@example.vn`;
    const created = await call('POST', '/tenant/users', {
      email,
      fullName: 'Người dùng kiểm thử',
      role: 'TENANT_USER',
    });
    // 403 = đã đạt `maxUsers` của tenant (hợp lệ), không phải lỗi server.
    const createdOk = created.status === 201 || created.status === 200;
    record(
      'users.create (403 = đạt maxUsers)',
      createdOk || created.status === 403,
      `HTTP ${created.status}`,
    );

    // Chỉ đọc lại khi thật sự tạo được; 403 nghĩa là không có bản ghi mới.
    if (createdOk) {
      const list = await call('GET', '/tenant/users?limit=200');
      const found = (list.json?.data || []).some((row) => row.email === email);
      record('users.readBack', found, `found=${found}`);
    }
  },

  async driverApp() {
    // `/driver-app/*` yêu cầu tài khoản DRIVER; token tenant admin phải bị 403.
    const sos = await call('POST', '/driver-app/sos', { message: 'Kiểm thử cảnh báo SOS' });
    record(
      'driver-app.sos (tenant admin => 403)',
      sos.status === 403,
      `HTTP ${sos.status}`,
    );

    const expenses = await call('POST', '/driver-app/expenses', {
      category: 'FUEL',
      amount: 350000,
      note: 'Đổ dầu kiểm thử',
    });
    record(
      'driver-app.expenses (tenant admin => 403)',
      expenses.status === 403,
      `HTTP ${expenses.status}`,
    );

    // Với token tài xế thật thì phải tạo được.
    if (!process.env.DRIVER_TOKEN) return;
    const driverHeaders = {
      'content-type': 'application/json',
      authorization: `Bearer ${process.env.DRIVER_TOKEN}`,
    };
    const driverSos = await fetch(`${BASE}/api/v1/driver-app/sos`, {
      method: 'POST',
      headers: driverHeaders,
      body: JSON.stringify({ message: 'Kiểm thử cảnh báo SOS' }),
    });
    record('driver-app.sos (driver)', driverSos.status === 200, `HTTP ${driverSos.status}`);

    const driverExpense = await fetch(`${BASE}/api/v1/driver-app/expenses`, {
      method: 'POST',
      headers: driverHeaders,
      body: JSON.stringify({ category: 'FUEL', amount: 350000, note: 'Đổ dầu kiểm thử' }),
    });
    record('driver-app.expenses (driver)', driverExpense.status === 200, `HTTP ${driverExpense.status}`);
  },

  async webhook() {
    const health = await call('GET', '/inbound/webhooks/health');
    record('webhook.health', health.status === 200, `HTTP ${health.status}`);

    // URL loopback phải bị chặn (SSRF) — 400, không phải 500.
    const blocked = await call('POST', '/inbound/webhooks/deliver', {
      url: 'http://127.0.0.1:8092/x',
      event: 'test',
      body: {},
    });
    record('webhook.ssrf', blocked.status === 400 || blocked.status === 401, `HTTP ${blocked.status}`);
  },

  async ai() {
    const chat = await call('POST', '/ai/v1/chat', { messages: [{ role: 'user', content: 'đơn hàng' }] });
    record('ai.chat', chat.status === 200 && Boolean(chat.json?.content), `HTTP ${chat.status}`);

    const demand = await call('POST', '/ai/v1/predict/demand', { day_of_week: 1, hour: 12, item_count: 10 });
    record('ai.predict', demand.status === 200 && demand.json?.predicted_weight_kg > 0, `HTTP ${demand.status}`);

    const routing = await call('POST', '/routing/solve', {
      locations: [
        { id: 'depot', lat: 10.7769, lng: 106.7009, demand: 0 },
        { id: 'a', lat: 10.78, lng: 106.704, demand: 2 },
      ],
      vehicles: [{ id: 'v1', capacity: 10 }],
      depot_index: 0,
    });
    record('ai.routing', routing.status === 200 && routing.json?.ok === true, `HTTP ${routing.status}`);
  },
};

for (const [name, run] of Object.entries(steps)) {
  if (ONLY.length > 0 && !ONLY.includes(name)) continue;
  try {
    await run();
  } catch (error) {
    record(name, false, error.message);
  }
}

const failures = results.filter((row) => !row.ok);
console.log(`\n${results.length} bước, ${failures.length} lỗi.`);
process.exit(failures.length > 0 ? 1 : 0);
