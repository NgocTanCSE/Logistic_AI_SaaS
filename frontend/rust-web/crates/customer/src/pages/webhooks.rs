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

//! Đăng ký webhook nhận sự kiện đơn hàng của khách — chế độ ĐỌC + LÀM.
//!
//! Backend đã có đủ `GET /client/webhooks`, `POST /client/webhooks` và
//! `DELETE /client/webhooks/{id}` (`tenant_client.rs`). Trước đây trang chỉ
//! đọc nên khách muốn đăng ký hoặc gỡ endpoint phải gọi API tay; giờ form
//! đăng ký và nút gỡ gọi đúng ba route đó. `isActive` chỉ đọc được từ danh
//! sách, không có route bật/tắt riêng nên không vẽ công tắc giả.
//!
//! Quyền: đọc đòi `clients:read`, ghi/xoá đòi `clients:manage`
//! (`tenant_client.rs:903,935,979`). Thiếu `clients:manage` thì ẩn form/nút gỡ.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use std::sync::Arc;

use shared::api;
use shared::auth::{self, Portal};
use shared::format::format_datetime;
use ui::{
    Button, ButtonSize, ButtonVariant, Checkbox, Column, ConfirmDialog, DataTable, EmptyState,
    ErrorState, Input, LoadingRows, PageBar, Panel, PartialBanner, StatusDot, StatusTone,
};

/// Sự kiện backend phát qua outbox. `order.created`, `order.updated`,
/// `order.cancelled` (`orders.rs:643,719,744`) và nhóm `return.*`
/// (`orders.rs:1571,1677,1736,1813`).
const EVENTS: &[(&str, &str)] = &[
    ("order.created", "Đơn được tạo"),
    ("order.updated", "Đơn thay đổi"),
    ("order.cancelled", "Đơn bị huỷ"),
    ("return.requested", "Yêu cầu trả hàng mới"),
    ("return.approved", "Yêu cầu trả được duyệt"),
    ("return.rejected", "Yêu cầu trả bị từ chối"),
];

fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| value.as_array().cloned())
        .unwrap_or_default()
}

