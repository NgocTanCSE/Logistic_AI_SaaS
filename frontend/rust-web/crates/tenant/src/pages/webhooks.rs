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

//! Webhook ra ngoài của tenant (`/webhooks`) — chế độ ĐỌC + LÀM.
//!
//! Backend `tenant_notify.rs`:
//! - `GET /webhooks` — đòi `clients:read`; trả **mảng** `{ id, clientId,
//!   clientName, url, events[], isActive, createdAt, updatedAt }` mới nhất
//!   trước.
//! - `POST /webhooks` — đòi `clients:manage` + app `customer`/`oms`; body
//!   `{ clientId, url, events[] }` (`clientId` bắt buộc, `url` phải http/https
//!   công khai, `events` không rỗng). Response trả thêm `secret` **chỉ một
//!   lần** lúc tạo.
//! - `PATCH /webhooks/{id}` — `{ url?, events?, isActive? }` (cùng quyền).
//! - `DELETE /webhooks/{id}` — xoá mềm (cùng quyền).
//!
//! Backend không cố định danh mục sự kiện (chỉ bắt mảng chuỗi không rỗng),
//! nên form nhập mỗi dòng một sự kiện; có gợi ý các sự kiện đang dùng.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use std::sync::Arc;

use shared::api;
use shared::auth::{self, Portal};
use shared::format::format_datetime;
use ui::{
    Button, ButtonSize, ButtonVariant, Checkbox, Column, ConfirmDialog, DataTable, Drawer,
    EmptyState, ErrorState, Input, LoadingRows, PageBar, Panel, PartialBanner, Select, StatusDot,
    StatusTone, Textarea,
};

/// Sự kiện phổ biến đang phát qua outbox (gợi ý khi nhập; BE không giới hạn).
const SUGGESTED_EVENTS: &[&str] = &[
    "order.created",
    "order.updated",
    "order.cancelled",
    "return.requested",
    "return.approved",
    "return.rejected",
];

