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

//! Thông báo của tài khoản đang đăng nhập — chế độ ĐỌC + LÀM.
//!
//! Backend `tenant_notify.rs`:
//! - `GET /notifications` — không đòi quyền nghiệp vụ, trả
//!   `{ ok, data: [NotificationRow] }` (tối đa 50 dòng mới nhất) với
//!   `{ id, type, title, body, channel, priority, entityType, entityId,
//!   isRead, readAt, createdAt }`.
//! - `PUT /notifications/read` — `{ notificationIds: [..] }` (bắt buộc không
//!   rỗng, ≤ 200), chỉ đánh dấu thông báo của chính người dùng. `shared::api`
//!   không expose `put`, nên trang gọi qua `pages/http.rs::put`.
//! - `PUT /notifications/read-all` — body rỗng cũng được (`MarkReadBody`
//!   không bắt buộc ở handler này), đánh dấu mọi thông báo chưa đọc của người
//!   dùng.
//! - `POST /notifications/send` — `{ type: EMAIL|SMS|PUSH, to, subject?,
//!   body }`; đòi `notifications:read` và app nhân viên. Backend **không** có
//!   `WEBHOOK`; thiếu provider cấu hình sẽ trả 503 kèm lý do — UI hiện nguyên
//!   thông điệp lỗi đó, không báo thành công giả.
//!
//! Quyền `notifications:read`: mọi vai nhân viên mặc định đều có
//! (`domain::auth`), nhưng vẫn kiểm ở UI để vai trò chưa được cấp quyền thấy
//! thông báo cần quyền thay vì bấm rồi nhận 403.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use std::sync::Arc;

use shared::api::{self, ApiError};
use shared::auth::{self, Portal};
use shared::format::{code_label, format_datetime};
use ui::{
    Button, ButtonSize, ButtonVariant, Column, DataTable, Drawer, EmptyState, ErrorState, Input,
    LoadingRows, PageBar, Panel, PartialBanner, Select, StatusDot, StatusTone, Textarea,
};

const CHANNELS: &[(&str, &str)] = &[("EMAIL", "Email"), ("SMS", "SMS"), ("PUSH", "Push")];

fn text_of(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// `GET /notifications` trả `{ ok, data: [...] }`; chấp nhận mảng trần nếu
/// response chỉ có mảng.
fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| value.as_array().cloned())
        .unwrap_or_default()
}

fn allows(permission: &str) -> bool {
    auth::current(Portal::Tenant).is_some_and(|session| session.allows(permission))
}

/// Đã đọc chưa: ưu tiên `isRead`, chấp nhận thêm `read` của bản ghi cũ.
fn is_read(row: &Value) -> bool {
    row.get("isRead")
        .and_then(Value::as_bool)
        .or_else(|| row.get("read").and_then(Value::as_bool))
        .unwrap_or(false)
}

fn error_text(err: ApiError) -> String {
    err.message()
}

/// Kết quả một lần gửi thông báo (`POST /notifications/send`).
struct SendResult {
    message: String,
    channel: String,
    to: String,
}

/// Gọi `PUT` cho hai route đánh dấu đã đọc qua `http::put`.
async fn put_read(path: &'static str, body: &Value) -> Result<Value, ApiError> {
    super::http::put(Portal::Tenant, path, body).await
}

