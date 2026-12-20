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

# Ngôn ngữ thị giác SmartLogi — "Sổ vận hành" v2

> Bản v2 (2026-12): giữ nguyên **màu** và tỉ lệ **60/30/10** đã đo từ ảnh tham chiếu;
> thay toàn bộ **hình khối, bố cục, kiểu chữ và cách trình bày dữ liệu**.
> File này thay phần "ngôn ngữ thị giác" trong `AGENTS.md` §5 khi làm FE Rust.

## 1. Màu — không đổi

| Vai | Mã | Dùng cho |
|---|---|---|
| paper 60% | canvas `#f6f9f6` · surface `#fbfdfb` · alt `#ecefec` | nền, panel, hàng hover |
| ink 30% | `#0c0f0e` · soft `#6b6f6a` · faint `#7a7e79` | chữ, nút chính, dấu nhấn |
| teal 10% | `#3f6f63` · hover `#355c52` · soft `#dfeae6` | link, focus, 1 điểm dữ liệu |
| hairline | `#dfe3df` · strong `#b6bab5` | mọi đường kẻ |
| danger | `#a6483a` | chỉ lỗi / phá huỷ |
| warning | `#bf7264` | chỉ chờ xử lý |

Tỉ lệ đo trên ảnh gốc: paper 88.4% · ink 4.9% · accent 0.3%. Trong UI thật, "30% ink" là
chữ + CTA + dấu nhấn (không phải mảng đặc), "10% teal" là link/đường/chấm. **Không màu thứ tư.**

Luật mới: teal **không bao giờ** làm nền khối lớn; mỗi màn hình chỉ một điểm teal.

## 2. Ba chế độ — quyết định trước khi vẽ

| Chế độ | Câu hỏi | Dạng |
|---|---|---|
| **ĐỌC** | So sánh, tìm, quét nhiều bản ghi | bảng sổ, danh sách dòng, hai cột, board, biểu đồ, số đầu |
| **LÀM** | Thay đổi trạng thái | hành động trên dòng, drawer, trang form, stepper, thanh hàng loạt |
| **THỂ HIỆN** | Có một câu trả lời cần thấy ngay | statement, băng cảnh báo, timeline, trạng thái rỗng |

Cây quyết định:

```
Có phải vào đây để thay đổi gì đó?
├─ Có  → LÀM  → 1–2 trường: hành động trên dòng · 3–6: drawer · >6: trang form · có trình tự: stepper
└─ Không
   ├─ Một câu trả lời duy nhất? → THỂ HIỆN (statement + bằng chứng)
   └─ So sánh nhiều bản ghi?     → ĐỌC (bảng / list / split / board)
```

Ngân sách mỗi màn hình: **1 vùng chính + 2 vùng phụ**, **1 số lớn**, **1 điểm teal**,
**1 khối ink**. Danh sách không dùng dải KPI; số liệu thuộc đầu trang, không phải trang bảng.

## 3. Hình khối

| Yếu tố | Quy định |
|---|---|
| Bán kính | panel **2px**, input/nút **4px**, chip **3px** |
| Đổ bóng | **không** dùng ở bất kỳ đâu; phân tầng bằng hairline + nền |
| Panel | đường kẻ trên 1px + nhãn 10px; không card lồng card |
| Nhịp dọc | 28–32px giữa khối, 12–16px trong khối |
| Lưới | 12 cột, gutter 16/24, nội dung tối đa 1180px |
| Cột chỉ mục | 28px, mono 10px `ink-faint` (`01`, `02`) cho trang nhiều khối |
| Viền | hairline 1px; đường nhấn trái 2px chỉ cho cảnh báo / dòng chọn |

## 4. Kiểu chữ

