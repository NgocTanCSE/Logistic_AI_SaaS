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

//! Danh sách tenant của Super Admin — chế độ ĐỌC + LÀM.
//!
//! `POST /admin/tenants` nhận name + slug (+ planId, maxUsers tùy chọn);
//! `PATCH /admin/tenants/{id}` nhận name/status/maxUsers. Tenant mới luôn
//! chủ động tạo ở trạng thái PENDING — form tạo không có trường trạng thái.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Map, Value};
use std::sync::Arc;

use shared::api;
use shared::auth::{self, Portal};
use shell::resource::status_label;
use ui::{
    Button, ButtonSize, ButtonVariant, Column, ConfirmDialog, DataTable, Drawer, EmptyState,
    ErrorState, Input, LoadingRows, PageBar, PaginationInfo, PartialBanner, SearchInput, Select,
    StatusLabel, StatusTone, TableToolbar,
};

const TENANT_STATUSES: &[&str] = &["PENDING", "ACTIVE", "SUSPENDED", "INACTIVE"];

/// Ghi tenant (`POST`/`PATCH`/`DELETE /admin/tenants`) đòi `SUPER_ADMIN` + app
/// `platform` (`require_super_admin`). FE gate theo role phiên để ẩn nút khi
/// thiếu quyền thay vì gửi request nhận 403.
fn is_super_admin() -> bool {
    auth::current(Portal::Admin).is_some_and(|session| session.role == "SUPER_ADMIN")
}

fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| value.as_array().cloned())
        .unwrap_or_default()
}

