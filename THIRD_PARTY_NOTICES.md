<!--
  Copyright 2026 SmartLogi contributors

  Licensed under the Apache License, Version 2.0 (the "License");
  you may not use this file except in compliance with the License.
  You may obtain a copy of the License at

      http://www.apache.org/licenses/LICENSE-2.0

  Unless required by applicable law or agreed to in writing, software
  distributed under the License is distributed on an "AS IS" BASIS,
  WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
  See the License for the specific language governing permissions and
  limitations under the License.
-->

# Thông báo thành phần bên thứ ba (Third-party notices)

Mã nguồn SmartLogi phát hành theo Apache License 2.0 (xem [`LICENSE`](LICENSE)).
Các thành phần bên thứ ba đi kèm hoặc được sử dụng khi chạy giữ nguyên giấy phép gốc:

## Leaflet 1.9.4 — BSD-2-Clause

- Vị trí: `frontend/rust-web/crates/logistics/assets/leaflet/`
  (`leaflet.js`, `leaflet.css`, `images/`, `map-init.js` là mã của SmartLogi).
- Bản quyền: Copyright (c) 2010-2023, Volodymyr Agafonkin; Copyright (c) 2010-2011, CloudMade.
- Giấy phép đầy đủ: [`frontend/rust-web/crates/logistics/assets/leaflet/LICENSE`](frontend/rust-web/crates/logistics/assets/leaflet/LICENSE)
  (BSD 2-Clause). Header `@preserve` trong `leaflet.js` giữ nguyên.

## Bản đồ nền OpenStreetMap

- Tile mặc định của TMS: `https://{s}.tile.openstreetmap.org/{z}/{x}/{y}.png` (có thể đổi
  bằng build arg `MAP_TILE_URL`, khi đó phải cập nhật CSP `img-src` tương ứng).
- Dữ liệu bản đồ © OpenStreetMap contributors, giấy phép Open Database License (ODbL):
  <https://www.openstreetmap.org/copyright>. Bản đồ hiển thị attribution OSM có link tới
  trang bản quyền.

## Font chữ (SIL Open Font License 1.1)

- **Cormorant Garamond** — Copyright 2015 the Cormorant Project Authors
  (<https://github.com/CatharsisFonts/Cormorant>). Giấy phép đầy đủ:
  [`packages/ui-tokens/fonts/OFL-CormorantGaramond.txt`](packages/ui-tokens/fonts/OFL-CormorantGaramond.txt).
- **Plus Jakarta Sans** — Copyright 2020 The Plus Jakarta Sans Project Authors
  (<https://github.com/tokotype/PlusJakartaSans>). Giấy phép đầy đủ:
  [`packages/ui-tokens/fonts/OFL-PlusJakartaSans.txt`](packages/ui-tokens/fonts/OFL-PlusJakartaSans.txt).
- Các file `.woff2` trong `packages/ui-tokens/fonts/` được tự host trong portal; thư mục
  license được copy kèm `fonts/` khi build portal.

## Thư viện Rust / công cụ build

Các crate Rust trong `backend/rust-api/Cargo.lock` và `frontend/rust-web/Cargo.lock` tải từ
crates.io khi build, không vendor trong repo; mỗi crate giữ giấy phép riêng (chủ yếu MIT /
Apache-2.0). Công cụ build (Rust toolchain, Trunk, wasm-bindgen, wasm-opt, Tailwind CSS
standalone) chỉ dùng lúc build, không phân phối trong image runtime, trừ khi luật giấy phép
của chúng yêu cầu thông báo (Tailwind CSS MIT, Leaflet BSD-2-Clause đã nêu trên).

## Hình ảnh / icon

Icon SVG inline trong `frontend/rust-web/crates/ui` là mã của SmartLogi theo Apache 2.0.
Icon PWA (`crates/driver/icon-*.png`) tạo cho dự án SmartLogi.
