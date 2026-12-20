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

//! Panel, danh sách định nghĩa, dải khóa-giá trị — chế độ ĐỌC.
//!
//! Panel mới của "Sổ vận hành": không card rời, chỉ **đường kẻ trên 1px** +
//! nhãn 10px + chỉ mục tuỳ chọn. Không card lồng card, không shadow.

use leptos::prelude::*;

/// Khối nội dung có kẻ trên 1px. `index` là chỉ mục mono ("01", "02") — chi
/// tiết tạo cảm giác "sổ", không phải trang trí. `label` là nhãn khối
/// uppercase 10px; `title` là tiêu đề khối 13px.
#[component]
pub fn Panel(
    #[prop(optional, into, default = String::new())] title: String,
    #[prop(optional, into, default = String::new())] label: String,
    #[prop(optional, into)] index: Option<String>,
    #[prop(optional)] action: Option<AnyView>,
    children: Children,
) -> impl IntoView {
    view! {
        <section class="sl-panel overflow-hidden rounded-panel border border-line bg-surface shadow-panel">
            <div class="flex items-start justify-between gap-3 border-b border-line px-6 pb-4 pt-5">
                <div class="min-w-0">
                    <div class="flex items-baseline gap-2">
                        {index.map(|text| view! {
                            <span class="inline-flex items-center gap-1.5 font-mono text-[11px] font-semibold text-accent">
                                <span class="sl-eyebrow-dot h-1.5 w-1.5 rounded-full bg-accent" aria-hidden="true"></span>
                                {text}
                            </span>
                        })}
                        {(!label.is_empty()).then(|| view! {
                            <span class="text-[11px] font-semibold uppercase tracking-[0.16em] text-ink-faint">
                                {label}
                            </span>
                        })}
                    </div>
                    {(!title.is_empty()).then(|| view! {
                        <h2 class="mt-1.5 text-[16px] font-semibold leading-6 tracking-[-0.015em] text-ink">
                            {title}
                        </h2>
                    })}
                </div>
                {action.map(|node| view! { <div class="shrink-0">{node}</div> })}
            </div>
            <div class="px-6 pb-6 pt-4">{children()}</div>
        </section>
    }
}

/// Danh sách định nghĩa: nhãn trái (11px thường, ink-soft), giá trị phải
/// (13px ink), hairline giữa các dòng. Dùng cho chi tiết bản ghi.
#[component]
pub fn DefinitionList(#[prop(into)] items: Vec<(String, String)>) -> impl IntoView {
    let rows = items
        .into_iter()
        .map(|(key, value)| {
            view! {
                <div class="sl-row grid grid-cols-[minmax(130px,200px)_1fr] items-baseline gap-x-6 border-b border-line py-3.5 last:border-b-0">
                    <dt class="text-[13px] leading-5 text-ink-soft">{key}</dt>
                    <dd class="break-words text-[14px] font-medium text-ink">{value}</dd>
                </div>
            }
        })
        .collect_view();

    view! { <dl class="sl-row-list">{rows}</dl> }
}

/// Dải khóa–giá trị ngang: các cặp ngăn cách hairline dọc, nhãn trên (10px
/// uppercase ink-faint), giá trị dưới (13px). Mobile tự wrap.
#[component]
pub fn KeyValueStrip(#[prop(into)] items: Vec<(String, String)>) -> impl IntoView {
    let cells = items
        .into_iter()
        .map(|(key, value)| {
            view! {
                <div class="flex min-w-[150px] flex-1 flex-col gap-1.5 px-5 py-4">
                    <dt class="text-[11px] font-semibold uppercase leading-3 tracking-[0.14em] text-ink-faint">
                        {key}
                    </dt>
                    <dd class="text-[16px] font-semibold tabular-nums text-ink">{value}</dd>
                </div>
            }
        })
        .collect_view();

    view! {
        <dl class="sl-glass flex flex-wrap overflow-hidden rounded-[16px] border border-line bg-surface divide-x divide-line">
            {cells}
        </dl>
    }
}
