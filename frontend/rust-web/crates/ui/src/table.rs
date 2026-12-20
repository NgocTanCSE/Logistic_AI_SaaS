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

//! Bảng và 4 trạng thái dữ liệu.
//!
//! Chỉ có **một** component bảng: [`DataTable`]. Nó render `<table>` ở `≥sm` và
//! chuyển thành **dòng xếp** ở `<sm` — yêu cầu `AGENTS.md` §5 ("`<640px` chuyển
//! thành dòng xếp, không cuộn ngang"). Bản `Table` cũ (chỉ `overflow-x-auto`,
//! không xếp) đã bị xoá: nó khiến 4 cột bị bóp vào 390px và mã đơn xuống dòng
//! giữa chừng, và mọi trang đã chuyển sang `DataTable`.
//!
//! Trạng thái tải / rỗng / lỗi dùng [`LoadingRows`](crate::LoadingRows),
//! [`EmptyState`](crate::EmptyState), [`ErrorState`](crate::ErrorState) — chúng
//! render đúng ngữ cảnh (không phải `<tr>`), theo `AGENTS.md` §7.

use leptos::prelude::*;

/// Mô tả một cột: nhãn + class responsive.
///
/// Cần kiểu này thay vì `&str` thuần vì cột phụ (SĐT, COD, ngày tạo) phải ẩn
/// ở mobile — và `<th>` phải ẩn cùng `<td>`, nếu không header lệch cột.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Column {
    pub label: &'static str,
    /// Class thêm cho cả `<th>` và `<td>`. Dùng `hidden sm:table-cell` cho cột phụ.
    pub class: &'static str,
}

impl Column {
    pub const fn always(label: &'static str) -> Self {
        Self { label, class: "" }
    }

    /// Ẩn dưới `sm` (640px).
    pub const fn from_sm(label: &'static str) -> Self {
        Self {
            label,
            class: "hidden sm:table-cell",
        }
    }

    /// Ẩn dưới `lg` (1024px) — cho cột ít quan trọng nhất.
    pub const fn from_lg(label: &'static str) -> Self {
        Self {
            label,
            class: "hidden lg:table-cell",
        }
    }

    /// Ẩn dưới `xl` (1280px) — cột ngày/giờ ít quan trọng trên laptop hẹp.
    pub const fn from_xl(label: &'static str) -> Self {
        Self {
            label,
            class: "hidden xl:table-cell",
        }
    }

    /// Cột identity: cột đầu tiên, mã nghiệp vụ (không ẩn ở mọi màn hình).
    /// Ở mobile, cell này làm tiêu đề dòng trong dạng xếp.
    pub const fn identity(label: &'static str) -> Self {
        Self { label, class: "" }
    }

    /// Cột căn phải (không phải số): tên, trạng thái…
    pub const fn right(label: &'static str) -> Self {
        Self {
            label,
            class: "text-right",
        }
    }

    /// Cột số: căn phải + `tabular-nums` để chữ số xếp hàng khi lật trang.
    pub const fn num(label: &'static str) -> Self {
        Self {
            label,
            class: "text-right tabular-nums",
        }
    }
}

/// Chia danh sách thành trang. Trả `(trang hiện tại, tổng số trang)`.
///
/// Tách khỏi component để test được mà không cần DOM.
pub fn paginate<T: Clone>(rows: &[T], page: usize, per_page: usize) -> (Vec<T>, usize) {
    let per_page = per_page.max(1);
    let total_pages = rows.len().div_ceil(per_page).max(1);
    let page = page.clamp(1, total_pages);
    let start = (page - 1) * per_page;
    let end = (start + per_page).min(rows.len());

    (rows[start..end].to_vec(), total_pages)
}

/// Tổng số trang của một danh sách. `0` khi chưa có bản ghi.
///
/// Tách khỏi component để `PaginationInfo` và test dùng chung một công thức.
pub fn page_count(total: usize, per_page: usize) -> usize {
    if total == 0 || per_page == 0 {
        return 0;
    }
    total.div_ceil(per_page)
}

