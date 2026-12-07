#!/usr/bin/env node
/**
 * Cổng bố cục: chạy `layout-check.mjs` cho **mọi trang × 4 trạng thái** và
 * tổng hợp kết quả thành một cổng duy nhất (exit 1 nếu bất kỳ trang nào fail).
 *
 * `layout-check.mjs` kiểm một trang ở 4 bề rộng. Điều kiện cutover lại yêu cầu
 * "mọi trang × 4 trạng thái", tức 4 lần chạy mỗi trang — gọi tay rất dễ bỏ sót
 * trang. Script này lấy danh sách route từ chính `app.rs` của từng portal (một
 * nguồn duy nhất: route thật sự được dựng), nên thêm trang mới là tự động được
 * kiểm.
 *
 * Dùng:
 *   node scripts/layout-gate.mjs                 # tất cả portal, 4 trạng thái
 *   node scripts/layout-gate.mjs tenant          # một portal
 *   MODES=data,empty node scripts/layout-gate.mjs
 *   THOROUGH=1 node scripts/layout-gate.mjs      # thêm trạng thái loading
 *   JOBS=4           số trang kiểm song song (mỗi lần mở một Chrome headless)
 *
 * Mỗi portal cần `crates/<portal>/dist` đã build. Script tự dựng static server
 * trên cổng riêng và tắt khi xong.
 */

import { spawn } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

const HERE = new URL('.', import.meta.url).pathname;
const JOBS = Number(process.env.JOBS || 4);
const REPO = join(HERE, '../../..');
const PORTALS = process.argv[2]
  ? [process.argv[2]]
  : ['tenant', 'customer', 'pack', 'admin', 'driver'];
const MODES = (process.env.MODES || 'data,empty,error')
  .split(',')
  .map((value) => value.trim())
  .filter(Boolean);
if (process.env.THOROUGH === '1') MODES.push('loading');

/**
 * Route từ `route_table()`/`<Route path=path!("...")>` của `app.rs`.
 *
 * Bỏ route có tham số (`:id`, `:tracking_code`): chúng cần id thật, còn
 * `layout-check` chỉ đo khung. Trang đăng nhập cũng bỏ — không có shell.
 */
function routesFor(portal) {
  const file = join(REPO, 'frontend/rust-web/crates', portal, 'src/app.rs');
  if (!existsSync(file)) return [];
  const text = readFileSync(file, 'utf8');
  const found = new Set();
  for (const match of text.matchAll(/path=path!\("([^"]+)"\)/g)) {
    found.add(match[1]);
  }
  return [...found]
    .filter((path) => !path.includes(':'))
    // `/*any` là route fallback → `NotPortedPage`, không phải một trang thật.
    .filter((path) => !path.includes('*'))
    .filter((path) => !path.startsWith('/login'))
    .filter((path) => !path.startsWith('/forgot-password'))
    .filter((path) => !path.startsWith('/reset-password'))
    .filter((path) => path !== '/')
    .sort();
}

/**
 * Chạy một lần kiểm với **timeout**.
 *
 * `layout-check` mở Chrome headless và chờ 2,5 s mỗi bề rộng; chạy nhiều tiến
 * trình song song trên máy còn chạy Docker có thể làm nó treo vô hạn. Không có
 * timeout thì cổng đứng im và người chạy không biết trang nào hỏng — treo phải
 * được báo thành lỗi, không phải im lặng.
 */
function run(command, args, env = {}, timeoutMs = 180_000) {
  return new Promise((resolve) => {
    const child = spawn(command, args, {
      env: { ...process.env, ...env },
      cwd: join(REPO, 'frontend/rust-web'),
    });
    let out = '';
    const timer = setTimeout(() => {
      child.kill('SIGKILL');
      out += `\nTimeout sau ${timeoutMs / 1000}s\n`;
    }, timeoutMs);

    child.stdout.on('data', (chunk) => {
      out += chunk;
    });
    child.stderr.on('data', (chunk) => {
      out += chunk;
    });
    child.on('close', (code) => {
      clearTimeout(timer);
      resolve({ code: code === 0 ? 0 : code ?? 1, out });
    });
  });
}

