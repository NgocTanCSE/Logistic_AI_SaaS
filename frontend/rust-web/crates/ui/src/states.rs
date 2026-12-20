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

//! Bốn trạng thái của mọi bảng/danh sách — chế độ ĐỌC | THỂ HIỆN.
//!
//! Theo AGENTS.md §7: mọi bảng đủ loading, rỗng, lỗi, có dữ liệu. Loading là
//! 3 dòng hairline **tĩnh** (không pulse nhấp nháy — chế độ đọc cần tĩnh);
//! rỗng có bước tiếp theo; lỗi có "Thử lại".

use leptos::prelude::*;

use crate::controls::Button;
use crate::controls::ButtonVariant;
use crate::tone::StatusTone;

/// Loading: `rows` dòng (mặc định 3) chỉ kẻ hairline, nội dung là khối ấu
/// tĩnh — không `animate-pulse`.
#[component]
pub fn LoadingRows(
    /// Số cột ấu mỗi dòng (≥1).
    #[prop(default = 4)]
    columns: usize,
    /// Số dòng ấu (mặc định 3).
    #[prop(default = 3)]
    rows: usize,
) -> impl IntoView {
    let cols = columns.max(1);
    let lines = (0..rows.max(1))
        .map(|_| {
            let placeholders = (0..cols)
                .map(|_| view! { <div class="sl-skeleton h-3 flex-1 rounded-[4px] bg-surface-alt/80"></div> })
                .collect_view();
            view! {
                <div class="flex items-center gap-3 border-b border-line px-4 py-4 last:border-b-0">
                    {placeholders}
                </div>
            }
        })
        .collect_view();

    view! { <div>{lines}</div> }
}

/// Rỗng: tiêu đề + 1 câu + 1 hành động (bước tiếp theo). Không để trống.
#[component]
pub fn EmptyState(
    #[prop(into)] title: String,
    #[prop(into)] description: String,
    #[prop(optional)] action: Option<AnyView>,
) -> impl IntoView {
    view! {
        <div class="sl-page-enter mx-auto flex max-w-md flex-col items-center gap-2 px-6 py-12 text-center">
            <span class="mb-1 h-1 w-8 rounded-full bg-line-strong" aria-hidden="true"></span>
            <strong class="text-[16px] font-semibold text-ink">{title}</strong>
            <span class="text-[13px] leading-5 text-ink-soft">{description}</span>
            {action.map(|node| view! { <div class="mt-2">{node}</div> })}
        </div>
    }
}

/// Lỗi: giữ thông tin lỗi + "Thử lại". Caller giữ bộ lọc ở phía trên.
#[component]
pub fn ErrorState(
    #[prop(into)] message: String,
    on_retry: Callback<()>,
    #[prop(optional, into, default = "Thử lại".to_string())] retry_label: String,
) -> impl IntoView {
    view! {
        <div role="alert" class="sl-page-enter mx-auto flex max-w-md flex-col items-center gap-3 px-6 py-12 text-center">
            <strong class="text-[15px] font-semibold text-danger">
                "Không tải được dữ liệu"
            </strong>
            <span class="text-[13px] leading-5 text-ink-soft">{message}</span>

            <Button
                variant=ButtonVariant::Secondary
                on_click=on_retry
            >
                {retry_label}
            </Button>
        </div>
    }
}

/// Băng thông báo một phần (một số dòng lỗi/trễ trong danh sách vẫn hiển thị).
/// Chỉ có gạch 2px bên trái theo tone — không nền đậm.
#[component]
pub fn PartialBanner(
    #[prop(default = StatusTone::Warning)] tone: StatusTone,
    children: Children,
) -> impl IntoView {
    view! {
        <div
            class=format!(
                "flex items-start gap-2.5 rounded-r-[8px] border-l-2 {} bg-surface px-4 py-3 text-[13px] leading-5 text-ink-soft",
                tone.border_class(),
            )
        >
            {children()}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_banner_neutral_uses_ink_faint_border() {
        // Banner không được lạm dụng màu: neutral dùng ink-faint, danger
        // mới dùng đất nung — theo hệ màu 60/30/10.
        assert!(StatusTone::Neutral.border_class().contains("ink-faint"));
        assert!(StatusTone::Danger.border_class().contains("danger"));
    }
}