/// Khoảng bản ghi hiển thị của một trang: `(đầu, cuối)`. Dùng cho chuỗi
/// "1–20 / 600" — bản ghi mới nhất trước, phân trang xử lý ở tầng handler.
///
/// Trả `None` khi không có gì để hiển thị (total = 0 hoặc trang vượt quá).
pub fn page_range(page: usize, per_page: usize, total: usize) -> Option<(usize, usize)> {
    if total == 0 || per_page == 0 {
        return None;
    }
    let page = page.max(1);
    let start = (page - 1) * per_page + 1;
    if start > total {
        return None;
    }
    let end = (page * per_page).min(total);
    Some((start, end))
}

/// Thanh công cụ của bảng: ô tìm kiếm + bộ lọc + nút tạo cùng một hàng,
/// tự xuống dòng ở mobile. Nội dung do caller đặt (dùng `SearchInput`,
/// `SegmentedFilter`, `Button`).
#[component]
pub fn TableToolbar(children: Children) -> impl IntoView {
    view! {
        <div class="flex flex-wrap items-center gap-3 py-3">
            {children()}
        </div>
    }
}

/// Bộ lọc dạng segmented (chip chữ): active = nền ink + chữ paper, không
/// pill. `options` là `(value, label)`.
#[component]
pub fn SegmentedFilter(
    #[prop(into)] options: Vec<(String, String)>,
    #[prop(into)] value: Signal<String>,
    on_change: Callback<String>,
) -> impl IntoView {
    view! {
        <Segmented options=options value=value on_change=on_change />
    }
}

/// Bộ lọc segmented dùng chung, định nghĩa ở `controls.rs`.
use crate::controls::Segmented;

