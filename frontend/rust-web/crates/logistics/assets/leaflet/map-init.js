// Copyright 2026 SmartLogi contributors

// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at

//     http://www.apache.org/licenses/LICENSE-2.0

// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

// Dựng bản đồ đội xe từ payload JSON + URL tile. Nạp như script tĩnh local
// sau Leaflet (CSP `script-src 'self' 'wasm-unsafe-eval'` không cho eval).
(function () {
  "use strict";

  window.__smartlogiMountMap = function (payloadJson, tileUrl) {
    try {
      var el = document.getElementById("fleet-map");
      if (!el) {
        return;
      }
      if (window.__fleetMap) {
        window.__fleetMap.remove();
        window.__fleetMap = null;
      }
      if (typeof L === "undefined") {
        if (window.__slMapError) {
          window.__slMapError("Không tải được thư viện bản đồ Leaflet.");
        }
        return;
      }
      var data =
        typeof payloadJson === "string" ? JSON.parse(payloadJson) : payloadJson || {};
      // Chỉ xem trong lãnh thổ Việt Nam (đất liền + đảo gần bờ): chặn kéo/zoom
      // ra ngoài khung này và tự tính minZoom để khung nhìn luôn nằm trọn
      // trong bounds, không lộ bản đồ thế giới/quốc gia khác hay đảo xa.
      var VN_BOUNDS = L.latLngBounds([8.35, 102.0], [23.45, 109.7]);
      var map = L.map(el, {
        minZoom: 5,
        maxZoom: 19,
        maxBounds: VN_BOUNDS,
        maxBoundsViscosity: 1.0,
        worldCopyJump: false,
      }).setView([10.76, 106.66], 12);
      window.__fleetMap = map;
      function applyVietnamZoomLimit() {
        var insideZoom = map.getBoundsZoom(VN_BOUNDS, true);
        if (insideZoom) {
          map.setMinZoom(insideZoom);
          if (map.getZoom() < insideZoom) {
            map.setZoom(insideZoom);
          }
        }
      }
      applyVietnamZoomLimit();
      map.on("resize", applyVietnamZoomLimit);
      var tiles = L.tileLayer(
        tileUrl || "https://{s}.tile.openstreetmap.org/{z}/{x}/{y}.png",
        {
          maxZoom: 19,
          attribution:
            '&copy; <a href="https://www.openstreetmap.org/copyright" target="_blank" rel="noopener noreferrer">OpenStreetMap</a> contributors',
        }
      );
      var tileErrorShown = false;
      tiles.on("tileerror", function () {
        if (tileErrorShown) return;
        tileErrorShown = true;
        if (window.__slMapError) {
          window.__slMapError(
            "Không tải được ảnh bản đồ nền. Vị trí xe và vùng geofence vẫn hiển thị trên nền trống."
          );
        }
      });
      tiles.addTo(map);
      (data.geofences || []).forEach(function (g) {
        if (!g.polygon || !g.polygon.coordinates) return;
        var ring = g.polygon.coordinates[0] || [];
        var pts = ring.map(function (p) {
          return [p[1], p[0]];
        });
        L.polygon(pts, { color: "#3f6f63", weight: 1, fillOpacity: 0.05 }).addTo(
          map
        );
      });
      (data.vehicles || []).forEach(function (v) {
        if (v.lat === null || v.lng === null) return;
        L.circleMarker([v.lat, v.lng], {
          radius: 5,
          color: "#0c0f0e",
          weight: 1,
          fillColor: "#3f6f63",
          fillOpacity: 1,
        })
          .addTo(map)
          .bindPopup(
            v.plateNumber + "<br>" + v.driver + "<br>" + v.tripCode
          );
      });
    } catch (err) {
      if (window.__slMapError) {
        window.__slMapError(
          "Không dựng được bản đồ: " + (err && err.message ? err.message : err)
        );
      }
    }
  };
})();
