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

//! Sidebar trái kiểu "console dashboard" (theo ảnh tham chiếu).
//!
//! Cột 56px chỉ icon/dấu hiệu, mở rộng khi hover hoặc khi bấm nút thu gọn.
//! Nội dung chính dời sang phải bằng `pl-16`. Dưới 768px sidebar ẩn hẳn và
//! dùng sheet ở header thay thế để không mất điều hướng trên điện thoại.

use leptos::prelude::*;
use leptos_router::hooks::use_location;

use shared::auth::Portal;

use crate::nav::{active_nav_in, group_hint, NavGroup};
use ui::{Icon, IconName};

/// Chữ viết tắt 2 ký tự cho mục sidebar khi thu gọn ("Tồn kho" → "TK").
///
/// Chấm tròn giống hệt nhau ở mọi mục không cho biết mục nào là gì; viết tắt
/// vẫn đọc được mà không cần icon trang trí.
fn initials(label: &str) -> String {
    let words: Vec<&str> = label.split_whitespace().collect();
    let mut text = String::new();
    for word in words.iter().take(2) {
        if let Some(ch) = word.chars().next() {
            text.extend(ch.to_uppercase());
        }
    }
    if text.is_empty() {
        text.push('·');
    }
    text
}

/// Một mục sidebar: link gốc của nhóm, có danh sách mục con khi nhóm có con.
fn sidebar_group(group: NavGroup, expanded: Signal<bool>, nav: &'static [NavGroup]) -> AnyView {
    let location = use_location();
    let path = Signal::derive(move || location.pathname.get());
    let href = group.href;
    let label = group.label;
    let hint = group_hint(href);
    let short = initials(label);
    let has_children = !group.children.is_empty();
    let root_taken_by_child = group.children.iter().any(|item| item.href == group.href);
    let children: Vec<(String, &'static str)> = group
        .children
        .iter()
        .map(|item| (item.label.to_string(), item.href))
        .collect();

    view! {
        <li class="relative">
            <a
                href=shared::auth::Portal::site_href(href)
                title=format!("{label} — {hint}")
                class=move || {
                    let active = active_nav_in(nav, &path.get())
                        == Some((group.href, group.href))
                        && !root_taken_by_child;
                    let base = "flex h-10 items-center gap-3 rounded-[9px] px-2.5 text-[13px] font-medium transition-colors";
                    if active {
                        format!("{base} bg-ink text-surface [&_span:first-child]:bg-ink [&_span:first-child]:text-surface")
                    } else {
                        format!("{base} text-ink-soft hover:bg-surface-alt hover:text-ink")
                    }
                }
            >
                <span class="flex h-6 w-6 shrink-0 items-center justify-center rounded-[6px] bg-surface-alt font-mono text-[10px] font-semibold uppercase tracking-tight text-ink-soft">
                    {short.clone()}
                </span>
                <span class=move || if expanded.get() { "truncate" } else { "hidden" }>
                    {label}
                </span>
            </a>
            {(!children.is_empty() && has_children).then(|| view! {
                <ul class=move || {
                    if expanded.get() {
                        "mb-1 ml-5 mt-1 flex flex-col gap-0.5 border-l border-line pl-3"
                    } else {
                        "hidden"
                    }
                }>
                    {children.into_iter().map(|(child_label, child_href)| view! {
                        <li>
                            <a
                                href=shared::auth::Portal::site_href(child_href)
                                class=move || {
                                    let active = active_nav_in(nav, &path.get())
                                        == Some((group.href, child_href));
                                    let base = "block truncate rounded-[6px] px-2 py-1.5 text-[12px] transition-colors";
                                    if active {
                                        format!("{base} bg-surface-alt font-semibold text-ink")
                                    } else {
                                        format!("{base} text-ink-faint hover:bg-surface-alt/60 hover:text-ink")
                                    }
                                }
                            >
                                {child_label}
                            </a>
                        </li>
                    }).collect_view()}
                </ul>
            })}
        </li>
    }
    .into_any()
}

#[component]
pub fn Sidebar(
    portal: Portal,
    nav: &'static [NavGroup],
    #[prop(into)] subtitle: String,
    /// Trạng thái do khung portal giữ, để vùng nội dung lùi theo đúng bề rộng.
    expanded: ReadSignal<bool>,
    set_expanded: WriteSignal<bool>,
) -> impl IntoView {
    let expanded_signal: Signal<bool> = expanded.into();

    let groups = nav
        .iter()
        .map(|group| sidebar_group(*group, expanded_signal, nav))
        .collect_view();

    let width_class = move || {
        if expanded.get() {
            "w-56"
        } else {
            "w-16"
        }
    };

    view! {
        <aside class=move || {
            format!(
                "sl-sidebar fixed inset-y-0 left-0 z-40 hidden shrink-0 flex-col border-r border-line bg-surface transition-[width] duration-150 md:flex {}",
                width_class()
            )
        }>
            <div class=move || {
                format!(
                    "flex h-16 items-center gap-3 border-b border-line {}",
                    if expanded.get() { "px-3" } else { "justify-center px-0" }
                )
            }>
                <a href=shared::auth::Portal::site_href(crate::masthead::portal_home(portal)) class="flex h-9 w-9 shrink-0 items-center justify-center rounded-[9px] bg-ink font-mono text-[12px] font-bold text-surface">
                    "S"
                </a>
                <div class=move || {
                    if expanded.get() {
                        "min-w-0"
                    } else {
                        "hidden"
                    }
                }>
                    <p class="truncate text-[14px] font-semibold leading-none text-ink">"SmartLogi"</p>
                    <p class="mt-1 truncate font-mono text-[10px] uppercase tracking-[0.1em] text-ink-faint">
                        {subtitle.clone()}
                    </p>
                </div>
            </div>

            <nav class="flex-1 overflow-y-auto px-2 py-3" aria-label="Điều hướng chính">
                <ul class="flex flex-col gap-0.5">{groups}</ul>
            </nav>

            <div class="border-t border-line p-2">
                <button
                    type="button"
                    class="sl-glass-control flex h-10 w-full items-center justify-center gap-2 rounded-[12px] text-[12px] font-medium text-ink-soft hover:text-ink"
                    aria-label="Mở rộng hoặc thu gọn thanh điều hướng"
                    title="Mở rộng hoặc thu gọn thanh điều hướng"
                    on:click=move |_| set_expanded.update(|value| *value = !*value)
                >
                    {move || if expanded.get() {
                        view! {
                            <>
                                <Icon name=IconName::ChevronLeft class="h-4 w-4" />
                                <span>"Thu gọn"</span>
                            </>
                        }.into_any()
                    } else {
                        view! { <Icon name=IconName::ChevronRight class="h-4 w-4" /> }.into_any()
                    }}
                </button>
            </div>
        </aside>
    }
}