/// Bảng sổ "Sổ vận hành": header dính, hover `surface-alt`, dòng chọn có
/// gạch ink 2px bên trái.
///
/// Responsive: ở **≥sm** (640px) là `<table>` thật, header dính (`sticky
/// top-0`); ở **<sm** chuyển sang **dòng xếp** (`<ul>`): cell đầu tiên (cột
/// identity) làm tiêu đề, các cell còn lại lặp thành cặp "nhãn: giá trị"
/// theo thứ tự `columns` — không cuộn ngang, không column-hop giữa header
/// và mobile.
///
/// Lưu ý kiểu `rows`: `AnyView` (tachys 0.2.x) **không implement `Clone`**,
/// nên không thể render cùng một view ở cả hai nhánh desktop + mobile.
/// Do đó mỗi cell là `ChildrenFn` (`Arc<dyn Fn() -> AnyView>`, clone được):
/// caller tạo view mới mỗi lần gọi. Gọi cell ở cả hai nhánh = gọi closure
/// hai lần, vẫn ổn vì mỗi lần tạo view mới.
#[component]
pub fn DataTable(
    /// Mô tả cột. Cột đầu tiên luôn là identity (hiển thị làm tiêu đề dòng ở
    /// mobile). `Column::num` cho cột tiền/số.
    columns: Vec<Column>,
    /// Mỗi dòng = một `Vec` cell; độ dài phải khớp `columns`.
    rows: Vec<Vec<ChildrenFn>>,
    /// Click dòng chọn; dòng có gạch ink bên trái + nền `surface-alt`.
    #[prop(optional)]
    on_row_click: Option<Callback<usize>>,
) -> impl IntoView {
    let labels: Vec<&'static str> = columns.iter().map(|column| column.label).collect();
    let classes: Vec<&'static str> = columns.iter().map(|column| column.class).collect();
    let clickable = on_row_click.is_some();
    let selected = RwSignal::new(None::<usize>);

    let headers = columns
        .iter()
        .map(|column| {
            view! {
                <th class=format!(
                    "whitespace-nowrap px-3 py-2.5 text-left text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint first:pl-0 last:pr-0 {}",
                    column.class,
                )>{column.label}</th>
            }
        })
        .collect_view();

    let body = rows
        .iter()
        .enumerate()
        .map(|(row_index, cells)| {
            let click = on_row_click;
            let row_selected = selected;
            let is_selected = move || row_selected.with(|picked| *picked == Some(row_index));
            let row_class = move || {
                let base = "border-l-2 text-[13px] transition-colors";
                if !clickable {
                    return format!("{base} border-transparent");
                }
                if is_selected() {
                    format!("{base} cursor-pointer border-ink bg-surface-alt")
                } else {
                    format!("{base} cursor-pointer border-transparent hover:bg-surface-alt")
                }
            };
            view! {
                <tr
                    class=row_class
                    data-selected=move || is_selected().to_string()
                    on:click=move |_| {
                        if let Some(callback) = click {
                            selected.update(|picked| *picked = Some(row_index));
                            callback.run(row_index);
                        }
                    }
                >
                    {cells
                        .iter()
                        .enumerate()
                        .map(|(cell_index, render)| {
                            let cell_class = format!(
                                "px-3 py-3 align-middle first:pl-0 last:pr-0 {}",
                                classes.get(cell_index).copied().unwrap_or(""),
                            );
                            view! { <td class=cell_class>{render()}</td> }
                        })
                        .collect_view()}
                </tr>
            }
        })
        .collect_view();

    // Mobile <sm: dòng xếp. Tiêu đề mỗi bản ghi là cell đầu (identity);
    // còn lại lặp theo nhãn `columns`. Thứ tự đọc: trên → dưới, trái →
    // phải, giống thứ tự cột ở desktop.
    let mobile_rows = rows
        .iter()
        .enumerate()
        .map(|(row_index, cells)| {
            let click = on_row_click;
            let row_selected = selected;
            let is_selected = move || row_selected.with(|picked| *picked == Some(row_index));
            let row_class = move || {
                let base = "sl-row flex flex-col gap-y-1.5 border-b border-l-2 px-4 py-3 text-[13px] last:border-b-0";
                if !clickable {
                    return format!("{base} border-transparent");
                }
                if is_selected() {
                    format!("{base} cursor-pointer border-ink bg-surface-alt")
                } else {
                    format!("{base} cursor-pointer border-transparent hover:bg-surface-alt")
                }
            };
            let pairs = cells
                .iter()
                .enumerate()
                .skip(1)
                .map(|(index, render)| {
                    let label = labels.get(index).copied().unwrap_or("");
                    let cell_view = render();
                    view! {
                        <div class="flex items-baseline gap-1.5 text-[12px]">
                            <span class="shrink-0 font-mono text-[10px] text-ink-faint">
                                {label}:
                            </span>
                            <span class="text-ink">{cell_view}</span>
                        </div>
                    }
                })
                .collect_view();

            let title_view = cells.first().map(|render| render());
            let on_click = move |_| {
                if let Some(callback) = click {
                    selected.update(|picked| *picked = Some(row_index));
                    callback.run(row_index);
                }
            };
            view! {
                <li class=row_class on:click=on_click>
                    {title_view.map(|view| view! {
                        <span class="block font-medium text-ink text-[12px]">{view}</span>
                    })}
                    <div class="flex flex-wrap gap-x-4 gap-y-1">{pairs}</div>
                </li>
            }
        })
        .collect_view();

    view! {
        // Desktop cuộn ngang trong khung riêng; mobile <sm đã chuyển sang dòng
        // xếp nên không bao giờ tràn ngang (AGENTS §5).
        <div class="-mx-4 overflow-x-auto px-4 sm:mx-0 sm:px-0">
            <table class="hidden w-full border-collapse text-[13px] sm:table">
                <thead class="sticky top-0 z-10 border-b border-line-strong bg-surface">
                    <tr>{headers}</tr>
                </thead>
                <tbody class="divide-y divide-line">{body}</tbody>
            </table>
            <ul class="sl-row-list divide-y divide-line border-t border-line sm:hidden">{mobile_rows}</ul>
        </div>
    }
}

