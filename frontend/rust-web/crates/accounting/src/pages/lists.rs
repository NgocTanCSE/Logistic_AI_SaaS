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
use serde_json::Value;
use std::sync::Arc;

use shared::api::{self, ApiError};
use shared::auth::Portal;
use shared::format::{format_currency, format_number, format_percent};
use shell::{Cell, ColumnDef, ResourcePage};
use ui::{
    Column, DataTable, DefinitionList, ErrorState, Input, LoadingRows, PageBar, Panel, Select,
    StatusChip, StatusTone,
};

fn spec(
    path: &str,
) -> (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    Vec<ColumnDef>,
) {
    match path {
        "/payouts" => (
            "KẾ TOÁN · CHI PHÍ",
            "Chi phí chuyến",
            "Nhiên liệu, bảo trì và phạt chờ quyết định.",
            "/logistics/finance/expenses",
            vec![
                ColumnDef::new("Tài xế", Cell::Text("driver.user.fullName")),
                ColumnDef::new("Loại", Cell::Code("category")),
                ColumnDef::new("Số tiền", Cell::Currency("amount")),
                ColumnDef::new("Trạng thái", Cell::Mono("status")).compact(),
                ColumnDef::new("Lúc", Cell::DateTime("createdAt")).compact(),
            ],
        ),
        "/invoices" => (
            "KẾ TOÁN · HOÁ ĐƠN",
            "Hoá đơn tenant",
            "Hoá đơn và công nợ của doanh nghiệp.",
            "/tenant/billing/invoices",
            vec![
                ColumnDef::new("Hoá đơn", Cell::Mono("invoiceNumber")),
                ColumnDef::new("Khách", Cell::Text("clientName")).compact(),
                ColumnDef::new("Tổng", Cell::Currency("amount")),
                ColumnDef::new("Phát hành", Cell::DateTime("issuedAt")).compact(),
                ColumnDef::new("Trạng thái", Cell::Mono("status")),
            ],
        ),
        _ => (
            "KẾ TOÁN · BÁO CÁO",
            "Báo cáo tài chính",
            "Doanh thu, chi phí và công nợ theo kỳ.",
            "/tenant/reports/summary",
            vec![
                ColumnDef::new("Kỳ", Cell::Text("period")),
                ColumnDef::new("Doanh thu", Cell::Currency("revenue")),
                ColumnDef::new("Chi phí", Cell::Currency("cost")),
                ColumnDef::new("Lợi nhuận", Cell::Currency("profit")),
            ],
        ),
    }
}

fn error_text(err: ApiError) -> String {
    err.message()
}

fn number_of(value: &Value, key: &str) -> f64 {
    value.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

fn int_of(value: &Value, key: &str) -> i64 {
    value.get(key).and_then(Value::as_i64).unwrap_or(0)
}

fn text_of(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Kỳ hiện tại `YYYY-MM` suy từ đồng hồ máy (`js_sys` không có trong
/// dependencies, nên đọc từ `GET /tenant/reports/summary`; rỗng thì BE tự lấy
/// tháng hiện tại khi bỏ trống `period`).
fn normalize_period(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() == 7 && trimmed.as_bytes()[4] == b'-' {
        trimmed.to_string()
    } else {
        String::new()
    }
}

/// `/reports` trả **một object tổng hợp** (`period`, `revenue`, `cost`,
/// `profit`, `orders{...}`, `codPending`, ...), không phải danh sách. Render nó
/// bằng bảng sẽ luôn ra "0 bản ghi" dù số liệu có thật.
#[component]
fn ReportSummary() -> impl IntoView {
    let (value, set_value) = signal(None::<Value>);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);

    Effect::new(move |_| {
        let _ = reload.get();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Accounting, "/tenant/reports/summary").await {
                Ok(payload) => {
                    set_value.set(Some(payload));
                    set_error.set(None);
                }
                Err(err) => {
                    set_error.set(Some(error_text(err)));
                    set_value.set(None);
                }
            }
            set_loading.set(false);
        });
    });

    let number = |payload: &Value, key: &str| number_of(payload, key);

    view! {
        <div class="mt-4 max-w-2xl">
            <Panel title="Kỳ hiện tại" label="TỔNG HỢP" index="01">
                {move || {
                    if loading.get() {
                        return view! { <LoadingRows columns=2 rows=5 /> }.into_any();
                    }
                    if let Some(message) = error.get() {
                        let retry = Callback::new(move |_: ()| set_reload.update(|v| *v += 1));
                        return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                    }
                    let Some(payload) = value.get() else {
                        return view! {
                            <p class="py-3 text-[12px] text-ink-soft">"Chưa có số liệu kỳ này."</p>
                        }
                        .into_any();
                    };

                    let period = payload
                        .get("period")
                        .and_then(Value::as_str)
                        .unwrap_or("—")
                        .to_string();
                    let orders = payload.get("orders").cloned().unwrap_or(Value::Null);
                    let items = vec![
                        ("Kỳ".to_string(), period),
                        ("Doanh thu".to_string(), format_currency(number(&payload, "revenue"))),
                        ("Chi phí".to_string(), format_currency(number(&payload, "cost"))),
                        (
                            "Lợi nhuận".to_string(),
                            format_currency(number(&payload, "profit")),
                        ),
                        (
                            "Tổng đơn".to_string(),
                            number(&orders, "total").to_string(),
                        ),
                        (
                            "Đã giao".to_string(),
                            number(&orders, "delivered").to_string(),
                        ),
                        (
                            "Giao trễ".to_string(),
                            number(&orders, "late").to_string(),
                        ),
                        (
                            "COD chờ đối soát".to_string(),
                            format_currency(number(&payload, "codPending")),
                        ),
                    ];
                    view! { <DefinitionList items=items /> }.into_any()
                }}
            </Panel>
        </div>
    }
}

