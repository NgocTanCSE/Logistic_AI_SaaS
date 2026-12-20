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

//! Tối ưu tuyến (`/optimize`) — app Điều phối.
//!
//! Backend (`tenant_crm.rs`):
//! - `GET /logistics/routing/jobs` (`trips:read`) — lịch sử job.
//! - `POST /logistics/routing/optimize-async` (`trips:dispatch`, app `tms`) —
//!   nhận `tripId` hoặc `orderIds[]`, trả job đã `COMPLETED`.
//! - `GET /logistics/routing/jobs/{jobId}` (`trips:read`) — payload + result.
//! - `POST /logistics/routing/jobs/{jobId}/apply` (`trips:dispatch`, app `tms`)
//!   — chỉ áp dụng được khi job `COMPLETED`.
//!
//! Trang gồm danh sách job (4 trạng thái), Drawer chi tiết (gọi đúng
//! `GET /logistics/routing/jobs/{id}`) và form tạo tối ưu chọn chuyến hoặc
//! chọn đơn có toạ độ.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use shared::api;
use shared::auth::{self, Portal};
use shared::format::format_datetime;
use ui::{
    Button, ButtonSize, ButtonVariant, Drawer, EmptyState, ErrorState, Input, LoadingRows, PageBar,
    Panel, PartialBanner, SegmentedFilter, Select, StatusChip, StatusTone,
};

use crate::pages::util::{load_trip_options, or_dash, rows_of, text_of};

const JOB_STATUSES: &[&str] = &["PENDING", "PROCESSING", "COMPLETED", "FAILED"];

fn job_status_label(status: &str) -> String {
    match status {
        "PENDING" => "Chờ xử lý".to_string(),
        "PROCESSING" | "RUNNING" => "Đang chạy".to_string(),
        "COMPLETED" => "Hoàn tất".to_string(),
        "FAILED" => "Thất bại".to_string(),
        other => other.replace('_', " ").to_lowercase(),
    }
}

fn job_status_tone(status: &str) -> StatusTone {
    match status {
        "COMPLETED" => StatusTone::Success,
        "FAILED" => StatusTone::Danger,
        "PROCESSING" | "RUNNING" => StatusTone::Info,
        "PENDING" => StatusTone::Warning,
        _ => StatusTone::Neutral,
    }
}

fn can_dispatch() -> bool {
    auth::current(Portal::Logistics).is_some_and(|s| s.allows("trips:dispatch"))
}

/// Định dạng giá trị JSON (chuỗi JSON có thể bọc ngoài) để hiển thị trong Drawer.
fn pretty_json_text(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "—".to_string();
    }
    match serde_json::from_str::<Value>(trimmed) {
        Ok(value) => serde_json::to_string_pretty(&value).unwrap_or_else(|_| trimmed.to_string()),
        Err(_) => trimmed.to_string(),
    }
}

fn pretty_json_value(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "—".to_string(),
        Some(Value::String(text)) => pretty_json_text(text),
        Some(other) => serde_json::to_string_pretty(other).unwrap_or_else(|_| other.to_string()),
    }
}

fn summary_of_result(result: Option<&Value>) -> Vec<(String, String)> {
    let parsed: Option<Value> = match result {
        Some(Value::String(text)) => serde_json::from_str(text).ok(),
        Some(other) => Some(other.clone()),
        None => None,
    };
    let Some(value) = parsed else {
        return Vec::new();
    };
    let mut items = Vec::new();
    let trip_id = text_of(&value, "tripId");
    if !trip_id.is_empty() {
        items.push(("Chuyến".to_string(), trip_id));
    }
    if let Some(routes) = value.get("routes").and_then(Value::as_array) {
        items.push(("Số tuyến".to_string(), routes.len().to_string()));
        for (index, route) in routes.iter().enumerate() {
            let route_trip = text_of(route, "tripId");
            let stops = route
                .get("route")
                .and_then(Value::as_array)
                .map(|list| list.len())
                .unwrap_or(0);
            items.push((
                format!("Tuyến {}", index + 1),
                format!(
                    "{} · {} điểm dừng",
                    if route_trip.is_empty() {
                        "—".to_string()
                    } else {
                        route_trip
                    },
                    stops
                ),
            ));
        }
    }
    let stops = value.get("stops").and_then(Value::as_array);
    if let Some(stops) = stops {
        items.push(("Số điểm dừng".to_string(), stops.len().to_string()));
    }
    items
}

