/*
 * Copyright 2026 SmartLogi contributors
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

// Bốn phiên tách biệt theo nhóm danh tính. `staff` là phiên dùng chung cho
// 5 site nhân viên (một lần đăng nhập), nên `apps[]` trong đó đã gồm mọi
// ứng dụng của tài khoản.
var SESSIONS = [
  { key: "smartlogi_tenant_user", login: "/ops/login" },
  { key: "smartlogi_customer_user", login: "/client/login" },
  { key: "smartlogi_admin_user", login: "/admin/login" },
  { key: "smartlogi_driver_user", login: "/driver/login" }
];

// Danh sách 8 ứng dụng để trang chủ vẫn “trình diễn” được cả suite khi
// chưa đăng nhập; đăng nhập xong thì dùng `path` máy chủ trả về.
var PORTALS = [
  { id: "oms", label: "Quản trị đơn", desc: "Đơn hàng, khách hàng, cấu hình tenant", login: "/ops/login", path: "/ops/" },
  { id: "wms", label: "Kho vận hành", desc: "Tồn kho, soạn hàng, vị trí kho", login: "/warehouse/login", path: "/warehouse/" },
  { id: "tms", label: "Điều phối", desc: "Chuyến xe, tối ưu tuyến, đội xe", login: "/logistics/login", path: "/logistics/" },
  { id: "fin", label: "Kế toán", desc: "COD, hoá đơn, đối soát tài chính", login: "/accounting/login", path: "/accounting/" },
  { id: "pack", label: "Trạm đóng gói", desc: "Quét mã và đóng kiện", login: "/pack/login", path: "/pack/" },
  { id: "customer", label: "Cổng khách hàng", desc: "Đặt đơn, tra cứu vận đơn, hoá đơn", login: "/client/login", path: "/client/" },
  { id: "platform", label: "Nền tảng", desc: "Tenant, gói dịch vụ, giám sát hệ thống", login: "/admin/login", path: "/admin/" },
  { id: "driver", label: "Ứng dụng tài xế", desc: "Giao nhận, GPS, COD và an toàn", login: "/driver/login", path: "/driver/" }
];

function parseStored(key) {
  var raw = localStorage.getItem(key);
  if (!raw) return null;
  try {
    var value = JSON.parse(raw);
    if (typeof value === "string") return JSON.parse(value);
    return value;
  } catch (error) {
    return null;
  }
}

// Gộp mọi ứng dụng từ mọi phiên đang có, giữ thứ tự xuất hiện và bỏ trùng
// theo `id` để một người đăng nhập cả cổng khách hàng lẫn nhân viên vẫn
// thấy đủ, không lặp.
var found = {};
var primary = null;
SESSIONS.forEach(function (session) {
  var stored = parseStored(session.key);
  if (!stored) return;
  if (!primary && stored.email) primary = stored;
  (stored.apps || []).forEach(function (app) {
    if (!app || !app.id || !app.path) return;
    if (found[app.id]) return;
    found[app.id] = app;
  });
});

var who = document.getElementById("who");
if (primary && primary.email) {
  who.textContent = primary.email + (primary.role ? " · " + primary.role : "");
}

var list = document.getElementById("apps");
var seen = {};
var rows = PORTALS.map(function (portal) {
  var granted = found[portal.id];
  return {
    id: portal.id,
    label: (granted && granted.label) || portal.label,
    desc: portal.desc,
    href: (granted && granted.path) || portal.login,
    action: granted ? "Mở" : "Đăng nhập"
  };
});
// Ứng dụng máy chủ trả về nhưng không nằm trong danh sách tĩnh (nếu có).
Object.keys(found).forEach(function (id) {
  if (PORTALS.some(function (portal) { return portal.id === id; })) return;
  var app = found[id];
  rows.push({ id: id, label: app.label || id, desc: app.path, href: app.path, action: "Mở" });
});

rows.forEach(function (app, index) {
  if (seen[app.id]) return;
  seen[app.id] = true;
  var row = document.createElement("li");
  var link = document.createElement("a");
  link.href = app.href;
  link.innerHTML =
    '<span class="row">' +
    '<span class="idx"></span>' +
    '<span class="label"></span>' +
    '<span class="desc"></span>' +
    '<span class="go"></span>' +
    "</span>";
  // Gán bằng textContent để nhãn từ máy chủ không chèn được HTML.
  link.querySelector(".idx").textContent = String(index + 1).padStart(2, "0");
  link.querySelector(".label").textContent = app.label;
  link.querySelector(".desc").textContent = app.desc;
  link.querySelector(".go").textContent = app.action;
  row.appendChild(link);
  list.appendChild(row);
});

var note = document.getElementById("note");
if (!primary) {
  note.innerHTML =
    'Bạn chưa đăng nhập — bấm một ứng dụng để đăng nhập. ' +
    'Tài khoản nhiều vai trò có thể chuyển ứng dụng sau khi đăng nhập.';
}
