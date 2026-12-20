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

//! Geofence (`/geofences`) — app Điều phối.
//!
//! Backend (`tenant_finance.rs`):
//! - `GET /geofences` (`trips:read`) — mảng trần (không envelope).
//! - `POST /geofences` (`trips:dispatch`, app `tms`) — `name`, `polygonWkt`
//!   (WKT SRID 4326, vd `POLYGON((106.6 10.7, ...))`), `zoneType`; cả ba bắt
//!   buộc, WKT sai thì backend trả 400.
//! - `PATCH /geofences/{id}` (`trips:dispatch`, app `tms`) — `name?`,
//!   `zoneType?`, `isActive?` (giữ nguyên trường không gửi).
//! - `DELETE /geofences/{id}` (`trips:dispatch`, app `tms`) — xoá mềm.
//!
//! Trang gồm bảng 4 trạng thái, Drawer thêm/sửa (Drawer sửa prefill), xác nhận
//! xoá nhưng ẩn/hiện theo quyền `trips:dispatch`; sau mỗi lần ghi tải lại
//! danh sách. `/map` vẫn đọc `/geofences` riêng, không đổi.

use std::sync::Arc;

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use shared::api;
use shared::auth::{self, Portal};
use shared::format::format_datetime;
use ui::{
    Button, ButtonSize, ButtonVariant, Column, ConfirmDialog, DataTable, Drawer, EmptyState,
    ErrorState, Input, LoadingRows, PageBar, Panel, PartialBanner, Select, StatusChip, StatusTone,
    Textarea,
};

use crate::pages::util::{rows_of, text_of};

const ZONE_TYPES: &[(&str, &str)] = &[
    ("WAREHOUSE", "Kho"),
    ("DELIVERY_ZONE", "Vùng giao"),
    ("RESTRICTED", "Hạn chế"),
    ("SERVICE_AREA", "Vùng phục vụ"),
];

const POLYGON_EXAMPLE: &str =
    "POLYGON((106.60 10.70, 106.70 10.70, 106.70 10.80, 106.60 10.80, 106.60 10.70))";

fn zone_type_label(zone_type: &str) -> String {
    ZONE_TYPES
        .iter()
        .find(|(value, _)| *value == zone_type)
        .map(|(_, label)| (*label).to_string())
        .unwrap_or_else(|| shared::format::code_label(zone_type))
}

fn can_dispatch() -> bool {
    auth::current(Portal::Logistics).is_some_and(|s| s.allows("trips:dispatch"))
}

fn zone_options() -> Vec<(String, String)> {
    ZONE_TYPES
        .iter()
        .map(|(value, label)| ((*value).to_string(), (*label).to_string()))
        .collect()
}