/// Phân trang tối giản mới: hiện khoảng bản ghi "1–20 / 600" + nút
/// Trước/Sau. Không liệt kê số trang — người vận hành không nhảy trang.
#[component]
pub fn PaginationInfo(
    #[prop(default = 1)] page: usize,
    #[prop(default = 20)] per_page: usize,
    #[prop(default = 0)] total: usize,
    on_change: Callback<usize>,
) -> impl IntoView {
    let Some((start, end)) = page_range(page, per_page, total) else {
        return ().into_any();
    };
    let pages = page_count(total, per_page).max(1);
    let current = page.clamp(1, pages);

    let previous = on_change;
    let next = on_change;
    let previous_title = if page <= 1 {
        "Đang ở trang đầu"
    } else {
        "Trang trước"
    };
    let next_title = if end >= total {
        "Đã ở cuối danh sách"
    } else {
        "Trang sau"
    };

    view! {
        <nav class="mt-4 flex flex-wrap items-center justify-between gap-2 border-t border-line pt-4 text-[12px]">
            <button
                type="button"
                class="h-9 rounded-[9px] border border-line bg-surface px-3 text-[12px] font-medium text-ink-soft transition-colors disabled:opacity-40 enabled:hover:bg-surface-alt"
                disabled={page <= 1}
                title=previous_title
                on:click=move |_| previous.run(page.saturating_sub(1).max(1))
            >
                "Trước"
            </button>
            <span class="flex flex-col items-center gap-0.5 text-center sm:flex-row sm:gap-2">
                <span class="tabular-nums font-medium text-ink">
                    {format!("Trang {current}/{pages}")}
                </span>
                <span class="tabular-nums text-ink-faint">
                    {format!("{start}–{end} / {total}")}
                </span>
            </span>
            <button
                type="button"
                class="h-9 rounded-[9px] border border-line bg-surface px-3 text-[12px] font-medium text-ink-soft transition-colors disabled:opacity-40 enabled:hover:bg-surface-alt"
                disabled={end >= total}
                title=next_title
                on:click=move |_| next.run(page + 1)
            >
                "Sau"
            </button>
        </nav>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paginate_splits_into_full_pages() {
        let rows: Vec<u32> = (1..=25).collect();

        let (first, pages) = paginate(&rows, 1, 12);
        assert_eq!(pages, 3);
        assert_eq!(first.len(), 12);
        assert_eq!(first[0], 1);

        let (last, _) = paginate(&rows, 3, 12);
        assert_eq!(last.len(), 1);
        assert_eq!(last[0], 25);
    }

    #[test]
    fn paginate_clamps_out_of_range_page() {
        let rows: Vec<u32> = (1..=5).collect();

        let (page, pages) = paginate(&rows, 99, 12);
        assert_eq!(pages, 1);
        assert_eq!(page, vec![1, 2, 3, 4, 5]);

        let (page_zero, _) = paginate(&rows, 0, 12);
        assert_eq!(page_zero.len(), 5);
    }

    #[test]
    fn paginate_handles_empty_list_without_panicking() {
        let rows: Vec<u32> = Vec::new();
        let (page, pages) = paginate(&rows, 1, 12);
        assert!(page.is_empty());
        assert_eq!(pages, 1);
    }

    #[test]
    fn paginate_treats_zero_per_page_as_one() {
        let rows = vec![1, 2, 3];
        let (page, pages) = paginate(&rows, 2, 0);
        assert_eq!(pages, 3);
        assert_eq!(page, vec![2]);
    }

    #[test]
    fn page_range_shows_first_page_span() {
        // "1–20 / 600": trang 1, 20 bản ghi/trang, tổng 600.
        assert_eq!(page_range(1, 20, 600), Some((1, 20)));
        assert_eq!(page_range(2, 20, 600), Some((21, 40)));
    }

    #[test]
    fn page_range_clamps_last_page_to_total() {
        // Trang cuối không vượt tổng: "581–600 / 600", không "581–600 / 600".
        assert_eq!(page_range(30, 20, 600), Some((581, 600)));
        // Trang vượt quá → None, component không render phân trang lạ.
        assert_eq!(page_range(31, 20, 600), None);
    }

    #[test]
    fn page_range_handles_empty_and_zero_per_page() {
        assert_eq!(page_range(1, 20, 0), None);
        assert_eq!(page_range(1, 0, 100), None);
        // Trang 0 được chặn về 1.
        assert_eq!(page_range(0, 20, 100), Some((1, 20)));
    }

    #[test]
    fn page_count_rounds_up_and_handles_empty() {
        assert_eq!(page_count(0, 20), 0);
        assert_eq!(page_count(1, 20), 1);
        assert_eq!(page_count(20, 20), 1);
        assert_eq!(page_count(21, 20), 2);
        assert_eq!(page_count(60, 20), 3);
        assert_eq!(page_count(10, 0), 0);
    }

    #[test]
    fn column_num_uses_tabular_nums_and_right_align() {
        // Cột số phải căn phải + tabular-nums để các chữ số xếp hàng khi
        // lật trang phân trang — nếu thiếu tabular-nums, cột tiền rung lắc.
        let num = Column::num("COD");
        assert!(num.class.contains("text-right"));
        assert!(num.class.contains("tabular-nums"));

        let right = Column::right("Trạng thái");
        assert!(right.class.contains("text-right"));
        assert!(!right.class.contains("tabular-nums"));

        let identity = Column::identity("Mã đơn");
        assert!(identity.class.is_empty());
    }
}
