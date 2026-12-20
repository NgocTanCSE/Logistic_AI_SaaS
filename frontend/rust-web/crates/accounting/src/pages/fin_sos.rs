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

//! Cảnh báo SOS liên quan tài chính trong app Kế toán.
//!
//! Backend (`tenant_finance.rs`):
//! - `GET /logistics/finance/sos` — **không đòi app cụ thể** nhưng đòi
//!   `Permission::SosManage` (`sos:manage`), trả `{ data:[sos...], total }`,
//!   mỗi sos `{ id, driverId, driverName, driverPhone, tripId, tripCode,
//!   message, status, createdAt, updatedAt }`.
//! - `PATCH /logistics/finance/sos/{id}/resolve` — đòi `require_app("tms")` +
//!   `sos:manage`; body `{ "status": "RESOLVED" }` (rỗng cũng được, mặc định
//!   `RESOLVED`); chỉ `RESOLVED` chấp nhận, sos đã `RESOLVED` trả 400.
//!
//! **Lệch quyền BE**: `sos:manage` thuộc `LOGISTICS_MANAGER`/`TENANT_ADMIN`,
//! không thuộc `ACCOUNTANT` mặc định; và nút đóng đòi thêm app `tms` nên
//! tài khoản chỉ có app `fin` sẽ không gọi được `resolve` dù có `sos:manage`.
//! UI gác đúng cả hai: đọc khi có `sos:manage`, nút "Đóng SOS" chỉ hiện khi
//! có `sos:manage` **và** app `tms`; thiếu thì ghi chú lý do, không hiện nút.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use shared::api::{self, ApiError};
use shared::auth::{self, Portal};
use shared::format::format_datetime;
use ui::{
    Button, ButtonSize, ButtonVariant, EmptyState, ErrorState, LoadingRows, Panel, PartialBanner,
    StatusChip, StatusTone,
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

fn sos_status_label(status: &str) -> String {
    match status {
        "OPEN" => "Đang mở".to_string(),
        "ACKNOWLEDGED" => "Đã tiếp nhận".to_string(),
        "RESOLVED" => "Đã đóng".to_string(),
        "" => "—".to_string(),
        other => shared::format::code_label(other),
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

fn session() -> Option<auth::Session> {
    auth::current(Portal::Accounting)
}

/// `GET /logistics/finance/sos` đòi `sos:manage` (`tenant_finance.rs:773`).
fn can_read_sos() -> bool {
    session().is_some_and(|s| s.allows("sos:manage"))
}

/// `PATCH /logistics/finance/sos/{id}/resolve` đòi `sos:manage` **và** app
/// `tms` (`tenant_finance.rs:967-968`). Phiên cũ chưa có `apps` thì suy theo
/// vai: chỉ quản lý điều phối mới có app `tms`.
fn can_resolve_sos() -> bool {
    let Some(s) = session() else {
        return false;
    };
    if !s.allows("sos:manage") {
        return false;
    }
    if !s.apps.is_empty() {
        return s.can_enter("tms");
    }
    matches!(
        s.role.as_str(),
        "LOGISTICS_MANAGER" | "TENANT_ADMIN" | "SUPER_ADMIN"
    )
}

fn error_message(err: ApiError) -> String {
    if matches!(err, ApiError::Forbidden) {
        "Tài khoản không có quyền xem hoặc đóng cảnh báo SOS tài chính (cần quyền sos:manage và app Điều phối)."
            .to_string()
    } else {
        err.message()
    }
}

/// Số SOS chưa đóng (`OPEN`/`ACKNOWLEDGED`) từ danh sách `rows`.
pub fn open_sos_count(rows: &[Value]) -> usize {
    rows.iter()
        .filter(|row| {
            let status = text_of(row, "status");
            !matches!(status.as_str(), "RESOLVED")
        })
        .count()
}

#[component]
fn FinanceSosRow(item: Value, may_resolve: bool, on_done: Callback<String>) -> impl IntoView {
    let id = text_of(&item, "id");
    let status = text_of(&item, "status");
    let driver = {
        let name = text_of(&item, "driverName");
        if name.is_empty() {
            text_of(&item, "driverId")
        } else {
            name
        }
    };
    let trip_code = text_of(&item, "tripCode");
    let message = text_of(&item, "message");
    let created = text_of(&item, "createdAt");
    let (busy, set_busy) = signal(false);
    let (error, set_error) = signal(None::<String>);

    let resolve = {
        let id = id.clone();
        Callback::new(move |_: ()| {
            if busy.get_untracked() {
                return;
            }
            if id.is_empty() {
                set_error.set(Some("Thiếu mã SOS.".to_string()));
                return;
            }
            set_busy.set(true);
            set_error.set(None);
            let path = format!("/logistics/finance/sos/{id}/resolve");
            spawn_local(async move {
                match api::patch(Portal::Accounting, &path, &json!({ "status": "RESOLVED" })).await
                {
                    Ok(_) => {
                        set_busy.set(false);
                        on_done.run("Đã đóng cảnh báo SOS tài chính.".to_string());
                    }
                    Err(err) => {
                        set_busy.set(false);
                        set_error.set(Some(error_message(err)));
                    }
                }
            });
        })
    };

    let can_close = may_resolve && status != "RESOLVED";
    let driver_label = if driver.is_empty() {
        "—".to_string()
    } else {
        driver
    };
    let created_label = if created.is_empty() {
        "—".to_string()
    } else {
        format_datetime(&created)
    };

    view! {
        <li class="space-y-2 py-3">
            <div class="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
                <span class="flex min-w-0 items-baseline gap-2">
                    <span class="text-[13px] font-medium text-ink">{driver_label}</span>
                    {(!trip_code.is_empty()).then(|| view! {
                        <span class="font-mono text-[10px] text-ink-faint">{trip_code.clone()}</span>
                    })}
                </span>
                <StatusChip tone=sos_status_tone(&status)>
                    {sos_status_label(&status)}
                </StatusChip>
            </div>
            <div class="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1 text-[11px] text-ink-soft">
                <span class="min-w-0 break-words">
                    {if message.is_empty() { "Không có nội dung".to_string() } else { message.clone() }}
                </span>
                <span class="font-mono text-[10px] text-ink-faint">{created_label}</span>
            </div>
            <div class="flex flex-wrap items-center justify-between gap-2">
                <span class="font-mono text-[10px] text-ink-faint">
                    {if id.is_empty() { String::new() } else if id.len() > 8 { format!("#{}", &id[..8]) } else { id.clone() }}
                </span>
                {can_close.then(|| view! {
                    <Button
                        size=ButtonSize::Sm
                        variant=ButtonVariant::Secondary
                        disabled=busy.get()
                        on_click=resolve
                    >
                        {move || if busy.get() { "Đang đóng…" } else { "Đóng SOS" }}
                    </Button>
                })}
            </div>
            {move || error.get().map(|text| view! {
                <span class="text-[11px] text-danger">{text}</span>
            })}
        </li>
    }
}

#[component]
pub fn FinanceSosPanel() -> impl IntoView {
    let (items, set_items) = signal(None::<Vec<Value>>);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (action_error, set_action_error) = signal(None::<String>);

    let may_read = can_read_sos();
    let may_resolve = can_resolve_sos();

    Effect::new(move |_| {
        let _ = reload.get();
        if !may_read {
            set_loading.set(false);
            set_items.set(None);
            return;
        }
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Accounting, "/logistics/finance/sos").await {
                Ok(value) => {
                    set_items.set(Some(rows_of(&value)));
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(error_message(err)));
                    set_items.set(None);
                    set_loading.set(false);
                }
            }
        });
    });

    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));
    let on_done = Callback::new(move |message: String| {
        set_notice.set(Some(message));
        set_action_error.set(None);
        set_reload.update(|value| *value += 1);
    });

    view! {
        <Panel index="03" label="CẢNH BÁO" title="Cảnh báo SOS liên quan tài chính">
            {move || {
                if !may_read {
                    return view! {
                        <PartialBanner tone=StatusTone::Info>
                            "Cảnh báo SOS tài chính cần quyền sos:manage (nhóm Điều phối). Tài khoản kế toán mặc định không có quyền này; không hiển thị danh sách để tránh gọi API trả 403."
                        </PartialBanner>
                    }.into_any();
                }
                if loading.get() {
                    return view! { <LoadingRows columns=3 rows=3 /> }.into_any();
                }
                if let Some(message) = error.get() {
                    return view! {
                        <div class="space-y-3">
                            <ErrorState message=message on_retry=retry />
                        </div>
                    }.into_any();
                }
                let Some(rows) = items.get() else {
                    return view! {
                        <PartialBanner tone=StatusTone::Info>
                            "Chưa tải được cảnh báo SOS."
                        </PartialBanner>
                    }.into_any();
                };
                if rows.is_empty() {
                    return view! {
                        <EmptyState
                            title="Chưa có cảnh báo SOS"
                            description="Cảnh báo SOS liên quan tài chính (tài xế gửi) sẽ hiện ở đây khi có phát sinh."
                        />
                    }.into_any();
                }
                let open_count = open_sos_count(&rows);
                view! {
                    <div class="space-y-3">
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
                            <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                        })}
                        <p class="text-[12px] text-ink-soft">
                            {if open_count > 0 {
                                format!("{open_count} cảnh báo chưa đóng trên tổng {} cảnh báo.", rows.len())
                            } else {
                                format!("Tất cả {} cảnh báo đã đóng.", rows.len())
                            }}
                        </p>
                        {(!may_resolve).then(|| view! {
                            <PartialBanner tone=StatusTone::Info>
                                "Đóng SOS cần quyền sos:manage và app Điều phối (tms); tài khoản này chỉ xem được danh sách nếu có sos:manage."
                            </PartialBanner>
                        })}
                        <ul class="divide-y divide-line border-y border-line">
                            {rows.into_iter().map(|item| view! {
                                <FinanceSosRow item=item may_resolve=may_resolve on_done=on_done />
                            }).collect_view()}
                        </ul>
                    </div>
                }.into_any()
            }}
        </Panel>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_sos_count_ignores_resolved() {
        let rows = vec![
            json!({ "id": "1", "status": "OPEN" }),
            json!({ "id": "2", "status": "ACKNOWLEDGED" }),
            json!({ "id": "3", "status": "RESOLVED" }),
        ];
        assert_eq!(open_sos_count(&rows), 2);
        assert_eq!(open_sos_count(&[]), 0);
    }

    #[test]
    fn status_labels_and_tones_cover_sos_states() {
        for status in ["OPEN", "ACKNOWLEDGED", "RESOLVED", "", "UNKNOWN"] {
            assert!(!sos_status_label(status).is_empty(), "{status}");
        }
        assert_eq!(sos_status_tone("OPEN"), StatusTone::Danger);
        assert_eq!(sos_status_tone("RESOLVED"), StatusTone::Success);
    }
}
