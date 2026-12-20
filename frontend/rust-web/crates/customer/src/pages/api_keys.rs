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

//! Quản lý API key của khách hàng — chế độ ĐỌC + LÀM.
//!
//! Hợp đồng backend:
//! - `GET /client/api-keys` → mảng `{id,name,prefix,scopes,createdAt,revokedAt}`
//! - `POST /client/api-keys` body `{name?: string, scopes?: string[]}` →
//!   `{key: raw, id, name, scopes, createdAt}` (raw key chỉ trả một lần)
//! - `DELETE /client/api-keys/{id}` → `{ok:true}`
//!
//! Quyền: `clients:manage`. Thiếu quyền thì trang hiển thị thông báo rõ và
//! không gọi API; nav cũng ẩn mục này theo cùng quyền.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{Map, Value};
use std::sync::Arc;

use shared::api;
use shared::auth::{self, Portal};
use shared::format::format_datetime;
use ui::{
    Button, ButtonSize, ButtonVariant, Column, ConfirmDialog, DataTable, EmptyState, ErrorState,
    Input, LoadingRows, PageBar, Panel, PartialBanner, StatusDot, StatusTone,
};

#[derive(Debug, Clone, PartialEq, Eq)]
struct CreatedKey {
    key: String,
    name: String,
    scopes: Vec<String>,
    created_at: String,
}

fn allows_manage() -> bool {
    auth::current(Portal::Customer).is_some_and(|session| session.allows("clients:manage"))
}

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
        .trim()
        .to_string()
}

fn scopes_of(row: &Value) -> Vec<String> {
    row.get("scopes")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|scope| !scope.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn scopes_label(row: &Value) -> String {
    let scopes = scopes_of(row);
    if scopes.is_empty() {
        "—".to_string()
    } else {
        scopes.join(", ")
    }
}

fn parse_scopes(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|scope| !scope.is_empty())
        .map(str::to_string)
        .collect()
}

fn create_body(name: &str, scopes_raw: &str) -> Value {
    let mut body = Map::new();
    let name = name.trim();
    if !name.is_empty() {
        body.insert("name".to_string(), Value::String(name.to_string()));
    }
    let scopes = parse_scopes(scopes_raw);
    if !scopes.is_empty() {
        body.insert(
            "scopes".to_string(),
            Value::Array(scopes.into_iter().map(Value::String).collect()),
        );
    }
    Value::Object(body)
}

fn parse_created(value: &Value) -> Option<CreatedKey> {
    let key = text_of(value, "key");
    if key.is_empty() {
        return None;
    }
    Some(CreatedKey {
        key,
        name: text_of(value, "name"),
        scopes: scopes_of(value),
        created_at: text_of(value, "createdAt"),
    })
}

fn is_revoked(row: &Value) -> bool {
    row.get("revokedAt")
        .and_then(Value::as_str)
        .is_some_and(|value| !value.trim().is_empty())
}

fn copy_text(value: &str) {
    if let Some(window) = web_sys::window() {
        let clipboard = window.navigator().clipboard();
        let _ = clipboard.write_text(value);
    }
}

