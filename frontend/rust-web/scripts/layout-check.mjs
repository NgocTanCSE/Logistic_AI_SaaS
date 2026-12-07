// Kiểm tra bố cục bằng hình học thật, không đọc code đoán.
//
// Mở trang trong Chrome headless ở 4 bề rộng (1440/1024/768/420), rồi:
//   1. tìm cặp phần tử có chữ giao nhau mà không phải cha–con  → overlaps
//   2. tìm phần tử tràn viewport và không nằm trong vùng cuộn → tooWide
//   3. tìm text node lộ source code (`total_pages`, `=>`)      → leaked
//   4. kiểm nav desktop/mobile, số cột bảng, hairline KPI band
//
// Dùng:
//   node scripts/serve.mjs crates/tenant/dist 8099 &
//   node scripts/layout-check.mjs /orders data [shot.png]
//   node scripts/layout-check.mjs /orders empty
//   node scripts/layout-check.mjs /orders error
//
// "data|empty|error" điều khiển cả hai đường: chặn `/api/v1` khi chạy `api`
// mode, và đặt `smartlogi_mock_mode` khi chạy `mock` mode (mặc định) — nếu chỉ
// chặn mạng thì bản mock không bao giờ thấy trạng thái lỗi/rỗng.
//   node scripts/layout-check.mjs /dashboard data
//
// Yêu cầu: Node >= 22 (WebSocket global), Chrome/Chromium. Đặt CHROME nếu
// binary không nằm ở đường dẫn mặc định của máy.
import { spawn } from 'node:child_process';
import { existsSync, writeFileSync } from 'node:fs';

const BASE = process.env.BASE ?? 'http://127.0.0.1:8099';
const route = process.argv[2] ?? '/orders';
const mode = process.argv[3] ?? 'data';
const shotPath = process.argv[4] ?? null;

const CANDIDATES = [
  process.env.CHROME,
  '/home/ngoctan/.cache/ms-playwright/chromium-1255/chrome-linux64/chrome',
  '/usr/bin/google-chrome',
  '/usr/bin/chromium',
  '/usr/bin/chromium-browser',
].filter(Boolean);
const CHROME = CANDIDATES.find(existsSync);
if (!CHROME) {
  console.error('không tìm thấy Chrome; đặt biến môi trường CHROME');
  process.exit(2);
}

const WIDTHS = [1440, 1024, 768, 420];

// Seed tối thiểu để bảng có dữ liệu thật; khớp `OrderDto` của backend.
const orders = Array.from({ length: 14 }, (_, i) => ({
  id: `o${i + 1}`,
  trackingCode: `SLG-20261205-000${101 + i}`,
  status: ['DELIVERED', 'OUT_FOR_DELIVERY', 'IN_TRANSIT', 'PICKING', 'FAILED', 'NEW'][i % 6],
  recipientName: ['Nguyễn Thị Lan', 'Trần Văn Minh', 'Lê Hoàng Yến', 'Phạm Quốc Bảo'][i % 4],
  recipientPhone: `09012345${String(67 + i).padStart(2, '0')}`,
  recipientAddress: '12 Lê Lợi, Quận 1',
  codAmount: 1250000 - i * 50000,
  shippingFee: 22000,
  createdAt: `2026-12-05T0${8 - (i % 8)}:12:00.000Z`,
}));

const dashboard = {
  ordersToday: 184, ordersInTransit: 27, ordersDeliveredToday: 149,
  ordersFailedToday: 8, codPending: 42850000, revenueMonth: 1284500000,
  sosOpen: 2, lowStock: 11,
};

// Cổng DevTools phải cấu hình được: `layout-gate.mjs` chạy nhiều trang song song,
// mỗi tiến trình mở Chrome riêng. Hardcode 9336 khiến hai Chrome tranh cổng ⇒
// một tiến trình không kết nối được và treo vô hạn.
const PORT = Number(process.env.CDP_PORT || 9336);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
// `detached: true` để Chrome là leader của một process group riêng; nhờ vậy
// dọn được cả cây tiến trình con ở `finally`.
const chrome = spawn(CHROME, [
  '--headless=new', '--no-sandbox', '--disable-gpu', '--hide-scrollbars',
  `--remote-debugging-port=${PORT}`, '--window-size=1440,1000', 'about:blank',
], { stdio: 'ignore', detached: true });

