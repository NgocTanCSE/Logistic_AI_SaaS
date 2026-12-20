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

//! Badge thông báo trên masthead.
//!
//! Trước đây badge mở một kết nối SSE tồn tại suốt thời gian tab mở; mở nhiều
//! tab là hết 6 slot HTTP/1.1 cho mỗi origin nên API xếp hàng. Bây giờ:
//!
//! - **Tab hiển thị**: giữ đúng **một** kết nối SSE (`GET /api/v1/events` qua
//!   `shared::events::subscribe_with`). Nhận event `notification` thì gọi lại
//!   `/notifications/unread-count` ngay để cập nhật số; kind khác bỏ qua an toàn.
//! - **Tab ẩn**: huỷ kết nối SSE bằng `AbortController` để nhả slot ngay, chỉ
//!   còn polling số chưa đọc mỗi 30 giây.
//! - **Lỗi/đóng stream**: polling 30 giây làm lưới dự phòng trong lúc mở lại
//!   SSE với backoff tăng dần (1s → 2s → … → 30s), reset khi kết nối sống lại.
//! - **Unmount**: huỷ stream, timer reconnect, interval và listener visibility.
//!
//! Chỉ portal nhân viên dùng: bảng `notifications` gắn `tenant_users`, ba
//! portal còn lại đăng nhập bằng danh tính khác (client/mobile) nên không có
//! nguồn này.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

use shared::api;
use shared::auth::Portal;
use shared::events::{self, StreamOutcome};
use ui::{Icon, IconName};

const POLL_INTERVAL: Duration = Duration::from_secs(30);
const RECONNECT_BASE_MS: u64 = 1_000;
const RECONNECT_MAX_MS: u64 = 30_000;

/// Backoff mũ cho lần mở lại SSE: 0 ⇒ 1s, 1s ⇒ 2s, …, chặn ở 30s.
fn next_backoff_ms(current_ms: u64) -> u64 {
    if current_ms == 0 {
        RECONNECT_BASE_MS
    } else {
        current_ms.saturating_mul(2).min(RECONNECT_MAX_MS)
    }
}

/// Chỉ giữ SSE khi tab đang hiển thị và component chưa unmount.
fn should_hold_stream(visible: bool, stopped: bool) -> bool {
    visible && !stopped
}

/// Polling 30 giây là lưới dự phòng khi tab ẩn hoặc SSE chưa kết nối được.
fn should_poll(visible: bool, connected: bool) -> bool {
    !visible || !connected
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BadgeAction {
    Refresh,
    Ignore,
}

/// Chỉ event `notification` làm thay đổi số chưa đọc. Các kind nghiệp vụ khác
/// (`order`, `trip`, `sos`, …) và kind lạ đều bỏ qua an toàn — không panic,
/// không gọi thêm API.
fn badge_event_action(kind: &str) -> BadgeAction {
    if kind == "notification" {
        BadgeAction::Refresh
    } else {
        BadgeAction::Ignore
    }
}

fn is_visible() -> bool {
    web_sys::window()
        .and_then(|window| window.document())
        .map(|document| !document.hidden())
        .unwrap_or(true)
}

fn refresh_unread(set_unread: WriteSignal<i64>) {
    spawn_local(async move {
        if let Ok(value) = api::get(Portal::Tenant, "/notifications/unread-count").await {
            if let Some(count) = value.get("count").and_then(Value::as_i64) {
                set_unread.set(count);
            }
        }
    });
}

fn lock_runtime(runtime: &Arc<Mutex<Runtime>>) -> std::sync::MutexGuard<'_, Runtime> {
    runtime.lock().unwrap_or_else(|error| error.into_inner())
}

#[derive(Default)]
struct Runtime {
    stopped: bool,
    visible: bool,
    connected: bool,
    backoff_ms: u64,
    generation: u64,
    controller: Option<web_sys::AbortController>,
    reconnect: Option<TimeoutHandle>,
}

