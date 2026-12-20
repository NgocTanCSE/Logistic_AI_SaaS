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

//! Audit log nền tảng (`/audit-logs`, Super Admin) — chế độ ĐỌC.
//!
//! Backend `tenant_admin.rs`:
//! - `GET /admin/audit-logs?action=&actor_email=&page=&limit=` — đòi
//!   `audit-logs:read` (`require_admin_or`); trả `{ data: [AuditRow], meta:
//!   { total, page, limit, totalPages } }`. Handler lọc theo `action` (khớp
//!   chính xác) và `actor_email` (ILIKE — **snake_case**, `ListQuery` không có
//!   `rename_all`, nên gửi đúng tên tham số `actor_email`), sắp mới nhất trước.
//! - `GET /admin/audit-logs/actions` — cùng quyền; trả **mảng chuỗi** hành
//!   động phân biệt đang có.
//!
//! Trang có Select hành động (nạp từ `/admin/audit-logs/actions`), ô lọc theo
//! email người thực hiện, nút lọc/xoá lọc, phân trang phía máy chủ và đủ 4
//! trạng thái loading/rỗng/lỗi/có dữ liệu.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;
use std::sync::Arc;

use shared::api;
use shared::auth::Portal;
use shared::format::format_datetime;
use ui::{
    Button, ButtonSize, ButtonVariant, Column, DataTable, EmptyState, ErrorState, Input,
    LoadingRows, PageBar, PaginationInfo, Panel, PartialBanner, Select, StatusTone,
};

const PER_PAGE: usize = 20;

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

fn int_of(value: &Value, key: &str) -> i64 {
    value.get(key).and_then(Value::as_i64).unwrap_or(0)
}

/// Danh sách hành động từ `GET /admin/audit-logs/actions` (mảng chuỗi; chấp
/// nhận cả envelope `{ data: [...] }`).
fn action_list(value: &Value) -> Vec<String> {
    let items = value
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| value.as_array());
    items
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Ghép query string cho `GET /admin/audit-logs`. Bỏ tham số rỗng để BE nhận
/// mặc định `page=1`, `limit=20`. Tên tham số đúng `ListQuery` của
/// `tenant_admin.rs`: `action`, `actor_email` (snake_case — xem doc đầu file).
fn audit_query(action: &str, actor_email: &str, page: usize) -> String {
    let mut parts: Vec<String> = vec![format!("page={}", page.max(1)), format!("limit={PER_PAGE}")];
    if !action.is_empty() {
        parts.push(format!("action={}", encode_query_value(action)));
    }
    if !actor_email.trim().is_empty() {
        parts.push(format!(
            "actor_email={}",
            encode_query_value(actor_email.trim())
        ));
    }
    format!("/admin/audit-logs?{}", parts.join("&"))
}

/// Mã hoá tối thiểu cho một giá trị query: giữ chữ/số và `-_.~`, còn lại `%XX`.
fn encode_query_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push_str(&format!("{byte:02X}"));
        }
    }
    out
}

fn can_read_audit_logs() -> bool {
    shared::auth::current(Portal::Admin).is_some_and(|session| session.allows("audit-logs:read"))
}

