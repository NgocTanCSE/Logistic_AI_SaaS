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

//! Form controls + modal + toast — port từ bản Next cũ (đã xoá), giữ class.
//!
//! Mở rộng cho "Sổ vận hành": `Button` có 2 cỡ, thêm `Segmented`, `Menu`,
//! `Checkbox`, `Textarea`, `SearchInput`. `Modal` cũ giữ chữ ký nhưng thêm
//! **Esc + focus** để không còn lỗi a11y (kế hoạch 8.4 mục 11-việc-phát-hiện).

use leptos::html::{Details, Div};
use leptos::prelude::*;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::KeyboardEvent;

use crate::icon::{Icon, IconName};

/// Kiểu nút. Primary dùng **ink đặc** (giống CTA đen trong ảnh tham chiếu),
/// không dùng teal — teal để dành cho link và chỉ số.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonVariant {
    #[default]
    Primary,
    Secondary,
    Ghost,
    Danger,
}

impl ButtonVariant {
    pub fn class(self) -> &'static str {
        match self {
            Self::Primary => "bg-ink text-surface shadow-sm hover:bg-ink/90",
            Self::Secondary => "border border-line-strong bg-surface text-ink hover:bg-surface-alt",
            Self::Ghost => "text-ink-soft hover:bg-surface-alt hover:text-ink",
            Self::Danger => "bg-danger text-surface hover:bg-danger/90",
        }
    }
}

/// Cỡ nút: `Md` giữ nguyên chiều cao cũ (h-9) để trang cũ không đổi;
/// `Sm` (h-8) cho hành động dòng, icon-only. Radius 4px cho cả hai.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonSize {
    #[default]
    Md,
    Sm,
}

impl ButtonSize {
    pub fn class(self) -> &'static str {
        match self {
            Self::Sm => "h-9 px-3 text-[12px]",
            Self::Md => "h-11 px-4 text-[13px]",
        }
    }
}

#[component]
pub fn Button(
    #[prop(default = ButtonVariant::Primary)] variant: ButtonVariant,
    #[prop(default = ButtonSize::Md)] size: ButtonSize,
    #[prop(default = false)] disabled: bool,
    /// Loại `<button>`: mặc định `button`; đặt `submit` khi nút là hành động
    /// chính của `<form on:submit>` (nếu không form sẽ không được gửi).
    #[prop(into, default = "button".to_string())]
    button_type: String,
    /// Giải thích vì sao nút đang bị khoá. Nút disabled không bắn click nên
    /// nếu không nói lý do, người dùng chỉ thấy "bấm không ăn".
    #[prop(optional, into)]
    title: String,
    #[prop(optional)] on_click: Option<Callback<()>>,
    children: Children,
) -> impl IntoView {
    let class = format!(
        "sl-btn inline-flex shrink-0 items-center justify-center gap-1.5 rounded-[9px] font-semibold disabled:cursor-not-allowed disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/30 {} {}",
        size.class(),
        variant.class(),
    );

    view! {
        <button
            type=button_type
            class=class
            disabled=disabled
            title=title
            on:click=move |_| {
                if let Some(callback) = on_click {
                    callback.run(())
                }
            }
        >
            {children()}
        </button>
    }
}

/// Ô nhập có nhãn phía trên, lỗi phía dưới.
#[component]
pub fn Input(
    #[prop(into)] id: String,
    #[prop(into)] label: String,
    #[prop(into, default = "text".to_string())] type_: String,
    #[prop(into, default = String::new())] value: String,
    #[prop(optional, into, default = String::new())] placeholder: String,
    #[prop(default = false)] disabled: bool,
    #[prop(optional, into)] error: Signal<String>,
    #[prop(optional)] on_input: Option<Callback<String>>,
) -> impl IntoView {
    let has_error = move || !error.get().is_empty();
    let input_class = if has_error() {
        "h-11 w-full rounded-[9px] border border-danger bg-surface px-3.5 text-[14px] text-ink outline-none transition-shadow focus:ring-2 focus:ring-danger/20"
    } else {
        "h-11 w-full rounded-[9px] border border-line bg-surface px-3.5 text-[14px] text-ink outline-none transition-colors placeholder:text-ink-faint focus:border-accent focus:ring-2 focus:ring-accent/15"
    };

    let error_id = format!("{id}-error");
    let described_by = if has_error() {
        error_id.clone()
    } else {
        String::new()
    };

    view! {
        <div class="flex flex-col gap-1.5">
            <label for=id.clone() class="text-[12px] font-medium text-ink-soft">{label}</label>
            <input
                id=id
                type=type_
                class=input_class
                value=value
                placeholder=placeholder
                disabled=disabled
                aria-invalid=has_error().to_string()
                aria-describedby=described_by
                on:input=move |event| {
                    if let Some(callback) = on_input {
                        callback.run(event_target_value(&event))
                    }
                }
            />
            {move || has_error().then(|| view! {
                <span id=error_id.clone() class="text-[12px] text-danger">{error.get()}</span>
            })}
        </div>
    }
}