fn open_stream(portal: Portal, set_unread: WriteSignal<i64>, runtime: Arc<Mutex<Runtime>>) {
    let (signal, generation) = {
        let mut state = lock_runtime(&runtime);
        if !should_hold_stream(state.visible, state.stopped) || state.controller.is_some() {
            return;
        }
        let Ok(controller) = web_sys::AbortController::new() else {
            return;
        };
        state.generation = state.generation.wrapping_add(1);
        state.connected = false;
        let signal = controller.signal();
        state.controller = Some(controller);
        (signal, state.generation)
    };

    let runtime_open = Arc::clone(&runtime);
    let runtime_after = Arc::clone(&runtime);
    spawn_local(async move {
        let outcome = events::subscribe_with(
            portal,
            move |kind, _data| {
                if badge_event_action(kind) == BadgeAction::Refresh {
                    refresh_unread(set_unread);
                }
            },
            Some(&signal),
            move || {
                let mut state = lock_runtime(&runtime_open);
                if state.generation == generation {
                    state.connected = true;
                    state.backoff_ms = 0;
                }
            },
        )
        .await;

        let mut state = lock_runtime(&runtime_after);
        if state.generation != generation {
            // Visibility/unmount đã huỷ hoặc thay kết nối này.
            return;
        }
        state.connected = false;
        state.controller = None;
        if !should_hold_stream(state.visible, state.stopped)
            || matches!(outcome, StreamOutcome::Cancelled)
        {
            return;
        }
        let delay = next_backoff_ms(state.backoff_ms);
        state.backoff_ms = delay;
        drop(state);
        schedule_reconnect(runtime_after, portal, set_unread, delay);
    });
}

fn schedule_reconnect(
    runtime: Arc<Mutex<Runtime>>,
    portal: Portal,
    set_unread: WriteSignal<i64>,
    delay_ms: u64,
) {
    let mut state = lock_runtime(&runtime);
    if !should_hold_stream(state.visible, state.stopped) || state.reconnect.is_some() {
        return;
    }
    let runtime_cb = Arc::clone(&runtime);
    let handle = set_timeout_with_handle(
        move || {
            lock_runtime(&runtime_cb).reconnect = None;
            open_stream(portal, set_unread, Arc::clone(&runtime_cb));
        },
        Duration::from_millis(delay_ms),
    )
    .ok();
    state.reconnect = handle;
}

