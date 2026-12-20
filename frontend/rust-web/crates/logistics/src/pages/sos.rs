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

//! Cảnh báo SOS (`/sos`) — app Điều phối.
//!
//! Backend (`tenant_finance.rs`):
//! - `GET /logistics/sos` (`sos:manage`) — danh sách, lọc `status`.
//! - `GET /logistics/sos/{id}` (`sos:manage`) — chi tiết.
//! - `POST /logistics/sos` (`sos:manage`, app `tms` hoặc `driver`) — tạo,
//!   `driverId` bắt buộc; `tripId` nếu có phải thuộc chính tài xế đó.
//! - `POST /logistics/sos/{id}/acknowledge` (`sos:manage`, app `tms`) — chỉ
//!   khi trạng thái `OPEN`.
//! - `POST /logistics/sos/{id}/resolve` (`sos:manage`, app `tms`) — không cần
//!   body; chưa `RESOLVED` là gọi được.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use shared::api;
use shared::auth::{self, Portal};
use shared::format::format_datetime;
use ui::{
    Button, ButtonSize, ButtonVariant, DefinitionList, Drawer, EmptyState, ErrorState, LoadingRows,
    PageBar, Panel, PartialBanner, SegmentedFilter, Select, StatusChip, StatusTone, Textarea,
};

use crate::pages::util::{
    load_driver_options, nested_text, or_dash, rows_of, text_of, with_selected_option,
};

fn sos_status_label(status: &str) -> String {
    match status {
        "OPEN" => "Đang mở".to_string(),
        "ACKNOWLEDGED" => "Đã tiếp nhận".to_string(),
        "RESOLVED" => "Đã đóng".to_string(),
        other => other.replace('_', " ").to_lowercase(),
    }
}

fn sos_status_tone(status: &str) -> StatusTone {
    match status {
        "OPEN" => StatusTone::Danger,
        "ACKNOWLEDGED" => StatusTone::Warning,
        "RESOLVED" => StatusTone::Success,
        _ => StatusTone::Neutral,
    }
}

fn can_manage() -> bool {
    auth::current(Portal::Logistics).is_some_and(|s| s.allows("sos:manage"))
}

// ---------------------------------------------------------------------------
// Drawer chi tiết: GET /logistics/sos/{id}
// ---------------------------------------------------------------------------