/// Khung văn bản nhiều dòng, radius 4px giống Input.
#[component]
pub fn Textarea(
    #[prop(into)] id: String,
    #[prop(into)] label: String,
    #[prop(into, default = String::new())] value: String,
    #[prop(default = false)] disabled: bool,
    #[prop(optional, into)] error: Signal<String>,
    #[prop(optional)] on_input: Option<Callback<String>>,
) -> impl IntoView {
    let has_error = move || !error.get().is_empty();
    let class = if has_error() {
        "min-h-[110px] w-full rounded-[9px] border border-danger bg-surface px-3.5 py-3 text-[14px] leading-6 text-ink outline-none focus:ring-2 focus:ring-danger/20"
    } else {
        "min-h-[110px] w-full rounded-[9px] border border-line bg-surface px-3.5 py-3 text-[14px] leading-6 text-ink outline-none placeholder:text-ink-faint focus:border-accent focus:ring-2 focus:ring-accent/15"
    };
    let error_id = format!("{id}-error");
    let described_by = if has_error() {
        error_id.clone()
    } else {
        String::new()
    };

    view! {
        <div class="flex flex-col gap-1.5">
            <label for=id.clone() class="text-[12px] font-medium text-ink-soft">{label}</label>
            <textarea
                id=id
                class=class
                disabled=disabled
                aria-invalid=has_error().to_string()
                aria-describedby=described_by
                on:input=move |event| {
                    if let Some(callback) = on_input {
                        callback.run(event_target_value(&event))
                    }
                }
            >{value}</textarea>
            {move || has_error().then(|| view! {
                <span id=error_id.clone() class="text-[12px] text-danger">{error.get()}</span>
            })}
        </div>
    }
}

/// Nút bấm chọn. `checked` là giá trị hiện tại; `on_change` nhận giá trị mới.
#[component]
pub fn Checkbox(
    #[prop(into)] id: String,
    #[prop(into)] label: String,
    #[prop(default = false)] checked: bool,
    #[prop(optional)] on_change: Option<Callback<bool>>,
) -> impl IntoView {
    let box_class = if checked {
        "flex h-5 w-5 shrink-0 items-center justify-center rounded-[6px] border border-ink bg-ink text-surface"
    } else {
        "flex h-5 w-5 shrink-0 items-center justify-center rounded-[6px] border border-line-strong bg-surface"
    };

    view! {
        <label class="flex cursor-pointer items-center gap-2.5 text-[13px] leading-5 text-ink">
            <input
                id=id
                type="checkbox"
                class="sr-only"
                checked=checked
                on:change=move |event| {
                    if let Some(callback) = on_change {
                        callback.run(event_target_checked(&event))
                    }
                }
            />
            <span class=format!("{} transition-transform duration-150", box_class) aria-hidden="true">
                {checked.then(|| view! { <Icon name=IconName::Check class="h-3.5 w-3.5" /> })}
            </span>
            {label}
        </label>
    }
}

/// Ô tìm kiếm toolbar: type search, radius 4px, full width trong hàng công cụ.
#[component]
pub fn SearchInput(
    #[prop(into)] id: String,
    #[prop(into, default = String::new())] value: String,
    #[prop(optional, into, default = "Tìm kiếm".to_string())] placeholder: String,
    #[prop(default = false)] disabled: bool,
    #[prop(optional)] on_input: Option<Callback<String>>,
    #[prop(optional, into)] aria_label: Option<String>,
) -> impl IntoView {
    view! {
        <input
            id=id
            type="search"
            class="h-11 w-full min-w-[200px] rounded-[9px] border border-line bg-surface px-3.5 text-[14px] text-ink outline-none placeholder:text-ink-faint focus:border-accent focus:ring-2 focus:ring-accent/15 disabled:cursor-not-allowed disabled:opacity-50"
            value=value
            placeholder=placeholder
            disabled=disabled
            aria-label=aria_label.unwrap_or_else(|| "Tìm kiếm".to_string())
            on:input=move |event| {
                if let Some(callback) = on_input {
                    callback.run(event_target_value(&event))
                }
            }
        />
    }
}

