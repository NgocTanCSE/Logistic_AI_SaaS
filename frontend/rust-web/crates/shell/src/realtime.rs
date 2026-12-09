//! Badge thông báo realtime trên nav.
//!
//! Nest đẩy thông báo qua socket.io `/notifications`; Rust đẩy qua SSE
//! `GET /api/v1/events` (xem `shared::events`). Component này:
//! 1. đọc số chưa đọc từ `/notifications/unread-count` khi mount,
//! 2. mở SSE một lần, mỗi event `notification` thì tăng số đếm,
//! 3. bấm vào thì sang `/notifications`.
//!
//! Chỉ tenant portal dùng: bảng `notifications` gắn `tenant_users`, ba portal
//! còn lại đăng nhập bằng danh tính khác (client/mobile) nên không có nguồn này.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;

use shared::api;
use shared::auth::Portal;

#[component]
pub fn NotificationBell() -> impl IntoView {
    let (unread, set_unread) = signal(0_i64);

    // Số chưa đọc ban đầu. Lỗi thì để 0 — không chặn nav.
    Effect::new(move |_| {
        spawn_local(async move {
            if let Ok(value) = api::get(Portal::Tenant, "/notifications/unread-count").await {
                if let Some(count) = value.get("count").and_then(Value::as_i64) {
                    set_unread.set(count);
                }
            }
        });
    });

    // Một kết nối SSE cho cả phiên. Stream tự đóng khi server restart; trang sẽ
    // mở lại ở lần mount sau (điều hướng nội bộ không remount nav).
    Effect::new(move |_| {
        spawn_local(async move {
            shared::events::subscribe(Portal::Tenant, move |kind, _data| {
                if kind == "notification" {
                    set_unread.update(|count| *count += 1);
                }
            })
            .await;
        });
    });

    view! {
        <a
            href="/notifications"
            class="relative flex h-7 items-center gap-1.5 rounded-md border border-line px-2 text-[11px] font-medium text-ink-soft hover:bg-surface-alt hover:text-ink"
            aria-label="Thông báo"
        >
            "Thông báo"
            <Show when=move || { unread.get() > 0_i64 }>
                <span class="rounded-full bg-ink px-1.5 text-[10px] font-semibold leading-4 text-surface tabular-nums">
                    {move || unread.get()}
                </span>
            </Show>
        </a>
    }
}
