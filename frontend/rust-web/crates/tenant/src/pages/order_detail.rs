//! Chi tiết đơn hàng theo mã vận đơn.
//!
//! Backend trả object đầy đủ (`GET /orders/track/{code}`) gồm dòng hàng và sự
//! kiện tracking. Trang này đọc đúng object đó, không dựng lại từ danh sách.

use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::use_location;
use serde_json::Value;

use shared::api;
use shared::auth::Portal;
use shared::format::{format_currency, format_datetime};
use ui::{Button, ButtonVariant, EditorialPageHeader, EditorialSection, EmptyNote, StatusLabel};

fn text(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn money(row: &Value, key: &str) -> String {
    format_currency(row.get(key).and_then(Value::as_f64).unwrap_or(0.0))
}

#[component]
pub fn OrderDetail() -> impl IntoView {
    let location = use_location();
    let (order, set_order) = signal(Value::Null);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);

    let reload = move || {
        let code = location
            .pathname
            .get_untracked()
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_string();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Tenant, &format!("/orders/track/{code}")).await {
                Ok(value) => {
                    set_order.set(value);
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_loading.set(false);
                }
            }
        });
    };
    reload();

    let retry = Callback::new(move |_| reload());

    view! {
        <section class="py-2">
            {move || {
                if loading.get() {
                    return view! {
                        <div class="max-w-2xl space-y-3">
                            <div class="h-3 w-40 animate-pulse rounded-sm bg-surface-alt"></div>
                            <div class="h-8 w-72 animate-pulse rounded-sm bg-surface-alt"></div>
                            <div class="h-3 w-full animate-pulse rounded-sm bg-surface-alt"></div>
                        </div>
                    }.into_any();
                }
                if let Some(message) = error.get() {
                    return view! {
                        <EditorialPageHeader
                            eyebrow="VẬN HÀNH · ĐƠN HÀNG"
                            title="Không tải được đơn"
                            description="Kiểm tra mã vận đơn hoặc thử lại."
                        />
                        <div class="mt-6 max-w-2xl space-y-4">
                            <EmptyNote><span class="text-danger">{message}</span></EmptyNote>
                            <Button
                                variant=ButtonVariant::Secondary
                                on_click=retry
                            >"Thử lại"</Button>
                        </div>
                    }.into_any();
                }

                let row = order.get();
                let code = text(&row, "trackingCode");
                let status = text(&row, "status");
                let tone = ui::order_status_tone(&status);
                let label = ui::order_status_label(&status);
                let recipient = text(&row, "recipientName");
                let phone = text(&row, "recipientPhone");
                let address = text(&row, "recipientAddress");
                let created = format_datetime(&text(&row, "createdAt"));
                let cod = money(&row, "codAmount");
                let fee = money(&row, "shippingFee");
                let note = text(&row, "notes");
                let items = row
                    .get("items")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let events = row
                    .get("events")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();

                view! {
                    <EditorialPageHeader
                        eyebrow="VẬN HÀNH · ĐƠN HÀNG"
                        title=code
                        description="Chi tiết đơn, dòng hàng và hành trình ghi nhận."
                    />
                    <div class="mt-3"><StatusLabel tone=tone>{label}</StatusLabel></div>

                    <div class="mt-6 grid gap-6 lg:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
                        <div class="space-y-6">
                            <EditorialSection title="Dòng hàng">
                                {if items.is_empty() {
                                    view! { <EmptyNote>"Đơn chưa có dòng hàng."</EmptyNote> }.into_any()
                                } else {
                                    view! {
                                        <ul class="divide-y divide-line">
                                            {items.iter().map(|item| {
                                                let product = item.get("product").cloned().unwrap_or(Value::Null);
                                                let sku = text(&product, "sku");
                                                let name = text(&product, "name");
                                                let quantity = item.get("quantity").and_then(Value::as_i64).unwrap_or(0);
                                                view! {
                                                    <li class="flex items-baseline justify-between gap-4 py-2">
                                                        <div class="min-w-0">
                                                            <p class="truncate text-[12px] font-medium text-ink">{name}</p>
                                                            <p class="font-mono text-[10px] text-ink-faint">{sku}</p>
                                                        </div>
                                                        <span class="tabular-nums text-[12px] text-ink">"×"{quantity}</span>
                                                    </li>
                                                }
                                            }).collect_view()}
                                        </ul>
                                    }.into_any()
                                }}
                            </EditorialSection>

                            <EditorialSection title="Hành trình">
                                {if events.is_empty() {
                                    view! { <EmptyNote>"Chưa có sự kiện tracking."</EmptyNote> }.into_any()
                                } else {
                                    view! {
                                        <ol class="divide-y divide-line">
                                            {events.iter().map(|event| {
                                                let event_status = text(event, "status");
                                                let description = text(event, "description");
                                                let at = format_datetime(&text(event, "timestamp"));
                                                view! {
                                                    <li class="flex items-start gap-3 py-2">
                                                        <span class="mt-1.5 h-1.5 w-1.5 shrink-0 rounded-full bg-accent"></span>
                                                        <div class="min-w-0 flex-1">
                                                            <p class="text-[12px] font-medium text-ink">{description}</p>
                                                            <p class="text-[10px] text-ink-faint">{at}</p>
                                                        </div>
                                                        <StatusLabel tone=ui::order_status_tone(&event_status)>
                                                            {ui::order_status_label(&event_status)}
                                                        </StatusLabel>
                                                    </li>
                                                }
                                            }).collect_view()}
                                        </ol>
                                    }.into_any()
                                }}
                            </EditorialSection>
                        </div>

                        <EditorialSection title="Thông tin">
                            <dl class="divide-y divide-line">
                                <Row label="Người nhận" value=recipient />
                                <Row label="Điện thoại" value=phone />
                                <Row label="Địa chỉ" value=address />
                                <Row label="COD" value=cod />
                                <Row label="Phí vận chuyển" value=fee />
                                <Row label="Tạo lúc" value=created />
                                <Row label="Ghi chú" value=note />
                            </dl>
                        </EditorialSection>
                    </div>
                }.into_any()
            }}
        </section>
    }
}

#[component]
fn Row(#[prop(into)] label: String, #[prop(into)] value: String) -> impl IntoView {
    view! {
        <div class="flex items-baseline justify-between gap-4 py-2">
            <dt class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">{label}</dt>
            <dd class="max-w-[60%] text-right text-[12px] text-ink">
                {if value.is_empty() { "—".to_string() } else { value }}
            </dd>
        </div>
    }
}