// ---------------------------------------------------------------------------
// Báo cáo vận hành theo kỳ: /tenant/reports/on-time|costs|fleet
// ---------------------------------------------------------------------------

/// `GET /tenant/reports/on-time` — `{ period, groupBy, groups:[{id,name,onTime,
/// late,total,rate}] }`. `groupBy` nhận `driver`/`vehicle` (còn lại là
/// `warehouse`, gộp thành một nhóm "Tất cả kho").
#[component]
fn OnTimeReport(period: String) -> impl IntoView {
    let (value, set_value) = signal(None::<Value>);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);
    let (group_by, set_group_by) = signal("vehicle".to_string());

    Effect::new(move |_| {
        let _ = reload.get();
        let group = group_by.get();
        let period_value = period.clone();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            let mut path = format!("/tenant/reports/on-time?groupBy={group}");
            let normalized = normalize_period(&period_value);
            if !normalized.is_empty() {
                path.push_str(&format!("&period={normalized}"));
            }
            match api::get(Portal::Accounting, &path).await {
                Ok(payload) => {
                    set_value.set(Some(payload));
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(error_text(err)));
                    set_value.set(None);
                    set_loading.set(false);
                }
            }
        });
    });

    let retry = Callback::new(move |_: ()| set_reload.update(|v| *v += 1));
    let group_options = vec![
        ("vehicle".to_string(), "Theo xe".to_string()),
        ("driver".to_string(), "Theo tài xế".to_string()),
        ("warehouse".to_string(), "Tất cả kho".to_string()),
    ];

    view! {
        <Panel
            index="02"
            label="ĐÚNG GIỜ"
            title="Tỉ lệ giao đúng hẹn"
            action=view! {
                <Select
                    id="report-on-time-group"
                    label="Nhóm theo"
                    value=group_by.get()
                    options=group_options
                    on_change=Callback::new(move |value| set_group_by.set(value))
                />
            }.into_any()
        >
            {move || {
                if loading.get() {
                    return view! { <LoadingRows columns=4 rows=4 /> }.into_any();
                }
                if let Some(message) = error.get() {
                    return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                }
                let Some(payload) = value.get() else {
                    return view! {
                        <p class="py-3 text-[12px] text-ink-soft">"Chưa có số liệu kỳ này."</p>
                    }
                    .into_any();
                };
                let groups = payload
                    .get("groups")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                if groups.is_empty() {
                    return view! {
                        <p class="py-3 text-[12px] text-ink-soft">
                            "Chưa có đơn giao trong kỳ này."
                        </p>
                    }
                    .into_any();
                }
                let rows = groups
                    .into_iter()
                    .map(|row| {
                        let name = text_of(&row, "name");
                        let on_time = int_of(&row, "onTime");
                        let late = int_of(&row, "late");
                        let total = int_of(&row, "total");
                        let rate = number_of(&row, "rate");
                        let tone = if rate >= 95.0 {
                            StatusTone::Success
                        } else if rate >= 80.0 {
                            StatusTone::Warning
                        } else {
                            StatusTone::Danger
                        };
                        vec![
                            Arc::new(move || {
                                view! { <span class="text-[12px] font-medium text-ink">{name.clone()}</span> }.into_any()
                            }) as ChildrenFn,
                            Arc::new(move || {
                                view! { <span class="tabular-nums text-[12px] text-ink-soft">{format_number(on_time as f64)}</span> }.into_any()
                            }) as ChildrenFn,
                            Arc::new(move || {
                                view! { <span class="tabular-nums text-[12px] text-ink-soft">{format_number(late as f64)}</span> }.into_any()
                            }) as ChildrenFn,
                            Arc::new(move || {
                                view! { <span class="tabular-nums text-[12px] text-ink-soft">{format_number(total as f64)}</span> }.into_any()
                            }) as ChildrenFn,
                            Arc::new(move || {
                                view! {
                                    <StatusChip tone=tone>{format_percent(rate)}</StatusChip>
                                }.into_any()
                            }) as ChildrenFn,
                        ]
                    })
                    .collect::<Vec<_>>();
                let columns = vec![
                    Column::identity("Nhóm"),
                    Column::num("Đúng hẹn"),
                    Column::num("Trễ"),
                    Column::num("Tổng"),
                    Column::right("Tỉ lệ"),
                ];
                view! { <DataTable columns=columns rows=rows /> }.into_any()
            }}
        </Panel>
    }
}