#[component]
pub fn AuditLogsPage() -> impl IntoView {
    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (total, set_total) = signal(0_usize);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);
    let (actions, set_actions) = signal(Vec::<String>::new());
    let (action, set_action) = signal(String::new());
    let (actor_input, set_actor_input) = signal(String::new());
    let (actor_applied, set_actor_applied) = signal(String::new());
    let (page, set_page) = signal(1_usize);

    // Danh sách hành động cho bộ lọc; lỗi ở đây không chặn bảng (bộ lọc vẫn
    // dùng được với "Tất cả hành động").
    Effect::new(move |_| {
        spawn_local(async move {
            if let Ok(value) = api::get(Portal::Admin, "/admin/audit-logs/actions").await {
                set_actions.set(action_list(&value));
            }
        });
    });

    Effect::new(move |_| {
        let _ = reload.get();
        let action_now = action.get();
        let actor_now = actor_applied.get();
        let page_now = page.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            let path = audit_query(&action_now, &actor_now, page_now);
            match api::get(Portal::Admin, &path).await {
                Ok(value) => {
                    let meta = value.get("meta").cloned().unwrap_or(Value::Null);
                    let fetched_total = int_of(&meta, "total").max(0) as usize;
                    set_rows.set(rows_of(&value));
                    set_total.set(fetched_total);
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

    let apply_actor = Callback::new(move |_: ()| {
        set_actor_applied.set(actor_input.get_untracked().trim().to_string());
        set_page.set(1);
        set_reload.update(|value| *value += 1);
    });

    let clear_filters = Callback::new(move |_: ()| {
        set_action.set(String::new());
        set_actor_input.set(String::new());
        set_actor_applied.set(String::new());
        set_page.set(1);
        set_reload.update(|value| *value += 1);
    });

    let action_options = move || {
        let mut options: Vec<(String, String)> =
            vec![(String::new(), "Tất cả hành động".to_string())];
        for code in actions.get() {
            if !options.iter().any(|(value, _)| value == &code) {
                let label = shared::format::code_label(&code);
                options.push((code.clone(), format!("{code} · {label}")));
            }
        }
        if let Some(selected) = Some(action.get()).filter(|value| !value.is_empty()) {
            if !options.iter().any(|(value, _)| value == &selected) {
                options.push((selected.clone(), selected));
            }
        }
        options
    };

    let has_filter = move || !action.get().is_empty() || !actor_applied.get().is_empty();

    let build_rows = move || {
        rows.get()
            .into_iter()
            .map(|row| {
                let action_text = text_of(&row, "action");
                let resource_type = text_of(&row, "resourceType");
                let resource_id = text_of(&row, "resourceId");
                let actor = text_of(&row, "actorEmail");
                let tenant = text_of(&row, "tenantId");
                let ip = text_of(&row, "ipAddress");
                let created = text_of(&row, "createdAt");
                let created = if created.is_empty() {
                    "—".to_string()
                } else {
                    format_datetime(&created)
                };
                let resource_label = match (resource_type.is_empty(), resource_id.is_empty()) {
                    (true, true) => "—".to_string(),
                    (false, true) => resource_type.clone(),
                    (true, false) => resource_id.clone(),
                    (false, false) => format!("{resource_type} · {resource_id}"),
                };
                vec![
                    Arc::new(move || {
                        view! {
                            <span class="flex flex-col gap-0.5">
                                <span class="font-mono text-[12px] font-semibold text-ink">
                                    {if action_text.is_empty() { "—".to_string() } else { action_text.clone() }}
                                </span>
                                <span class="text-[11px] text-ink-faint">
                                    {shared::format::code_label(&action_text)}
                                </span>
                            </span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="block text-[12px] text-ink-soft">{resource_label.clone()}</span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="block text-[12px] text-ink-soft">
                                {if actor.is_empty() { "—".to_string() } else { actor.clone() }}
                            </span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="block font-mono text-[11px] text-ink-faint">
                                {if tenant.is_empty() { "Nền tảng".to_string() } else { tenant.clone() }}
                            </span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="block font-mono text-[11px] text-ink-faint">
                                {if ip.is_empty() { "—".to_string() } else { ip.clone() }}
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
                ]
            })
            .collect::<Vec<_>>()
    };

    view! {
        <section class="py-2">
            <PageBar
                eyebrow="NỀN TẢNG · NHẬT KÝ"
                title="Nhật ký kiểm toán"
                description="Thao tác của quản trị viên trên toàn nền tảng, lọc theo hành động và người thực hiện."
            />

            {move || (!can_read_audit_logs()).then(|| view! {
                <div class="mt-4 w-full">
                    <PartialBanner tone=StatusTone::Warning>
                        "Tài khoản đang đăng nhập không có quyền xem nhật ký kiểm toán (audit-logs:read)."
                    </PartialBanner>
                </div>
            })}

            <div class="mt-4 w-full space-y-4">
                <Panel index="01" label="BỘ LỌC" title="Lọc nhật ký">
                    <div class="grid gap-3 sm:grid-cols-[minmax(0,260px)_minmax(0,1fr)_auto] sm:items-end">
                        <Select
                            id="audit-action"
                            label="Hành động"
                            value=action.get()
                            options=action_options()
                            disabled=loading.get()
                            on_change=Callback::new(move |value: String| {
                                set_action.set(value);
                                set_page.set(1);
                            })
                        />
                        <Input
                            id="audit-actor"
                            label="Email người thực hiện"
                            value=actor_input.get()
                            placeholder="admin@smartlogi.vn"
                            disabled=loading.get()
                            on_input=Callback::new(move |value: String| set_actor_input.set(value))
                        />
                        <div class="flex flex-wrap items-center gap-2 sm:pb-0.5">
                            <Button
                                size=ButtonSize::Sm
                                variant=ButtonVariant::Primary
                                disabled=loading.get()
                                on_click=apply_actor
                            >
                                "Lọc"
                            </Button>
                            {has_filter().then(|| view! {
                                <Button
                                    size=ButtonSize::Sm
                                    variant=ButtonVariant::Secondary
                                    disabled=loading.get()
                                    on_click=clear_filters
                                >
                                    "Xoá lọc"
                                </Button>
                            })}
                        </div>
                    </div>
                </Panel>

                <Panel index="02" label="NHẬT KÝ" title="Thao tác gần đây">
                    {move || {
                        if loading.get() {
                            return view! { <LoadingRows columns=6 rows=5 /> }.into_any();
                        }
                        if let Some(message) = error.get() {
                            return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                        }
                        if rows.get().is_empty() {
                            let filtered = has_filter();
                            return view! {
                                <EmptyState
                                    title=if filtered { "Không có nhật ký khớp bộ lọc" } else { "Chưa có nhật ký" }
                                    description=if filtered {
                                        "Chọn hành động khác hoặc xoá lọc để xem toàn bộ."
                                    } else {
                                        "Thao tác ghi trên nền tảng sẽ được ghi nhật ký tự động."
                                    }
                                />
                            }
                            .into_any();
                        }
                        view! {
                            <DataTable
                                columns=vec![
                                    Column::identity("Hành động"),
                                    Column::from_sm("Đối tượng"),
                                    Column::always("Người thực hiện"),
                                    Column::from_lg("Tenant"),
                                    Column::from_xl("IP"),
                                    Column::from_lg("Lúc"),
                                ]
                                rows=build_rows()
                            />
                        }
                        .into_any()
                    }}
                    {move || {
                        if loading.get() || error.get().is_some() || total.get() == 0 {
                            return ().into_any();
                        }
                        view! {
                            <PaginationInfo
                                page=page.get()
                                per_page=PER_PAGE
                                total=total.get()
                                on_change=Callback::new(move |value: usize| set_page.set(value.max(1)))
                            />
                        }
                        .into_any()
                    }}
                </Panel>

                {move || has_filter().then(|| view! {
                    <PartialBanner tone=StatusTone::Info>
                        <span class="flex-1">
                            {move || {
                                let mut parts: Vec<String> = Vec::new();
                                if !action.get().is_empty() {
                                    parts.push(format!("hành động {}", action.get()));
                                }
                                if !actor_applied.get().is_empty() {
                                    parts.push(format!("email chứa {}", actor_applied.get()));
                                }
                                format!("Đang lọc theo {}.", parts.join(", "))
                            }}
                        </span>
                    </PartialBanner>
                })}
            </div>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn action_list_handles_bare_array_and_envelope() {
        let bare = json!(["TENANT_CREATED", "PLAN_UPDATED"]);
        assert_eq!(
            action_list(&bare),
            vec!["TENANT_CREATED".to_string(), "PLAN_UPDATED".to_string()]
        );
        let envelope = json!({ "data": ["A", "", " B "] });
        assert_eq!(
            action_list(&envelope),
            vec!["A".to_string(), "B".to_string()]
        );
        assert!(action_list(&json!({})).is_empty());
    }

    /// Backend `tenant_admin.rs::ListQuery` đọc `actor_email` (snake_case, không
    /// có `rename_all = camelCase`) — gửi `actorEmail` sẽ bị bỏ qua im lặng và
    /// lọc sai. Test chặn hồi quy.
    #[test]
    fn audit_query_uses_backend_param_names_and_encodes_actor() {
        assert_eq!(audit_query("", "", 1), "/admin/audit-logs?page=1&limit=20");
        assert_eq!(
            audit_query("TENANT_CREATED", "admin@smartlogi.vn", 2),
            "/admin/audit-logs?page=2&limit=20&action=TENANT_CREATED&actor_email=admin%40smartlogi.vn"
        );
        assert!(audit_query("", "a@b.vn", 1).contains("actor_email="));
        assert!(!audit_query("", "a@b.vn", 1).contains("actorEmail="));
    }

    #[test]
    fn rows_of_accepts_envelope_and_bare_array() {
        let envelope = json!({ "data": [{ "id": "a" }], "meta": { "total": 1 } });
        assert_eq!(rows_of(&envelope).len(), 1);
        assert_eq!(rows_of(&json!([{ "id": "a" }])).len(), 1);
        assert!(rows_of(&json!({})).is_empty());
    }
}
