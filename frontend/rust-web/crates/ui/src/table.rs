//! Bảng và 4 trạng thái dữ liệu.
//!
//! `TableState` render `<tr>` cho mọi trạng thái để không làm vỡ layout của
//! `<table>` khi đang tải / rỗng / lỗi. Đây là yêu cầu của `AGENTS.md` §7:
//! mọi bảng phải có đủ loading, rỗng, lỗi, có dữ liệu.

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
}

/// Bảng mật độ cao: header 10px uppercase tracking, dòng 36px, hairline, không zebra.
#[component]
pub fn Table(columns: Vec<Column>, children: Children) -> impl IntoView {
    let headers = columns
        .into_iter()
        .map(|column| {
            view! {
                <th class=format!(
                    "whitespace-nowrap px-3 py-2 text-left text-[10px] font-semibold uppercase tracking-[0.14em] text-ink-faint first:pl-0 last:pr-0 {}",
                    column.class,
                )>{column.label}</th>
            }
        })
        .collect_view();

    view! {
        // Cuộn ngang khi bảng rộng hơn container.
        <div class="-mx-4 overflow-x-auto px-4 sm:mx-0 sm:px-0">
            <table class="w-full border-collapse text-[12px]">
                <thead class="border-b border-line-strong">
                    <tr>{headers}</tr>
                </thead>
                <tbody class="divide-y divide-line">{children()}</tbody>
            </table>
        </div>
    }
}

/// Trạng thái tải / rỗng / lỗi cho `<tbody>`. Luôn render `<tr>`.
///
/// Toàn bộ nhánh đọc signal bên trong một closure để UI cập nhật khi trạng
/// thái đổi — dùng `get_untracked()` ở đây sẽ khiến bảng đứng hình ở trạng
/// thái đầu tiên.
#[component]
pub fn TableState(
    #[prop(default = 4)] col_span: usize,
    #[prop(optional, into)] loading: Signal<bool>,
    #[prop(optional, into)] empty: Signal<bool>,
    #[prop(optional, into)] error: Signal<String>,
    #[prop(optional, into)] empty_title: Signal<String>,
    #[prop(optional, into)] empty_description: Signal<String>,
    #[prop(optional, into)] retry_label: Signal<String>,
    #[prop(optional)] on_retry: Option<Callback<()>>,
    // `ChildrenFn` (Fn, không phải FnOnce) vì nhánh dữ liệu phải render lại
    // mỗi lần trạng thái đổi.
    children: ChildrenFn,
) -> impl IntoView {
    let span = col_span.to_string();
    let rows = StoredValue::new(children);

    view! {
        {move || {
            if loading.get() {
                return (0..4)
                    .map(|_| {
                        view! {
                            <tr class="h-9">
                                <td colspan=span.clone() class="px-3 py-2">
                                    <div class="h-3 w-full animate-pulse rounded-sm bg-surface-alt"></div>
                                </td>
                            </tr>
                        }
                    })
                    .collect_view()
                    .into_any();
            }

            let message = error.get();
            if !message.is_empty() {
                let label = {
                    let custom = retry_label.get();
                    if custom.is_empty() {
                        "Thử lại".to_string()
                    } else {
                        custom
                    }
                };
                return view! {
                    <tr>
                        <td colspan=span.clone() class="px-3 py-10 text-center">
                            <div role="alert" class="mx-auto flex max-w-md flex-col items-center gap-2">
                                <strong class="text-[12px] font-semibold text-danger">
                                    "Không tải được dữ liệu"
                                </strong>
                                <span class="text-[12px] text-ink-soft">{message}</span>
                                {on_retry.map(|callback| view! {
                                    <button
                                        type="button"
                                        class="mt-1 rounded-md border border-line-strong px-3 py-1.5 text-[11px] font-medium text-ink hover:bg-surface-alt"
                                        on:click=move |_| callback.run(())
                                    >
                                        {label.clone()}
                                    </button>
                                })}
                            </div>
                        </td>
                    </tr>
                }
                .into_any();
            }

            if empty.get() {
                let title = {
                    let custom = empty_title.get();
                    if custom.is_empty() {
                        "Chưa có dữ liệu".to_string()
                    } else {
                        custom
                    }
                };
                let description = {
                    let custom = empty_description.get();
                    if custom.is_empty() {
                        "Dữ liệu sẽ hiển thị ở đây khi có.".to_string()
                    } else {
                        custom
                    }
                };
                return view! {
                    <tr>
                        <td colspan=span.clone() class="px-3 py-10 text-center">
                            <strong class="block text-[12px] font-semibold text-ink">{title}</strong>
                            <span class="mt-1 block text-[11px] text-ink-soft">{description}</span>
                        </td>
                    </tr>
                }
                .into_any();
            }

            rows.with_value(|render| render())
        }}
    }
}

/// Phân trang tối giản: chỉ hiện khi có nhiều hơn một trang.
#[component]
pub fn Pagination(
    #[prop(default = 1)] page: usize,
    #[prop(default = 1)] total_pages: usize,
    on_change: Callback<usize>,
) -> impl IntoView {
    if total_pages <= 1 {
        return ().into_any();
    }

    let previous = on_change;
    let next = on_change;
    let _ = &next;

    view! {
        <nav class="mt-3 flex items-center justify-between border-t border-line pt-3 text-[11px]">
            <button
                type="button"
                class="rounded-md border border-line px-2.5 py-1 font-medium text-ink-soft disabled:opacity-40 enabled:hover:bg-surface-alt"
                disabled={page <= 1}
                on:click=move |_| previous.run(page.saturating_sub(1).max(1))
            >
                "Trước"
            </button>
            <span class="tabular-nums text-ink-faint">
                {format!("Trang {page} / {total_pages}")}
            </span>
            <button
                type="button"
                class="rounded-md border border-line px-2.5 py-1 font-medium text-ink-soft disabled:opacity-40 enabled:hover:bg-surface-alt"
                disabled={page >= total_pages}
                on:click=move |_| next.run((page + 1).min(total_pages))
            >
                "Sau"
            </button>
        </nav>
    }
    .into_any()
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
}
