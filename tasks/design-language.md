# Ngôn ngữ thị giác SmartLogi — 60/30/10

> Nguồn: 4 ảnh chụp reel "Retail store sales dashboard" người dùng cung cấp (`~/Pictures/Screenshots/2026-12-03 23-44-50 … 23-45-15`).
> Màu **lấy mẫu pixel** từ ảnh, không phải cảm tính. Video có cả light và dark; **bản chuẩn là light**.
> File này thay phần "ngôn ngữ thị giác" trong `AGENTS.md` §5 khi làm FE Rust.

## 1. Số đo thật trên ảnh

Quét vùng dashboard của ảnh light, đếm pixel:

| Vai | Tỉ lệ đo | Ghi chú |
|---|---|---|
| paper (nền + card) | **88.4%** | `#f6f9f6` nền ngoài, `#fbfdfb` card |
| ink (chữ, CTA, nav active) | **4.9%** | `#0c0f0e` — gần đen, ngả xanh |
| accent (teal) | **0.3%** | chỉ ở chart line, progress, chip |
| viền/khác | 6.4% | `#dfe3df` hairline |

Kết luận: 60/30/10 là tỉ lệ **diện tích thiết kế**, không phải 60% khối màu đặc. Paper lấn át;
ink gần như chỉ là chữ; accent cực ít nên mắt chỉ thấy đúng một điểm nhấn mỗi màn.

## 2. Ba màu

```
60%  paper   canvas #f6f9f6 · surface #fbfdfb · surface-alt #ecefec
30%  ink     ink #0c0f0e · ink-soft #6b6f6a · ink-faint #7a7e79
10%  teal    accent #3f6f63 · hover #355c52 · soft #dfeae6
hairline     line #dfe3df · line-strong #b6bab5
```

Ngoại lệ duy nhất: `danger #a6483a` (đất nung) cho lỗi. Chỉ khi có nghĩa, < 2% diện tích.
`warning #c1786a` là đất nung nhạt, cùng họ.

Đã map về hệ này (không sửa 131 chỗ trong markup): `emerald/green/teal/sky/cyan` → teal,
`rose/red/amber/yellow/orange` → đất nung, `blue/indigo/violet/purple` → mực.

## 3. Bố cục nhìn thấy trong ảnh

1. **Top nav ngang**, không sidebar. Còn ~56px, trắng, hairline dưới.
   Trái: logo + tên workspace. Giữa: menu ngang (Dashboard, Sales ▾, Products, Customers,
   Messages ▾, Analytics, Automations). Phải: tìm kiếm, avatar.
2. **Mục đang chọn** = pill **đen đặc**, chữ trắng. Không gạch chân, không xanh.
   Đây là điểm quan trọng nhất: active state dùng ink, không dùng accent.
3. **Page title** lớn bên trái (`Analytics`, `Spring Launch`), phụ đề xám ngay dưới.
   Bên phải: segmented control (Light/Dark) + **một** CTA đen bo tròn (`+ Add product`).
4. **Một hàng KPI 4 ô**, không phải 4 card rời: chỉ số 24–28px, nhãn 10px uppercase tracking,
   sparkline nhỏ dưới số. Không icon, không khung nổi.
5. **Khối lớn bên dưới** chia 2/3 + 1/3: chart đường lớn bên trái, panel danh sách bên phải.
   Card **phẳng**, chỉ hairline, radius 10–12px, không shadow.
6. **Bảng/list**: header 10–11px uppercase tracking, dòng 36–44px, hairline, không zebra.
7. **Chip trạng thái**: nền tint rất nhạt (`#ecefec` / `#dfeae6`) + chữ đậm, radius 6px,
   **không** phải pill tròn, không icon.

## 4. Hiệu ứng (từ ảnh chụp code trong video)

Video có đoạn code kiểu:

```js
const root = document.documentElement;
const theme = getCookie('theme');
root.dataset.theme = theme || 'light';
// height map: -Math.max(4, innerHeight / 10)
let end = Math.max(4, innerHeight / 10) - 1;
```

Nghĩa là: **chuyển theme bằng `data-theme` trên `<html>`**, lưu bằng cookie/localStorage;
không có animation khi đổi theme (đổi tức thì). Đây là kỹ thuật cần chép, không phải chép màu.

Hiệu ứng chấp nhận được (đúng tinh thần ảnh):
- Hover dòng bảng: đổi `bg-surface-alt`, 120ms.
- Focus: ring 2px `accent/30`.
- Chart line vẽ dần khi mount (1 lần, 400ms), không lặp.
- Số KPI không đếm chạy (ảnh tĩnh, không có bằng chứng); bỏ để tránh màu mè.

Không dùng: gradient, glass, blur, parallax, scroll-reveal, shadow lớn, pill CTA, icon trang trí.

## 5. Dark mode

Video có dark mode. Không làm ở lượt này: `prefers-color-scheme` + cờ `data-theme` sẽ thêm
biến thể cho mọi component, nhân đôi khối lượng review. Ghi nhận là việc sau cutover.