#[component]
pub fn ApiKeys() -> impl IntoView {
    if !allows_manage() {
        return view! {
            <section class="py-2">
                <PageBar
                    eyebrow="KHÁCH HÀNG · TÍCH HỢP"
                    title="API key"
                    description="Quản lý khoá gọi API của doanh nghiệp."
                />
                <div class="mt-6 max-w-3xl">
                    <EmptyState
                        title="Không có quyền truy cập"
                        description="Tài khoản của bạn cần quyền clients:manage để quản lý API key."
                    />
                </div>
            </section>
        }
        .into_any();
    }

    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);

    let (name, set_name) = signal(String::new());
    let (scopes_input, set_scopes_input) = signal(String::new());
    let (creating, set_creating) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);
    let (created_key, set_created_key) = signal(None::<CreatedKey>);
    let (copied, set_copied) = signal(false);

    let (pending_revoke, set_pending_revoke) = signal(None::<(String, String)>);
    let (revoking, set_revoking) = signal(false);
    let (revoke_error, set_revoke_error) = signal(None::<String>);

    Effect::new(move |_| {
        let _ = reload.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Customer, "/client/api-keys").await {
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
        if creating.get_untracked() {
            return;
        }
        let body = create_body(&name.get_untracked(), &scopes_input.get_untracked());
        set_creating.set(true);
        set_form_error.set(None);
        set_notice.set(None);
        spawn_local(async move {
            match api::post(Portal::Customer, "/client/api-keys", &body).await {
                Ok(value) => match parse_created(&value) {
                    Some(created) => {
                        set_created_key.set(Some(created));
                        set_copied.set(false);
                        set_name.set(String::new());
                        set_scopes_input.set(String::new());
                        set_notice.set(Some("Đã tạo API key.".to_string()));
                        set_reload.update(|value| *value += 1);
                    }
                    None => set_form_error.set(Some(
                        "Phản hồi máy chủ không có khoá mới. Hãy kiểm tra danh sách.".to_string(),
                    )),
                },
                Err(err) => set_form_error.set(Some(err.message())),
            }
            set_creating.set(false);
        });
    });

    let confirm_revoke = Callback::new(move |_: ()| {
        let Some((id, _)) = pending_revoke.get_untracked() else {
            return;
        };
        if revoking.get_untracked() {
            return;
        }
        set_revoking.set(true);
        set_revoke_error.set(None);
        spawn_local(async move {
            match api::del(Portal::Customer, &format!("/client/api-keys/{id}")).await {
                Ok(_) => {
                    set_pending_revoke.set(None);
                    set_notice.set(Some("Đã thu hồi API key.".to_string()));
                    set_reload.update(|value| *value += 1);
                }
                Err(err) => set_revoke_error.set(Some(err.message())),
            }
            set_revoking.set(false);
        });
    });

    let build_rows = move || {
        rows.get()
            .into_iter()
            .map(|row| {
                let id = text_of(&row, "id");
                let name = text_of(&row, "name");
                let label = if name.is_empty() {
                    text_of(&row, "prefix")
                } else {
                    format!("{} ({})", name, text_of(&row, "prefix"))
                };
                let prefix = text_of(&row, "prefix");
                let scopes = scopes_label(&row);
                let created = format_datetime(&text_of(&row, "createdAt"));
                let revoked = is_revoked(&row);
                let revoke_cb = {
                    let id = id.clone();
                    let label = label.clone();
                    Callback::new(move |_: ()| {
                        set_revoke_error.set(None);
                        set_pending_revoke.set(Some((id.clone(), label.clone())));
                    })
                };
                let cells: Vec<ChildrenFn> = vec![
                    Arc::new(move || {
                        view! {
                            <span class="block text-[13px] font-medium text-ink">
                                {if name.is_empty() { "—".to_string() } else { name.clone() }}
                            </span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    {
                        let prefix = prefix.clone();
                        Arc::new(move || {
                            view! {
                                <span class="block font-mono text-[12px] text-ink">{prefix.clone()}</span>
                            }
                            .into_any()
                        }) as ChildrenFn
                    },
                    {
                        let scopes = scopes.clone();
                        Arc::new(move || {
                            view! {
                                <span class="block text-[12px] text-ink-soft">{scopes.clone()}</span>
                            }
                            .into_any()
                        }) as ChildrenFn
                    },
                    Arc::new(move || {
                        view! {
                            <span class="flex items-center gap-1.5 text-[12px] text-ink-soft">
                                <StatusDot tone=if revoked { StatusTone::Danger } else { StatusTone::Success } />
                                {if revoked { "Đã thu hồi" } else { "Đang hoạt động" }}
                            </span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="block text-[12px] tabular-nums text-ink-soft">{created.clone()}</span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            {(!revoked).then(|| view! {
                                <Button
                                    size=ButtonSize::Sm
                                    variant=ButtonVariant::Secondary
                                    on_click=revoke_cb
                                >
                                    "Thu hồi"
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

    let delete_message = move || match revoke_error.get() {
        Some(message) => format!("Không thu hồi được: {message}"),
        None => "Khoá này sẽ bị thu hồi và không gọi API được nữa. Hành động không thể hoàn tác."
            .to_string(),
    };

    view! {
        <section class="py-2">
            <PageBar
                eyebrow="KHÁCH HÀNG · TÍCH HỢP"
                title="API key"
                description="Tạo và thu hồi khoá gọi API tích hợp hệ thống ngoài của doanh nghiệp."
            />

            <div class="mt-6 max-w-5xl space-y-4">
                {move || notice.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Success>
                        <span class="flex-1">{message}</span>
                        <button
                            type="button"
                            class="text-ink-faint hover:text-ink"
                            aria-label="Đóng thông báo"
                            on:click=move |_| set_notice.set(None)
                        >"×"</button>
                    </PartialBanner>
                })}

                {move || created_key.get().map(|created| {
                    let raw_key = created.key.clone();
                    view! {
                        <Panel index="01" label="LƯU NGAY" title="Khoá vừa tạo">
                            <div class="space-y-3">
                                <PartialBanner tone=StatusTone::Warning>
                                    <span class="flex-1">
                                        "Khoá chỉ hiển thị một lần. Hãy sao chép và lưu an toàn; rời trang sẽ không xem lại được."
                                    </span>
                                </PartialBanner>
                                <div class="flex flex-wrap items-center gap-2 rounded-[9px] border border-line bg-surface-alt px-3 py-2">
                                    <code class="min-w-0 flex-1 break-all font-mono text-[12px] text-ink">
                                        {raw_key.clone()}
                                    </code>
                                    <Button
                                        size=ButtonSize::Sm
                                        variant=ButtonVariant::Secondary
                                        on_click=Callback::new(move |_: ()| {
                                            copy_text(&raw_key);
                                            set_copied.set(true);
                                        })
                                    >
                                        {move || if copied.get() { "Đã sao chép" } else { "Sao chép" }}
                                    </Button>
                                </div>
                                <div class="flex flex-wrap items-center justify-between gap-2 text-[11px] text-ink-faint">
                                    <span>
                                        {if created.name.is_empty() {
                                            "Không đặt tên".to_string()
                                        } else {
                                            created.name.clone()
                                        }}
                                        {if created.scopes.is_empty() {
                                            String::new()
                                        } else {
                                            format!(" · {}", created.scopes.join(", "))
                                        }}
                                    </span>
                                    <button
                                        type="button"
                                        class="text-[11px] font-medium text-ink-soft hover:text-ink"
                                        on:click=move |_| set_created_key.set(None)
                                    >
                                        "Đã lưu, ẩn khoá"
                                    </button>
                                </div>
                            </div>
                        </Panel>
                    }
                })}

                <Panel index="02" label="LÀM" title="Tạo API key">
                    <div class="space-y-3">
                        <div class="grid gap-3 sm:grid-cols-2">
                            <Input
                                id="api-key-name"
                                label="Tên khoá"
                                value=name.get()
                                placeholder="Tích hợp ERP"
                                disabled=creating.get_untracked()
                                on_input=Callback::new(move |value| {
                                    set_name.set(value);
                                    set_form_error.set(None);
                                })
                            />
                            <Input
                                id="api-key-scopes"
                                label="Quyền (cách nhau bằng dấu phẩy)"
                                value=scopes_input.get()
                                placeholder="orders:read, clients:read"
                                disabled=creating.get_untracked()
                                on_input=Callback::new(move |value| {
                                    set_scopes_input.set(value);
                                    set_form_error.set(None);
                                })
                            />
                        </div>
                        <p class="text-[11px] text-ink-faint">
                            "Để trống quyền nếu muốn dùng phạm vi mặc định của doanh nghiệp."
                        </p>
                        {move || form_error.get().map(|message| view! {
                            <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                        })}
                        <Button
                            variant=ButtonVariant::Primary
                            disabled=creating.get_untracked()
                            on_click=submit
                        >
                            {move || if creating.get() { "Đang tạo…" } else { "Tạo khoá" }}
                        </Button>
                    </div>
                </Panel>

                <Panel index="03" label="DANH SÁCH" title="Khoá API của doanh nghiệp">
                    {move || {
                        if loading.get() {
                            return view! { <LoadingRows columns=6 rows=4 /> }.into_any();
                        }
                        if let Some(message) = error.get() {
                            return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                        }
                        if rows.get().is_empty() {
                            return view! {
                                <EmptyState
                                    title="Chưa có API key"
                                    description="Tạo khoá đầu tiên để tích hợp hệ thống ngoài."
                                />
                            }
                            .into_any();
                        }
                        view! {
                            <DataTable
                                columns=vec![
                                    Column::identity("Tên"),
                                    Column::always("Tiền tố"),
                                    Column::from_sm("Quyền"),
                                    Column::always("Trạng thái"),
                                    Column::from_sm("Tạo lúc"),
                                    Column::always(""),
                                ]
                                rows=build_rows()
                            />
                        }
                        .into_any()
                    }}
                </Panel>
            </div>

            {move || pending_revoke.get().map(|(_, label)| view! {
                <ConfirmDialog
                    open=true
                    title=format!("Thu hồi API key {label}?")
                    message=delete_message()
                    confirm_label=if revoking.get() { "Đang thu hồi…".to_string() } else { "Thu hồi".to_string() }
                    on_confirm=confirm_revoke
                    on_cancel=Callback::new(move |_: ()| {
                        if !revoking.get_untracked() {
                            set_pending_revoke.set(None);
                            set_revoke_error.set(None);
                        }
                    })
                />
            })}
        </section>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn list_rows_accept_array_and_envelope() {
        assert_eq!(rows_of(&json!([{ "id": "k1" }])).len(), 1);
        assert_eq!(
            rows_of(&json!({ "data": [{ "id": "k1" }, { "id": "k2" }] })).len(),
            2
        );
        assert!(rows_of(&json!({})).is_empty());
    }

    #[test]
    fn create_body_trims_name_and_parses_scopes() {
        let body = create_body("  ERP  ", " orders:read , clients:read, ,");
        assert_eq!(
            body,
            json!({ "name": "ERP", "scopes": ["orders:read", "clients:read"] })
        );

        // Không bắt buộc trường nào — body rỗng vẫn hợp lệ theo hợp đồng.
        assert_eq!(create_body("   ", " , "), json!({}));
    }

    #[test]
    fn parse_created_requires_raw_key_and_reads_fields() {
        let parsed = parse_created(&json!({
            "key": "raw-secret",
            "id": "k1",
            "name": "ERP",
            "scopes": ["orders:read"],
            "createdAt": "2026-12-19T10:00:00Z"
        }))
        .expect("created key");
        assert_eq!(parsed.key, "raw-secret");
        assert_eq!(parsed.name, "ERP");
        assert_eq!(parsed.scopes, vec!["orders:read".to_string()]);
        assert_eq!(parsed.created_at, "2026-12-19T10:00:00Z");

        assert!(parse_created(&json!({ "id": "k1" })).is_none());
        assert!(parse_created(&json!({ "key": "  " })).is_none());
    }

    #[test]
    fn revoked_rows_are_marked_and_scopes_have_fallback() {
        assert!(is_revoked(&json!({ "revokedAt": "2026-12-19T10:00:00Z" })));
        assert!(!is_revoked(&json!({ "revokedAt": null })));
        assert!(!is_revoked(&json!({ "revokedAt": "" })));
        assert_eq!(
            scopes_label(&json!({ "scopes": ["orders:read", "clients:read"] })),
            "orders:read, clients:read"
        );
        assert_eq!(scopes_label(&json!({ "scopes": [] })), "—");
    }
}