#[component]
fn GeofenceDrawer(
    open: Signal<bool>,
    editing: Signal<Option<Value>>,
    title: String,
    on_close: Callback<()>,
    on_saved: Callback<String>,
) -> impl IntoView {
    let (name, set_name) = signal(String::new());
    let (zone_type, set_zone_type) = signal("WAREHOUSE".to_string());
    let (is_active, set_is_active) = signal(true);
    let (polygon, set_polygon) = signal(String::new());
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);

    // Mỗi lần mở Drawer, đặt lại form theo bản ghi đang sửa (hoặc form trống).
    Effect::new(move |_| {
        if !open.get() {
            return;
        }
        let Some(row) = editing.get() else {
            set_name.set(String::new());
            set_zone_type.set("WAREHOUSE".to_string());
            set_is_active.set(true);
            set_polygon.set(String::new());
            set_form_error.set(None);
            return;
        };
        set_name.set(text_of(&row, "name"));
        let zone = text_of(&row, "zoneType");
        set_zone_type.set(if zone.is_empty() {
            "WAREHOUSE".to_string()
        } else {
            zone
        });
        set_is_active.set(row.get("isActive").and_then(Value::as_bool).unwrap_or(true));
        set_polygon.set(String::new());
        set_form_error.set(None);
    });

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let name_value = name.get_untracked().trim().to_string();
        if name_value.is_empty() {
            set_form_error.set(Some("Tên geofence là bắt buộc.".to_string()));
            return;
        }
        let zone_value = zone_type.get_untracked().trim().to_string();
        if zone_value.is_empty() {
            set_form_error.set(Some("Chọn loại vùng.".to_string()));
            return;
        }
        let editing_now = editing.get_untracked();
        let active_now = is_active.get_untracked();
        let polygon_value = polygon.get_untracked().trim().to_string();
        if editing_now.is_none() && polygon_value.is_empty() {
            set_form_error.set(Some(
                "Polygon WKT là bắt buộc (vd POLYGON((...))).".to_string(),
            ));
            return;
        }
        set_saving.set(true);
        set_form_error.set(None);
        spawn_local(async move {
            let result = match editing_now {
                Some(row) => {
                    let id = text_of(&row, "id");
                    let body = json!({
                        "name": name_value,
                        "zoneType": zone_value,
                        "isActive": active_now,
                    });
                    let result =
                        api::patch(Portal::Logistics, &format!("/geofences/{id}"), &body).await;
                    (result, "Đã cập nhật geofence.".to_string())
                }
                None => {
                    let body = json!({
                        "name": name_value,
                        "polygonWkt": polygon_value,
                        "zoneType": zone_value,
                    });
                    let result = api::post(Portal::Logistics, "/geofences", &body).await;
                    (result, "Đã thêm geofence.".to_string())
                }
            };
            match result {
                (Ok(_), message) => {
                    set_polygon.set(String::new());
                    set_saving.set(false);
                    on_saved.run(message);
                }
                (Err(err), _) => {
                    set_form_error.set(Some(err.message()));
                    set_saving.set(false);
                }
            }
        });
    });

    let is_edit = move || editing.get().is_some();

    view! {
        <Drawer open=open title=title on_close=on_close>
            <form class="flex flex-col gap-3" on:submit=move |event| {
                event.prevent_default();
                submit.run(());
            }>
                <Input
                    id="geofence-name"
                    label="Tên vùng"
                    value=name.get()
                    placeholder="Vùng kho Tân Bình"
                    disabled=saving.get()
                    on_input=Callback::new(move |value| set_name.set(value))
                />
                <Select
                    id="geofence-zone"
                    label="Loại vùng"
                    value=zone_type.get()
                    options=zone_options()
                    disabled=saving.get()
                    on_change=Callback::new(move |value| set_zone_type.set(value))
                />
                {move || is_edit().then(|| view! {
                    <label class="flex items-center gap-2 text-[12px] text-ink-soft">
                        <input
                            type="checkbox"
                            class="h-4 w-4 rounded-[4px] border border-line-strong accent-accent"
                            prop:checked=move || is_active.get()
                            on:change=move |event| set_is_active.set(event_target_checked(&event))
                        />
                        "Đang bật"
                    </label>
                })}
                {move || (!is_edit()).then(|| view! {
                    <Textarea
                        id="geofence-polygon"
                        label="Polygon WKT (SRID 4326)"
                        value=polygon.get()
                        disabled=saving.get()
                        on_input=Callback::new(move |value| set_polygon.set(value))
                    />
                })}
                {move || (!is_edit()).then(|| view! {
                    <p class="text-[11px] text-ink-faint">
                        {format!("Ví dụ: {POLYGON_EXAMPLE}")}
                    </p>
                })}
                {move || form_error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}
                <div class="mt-2 flex items-center justify-end gap-2">
                    <Button variant=ButtonVariant::Secondary on_click=on_close>
                        "Huỷ"
                    </Button>
                    <Button variant=ButtonVariant::Primary button_type="submit" disabled=saving.get()>
                        {move || if saving.get() { "Đang lưu…" } else { "Lưu" }}
                    </Button>
                </div>
            </form>
        </Drawer>
    }
}

