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

//! Toast: thông báo ngắn, tự tắt sau 4 giây.
//!
//! Không dùng crate ngoài. `set_timeout` của `leptos` là WASM-safe và tự huỷ
//! khi component unmount.

use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::icon::{Icon, IconName};
use crate::tone::StatusTone;

/// Một thông báo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastItem {
    pub id: u64,
    pub message: String,
    pub tone: StatusTone,
}

/// Tone mặc định của toast theo ý nghĩa thông báo.
pub fn toast_tone(kind: &str) -> StatusTone {
    match kind {
        "success" => StatusTone::Success,
        "warning" => StatusTone::Warning,
        "error" => StatusTone::Danger,
        _ => StatusTone::Info,
    }
}

/// Hàng đợi toast dùng chung, đặt một lần trong `App`.
#[derive(Clone, Copy)]
pub struct Toasts {
    items: RwSignal<Vec<ToastItem>>,
    next_id: RwSignal<u64>,
}

impl Toasts {
    pub fn new() -> Self {
        Self {
            items: RwSignal::new(Vec::new()),
            next_id: RwSignal::new(1),
        }
    }

    pub fn items(self) -> RwSignal<Vec<ToastItem>> {
        self.items
    }

    /// Đẩy một toast và hẹn tự tắt sau 4 giây.
    pub fn push(self, message: impl Into<String>, tone: StatusTone) {
        let id = self.next_id.get_untracked();
        self.next_id.set(id + 1);

        self.items.update(|list| {
            list.push(ToastItem {
                id,
                message: message.into(),
                tone,
            });
        });

        let items = self.items;
        spawn_local(async move {
            gloo_timers::future::TimeoutFuture::new(4_000).await;
            items.update(|list| list.retain(|item| item.id != id));
        });
    }

    pub fn success(self, message: impl Into<String>) {
        self.push(message, StatusTone::Success);
    }

    pub fn error(self, message: impl Into<String>) {
        self.push(message, StatusTone::Danger);
    }

    pub fn dismiss(self, id: u64) {
        self.items.update(|list| list.retain(|item| item.id != id));
    }
}

impl Default for Toasts {
    fn default() -> Self {
        Self::new()
    }
}

/// Vùng hiển thị toast, cố định góc dưới phải.
#[component]
pub fn ToastHost(toasts: Toasts) -> impl IntoView {
    view! {
        <div class="pointer-events-none fixed bottom-4 right-4 z-[60] flex w-full max-w-[360px] flex-col gap-2">
            {move || {
                toasts
                    .items()
                    .get()
                    .into_iter()
                    .map(|item| {
                        let tone_class = item.tone.chip_class();
                        let dismiss_id = item.id;
                        view! {
                            <div
                                class=format!(
                                    "sl-toast pointer-events-auto flex items-start justify-between gap-3 rounded-[12px] border border-line px-4 py-3.5 text-[13px] shadow-floating {tone_class}",
                                )
                                role="status"
                            >
                                <span>{item.message}</span>
                                <button
                                    type="button"
                                    class="sl-icon-btn flex h-7 w-7 shrink-0 items-center justify-center rounded-[9px] opacity-75 hover:opacity-100"
                                    aria-label="Đóng thông báo"
                                    title="Đóng thông báo"
                                    on:click=move |_| toasts.dismiss(dismiss_id)
                                >
                                    <Icon name=IconName::Close class="h-3.5 w-3.5" />
                                </button>
                            </div>
                        }
                    })
                    .collect_view()
            }}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_tone_maps_kind() {
        assert_eq!(toast_tone("success"), StatusTone::Success);
        assert_eq!(toast_tone("error"), StatusTone::Danger);
        assert_eq!(toast_tone("warning"), StatusTone::Warning);
        assert_eq!(toast_tone("info"), StatusTone::Info);
        // Giá trị lạ không được panic.
        assert_eq!(toast_tone("không biết"), StatusTone::Info);
    }
}