#[component]
fn SosDetailDrawer(
    sos_id: String,
    open: Signal<bool>,
    reload_token: Signal<u32>,
    on_close: Callback<()>,
    on_changed: Callback<String>,
) -> impl IntoView {
    let (detail, set_detail) = signal(None::<Value>);
    let (loading, set_loading) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (busy, set_busy) = signal(false);
    let (action_error, set_action_error) = signal(None::<String>);
    let (local_reload, set_local_reload) = signal(0_u32);
    let (current_id, set_current_id) = signal(sos_id.clone());

    Effect::new(move |_| {
        let _ = reload_token.get();
        let _ = local_reload.get();
        if !open.get() || sos_id.is_empty() {
            return;
        }
        let id = sos_id.clone();
        set_current_id.set(id.clone());
        set_loading.set(true);
        set_error.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Logistics, &format!("/logistics/sos/{id}")).await {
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

    let act = Callback::new(move |action: &'static str| {
        if busy.get_untracked() {
            return;
        }
        let id = current_id.get_untracked();
        if id.is_empty() {
            set_action_error.set(Some("Thiếu mã SOS.".to_string()));
            return;
        }
        set_busy.set(true);
        set_action_error.set(None);
        spawn_local(async move {
            let path = match action {
                "acknowledge" => format!("/logistics/sos/{id}/acknowledge"),
                _ => format!("/logistics/sos/{id}/resolve"),
            };
            match api::post(Portal::Logistics, &path, &json!({})).await {
                Ok(_) => {
                    let message = if action == "acknowledge" {
                        "Đã tiếp nhận cảnh báo SOS.".to_string()
                    } else {
                        "Đã đóng cảnh báo SOS.".to_string()
                    };
                    set_busy.set(false);
                    set_local_reload.update(|value| *value += 1);
                    on_changed.run(message);
                }
                Err(err) => {
                    set_action_error.set(Some(err.message()));
                    set_busy.set(false);
                }
            }
        });
    });

    view! {
        <Drawer open=open title="Chi tiết cảnh báo SOS" on_close=on_close>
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
                            title="Chưa có dữ liệu SOS"
                            description="Chọn một cảnh báo rồi bấm Chi tiết."
                        />
                    }
                    .into_any();
                };
                let id = text_of(&value, "id");
                let status = text_of(&value, "status");
                let driver_name = {
                    let name = text_of(&value, "driverName");
                    if name.is_empty() {
                        nested_text(&value, "driver.user.fullName")
                    } else {
                        name
                    }
                };
                let driver_phone = text_of(&value, "driverPhone");
                let trip_code = {
                    let code = text_of(&value, "tripCode");
                    if code.is_empty() {
                        text_of(&value, "tripId")
                    } else {
                        code
                    }
                };
                let message = text_of(&value, "message");
                let may_act = can_manage();
                let status_actions = status.clone();
                let fields = vec![
                    ("Mã SOS".to_string(), or_dash(id)),
                    ("Trạng thái".to_string(), sos_status_label(&status)),
                    (
                        "Tài xế".to_string(),
                        or_dash(match (driver_name.is_empty(), driver_phone.is_empty()) {
                            (false, false) => format!("{driver_name} · {driver_phone}"),
                            (false, true) => driver_name,
                            (true, false) => driver_phone,
                            (true, true) => String::new(),
                        }),
                    ),
                    ("Chuyến".to_string(), or_dash(trip_code)),
                    ("Lời nhắn".to_string(), or_dash(message)),
                    (
                        "Tạo lúc".to_string(),
                        format_datetime(&text_of(&value, "createdAt")),
                    ),
                    (
                        "Cập nhật".to_string(),
                        format_datetime(&text_of(&value, "updatedAt")),
                    ),
                ];
                view! {
                    <div class="space-y-4">
                        {move || action_error.get().map(|message| view! {
                            <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                        })}
                        <div class="flex items-center justify-between gap-2">
                            <span class="text-[11px] font-semibold uppercase tracking-[0.14em] text-ink-faint">
                                "Thông tin cảnh báo"
                            </span>
                            <StatusChip tone=sos_status_tone(&status)>
                                {sos_status_label(&status)}
                            </StatusChip>
                        </div>
                        <DefinitionList items=fields />
                        {may_act.then(|| {
                            let status_actions = status_actions.clone();
                            view! {
                                <div class="flex flex-wrap items-center justify-end gap-2">
                                    {(status_actions == "OPEN").then(|| view! {
                                        <Button
                                            size=ButtonSize::Sm
                                            variant=ButtonVariant::Primary
                                            disabled=busy.get()
                                            on_click=Callback::new(move |_: ()| act.run("acknowledge"))
                                        >
                                            "Tiếp nhận"
                                        </Button>
                                    })}
                                    {(status_actions != "RESOLVED").then(|| view! {
                                        <Button
                                            size=ButtonSize::Sm
                                            variant=ButtonVariant::Secondary
                                            disabled=busy.get()
                                            on_click=Callback::new(move |_: ()| act.run("resolve"))
                                        >
                                            "Đóng SOS"
                                        </Button>
                                    })}
                                </div>
                            }
                        })}
                    </div>
                }
                .into_any()
            }}
        </Drawer>
    }
}

// ---------------------------------------------------------------------------
// Drawer tạo SOS: POST /logistics/sos
// ---------------------------------------------------------------------------