#[component]
fn JobDetailDrawer(
    job_id: String,
    open: Signal<bool>,
    reload_token: Signal<u32>,
    on_close: Callback<()>,
    on_applied: Callback<String>,
) -> impl IntoView {
    let (detail, set_detail) = signal(None::<Value>);
    let (loading, set_loading) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (busy, set_busy) = signal(false);
    let (action_error, set_action_error) = signal(None::<String>);
    let (local_reload, set_local_reload) = signal(0_u32);

    let job_id = job_id.clone();
    let current_job = job_id.clone();

    Effect::new(move |_| {
        let _ = reload_token.get();
        let _ = local_reload.get();
        if !open.get() || job_id.is_empty() {
            return;
        }
        let id = job_id.clone();
        set_loading.set(true);
        set_error.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Logistics, &format!("/logistics/routing/jobs/{id}")).await {
                Ok(value) if open.get_untracked() => {
                    set_detail.set(Some(value));
                    set_loading.set(false);
                }
                Ok(_) => set_loading.set(false),
                Err(err) if open.get_untracked() => {
                    set_error.set(Some(err.message()));
                    set_loading.set(false);
                }
                Err(_) => set_loading.set(false),
            }
        });
    });

    Effect::new(move |_| {
        if !open.get() {
            set_detail.set(None);
            set_error.set(None);
        }
    });

    let retry = Callback::new(move |_: ()| set_local_reload.update(|value| *value += 1));

    let apply = Callback::new(move |_: ()| {
        if busy.get_untracked() {
            return;
        }
        let current_id = detail
            .get_untracked()
            .map(|row| text_of(&row, "id"))
            .filter(|id| !id.is_empty())
            .unwrap_or_else(|| current_job.clone());
        if current_id.is_empty() {
            set_action_error.set(Some("Thiếu mã job.".to_string()));
            return;
        }
        set_busy.set(true);
        set_action_error.set(None);
        spawn_local(async move {
            match api::post(
                Portal::Logistics,
                &format!("/logistics/routing/jobs/{current_id}/apply"),
                &json!({}),
            )
            .await
            {
                Ok(value) => {
                    let applied_trip = text_of(&value, "tripId");
                    let message = if applied_trip.is_empty() {
                        "Đã áp dụng tuyến tối ưu.".to_string()
                    } else {
                        format!("Đã áp dụng tuyến tối ưu cho chuyến {applied_trip}.")
                    };
                    set_busy.set(false);
                    set_local_reload.update(|value| *value += 1);
                    on_applied.run(message);
                }
                Err(err) => {
                    set_action_error.set(Some(err.message()));
                    set_busy.set(false);
                }
            }
        });
    });

    view! {
        <Drawer
            open=open
            title="Chi tiết job tối ưu"
            on_close=on_close
        >
            {move || {
                if loading.get() && detail.get().is_none() {
                    return view! { <LoadingRows columns=2 rows=4 /> }.into_any();
                }
                if let Some(message) = error.get() {
                    return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                }
                let Some(value) = detail.get() else {
                    return view! {
                        <EmptyState
                            title="Chưa có dữ liệu job"
                            description="Chọn một job trong lịch sử rồi bấm Chi tiết."
                        />
                    }
                    .into_any();
                };
                let id = text_of(&value, "id");
                let status = text_of(&value, "status");
                let created = format_datetime(&text_of(&value, "createdAt"));
                let completed = text_of(&value, "completedAt");
                let payload_text = pretty_json_value(value.get("payload"));
                let result_text = pretty_json_value(value.get("result"));
                let summary = summary_of_result(value.get("result"));
                let can_apply = can_dispatch() && status == "COMPLETED";
                let can_retry = can_dispatch() && matches!(status.as_str(), "FAILED" | "PENDING");

                view! {
                    <div class="space-y-4">
                        {move || action_error.get().map(|message| view! {
                            <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                        })}
                        <div class="flex flex-wrap items-center justify-between gap-2">
                            <span class="font-mono text-[12px] text-ink">{or_dash(id)}</span>
                            <StatusChip tone=job_status_tone(&status)>
                                {job_status_label(&status)}
                            </StatusChip>
                        </div>
                        <dl class="text-[12px]">
                            <div class="flex justify-between gap-3 border-b border-line py-2">
                                <dt class="text-ink-soft">"Tạo lúc"</dt>
                                <dd class="tabular-nums text-ink">{created}</dd>
                            </div>
                            <div class="flex justify-between gap-3 border-b border-line py-2">
                                <dt class="text-ink-soft">"Hoàn tất"</dt>
                                <dd class="tabular-nums text-ink">
                                    {if completed.is_empty() {
                                        "—".to_string()
                                    } else {
                                        format_datetime(&completed)
                                    }}
                                </dd>
                            </div>
                        </dl>

                        {(!summary.is_empty()).then(|| view! {
                            <section class="space-y-2">
                                <h3 class="text-[11px] font-semibold uppercase tracking-[0.14em] text-ink-faint">
                                    "Kết quả tóm tắt"
                                </h3>
                                <dl class="text-[12px]">
                                    {summary.into_iter().map(|(label, text)| view! {
                                        <div class="flex justify-between gap-3 border-b border-line py-2">
                                            <dt class="text-ink-soft">{label}</dt>
                                            <dd class="text-right font-medium text-ink">{text}</dd>
                                        </div>
                                    }).collect_view()}
                                </dl>
                            </section>
                        })}

                        <section class="space-y-2">
                            <h3 class="text-[11px] font-semibold uppercase tracking-[0.14em] text-ink-faint">
                                "Payload"
                            </h3>
                            <pre class="max-h-56 overflow-auto rounded-[8px] border border-line bg-surface-alt px-3 py-2 font-mono text-[11px] leading-5 text-ink-soft">
                                {payload_text}
                            </pre>
                        </section>

                        <section class="space-y-2">
                            <h3 class="text-[11px] font-semibold uppercase tracking-[0.14em] text-ink-faint">
                                "Kết quả"
                            </h3>
                            <pre class="max-h-56 overflow-auto rounded-[8px] border border-line bg-surface-alt px-3 py-2 font-mono text-[11px] leading-5 text-ink-soft">
                                {result_text}
                            </pre>
                        </section>

                        <div class="flex flex-wrap items-center justify-end gap-2">
                            <Button
                                size=ButtonSize::Sm
                                variant=ButtonVariant::Secondary
                                on_click=retry
                            >
                                "Tải lại"
                            </Button>
                            {can_apply.then(|| view! {
                                <Button
                                    size=ButtonSize::Sm
                                    variant=ButtonVariant::Primary
                                    disabled=busy.get()
                                    on_click=apply
                                >
                                    {move || if busy.get() { "Đang áp dụng…" } else { "Áp dụng" }}
                                </Button>
                            })}
                            {can_retry.then(|| view! {
                                <span class="text-[11px] text-ink-faint">
                                    "Chỉ job hoàn tất mới áp dụng được."
                                </span>
                            })}
                        </div>
                    </div>
                }
                .into_any()
            }}
        </Drawer>
    }
}