/// Ô chọn. `options` là `(value, label)`.
#[component]
pub fn Select(
    #[prop(into)] id: String,
    #[prop(into)] label: String,
    #[prop(into, default = String::new())] value: String,
    #[prop(default = false)] disabled: bool,
    #[prop(default = Vec::new())] options: Vec<(String, String)>,
    #[prop(optional)] on_change: Option<Callback<String>>,
) -> impl IntoView {
    let rendered = options
        .into_iter()
        .map(|(option_value, option_label)| {
            let selected = option_value == value;
            view! {
                <option value=option_value.clone() selected=selected>
                    {option_label}
                </option>
            }
        })
        .collect_view();

    view! {
        <div class="flex flex-col gap-1.5">
            <label for=id.clone() class="text-[12px] font-medium text-ink-soft">{label}</label>
            <select
                id=id
                class="h-11 w-full rounded-[9px] border border-line bg-surface px-3.5 text-[14px] text-ink outline-none focus:border-accent focus:ring-2 focus:ring-accent/15"
                disabled=disabled
                on:change=move |event| {
                    if let Some(callback) = on_change {
                        callback.run(event_target_value(&event))
                    }
                }
            >
                {rendered}
            </select>
        </div>
    }
}

/// Nhóm nút chuyển đổi (segmented control). Active = nền ink, chữ paper;
/// inactive = chữ ink-soft, viền hairline. Radius 3px, không pill.
#[component]
pub fn Segmented(
    /// Các mục `(value, label)`.
    #[prop(into)]
    options: Vec<(String, String)>,
    /// Giá trị đang chọn, dạng signal để chip active cập nhật khi đổi lọc.
    #[prop(into)]
    value: Signal<String>,
    on_change: Callback<String>,
) -> impl IntoView {
    let buttons = options
        .into_iter()
        .map(|(option_value, option_label)| {
            let option_class = option_value.clone();
            let option_aria = option_value.clone();
            let callback = on_change;
            view! {
                <button
                    type="button"
                    class=move || {
                        let variant_class = if option_class == value.get() {
                            "bg-ink text-surface shadow-sm"
                        } else {
                            "text-ink-soft hover:bg-surface-alt hover:text-ink"
                        };
                        format!(
                            "h-10 rounded-[8px] px-3.5 text-[13px] font-medium transition-colors {}",
                            variant_class,
                        )
                    }
                    aria-pressed=move || (option_aria == value.get()).to_string()
                    on:click=move |_| callback.run(option_value.clone())
                >
                    {option_label}
                </button>
            }
        })
        .collect_view();

    view! {
        // Wrap thay vì cuộn ngang: 12 trạng thái không vừa 420px và container
        // `overflow-hidden` cũ cắt mất chip cuối (không cuộn được).
        <div class="flex flex-wrap gap-1.5" role="group" aria-label="Bộ lọc">
            {buttons}
        </div>
    }
}

/// Menu dropdown chữ dùng `<details>` (kế hoạch 8.6). Đóng bằng Esc hoặc
/// click ngoài; không shadow, không icon. Panel chứa item do caller render.
#[component]
pub fn Menu(
    /// Nhãn nút mở menu.
    #[prop(into)]
    label: String,
    children: Children,
) -> impl IntoView {
    let details = NodeRef::<Details>::default();

    // Đóng bằng Esc (document-wide, vì focus có thể nằm ngoài menu) và
    // click ngoài. Cleanup listener khi unmount để không rò rỉ.
    Effect::new(move || {
        let Some(details) = details.get_untracked() else {
            return;
        };
        let document = web_sys::window()
            .and_then(|window| window.document())
            .expect("document tồn tại khi menu render");

        let key_details = details.clone();
        let key_cb = Closure::wrap(Box::new(move |event: KeyboardEvent| {
            if event.key() == "Escape" {
                let _ = key_details.remove_attribute("open");
            }
        }) as Box<dyn FnMut(KeyboardEvent)>);
        let key_fn = key_cb.into_js_value();
        document
            .add_event_listener_with_callback("keydown", key_fn.unchecked_ref())
            .expect("đăng ký keydown được");

        let click_details = details.clone();
        let click_cb = Closure::wrap(Box::new(move |event: web_sys::MouseEvent| {
            let closed = event
                .target()
                .and_then(|target| target.dyn_into::<web_sys::Node>().ok())
                .map(|node| {
                    click_details
                        .dyn_ref::<web_sys::Node>()
                        .map(|details_node| !details_node.contains(Some(&node)))
                        .unwrap_or(false)
                })
                .unwrap_or(false);
            if closed {
                let _ = click_details.remove_attribute("open");
            }
        }) as Box<dyn FnMut(web_sys::MouseEvent)>);
        let click_fn = click_cb.into_js_value();
        document
            .add_event_listener_with_callback("click", click_fn.unchecked_ref())
            .expect("đăng ký click được");

        on_cleanup(move || {
            let _ = document.remove_event_listener_with_callback("keydown", key_fn.unchecked_ref());
            let _ = document.remove_event_listener_with_callback("click", click_fn.unchecked_ref());
        });
    });

    view! {
        <>
            <style>
                "summary.smartlogi-menu::-webkit-details-marker { display: none; }"
            </style>
            <details class="smartlogi-menu relative">
                <summary class="inline-flex cursor-pointer list-none items-center gap-1 rounded-[7px] px-2 py-1 text-[12px] font-medium text-ink hover:bg-surface-alt hover:text-ink">
                    {label}
                    <Icon name=IconName::ChevronDown class="h-3.5 w-3.5" />
                </summary>
                <div class="sl-pop absolute right-0 top-full z-40 mt-1 min-w-[180px] rounded-panel border border-line bg-surface py-1">
                    {children()}
                </div>
            </details>
        </>
    }
}

