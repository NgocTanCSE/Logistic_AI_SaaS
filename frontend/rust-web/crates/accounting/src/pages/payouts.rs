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

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use shared::api::{self, ApiError};
use shared::auth::Portal;
use shared::format::{format_currency, format_datetime};
use ui::{
    Button, ButtonSize, ButtonVariant, ErrorState, LoadingRows, PageBar, Panel, PartialBanner,
    StatusDot, StatusTone,
};

fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| value.as_array())
        .cloned()
        .unwrap_or_default()
}

fn text_of(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn number_of(row: &Value, key: &str) -> f64 {
    row.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

fn status_tone(status: &str) -> StatusTone {
    match status {
        "APPROVED" => StatusTone::Success,
        "REJECTED" => StatusTone::Danger,
        _ => StatusTone::Warning,
    }
}

fn error_message(err: ApiError) -> String {
    if matches!(err, ApiError::Forbidden) {
        "Tài khoản không có quyền duyệt chi phí.".to_string()
    } else {
        err.message()
    }
}

#[component]
fn PayRow(item: Value, on_done: Callback<()>) -> impl IntoView {
    let id = text_of(&item, "id");
    let status = text_of(&item, "status");
    let (error, set_error) = signal(None::<String>);
    let (busy, set_busy) = signal(false);

    let approve = {
        let id = id.clone();
        Callback::new(move |_: ()| {
            let id = id.clone();
            if busy.get_untracked() {
                return;
            }
            set_busy.set(true);
            set_error.set(None);
            spawn_local(async move {
                match api::patch(
                    Portal::Accounting,
                    &format!("/logistics/finance/expenses/{id}/decision"),
                    &json!({"decision": "APPROVED"}),
                )
                .await
                {
                    Ok(_) => on_done.run(()),
                    Err(err) => set_error.set(Some(error_message(err))),
                }
                set_busy.set(false);
            });
        })
    };

    let reject = {
        let id = id.clone();
        Callback::new(move |_: ()| {
            let id = id.clone();
            if busy.get_untracked() {
                return;
            }
            set_busy.set(true);
            set_error.set(None);
            spawn_local(async move {
                match api::patch(
                    Portal::Accounting,
                    &format!("/logistics/finance/expenses/{id}/decision"),
                    &json!({"decision": "REJECTED"}),
                )
                .await
                {
                    Ok(_) => on_done.run(()),
                    Err(err) => set_error.set(Some(error_message(err))),
                }
                set_busy.set(false);
            });
        })
    };

    // `POST` quyết định chi đòi `finance:approve` (`tenant_finance.rs:635`).
    let may_approve =
        shared::auth::current(Portal::Accounting).is_some_and(|s| s.allows("finance:approve"));
    let can_decide = may_approve && matches!(status.as_str(), "PENDING" | "SUBMITTED");
    let driver = item
        .get("driver")
        .and_then(|driver| driver.get("user"))
        .and_then(|user| user.get("fullName"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    let (status_label, status_class) = if status == "APPROVED" {
        ("Đã duyệt".to_string(), "text-success")
    } else if status == "REJECTED" {
        ("Đã từ chối".to_string(), "text-danger")
    } else if status == "PENDING" || status == "SUBMITTED" {
        ("Chờ quyết định".to_string(), "text-warning")
    } else {
        (shared::format::code_label(&status), "text-ink-faint")
    };

    view! {
        <li class="space-y-2 py-3">
            <div class="flex items-center justify-between gap-3">
                <span class="flex items-center gap-2">
                    <StatusDot tone=status_tone(&status) />
                    <span class="font-mono text-[11px] text-ink">{shared::format::code_label(&text_of(&item, "category"))}</span>
                    <span class="text-[12px] text-ink-soft">{driver}</span>
                </span>
                <span class="tabular-nums text-[13px] font-semibold text-ink">
                    {format_currency(number_of(&item, "amount"))}
                </span>
            </div>
            <div class="flex flex-wrap items-center justify-between gap-2">
                <span class="text-[11px] text-ink-faint">
                    <span class=status_class>{status_label}</span>
                    {" · "}{format_datetime(&text_of(&item, "createdAt"))}
                </span>
                <div class="flex flex-wrap gap-1.5">
                    {can_decide.then(|| view! {
                        <Button size=ButtonSize::Sm variant=ButtonVariant::Primary disabled=busy.get_untracked() on_click=approve>
                            "Duyệt"
                        </Button>
                    })}
                    {can_decide.then(|| view! {
                        <Button size=ButtonSize::Sm variant=ButtonVariant::Danger disabled=busy.get_untracked() on_click=reject>
                            "Từ chối"
                        </Button>
                    })}
                </div>
            </div>
            {move || error.get().map(|message| view! {
                <span class="text-[11px] text-danger">{message}</span>
            })}
        </li>
    }
}

#[component]
pub fn PayoutsPage() -> impl IntoView {
    let (items, set_items) = signal(None::<Vec<Value>>);
    let (error, set_error) = signal(None::<String>);
    let (loading, set_loading) = signal(true);
    let (reload, set_reload) = signal(0_u32);

    Effect::new(move |_| {
        let _ = reload.get();
        set_loading.set(true);
        spawn_local(async move {
            match api::get(Portal::Accounting, "/logistics/finance/expenses").await {
                Ok(value) => {
                    set_items.set(Some(rows_of(&value)));
                    set_error.set(None);
                }
                Err(err) => {
                    set_error.set(Some(error_message(err)));
                    set_items.set(None);
                }
            }
            set_loading.set(false);
        });
    });

    let bump = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));

    view! {
        <PageBar
            eyebrow="KẾ TOÁN · CHI PHÍ"
            title="Quyết định chi phí"
            description="Duyệt hoặc từ chối chi phí chuyến đang chờ."
        />

        <Panel title="Phiếu chi" label="CHỜ QUYẾT ĐỊNH">
            {move || {
                if loading.get() {
                    return view! { <LoadingRows columns=4 rows=4 /> }.into_any();
                }
                if let Some(message) = error.get() {
                    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));
                    return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                }
                let Some(rows) = items.get() else {
                    return view! {
                        <PartialBanner tone=StatusTone::Info>"Chưa tải được phiếu chi."</PartialBanner>
                    }.into_any();
                };
                if rows.is_empty() {
                    return view! {
                        <p class="py-3 text-[12px] text-ink-soft">
                            "Chưa có phiếu chi nào."
                        </p>
                    }.into_any();
                }
                view! {
                    <ul class="divide-y divide-line border-y border-line">
                        {rows.into_iter().map(|item| view! {
                            <PayRow item=item on_done=bump />
                        }).collect_view()}
                    </ul>
                }.into_any()
            }}
        </Panel>
    }
}