fn text_of(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// `events` là mảng chuỗi trong JSON; ghép lại thành nhãn đọc được.
fn events_label(row: &Value) -> String {
    row.get("events")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

fn allows_manage() -> bool {
    auth::current(Portal::Customer).is_some_and(|s| s.allows("clients:manage"))
}

/// Bảng endpoint webhook đã đăng ký của doanh nghiệp.
#[component]
pub fn Webhooks() -> impl IntoView {
    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (revealed_secret, set_revealed_secret) = signal(None::<String>);
    let (pending_delete, set_pending_delete) = signal(None::<(String, String)>);
    let (deleting, set_deleting) = signal(false);
    let (delete_error, set_delete_error) = signal(None::<String>);

    let (url, set_url) = signal(String::new());
    let (selected_events, set_selected_events) = signal(Vec::<String>::new());
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    Effect::new(move |_| {
        let _ = reload.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Customer, "/client/webhooks").await {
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

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let target = url.get_untracked().trim().to_string();
        if target.is_empty() {
            set_form_error.set(Some("Nhập URL nhận webhook.".to_string()));
            return;
        }
        let events = selected_events.get_untracked();
        if events.is_empty() {
            set_form_error.set(Some("Chọn ít nhất một sự kiện.".to_string()));
            return;
        }
        set_saving.set(true);
        set_form_error.set(None);
        set_notice.set(None);
        spawn_local(async move {
            let body = json!({ "url": target, "events": events });
            match api::post(Portal::Customer, "/client/webhooks", &body).await {
                Ok(value) => {
                    let secret = text_of(&value, "secret");
                    set_revealed_secret.set((!secret.is_empty()).then_some(secret));
                    set_url.set(String::new());
                    set_selected_events.set(Vec::new());
                    set_notice.set(Some("Đã đăng ký webhook.".to_string()));
                    set_reload.update(|value| *value += 1);
                }
                Err(err) => set_form_error.set(Some(err.message())),
            }
            set_saving.set(false);
        });
    });

    let confirm_delete = Callback::new(move |_: ()| {
        let Some((id, _)) = pending_delete.get_untracked() else {
            return;
        };
        if deleting.get_untracked() {
            return;
        }
        set_deleting.set(true);
        set_delete_error.set(None);
        spawn_local(async move {
            match api::del(Portal::Customer, &format!("/client/webhooks/{id}")).await {
                Ok(_) => {
                    set_pending_delete.set(None);
                    set_notice.set(Some("Đã gỡ webhook.".to_string()));
                    set_reload.update(|value| *value += 1);
                }
                Err(err) => set_delete_error.set(Some(err.message())),
            }
            set_deleting.set(false);
        });
    });

    let can_manage = allows_manage();
    let delete_title = move |url: &str| format!("Gỡ webhook {url}?");
    let delete_message = move || match delete_error.get() {
        Some(message) => format!("Không gỡ được: {message}"),
        None => "Endpoint này sẽ ngừng nhận sự kiện; không thể khôi phục từ giao diện.".to_string(),
    };

    let build_rows = move || {
        rows.get()
            .into_iter()
            .map(|row| {
                let events = events_label(&row);
                let active = row.get("isActive").and_then(Value::as_bool).unwrap_or(false);
                let created = format_datetime(&text_of(&row, "createdAt"));
                let id = text_of(&row, "id");
                let delete_cb = {
                    let id = id.clone();
                    let url = text_of(&row, "url");
                    Callback::new(move |_: ()| {
                        set_delete_error.set(None);
                        set_pending_delete.set(Some((id.clone(), url.clone())));
                    })
                };
                let cells: Vec<ChildrenFn> = vec![
                    {
                        let url = text_of(&row, "url");
                        Arc::new(move || {
                            view! {
                                <span class="block font-mono text-[11px] text-ink">{url.clone()}</span>
                            }
                            .into_any()
                        }) as ChildrenFn
                    },
                    {
                        let events_for_cell = events.clone();
                        Arc::new(move || {
                            view! {
                                <span class="block text-[12px] text-ink-soft">{events_for_cell.clone()}</span>
                            }
                            .into_any()
                        }) as ChildrenFn
                    },
                    Arc::new(move || {
                        view! {
                            <span class="flex items-center gap-1.5 text-[12px] text-ink-soft">
                                <StatusDot tone=if active { StatusTone::Success } else { StatusTone::Neutral } />
                                {if active { "Đang nhận" } else { "Đã tắt" }}
                            </span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    {
                        let created_for_cell = created.clone();
                        Arc::new(move || {
                            view! {
                                <span class="block text-[12px] tabular-nums text-ink-soft">{created_for_cell.clone()}</span>
                            }
                            .into_any()
                        }) as ChildrenFn
                    },
                    Arc::new(move || {
                        view! {
                            {can_manage.then(|| view! {
                                <Button
                                    size=ButtonSize::Sm
                                    variant=ButtonVariant::Secondary
                                    on_click=delete_cb
                                >
                                    "Gỡ"
                                </Button>
                            })}
                        }
                        .into_any()
                    }) as ChildrenFn,
                ];
                cells
            })
            .collect()
    };

    view! {
        <section class="py-2">
            <PageBar
                eyebrow="KHÁCH HÀNG · TÍCH HỢP"
                title="Webhook"
                description="Điểm nhận sự kiện đơn hàng của doanh nghiệp."
            />

            <div class="mt-6 max-w-3xl space-y-4">
                {move || notice.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Success>{message}</PartialBanner>
                })}

                {move || revealed_secret.get().map(|secret| view! {
                    <PartialBanner tone=StatusTone::Warning>
                        <span>
                            "Khoá ký webhook (chỉ hiện một lần): "
                            <span class="font-mono">{secret.clone()}</span>
                        </span>
                        <button
                            type="button"
                            class="ml-auto text-ink-faint hover:text-ink"
                            aria-label="Đóng khoá ký"
                            on:click=move |_| set_revealed_secret.set(None)
                        >"×"</button>
                    </PartialBanner>
                })}

                {can_manage.then(|| view! {
                    <Panel index="01" label="LÀM" title="Đăng ký endpoint">
                        <div class="space-y-3">
                            <Input
                                id="webhook-url"
                                label="URL nhận sự kiện"
                                value=url.get()
                                placeholder="https://tich-hop.cua-ban.vn/smartlogi"
                                disabled=saving.get_untracked()
                                on_input=Callback::new(move |value| {
                                    set_url.set(value);
                                    set_form_error.set(None);
                                })
                            />
                            <p class="text-[11px] text-ink-faint">
                                "Phải dùng http hoặc https; địa chỉ nội bộ (localhost, 10.x, 192.168.x) bị từ chối."
                            </p>
                            <div class="grid gap-2 sm:grid-cols-2">
                                {EVENTS.iter().map(|(code, label)| {
                                    let code = (*code).to_string();
                                    let code_for_check = code.clone();
                                    let checked = move || {
                                        selected_events.get().iter().any(|item| item == &code_for_check)
                                    };
                                    let toggle = {
                                        let code = code.clone();
                                        Callback::new(move |on: bool| {
                                            set_selected_events.update(|list| {
                                                if on {
                                                    if !list.contains(&code) {
                                                        list.push(code.clone());
                                                    }
                                                } else {
                                                    list.retain(|item| item != &code);
                                                }
                                            });
                                            set_form_error.set(None);
                                        })
                                    };
                                    view! {
                                        <Checkbox
                                            id=format!("event-{code}")
                                            label=format!("{} ({})", label, code)
                                            checked=checked()
                                            on_change=toggle
                                        />
                                    }
                                }).collect_view()}
                            </div>
                            {move || form_error.get().map(|message| view! {
                                <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                            })}
                            <Button
                                variant=ButtonVariant::Primary
                                disabled=saving.get_untracked()
                                on_click=submit
                            >
                                {move || if saving.get() { "Đang lưu…" } else { "Đăng ký" }}
                            </Button>
                        </div>
                    </Panel>
                })}

                <Panel index="02" label="ĐIỂM NHẬN SỰ KIỆN" title="Endpoint đã đăng ký">
                    {move || {
                        if loading.get() {
                            return view! { <LoadingRows columns=5 rows=5 /> }.into_any();
                        }
                        if let Some(message) = error.get() {
                            return view! {
                                <ErrorState message=message on_retry=retry />
                            }
                            .into_any();
                        }
                        if rows.get().is_empty() {
                            return view! {
                                <EmptyState
                                    title="Chưa có webhook"
                                    description="Đăng ký URL để nhận sự kiện đơn hàng."
                                />
                            }
                            .into_any();
                        }
                        view! {
                            <DataTable
                                columns=vec![
                                    Column::identity("URL"),
                                    Column::always("Sự kiện"),
                                    Column::always("Trạng thái"),
                                    Column::always("Tạo lúc"),
                                    Column::always(""),
                                ]
                                rows=build_rows()
                            />
                        }
                        .into_any()
                    }}
                </Panel>
            </div>

            {move || pending_delete.get().map(|(_, target_url)| view! {
                <ConfirmDialog
                    open=true
                    title=delete_title(&target_url)
                    message=delete_message()
                    confirm_label=if deleting.get() { "Đang gỡ…".to_string() } else { "Gỡ endpoint".to_string() }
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