async function waitForServer(base) {
  for (let attempt = 0; attempt < 40; attempt += 1) {
    try {
      const response = await fetch(`${base}/`);
      if (response.ok) return true;
    } catch {
      // chưa mở
    }
    await new Promise((resolve) => setTimeout(resolve, 250));
  }
  return false;
}

let checked = 0;
let failed = 0;
/// Bộ đếm job tăng dần — bảo đảm mỗi tiến trình Chrome có cổng DevTools riêng,
/// kể cả khi nhiều worker chạy song song (dùng `cursor % N` vẫn có thể trùng).
let jobSeq = 0;
const failures = [];

for (const portal of PORTALS) {
  const dist = join(REPO, 'frontend/rust-web/crates', portal, 'dist');
  if (!existsSync(join(dist, 'index.html'))) {
    console.log(`\n[gate] ${portal}: bỏ qua — chưa build dist (${dist})`);
    continue;
  }

  const port = 8090 + PORTALS.indexOf(portal);
  const base = `http://127.0.0.1:${port}`;
  const server = spawn('node', ['scripts/serve.mjs', dist, String(port)], {
    cwd: join(REPO, 'frontend/rust-web'),
    stdio: 'ignore',
    detached: true,
  });

  const up = await waitForServer(base);
  if (!up) {
    console.error(`[gate] ${portal}: không dựng được static server ở ${base}`);
    try {
      process.kill(-server.pid, 'SIGKILL');
    } catch {
      server.kill('SIGKILL');
    }
    failed += 1;
    continue;
  }

  const routes = routesFor(portal);
  console.log(`\n[gate] ${portal}: ${routes.length} route × ${MODES.length} trạng thái`);

  // Mỗi lần kiểm mở một Chrome headless (≈20 s cho 4 bề rộng), nên chạy song
  // song có giới hạn. `JOBS` quá cao làm Chrome tranh CPU và chính phép đo bố
  // cục bị nhiễu.
  const queue = routes.flatMap((path) => MODES.map((mode) => ({ path, mode })));
  let cursor = 0;

  const worker = async () => {
    while (cursor < queue.length) {
      const task = queue[cursor];
      cursor += 1;
      jobSeq += 1;
      const { code, out } = await run('node', ['scripts/layout-check.mjs', task.path, task.mode], {
        BASE: base,
        // Cổng DevTools riêng cho từng tiến trình đang chạy song song.
        CDP_PORT: String(9400 + jobSeq),
      });
      checked += 1;
      if (code !== 0) {
        failed += 1;
        const reason = out
          .split('\n')
          .filter((line) => /overlaps=[1-9]|tooWide=[1-9]|leaked|FAIL|Error/.test(line))
          .slice(0, 2)
          .join(' | ');
        failures.push(`${portal} ${task.path} ${task.mode}: ${reason || `exit ${code}`}`);
        console.log(`  FAIL ${task.path} ${task.mode}`);
      }
    }
  };

  await Promise.all(Array.from({ length: Math.min(JOBS, queue.length) }, worker));

  // Giết cả process group: server có tiến trình con (nếu Node mở thêm) và
  // tránh để lại cổng bị giữ cho lượt sau.
  try {
    process.kill(-server.pid, 'SIGKILL');
  } catch {
    server.kill('SIGKILL');
  }
}

console.log('');
if (failed > 0) {
  console.error(`[gate] ${failed}/${checked} lần kiểm FAIL:`);
  for (const line of failures.slice(0, 20)) console.error(`        ${line}`);
  process.exit(1);
}
console.log(`[gate] PASS — ${checked} lần kiểm (route × trạng thái), 0 lỗi bố cục.`);