fn text(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn tenant_tone(status: &str) -> StatusTone {
    match status {
        "ACTIVE" => StatusTone::Success,
        "PENDING" => StatusTone::Warning,
        "SUSPENDED" | "INACTIVE" => StatusTone::Danger,
        _ => StatusTone::Neutral,
    }
}

fn matches_search(row: &Value, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    row.as_object()
        .map(|object| {
            object.values().any(|value| match value {
                Value::String(text) => text.to_lowercase().contains(needle),
                _ => false,
            })
        })
        .unwrap_or(false)
}

/// Trang tenant của Super Admin: bảng sổ + Drawer tạo + ConfirmDialog
/// ngưng dùng. Không dùng `ResourcePage` vì hành động ngưng dùng là PATCH
/// status riêng, không phải xoá bản ghi.
#[component]
pub fn Tenants() -> impl IntoView {
    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (plans, set_plans) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (query, set_query) = signal(String::new());
    let (status_filter, set_status_filter) = signal(String::new());
    let (page, set_page) = signal(1usize);
    let (notice, set_notice) = signal(None::<String>);

    let (form_open, set_form_open) = signal(false);
    let (form, set_form) = signal(Map::<String, Value>::new());
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    let (suspend_id, set_suspend_id) = signal(None::<String>);
    let (suspend_name, set_suspend_name) = signal(String::new());
    let (suspending, set_suspending) = signal(false);

    let (delete_row, set_delete_row) = signal(None::<Value>);
    let (deleting, set_deleting) = signal(false);
    let (action_error, set_action_error) = signal(None::<String>);

    let can_manage = is_super_admin();

    let reload = move || {
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Admin, "/admin/tenants?limit=100").await {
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
    };
    reload();

    // Gói dùng cho ô chọn trong Drawer tạo; không bắt buộc.
    spawn_local(async move {
        if let Ok(value) = api::get(Portal::Admin, "/admin/billing/plans").await {
            set_plans.set(rows_of(&value));
        }
    });

    let visible = Signal::derive(move || {
        let needle = query.get().trim().to_lowercase();
        let status = status_filter.get();
        rows.get()
            .into_iter()
            .filter(|row| {
                status.is_empty()
                    || row.get("status").and_then(Value::as_str) == Some(status.as_str())
            })
            .filter(|row| matches_search(row, &needle))
            .collect::<Vec<_>>()
    });
    let total = Signal::derive(move || visible.get().len());
    let page_rows = Signal::derive(move || {
        let all = visible.get();
        let start = (page.get().saturating_sub(1)) * 20;
        all.into_iter().skip(start).take(20).collect::<Vec<_>>()
    });

    let open_create = move |_| {
        let mut initial = Map::new();
        initial.insert("name".to_string(), Value::String(String::new()));
        initial.insert("slug".to_string(), Value::String(String::new()));
        initial.insert("planId".to_string(), Value::String(String::new()));
        initial.insert("maxUsers".to_string(), Value::String(String::new()));
        set_form.set(initial);
        set_form_error.set(None);
        set_form_open.set(true);
    };

    let form_value = move |key: &str| {
        form.get()
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };

    let update_form = move |key: &'static str, value: String| {
        set_form.update(|map| {
            map.insert(key.to_string(), Value::String(value));
        });
    };

    let submit_create = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let name = form_value("name").trim().to_string();
        let slug = form_value("slug").trim().to_string();
        if name.is_empty() {
            set_form_error.set(Some("Vui lòng nhập tên tenant.".to_string()));
            return;
        }
        if slug.is_empty() {
            set_form_error.set(Some("Vui lòng nhập slug.".to_string()));
            return;
        }
        // Khớp quy tắc của backend (`validate_slug`): chữ thường, số, `_`, `-`.
        if !slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
        {
            set_form_error.set(Some(
                "Slug chỉ gồm chữ thường, số, gạch ngang/underscore, tối đa 63 ký tự.".to_string(),
            ));
            return;
        }

        let plan_id = form_value("planId");
        let max_users = form_value("maxUsers");
        let mut body = json!({
            "name": name,
            "slug": slug,
        });
        if let Some(object) = body.as_object_mut() {
            if !plan_id.is_empty() {
                object.insert("planId".to_string(), Value::String(plan_id));
            }
            if !max_users.is_empty() {
                match max_users.parse::<i64>() {
                    Ok(number) => {
                        object.insert("maxUsers".to_string(), Value::from(number));
                    }
                    Err(_) => {
                        set_form_error.set(Some("Số người dùng tối đa phải là số.".to_string()));
                        return;
                    }
                }
            }
        }

        set_saving.set(true);
        set_form_error.set(None);
        let body = body.clone();
        spawn_local(async move {
            match api::post(Portal::Admin, "/admin/tenants", &body).await {
                Ok(_) => {
                    set_form_open.set(false);
                    set_notice.set(Some(
                        "Đã tạo tenant. Tenant mới ở trạng thái chờ duyệt.".to_string(),
                    ));
                    reload();
                }
                Err(err) => set_form_error.set(Some(err.message())),
            }
            set_saving.set(false);
        });
    });

    let ask_suspend = Callback::new(move |row: Value| {
        set_suspend_id.set(row.get("id").and_then(Value::as_str).map(str::to_string));
        set_suspend_name.set(text(&row, "name"));
    });

    let confirm_suspend = Callback::new(move |_: ()| {
        let Some(id) = suspend_id.get_untracked() else {
            return;
        };
        if suspending.get_untracked() {
            return;
        }
        set_suspending.set(true);
        let body = json!({ "status": "SUSPENDED" });
        spawn_local(async move {
            match api::patch(Portal::Admin, &format!("/admin/tenants/{id}"), &body).await {
                Ok(_) => {
                    set_suspend_id.set(None);
                    set_notice.set(Some("Đã tạm ngưng tenant.".to_string()));
                    reload();
                }
                Err(err) => {
                    set_notice.set(Some(format!("Không tạm ngưng được: {}", err.message())))
                }
            }
            set_suspending.set(false);
        });
    });

    let ask_delete = Callback::new(move |row: Value| {
        set_notice.set(None);
        set_action_error.set(None);
        set_delete_row.set(Some(row));
    });

    let confirm_delete = Callback::new(move |_: ()| {
        if deleting.get_untracked() {
            return;
        }
        let Some(row) = delete_row.get_untracked() else {
            return;
        };
        let id = text(&row, "id");
        if id.is_empty() {
            set_delete_row.set(None);
            set_action_error.set(Some("Tenant thiếu mã nên không xoá được.".to_string()));
            return;
        }
        let name = text(&row, "name");
        set_deleting.set(true);
        set_action_error.set(None);
        spawn_local(async move {
            match api::del(Portal::Admin, &format!("/admin/tenants/{id}")).await {
                Ok(_) => {
                    set_delete_row.set(None);
                    set_notice.set(Some(format!(
                        "Đã xoá tenant {name}. Trạng thái chuyển sang ngừng hoạt động."
                    )));
                    reload();
                }
                Err(err) => {
                    set_delete_row.set(None);
                    set_action_error.set(Some(format!("Không xoá được tenant: {}", err.message())));
                }
            }
            set_deleting.set(false);
        });
    });

    let plan_options = move || {
        let mut options = vec![("".to_string(), "Không chọn gói".to_string())];
        options.extend(plans.get().iter().map(|row| {
            (
                text(row, "id"),
                format!("{} · {}", text(row, "name"), text(row, "code")),
            )
        }));
        options
    };

    let status_choices = std::iter::once(("".to_string(), "Tất cả".to_string()))
        .chain(
            TENANT_STATUSES
                .iter()
                .map(|value| (value.to_string(), status_label(value))),
        )
        .collect::<Vec<_>>();

    // Các cell của DataTable; mỗi cell là ChildrenFn vì AnyView không Clone.
    let mut table_columns = vec![
        Column::identity("Tên"),
        Column::from_sm("Slug"),
        Column::from_lg("Mã"),
        Column::from_sm("Gói"),
        Column::always("Trạng thái"),
    ];
    if can_manage {
        table_columns.push(Column::right("Thao tác"));
    }

    let build_rows = move || {
        let page_rows = page_rows.get();
        page_rows
            .into_iter()
            .map(|row| {
                let mut cells: Vec<ChildrenFn> = vec![
                    {
                        let row = row.clone();
                        Arc::new(move || {
                            view! {
                                <span class="block text-[13px] font-medium text-ink">{text(&row, "name")}</span>
                            }
                            .into_any()
                        }) as ChildrenFn
                    },
                    {
                        let row = row.clone();
                        Arc::new(move || {
                            view! {
                                <span class="block font-mono text-[12px] text-ink-soft">{text(&row, "slug")}</span>
                            }
                            .into_any()
                        }) as ChildrenFn
                    },
                    {
                        let row = row.clone();
                        Arc::new(move || {
                            view! {
                                <span class="block font-mono text-[11px] text-ink-faint">
                                    {text(&row, "id")}
                                </span>
                            }
                            .into_any()
                        }) as ChildrenFn
                    },
                    {
                        let row = row.clone();
                        Arc::new(move || {
                            view! {
                                <span class="block text-[13px] text-ink-soft">{text(&row, "planName")}</span>
                            }
                            .into_any()
                        }) as ChildrenFn
                    },
                    {
                        let row = row.clone();
                        Arc::new(move || {
                            let status = text(&row, "status");
                            view! {
                                <StatusLabel tone=tenant_tone(&status)>{
                                    status_label(&status)
                                }</StatusLabel>
                            }
                            .into_any()
                        }) as ChildrenFn
                    },
                ];
                if can_manage {
                    cells.push(Arc::new(move || {
                        let row_for_ask = row.clone();
                        let row_for_delete = row.clone();
                        let status = text(&row, "status");
                        view! {
                            <span class="flex items-center justify-end gap-2 whitespace-nowrap">
                                {match status.as_str() {
                                    "ACTIVE" | "PENDING" => view! {
                                        <Button
                                            size=ButtonSize::Sm
                                            variant=ButtonVariant::Secondary
                                            on_click=Callback::new(move |_: ()| ask_suspend.run(row_for_ask.clone()))
                                        >"Ngưng dùng"</Button>
                                    }
                                    .into_any(),
                                    "SUSPENDED" => view! {
                                        <span class="text-[11px] text-ink-faint">"Đang tạm ngưng"</span>
                                    }
                                    .into_any(),
                                    _ => view! {
                                        <span class="text-[11px] text-ink-faint">"Đã ngừng"</span>
                                    }
                                    .into_any(),
                                }}
                                <Button
                                    size=ButtonSize::Sm
                                    variant=ButtonVariant::Danger
                                    on_click=Callback::new(move |_: ()| ask_delete.run(row_for_delete.clone()))
                                >"Xoá"</Button>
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
                eyebrow="NỀN TẢNG · TENANT"
                title="Tenant"
                description="Danh sách khách hàng doanh nghiệp của nền tảng. Tạo mới ở trạng thái chờ duyệt."
                actions=view! {
                    {can_manage.then(|| view! {
                        <Button variant=ButtonVariant::Primary on_click=Callback::new(move |_| open_create(()))>
                            "Tạo tenant"
                        </Button>
                    })}
                }
                .into_any()
            />

            <TableToolbar>
                <div class="w-full min-w-[220px] max-w-[360px] flex-1">
                    <SearchInput
                        id="tenant-search"
                        value=query.get()
                        placeholder="Mã, tên, slug…"
                        on_input=Callback::new(move |value: String| {
                            set_query.set(value);
                            set_page.set(1);
                        })
                        aria_label="Tìm kiếm tenant"
                    />
                </div>
                <ui::SegmentedFilter
                    options=status_choices
                    value=Signal::derive(move || status_filter.get())
                    on_change=Callback::new(move |value: String| {
                        set_status_filter.set(value);
                        set_page.set(1);
                    })
                />
                <span class="ml-auto tabular-nums text-[11px] text-ink-faint">
                    {move || format!("{} tenant", total.get())}
                </span>
            </TableToolbar>

            {move || notice.get().map(|message| view! {
                <div class="mt-3">
                    <PartialBanner tone=StatusTone::Success>
                        <span class="flex-1">{message}</span>
                        <button
                            type="button"
                            class="text-ink-faint hover:text-ink"
                            aria-label="Đóng thông báo"
                            on:click=move |_| set_notice.set(None)
                        >"×"</button>
                    </PartialBanner>
                </div>
            })}

            {move || action_error.get().map(|message| view! {
                <div class="mt-3">
                    <PartialBanner tone=StatusTone::Danger>
                        <span class="flex-1">{message}</span>
                        <button
                            type="button"
                            class="text-ink-faint hover:text-ink"
                            aria-label="Đóng lỗi"
                            on:click=move |_| set_action_error.set(None)
                        >"×"</button>
                    </PartialBanner>
                </div>
            })}

            <div class="mt-2">
                {move || {
                    if loading.get() {
                        return view! { <LoadingRows columns=table_columns.len() rows=5 /> }.into_any();
                    }
                    if let Some(message) = error.get() {
                        return view! {
                            <ErrorState message=message on_retry=Callback::new(move |_| reload()) />
                        }
                        .into_any();
                    }
                    if visible.get().is_empty() {
                        return view! {
                            <EmptyState
                                title="Chưa có tenant"
                                description="Tạo tenant đầu tiên để bắt đầu."
                                action=view! {
                                    {can_manage.then(|| view! {
                                        <Button variant=ButtonVariant::Secondary on_click=Callback::new(move |_| open_create(()))>
                                            "Tạo tenant"
                                        </Button>
                                    })}
                                }
                                .into_any()
                            />
                        }
                        .into_any();
                    }
                    view! { <DataTable columns=table_columns.clone() rows=build_rows() /> }.into_any()
                }}
            </div>

            {move || view! {
                <PaginationInfo
                    page=page.get()
                    per_page=20
                    total=total.get()
                    on_change=Callback::new(move |value: usize| set_page.set(value))
                />
            }}

            <Drawer
                open=Signal::derive(move || form_open.get())
                title="Tạo tenant"
                on_close=Callback::new(move |_| set_form_open.set(false))
            >
                <form
                    class="flex flex-col gap-3"
                    on:submit=move |event| {
                        event.prevent_default();
                        submit_create.run(());
                    }
                >
                    <Input
                        id="tenant-name"
                        label="Tên tenant"
                        value=form_value("name")
                        placeholder="An Phát Logistics"
                        disabled=saving.get()
                        on_input=Callback::new(move |value: String| update_form("name", value))
                    />
                    <Input
                        id="tenant-slug"
                        label="Slug"
                        value=form_value("slug")
                        placeholder="an_phat"
                        disabled=saving.get()
                        on_input=Callback::new(move |value: String| update_form("slug", value))
                    />
                    <Select
                        id="tenant-plan"
                        label="Gói"
                        value=form_value("planId")
                        options=plan_options()
                        disabled=saving.get()
                        on_change=Callback::new(move |value: String| update_form("planId", value))
                    />
                    <Input
                        id="tenant-max-users"
                        label="Người dùng tối đa"
                        type_="number"
                        value=form_value("maxUsers")
                        placeholder="10"
                        disabled=saving.get()
                        on_input=Callback::new(move |value: String| update_form("maxUsers", value))
                    />
                    {move || form_error.get().map(|message| view! {
                        <p role="alert" class="border-l-2 border-danger py-1 pl-3 text-[12px] text-danger">
                            {message}
                        </p>
                    })}
                    <div class="flex items-center justify-end gap-2 pt-1">
                        <Button
                            variant=ButtonVariant::Secondary
                            disabled=saving.get()
                            on_click=Callback::new(move |_| set_form_open.set(false))
                        >"Hủy"</Button>
                        <Button variant=ButtonVariant::Primary disabled=saving.get() on_click=submit_create>
                            {move || if saving.get() { "Đang tạo…" } else { "Tạo tenant" }}
                        </Button>
                    </div>
                </form>
            </Drawer>

            {move || {
                if suspend_id.get().is_none() {
                    return ().into_any();
                }
                let name = suspend_name.get();
                view! {
                    <ConfirmDialog
                        open=true
                        title="Ngưng dùng tenant"
                        message=format!(
                            "Tenant {name} sẽ chuyển sang trạng thái tạm ngưng. Tài khoản của tenant không thể đăng nhập cho tới khi kích hoạt lại."
                        )
                        confirm_label="Ngưng dùng"
                        tone=StatusTone::Danger
                        on_confirm=confirm_suspend
                        on_cancel=Callback::new(move |_| set_suspend_id.set(None))
                    />
                }
                .into_any()
            }}

            {move || delete_row.get().map(|row| {
                let name = text(&row, "name");
                let slug = text(&row, "slug");
                view! {
                    <ConfirmDialog
                        open=true
                        title="Xoá tenant"
                        message=format!(
                            "Tenant {name} ({slug}) sẽ bị xoá mềm và chuyển sang trạng thái ngừng hoạt động. Tài khoản thuộc tenant không đăng nhập được nữa. Tenant biến mất khỏi danh sách và không thể hoàn tác từ giao diện."
                        )
                        confirm_label=if deleting.get() { "Đang xoá…".to_string() } else { "Xoá tenant".to_string() }
                        tone=StatusTone::Danger
                        on_confirm=confirm_delete
                        on_cancel=Callback::new(move |_: ()| {
                            if !deleting.get_untracked() {
                                set_delete_row.set(None);
                            }
                        })
                    />
                }
            })}
        </section>
    }
}