#[component]
fn CreateOptimizeForm(on_created: Callback<String>) -> impl IntoView {
    let (trip_options, set_trip_options) =
        signal(vec![("".to_string(), "Chọn chuyến".to_string())]);
    let (orders, set_orders) = signal(Vec::<Value>::new());
    let (orders_error, set_orders_error) = signal(None::<String>);
    let (trip_id, set_trip_id) = signal(String::new());
    let (selected_orders, set_selected_orders) = signal(Vec::<String>::new());
    let (manual_orders, set_manual_orders) = signal(String::new());
    let (busy, set_busy) = signal(false);
    let (error, set_error) = signal(None::<String>);

    Effect::new(move |_| {
        spawn_local(async move {
            set_trip_options.set(load_trip_options(Some("Chọn chuyến")).await);
            match api::get(Portal::Logistics, "/orders?page=1&limit=200").await {
                Ok(value) => {
                    set_orders.set(rows_of(&value));
                    set_orders_error.set(None);
                }
                Err(err) => set_orders_error.set(Some(err.message())),
            }
        });
    });

    let submit = Callback::new(move |_: ()| {
        if busy.get_untracked() {
            return;
        }
        let trip_value = trip_id.get_untracked();
        let mut order_ids: Vec<String> = selected_orders.get_untracked();
        for part in manual_orders
            .get_untracked()
            .split(|ch: char| ch == ',' || ch == '\n' || ch == ';' || ch.is_whitespace())
        {
            let trimmed = part.trim();
            if !trimmed.is_empty() && !order_ids.iter().any(|id| id == trimmed) {
                order_ids.push(trimmed.to_string());
            }
        }
        if trip_value.trim().is_empty() && order_ids.is_empty() {
            set_error.set(Some(
                "Chọn một chuyến hoặc ít nhất một đơn để tối ưu tuyến.".to_string(),
            ));
            return;
        }
        let mut body = json!({});
        if let Some(object) = body.as_object_mut() {
            if !trip_value.trim().is_empty() {
                object.insert(
                    "tripId".to_string(),
                    Value::String(trip_value.trim().to_string()),
                );
            }
            if !order_ids.is_empty() {
                object.insert(
                    "orderIds".to_string(),
                    Value::Array(order_ids.iter().cloned().map(Value::String).collect()),
                );
            }
        }
        set_busy.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::post(
                Portal::Logistics,
                "/logistics/routing/optimize-async",
                &body,
            )
            .await
            {
                Ok(value) => {
                    let job_id = text_of(&value, "id");
                    let stops = value
                        .get("stops")
                        .and_then(Value::as_array)
                        .map(|list| list.len())
                        .unwrap_or(0);
                    set_trip_id.set(String::new());
                    set_selected_orders.set(Vec::new());
                    set_manual_orders.set(String::new());
                    set_busy.set(false);
                    on_created.run(if job_id.is_empty() {
                        format!("Đã tối ưu tuyến ({stops} điểm dừng).")
                    } else {
                        format!("Đã tối ưu tuyến ({stops} điểm dừng), job {job_id}.")
                    });
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_busy.set(false);
                }
            }
        });
    });

    view! {
        <Panel index="01" label="LÀM" title="Tạo tối ưu tuyến">
            <div class="space-y-4">
                <div class="grid gap-3 md:grid-cols-2">
                    <Select
                        id="optimize-trip"
                        label="Chuyến cần tối ưu"
                        value=trip_id.get()
                        options=trip_options.get()
                        disabled=busy.get()
                        on_change=Callback::new(move |value| set_trip_id.set(value))
                    />
                    <Input
                        id="optimize-manual-orders"
                        label="Mã đơn (cách nhau dấu phẩy)"
                        value=manual_orders.get()
                        placeholder="order-1, order-2"
                        disabled=busy.get()
                        on_input=Callback::new(move |value| set_manual_orders.set(value))
                    />
                </div>

                <div class="space-y-2">
                    <p class="text-[12px] font-medium text-ink-soft">
                        "Hoặc chọn đơn có toạ độ giao hàng"
                    </p>
                    {move || {
                        if let Some(message) = orders_error.get() {
                            return view! {
                                <p class="text-[11px] text-danger">
                                    {format!("Không tải được danh sách đơn: {message}. Vẫn có thể nhập mã đơn hoặc chọn chuyến.")}
                                </p>
                            }
                            .into_any();
                        }
                        let list = orders.get();
                        if list.is_empty() {
                            return view! {
                                <p class="text-[11px] text-ink-faint">
                                    "Chưa có đơn nào trong 200 đơn gần nhất."
                                </p>
                            }
                            .into_any();
                        }
                        let located: Vec<Value> = list
                            .into_iter()
                            .filter(|order| {
                                order.get("lat").and_then(Value::as_f64).is_some()
                                    && order.get("lng").and_then(Value::as_f64).is_some()
                            })
                            .take(80)
                            .collect();
                        if located.is_empty() {
                            return view! {
                                <p class="text-[11px] text-ink-faint">
                                    "Chưa có đơn nào có toạ độ giao hàng."
                                </p>
                            }
                            .into_any();
                        }
                        view! {
                            <div class="max-h-56 overflow-y-auto rounded-[8px] border border-line">
                                <ul class="divide-y divide-line">
                                    {located.into_iter().map(|order| {
                                        let id = text_of(&order, "id");
                                        let code = text_of(&order, "trackingCode");
                                        let recipient = text_of(&order, "recipientName");
                                        let id_for_check = id.clone();
                                        let checked = move || {
                                            selected_orders.get().iter().any(|item| item == &id_for_check)
                                        };
                                        let toggle = {
                                            let id_value = id.clone();
                                            Callback::new(move |on: bool| {
                                                set_selected_orders.update(|list| {
                                                    if on {
                                                        if !list.contains(&id_value) {
                                                            list.push(id_value.clone());
                                                        }
                                                    } else {
                                                        list.retain(|item| item != &id_value);
                                                    }
                                                });
                                            })
                                        };
                                        view! {
                                            <li class="flex items-center justify-between gap-3 px-3 py-2">
                                                <label class="flex min-w-0 flex-1 cursor-pointer items-center gap-2">
                                                    <input
                                                        type="checkbox"
                                                        class="h-4 w-4 rounded-[4px] border border-line-strong accent-accent"
                                                        prop:checked=checked
                                                        on:change=move |event| toggle.run(event_target_checked(&event))
                                                    />
                                                    <span class="font-mono text-[11px] text-ink">
                                                        {if code.is_empty() { id } else { code }}
                                                    </span>
                                                    <span class="truncate text-[11px] text-ink-soft">
                                                        {recipient}
                                                    </span>
                                                </label>
                                            </li>
                                        }
                                        .into_any()
                                    }).collect_view()}
                                </ul>
                            </div>
                        }
                        .into_any()
                    }}
                    <p class="text-[11px] text-ink-faint">
                        "Đơn không có toạ độ (lat/lng) không tối ưu được; backend sẽ báo nếu thiếu."
                    </p>
                </div>

                {move || error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}
                <Button
                    variant=ButtonVariant::Primary
                    disabled=busy.get()
                    on_click=submit
                >
                    {move || if busy.get() { "Đang tối ưu…" } else { "Tối ưu tuyến" }}
                </Button>
            </div>
        </Panel>
    }
}

