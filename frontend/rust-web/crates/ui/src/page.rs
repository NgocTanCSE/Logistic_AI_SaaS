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

//! Thanh đầu trang — chế độ ĐỌC | LÀM | THỂ HIỆN.
//!
//! `PageBar` thay `EditorialPageHeader` ở mọi trang mới: eyebrow mono có số
//! thứ tự ("01"), tiêu đề **sans 20px** (không còn Cormorant ở tiêu đề bảng —
//! serif chỉ wordmark + 1 statement/site). `ContextLine` là dòng ngữ cảnh
//! (breadcrumb / tham số / thời điểm) phía trên nội dung, kẻ hairline hai bên.

use leptos::prelude::*;

/// Thanh đầu trang: eyebrow mono + tiêu đề sans 20px + mô tả + action rail
/// + meta. Eyebrow chứa số thứ tự theo quy ước "sổ" (01, 02 …).
#[component]
pub fn PageBar(
    /// Tiêu đề trang, sans 20px semibold. Không serif ở đây.
    #[prop(into)]
    title: String,
    /// Dòng eyebrow mono 10px ink-faint, thường có số thứ tự: "01 · VẬN HÀNH".
    #[prop(optional, into, default = String::new())]
    eyebrow: String,
    #[prop(optional, into, default = String::new())] description: String,
    /// Action rail bên phải (thường là nút tạo / hành động chính).
    #[prop(optional)]
    actions: Option<AnyView>,
    /// Dòng phụ bên phải, dưới action rail (ví dụ: cập nhật lần cuối).
    #[prop(optional)]
    meta: Option<AnyView>,
) -> impl IntoView {
    view! {
        <header class="sl-pagebar flex flex-wrap items-end justify-between gap-4 pb-2">
            <div class="min-w-0">
                {(!eyebrow.is_empty()).then(|| view! {
                    <p class="inline-flex items-center gap-2 font-mono text-[11px] font-semibold uppercase tracking-[0.16em] text-accent">
                        <span class="sl-eyebrow-dot inline-block h-1.5 w-1.5 rounded-full bg-accent" aria-hidden="true"></span>
                        {eyebrow}
                    </p>
                })}
                <h1 class="sl-pagebar-title mt-2 text-[32px] font-semibold leading-[38px] tracking-[-0.035em] text-ink">
                    {title}
                </h1>
                {(!description.is_empty()).then(|| view! {
                    <p class="mt-2 max-w-[70ch] text-[15px] leading-6 text-ink-soft">
                        {description}
                    </p>
                })}
            </div>
            {(actions.is_some() || meta.is_some()).then(|| view! {
                <div class="flex shrink-0 flex-col items-end gap-2">
                    {actions.map(|node| view! { <div class="flex items-center gap-2">{node}</div> })}
                    {meta.map(|node| view! {
                        <div class="text-right text-[12px] text-ink-faint">{node}</div>
                    })}
                </div>
            })}
        </header>
    }
}

/// Dòng sự kiện ngữ cảnh: các cặp (nhãn, giá trị) nằm trên một dòng, kẻ
/// hairline trên/dưới. Dùng cho breadcrumb dữ liệu, bộ lọc đang active, hay
/// dòng "hiển thị 1–20 / 600" của bảng.
#[component]
pub fn ContextLine(#[prop(into)] items: Vec<(String, String)>) -> impl IntoView {
    let total = items.len();
    let pairs = items
        .into_iter()
        .enumerate()
        .map(|(index, (key, value))| {
            let separator = index + 1 < total;
            view! {
                <span class="inline-flex items-baseline gap-1.5 whitespace-nowrap">
                    <span class="font-mono text-[11px] text-ink-faint">{key}:</span>
                    <span class="text-[13px] font-medium text-ink">{value}</span>
                    {separator.then(|| view! {
                        <span class="font-mono text-[10px] text-line-strong">"·"</span>
                    })}
                </span>
            }
        })
        .collect_view();

    view! {
        <div class="sl-context-line flex flex-wrap items-center gap-x-3 gap-y-1.5 rounded-[10px] border border-line bg-surface px-4 py-3">
            {pairs}
        </div>
    }
}
