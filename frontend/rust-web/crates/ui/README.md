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

# crates/ui — primitive "Sổ vận hành"

Bộ primitive chung cho 4 portal (tenant, customer, pack, admin, driver).
Port từ UI kit bản Next cũ (`editorial.rs`, `table.rs`, `controls.rs`,
`toast.rs`, `tone.rs` — giữ nguyên export cũ) + bộ mới cho thiết kế
"Sổ vận hành" (P1). Màu 60/30/10: paper `#f6f9f6` · ink `#0c0f0e` ·
teal `#3f6f63`.

## Quy ước ba chế độ (bắt buộc khi dùng)

Mỗi khối chỉ ở **một** chế độ, ghi lý do bằng comment đầu file:

| Chế độ | Dùng khi | Primitive |
|---|---|---|
| **ĐỌC** | cần xem/so sánh/quét | `DataTable`, `Panel`, `DefinitionList`, `Table` (cũ), `Timeline` |
| **LÀM** | thay đổi trạng thái | `Button`, `Input`, `Select`, `Checkbox`, `Textarea`, `SearchInput`, `Drawer`, `ConfirmDialog`, `Menu`, `Segmented(Filter)` |
| **THỂ HIỆN** | biết ngay tình hình | `StatRow`, `Sparkline`, `BarSeries`, `ProgressRail`, `StatusDot`, `StatusChip`, `LoadingRows`, `EmptyState`, `ErrorState`, `PartialBanner`, `ContextLine`, `PageBar` |

Giới hạn mỗi màn hình: 1 vùng chính + 2 phụ, **1 số lớn 32px**, 1 điểm
teal, 1 khối ink đặc. Không card lồng card, không shadow, không pill,
không icon trang trí, không emoji.

## API

### page.rs — đầu trang
```rust
PageBar {
    title: String,                    // sans 20px semibold (không serif)
    eyebrow: String,                  // mono 10px ink-faint, có số thứ tự "01"
    description: String,
    actions: Option<AnyView>,         // action rail bên phải
    meta: Option<AnyView>,            // dòng phụ dưới action rail
}
ContextLine { items: Vec<(String, String)> }  // "Kho: Hà Nội · Trạng thái: Đang giao", hairline trên/dưới
```

### panel.rs — khối nội dung
```rust
Panel { title, label, index: Option<String>, action: Option<AnyView>, children }
    // border-top 1px, radius 2px, không card lồng card
DefinitionList { items: Vec<(String, String)> } // nhãn trái 11px / giá trị phải 13px, hairline mỗi dòng
KeyValueStrip { items: Vec<(String, String)> }  // dải ngang, chia hairline dọc, wrap ở mobile
```

### data.rs — chỉ số
```rust
Stat::new(label, value)              // + .with_unit() .with_delta() .with_tone() .headline(bool)
StatRow { stats: Vec<Stat> }         // số đầu tiên (hoặc headline) = 32px, còn lại 15px tabular-nums
Sparkline { points: Vec<f64> }       // SVG 1 đường teal, không trục/animation
BarSeries { points: Vec<(String, f64)> } // cột ink-faint, cao nhất teal, nhãn 10px
ProgressRail { value: f64, max: f64 }   // 2px, teal, không bo tròn
```

### table.rs — bảng sổ
```rust
Column::identity(label)   // cột đầu = mã, làm tiêu đề dòng ở mobile
Column::right(label)      // căn phải
Column::num(label)        // căn phải + tabular-nums (tiền, số lượng)
Column::always/from_sm/from_lg(label)  // cũ, giữ nguyên

DataTable {
    columns: Vec<Column>,
    rows: Vec<Vec<ChildrenFn>>,      // mỗi cell là closure tạo view (AnyView không Clone)
    on_row_click: Option<Callback<usize>>,
}
// ≥sm: <table> thật, header dính (sticky top-0), hover surface-alt,
// dòng chọn: gạch ink 2px trái. <sm: dòng xếp (identity trên, "nhãn: giá
// trị" dưới), KHÔNG cuộn ngang.

TableToolbar { children }             // search + lọc + nút tạo, wrap ở mobile
SegmentedFilter { options: Vec<(String,String)>, value: Signal<String>, on_change: Callback<String> }
PaginationInfo { page, per_page, total, on_change } // "1–20 / 600" + Trước/Sau
paginate(rows, page, per_page)       // cũ, giữ nguyên
page_range(page, per_page, total)    // -> Option<(usize, usize)>, dùng trong PaginationInfo
```