#[component]
fn CreateSosDrawer(
    open: Signal<bool>,
    on_close: Callback<()>,
    on_created: Callback<String>,
) -> impl IntoView {
    let (drivers, set_drivers) = signal(vec![("".to_string(), "Chọn tài xế".to_string())]);
    let (trip_choices, set_trip_choices) =
        signal(vec![("".to_string(), "Không gắn chuyến".to_string())]);
    let (all_trips, set_all_trips) = signal(Vec::<Value>::new());
    let (driver, set_driver) = signal(String::new());
    let (trip, set_trip) = signal(String::new());
    let (message, set_message) = signal(String::new());
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    // Nạp danh sách tài xế và toàn bộ chuyến mỗi khi mở Drawer.
    Effect::new(move |_| {
        if !open.get() {
            return;
        }
        let driver_selected = driver.get_untracked();
        spawn_local(async move {
            let driver_options = with_selected_option(
                load_driver_options(Some("Chọn tài xế")).await,
                &driver_selected,
            );
            set_drivers.set(driver_options);
            if let Ok(value) = api::get(Portal::Logistics, "/logistics/trips?limit=100").await {
                set_all_trips.set(rows_of(&value));
            }
        });
    });

    // Lọc chuyến theo tài xế đang chọn: backend đòi `trip.driverId == driverId`.
    // Chửi đã chọn không còn hợp lệ thì bỏ chọn để không gửi cặp sai.
    Effect::new(move |_| {
        if !open.get() {
            return;
        }
        let driver_selected = driver.get();
        let trip_selected = trip.get_untracked();
        let mut options = vec![("".to_string(), "Không gắn chuyến".to_string())];
        let mut seen = Vec::<String>::new();
        for row in all_trips.get() {
            let id = text_of(&row, "id");
            if id.is_empty() || seen.contains(&id) {
                continue;
            }
            let row_driver = text_of(&row, "driverId");
            if !driver_selected.is_empty()
                && !row_driver.is_empty()
                && row_driver != driver_selected
            {
                continue;
            }
            seen.push(id.clone());
            let code = {
                let code = text_of(&row, "tripCode");
                if code.is_empty() {
                    id.clone()
                } else {
                    code
                }
            };
            let status = text_of(&row, "status");
            options.push((id, format!("{code} · {status}")));
        }
        let still_available =
            trip_selected.is_empty() || options.iter().any(|(value, _)| value == &trip_selected);
        if !still_available {
            set_trip.set(String::new());
        }
        set_trip_choices.set(options);
    });

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let driver_value = driver.get_untracked().trim().to_string();
        if driver_value.is_empty() {
            set_form_error.set(Some("Chọn tài xế gây cảnh báo SOS.".to_string()));
            return;
        }
        let mut body = json!({ "driverId": driver_value });
        if let Some(object) = body.as_object_mut() {
            let trip_value = trip.get_untracked().trim().to_string();
            if !trip_value.is_empty() {
                object.insert("tripId".to_string(), Value::String(trip_value));
            }
            let message_value = message.get_untracked().trim().to_string();
            if !message_value.is_empty() {
                object.insert("message".to_string(), Value::String(message_value));
            }
        }
        set_saving.set(true);
        set_form_error.set(None);
        spawn_local(async move {
            match api::post(Portal::Logistics, "/logistics/sos", &body).await {
                Ok(_) => {
                    set_driver.set(String::new());
                    set_trip.set(String::new());
                    set_message.set(String::new());
                    set_saving.set(false);
                    on_created.run("Đã tạo cảnh báo SOS.".to_string());
                }
                Err(err) => {
                    set_form_error.set(Some(err.message()));
                    set_saving.set(false);
                }
            }
        });
    });

    view! {
        <Drawer open=open title="Tạo cảnh báo SOS" on_close=on_close>
            <form class="flex flex-col gap-3" on:submit=move |event| {
                event.prevent_default();
                submit.run(());
            }>
                <p class="text-[12px] text-ink-soft">
                    "Nếu gắn chuyến, chuyến phải đang thuộc đúng tài xế được chọn."
                </p>
                <Select
                    id="sos-driver"
                    label="Tài xế"
                    value=driver.get()
                    options=drivers.get()
                    disabled=saving.get()
                    on_change=Callback::new(move |value| {
                        if value != driver.get_untracked() {
                            set_trip.set(String::new());
                        }
                        set_driver.set(value);
                        set_form_error.set(None);
                    })
                />
                <Select
                    id="sos-trip"
                    label="Chuyến (tuỳ chọn)"
                    value=trip.get()
                    options=trip_choices.get()
                    disabled=saving.get()
                    on_change=Callback::new(move |value| set_trip.set(value))
                />
                <Textarea
                    id="sos-message"
                    label="Lời nhắn"
                    value=message.get()
                    disabled=saving.get()
                    on_input=Callback::new(move |value| set_message.set(value))
                />
                {move || form_error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}
                <div class="mt-2 flex items-center justify-end gap-2">
                    <Button variant=ButtonVariant::Secondary on_click=on_close>
                        "Huỷ"
                    </Button>
                    <Button variant=ButtonVariant::Primary button_type="submit" disabled=saving.get()>
                        {move || if saving.get() { "Đang tạo…" } else { "Tạo SOS" }}
                    </Button>
                </div>
            </form>
        </Drawer>
    }
}

