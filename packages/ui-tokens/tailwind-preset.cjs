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

/**
 * SmartLogi — canonical UI tokens (single source of truth).
 *
 * The Rust portals import this preset from `frontend/rust-web/tailwind.config.js`:
 *
 *   const preset = require('../../packages/ui-tokens/tailwind-preset.cjs');
 *   module.exports = { presets: [preset], content: [...] };
 *
 * Phase 2.5 visual language: "warm operational editorial".
 * Paper + ink + one sage accent. Dense tables, hairline rules, no decorative
 * icons, no gradients, no heavy card shadows.
 */

/**
 * Palette 60 / 30 / 10 — BA MÀU, lấy mẫu pixel từ ảnh tham chiếu.
 *
 *   60%  paper  canvas #f6f9f6 · surface #fbfdfb · surface-alt #ecefec
 *        (trắng rất nhạt ngả xanh, KHÔNG phải beige ấm)
 *   30%  ink    ink #0c0f0e · ink-soft #6b6f6a · ink-faint #7a7e79
 *        (gần đen, ngả xanh nhẹ — dùng cho CTA, nav active, tiêu đề)
 *   10%  teal   accent #3f6f63 · accent-hover #355c52 · accent-soft #dfeae6
 *
 * Tỉ lệ đo trên ảnh gốc: paper 88.4% · ink 4.9% · accent 0.3%.
 * Trong UI thật, "30% ink" là chữ + CTA + nav active (không phải mảng đặc),
 * "10% teal" là link, progress bar, chart line, chip. Không màu thứ tư.
 *
 * Ngoại lệ duy nhất: danger/warning dùng đất nung #a6483a để lỗi đọc được
 * (AGENTS.md §5 bắt buộc trạng thái phải phân biệt bằng mắt). < 2% diện tích.
 */
const neutralPalette = {
  // 60% paper -> 30% ink. Không có sắc ấm.
  50: '#fbfdfb',
  100: '#f6f9f6',
  200: '#ecefec',
  300: '#dfe3df',
  400: '#b6bab5',
  500: '#8d918c',
  600: '#6b6f6a',
  700: '#4a4e49',
  800: '#2f332f',
  900: '#0c0f0e',
  950: '#060807',
};