/// `GET /tenant/reports/costs` — `{ period, total, byCategory:[{category,amount}] }`.
#[component]
fn CostsReport(period: String) -> impl IntoView {
    let (value, set_value) = signal(None::<Value>);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);

    Effect::new(move |_| {
        let _ = reload.get();
        let period_value = period.clone();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            let normalized = normalize_period(&period_value);
            let path = if normalized.is_empty() {
                "/tenant/reports/costs".to_string()
            } else {
                format!("/tenant/reports/costs?period={normalized}")
            };
            match api::get(Portal::Accounting, &path).await {
                Ok(payload) => {
                    set_value.set(Some(payload));
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(error_text(err)));
                    set_value.set(None);
                    set_loading.set(false);
                }
            }
        });
    });

    let retry = Callback::new(move |_: ()| set_reload.update(|v| *v += 1));
    let category_label = |category: &str| -> String {
        match category {
            "FUEL" => "Nhiên liệu".to_string(),
            "TOLL" => "Cầu đường".to_string(),
            "PARKING" => "Đỗ xe".to_string(),
            "MAINTENANCE" => "Bảo trì".to_string(),
            "ALLOWANCE" => "Phụ cấp".to_string(),
            "OTHER" => "Khác".to_string(),
            other => other.to_string(),
        }
    };

    view! {
        <Panel index="03" label="CHI PHÍ" title="Chi phí theo danh mục">
            {move || {
                if loading.get() {
                    return view! { <LoadingRows columns=2 rows=4 /> }.into_any();
                }
                if let Some(message) = error.get() {
                    return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                }
                let Some(payload) = value.get() else {
                    return view! {
                        <p class="py-3 text-[12px] text-ink-soft">"Chưa có số liệu kỳ này."</p>
                    }
                    .into_any();
                };
                let total = number_of(&payload, "total");
                let categories = payload
                    .get("byCategory")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let items = std::iter::once(("Tổng chi phí".to_string(), format_currency(total)))
                    .chain(categories.into_iter().map(|row| {
                        let category = text_of(&row, "category");
                        (
                            category_label(&category),
                            format_currency(number_of(&row, "amount")),
                        )
                    }))
                    .collect::<Vec<_>>();
                view! { <DefinitionList items=items /> }.into_any()
            }}
        </Panel>
    }
}

