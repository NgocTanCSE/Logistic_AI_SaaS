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

//! Báo cáo thu nhập tài xế — ĐỌC: ví COD (còn nợ / đã nộp / phiếu chờ duyệt)
//! và lịch sử các lần nộp tiền. Ở bottom nav; hành động "Nộp tiền COD" là
//! form nộp ở trang `/remittance`, một bước từ đây.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;

use shared::api;
use shared::auth::Portal;
use shared::format::{format_currency, format_datetime, format_number};
use ui::{ErrorState, LoadingRows, PageBar, Panel, Stat, StatRow, StatusLabel, StatusTone};

/// Mảng `data` của envelope danh sách; trả mảng rỗng cho JSON null/rỗng.
fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| value.as_array().cloned())
        .unwrap_or_default()
}

fn first_text(row: &Value, keys: &[&str]) -> String {
    keys.iter()
        .find_map(|key| {
            row.get(*key)
                .and_then(|value| {
                    if value.is_string() {
                        value.as_str().map(str::to_string)
                    } else if value.is_number() {
                        Some(value.to_string())
                    } else {
                        None
                    }
                })
                .filter(|value| !value.trim().is_empty())
        })
        .unwrap_or_default()
}

fn number_of(value: &Value, keys: &[&str]) -> f64 {
    keys.iter()
        .find_map(|key| value.get(*key).and_then(Value::as_f64))
        .unwrap_or(0.0)
}

/// Tone của trạng thái phiếu nộp: chưa xử lý/tranh chấp là cảnh báo, đã duyệt
/// /đối soát / thanh toán là thành công, bị từ chối là lỗi.
fn remittance_tone(status: &str) -> StatusTone {
    match status {
        "PENDING" | "SUBMITTED" | "DISPUTED" => StatusTone::Warning,
        "APPROVED" | "RECONCILED" | "SETTLED" => StatusTone::Success,
        "REJECTED" => StatusTone::Danger,
        _ => StatusTone::Neutral,
    }
}

fn remittance_label(status: &str) -> String {
    match status {
        "PENDING" => "Chờ xác nhận".to_string(),
        "SUBMITTED" => "Đã nộp".to_string(),
        "DISPUTED" => "Tranh chấp".to_string(),
        "APPROVED" => "Đã duyệt".to_string(),
        "RECONCILED" => "Đã đối soát".to_string(),
        "SETTLED" => "Đã thanh toán".to_string(),
        "REJECTED" => "Bị từ chối".to_string(),
        // Mã lạ hiển thị nguyên văn cho không lạm quyền suy đoán.
        other => other.to_string(),
    }
}

/// Một phiếu nộp: mã, ba khoản tiền và thời điểm. Dòng 2 cỡ 11px để 3 số
/// tiền vừa 520px mà không cần cuộn ngang.
#[component]
fn RemittanceRow(item: Value) -> impl IntoView {
    let id = first_text(&item, &["id"]);
    let status = first_text(&item, &["status"]);
    let total = number_of(&item, &["totalCodCollected"]);
    let expenses = number_of(&item, &["totalExpensesDeducted"]);
    let remitted = number_of(&item, &["amountRemitted"]);
    let created = first_text(&item, &["createdAt"]);

    view! {
        <li class="border-b border-line last:border-b-0">
            <div class="flex items-baseline justify-between gap-3 py-2.5">
                <span class="min-w-0 truncate font-mono text-[12px] font-semibold text-ink">
                    {{
                        let short = if id.len() > 8 { format!("#{}", &id[..8]) } else { id.clone() };
                        format!("Phiếu {short}")
                    }}
                </span>
                <StatusLabel tone=remittance_tone(&status)>{remittance_label(&status)}</StatusLabel>
            </div>
            <div class="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-0.5 py-2.5 text-[11px] text-ink-soft">
                <span class="tabular-nums">
                    "Tổng COD: " {format_currency(total)}
                    <span class="mx-1.5 font-mono text-line-strong">"·"</span>
                    "Chi phí: " {format_currency(expenses)}
                    <span class="mx-1.5 font-mono text-line-strong">"·"</span>
                    "Đã nộp: " {format_currency(remitted)}
                </span>
                <span class="whitespace-nowrap font-mono text-[10px] text-ink-faint">{format_datetime(&created)}</span>
            </div>
        </li>
    }
}

#[component]
pub fn EarningsPage() -> impl IntoView {
    let (wallet, set_wallet) = signal(Option::<Value>::None);
    let (remittances, set_remittances) = signal(Vec::<Value>::new());
    let (history_error, set_history_error) = signal(None::<String>);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);

    let reload = move || {
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Driver, "/mobile/wallet").await {
                Ok(value) => {
                    set_wallet.set(Some(value));
                    // Lịch sử nộp lỗi riêng: ví vẫn hiển thị được, panel dưới
                    // xuất trạng thái lỗi kèm "Thử lại".
                    match api::get(Portal::Driver, "/driver-app/remittance").await {
                        Ok(list) => {
                            set_remittances.set(rows_of(&list));
                            set_history_error.set(None);
                        }
                        Err(err) => set_history_error.set(Some(err.message())),
                    }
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
    let retry = Callback::new(move |_: ()| reload());

    let stats = move || {
        let wallet = wallet.get().unwrap_or_default();
        vec![
            Stat::new(
                "COD còn nợ",
                format_currency(number_of(&wallet, &["codOutstanding"])),
            )
            .headline(true),
            Stat::new(
                "Đã nộp",
                format_currency(number_of(&wallet, &["codRemitted"])),
            ),
            Stat::new(
                "Phiếu chờ duyệt",
                format_number(number_of(&wallet, &["pendingRemittances"])),
            ),
        ]
    };

    view! {
        <PageBar
            eyebrow="TÀI XẾ · THU NHẬP"
            title="Thu nhập và COD"
            description="Tiền thu hộ còn nợ và các lần đã nộp."
        />

        {move || {
            if loading.get() {
                return view! {
                    <div class="mt-6">
                        <LoadingRows columns=1 rows=4 />
                    </div>
                }
                .into_any();
            }
            if let Some(message) = error.get() {
                return view! {
                    <div class="mt-6 max-w-2xl">
                        <ErrorState message=message on_retry=retry />
                    </div>
                }
                .into_any();
            }
            view! {
                <div class="mt-6 space-y-6">
                    <StatRow stats=stats() />

                    <Panel index="01" label="LỊCH SỬ" title="Các lần nộp">
                        {move || {
                            if let Some(message) = history_error.get() {
                                return view! {
                                    <ErrorState message=message on_retry=retry />
                                }
                                .into_any();
                            }
                            if remittances.get().is_empty() {
                                return view! {
                                    <p class="py-3 text-[12px] text-ink-soft">
                                        "Chưa có lần nộp tiền nào."
                                    </p>
                                }
                                .into_any();
                            }
                            view! {
                                <ul class="border-y border-line">
                                    {remittances.get().into_iter().map(|item| view! {
                                        <RemittanceRow item=item />
                                    }).collect_view()}
                                </ul>
                            }
                            .into_any()
                        }}
                    </Panel>

                    <p class="flex flex-wrap gap-4 pt-1">
                        <a
                            class="text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2"
                            href=Portal::Driver.href("/remittance")
                        >
                            "Nộp tiền COD"
                        </a>
                        <a
                            class="text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2"
                            href=Portal::Driver.href("/expenses")
                        >
                            "Báo cáo chi phí"
                        </a>
                    </p>
                </div>
            }
            .into_any()
        }}
    }
}
