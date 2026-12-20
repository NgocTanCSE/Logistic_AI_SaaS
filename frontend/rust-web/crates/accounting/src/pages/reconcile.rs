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

//! Đối soát sao kê ngân hàng (`POST /logistics/finance/reconcile`) — app Kế toán.
//!
//! Backend (`tenant_upload.rs::reconcile_statement`):
//! - `POST /logistics/finance/reconcile` — multipart field `file`, nhận
//!   `.csv` hoặc `.xlsx` (`.xls` cũ bị từ chối), tối đa 5.000 dòng kể cả dòng
//!   tiêu đề. Dòng tiêu đề phải có cột `Reference` (hoặc `Nội dung`) và
//!   `Amount` (hoặc `Số tiền`). Trả `{ ok, total, matched,
//!   unmatched:[{ row, reference, reason }], totalAmount }`. Không tự đánh dấu
//!   PAID: chỉ ghi nhận đối soát để kế toán xác nhận.
//!
//! Handler đòi `require_any_app(&["fin","tms"])` và `Permission::FinanceReconcile`
//! (`finance:reconcile`), vai `ACCOUNTANT` có sẵn quyền này. UI gác đúng
//! `finance:reconcile` theo handler để không hiện nút rồi ăn 403 giả; ai thiếu
//! quyền thấy ghi chú thay vì nút.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;

use shared::api::{self, ApiError};
use shared::auth::{self, Portal};
use shared::format::{format_currency, format_number};
use ui::{
    Button, ButtonSize, ButtonVariant, Column, DataTable, EmptyState, LoadingRows, Panel,
    PartialBanner, StatusTone,
};
use wasm_bindgen::JsCast;

use std::sync::Arc;

/// Một dòng sao kê không khớp chứng từ nào (`unmatched[]` của backend).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnmatchedRow {
    pub row: i64,
    pub reference: String,
    pub reason: String,
}

/// Kết quả đối soát đọc từ JSON trả về của `POST /logistics/finance/reconcile`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReconcileOutcome {
    pub ok: bool,
    pub total: i64,
    pub matched: i64,
    pub total_amount: f64,
    pub unmatched: Vec<UnmatchedRow>,
}

pub fn parse_outcome(value: &Value) -> ReconcileOutcome {
    let total = value.get("total").and_then(Value::as_i64).unwrap_or(0);
    let matched = value.get("matched").and_then(Value::as_i64).unwrap_or(0);
    let total_amount = value
        .get("totalAmount")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let ok = value.get("ok").and_then(Value::as_bool).unwrap_or(false);
    let unmatched = value
        .get("unmatched")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .map(|row| UnmatchedRow {
                    row: row.get("row").and_then(Value::as_i64).unwrap_or(0),
                    reference: row
                        .get("reference")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    reason: row
                        .get("reason")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                })
                .collect()
        })
        .unwrap_or_default();
    ReconcileOutcome {
        ok,
        total,
        matched,
        total_amount,
        unmatched,
    }
}

/// Có tệp `.csv`/`.xlsx` hợp lệ để gửi (đuôi tệp; `.xls` cũ bị BE từ chối).
pub fn accepted_extension(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".csv") || lower.ends_with(".xlsx")
}

/// Quyền thật của handler `reconcile_statement`: `any_app(fin, tms)` +
/// `finance:reconcile` (`tenant_upload.rs`). Vai Kế toán có app `fin` và
/// `finance:reconcile`, nên gate đúng quyền tài chính.
fn can_reconcile_statement() -> bool {
    auth::current(Portal::Accounting).is_some_and(|session| session.allows("finance:reconcile"))
}

fn error_message(err: ApiError) -> String {
    if matches!(err, ApiError::Forbidden) {
        "Tài khoản không có quyền đối soát sao kê (cần finance:reconcile và app Kế toán hoặc Điều phối)."
            .to_string()
    } else {
        err.message()
    }
}