fn text_of(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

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

/// Mảng `events` của webhook, dạng chuỗi; mảng rỗng thì "—".
fn events_list(row: &Value) -> Vec<String> {
    row.get("events")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn events_text(events: &[String]) -> String {
    if events.is_empty() {
        "—".to_string()
    } else {
        events.join(", ")
    }
}

/// Parse ô sự kiện: mỗi dòng một sự kiện (cho phép ngăn bằng dấu phẩy trên
/// cùng dòng); bỏ trùng, bỏ dòng trống; báo lỗi nếu cuối cùng không có gì.
fn parse_events(raw: &str) -> Result<Vec<String>, String> {
    let mut events: Vec<String> = Vec::new();
    for line in raw.lines() {
        for part in line.split(',') {
            let item = part.trim();
            if item.is_empty() {
                continue;
            }
            if !events.iter().any(|existing| existing == item) {
                events.push(item.to_string());
            }
        }
    }
    if events.is_empty() {
        return Err("Cần ít nhất một sự kiện đăng ký (mỗi dòng một sự kiện).".to_string());
    }
    Ok(events)
}

/// Cảnh báo URL chung khớp `validate_webhook_url` của BE: chỉ http/https.
/// Kiểm nhanh phía UI; BE vẫn là nơi chặn host nội bộ.
fn validate_url(raw: &str) -> Result<String, String> {
    let url = raw.trim();
    if url.is_empty() {
        return Err("Nhập URL nhận webhook.".to_string());
    }
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    else {
        return Err("Webhook phải dùng http hoặc https.".to_string());
    };
    let host = rest
        .split(['/', ':', '?', '#'])
        .next()
        .unwrap_or_default()
        .trim();
    if host.is_empty() {
        return Err("Webhook thiếu host.".to_string());
    }
    Ok(url.to_string())
}

fn error_text(err: api::ApiError) -> String {
    err.message()
}

#[component]
fn WebhookFormDrawer(
    /// Bản ghi đang sửa; `Null` là tạo mới.
    editing: Signal<Value>,
    clients: Signal<Vec<(String, String)>>,
    open: Signal<bool>,
    on_close: Callback<()>,
    on_created: Callback<String>,
    on_saved: Callback<String>,
) -> impl IntoView {
    let (client_id, set_client_id) = signal(String::new());
    let (url, set_url) = signal(String::new());
    let (events_input, set_events_input) = signal(String::new());
    let (is_active, set_is_active) = signal(true);
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    Effect::new(move |_| {
        if !open.get() {
            return;
        }
        let current = editing.get_untracked();
        let is_edit = !text_of(&current, "id").is_empty();
        if is_edit {
            set_client_id.set(text_of(&current, "clientId"));
            set_url.set(text_of(&current, "url"));
            set_events_input.set(events_list(&current).join("\n"));
            set_is_active.set(
                current
                    .get("isActive")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
            );
        } else {
            // Tạo mới: mặc định chọn khách đầu tiên nếu có.
            let first_client = clients
                .get_untracked()
                .into_iter()
                .map(|(value, _)| value)
                .find(|value| !value.is_empty())
                .unwrap_or_default();
            set_client_id.set(first_client);
            set_url.set(String::new());
            set_events_input.set(String::new());
            set_is_active.set(true);
        }
        set_form_error.set(None);
        set_saving.set(false);
    });

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let current = editing.get_untracked();
        let id = text_of(&current, "id");
        let is_edit = !id.is_empty();
        let url_value = match validate_url(&url.get_untracked()) {
            Ok(value) => value,
            Err(message) => {
                set_form_error.set(Some(message));
                return;
            }
        };
        let events = match parse_events(&events_input.get_untracked()) {
            Ok(list) => list,
            Err(message) => {
                set_form_error.set(Some(message));
                return;
            }
        };
        let active_value = is_active.get_untracked();
        if !is_edit {
            let client = client_id.get_untracked().trim().to_string();
            if client.is_empty() {
                set_form_error.set(Some("Chọn khách hàng cho webhook.".to_string()));
                return;
            }
            let body = json!({
                "clientId": client,
                "url": url_value,
                "events": events,
            });
            set_saving.set(true);
            set_form_error.set(None);
            spawn_local(async move {
                match api::post(Portal::Tenant, "/webhooks", &body).await {
                    Ok(value) => {
                        set_saving.set(false);
                        let secret = text_of(&value, "secret");
                        on_created.run(secret);
                    }
                    Err(err) => {
                        set_saving.set(false);
                        set_form_error.set(Some(error_text(err)));
                    }
                }
            });
            return;
        }
        let body = json!({
            "url": url_value,
            "events": events,
            "isActive": active_value,
        });
        set_saving.set(true);
        set_form_error.set(None);
        spawn_local(async move {
            match api::patch(Portal::Tenant, &format!("/webhooks/{id}"), &body).await {
                Ok(_) => {
                    set_saving.set(false);
                    on_saved.run("Đã cập nhật webhook.".to_string());
                }
                Err(err) => {
                    set_saving.set(false);
                    set_form_error.set(Some(error_text(err)));
                }
            }
        });
    });

    let is_edit_signal = Signal::derive(move || !text_of(&editing.get(), "id").is_empty());
    let title = if is_edit_signal.get_untracked() {
        "Sửa webhook".to_string()
    } else {
        "Thêm webhook".to_string()
    };
    let client_options = move || {
        let mut options = clients.get();
        let current = client_id.get();
        if !current.is_empty() && !options.iter().any(|(value, _)| value == &current) {
            options.insert(0, (current.clone(), current));
        }
        if options.is_empty() {
            options.push((String::new(), "Chưa có khách hàng".to_string()));
        }
        options
    };

    view! {
        <Drawer open=open title=title on_close=on_close>
            <form class="flex flex-col gap-3" on:submit=move |event| {
                event.prevent_default();
                submit.run(());
            }>
                // `Select` nhận `disabled: bool` (đọc một lần lúc render), nên
                // chỉ render lại khi đổi giữa tạo mới và sửa (Drawer được dựng
                // lại theo `editing` từ trang cha).
                <Select
                    id="webhook-client"
                    label="Khách hàng"
                    value=client_id.get()
                    options=client_options()
                    disabled=is_edit_signal.get()
                    on_change=Callback::new(move |value| {
                        set_client_id.set(value);
                        set_form_error.set(None);
                    })
                />
                <Input
                    id="webhook-url"
                    label="URL nhận sự kiện"
                    value=url.get()
                    placeholder="https://tich-hop.cua-ban.vn/smartlogi"
                    disabled=saving.get()
                    on_input=Callback::new(move |value| {
                        set_url.set(value);
                        set_form_error.set(None);
                    })
                />
                <p class="text-[11px] text-ink-faint">
                    "Phải dùng http hoặc https; địa chỉ nội bộ (localhost, 10.x, 192.168.x) bị từ chối."
                </p>
                <Textarea
                    id="webhook-events"
                    label="Sự kiện đăng ký (mỗi dòng một sự kiện)"
                    value=events_input.get()
                    disabled=saving.get()
                    on_input=Callback::new(move |value| {
                        set_events_input.set(value);
                        set_form_error.set(None);
                    })
                />
                <p class="text-[11px] text-ink-faint">
                    "Ví dụ: "
                    <span class="font-mono">{SUGGESTED_EVENTS.join(", ")}</span>
                </p>
                {move || is_edit_signal.get().then(|| view! {
                    <Checkbox
                        id="webhook-active"
                        label="Đang nhận sự kiện"
                        checked=is_active.get()
                        on_change=Callback::new(move |on: bool| set_is_active.set(on))
                    />
                })}
                {move || form_error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}
                <div class="mt-2 flex items-center justify-end gap-2">
                    <Button variant=ButtonVariant::Secondary on_click=on_close>
                        "Huỷ"
                    </Button>
                    <Button variant=ButtonVariant::Primary button_type="submit" disabled=saving.get()>
                        {move || if saving.get() {
                            "Đang lưu…"
                        } else if is_edit_signal.get() {
                            "Lưu"
                        } else {
                            "Tạo webhook"
                        }}
                    </Button>
                </div>
            </form>
        </Drawer>
    }
}

