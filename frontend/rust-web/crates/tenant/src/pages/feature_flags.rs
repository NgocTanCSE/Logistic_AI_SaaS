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

//! Feature flag của tenant — chế độ ĐỌC + LÀM.
//!
//! Backend `tenant_settings.rs`:
//! - `GET /tenant/feature-flags` — đòi `feature-flags:manage` (không phải
//!   `feature-flags:read`), trả **mảng** `{ id, key, enabled, description,
//!   createdAt, updatedAt }`.
//! - `POST /tenant/feature-flags` — `{ key, description?, enabled? }`; key chỉ
//!   gồm chữ, số, `-`, `_`; đòi app `oms` + `feature-flags:manage`.
//! - `PATCH /tenant/feature-flags/{id}` — `{ enabled?, description? }`; đòi app
//!   `oms` + `feature-flags:manage`.
//! - `DELETE /tenant/feature-flags/{id}`.
//! - `POST /tenant/feature-flags/bulk` — `{ flags: [CreateFlagBody] }`, tối đa
//!   100, upsert theo `(tenant_id, key)`.
//! - `GET /tenant/feature-flags/check/{key}` — chỉ cần `feature-flags:read`,
//!   trả `{ key, enabled, description? }`.
//!
//! Vì danh sách đòi `feature-flags:manage` nên trang và mục nav đều gate theo
//! quyền đó; vai chỉ có `feature-flags:read` vẫn dùng được khu "Kiểm tra cờ".

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use std::sync::Arc;

use shared::api;
use shared::auth::{self, Portal};
use shared::format::format_datetime;
use ui::{
    Button, ButtonSize, ButtonVariant, Checkbox, Column, ConfirmDialog, DataTable, Drawer,
    EmptyState, ErrorState, Input, LoadingRows, PageBar, Panel, PartialBanner, StatusDot,
    StatusTone,
};

/// `valid_flag_key` của backend: chữ, số, `-`, `_`, không rỗng.
fn valid_flag_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn text_of(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Danh sách trả về là mảng trần (`Value::Array`); chấp nhận thêm envelope
/// `{ data: [...] }` để không vỡ nếu backend bọc lại.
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

/// Một dòng trong phần xem trước bulk: `key` là bắt buộc; mô tả tuỳ chọn.
/// Hỗ trợ cú pháp `key | mô tả` hoặc chỉ `key` (dòng trống bị bỏ qua).
fn parse_bulk_lines(input: &str) -> Result<Vec<Value>, String> {
    let mut flags: Vec<Value> = Vec::new();
    for (index, raw) in input.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, description) = match line.split_once('|') {
            Some((key, description)) => (
                key.trim(),
                Some(description.trim().to_string()).filter(|value| !value.is_empty()),
            ),
            None => (line, None),
        };
        if !valid_flag_key(key) {
            return Err(format!(
                "Dòng {}: key \"{}\" chỉ gồm chữ, số, gạch ngang hoặc gạch dưới.",
                index + 1,
                key
            ));
        }
        let mut item = json!({ "key": key });
        if let Some(description) = description {
            item["description"] = Value::String(description);
        }
        flags.push(item);
    }
    if flags.is_empty() {
        return Err("Chưa có cờ nào để nhập.".to_string());
    }
    if flags.len() > 100 {
        return Err("Tối đa 100 feature flag mỗi lần.".to_string());
    }
    Ok(flags)
}