// ---------------------------------------------------------------------------
// Trang /sos
// ---------------------------------------------------------------------------

#[component]
pub fn Sos() -> impl IntoView {
    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (action_error, set_action_error) = signal(None::<String>);
    let (filter, set_filter) = signal(String::new());
    let (busy, set_busy) = signal(String::new());
    let (detail_open, set_detail_open) = signal(false);
    let (detail_id, set_detail_id) = signal(String::new());
    let (detail_token, set_detail_token) = signal(0_u32);
    let (create_open, set_create_open) = signal(false);

    let may_manage = can_manage();

    Effect::new(move |_| {
        let _ = reload.get();
        let status = filter.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            let mut path = String::from("/logistics/sos?limit=100");
            if !status.is_empty() {
                path.push_str(&format!("&status={status}"));
            }
            match api::get(Portal::Logistics, &path).await {
                Ok(value) => {
                    set_rows.set(rows_of(&value));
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

    let refresh = Callback::new(move |message: String| {
        if !message.is_empty() {
            set_notice.set(Some(message));
        }
        set_detail_token.update(|value| *value += 1);
        set_reload.update(|value| *value += 1);
    });

    let action = Callback::new(move |(id, kind): (String, &'static str)| {
        if id.is_empty() || busy.get_untracked() == id {
            return;
        }
        set_busy.set(id.clone());
        set_notice.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            let path = match kind {
                "acknowledge" => format!("/logistics/sos/{id}/acknowledge"),
                _ => format!("/logistics/sos/{id}/resolve"),
            };
            match api::post(Portal::Logistics, &path, &json!({})).await {
                Ok(_) => {
                    set_notice.set(Some(if kind == "acknowledge" {
                        "Đã tiếp nhận cảnh báo SOS.".to_string()
                    } else {
                        "Đã đóng cảnh báo SOS.".to_string()
                    }));
                    set_detail_token.update(|value| *value += 1);
                    set_reload.update(|value| *value += 1);
                }
                Err(err) => set_action_error.set(Some(err.message())),
            }
            set_busy.set(String::new());
        });
    });

    let filter_options: Vec<(String, String)> =
        std::iter::once(("".to_string(), "Tất cả".to_string()))
            .chain(
                ["OPEN", "ACKNOWLEDGED", "RESOLVED"]
                    .into_iter()
                    .map(|status| (status.to_string(), sos_status_label(status))),
            )
            .collect();

    view! {
        <section class="py-2">
            <PageBar
                eyebrow="01 · NGOẠI LỆ · KHẨN"
                title="Cảnh báo SOS"
                description="Cảnh báo khẩn từ tài xế: tiếp nhận, theo dõi và đóng khi xử lý xong."
                actions=view! {
                    {may_manage.then(|| view! {
                        <Button
                            variant=ButtonVariant::Primary
                            on_click=Callback::new(move |_: ()| {
                                set_action_error.set(None);
                                set_create_open.set(true);
                            })
                        >
                            "Tạo SOS"
                        </Button>
                    })}
                }.into_any()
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

                <Panel index="01" label="DANH SÁCH" title="Cảnh báo đang ghi nhận">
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
                        let list = rows.get();
                        if list.is_empty() {
                            return view! {
                                <EmptyState
                                    title="Chưa có cảnh báo SOS"
                                    description="Cảnh báo từ app tài xế hoặc tạo tay sẽ hiện ở đây."
                                />
                            }
                            .into_any();
                        }
                        view! {
                            <ul class="divide-y divide-line border-y border-line">
                                {list.into_iter().map(|row| {
                                    let id = text_of(&row, "id");
                                    let status = text_of(&row, "status");
                                    let driver_name = {
                                        let name = text_of(&row, "driverName");
                                        if name.is_empty() {
                                            nested_text(&row, "driver.user.fullName")
                                        } else {
                                            name
                                        }
                                    };
                                    let trip_code = {
                                        let code = text_of(&row, "tripCode");
                                        if code.is_empty() {
                                            text_of(&row, "tripId")
                                        } else {
                                            code
                                        }
                                    };
                                    let message_text = text_of(&row, "message");
                                    let created = format_datetime(&text_of(&row, "createdAt"));
                                    let busy_here = busy.get() == id;
                                    let id_detail = id.clone();
                                    let id_ack = id.clone();
                                    let id_resolve = id.clone();
                                    let may_act = may_manage;
                                    let status_chip = status.clone();
                                    let status_ack = status.clone();
                                    let status_resolve = status.clone();
                                    view! {
                                        <li class="flex flex-col gap-2 py-3">
                                            <div class="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
                                                <span class="flex min-w-0 items-baseline gap-2">
                                                    <span class="text-[13px] font-medium text-ink">
                                                        {or_dash(driver_name)}
                                                    </span>
                                                    {(!trip_code.is_empty()).then(|| view! {
                                                        <span class="font-mono text-[10px] text-ink-faint">
                                                            {trip_code}
                                                        </span>
                                                    })}
                                                </span>
                                                <StatusChip tone=sos_status_tone(&status_chip)>
                                                    {sos_status_label(&status_chip)}
                                                </StatusChip>
                                            </div>
                                            <div class="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1 text-[11px] text-ink-soft">
                                                <span class="min-w-0 truncate">{or_dash(message_text)}</span>
                                                <span class="font-mono text-[10px] text-ink-faint">{created}</span>
                                            </div>
                                            <div class="flex flex-wrap items-center gap-1.5">
                                                <Button
                                                    size=ButtonSize::Sm
                                                    variant=ButtonVariant::Secondary
                                                    on_click=Callback::new(move |_: ()| {
                                                        set_detail_id.set(id_detail.clone());
                                                        set_detail_open.set(true);
                                                    })
                                                >
                                                    "Chi tiết"
                                                </Button>
                                                {(may_act && status_ack == "OPEN").then(|| view! {
                                                    <Button
                                                        size=ButtonSize::Sm
                                                        variant=ButtonVariant::Primary
                                                        disabled=busy_here
                                                        on_click=Callback::new(move |_: ()| {
                                                            action.run((id_ack.clone(), "acknowledge"))
                                                        })
                                                    >
                                                        "Tiếp nhận"
                                                    </Button>
                                                })}
                                                {(may_act && status_resolve != "RESOLVED").then(|| view! {
                                                    <Button
                                                        size=ButtonSize::Sm
                                                        variant=ButtonVariant::Secondary
                                                        disabled=busy_here
                                                        on_click=Callback::new(move |_: ()| {
                                                            action.run((id_resolve.clone(), "resolve"))
                                                        })
                                                    >
                                                        "Đóng"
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

            <SosDetailDrawer
                sos_id=detail_id.get()
                open=Signal::derive(move || detail_open.get())
                reload_token=Signal::derive(move || detail_token.get())
                on_close=Callback::new(move |_: ()| set_detail_open.set(false))
                on_changed=refresh
            />

            <CreateSosDrawer
                open=Signal::derive(move || create_open.get())
                on_close=Callback::new(move |_: ()| set_create_open.set(false))
                on_created=Callback::new(move |message: String| {
                    set_create_open.set(false);
                    set_notice.set(Some(message));
                    set_reload.update(|value| *value += 1);
                })
            />
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_labels_and_tones_cover_known_states() {
        for status in ["OPEN", "ACKNOWLEDGED", "RESOLVED", "KHONG_BIET"] {
            assert!(!sos_status_label(status).is_empty(), "{status}");
        }
        assert_eq!(sos_status_tone("OPEN"), StatusTone::Danger);
        assert_eq!(sos_status_tone("RESOLVED"), StatusTone::Success);
    }
}