/// Drawer "Gửi thông báo" — `POST /notifications/send`. Đòi `notifications:read`
/// (đúng quyền handler). Provider chưa cấu hình sẽ nhận lỗi 503 từ BE và hiện
/// nguyên văn trong form, không báo thành công giả.
#[component]
fn SendNotificationDrawer(
    open: Signal<bool>,
    on_close: Callback<()>,
    on_sent: Callback<SendResult>,
) -> impl IntoView {
    let (channel, set_channel) = signal("EMAIL".to_string());
    let (to, set_to) = signal(String::new());
    let (subject, set_subject) = signal(String::new());
    let (body, set_body) = signal(String::new());
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    Effect::new(move |_| {
        if !open.get() {
            return;
        }
        set_channel.set("EMAIL".to_string());
        set_to.set(String::new());
        set_subject.set(String::new());
        set_body.set(String::new());
        set_form_error.set(None);
        set_saving.set(false);
    });

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let channel_value = channel.get_untracked();
        let to_value = to.get_untracked().trim().to_string();
        if to_value.is_empty() {
            set_form_error.set(Some("Người nhận là bắt buộc.".to_string()));
            return;
        }
        if channel_value == "EMAIL" && !to_value.contains('@') {
            set_form_error.set(Some(
                "Kênh Email cần địa chỉ hợp lệ (có ký tự @).".to_string(),
            ));
            return;
        }
        let body_value = body.get_untracked().trim().to_string();
        if body_value.is_empty() {
            set_form_error.set(Some("Nội dung thông báo là bắt buộc.".to_string()));
            return;
        }
        let subject_value = subject.get_untracked().trim().to_string();
        let mut payload = json!({
            "type": channel_value,
            "to": to_value,
            "body": body_value,
        });
        if !subject_value.is_empty() {
            payload["subject"] = Value::String(subject_value);
        }
        set_saving.set(true);
        set_form_error.set(None);
        spawn_local(async move {
            match api::post(Portal::Tenant, "/notifications/send", &payload).await {
                Ok(value) => {
                    set_saving.set(false);
                    let ok = value.get("ok").and_then(Value::as_bool).unwrap_or(false);
                    if !ok {
                        // BE trả 2xx nhưng không xác nhận gửi: không báo thành công giả.
                        let raw = value.to_string();
                        set_form_error.set(Some(format!("Máy chủ không xác nhận đã gửi: {raw}")));
                        return;
                    }
                    let sent_channel = text_of(&value, "channel");
                    let sent_to = text_of(&value, "to");
                    let message = text_of(&value, "message");
                    let message = if message.is_empty() {
                        format!("Đã gửi {} tới {}.", sent_channel, sent_to)
                    } else {
                        message
                    };
                    on_sent.run(SendResult {
                        message,
                        channel: sent_channel,
                        to: sent_to,
                    });
                }
                Err(err) => {
                    // 503 khi provider chưa cấu hình: hiện nguyên văn message BE.
                    set_saving.set(false);
                    set_form_error.set(Some(error_text(err)));
                }
            }
        });
    });

    let channel_options = CHANNELS
        .iter()
        .map(|(value, label)| ((*value).to_string(), (*label).to_string()))
        .collect::<Vec<_>>();
    let to_placeholder = move || {
        if channel.get() == "EMAIL" {
            "email@nhan.vn"
        } else if channel.get() == "SMS" {
            "0901234567"
        } else {
            "Mã thiết bị / người nhận push"
        }
    };

    view! {
        <Drawer open=open title="Gửi thông báo" on_close=on_close>
            <form class="flex flex-col gap-3" on:submit=move |event| {
                event.prevent_default();
                submit.run(());
            }>
                <Select
                    id="notification-send-channel"
                    label="Kênh gửi"
                    value=channel.get()
                    options=channel_options
                    disabled=saving.get()
                    on_change=Callback::new(move |value| {
                        set_channel.set(value);
                        set_form_error.set(None);
                    })
                />
                <Input
                    id="notification-send-to"
                    label="Người nhận"
                    value=to.get()
                    placeholder=to_placeholder()
                    disabled=saving.get()
                    on_input=Callback::new(move |value| {
                        set_to.set(value);
                        set_form_error.set(None);
                    })
                />
                <Input
                    id="notification-send-subject"
                    label="Tiêu đề (tuỳ chọn)"
                    value=subject.get()
                    placeholder="Nhắc lịch giao hàng"
                    disabled=saving.get()
                    on_input=Callback::new(move |value| set_subject.set(value))
                />
                <Textarea
                    id="notification-send-body"
                    label="Nội dung"
                    value=body.get()
                    disabled=saving.get()
                    on_input=Callback::new(move |value| {
                        set_body.set(value);
                        set_form_error.set(None);
                    })
                />
                <p class="text-[11px] text-ink-faint">
                    "Kênh chưa được cấu hình provider sẽ báo lỗi từ máy chủ và không gửi."
                </p>
                {move || form_error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}
                <div class="mt-2 flex items-center justify-end gap-2">
                    <Button variant=ButtonVariant::Secondary on_click=on_close>
                        "Huỷ"
                    </Button>
                    <Button variant=ButtonVariant::Primary button_type="submit" disabled=saving.get()>
                        {move || if saving.get() { "Đang gửi…" } else { "Gửi" }}
                    </Button>
                </div>
            </form>
        </Drawer>
    }
}