#[component]
pub fn Geofences() -> impl IntoView {
    let (rows, set_rows) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);
    let (notice, set_notice) = signal(None::<String>);
    let (action_error, set_action_error) = signal(None::<String>);
    let (form_open, set_form_open) = signal(false);
    let (editing, set_editing) = signal(None::<Value>);
    let is_edit_form = Signal::derive(move || editing.get().is_some());
    let (pending_delete, set_pending_delete) = signal(None::<Value>);
    let (deleting, set_deleting) = signal(false);

    let may_manage = can_dispatch();

    Effect::new(move |_| {
        let _ = reload.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Logistics, "/geofences").await {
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

    let open_create = Callback::new(move |_: ()| {
        set_editing.set(None);
        set_notice.set(None);
        set_action_error.set(None);
        set_form_open.set(true);
    });

    let open_edit = Callback::new(move |row: Value| {
        set_editing.set(Some(row));
        set_notice.set(None);
        set_action_error.set(None);
        set_form_open.set(true);
    });

    let confirm_delete = Callback::new(move |_: ()| {
        if deleting.get_untracked() {
            return;
        }
        let Some(row) = pending_delete.get_untracked() else {
            return;
        };
        let id = text_of(&row, "id");
        if id.is_empty() {
            set_pending_delete.set(None);
            set_action_error.set(Some("Bản ghi thiếu id.".to_string()));
            return;
        }
        set_deleting.set(true);
        set_action_error.set(None);
        spawn_local(async move {
            match api::del(Portal::Logistics, &format!("/geofences/{id}")).await {
                Ok(_) => {
                    set_pending_delete.set(None);
                    set_notice.set(Some("Đã xoá geofence.".to_string()));
                    set_reload.update(|value| *value += 1);
                }
                Err(err) => {
                    set_pending_delete.set(None);
                    set_action_error.set(Some(err.message()));
                }
            }
            set_deleting.set(false);
        });
    });

    let build_rows = move || {
        rows.get()
            .into_iter()
            .map(|row| {
                let name_value = text_of(&row, "name");
                let zone_type = text_of(&row, "zoneType");
                let active = row
                    .get("isActive")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let created = format_datetime(&text_of(&row, "createdAt"));
                let mut cells: Vec<ChildrenFn> = vec![
                    Arc::new(move || {
                        view! {
                            <span class="text-[13px] font-medium text-ink">{name_value.clone()}</span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="text-[12px] text-ink-soft">{zone_type_label(&zone_type)}</span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        let (tone, label) = if active {
                            (StatusTone::Success, "Đang bật")
                        } else {
                            (StatusTone::Neutral, "Tắt")
                        };
                        view! { <StatusChip tone=tone>{label}</StatusChip> }.into_any()
                    }) as ChildrenFn,
                    Arc::new(move || {
                        view! {
                            <span class="block text-[12px] tabular-nums text-ink-soft">{created.clone()}</span>
                        }
                        .into_any()
                    }) as ChildrenFn,
                ];

                if may_manage {
                    let row_edit = row.clone();
                    let row_delete = row.clone();
                    let edit_cb = Callback::new(move |_: ()| open_edit.run(row_edit.clone()));
                    let delete_cb = Callback::new(move |_: ()| {
                        set_notice.set(None);
                        set_action_error.set(None);
                        set_pending_delete.set(Some(row_delete.clone()));
                    });
                    cells.push(Arc::new(move || {
                        view! {
                            <span class="flex items-center justify-end gap-1.5 whitespace-nowrap">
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
                eyebrow="01 · ĐỘI XE · VÙNG"
                title="Geofence"
                description="Vùng địa lý bắn cảnh báo khi xe vào hoặc ra."
                actions=view! {
                    {may_manage.then(|| view! {
                        <Button
                            variant=ButtonVariant::Primary
                            on_click=Callback::new(move |_: ()| open_create.run(()))
                        >
                            "Thêm geofence"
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

                <Panel index="01" label="DANH SÁCH" title="Vùng geofence">
                    {move || {
                        if loading.get() {
                            return view! { <LoadingRows columns=4 rows=5 /> }.into_any();
                        }
                        if let Some(message) = error.get() {
                            return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                        }
                        if rows.get().is_empty() {
                            return view! {
                                <EmptyState
                                    title="Chưa có geofence"
                                    description="Thêm vùng geofence để theo dõi xe vào/ra khu vực."
                                />
                            }
                            .into_any();
                        }
                        let mut columns = vec![
                            Column::identity("Tên"),
                            Column::always("Loại"),
                            Column::from_sm("Trạng thái"),
                            Column::from_xl("Tạo lúc"),
                        ];
                        if may_manage {
                            columns.push(Column::right("Thao tác"));
                        }
                        view! { <DataTable columns=columns rows=build_rows() /> }.into_any()
                    }}
                </Panel>
            </div>

            <GeofenceDrawer
                open=Signal::derive(move || form_open.get())
                editing=Signal::derive(move || editing.get())
                title=if is_edit_form.get() {
                    "Sửa geofence".to_string()
                } else {
                    "Thêm geofence".to_string()
                }
                on_close=Callback::new(move |_: ()| set_form_open.set(false))
                on_saved=Callback::new(move |message: String| {
                    set_form_open.set(false);
                    set_notice.set(Some(message));
                    set_reload.update(|value| *value += 1);
                })
            />

            {move || pending_delete.get().map(|row| {
                let label = {
                    let name = text_of(&row, "name");
                    if name.is_empty() { text_of(&row, "id") } else { name }
                };
                view! {
                    <ConfirmDialog
                        open=true
                        title="Xoá geofence"
                        message=format!("Xoá vùng geofence {label}? Vùng sẽ không còn bắn cảnh báo.")
                        confirm_label=if deleting.get() { "Đang xoá…".to_string() } else { "Xoá".to_string() }
                        on_confirm=confirm_delete
                        on_cancel=Callback::new(move |_: ()| {
                            if !deleting.get_untracked() {
                                set_pending_delete.set(None);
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
    fn zone_type_labels_fall_back_to_code_label() {
        assert_eq!(zone_type_label("WAREHOUSE"), "Kho");
        assert_eq!(zone_type_label("RESTRICTED"), "Hạn chế");
        assert_eq!(zone_type_label("SERVICE_AREA"), "Vùng phục vụ");
        assert!(!zone_type_label("CUSTOM_ZONE").is_empty());
    }

    #[test]
    fn polygon_example_is_wkt() {
        assert!(POLYGON_EXAMPLE.starts_with("POLYGON(("));
        assert!(POLYGON_EXAMPLE.ends_with("))"));
    }
}