/** @type {import('tailwindcss').Config} */
module.exports = {
  theme: {
    extend: {
      colors: {
        // Một thang trung tính duy nhất cho mọi họ palette cũ (xem trên).
        slate: neutralPalette,
        gray: neutralPalette,
        zinc: neutralPalette,
        neutral: neutralPalette,
        stone: neutralPalette,

        // `white`/`black` được thay bằng paper/ink. Nhờ vậy `bg-white` /
        // `text-white` cũ vẫn nằm trong hệ, không phải sửa từng trang.
        white: '#fbfdfb',
        black: '#0c0f0e',

        // --- 60%: MẶT GIẤY --------------------------------------------------
        // Ba tầng duy nhất. Không thêm tầng thứ tư (không card-in-card).
        canvas: '#f6f9f6',
        background: '#f6f9f6',
        surface: '#fbfdfb',
        'surface-alt': '#ecefec',
        // Hairline là giấy đậm hơn, không phải xám riêng.
        border: '#dfe3df',
        line: '#dfe3df',
        'line-strong': '#b6bab5',

        // --- 30%: MỰC -----------------------------------------------------
        ink: '#0c0f0e',
        'ink-soft': '#6b6f6a',
        'ink-faint': '#7a7e79',

        // --- 10%: TEAL (nhấn + hành động) ----------------------------------
        primary: {
          DEFAULT: '#3f6f63',
          50: '#eef4f2',
          100: '#dfeae6',
          200: '#c0d6cf',
          300: '#98bdb2',
          400: '#6d9d8f',
          500: '#528173',
          600: '#3f6f63',
          700: '#355c52',
          800: '#2b4a42',
          900: '#213833',
        },
        'primary-hover': '#355c52',
        'primary-soft': '#dfeae6',
        accent: '#3f6f63',
        'accent-hover': '#355c52',
        'accent-soft': '#dfeae6',

        // Tên cũ trong markup. Ánh xạ về hệ ba màu, KHÔNG thêm màu mới.
        secondary: '#3f6f63',
        ember: '#a6483a',

        // --- Tín hiệu (< 2% diện tích, chỉ khi có nghĩa) -------------------
        // success dùng sage đậm: "xong" vẫn nằm trong hệ thương hiệu.
        success: '#3f6f63',
        // warning là đất nung nhạt: chờ xử lý, mức nhẹ hơn danger.
        warning: '#bf7264',
        // danger là đất nung: màu duy nhất được phép nằm ngoài hệ, vì lỗi
        // phải đọc được ngay cả khi màn hình chỉ có 3 màu.
        danger: '#a6483a',
        info: '#6b6f6a',

        // Compatibility aliases for legacy class names still present in the
        // apps (e.g. `text-inkSoft`, `bg-surfaceMuted`).
        inkSoft: '#6b6f6a',
        surfaceMuted: '#ecefec',
        primaryHover: '#355c52',

        // --- Các họ palette cũ, ánh xạ về hệ 3 màu -------------------------
        // 131 chỗ trong markup còn dùng `emerald-*`/`rose-*`/`blue-*`/
        // `amber-*`/`red-*`/`green-*`/`yellow-*`. Sửa từng chỗ là rủi ro không
        // cần thiết; map cả họ về đúng ba màu, giữ nguyên thang shade để độ
        // tương phản không đổi. Không shade nào ở đây là màu thứ tư.
        //
        //   emerald/green/teal/sky/cyan  -> teal  (thành công, thông tin)
        //   rose/red/amber/yellow/orange -> đất nung (lỗi, cảnh báo)
        //   blue/indigo/violet/purple   -> mực   (trung tính, không nhấn)
        emerald: {
          50: '#eef4f2', 100: '#dfeae6', 200: '#c0d6cf', 300: '#98bdb2',
          400: '#6d9d8f', 500: '#528173', 600: '#3f6f63', 700: '#355c52',
          800: '#2b4a42', 900: '#213833', 950: '#172723',
        },
        green: {
          50: '#eef4f2', 100: '#dfeae6', 200: '#c0d6cf', 300: '#98bdb2',
          400: '#6d9d8f', 500: '#528173', 600: '#3f6f63', 700: '#355c52',
          800: '#2b4a42', 900: '#213833', 950: '#172723',
        },
        teal: {
          50: '#eef4f2', 100: '#dfeae6', 200: '#c0d6cf', 300: '#98bdb2',
          400: '#6d9d8f', 500: '#528173', 600: '#3f6f63', 700: '#355c52',
          800: '#2b4a42', 900: '#213833', 950: '#172723',
        },
        sky: {
          50: '#eef4f2', 100: '#dfeae6', 200: '#c0d6cf', 300: '#98bdb2',
          400: '#6d9d8f', 500: '#528173', 600: '#3f6f63', 700: '#355c52',
          800: '#2b4a42', 900: '#213833', 950: '#172723',
        },
        cyan: {
          50: '#eef4f2', 100: '#dfeae6', 200: '#c0d6cf', 300: '#98bdb2',
          400: '#6d9d8f', 500: '#528173', 600: '#3f6f63', 700: '#355c52',
          800: '#2b4a42', 900: '#213833', 950: '#172723',
        },
        rose: {
          50: '#f8efed', 100: '#f3e1dd', 200: '#e8c6bf', 300: '#d7a096',
          400: '#c1786a', 500: '#a6483a', 600: '#8f3c30', 700: '#783228',
          800: '#611f18', 900: '#4a1712', 950: '#2e0d0a',
        },
        red: {
          50: '#f8efed', 100: '#f3e1dd', 200: '#e8c6bf', 300: '#d7a096',
          400: '#c1786a', 500: '#a6483a', 600: '#8f3c30', 700: '#783228',
          800: '#611f18', 900: '#4a1712', 950: '#2e0d0a',
        },
        amber: {
          50: '#f8efed', 100: '#f3e1dd', 200: '#e8c6bf', 300: '#d7a096',
          400: '#c1786a', 500: '#a6483a', 600: '#8f3c30', 700: '#783228',
          800: '#611f18', 900: '#4a1712', 950: '#2e0d0a',
        },
        yellow: {
          50: '#f8efed', 100: '#f3e1dd', 200: '#e8c6bf', 300: '#d7a096',
          400: '#c1786a', 500: '#a6483a', 600: '#8f3c30', 700: '#783228',
          800: '#611f18', 900: '#4a1712', 950: '#2e0d0a',
        },
        orange: {
          50: '#f8efed', 100: '#f3e1dd', 200: '#e8c6bf', 300: '#d7a096',
          400: '#c1786a', 500: '#a6483a', 600: '#8f3c30', 700: '#783228',
          800: '#611f18', 900: '#4a1712', 950: '#2e0d0a',
        },
        blue: {
          50: '#fbfdfb', 100: '#f6f9f6', 200: '#ecefec', 300: '#dfe3df',
          400: '#b6bab5', 500: '#8d918c', 600: '#6b6f6a', 700: '#4a4e49',
          800: '#2f332f', 900: '#0c0f0e', 950: '#060807',
        },
        indigo: {
          50: '#fbfdfb', 100: '#f6f9f6', 200: '#ecefec', 300: '#dfe3df',
          400: '#b6bab5', 500: '#8d918c', 600: '#6b6f6a', 700: '#4a4e49',
          800: '#2f332f', 900: '#0c0f0e', 950: '#060807',
        },
        violet: {
          50: '#fbfdfb', 100: '#f6f9f6', 200: '#ecefec', 300: '#dfe3df',
          400: '#b6bab5', 500: '#8d918c', 600: '#6b6f6a', 700: '#4a4e49',
          800: '#2f332f', 900: '#0c0f0e', 950: '#060807',
        },
        purple: {
          50: '#fbfdfb', 100: '#f6f9f6', 200: '#ecefec', 300: '#dfe3df',
          400: '#b6bab5', 500: '#8d918c', 600: '#6b6f6a', 700: '#4a4e49',
          800: '#2f332f', 900: '#0c0f0e', 950: '#060807',
        },
      },
      fontFamily: {
        sans: [
          '"Plus Jakarta Sans"',
          'system-ui',
          '-apple-system',
          'BlinkMacSystemFont',
          '"Segoe UI"',
          'Roboto',
          'sans-serif',
        ],
        editorial: [
          '"Cormorant Garamond"',
          'Georgia',
          'ui-serif',
          '"Times New Roman"',
          'serif',
        ],
        heading: [
          '"Cormorant Garamond"',
          'Georgia',
          'ui-serif',
          '"Times New Roman"',
          'serif',
        ],
        mono: [
          'ui-monospace',
          'SFMono-Regular',
          'Menlo',
          'Monaco',
          'Consolas',
          '"Liberation Mono"',
          'monospace',
        ],
      },
      boxShadow: {
        // Dashboard "console" (theo ảnh tham chiếu): thẻ phẳng nổi nhẹ trên nền
        // canvas, panel lớn có bóng mềm. Không dùng bóng lớn cho mọi khối —
        // chỉ `panel` cho khối chính và `floating` cho overlay.
        card: '0 1px 2px 0 rgb(32 36 31 / 0.04)',
        cardHover: '0 2px 6px -2px rgb(32 36 31 / 0.06)',
        glass: '0 1px 2px 0 rgb(32 36 31 / 0.03)',
        soft: '0 1px 2px 0 rgb(32 36 31 / 0.05)',
        panel: '0 1px 3px 0 rgb(16 20 18 / 0.06), 0 1px 2px -1px rgb(16 20 18 / 0.04)',
        floating: '0 8px 24px rgb(32 36 31 / 0.08)',
      },
      borderRadius: {
        // Thẻ/panel bo mềm như ảnh tham chiếu. `sm` giữ 4px cho input/nút nhỏ,
        // `md`/`lg` dùng cho thẻ KPI và panel lớn.
        card: '14px',
        panel: '12px',
      },
      fontVariantNumeric: {
        tabular: 'tabular-nums',
      },
    },
  },
};
