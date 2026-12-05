//! Tra cứu vận đơn công khai.
//!
//! Chỉ dùng `GET /public/track/{code}`: backend đã che tên người nhận và chỉ giữ
//! đoạn cuối của địa chỉ. Trang không tự gọi route nội bộ để tránh lộ dữ liệu.

use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::use_location;
use serde_json::Value;

use shared::api;
use shared::auth::Portal;
use shared::format::format_date;
use ui::{
    Button, ButtonVariant, EditorialPageHeader, EditorialSection, EmptyNote, Input, StatusLabel,
};

fn text(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

#[component]
pub fn TrackPage() -> impl IntoView {
    let location = use_location();
    let initial = location
        .pathname
        .get_untracked()
        .strip_prefix("/track/")
        .unwrap_or_default()
        .to_string();

    let (code, set_code) = signal(initial.clone());
    let (result, set_result) = signal(None::<Value>);
    let (loading, set_loading) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (searched, set_searched) = signal(false);

    let lookup = move |value: String| {
        let value = value.trim().to_string();
        if value.is_empty() {
            set_error.set(Some("Vui lòng nhập mã vận đơn.".to_string()));
            return;
        }
        set_loading.set(true);
        set_error.set(None);
        set_searched.set(true);
        spawn_local(async move {
            match api::get(Portal::Customer, &format!("/public/track/{value}")).await {
                Ok(payload) => set_result.set(Some(payload)),
                Err(err) => {
                    set_result.set(None);
                    set_error.set(Some(err.message()));
                }
            }
            set_loading.set(false);
        });
    };

    {
        let initial = initial.clone();
        Effect::new(move |_| {
            if !initial.is_empty() {
                lookup(initial.clone());
            }
        });
    }

    let submit = move |_| lookup(code.get_untracked());

    view! {
        <section class="py-2">
            <EditorialPageHeader
                eyebrow="TRA CỨU"
                title="Tra cứu vận đơn"
                description="Nhập mã vận đơn để xem trạng thái và điểm đến. Thông tin người nhận được che để bảo vệ riêng tư."
            />

            <div class="mt-6 max-w-md">
                <form class="flex flex-col gap-3" on:submit=move |event| {
                    event.prevent_default();
                    submit(());
                }>
                    <Input
                        id="track-code"
                        label="Mã vận đơn"
                        value=code.get()
                        placeholder="SLG-20261205-000101"
                        disabled=loading.get()
                        on_input=Callback::new(move |value: String| set_code.set(value))
                    />
                    <Button
                        variant=ButtonVariant::Primary
                        disabled=loading.get()
                        on_click=Callback::new(move |_| submit(()))
                    >
                        {move || if loading.get() { "Đang tra cứu…" } else { "Tra cứu" }}
                    </Button>
                </form>
            </div>

            <div class="mt-6 max-w-2xl">
                {move || {
                    if loading.get() {
                        return view! {
                            <div class="space-y-3">
                                <div class="h-9 w-full animate-pulse rounded-sm bg-surface-alt"></div>
                                <div class="h-9 w-2/3 animate-pulse rounded-sm bg-surface-alt"></div>
                            </div>
                        }.into_any();
                    }
                    if let Some(message) = error.get() {
                        return view! {
                            <EmptyNote>
                                <span class="text-danger">{message}</span>
                            </EmptyNote>
                        }.into_any();
                    }
                    let Some(payload) = result.get() else {
                        return view! {
                            {(!searched.get()).then(|| view! {
                                <EmptyNote>"Nhập mã vận đơn ở trên để xem hành trình."</EmptyNote>
                            })}
                        }.into_any();
                    };

                    let vendor = text(&payload, "trackingCode");
                    let status = text(&payload, "status");
                    let recipient = text(&payload, "recipientName");
                    let destination = text(&payload, "destination");
                    let eta = text(&payload, "estimatedDeliveryDate");

                    view! {
                        <EditorialSection title="Kết quả">
                            <dl class="divide-y divide-line">
                                <Row label="Mã vận đơn" value=vendor />
                                <div class="flex items-baseline justify-between gap-4 py-2">
                                    <dt class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">"Trạng thái"</dt>
                                    <dd><StatusLabel tone=ui::order_status_tone(&status)>{ui::order_status_label(&status)}</StatusLabel></dd>
                                </div>
                                <Row label="Người nhận" value=recipient />
                                <Row label="Điểm đến" value=destination />
                                <Row label="Dự kiến giao" value=if eta.is_empty() { "—".to_string() } else { format_date(&eta) } />
                            </dl>
                        </EditorialSection>
                    }.into_any()
                }}
            </div>
        </section>
    }
}

#[component]
fn Row(#[prop(into)] label: String, #[prop(into)] value: String) -> impl IntoView {
    view! {
        <div class="flex items-baseline justify-between gap-4 py-2">
            <dt class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">{label}</dt>
            <dd class="text-right font-mono text-[11px] text-ink">
                {if value.is_empty() { "—".to_string() } else { value }}
            </dd>
        </div>
    }
}