// Chạy trong page. Mọi kiểm tra phải dùng checkVisibility: Chromium trả rect
// khác 0 cho con của <details> đang đóng, nếu không lọc sẽ báo chồng chéo giả.
const COLLECT = `(() => {
  const visible = (el) => {
    if (typeof el.checkVisibility === 'function') {
      return el.checkVisibility({ checkVisibilityCSS: true, checkOpacity: true });
    }
    const s = getComputedStyle(el);
    return s.display !== 'none' && s.visibility !== 'hidden';
  };

  const scrollableAncestor = (el) => {
    for (let p = el.parentElement; p && p !== document.body; p = p.parentElement) {
      const ox = getComputedStyle(p).overflowX;
      if (ox === 'auto' || ox === 'scroll') return p;
    }
    return null;
  };

  const nodes = [...document.querySelectorAll('body *')].filter((el) => {
    if (!visible(el)) return false;
    const r = el.getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0) return false;
    return [...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim());
  });

  // Vùng thực sự nhìn thấy: giao với mọi tổ tiên có overflow cắt nội dung.
  // Mục bị cuộn ra ngoài khung vẫn có rect (và vẫn checkVisibility=true), nên
  // không lọc thì bảng cuộn ngang hoặc nav cuộn sẽ báo chồng chéo giả.
  const visibleRect = (el, r) => {
    let box = { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
    for (let p = el.parentElement; p && p !== document.body; p = p.parentElement) {
      const style = getComputedStyle(p);
      if (style.overflowX === 'visible' && style.overflowY === 'visible') continue;
      const pr = p.getBoundingClientRect();
      box = {
        left: Math.max(box.left, pr.left),
        top: Math.max(box.top, pr.top),
        right: Math.min(box.right, pr.right),
        bottom: Math.min(box.bottom, pr.bottom),
      };
      if (box.right - box.left <= 0 || box.bottom - box.top <= 0) return null;
    }
    return box;
  };

  const rects = nodes
    .map((el) => {
      const r = el.getBoundingClientRect();
      return { el, r, visible: visibleRect(el, r) };
    })
    .filter((item) => item.visible);
  const overlaps = [];
  for (let i = 0; i < rects.length; i += 1) {
    for (let j = i + 1; j < rects.length; j += 1) {
      const a = rects[i];
      const b = rects[j];
      if (a.el.contains(b.el) || b.el.contains(a.el)) continue;
      // So trên vùng nhìn thấy, không phải rect gốc.
      const ix = Math.min(a.visible.right, b.visible.right) - Math.max(a.visible.left, b.visible.left);
      const iy = Math.min(a.visible.bottom, b.visible.bottom) - Math.max(a.visible.top, b.visible.top);
      if (ix > 2 && iy > 2) {
        overlaps.push({
          a: a.el.textContent.trim().slice(0, 40),
          b: b.el.textContent.trim().slice(0, 40),
          area: Math.round(ix * iy),
          at: a.el.tagName + '/' + b.el.tagName,
        });
      }
    }
  }

  const tooWide = [];
  for (const el of document.querySelectorAll('body *')) {
    if (!visible(el)) continue;
    const r = el.getBoundingClientRect();
    if (r.width <= 0) continue;
    const outside = r.right > window.innerWidth + 2 || r.left < -2;
    if (!outside) continue;
    // Bảng rộng trong khung overflow-x-auto là hợp lệ: người dùng cuộn được.
    if (scrollableAncestor(el)) continue;
    tooWide.push({
      tag: el.tagName,
      text: (el.textContent || '').trim().slice(0, 40),
      left: Math.round(r.left),
      right: Math.round(r.right),
    });
  }

  const leaked = [...document.querySelectorAll('body *')].filter((el) =>
    el.children.length === 0 && visible(el) && /total_pages|=>/.test(el.textContent || '')
  ).map((el) => el.textContent.trim().slice(0, 60));

  const desktopNav = document.querySelector('nav[aria-label="Điều hướng chính"]');
  const menu = [...document.querySelectorAll('header summary')].find((s) => s.textContent.includes('Menu'));
  // Nav dạng app di động (ứng dụng tài xế): một thanh tab cố định dưới đáy,
  // không có nav ngang cấp 1 và không có nút "Menu". Đây là mẫu bố cục hợp lệ
  // cho portal dùng trên điện thoại, không phải thiếu sót — kiểm riêng để không
  // nới lỏng luật của 4 portal web.
  const tabBar = document.querySelector('nav[data-nav="mobile-tabs"]');
  const ths = [...document.querySelectorAll('thead th')].filter(visible).map((t) => t.textContent.trim());
  // MetricBand là grid 2 cot VA co border-l/border-t de ve hairline giua cac o.
  // Chi dung .grid-cols-2 se khop nham grid the noi dung (vd luoi the SOS) roi
  // doi hairline tren nhung o khong phai KPI - bao loi gia.
  const band = document.querySelector('main .grid.grid-cols-2.border-t.border-l');
  const kpi = band ? [...band.children].map((c) => {
    const s = getComputedStyle(c);
    return { bottom: s.borderBottomWidth, right: s.borderRightWidth };
  }) : null;

  return {
    hasHeader: !!document.querySelector('header'),
    overlaps: overlaps.sort((x, y) => y.area - x.area).slice(0, 10),
    tooWide: tooWide.slice(0, 8),
    leaked,
    desktopNav: !!desktopNav && visible(desktopNav),
    mobileMenu: !!menu && visible(menu),
    tabBar: !!tabBar && visible(tabBar),
    tabBarItems: tabBar ? tabBar.querySelectorAll('a').length : 0,
    ths,
    kpi,
    scrollWidth: document.documentElement.scrollWidth,
    innerWidth: window.innerWidth,
  };
})()`;