| Vai | Quy định |
|---|---|
| Wordmark | Cormorant Garamond 18px + badge portal mono 9px |
| Statement | Cormorant 24–28px, **tối đa 1 câu/site** |
| Tiêu đề trang | Plus Jakarta Sans 20px semibold, tracking −0.02em |
| Eyebrow | mono 10px uppercase tracking 0.16em, có số thứ tự nếu cần |
| Nhãn khối | 10px uppercase tracking 0.14em `ink-faint` |
| Nội dung | 13px / 20px |
| Bảng | 12px; header 10px uppercase; dòng 40px |
| Số | `font-variant-numeric: tabular-nums`; 32px cho số đầu, 13–15px cho số phụ |
| Ngày / tiền | `dd/MM/yyyy HH:mm` · `1.234.567 ₫` |

Cormorant **không** dùng cho tiêu đề trang, tiêu đề khối hay nhãn.

## 5. Header

Hai tầng, không sidebar:

1. **Masthead 52px**: wordmark + badge portal + tên tenant/breadcrumb · ô tìm kiếm 320–420px ·
   chấm realtime + nhãn · chuông · đổi theme · menu tài khoản (tên, vai trò, đăng xuất).
2. **Nav 44px**: 7 nhóm dạng **pill** bo tròn. Mục active = **nền ink, chữ surface**.
   Bấm nhóm mở **mega panel** 2 cột (520px): mô tả nhóm + item kèm một dòng gợi ý.
   Esc/click ngoài để đóng.

`<1200px` gom vào "Thêm"; `<768px` một hàng 48px + sheet toàn màn hình.
Driver dùng nav đáy 4 mục, vùng chạm ≥44px, safe-area.

## 6. Bảng và dữ liệu

- Header dính; 10px uppercase; dòng 40px; không zebra; hover `surface-alt` 120ms.
- Cột identity: mã mono + dòng phụ. Số căn phải. Thời gian căn phải. Trạng thái cố định vị trí.
- Thao tác hiện khi hover/focus, có `aria-label` kèm mã bản ghi.
- Chọn dòng: gạch ink trái 2px + `surface-alt`.
- `<640px`: chuyển thành **dòng xếp** (2 dòng/bản ghi, nhãn lấy từ cột), không cuộn ngang.
- Đếm `1–20 / 600`; sắp xếp mặc định mới nhất trước.
- Trạng thái = chấm 6px + chữ; chip chỉ khi cần nổi.
- Biểu đồ: sparkline 1 đường teal trong số đầu; cột ink nhạt, cột cao nhất teal; không trục rối,
  không animation lặp, không bịa chuỗi khi API không trả.

## 7. Trạng thái dữ liệu (bắt buộc)

- **loading**: 3 dòng hairline tĩnh (không nhấp nháy).
- **rỗng**: tiêu đề + 1 câu + 1 hành động tiếp theo.
- **lỗi**: giữ bộ lọc, thông báo + "Thử lại".
- **có dữ liệu**: đúng dạng đã chọn ở mục 2.

## 8. Chuyển động

Chỉ hover nền 120ms; focus ring 2px `accent/30`. Không scroll-reveal, không đếm số,
không parallax, không gradient, không glass, không icon trang trí trong nội dung.

Ngoại lệ theo ảnh tham chiếu "console dashboard": nav dùng pill; thẻ KPI dùng
`rounded-card` (14px) + `shadow-panel`; panel dùng `rounded-panel` (12px) + `shadow-panel`.
Header dùng `bg-surface`, không blur (blur làm nền tối lộ màu sai).

## 9. Dark mode

**Mặc định là tối.** `data-theme` trên `<html>` + `styles/theme.css` (cùng bộ token, đổi giá trị).
Đổi tức thì, không animation. Mọi component mới phải dùng token (`bg-surface`, `text-ink`,
`border-line`…), không viết màu cứng.

Ba tầng nền tối: canvas `#08090a` · surface `#141618` · surface-alt `#1c1f21`,
hairline `#26292c`. Teal nhạt `#86b3a6` để đủ tương phản trên nền tối.

## 10. Điều cấm

- Card lồng card; 4 card KPI rời; dải KPI trên trang danh sách.
- Nút/ô nhập không có hành động thật; avatar giả; số liệu bịa.
- Copy marketing, câu viết hoa toàn bộ, emoji.
- Bảng cuộn ngang ở màn hình chính.