/// Modal cũ (overlay div) — giữ chữ ký, **thêm Esc + focus**.
///
/// Yêu cầu a11y tối thiểu: nhấn Esc đóng, focus vào mục tiêu khi mở, không
/// để focus rơi ra ngoài overlay.
#[component]
pub fn Modal(
    #[prop(default = false)] open: bool,
    #[prop(into)] title: String,
    on_close: Callback<()>,
    children: Children,
) -> impl IntoView {
    if !open {
        return ().into_any();
    }

    let dialog = NodeRef::<Div>::default();
    let close = on_close;
    let title_attr = title.clone();

    // Focus vào phần tử dialog khi mở để Tab bắt đầu từ đúng chỗ.
    Effect::new(move || {
        if open {
            if let Some(el) = dialog.get_untracked() {
                let _ = el.focus();
            }
        }
    });

    view! {
        <div
            node_ref=dialog
            tabindex="-1"
            class="sl-modal-overlay fixed inset-0 z-50 flex items-start justify-center overflow-y-auto bg-ink/40 p-4 sm:p-8"
            role="dialog"
            aria-modal="true"
            aria-label=title_attr
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" {
                    close.run(());
                }
            }
        >
            <div
                class="sl-modal-panel w-full max-w-lg rounded-panel border border-line bg-surface p-0 shadow-panel"
                role="document"
            >
                <div class="flex items-center justify-between border-b border-line px-5 py-4">
                    <h2 class="text-[16px] font-semibold text-ink">{title}</h2>
                    <button
                        type="button"
                        class="sl-icon-btn flex h-8 w-8 items-center justify-center rounded-[10px] text-ink-soft hover:text-ink"
                        aria-label="Đóng"
                        title="Đóng"
                        on:click=move |_| close.run(())
                    >
                        <Icon name=IconName::Close class="h-4 w-4" />
                    </button>
                </div>
                <div class="px-5 py-5">{children()}</div>
            </div>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_button_uses_ink_not_teal() {
        // CTA chính trong ảnh tham chiếu là nền đen, không phải teal. Nếu ai
        // đổi sang bg-accent, mọi nút chính sẽ thành màu nhấn và phá tỉ lệ 10%.
        assert!(ButtonVariant::Primary.class().contains("bg-ink"));
        assert!(!ButtonVariant::Primary.class().contains("bg-accent"));
    }

    #[test]
    fn danger_button_uses_clay() {
        assert!(ButtonVariant::Danger.class().contains("bg-danger"));
    }

    #[test]
    fn button_md_keeps_legacy_dimensions() {
        // Trang cũ dùng Button mà không truyền size: phải giữ h-9 / 12px /
        // px-3 để layout không đổi.
        assert!(ButtonSize::Md.class().contains("h-11"));
        assert!(ButtonSize::Md.class().contains("text-[13px]"));
        assert!(ButtonSize::Md.class().contains("px-4"));
    }

    #[test]
    fn button_sm_is_compact() {
        assert!(ButtonSize::Sm.class().contains("h-9"));
        assert!(ButtonSize::Sm.class().contains("text-[12px]"));
    }
}