#[component]
pub fn Notifications() -> impl IntoView {
    let may_read = allows("notifications:read");

    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (action_error, set_action_error) = signal(None::<String>);
    let (busy_id, set_busy_id) = signal(None::<String>);
    let (marking_all, set_marking_all) = signal(false);
    let (send_open, set_send_open) = signal(false);

    Effect::new(move |_| {
        let _ = reload.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Tenant, "/notifications").await {
                Ok(value) => {
                    set_rows.set(rows_of(&value));
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(error_text(err)));
                    set_loading.set(false);
                }
            }
        });
    });

    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));

    let mark_one = Callback::new(move |id: String| {
        if id.is_empty() || busy_id.get_untracked().is_some() {
            return;
        }
        set_busy_id.set(Some(id.clone()));
        set_notice.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            let body = json!({ "notificationIds": [id] });
            match put_read("/notifications/read", &body).await {
                Ok(_) => {
                    set_notice.set(Some("Đã đánh dấu thông báo là đã đọc.".to_string()));
                    set_reload.update(|value| *value += 1);
                }
                Err(err) => set_action_error.set(Some(error_text(err))),
            }
            set_busy_id.set(None);
        });
    });

    let mark_all = Callback::new(move |_: ()| {
        if marking_all.get_untracked() {
            return;
        }
        set_marking_all.set(true);
        set_notice.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            match put_read("/notifications/read-all", &json!({})).await {
                Ok(_) => {
                    set_notice.set(Some("Đã đánh dấu tất cả thông báo là đã đọc.".to_string()));
                    set_reload.update(|value| *value += 1);
                }
                Err(err) => set_action_error.set(Some(error_text(err))),
            }
            set_marking_all.set(false);
        });
    });

    let has_unread = move || rows.get().iter().any(|row| !is_read(row));

    let build_rows = move || {
        rows.get()
            .into_iter()
            .map(|row| {
                let id = text_of(&row, "id");
                let title = text_of(&row, "title");
                let body = text_of(&row, "body");
                let kind = text_of(&row, "type");
                let channel = text_of(&row, "channel");
                let priority = text_of(&row, "priority");
                let created = text_of(&row, "createdAt");
                let created = if created.is_empty() {
                    "—".to_string()
                } else {
                    format_datetime(&created)
                };
                let read = is_read(&row);
                let id_for_click = id.clone();
                let mark_cb = Callback::new(move |_: ()| mark_one.run(id_for_click.clone()));

                let title_cell = Arc::new(move || {
                    let title = if title.is_empty() {
                        "Thông báo".to_string()
                    } else {
                        title.clone()
                    };
                    let body_cell = body.clone();
                    view! {
                        <span class="flex flex-col gap-0.5">
                            <span class="text-[13px] font-medium text-ink">{title}</span>
                            {(!body_cell.is_empty()).then(|| view! {
                                <span class="text-[12px] text-ink-soft">{body_cell.clone()}</span>
                            })}
                        </span>
                    }
                    .into_any()
                }) as ChildrenFn;

                let kind_channel = {
                    let kind_label = code_label(&kind);
                    let channel_label = if channel.is_empty() {
                        "—".to_string()
                    } else {
                        code_label(&channel)
                    };
                    Arc::new(move || {
                        view! {
                            <span class="flex flex-col gap-0.5">
                                <span class="text-[12px] text-ink-soft">{kind_label.clone()}</span>
                                <span class="text-[10px] text-ink-faint">{channel_label.clone()}</span>
                            </span>
                        }
                        .into_any()
                    }) as ChildrenFn
                };

                let priority_cell = {
                    let priority = priority.clone();
                    Arc::new(move || {
                        let urgent = matches!(priority.as_str(), "HIGH" | "URGENT");
                        view! {
                            <span class="flex items-center gap-1.5 text-[12px] text-ink-soft">
                                <StatusDot tone=if urgent { StatusTone::Warning } else { StatusTone::Neutral } />
                                {if priority.is_empty() {
                                    "—".to_string()
                                } else {
                                    code_label(&priority)
                                }}
                            </span>
                        }
                        .into_any()
                    }) as ChildrenFn
                };

                let read_cell = Arc::new(move || {
                    view! {
                        <span class="flex items-center gap-1.5 text-[12px] text-ink-soft">
                            <StatusDot tone=if read { StatusTone::Success } else { StatusTone::Info } />
                            {if read { "Đã đọc" } else { "Chưa đọc" }}
                        </span>
                    }
                    .into_any()
                }) as ChildrenFn;

                let created_cell = Arc::new(move || {
                    view! {
                        <span class="block text-[12px] tabular-nums text-ink-soft">{created.clone()}</span>
                    }
                    .into_any()
                }) as ChildrenFn;

                let action_cell = Arc::new(move || {
                    // Nhãn đọc `busy_id` tại thời điểm dựng view để hiện "Đang
                    // lưu…" ngay khi bấm (cell không tự dựng lại giữa chừng).
                    let busy_now = busy_id.get_untracked().as_deref() == Some(id.as_str());
                    view! {
                        <span class="flex items-center justify-end whitespace-nowrap">
                            {(!read).then(|| view! {
                                <Button
                                    size=ButtonSize::Sm
                                    variant=ButtonVariant::Secondary
                                    disabled=busy_now
                                    on_click=mark_cb
                                >
                                    {if busy_now { "Đang lưu…" } else { "Đánh dấu đã đọc" }}
                                </Button>
                            })}
                        </span>
                    }
                    .into_any()
                }) as ChildrenFn;

                vec![title_cell, kind_channel, priority_cell, read_cell, created_cell, action_cell]
            })
            .collect::<Vec<_>>()
    };

    // Nhãn nút của `Button` là ChildrenFn nên giá trị động được nối bằng
    // closure đọc signal; dùng text tĩnh ngắn cho hai trạng thái.
    view! {
        <section class="py-2">
            <PageBar
                eyebrow="HỆ THỐNG · THÔNG BÁO"
                title="Thông báo"
                description="Thông báo của tài khoản đang đăng nhập và gửi thông báo thủ công."
                actions=view! {
                    {(may_read).then(|| view! {
                        <Button
                            variant=ButtonVariant::Secondary
                            disabled=marking_all.get() || !has_unread()
                            on_click=mark_all
                        >
                            {move || if marking_all.get() { "Đang lưu…" } else { "Đọc tất cả" }}
                        </Button>
                        <Button
                            variant=ButtonVariant::Primary
                            on_click=Callback::new(move |_: ()| {
                                set_notice.set(None);
                                set_action_error.set(None);
                                set_send_open.set(true);
                            })
                        >
                            "Gửi thông báo"
                        </Button>
                    })}
                }.into_any()
            />

            <div class="mt-4 w-full space-y-4">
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

                <Panel index="01" label="THÔNG BÁO" title="Danh sách thông báo">
                    {move || {
                        if !may_read {
                            return view! {
                                <PartialBanner tone=StatusTone::Warning>
                                    "Cần quyền xem thông báo (notifications:read)."
                                </PartialBanner>
                            }
                            .into_any();
                        }
                        if loading.get() {
                            return view! { <LoadingRows columns=6 rows=4 /> }.into_any();
                        }
                        if let Some(message) = error.get() {
                            return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                        }
                        if rows.get().is_empty() {
                            return view! {
                                <EmptyState
                                    title="Không có thông báo"
                                    description="Thông báo mới sẽ xuất hiện ở đây."
                                />
                            }
                            .into_any();
                        }
                        view! {
                            <DataTable
                                columns=vec![
                                    Column::identity("Thông báo"),
                                    Column::from_sm("Loại / kênh"),
                                    Column::from_lg("Ưu tiên"),
                                    Column::always("Trạng thái"),
                                    Column::from_lg("Lúc"),
                                    Column::right("Thao tác"),
                                ]
                                rows=build_rows()
                            />
                        }
                        .into_any()
                    }}
                </Panel>
            </div>

            {move || {
                if !send_open.get() || !may_read {
                    return ().into_any();
                }
                view! {
                    <SendNotificationDrawer
                        open=Signal::derive(move || send_open.get())
                        on_close=Callback::new(move |_: ()| set_send_open.set(false))
                        on_sent=Callback::new(move |result: SendResult| {
                            set_send_open.set(false);
                            let detail = match (result.channel.is_empty(), result.to.is_empty()) {
                                (true, true) => String::new(),
                                (false, true) => format!(" ({})", result.channel),
                                (true, false) => format!(" ({})", result.to),
                                (false, false) => {
                                    format!(" ({} · {})", result.channel, result.to)
                                }
                            };
                            let mut message = result.message;
                            if !detail.is_empty() && !message.contains(detail.trim()) {
                                message.push_str(&detail);
                            }
                            set_notice.set(Some(message));
                            set_reload.update(|value| *value += 1);
                        })
                    />
                }
                .into_any()
            }}
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_accept_envelope_and_bare_array() {
        let envelope = json!({ "ok": true, "data": [{ "id": "n1" }] });
        assert_eq!(rows_of(&envelope).len(), 1);
        let bare = json!([{ "id": "n1" }, { "id": "n2" }]);
        assert_eq!(rows_of(&bare).len(), 2);
        assert!(rows_of(&json!({})).is_empty());
    }

    #[test]
    fn is_read_prefers_is_read_then_legacy_read() {
        assert!(is_read(&json!({ "isRead": true })));
        assert!(!is_read(&json!({ "isRead": false, "read": true })));
        assert!(is_read(&json!({ "read": true })));
        assert!(!is_read(&json!({})));
    }

    #[test]
    fn send_channels_match_backend_accepted_values() {
        let codes: Vec<&str> = CHANNELS.iter().map(|(code, _)| *code).collect();
        assert_eq!(codes, vec!["EMAIL", "SMS", "PUSH"]);
    }
}