#[component]
pub fn NotificationBell() -> impl IntoView {
    let (unread, set_unread) = signal(0_i64);

    Effect::new(move |_| {
        let runtime = Arc::new(Mutex::new(Runtime {
            visible: is_visible(),
            ..Runtime::default()
        }));

        // Đọc số chưa đọc ngay khi mount; lỗi mạng bị bỏ qua — badge không
        // được chặn nav.
        refresh_unread(set_unread);

        // Polling dự phòng 30 giây: chỉ chạy khi tab ẩn hoặc SSE đang lỗi/chờ
        // backoff, không đua với stream đang sống.
        let runtime_poll = Arc::clone(&runtime);
        let poll_handle = set_interval_with_handle(
            move || {
                let (stopped, visible, connected) = {
                    let state = lock_runtime(&runtime_poll);
                    (state.stopped, state.visible, state.connected)
                };
                if !stopped && should_poll(visible, connected) {
                    refresh_unread(set_unread);
                }
            },
            POLL_INTERVAL,
        )
        .ok();

        // Đóng SSE khi tab ẩn, mở lại ngay khi tab hiện lại.
        let document = web_sys::window().and_then(|window| window.document());
        let runtime_vis = Arc::clone(&runtime);
        let on_visibility = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let visible = is_visible();
            let runtime = Arc::clone(&runtime_vis);
            let mut became_visible = false;
            {
                let mut state = lock_runtime(&runtime);
                if state.stopped || state.visible == visible {
                    return;
                }
                state.visible = visible;
                if visible {
                    became_visible = true;
                    state.backoff_ms = 0;
                    if let Some(handle) = state.reconnect.take() {
                        handle.clear();
                    }
                } else {
                    state.generation = state.generation.wrapping_add(1);
                    state.connected = false;
                    if let Some(controller) = state.controller.take() {
                        controller.abort();
                    }
                    if let Some(handle) = state.reconnect.take() {
                        handle.clear();
                    }
                }
            }
            if became_visible {
                refresh_unread(set_unread);
                open_stream(Portal::Tenant, set_unread, runtime);
            }
        }) as Box<dyn FnMut(web_sys::Event)>);
        let visibility_fn = on_visibility.into_js_value();
        if let Some(document) = document.as_ref() {
            let _ = document.add_event_listener_with_callback(
                "visibilitychange",
                visibility_fn.unchecked_ref(),
            );
        }

        if lock_runtime(&runtime).visible {
            open_stream(Portal::Tenant, set_unread, Arc::clone(&runtime));
        }

        let runtime_cleanup = Arc::clone(&runtime);
        on_cleanup(move || {
            {
                let mut state = lock_runtime(&runtime_cleanup);
                state.stopped = true;
                state.generation = state.generation.wrapping_add(1);
                state.connected = false;
                if let Some(controller) = state.controller.take() {
                    controller.abort();
                }
                if let Some(handle) = state.reconnect.take() {
                    handle.clear();
                }
            }
            if let Some(handle) = poll_handle {
                handle.clear();
            }
            if let Some(document) = document.as_ref() {
                let _ = document.remove_event_listener_with_callback(
                    "visibilitychange",
                    visibility_fn.unchecked_ref(),
                );
            }
        });
    });

    view! {
        <a
            href=shared::auth::Portal::site_href("/notifications")
            class="sl-icon-btn relative flex h-10 w-10 items-center justify-center rounded-[12px] text-ink-soft hover:text-ink"
            aria-label="Thông báo"
            title="Thông báo"
        >
            <Icon name=IconName::Bell class="h-[18px] w-[18px]" />
            <Show when=move || { unread.get() > 0_i64 }>
                <span class="absolute -right-1 -top-1 min-w-[18px] rounded-full bg-ink px-1 text-center text-[10px] font-semibold leading-[18px] text-surface tabular-nums shadow-sm">
                    {move || unread.get()}
                </span>
            </Show>
        </a>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnect_backoff_starts_at_one_second_doubles_and_caps() {
        assert_eq!(next_backoff_ms(0), 1_000);
        assert_eq!(next_backoff_ms(1_000), 2_000);
        assert_eq!(next_backoff_ms(2_000), 4_000);
        assert_eq!(next_backoff_ms(16_000), 30_000);
        assert_eq!(next_backoff_ms(30_000), 30_000);
        // Giá trị rất lớn không tràn số.
        assert_eq!(next_backoff_ms(u64::MAX), RECONNECT_MAX_MS);
    }

    #[test]
    fn stream_only_runs_while_visible_and_not_stopped() {
        assert!(should_hold_stream(true, false));
        assert!(!should_hold_stream(false, false), "tab ẩn phải đóng SSE");
        assert!(!should_hold_stream(true, true), "unmount phải đóng SSE");
        assert!(!should_hold_stream(false, true));
    }

    #[test]
    fn fallback_polling_covers_hidden_tab_and_disconnected_stream() {
        assert!(!should_poll(true, true), "SSE sống thì không poll trùng");
        assert!(should_poll(false, false), "tab ẩn poll dự phòng");
        assert!(
            should_poll(false, true),
            "tab ẩn không giữ SSE nên vẫn poll"
        );
        assert!(should_poll(true, false), "SSE lỗi thì poll dự phòng");
    }

    #[test]
    fn only_notification_event_refreshes_unread_and_unknown_kinds_are_ignored() {
        assert_eq!(badge_event_action("notification"), BadgeAction::Refresh);
        for kind in [
            "order",
            "trip",
            "sos",
            "return",
            "delivery",
            "unknown-kind",
            "",
        ] {
            assert_eq!(
                badge_event_action(kind),
                BadgeAction::Ignore,
                "kind {kind:?} phải bỏ qua an toàn"
            );
        }
    }
}