try {
  let target = null;
  for (let i = 0; i < 40; i += 1) {
    try {
      const list = await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json();
      target = list.find((t) => t.type === 'page');
      if (target) break;
    } catch { /* Chrome chưa lên */ }
    await sleep(250);
  }
  if (!target) throw new Error('không kết nối được Chrome');

  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; });

  let id = 0;
  const pending = new Map();
  const listeners = [];
  ws.onmessage = (ev) => {
    const msg = JSON.parse(ev.data);
    if (msg.id && pending.has(msg.id)) { pending.get(msg.id)(msg); pending.delete(msg.id); }
    if (msg.method) listeners.forEach((fn) => fn(msg));
  };
  const send = (method, params = {}) => new Promise((resolve) => {
    id += 1;
    pending.set(id, resolve);
    ws.send(JSON.stringify({ id, method, params }));
  });

  await send('Page.enable');
  await send('Runtime.enable');
  await send('Fetch.enable', { patterns: [{ urlPattern: '*api/v1*' }] });
  listeners.push(async (msg) => {
    if (msg.method !== 'Fetch.requestPaused') return;
    const { requestId } = msg.params;
    const url = msg.params.request.url;
    const json = (body, code = 200) => send('Fetch.fulfillRequest', {
      requestId,
      responseCode: code,
      responseHeaders: [{ name: 'Content-Type', value: 'application/json' }],
      body: Buffer.from(JSON.stringify(body)).toString('base64'),
    });

    if (mode === 'error') {
      await json({ error: 'internal_error', message: 'Lỗi máy chủ.', statusCode: 500 }, 500);
      return;
    }
    if (url.includes('/tenant/dashboard')) {
      await json({ data: dashboard });
      return;
    }
    const data = mode === 'empty' ? [] : orders;
    await json({ data, meta: { total: data.length, page: 1, limit: 200 } });
  });

  const problems = [];
  const summary = [];

  for (const width of WIDTHS) {
    await send('Emulation.setDeviceMetricsOverride', {
      width, height: 1000, deviceScaleFactor: 1, mobile: width < 640,
    });
    // Đặt chế độ mock trước khi trang chạy: reload dữ liệu mỗi lần đo để
    // thao tác ghi của lần trước không rò sang lần sau.
    // Chờ origin commit trước khi ghi localStorage: ở `about:blank` storage là
    // origin đục và `setItem` ném lỗi, khiến chế độ không được đặt.
    await send('Page.navigate', { url: `${BASE}/` });
    await sleep(1200);
    const applied = await send('Runtime.evaluate', {
      returnByValue: true,
      expression: `
        (() => {
          try {
            localStorage.setItem('smartlogi_mock_mode', ${JSON.stringify(JSON.stringify(mode))});
            localStorage.removeItem('smartlogi_mock_db_smartlogi_tenant_token');
            return localStorage.getItem('smartlogi_mock_mode');
          } catch (error) { return 'ERR: ' + error.message; }
        })()
      `,
    });
    if (applied.result?.result?.value === 'ERR: ' + undefined) {
      problems.push(`${width}px: không đặt được chế độ mock`);
    }

    await send('Page.navigate', { url: `${BASE}${route}` });
    await sleep(2500);

    const res = await send('Runtime.evaluate', { returnByValue: true, expression: COLLECT });
    const r = res.result?.result?.value;
    if (!r) { problems.push(`${width}px: không đọc được DOM`); continue; }

    if (r.overlaps.length) {
      problems.push(`${width}px: ${r.overlaps.length} cặp chồng chéo`);
      if (process.env.DEBUG_OVERLAP) console.error(`${width}px`, JSON.stringify(r.overlaps));
    }
    if (r.tooWide.length) problems.push(`${width}px: ${r.tooWide.length} phần tử tràn`);
    if (r.leaked.length) problems.push(`${width}px: lộ source code: ${r.leaked[0]}`);
    if (r.scrollWidth > r.innerWidth) problems.push(`${width}px: scrollWidth ${r.scrollWidth} > ${r.innerWidth}`);
    // Phân biệt hai kiểu shell:
    //   - portal back-office: top nav ngang, đổi sang nút Menu dưới 768px;
    //   - portal kiểu app (tài xế): tab bar dưới đáy ở **mọi** bề rộng.
    //
    // Kiểm `tabBar` TRƯỚC `hasHeader`: `EditorialPageHeader` của ui-kit cũng
    // render `<header>` (tiêu đề trang), nên chỉ nhìn `<header>` sẽ tưởng app
    // tài xế là back-office và đòi nav ngang — báo lỗi giả.
    if (r.tabBar) {
      // Portal kiểu app: tab bar cố định, không có nav desktop/menu.
      if (width < 768 && r.scrollWidth > r.innerWidth) {
        problems.push(`${width}px: tab bar làm tràn ngang`);
      }
      // Tab bar phải đủ mục điều hướng, không phải thanh rỗng.
      if (r.tabBarItems < 3) {
        problems.push(`${width}px: tab bar chỉ có ${r.tabBarItems} mục, cần ≥ 3`);
      }
    } else if (r.hasHeader) {
      // Trang không có shell (vd /login) không bắt buộc nav.
      const wantsDesktopNav = width >= 768;
      if (r.desktopNav !== wantsDesktopNav) problems.push(`${width}px: nav desktop = ${r.desktopNav}, cần ${wantsDesktopNav}`);
      if (r.mobileMenu === wantsDesktopNav) problems.push(`${width}px: nút Menu = ${r.mobileMenu}, cần ${!wantsDesktopNav}`);
    }
    if (r.kpi && r.kpi.some((c) => c.bottom !== '1px' || c.right !== '1px')) {
      problems.push(`${width}px: KPI band thiếu hairline`);
    }

    summary.push({ width, overlaps: r.overlaps.length, tooWide: r.tooWide.length, ths: r.ths.length });
    if (shotPath) {
      const shot = await send('Page.captureScreenshot', { format: 'png', captureBeyondViewport: true });
      writeFileSync(shotPath.replace(/\.png$/, `-${width}.png`), Buffer.from(shot.result.data, 'base64'));
    }
  }

  ws.close();

  for (const line of summary) {
    console.log(`${line.width}px  overlaps=${line.overlaps}  tooWide=${line.tooWide}  th=${line.ths}`);
  }
  if (problems.length) {
    console.error('FAIL');
    for (const p of problems) console.error(' - ' + p);
    process.exitCode = 1;
  } else {
    console.log(`PASS ${route} (${mode})`);
  }
} finally {
  // Dọn cả cây tiến trình: `chrome.kill()` chỉ giết tiến trình cha, các tiến
  // trình renderer/GPU/crashpad ở lại và tiếp tục ăn CPU. Khi `layout-gate`
  // chạy hàng trăm lần, chúng tích thành hàng chục Chrome mồ côi tranh CPU —
  // chính phép đo bố cục sau đó fail vì máy quá tải, không phải vì UI hỏng.
  try {
    process.kill(-chrome.pid, 'SIGKILL');
  } catch {
    chrome.kill('SIGKILL');
  }
}