### states.rs — 4 trạng thái dữ liệu
```rust
LoadingRows { columns: usize, rows: usize }   // mặc định 4 cột × 3 dòng hairline tĩnh (không pulse)
EmptyState { title, description, action: Option<AnyView> }
ErrorState { message, on_retry, retry_label }  // "Thử lại"
PartialBanner { tone: StatusTone, children }   // gạch 2px trái theo tone, không nền đậm
```

### dialog.rs — drawer / xác nhận
```rust
Drawer { open: Signal<bool>, title, on_close: Callback<()>, children }   // native <dialog>, 480px, mobile full
ConfirmDialog { open: Signal<bool>, title, message, confirm_label, tone, on_confirm, on_cancel }
    // tone Danger mặc định; nút nguy hiểm luôn là hành động THỨ HAI
```

**`open` là `Signal<bool>`, không phải `bool`.** Viết `open=signal.get()` cho
đúng; nếu prop là `bool` thì giá trị chỉ đọc một lần lúc mount (thường là
`false`) và drawer không bao giờ mở. `Signal` có `From<bool>` nên `open=true`
vẫn dùng được cho hộp luôn hiện.
Dùng `web_sys::HtmlDialogElement::show_modal` → **Esc, focus trap,
backdrop click-đóng có sẵn**. Backdrop: `::backdrop` tô mờ ink, không
blur (CSS nằm trong component).

### timeline.rs
```rust
TimelineItem::new(time, title, detail, tone).now()  // .now() = mốc hiện tại (chấm teal + nhãn)
Timeline { items: Vec<TimelineItem> }               // dọc, đường 1px, chấm 6px
```

### controls.rs — form controls
```rust
Button { variant, size: ButtonSize (Md|Sm, mặc định Md), disabled, on_click, children }
Input { id, label, type_, value, placeholder, disabled, error, on_input }
Textarea { id, label, value, disabled, error, on_input }
Select { id, label, value, disabled, options: Vec<(String,String)>, on_change }
Checkbox { id, label, checked, on_change: Callback<bool> }
SearchInput { id, value, placeholder ("Tìm kiếm"), disabled, on_input, aria_label }
Segmented { options, value: Signal<String>, on_change }  // chip chữ, wrap; active nền ink + chữ paper
Menu { label, children }                            // <details> dropdown chữ; đóng bằng Esc / click ngoài
Modal { open, title, on_close, children }           // cũ + Esc + focus khi mở
```

### status.rs — trạng thái
```rust
StatusDot { tone }        // chấm 6px
StatusChip { tone, children }  // chip tint radius 3px — chỉ khi cần nổi
// Giữ: StatusLabel (editorial.rs), order_status_tone / order_status_label (tone.rs)
```

### tone.rs — màu theo ý nghĩa
`StatusTone::{Neutral,Success,Warning,Danger,Info}`: `dot_class()`,
`text_class()`, `chip_class()`, `border_class()` (mới, dùng PartialBanner).

## Ví dụ (trang danh sách)

```rust
view! {
    <PageBar
        title="Đơn hàng"
        eyebrow="02 · VẬN HÀNH"
        description="Tất cả đơn của tenant này, mới nhất trước."
        actions=view! { <Button size=ButtonSize::Sm>"Tạo đơn"</Button> }.into_any()
    />
    <TableToolbar>
        <SearchInput id="q" value=q on_input=Callback::new(move |v| set_q.set(v)) />
        <SegmentedFilter options=status_options value=Signal::derive(move || status.get()) on_change=Callback::new(move |v| set_status.set(v)) />
        <Button size=ButtonSize::Sm variant=ButtonVariant::Secondary>"Nhập hàng loạt"</Button>
    </TableToolbar>
    <DataTable columns=columns rows=rows on_row_click=Callback::new(move |i| open_detail(i)) />
    <PaginationInfo page=page per_page=20 total=total on_change=Callback::new(move |p| set_page.set(p)) />
}
```

## Ghi chú cho T2–T4

- `AnyView` (tachys 0.2.x) **không implement `Clone`** → cell của
  `DataTable` là `ChildrenFn` (`Arc<dyn Fn() -> AnyView>`), gọi lại được
  ở cả hai nhánh desktop + mobile.
- Tailwind class mới (`rounded-sm`, `rounded-[3px]`, `data-[selected]:…`,
  `bg-ink-faint`…) cần `scripts/tailwind.sh` sinh lại CSS trước khi chạy
  — main agent làm ở đợt sau, không tự chạy.
- `drawer`/`dialog` chỉ style `::backdrop` qua `<style>` inline trong
  component; không dùng blur.
- `editorial.rs` giữ nguyên làm wrapper tạm; `MetricBand` **không** dùng
  ở trang danh sách nữa (theo kế hoạch §5.1).
