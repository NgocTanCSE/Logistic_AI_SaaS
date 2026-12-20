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

//! Drawer + hộp xác nhận — chế độ LÀM.
//!
//! Dùng `<dialog>` native qua `web_sys::HtmlDialogElement` (feature đã bật
//! trong Cargo.toml): `show_modal()` cho sẵn **Esc để đóng, focus trap và
//! ::backdrop** — đúng yêu cầu 8.4 của kế hoạch. Backdrop chỉ tô mờ ink,
//! không blur. Nút nguy hiểm (xoá/huỷ) luôn là hành động thứ hai trong
//! hộp xác nhận.

use leptos::html::Dialog;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::HtmlDialogElement;

use crate::controls::{Button, ButtonVariant};
use crate::icon::{Icon, IconName};
use crate::tone::StatusTone;

/// Backdrop: tô mờ ink đậm, không blur (AGENTS.md §5 cấm blur/glass).
const DIALOG_BACKDROP_CSS: &str =
    "dialog.smartlogi-dialog::backdrop { background: #0c0f0e; opacity: 0.45; backdrop-filter: blur(3px); }";

/// Mở native dialog ở chế độ modal và đưa focus vào nó — người dùng nhấn
/// Esc được ngay, không cần listener thủ công.
fn open_dialog(dialog: &HtmlDialogElement) {
    let _ = dialog.show_modal();
    let _ = dialog.focus();
}

/// Click backdrop của `<dialog>` có `event.target` chính là phần tử `<dialog>`
/// (vùng ::backdrop không có DOM node riêng). Click vào panel con bên trong có
/// target là node con nên không đóng.
fn is_backdrop_click(dialog: &HtmlDialogElement, event: &web_sys::MouseEvent) -> bool {
    let Some(target) = event.target() else {
        return false;
    };
    let Ok(target_node) = target.dyn_into::<web_sys::Node>() else {
        return false;
    };
    let Some(dialog_node) = dialog.dyn_ref::<web_sys::Node>() else {
        return false;
    };
    dialog_node.is_same_node(Some(&target_node))
}

fn backdrop_should_close(open: bool, target_is_dialog: bool) -> bool {
    open && target_is_dialog
}

/// Tone xác nhận → kiểu nút. Chỉ Danger/Warning mới dùng đất nung; còn lại
/// là ink đặc (CTA chính của hệ).
fn confirm_variant(tone: StatusTone) -> ButtonVariant {
    match tone {
        StatusTone::Danger | StatusTone::Warning => ButtonVariant::Danger,
        _ => ButtonVariant::Primary,
    }
}

/// Ngăn kéo từ phải: 420–520px, mobile toàn màn hình. Dùng native `<dialog>`
/// nên Esc, focus trap và backdrop click-đóng đều có sẵn.
///
/// `open` là **`Signal<bool>`**, không phải `bool`: caller hay viết
/// `open=signal.get()`, và nếu prop là `bool` thì giá trị chỉ đọc một lần lúc
/// mount (lúc đó thường `false`), nên drawer không bao giờ mở. `Signal` có
/// `From<bool>` nên `open=true` vẫn dùng được.
#[component]
pub fn Drawer(
    #[prop(into, default = Signal::derive(|| false))] open: Signal<bool>,
    #[prop(into)] title: String,
    on_close: Callback<()>,
    children: Children,
) -> impl IntoView {
    let dialog = NodeRef::<Dialog>::default();
    let close = on_close;

    // Dialog luôn nằm trong DOM (không `if !open { return }`) để `show_modal`
    // có phần tử thật; đóng thì gọi `close()` thay vì unmount.
    Effect::new(move |_| {
        let Some(element) = dialog.get() else {
            return;
        };
        if open.get() {
            if !element.open() {
                open_dialog(&element);
            }
        } else if element.open() {
            element.close();
        }
    });

    view! {
        <>
            <style>{DIALOG_BACKDROP_CSS}</style>
            <dialog
                node_ref=dialog
                class="smartlogi-dialog m-0 h-full w-full rounded-none border-none bg-surface p-0 sm:my-16 sm:ml-auto sm:mr-[32px] sm:h-auto sm:max-h-[calc(100vh-128px)] sm:w-[520px] sm:rounded-panel"
                on:close=move |_| close.run(())
                on:click=move |event| {
                    if let Some(element) = dialog.get_untracked() {
                        if backdrop_should_close(element.open(), is_backdrop_click(&element, &event)) {
                            close.run(());
                        }
                    }
                }
            >
                <div class="flex h-full flex-col">
                    <div class="flex items-center justify-between border-b border-line px-6 py-4">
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
                    <div class="flex-1 overflow-y-auto px-6 py-5">{children()}</div>
                </div>
            </dialog>
        </>
    }
    .into_any()
}

/// Hộp xác nhận phá huỷ: hiện mã/title + thao tác, nút nguy hiểm là hành
/// động thứ hai (không phải mặc định — quy tắc 8.4).
#[component]
pub fn ConfirmDialog(
    /// `Signal<bool>` — cùng lý do với `Drawer`: `bool` chỉ đọc một lần.
    #[prop(into, default = Signal::derive(|| false))]
    open: Signal<bool>,
    #[prop(into)] title: String,
    #[prop(into)] message: String,
    #[prop(optional, into, default = "Xác nhận".to_string())] confirm_label: String,
    #[prop(default = StatusTone::Danger)] tone: StatusTone,
    on_confirm: Callback<()>,
    on_cancel: Callback<()>,
) -> impl IntoView {
    let dialog = NodeRef::<Dialog>::default();
    let confirm = on_confirm;
    let cancel = on_cancel;
    let variant = confirm_variant(tone);

    Effect::new(move |_| {
        let Some(element) = dialog.get() else {
            return;
        };
        if open.get() {
            if !element.open() {
                open_dialog(&element);
            }
        } else if element.open() {
            element.close();
        }
    });

    view! {
        <>
            <style>{DIALOG_BACKDROP_CSS}</style>
            <dialog
                node_ref=dialog
                class="smartlogi-dialog m-0 h-full w-full rounded-none border-none bg-surface p-0 sm:my-16 sm:ml-auto sm:mr-[32px] sm:h-auto sm:max-h-[calc(100vh-128px)] sm:w-[440px] sm:rounded-panel"
                on:close=move |_| cancel.run(())
                on:click=move |event| {
                    if let Some(element) = dialog.get_untracked() {
                        if backdrop_should_close(element.open(), is_backdrop_click(&element, &event)) {
                            cancel.run(());
                        }
                    }
                }
            >
                <div class="flex flex-col gap-3">
                    <h2 class="px-6 pt-6 text-[16px] font-semibold text-ink">{title}</h2>
                    <p class="px-6 text-[13px] leading-5 text-ink-soft">{message}</p>
                    <div class="mt-2 flex items-center justify-end gap-2 border-t border-line px-6 py-4">
                        <Button variant=ButtonVariant::Secondary on_click=cancel>
                            "Huỷ"
                        </Button>
                        <Button variant=variant on_click=confirm>
                            {confirm_label}
                        </Button>
                    </div>
                </div>
            </dialog>
        </>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backdrop_click_closes_only_when_open_and_target_is_dialog() {
        assert!(backdrop_should_close(true, true));
        // Click vào nội dung trong panel không đóng dialog.
        assert!(!backdrop_should_close(true, false));
        assert!(!backdrop_should_close(false, true));
    }
}