/// `GET /tenant/reports/fleet` — `{ period, byVehicle:[{id,plate,type,trips,
/// distanceKm,fuelCost,maintenanceCost,revenue,utilizableDays,downtimeDays,
/// rate}] }`.
#[component]
fn FleetReport(period: String) -> impl IntoView {
    let (value, set_value) = signal(None::<Value>);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (reload, set_reload) = signal(0_u32);

    Effect::new(move |_| {
        let _ = reload.get();
        let period_value = period.clone();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            let normalized = normalize_period(&period_value);
            let path = if normalized.is_empty() {
                "/tenant/reports/fleet".to_string()
            } else {
                format!("/tenant/reports/fleet?period={normalized}")
            };
            match api::get(Portal::Accounting, &path).await {
                Ok(payload) => {
                    set_value.set(Some(payload));
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(error_text(err)));
                    set_value.set(None);
                    set_loading.set(false);
                }
            }
        });
    });

    let retry = Callback::new(move |_: ()| set_reload.update(|v| *v += 1));

    view! {
        <Panel index="04" label="ĐỘI XE" title="Hiệu suất theo phương tiện">
            {move || {
                if loading.get() {
                    return view! { <LoadingRows columns=6 rows=4 /> }.into_any();
                }
                if let Some(message) = error.get() {
                    return view! { <ErrorState message=message on_retry=retry /> }.into_any();
                }
                let Some(payload) = value.get() else {
                    return view! {
                        <p class="py-3 text-[12px] text-ink-soft">"Chưa có số liệu kỳ này."</p>
                    }
                    .into_any();
                };
                let vehicles = payload
                    .get("byVehicle")
                    .or_else(|| payload.get("data"))
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                if vehicles.is_empty() {
                    return view! {
                        <p class="py-3 text-[12px] text-ink-soft">
                            "Chưa có phương tiện nào trong đội xe."
                        </p>
                    }
                    .into_any();
                }
                let rows = vehicles
                    .into_iter()
                    .map(|row| {
                        let plate = text_of(&row, "plate");
                        let kind = text_of(&row, "type");
                        let trips = int_of(&row, "trips");
                        // Bản ghi cũ có thể chỉ có `tripCode` thay cho biển số;
                        // chỉ đọc các field của shape và hiện "—" khi thiếu.
                        let plate_label = if plate.is_empty() {
                            let fallback = text_of(&row, "tripCode");
                            if fallback.is_empty() {
                                "—".to_string()
                            } else {
                                fallback
                            }
                        } else {
                            plate
                        };
                        let distance = number_of(&row, "distanceKm");
                        let revenue = number_of(&row, "revenue");
                        let rate = number_of(&row, "rate");
                        vec![
                            Arc::new(move || {
                                view! {
                                    <span class="flex flex-col">
                                        <span class="text-[12px] font-medium text-ink">{plate_label.clone()}</span>
                                        {(!kind.is_empty()).then(|| view! {
                                            <span class="text-[10px] text-ink-faint">{kind.clone()}</span>
                                        })}
                                    </span>
                                }.into_any()
                            }) as ChildrenFn,
                            Arc::new(move || {
                                view! { <span class="tabular-nums text-[12px] text-ink-soft">{format_number(trips as f64)}</span> }.into_any()
                            }) as ChildrenFn,
                            Arc::new(move || {
                                view! { <span class="tabular-nums text-[12px] text-ink-soft">{format_number(distance)}</span> }.into_any()
                            }) as ChildrenFn,
                            Arc::new(move || {
                                view! { <span class="tabular-nums text-[12px] text-ink-soft">{format_currency(revenue)}</span> }.into_any()
                            }) as ChildrenFn,
                            Arc::new(move || {
                                view! { <StatusChip tone=StatusTone::Info>{format_percent(rate)}</StatusChip> }.into_any()
                            }) as ChildrenFn,
                        ]
                    })
                    .collect::<Vec<_>>();
                let columns = vec![
                    Column::identity("Phương tiện"),
                    Column::num("Chuyến"),
                    Column::num("Km"),
                    Column::num("Doanh thu"),
                    Column::right("Tỉ lệ hoạt động"),
                ];
                view! { <DataTable columns=columns rows=rows /> }.into_any()
            }}
        </Panel>
    }
}

#[component]
pub fn ReportsPage() -> impl IntoView {
    let (period, set_period) = signal(String::new());
    let (month, set_month) = signal(String::new());

    // Mặc định tháng hiện tại: đọc `period` từ summary để không bị lệch
    // múi giờ trình duyệt/máy chủ; nếu không đọc được thì để trống và BE tự lấy
    // tháng hiện tại.
    Effect::new(move |_| {
        spawn_local(async move {
            if let Ok(payload) = api::get(Portal::Accounting, "/tenant/reports/summary").await {
                let found = normalize_period(&text_of(&payload, "period"));
                if !found.is_empty() {
                    set_period.set(found.clone());
                    set_month.set(found);
                }
            }
        });
    });

    view! {
        <section class="py-2">
            <PageBar
                eyebrow="01 · KẾ TOÁN · BÁO CÁO"
                title="Báo cáo tài chính"
                description="Doanh thu, chi phí và công nợ theo kỳ."
                actions=view! {
                    <div class="w-[180px]">
                        <Input
                            id="report-period"
                            label="Kỳ (YYYY-MM)"
                            type_="month"
                            value=month.get()
                            on_input=Callback::new(move |value: String| {
                                set_month.set(value.clone());
                                set_period.set(normalize_period(&value));
                            })
                        />
                    </div>
                }.into_any()
            />

            <ReportSummary />

            <div class="mt-4 space-y-4">
                <OnTimeReport period=period.get() />
                <CostsReport period=period.get() />
                <FleetReport period=period.get() />
            </div>
        </section>
    }
}

#[component]
pub fn ListPage(#[prop(into)] path: String) -> impl IntoView {
    if path == "/reports" {
        return ReportsPage().into_any();
    }
    let (eyebrow, title, description, endpoint, columns) = spec(&path);
    view! {
        <ResourcePage
            eyebrow=eyebrow
            title=title
            description=description
            endpoint=endpoint
            portal=Portal::Accounting
            columns=columns
            empty_title="Chưa có bản ghi"
            empty_description="Dữ liệu sẽ hiện ở đây khi có phát sinh."
        />
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn period_is_normalized_to_yyyy_mm() {
        assert_eq!(normalize_period("2026-12"), "2026-12");
        assert_eq!(normalize_period(" 2026-01 "), "2026-01");
        assert_eq!(normalize_period("2026-1"), "");
        assert_eq!(normalize_period(""), "");
    }
}