/// Gửi tệp sao kê lên `POST /logistics/finance/reconcile` và trả kết quả đã
/// đọc. Tách khỏi component để nút bấm và test dùng chung một luồng.
pub async fn submit_statement(name: &str, bytes: &[u8]) -> Result<ReconcileOutcome, ApiError> {
    let lower = name.to_ascii_lowercase();
    let content_type = if lower.ends_with(".xlsx") {
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
    } else {
        "text/csv"
    };
    api::post_file(
        Portal::Accounting,
        "/logistics/finance/reconcile",
        "file",
        name,
        content_type,
        bytes,
    )
    .await
    .map(|value| parse_outcome(&value))
}

/// Nhãn ngắn gọn cho ô chọn tệp: chỉ hiển thị tên + kích thước, không cache
/// `File` (mất khi đổi lựa chọn nếu lưu bản cũ).
fn file_summary(name: &str, size: u64) -> String {
    if size >= 1024 * 1024 {
        format!("{name} · {:.1} MB", size as f64 / (1024.0 * 1024.0))
    } else if size >= 1024 {
        format!("{name} · {:.1} KB", size as f64 / 1024.0)
    } else {
        format!("{name} · {size} B")
    }
}

#[component]
pub fn ReconcilePanel() -> impl IntoView {
    let (selected, set_selected) = signal(None::<(String, u64)>);
    let (file, set_file) = signal(None::<web_sys::File>);
    let (loading, set_loading) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (outcome, set_outcome) = signal(None::<ReconcileOutcome>);

    let may_reconcile = can_reconcile_statement();

    // Đổi tệp: chỉ nhận .csv/.xlsx, không tự gửi — người dùng bấm nút để gửi.
    let on_file = Callback::new(move |event: web_sys::Event| {
        if loading.get_untracked() {
            return;
        }
        let Some(input) = event
            .target()
            .and_then(|target| target.dyn_into::<web_sys::HtmlInputElement>().ok())
        else {
            return;
        };
        let Some(picked) = input.files().and_then(|files| files.get(0)) else {
            return;
        };
        let name = picked.name();
        if !accepted_extension(&name) {
            set_error.set(Some(
                "Chỉ nhận sao kê .csv hoặc .xlsx (file .xls cũ cần lưu lại đúng định dạng)."
                    .to_string(),
            ));
            set_selected.set(None);
            set_file.set(None);
            return;
        }
        set_error.set(None);
        set_outcome.set(None);
        set_selected.set(Some((name, picked.size() as u64)));
        set_file.set(Some(picked));
    });

    let submit = Callback::new(move |_: ()| {
        if loading.get_untracked() {
            return;
        }
        let Some(picked) = file.get_untracked() else {
            set_error.set(Some(
                "Chọn file sao kê (.csv hoặc .xlsx) trước.".to_string(),
            ));
            return;
        };
        let Some((name, _)) = selected.get_untracked() else {
            set_error.set(Some("Thiếu tên file sao kê.".to_string()));
            return;
        };
        set_loading.set(true);
        set_error.set(None);
        set_outcome.set(None);
        spawn_local(async move {
            let bytes = match picked.array_buffer().await {
                Ok(buffer) => js_sys::Uint8Array::new(&buffer).to_vec(),
                Err(_) => {
                    set_error.set(Some("Không đọc được file đã chọn.".to_string()));
                    set_loading.set(false);
                    return;
                }
            };
            if bytes.is_empty() {
                set_error.set(Some("File sao kê rỗng.".to_string()));
                set_loading.set(false);
                return;
            }
            match submit_statement(&name, &bytes).await {
                Ok(result) => {
                    set_outcome.set(Some(result));
                }
                Err(err) => {
                    set_error.set(Some(error_message(err)));
                }
            }
            set_loading.set(false);
        });
    });

    let clear_pick = Callback::new(move |_: ()| {
        if loading.get_untracked() {
            return;
        }
        set_file.set(None);
        set_selected.set(None);
        set_error.set(None);
        set_outcome.set(None);
    });

    view! {
        <Panel index="02" label="SAO KÊ NGÂN HÀNG" title="Đối soát sao kê" action=view! {
            {move || selected.get().map(|(name, size)| view! {
                <span class="font-mono text-[11px] text-ink-faint">
                    {file_summary(&name, size)}
                </span>
            })}
        }.into_any()>
            {move || {
                if !may_reconcile {
                    return view! {
                        <PartialBanner tone=StatusTone::Warning>
                            "Tài khoản không có quyền đối soát sao kê: cần quyền finance:reconcile (và app Kế toán hoặc Điều phối)."
                        </PartialBanner>
                    }.into_any();
                }
                view! {
                    <div class="space-y-3">
                        <p class="text-[12px] leading-5 text-ink-soft">
                            "Tải file .csv/.xlsx sao kê ngân hàng. Dòng tiêu đề cần cột "
                            <code class="inline-block rounded-sm bg-surface-alt px-1 py-0.5 font-mono text-[11px] text-ink">"Reference"</code>
                            " (hoặc "
                            <code class="inline-block rounded-sm bg-surface-alt px-1 py-0.5 font-mono text-[11px] text-ink">"Nội dung"</code>
                            ") và "
                            <code class="inline-block rounded-sm bg-surface-alt px-1 py-0.5 font-mono text-[11px] text-ink">"Amount"</code>
                            " (hoặc "
                            <code class="inline-block rounded-sm bg-surface-alt px-1 py-0.5 font-mono text-[11px] text-ink">"Số tiền"</code>
                            "). Tối đa 5.000 dòng mỗi lần. Kết quả chỉ ghi nhận đối soát, không tự đánh dấu đã thanh toán."
                        </p>
                        {move || error.get().map(|message| view! {
                            <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                        })}
                        <div class="flex flex-wrap items-center gap-2">
                            <label class=move || {
                                if loading.get() {
                                    "inline-flex h-11 cursor-not-allowed items-center rounded-[9px] border border-dashed border-line-strong px-4 text-[12px] font-medium text-ink-faint opacity-60"
                                } else {
                                    "inline-flex h-11 cursor-pointer items-center rounded-[9px] border border-dashed border-line-strong px-4 text-[12px] font-medium text-ink-soft hover:bg-surface-alt"
                                }
                            }>
                                <span>{move || {
                                    if loading.get() { "Đang đối soát…" }
                                    else if selected.get().is_some() { "Chọn file khác" }
                                    else { "Chọn file sao kê .csv/.xlsx" }
                                }}</span>
                                <input
                                    type="file"
                                    accept=".csv,.xlsx,text/csv,application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
                                    class="sr-only"
                                    disabled=loading.get()
                                    on:change=move |event| on_file.run(event)
                                />
                            </label>
                            <Button
                                variant=ButtonVariant::Primary
                                size=ButtonSize::Sm
                                disabled=loading.get() || selected.get().is_none()
                                on_click=submit
                            >
                                {move || if loading.get() { "Đang đối soát…" } else { "Đối soát sao kê" }}
                            </Button>
                            {move || selected.get().is_some().then(|| view! {
                                <Button
                                    variant=ButtonVariant::Ghost
                                    size=ButtonSize::Sm
                                    disabled=loading.get()
                                    on_click=clear_pick
                                >
                                    "Bỏ chọn"
                                </Button>
                            })}
                        </div>
                        {move || {
                            if loading.get() {
                                return view! { <LoadingRows columns=3 rows=3 /> }.into_any();
                            }
                            let Some(result) = outcome.get() else {
                                return view! {
                                    <EmptyState
                                        title="Chưa có kết quả đối soát"
                                        description="Chọn file sao kê rồi bấm Đối soát sao kê để xem số dòng khớp và các dòng cần kiểm tra."
                                    />
                                }.into_any();
                            };
                            let unmatched = result.unmatched.clone();
                            let summary = [
                                ("Tổng giao dịch".to_string(), format_number(result.total as f64)),
                                ("Khớp chứng từ".to_string(), format_number(result.matched as f64)),
                                (
                                    "Không khớp".to_string(),
                                    format_number(unmatched.len() as f64),
                                ),
                                (
                                    "Tổng tiền sao kê".to_string(),
                                    format_currency(result.total_amount),
                                ),
                            ];
                            if !result.ok {
                                return view! {
                                    <PartialBanner tone=StatusTone::Danger>
                                        "Backend báo đối soát không thành công (ok = false)."
                                    </PartialBanner>
                                }.into_any();
                            }
                            let unmatched_count = unmatched.len();
                            let rows = unmatched
                                .into_iter()
                                .map(|item| {
                                    let row_number = format_number(item.row as f64);
                                    let reference = if item.reference.is_empty() {
                                        "—".to_string()
                                    } else {
                                        item.reference
                                    };
                                    let reason = if item.reason.is_empty() {
                                        "—".to_string()
                                    } else {
                                        item.reason
                                    };
                                    vec![
                                        Arc::new(move || {
                                            view! {
                                                <span class="tabular-nums text-[12px] text-ink-soft">{row_number.clone()}</span>
                                            }.into_any()
                                        }) as ChildrenFn,
                                        Arc::new(move || {
                                            view! {
                                                <span class="font-mono text-[11px] text-ink">{reference.clone()}</span>
                                            }.into_any()
                                        }) as ChildrenFn,
                                        Arc::new(move || {
                                            view! {
                                                <span class="text-[12px] text-ink-soft">{reason.clone()}</span>
                                            }.into_any()
                                        }) as ChildrenFn,
                                    ]
                                })
                                .collect::<Vec<_>>();
                            let summary_items = summary
                                .iter()
                                .map(|(label, value)| view! {
                                    <div class="flex items-baseline justify-between gap-4 border-b border-line py-2 last:border-b-0">
                                        <span class="text-[12px] text-ink-soft">{label.clone()}</span>
                                        <span class="tabular-nums text-[13px] font-medium text-ink">{value.clone()}</span>
                                    </div>
                                })
                                .collect_view();
                            let columns = vec![
                                Column::num("Dòng"),
                                Column::identity("Tham chiếu"),
                                Column::always("Lý do"),
                            ];
                            view! {
                                <div class="space-y-4">
                                    <PartialBanner tone=if unmatched_count == 0 { StatusTone::Success } else { StatusTone::Warning }>
                                        {if unmatched_count == 0 {
                                            format!("Sao kê khớp toàn bộ {} giao dịch.", result.total)
                                        } else {
                                            format!(
                                                "Khớp {} / {} giao dịch, còn {} dòng cần kiểm tra.",
                                                result.matched,
                                                result.total,
                                                unmatched_count,
                                            )
                                        }}
                                    </PartialBanner>
                                    <div>{summary_items}</div>
                                    {(unmatched_count > 0).then(|| view! {
                                        <DataTable columns=columns rows=rows />
                                    })}
                                </div>
                            }.into_any()
                        }}
                    </div>
                }.into_any()
            }}
        </Panel>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_outcome_reads_backend_shape() {
        let value = serde_json::json!({
            "ok": true,
            "total": 3,
            "matched": 1,
            "unmatched": [
                { "row": 2, "reference": "INV-1", "reason": "Không tìm thấy chứng từ." },
                { "row": 3, "reference": "", "reason": "Thiếu nội dung chuyển khoản." }
            ],
            "totalAmount": 1250000.0
        });
        let outcome = parse_outcome(&value);
        assert!(outcome.ok);
        assert_eq!(outcome.total, 3);
        assert_eq!(outcome.matched, 1);
        assert_eq!(outcome.total_amount, 1_250_000.0);
        assert_eq!(outcome.unmatched.len(), 2);
        assert_eq!(outcome.unmatched[0].row, 2);
        assert_eq!(outcome.unmatched[0].reference, "INV-1");
        assert_eq!(outcome.unmatched[1].reference, "");
    }

    #[test]
    fn parse_outcome_defaults_missing_fields() {
        let outcome = parse_outcome(&serde_json::json!({}));
        assert!(!outcome.ok);
        assert_eq!(outcome.total, 0);
        assert!(outcome.unmatched.is_empty());
    }

    #[test]
    fn accepted_extension_matches_backend_reader() {
        assert!(accepted_extension("statement.csv"));
        assert!(accepted_extension("SAO-KE.XLSX"));
        assert!(!accepted_extension("statement.xls"));
        assert!(!accepted_extension("statement.pdf"));
        assert!(!accepted_extension(""));
    }

    #[test]
    fn file_summary_formats_sizes() {
        assert_eq!(file_summary("a.csv", 512), "a.csv · 512 B");
        assert_eq!(file_summary("a.csv", 2048), "a.csv · 2.0 KB");
        assert_eq!(file_summary("a.xlsx", 2 * 1024 * 1024), "a.xlsx · 2.0 MB");
    }
}