#[component]
pub fn FeatureFlags() -> impl IntoView {
    let may_manage = allows("feature-flags:manage");
    let may_read = may_manage || allows("feature-flags:read");

    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(may_manage);
    let (error, set_error) = signal(None::<String>);
    let (reload_token, set_reload_token) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (action_error, set_action_error) = signal(None::<String>);
    let (busy_id, set_busy_id) = signal(None::<String>);

    // Drawer thêm / sửa cờ.
    let (form_open, set_form_open) = signal(false);
    let (editing, set_editing) = signal(None::<Value>);
    let (key_value, set_key_value) = signal(String::new());
    let (description, set_description) = signal(String::new());
    let (enabled, set_enabled) = signal(false);
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    // Xoá.
    let (pending_delete, set_pending_delete) = signal(None::<Value>);
    let (deleting, set_deleting) = signal(false);
    let (delete_error, set_delete_error) = signal(None::<String>);

    // Bulk.
    let (bulk_open, set_bulk_open) = signal(false);
    let (bulk_text, set_bulk_text) = signal(String::new());
    let (bulk_saving, set_bulk_saving) = signal(false);
    let (bulk_error, set_bulk_error) = signal(None::<String>);

    // Kiểm tra cờ.
    let (check_key, set_check_key) = signal(String::new());
    let (check_result, set_check_result) = signal(None::<Value>);
    let (check_error, set_check_error) = signal(None::<String>);
    let (checking, set_checking) = signal(false);

    // Chỉ gọi `GET /tenant/feature-flags` khi có `feature-flags:manage`; thiếu
    // quyền thì handler trả 403, không dựng một lỗi giả.
    Effect::new(move |_| {
        let _ = reload_token.get();
        if !may_manage {
            set_loading.set(false);
            return;
        }
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Tenant, "/tenant/feature-flags").await {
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

    let retry = Callback::new(move |_: ()| set_reload_token.update(|value| *value += 1));

    let open_create = Callback::new(move |_: ()| {
        set_editing.set(None);
        set_key_value.set(String::new());
        set_description.set(String::new());
        set_enabled.set(false);
        set_form_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        set_form_open.set(true);
    });

    let open_edit = Callback::new(move |row: Value| {
        set_editing.set(Some(row.clone()));
        set_key_value.set(text_of(&row, "key"));
        set_description.set(text_of(&row, "description"));
        set_enabled.set(row.get("enabled").and_then(Value::as_bool).unwrap_or(false));
        set_form_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        set_form_open.set(true);
    });

    let submit = Callback::new(move |_: ()| {
        if !may_manage || saving.get_untracked() {
            return;
        }
        let is_edit = editing.get_untracked().is_some();
        let key = key_value.get_untracked().trim().to_string();
        if !is_edit && !valid_flag_key(&key) {
            set_form_error.set(Some(
                "Key chỉ gồm chữ, số, gạch ngang hoặc gạch dưới.".to_string(),
            ));
            return;
        }
        let description_value = description.get_untracked().trim().to_string();
        let enabled_value = enabled.get_untracked();
        set_saving.set(true);
        set_form_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            let result = if let Some(row) = editing.get_untracked() {
                let id = text_of(&row, "id");
                let mut body = json!({ "enabled": enabled_value });
                if !description_value.is_empty() {
                    body["description"] = Value::String(description_value.clone());
                }
                api::patch(
                    Portal::Tenant,
                    &format!("/tenant/feature-flags/{id}"),
                    &body,
                )
                .await
            } else {
                let mut body = json!({ "key": key, "enabled": enabled_value });
                if !description_value.is_empty() {
                    body["description"] = Value::String(description_value.clone());
                }
                api::post(Portal::Tenant, "/tenant/feature-flags", &body).await
            };
            match result {
                Ok(_) => {
                    set_form_open.set(false);
                    set_notice.set(Some(if is_edit {
                        "Đã cập nhật cờ.".to_string()
                    } else {
                        "Đã thêm cờ.".to_string()
                    }));
                    set_reload_token.update(|value| *value += 1);
                }
                Err(err) => set_form_error.set(Some(err.message())),
            }
            set_saving.set(false);
        });
    });

    let toggle = Callback::new(move |row: Value| {
        if !may_manage || busy_id.get_untracked().is_some() {
            return;
        }
        let id = text_of(&row, "id");
        let current = row.get("enabled").and_then(Value::as_bool).unwrap_or(false);
        set_busy_id.set(Some(id.clone()));
        set_notice.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            let body = json!({ "enabled": !current });
            match api::patch(
                Portal::Tenant,
                &format!("/tenant/feature-flags/{id}"),
                &body,
            )
            .await
            {
                Ok(_) => {
                    set_notice.set(Some(if current {
                        "Đã tắt cờ.".to_string()
                    } else {
                        "Đã bật cờ.".to_string()
                    }));
                    set_reload_token.update(|value| *value += 1);
                }
                Err(err) => set_action_error.set(Some(err.message())),
            }
            set_busy_id.set(None);
        });
    });

    let confirm_delete = Callback::new(move |_: ()| {
        if !may_manage || deleting.get_untracked() {
            return;
        }
        let Some(row) = pending_delete.get_untracked() else {
            return;
        };
        let id = text_of(&row, "id");
        set_deleting.set(true);
        set_delete_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            match api::del(Portal::Tenant, &format!("/tenant/feature-flags/{id}")).await {
                Ok(_) => {
                    set_pending_delete.set(None);
                    set_notice.set(Some("Đã xoá cờ.".to_string()));
                    set_reload_token.update(|value| *value += 1);
                }
                Err(err) => set_delete_error.set(Some(err.message())),
            }
            set_deleting.set(false);
        });
    });

    let submit_bulk = Callback::new(move |_: ()| {
        if !may_manage || bulk_saving.get_untracked() {
            return;
        }
        let flags = match parse_bulk_lines(&bulk_text.get_untracked()) {
            Ok(flags) => flags,
            Err(message) => {
                set_bulk_error.set(Some(message));
                return;
            }
        };
        set_bulk_saving.set(true);
        set_bulk_error.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        spawn_local(async move {
            let body = json!({ "flags": flags });
            match api::post(Portal::Tenant, "/tenant/feature-flags/bulk", &body).await {
                Ok(value) => {
                    let count = rows_of(&value).len();
                    set_bulk_open.set(false);
                    set_bulk_text.set(String::new());
                    set_notice.set(Some(format!("Đã nhập {count} cờ.")));
                    set_reload_token.update(|value| *value += 1);
                }
                Err(err) => set_bulk_error.set(Some(err.message())),
            }
            set_bulk_saving.set(false);
        });
    });

    let run_check = Callback::new(move |_: ()| {
        if !may_read || checking.get_untracked() {
            return;
        }
        let key = check_key.get_untracked().trim().to_string();
        if key.is_empty() {
            set_check_error.set(Some("Nhập key cần kiểm tra.".to_string()));
            return;
        }
        set_checking.set(true);
        set_check_error.set(None);
        set_check_result.set(None);
        spawn_local(async move {
            match api::get(
                Portal::Tenant,
                &format!("/tenant/feature-flags/check/{key}"),
            )
            .await
            {
                Ok(value) => set_check_result.set(Some(value)),
                Err(err) => set_check_error.set(Some(err.message())),
            }
            set_checking.set(false);
        });
    });

    let build_rows = move || {
        rows.get()
            .into_iter()
            .map(|row| {
                let key = text_of(&row, "key");
                let description = text_of(&row, "description");
                let description_cell = if description.is_empty() {
                    "—".to_string()
                } else {
                    description
                };
                let is_enabled = row.get("enabled").and_then(Value::as_bool).unwrap_or(false);
                let updated = format_datetime(&text_of(&row, "updatedAt"));
                let id = text_of(&row, "id");
                let busy = move || busy_id.get().as_deref() == Some(id.as_str());

                let edit_cb = {
                    let row_value = row.clone();
                    Callback::new(move |_: ()| open_edit.run(row_value.clone()))
                };
                let toggle_cb = {
                    let row_value = row.clone();
                    Callback::new(move |_: ()| toggle.run(row_value.clone()))
                };
                let delete_cb = {
                    let row_value = row.clone();
                    Callback::new(move |_: ()| {
                        set_delete_error.set(None);
                        set_pending_delete.set(Some(row_value.clone()));
                    })
                };

                let key_cell = {
                    let key = key.clone();
                    Arc::new(move || {
                        view! { <span class="block font-mono text-[12px] text-ink">{key.clone()}</span> }
                            .into_any()
                    }) as ChildrenFn
                };
                let description_cell = {
                    let description_cell = description_cell.clone();
                    Arc::new(move || {
                        view! {
                            <span class="block text-[12px] text-ink-soft">{description_cell.clone()}</span>
                        }
                        .into_any()
                    }) as ChildrenFn
                };
                let enabled_cell = Arc::new(move || {
                    view! {
                        <span class="flex items-center gap-1.5 text-[12px] text-ink-soft">
                            <StatusDot tone=if is_enabled { StatusTone::Success } else { StatusTone::Neutral } />
                            {if is_enabled { "Đang bật" } else { "Đang tắt" }}
                        </span>
                    }
                    .into_any()
                }) as ChildrenFn;
                let updated_cell = {
                    let updated = updated.clone();
                    Arc::new(move || {
                        view! {
                            <span class="block text-[12px] tabular-nums text-ink-soft">{updated.clone()}</span>
                        }
                        .into_any()
                    }) as ChildrenFn
                };

                let mut cells: Vec<ChildrenFn> = vec![key_cell, description_cell, enabled_cell];
                if may_manage {
                    cells.push(updated_cell);
                    cells.push(Arc::new(move || {
                        view! {
                            <span class="flex items-center justify-end gap-1.5 whitespace-nowrap">
                                <Button
                                    size=ButtonSize::Sm
                                    variant=ButtonVariant::Secondary
                                    disabled=busy()
                                    on_click=toggle_cb
                                >
                                    {move || if is_enabled { "Tắt" } else { "Bật" }}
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
            .collect()
    };

    view! {
        <section class="py-2">
            <PageBar
                eyebrow="QUẢN TRỊ · CẤU HÌNH"
                title="Feature flag"
                description="Bật tắt tính năng theo tenant và tra trạng thái một cờ theo key."
                actions=view! {
                    {(may_manage).then(|| view! {
                        <Button
                            variant=ButtonVariant::Secondary
                            on_click=Callback::new(move |_: ()| {
                                set_bulk_error.set(None);
                                set_notice.set(None);
                                set_action_error.set(None);
                                set_bulk_open.set(true);
                            })
                        >
                            "Nhập hàng loạt"
                        </Button>
                        <Button
                            variant=ButtonVariant::Primary
                            on_click=Callback::new(move |_: ()| open_create.run(()))
                        >
                            "Thêm cờ"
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

                <Panel index="01" label="DANH SÁCH" title="Cờ của tenant">
                    {move || {
                        if !may_manage {
                            return view! {
                                <PartialBanner tone=StatusTone::Warning>
                                    "Danh sách cờ cần quyền quản lý feature flag (feature-flags:manage)."
                                </PartialBanner>
                            }
                            .into_any();
                        }
                        if loading.get() {
                            return view! { <LoadingRows columns=5 rows=5 /> }.into_any();
                        }
                        if let Some(message) = error.get() {
                            return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                        }
                        if rows.get().is_empty() {
                            return view! {
                                <EmptyState
                                    title="Chưa có feature flag"
                                    description="Thêm cờ đầu tiên để bật tắt tính năng theo tenant."
                                />
                            }
                            .into_any();
                        }
                        view! {
                            <DataTable
                                columns=vec![
                                    Column::identity("Key"),
                                    Column::always("Mô tả"),
                                    Column::always("Trạng thái"),
                                    Column::from_sm("Cập nhật"),
                                    Column::right("Thao tác"),
                                ]
                                rows=build_rows()
                            />
                        }
                        .into_any()
                    }}
                </Panel>

                <Panel index="02" label="TRA CỨU" title="Kiểm tra cờ">
                    {move || {
                        if !may_read {
                            return view! {
                                <PartialBanner tone=StatusTone::Warning>
                                    "Kiểm tra cờ cần quyền feature-flags:read."
                                </PartialBanner>
                            }
                            .into_any();
                        }
                        view! {
                            <form
                                class="flex flex-col gap-3"
                                on:submit=move |event| {
                                    event.prevent_default();
                                    run_check.run(());
                                }
                            >
                                <div class="flex flex-wrap items-end gap-3">
                                    <div class="min-w-[240px] flex-1">
                                        <Input
                                            id="flag-check-key"
                                            label="Key cần kiểm tra"
                                            value=check_key.get()
                                            placeholder="new-checkout"
                                            disabled=checking.get()
                                            on_input=Callback::new(move |value| {
                                                set_check_key.set(value);
                                                set_check_error.set(None);
                                                set_check_result.set(None);
                                            })
                                        />
                                    </div>
                                    <Button
                                        variant=ButtonVariant::Secondary
                                        disabled=checking.get()
                                        on_click=Callback::new(move |_: ()| run_check.run(()))
                                    >
                                        {move || if checking.get() { "Đang kiểm tra…" } else { "Kiểm tra" }}
                                    </Button>
                                </div>
                                {move || check_error.get().map(|message| view! {
                                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                                })}
                                {move || check_result.get().map(|result| {
                                    let key = text_of(&result, "key");
                                    let enabled = result
                                        .get("enabled")
                                        .and_then(Value::as_bool)
                                        .unwrap_or(false);
                                    let description = text_of(&result, "description");
                                    view! {
                                        <div class="flex flex-col gap-2 rounded-[10px] border border-line bg-surface px-4 py-3">
                                            <div class="flex flex-wrap items-center gap-2">
                                                <span class="font-mono text-[12px] text-ink">{key}</span>
                                                <span class="flex items-center gap-1.5 text-[12px] text-ink-soft">
                                                    <StatusDot tone=if enabled { StatusTone::Success } else { StatusTone::Neutral } />
                                                    {if enabled { "Đang bật" } else { "Đang tắt" }}
                                                </span>
                                            </div>
                                            {(!description.is_empty()).then(|| view! {
                                                <p class="text-[12px] text-ink-soft">{description}</p>
                                            })}
                                        </div>
                                    }
                                })}
                            </form>
                        }
                        .into_any()
                    }}
                </Panel>
            </div>

            {move || {
                if !form_open.get() || !may_manage {
                    return ().into_any();
                }
                let is_edit = editing.get().is_some();
                let title = if is_edit { "Sửa feature flag" } else { "Thêm feature flag" };
                view! {
                    <Drawer
                        open=Signal::derive(move || form_open.get())
                        title=title
                        on_close=Callback::new(move |_: ()| set_form_open.set(false))
                    >
                        <form
                            class="flex flex-col gap-3"
                            on:submit=move |event| {
                                event.prevent_default();
                                submit.run(());
                            }
                        >
                            <Input
                                id="flag-key"
                                label="Key"
                                value=key_value.get()
                                placeholder="new-checkout"
                                disabled=is_edit || saving.get()
                                on_input=Callback::new(move |value| {
                                    set_key_value.set(value);
                                    set_form_error.set(None);
                                })
                            />
                            <p class="text-[11px] text-ink-faint">
                                "Key chỉ gồm chữ, số, gạch ngang hoặc gạch dưới; không sửa được sau khi tạo."
                            </p>
                            <Input
                                id="flag-description"
                                label="Mô tả"
                                value=description.get()
                                placeholder="Bật luồng đặt hàng mới"
                                disabled=saving.get()
                                on_input=Callback::new(move |value| set_description.set(value))
                            />
                            <Checkbox
                                id="flag-enabled"
                                label="Bật cờ ngay"
                                checked=enabled.get()
                                on_change=Callback::new(move |on: bool| set_enabled.set(on))
                            />
                            {move || form_error.get().map(|message| view! {
                                <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                            })}
                            <div class="mt-2 flex items-center justify-end gap-2">
                                <Button
                                    variant=ButtonVariant::Secondary
                                    on_click=Callback::new(move |_: ()| set_form_open.set(false))
                                >
                                    "Huỷ"
                                </Button>
                                <Button
                                    variant=ButtonVariant::Primary
                                    disabled=saving.get()
                                    on_click=Callback::new(move |_: ()| submit.run(()))
                                >
                                    {move || if saving.get() { "Đang lưu…" } else { "Lưu" }}
                                </Button>
                            </div>
                        </form>
                    </Drawer>
                }
                .into_any()
            }}

            {move || {
                if !bulk_open.get() || !may_manage {
                    return ().into_any();
                }
                view! {
                    <Drawer
                        open=Signal::derive(move || bulk_open.get())
                        title="Nhập feature flag hàng loạt"
                        on_close=Callback::new(move |_: ()| set_bulk_open.set(false))
                    >
                        <div class="flex flex-col gap-3">
                            <p class="text-[12px] leading-5 text-ink-soft">
                                "Mỗi dòng một cờ: key hoặc key | mô tả. Cờ đã có sẽ được cập nhật theo key; tối đa 100 dòng."
                            </p>
                            <ui::Textarea
                                id="flag-bulk"
                                label="Danh sách cờ"
                                value=bulk_text.get()
                                disabled=bulk_saving.get()
                                on_input=Callback::new(move |value| {
                                    set_bulk_text.set(value);
                                    set_bulk_error.set(None);
                                })
                            />
                            {move || bulk_error.get().map(|message| view! {
                                <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                            })}
                            <div class="mt-2 flex items-center justify-end gap-2">
                                <Button
                                    variant=ButtonVariant::Secondary
                                    on_click=Callback::new(move |_: ()| set_bulk_open.set(false))
                                >
                                    "Huỷ"
                                </Button>
                                <Button
                                    variant=ButtonVariant::Primary
                                    disabled=bulk_saving.get()
                                    on_click=Callback::new(move |_: ()| submit_bulk.run(()))
                                >
                                    {move || if bulk_saving.get() { "Đang nhập…" } else { "Nhập cờ" }}
                                </Button>
                            </div>
                        </div>
                    </Drawer>
                }
                .into_any()
            }}

            {move || pending_delete.get().map(|row| {
                let key = text_of(&row, "key");
                view! {
                    <ConfirmDialog
                        open=true
                        title=format!("Xoá cờ {key}?")
                        message=match delete_error.get() {
                            Some(message) => format!("Không xoá được: {message}"),
                            None => "Cờ này sẽ bị xoá khỏi tenant; không thể khôi phục từ giao diện.".to_string(),
                        }
                        confirm_label=if deleting.get() { "Đang xoá…".to_string() } else { "Xoá cờ".to_string() }
                        on_confirm=confirm_delete
                        on_cancel=Callback::new(move |_: ()| {
                            if !deleting.get_untracked() {
                                set_pending_delete.set(None);
                                set_delete_error.set(None);
                            }
                        })
                    />
                }
            })}
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flag_key_matches_backend_rule() {
        assert!(valid_flag_key("new-checkout"));
        assert!(valid_flag_key("flag_2"));
        assert!(!valid_flag_key(""));
        assert!(!valid_flag_key("has space"));
        assert!(!valid_flag_key("a/b"));
    }

    #[test]
    fn bulk_lines_parse_key_and_optional_description() {
        let parsed = parse_bulk_lines("new-checkout | Bật luồng mới\n# chú thích\n\nflag_2\n")
            .expect("hợp lệ");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0]["key"], "new-checkout");
        assert_eq!(parsed[0]["description"], "Bật luồng mới");
        assert_eq!(parsed[1]["key"], "flag_2");
        assert!(parsed[1].get("description").is_none());
    }

    #[test]
    fn bulk_lines_reject_invalid_key_and_empty_input() {
        assert!(parse_bulk_lines("bad key").is_err());
        assert!(parse_bulk_lines("   \n\n").is_err());
    }
}