#[component]
pub fn Optimize() -> impl IntoView {
    let (jobs, set_jobs) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (action_error, set_action_error) = signal(None::<String>);
    let (filter, set_filter) = signal(String::new());
    let (busy, set_busy) = signal(false);
    let (detail_open, set_detail_open) = signal(false);
    let (detail_id, set_detail_id) = signal(String::new());
    let (detail_token, set_detail_token) = signal(0_u32);

    let may_operate = can_dispatch();

    Effect::new(move |_| {
        let _ = reload.get();
        let status = filter.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            let mut path = String::from("/logistics/routing/jobs?limit=100&page=1");
            if !status.is_empty() {
                path.push_str(&format!("&status={status}"));
            }
            match api::get(Portal::Logistics, &path).await {
                Ok(value) => {
                    set_jobs.set(rows_of(&value));
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_loading.set(false);
                }
            }
        });
    });

    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));

    let bump = Callback::new(move |message: String| {
        if !message.is_empty() {
            set_notice.set(Some(message));
        }
        set_detail_token.update(|value| *value += 1);
        set_reload.update(|value| *value += 1);
    });

    let open_detail = Callback::new(move |id: String| {
        if id.is_empty() {
            return;
        }
        set_detail_id.set(id);
        set_action_error.set(None);
        set_detail_open.set(true);
    });

    let apply_inline = Callback::new(move |id: String| {
        if busy.get_untracked() || id.is_empty() {
            return;
        }
        set_busy.set(true);
        set_notice.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            match api::post(
                Portal::Logistics,
                &format!("/logistics/routing/jobs/{id}/apply"),
                &json!({}),
            )
            .await
            {
                Ok(value) => {
                    let trip = text_of(&value, "tripId");
                    set_notice.set(Some(if trip.is_empty() {
                        "Đã áp dụng tuyến tối ưu.".to_string()
                    } else {
                        format!("Đã áp dụng tuyến tối ưu cho chuyến {trip}.")
                    }));
                    set_detail_token.update(|value| *value += 1);
                    set_reload.update(|value| *value += 1);
                }
                Err(err) => set_action_error.set(Some(err.message())),
            }
            set_busy.set(false);
        });
    });

    let filter_options: Vec<(String, String)> =
        std::iter::once(("".to_string(), "Tất cả".to_string()))
            .chain(
                JOB_STATUSES
                    .iter()
                    .map(|status| ((*status).to_string(), job_status_label(status))),
            )
            .collect();

    view! {
        <section class="py-2">
            <PageBar
                eyebrow="02 · VẬN TẢI · TỐI ƯU"
                title="Tối ưu tuyến"
                description="Tạo job tối ưu thứ tự điểm dừng và áp dụng kết quả vào chuyến."
            />

            <div class="mt-4 space-y-4">
                {move || notice.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Success>
                        <span class="flex-1">{message}</span>
                        <button
                            type="button"
                            class="ml-auto text-ink-faint hover:text-ink"
                            aria-label="Đóng thông báo"
                            on:click=move |_| set_notice.set(None)
                        >"×"</button>
                    </PartialBanner>
                })}
                {move || action_error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>
                        <span class="flex-1">{message}</span>
                        <button
                            type="button"
                            class="ml-auto text-ink-faint hover:text-ink"
                            aria-label="Đóng lỗi"
                            on:click=move |_| set_action_error.set(None)
                        >"×"</button>
                    </PartialBanner>
                })}

                {may_operate.then(|| view! {
                    <CreateOptimizeForm on_created=bump />
                })}

                <Panel index="02" label="DANH SÁCH" title="Lịch sử tối ưu">
                    <div class="mb-3">
                        <SegmentedFilter
                            options=filter_options
                            value=Signal::derive(move || filter.get())
                            on_change=Callback::new(move |value| set_filter.set(value))
                        />
                    </div>

                    {move || {
                        if loading.get() {
                            return view! { <LoadingRows columns=4 rows=5 /> }.into_any();
                        }
                        if let Some(message) = error.get() {
                            return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                        }
                        let list = jobs.get();
                        if list.is_empty() {
                            return view! {
                                <EmptyState
                                    title="Chưa có job tối ưu"
                                    description="Chọn chuyến hoặc đơn ở trên rồi bấm Tối ưu tuyến."
                                />
                            }
                            .into_any();
                        }
                        view! {
                            <ul class="divide-y divide-line border-y border-line">
                                {list.into_iter().map(|job| {
                                    let id = text_of(&job, "id");
                                    let status = text_of(&job, "status");
                                    let created = format_datetime(&text_of(&job, "createdAt"));
                                    let completed = text_of(&job, "completedAt");
                                    let created_done = if completed.is_empty() {
                                        "—".to_string()
                                    } else {
                                        format_datetime(&completed)
                                    };
                                    let id_detail = id.clone();
                                    let id_apply = id.clone();
                                    let can_apply = may_operate && status == "COMPLETED";
                                    view! {
                                        <li class="flex flex-col gap-2 py-3">
                                            <div class="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
                                                <span class="font-mono text-[12px] font-semibold text-ink">
                                                    {or_dash(id.clone())}
                                                </span>
                                                <StatusChip tone=job_status_tone(&status)>
                                                    {job_status_label(&status)}
                                                </StatusChip>
                                            </div>
                                            <div class="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1 text-[11px] text-ink-soft">
                                                <span class="font-mono text-[10px] text-ink-faint">
                                                    {format!("Tạo {created}")}
                                                </span>
                                                <span class="font-mono text-[10px] text-ink-faint">
                                                    {format!("Xong {created_done}")}
                                                </span>
                                            </div>
                                            <div class="flex flex-wrap items-center gap-1.5">
                                                <Button
                                                    size=ButtonSize::Sm
                                                    variant=ButtonVariant::Secondary
                                                    on_click=Callback::new(move |_: ()| open_detail.run(id_detail.clone()))
                                                >
                                                    "Chi tiết"
                                                </Button>
                                                {can_apply.then(|| view! {
                                                    <Button
                                                        size=ButtonSize::Sm
                                                        variant=ButtonVariant::Primary
                                                        disabled=busy.get()
                                                        on_click=Callback::new(move |_: ()| apply_inline.run(id_apply.clone()))
                                                    >
                                                        "Áp dụng"
                                                    </Button>
                                                })}
                                            </div>
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                        }
                        .into_any()
                    }}
                </Panel>
            </div>

            <JobDetailDrawer
                job_id=detail_id.get()
                open=Signal::derive(move || detail_open.get())
                reload_token=Signal::derive(move || detail_token.get())
                on_close=Callback::new(move |_: ()| set_detail_open.set(false))
                on_applied=bump
            />
        </section>
    }
}