#[component]
pub fn WebhooksPage() -> impl IntoView {
    let may_read = allows("clients:read");
    let may_manage = allows("clients:manage");

    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (action_error, set_action_error) = signal(None::<String>);
    let (revealed_secret, set_revealed_secret) = signal(None::<String>);
    let (clients, set_clients) = signal(Vec::<(String, String)>::new());
    let (clients_error, set_clients_error) = signal(None::<String>);

    let (form_open, set_form_open) = signal(false);
    let (editing, set_editing) = signal(Value::Null);

    let (pending_delete, set_pending_delete) = signal(None::<(String, String)>);
    let (deleting, set_deleting) = signal(false);
    let (delete_error, set_delete_error) = signal(None::<String>);

    let (process, set_process) = signal(String::new());

    Effect::new(move |_| {
        let _ = reload.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Tenant, "/webhooks").await {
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

    // Danh sách khách hàng cho Drawer tạo webhook (`GET /clients`, đòi
    // `clients:read`). Lỗi ở đây chỉ báo trong Drawer, không chặn danh sách.
    Effect::new(move |_| {
        if !may_manage {
            return;
        }
        spawn_local(async move {
            match api::get(Portal::Tenant, "/clients").await {
                Ok(value) => {
                    let options: Vec<(String, String)> = rows_of(&value)
                        .into_iter()
                        .filter_map(|row| {
                            let id = text_of(&row, "id");
                            if id.is_empty() {
                                return None;
                            }
                            let name = text_of(&row, "name");
                            let label = if name.is_empty() { id.clone() } else { name };
                            Some((id, label))
                        })
                        .collect();
                    set_clients.set(options);
                    set_clients_error.set(None);
                }
                Err(err) => set_clients_error.set(Some(error_text(err))),
            }
        });
    });

    let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));

    let open_create = Callback::new(move |_: ()| {
        set_editing.set(Value::Null);
        set_notice.set(None);
        set_action_error.set(None);
        set_form_open.set(true);
    });

    let open_edit = Callback::new(move |row: Value| {
        set_editing.set(row);
        set_notice.set(None);
        set_action_error.set(None);
        set_form_open.set(true);
    });

    let toggle_active = Callback::new(move |row: Value| {
        if !may_manage || !process.get_untracked().is_empty() {
            return;
        }
        let id = text_of(&row, "id");
        if id.is_empty() {
            return;
        }
        let current = row
            .get("isActive")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        set_process.set(id.clone());
        set_notice.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            match api::patch(
                Portal::Tenant,
                &format!("/webhooks/{id}"),
                &json!({ "isActive": !current }),
            )
            .await
            {
                Ok(_) => {
                    set_notice.set(Some(if current {
                        "Đã tắt webhook.".to_string()
                    } else {
                        "Đã bật nhận sự kiện cho webhook.".to_string()
                    }));
                    set_reload.update(|value| *value += 1);
                }
                Err(err) => set_action_error.set(Some(error_text(err))),
            }
            set_process.set(String::new());
        });
    });

    let confirm_delete = Callback::new(move |_: ()| {
        if !may_manage || deleting.get_untracked() {
            return;
        }
        let Some((id, _)) = pending_delete.get_untracked() else {
            return;
        };
        set_deleting.set(true);
        set_delete_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            match api::del(Portal::Tenant, &format!("/webhooks/{id}")).await {
                Ok(_) => {
                    set_pending_delete.set(None);
                    set_notice.set(Some("Đã xoá webhook.".to_string()));
                    set_reload.update(|value| *value += 1);
                }
                Err(err) => set_delete_error.set(Some(error_text(err))),
            }
            set_deleting.set(false);
        });
    });

    let build_rows = move || {
        rows.get()
            .into_iter()
            .map(|row| {
                let id = text_of(&row, "id");
                let client = {
                    let name = text_of(&row, "clientName");
                    if name.is_empty() {
                        text_of(&row, "clientId")
                    } else {
                        name
                    }
                };
                let url = text_of(&row, "url");
                let events = events_text(&events_list(&row));
                let active = row.get("isActive").and_then(Value::as_bool).unwrap_or(false);
                let created = text_of(&row, "createdAt");
                let created = if created.is_empty() {
                    "—".to_string()
                } else {
                    format_datetime(&created)
                };
                let busy_here = process.get() == id;
                let edit_cb = {
                    let row_value = row.clone();
                    Callback::new(move |_: ()| open_edit.run(row_value.clone()))
                };
                let toggle_cb = {
                    let row_value = row.clone();
                    Callback::new(move |_: ()| toggle_active.run(row_value.clone()))
                };
                let delete_cb = {
                    let id = id.clone();
                    let url = url.clone();
                    Callback::new(move |_: ()| {
                        set_delete_error.set(None);
                        set_pending_delete.set(Some((id.clone(), url.clone())));
                    })
                };
                let client_cell = Arc::new(move || {
                    view! {
                        <span class="block text-[12px] text-ink-soft">
                            {if client.is_empty() { "—".to_string() } else { client.clone() }}
                        </span>
                    }
                    .into_any()
                }) as ChildrenFn;
                let url_cell = Arc::new(move || {
                    view! {
                        <span class="block max-w-[320px] truncate font-mono text-[12px] text-ink">
                            {url.clone()}
                        </span>
                    }
                    .into_any()
                }) as ChildrenFn;
                let events_cell = Arc::new(move || {
                    view! {
                        <span class="block max-w-[280px] text-[12px] text-ink-soft">{events.clone()}</span>
                    }
                    .into_any()
                }) as ChildrenFn;
                let active_cell = Arc::new(move || {
                    view! {
                        <span class="flex items-center gap-1.5 text-[12px] text-ink-soft">
                            <StatusDot tone=if active { StatusTone::Success } else { StatusTone::Neutral } />
                            {if active { "Đang nhận" } else { "Đã tắt" }}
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
                let mut cells: Vec<ChildrenFn> = vec![client_cell, url_cell, events_cell, active_cell, created_cell];
                if may_manage {
                    cells.push(Arc::new(move || {
                        view! {
                            <span class="flex items-center justify-end gap-1.5 whitespace-nowrap">
                                <Button
                                    size=ButtonSize::Sm
                                    variant=ButtonVariant::Secondary
                                    disabled=busy_here
                                    on_click=toggle_cb
                                >
                                    {if active { "Tắt" } else { "Bật" }}
                                </Button>
                                <Button
                                    size=ButtonSize::Sm
                                    variant=ButtonVariant::Secondary
                                    on_click=edit_cb
                                >
                                    "Sửa"
                                </Button>
                                <Button
                                    size=ButtonSize::Sm
                                    variant=ButtonVariant::Danger
                                    on_click=delete_cb
                                >
                                    "Xoá"
                                </Button>
                            </span>
                        }
                        .into_any()
                    }) as ChildrenFn);
                }
                cells
            })
            .collect::<Vec<_>>()
    };

    view! {
        <section class="py-2">
            <PageBar
                eyebrow="QUẢN TRỊ · TÍCH HỢP"
                title="Webhook"
                description="Điểm nhận sự kiện của khách hàng doanh nghiệp gửi ra hệ thống ngoài."
                actions=view! {
                    {(may_manage).then(|| view! {
                        <Button variant=ButtonVariant::Primary on_click=open_create>
                            "Thêm webhook"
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

                {move || revealed_secret.get().map(|secret| view! {
                    <PartialBanner tone=StatusTone::Warning>
                        <span class="flex-1 break-all">
                            "Khoá ký webhook (chỉ hiện một lần, hãy sao lưu ngay): "
                            <span class="font-mono text-ink">{secret.clone()}</span>
                        </span>
                        <button
                            type="button"
                            class="ml-auto text-ink-faint hover:text-ink"
                            aria-label="Đóng khoá ký"
                            on:click=move |_| set_revealed_secret.set(None)
                        >"×"</button>
                    </PartialBanner>
                })}

                {move || clients_error.get().filter(|_| may_manage).map(|message| view! {
                    <PartialBanner tone=StatusTone::Warning>
                        <span>"Không tải được danh sách khách hàng: "</span>
                        <span class="font-mono">{message}</span>
                    </PartialBanner>
                })}

                <Panel index="01" label="WEBHOOK" title="Endpoint đã đăng ký">
                    {move || {
                        if !may_read {
                            return view! {
                                <PartialBanner tone=StatusTone::Warning>
                                    "Cần quyền xem khách hàng (clients:read) để xem webhook."
                                </PartialBanner>
                            }
                            .into_any();
                        }
                        if loading.get() {
                            return view! { <LoadingRows columns=5 rows=4 /> }.into_any();
                        }
                        if let Some(message) = error.get() {
                            return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                        }
                        if rows.get().is_empty() {
                            return view! {
                                <EmptyState
                                    title="Chưa có webhook"
                                    description="Thêm webhook để gửi sự kiện đơn hàng ra hệ thống ngoài."
                                />
                            }
                            .into_any();
                        }
                        let mut columns = vec![
                            Column::from_sm("Khách hàng"),
                            Column::identity("URL"),
                            Column::from_lg("Sự kiện"),
                            Column::always("Trạng thái"),
                            Column::from_lg("Tạo lúc"),
                        ];
                        if may_manage {
                            columns.push(Column::right("Thao tác"));
                        }
                        view! { <DataTable columns=columns rows=build_rows() /> }.into_any()
                    }}
                </Panel>
            </div>

            {move || {
                if !form_open.get() || !may_manage {
                    return ().into_any();
                }
                // `editing` chỉ đặt trước khi bật `form_open`, nên mỗi lần mở
                // Drawer component được dựng mới: Select khoá khách hàng ở chế
                // độ sửa và nút gửi hiện đúng nhãn lúc render.
                view! {
                    <WebhookFormDrawer
                        editing=Signal::derive(move || editing.get())
                        clients=Signal::derive(move || clients.get())
                        open=Signal::derive(move || form_open.get())
                        on_close=Callback::new(move |_: ()| set_form_open.set(false))
                        on_created=Callback::new(move |secret: String| {
                            set_form_open.set(false);
                            set_revealed_secret.set((!secret.is_empty()).then_some(secret));
                            set_notice.set(Some("Đã tạo webhook.".to_string()));
                            set_reload.update(|value| *value += 1);
                        })
                        on_saved=Callback::new(move |message: String| {
                            set_form_open.set(false);
                            set_notice.set(Some(message));
                            set_reload.update(|value| *value += 1);
                        })
                    />
                }
                .into_any()
            }}

            {move || pending_delete.get().map(|(_, url)| view! {
                <ConfirmDialog
                    open=true
                    title=format!("Xoá webhook {url}?")
                    message=match delete_error.get() {
                        Some(message) => format!("Không xoá được: {message}"),
                        None => "Endpoint này sẽ ngừng nhận sự kiện; không thể khôi phục từ giao diện.".to_string(),
                    }
                    confirm_label=if deleting.get() { "Đang xoá…".to_string() } else { "Xoá webhook".to_string() }
                    on_confirm=confirm_delete
                    on_cancel=Callback::new(move |_: ()| {
                        if !deleting.get_untracked() {
                            set_pending_delete.set(None);
                            set_delete_error.set(None);
                        }
                    })
                />
            })}
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_events_dedups_and_rejects_empty() {
        let parsed =
            parse_events("order.created\norder.updated, order.created\n\n").expect("hợp lệ");
        assert_eq!(
            parsed,
            vec!["order.created".to_string(), "order.updated".to_string()]
        );
        assert!(parse_events("  \n , \n").is_err());
    }

    #[test]
    fn validate_url_only_accepts_http_and_https() {
        assert_eq!(
            validate_url(" https://hooks.example.com/smartlogi "),
            Ok("https://hooks.example.com/smartlogi".to_string())
        );
        assert!(validate_url("http://api.partner.vn:8080/v1/hook").is_ok());
        assert!(validate_url("ftp://hooks.example.com").is_err());
        assert!(validate_url("file:///etc/passwd").is_err());
        assert!(validate_url("https://").is_err());
        assert!(validate_url("").is_err());
    }

    #[test]
    fn events_list_reads_array_and_ignores_blanks() {
        let row = json!({ "events": ["order.created", " ", "order.updated"] });
        assert_eq!(events_list(&row), vec!["order.created", "order.updated"]);
        assert_eq!(events_text(&events_list(&json!({ "events": [] }))), "—");
    }

    #[test]
    fn rows_of_accepts_bare_array_and_envelope() {
        let bare = json!([{ "id": "w1" }]);
        assert_eq!(rows_of(&bare).len(), 1);
        let envelope = json!({ "data": [{ "id": "w1" }] });
        assert_eq!(rows_of(&envelope).len(), 1);
        assert!(rows_of(&json!({})).is_empty());
    }
}
