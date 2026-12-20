/*
 * Copyright 2026 SmartLogi contributors

 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at

 *     http://www.apache.org/licenses/LICENSE-2.0

 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

// Chiến lược cache của PWA tài xế:
// - Navigation/HTML (`index.html`, SPA route): network-first, fallback cache
//   (offline vẫn mở app). Bản deploy mới thay bản cũ ngay khi online.
// - Asset có hash nội dung (Trunk sinh `ten-<hash>.js|css|wasm`): cache-first.
// - File không hash (`trunk-inline-N.js`, manifest, icon, …): network-first
//   để không phục vụ vĩnh viễn bản cũ từ cache; chỉ fallback cache offline.
//
// Quy trình release: mỗi lần đổi asset/chiến lược cache hoặc phát hành build
// mới, TĂNG `CACHE` (v2 → v3 → …). `activate` sẽ xoá cache phiên bản cũ.
const CACHE = "smartlogi-driver-v2";
const SHELL = ["./", "./index.html", "./manifest.webmanifest"];
const HASHED_ASSET = /-[0-9a-f]{8,}[^/]*\.(?:js|css|wasm)$/i;

async function networkFirst(request, fallbackUrl) {
  const cache = await caches.open(CACHE);
  try {
    const response = await fetch(request);
    if (response && response.ok) {
      await cache.put(request, response.clone()).catch(() => undefined);
    }
    return response;
  } catch (error) {
    const cached = await cache.match(request);
    if (cached) return cached;
    if (fallbackUrl) {
      const fallback = await cache.match(fallbackUrl);
      if (fallback) return fallback;
    }
    throw error;
  }
}

async function cacheFirst(request) {
  const cache = await caches.open(CACHE);
  const cached = await cache.match(request);
  if (cached) return cached;
  const response = await fetch(request);
  if (response && response.ok) {
    await cache.put(request, response.clone()).catch(() => undefined);
  }
  return response;
}

self.addEventListener("install", (event) => {
  event.waitUntil(
    caches
      .open(CACHE)
      .then((cache) => cache.addAll(SHELL).catch(() => undefined))
      .then(() => self.skipWaiting())
      .catch(() => undefined),
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((keys) =>
        Promise.all(
          keys
            .filter((key) => key !== CACHE && key.startsWith("smartlogi-driver-"))
            .map((key) => caches.delete(key)),
        ),
      )
      .then(() => self.clients.claim()),
  );
});

self.addEventListener("fetch", (event) => {
  const request = event.request;
  if (request.method !== "GET") return;

  const url = new URL(request.url);
  if (url.origin !== self.location.origin) return;
  if (url.pathname.includes("/api/")) return;

  // Navigation/HTML: luôn lấy bản mới khi online, chỉ dùng cache khi offline.
  if (
    request.mode === "navigate" ||
    request.destination === "document" ||
    url.pathname.endsWith("/") ||
    url.pathname.endsWith(".html")
  ) {
    event.respondWith(networkFirst(request, "./index.html"));
    return;
  }

  // Asset có hash nội dung: bất biến theo tên file, an toàn cache-first.
  if (HASHED_ASSET.test(url.pathname)) {
    event.respondWith(cacheFirst(request));
    return;
  }

  // Còn lại (trunk-inline-N.js, manifest, icon, …): network-first + fallback
  // cache offline để bản mới không bị bản cũ trong cache che mất.
  event.respondWith(networkFirst(request));
});
