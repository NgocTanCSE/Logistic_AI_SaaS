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

//! Chế độ: LÀM — trạm đóng gói: chọn đơn trong hàng chờ, quét SKU, đối chiếu
//! rồi chốt kiện. Hàng chờ là khối ĐỌC (mã + trạng thái, dòng chọn có gạch ink
//! 2px); bên phải là khối LÀM (định nghĩa đơn, ô quét focus luôn, băng kết
//! quả, nút chốt).
//!
//! Luồng nghiệp vụ:
//! 1. `GET /orders?status=PICKING` — đơn đã soạn xong, chờ đóng.
//! 2. Chọn một đơn → `GET /orders/track/{mã}` để lấy dòng hàng thật (SKU dự kiến).
//! 3. Nhập/scan SKU → so với SKU dự kiến của đơn. Lệch thì **chặn** đóng kiện
//!    và yêu cầu đính chính, đúng như `handleScan` của portal Next.
//! 4. Khớp → `POST /inventory/ops/pack-log` ghi nhật ký cân/đóng kiện.
//!
//! Không tự sinh SKU "đúng" khi đơn không có dòng hàng: báo lỗi rõ ràng.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use shared::api;
use shared::auth::Portal;
use ui::{
    order_status_label, order_status_tone, Button, ButtonVariant, EmptyState, ErrorState, Input,
    LoadingRows, PageBar, Panel, PartialBanner, StatusLabel, StatusTone,
};

fn text(row: &Value, key: &str) -> String {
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

/// SKU dự kiến của đơn: dòng hàng đầu tiên có SKU. Trả `None` khi đơn chưa có
/// dòng hàng — không bịa một mã để cho qua bước quét.
fn expected_sku(order: &Value) -> Option<String> {
    order
        .get("items")
        .and_then(Value::as_array)?
        .iter()
        .find_map(|item| {
            item.get("product")
                .and_then(|product| product.get("sku"))
                .and_then(Value::as_str)
                .or_else(|| item.get("sku").and_then(Value::as_str))
                .filter(|sku| !sku.trim().is_empty())
                .map(str::to_string)
        })
}

/// Kết quả đối chiếu một lần quét. Tách hàm để test không cần DOM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanVerdict {
    Match,
    Mismatch,
    MissingExpected,
}

pub fn compare_scan(expected: Option<&str>, scanned: &str) -> ScanVerdict {
    let scanned = scanned.trim();
    match expected {
        None => ScanVerdict::MissingExpected,
        Some(expected) if expected.trim().eq_ignore_ascii_case(scanned) => ScanVerdict::Match,
        Some(_) => ScanVerdict::Mismatch,
    }
}

#[component]
pub fn PackStation() -> impl IntoView {
    let (orders, set_orders) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (selected, set_selected) = signal(None::<Value>);
    let (sku, set_sku) = signal(String::new());
    let (verdict, set_verdict) = signal(None::<ScanVerdict>);
    let (expected, set_expected) = signal(None::<String>);
    let (weight, set_weight) = signal(String::new());
    let (device, set_device) = signal(String::new());
    let (sealing, set_sealing) = signal(false);
    let (message, set_message) = signal(None::<String>);
    let (notice, set_notice) = signal(None::<String>);

    let load_queue = move || {
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Pack, "/orders?status=PICKING&limit=200").await {
                Ok(value) => {
                    set_orders.set(rows_of(&value));
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_loading.set(false);
                }
            }
        });
    };
    load_queue();
    let reload = Callback::new(move |_| load_queue());

    let pick = Callback::new(move |row: Value| {
        let code = text(&row, "trackingCode");
        set_verdict.set(None);
        set_message.set(None);
        set_notice.set(None);
        set_sku.set(String::new());
        set_selected.set(Some(row));
        // Nạp chi tiết để có dòng hàng; lỗi thì hiện thông điệp chứ không chặn
        // hoàn toàn việc xem đơn.
        spawn_local(async move {
            match api::get(Portal::Pack, &format!("/orders/track/{code}")).await {
                Ok(detail) => {
                    let found = expected_sku(&detail);
                    let has_items = found.is_some();
                    set_expected.set(found);
                    if !has_items {
                        set_notice.set(Some(
                            "Đơn chưa có dòng hàng nên không đối chiếu được SKU.".to_string(),
                        ));
                    }
                }
                Err(err) => set_message.set(Some(format!(
                    "Không đọc được chi tiết đơn: {}",
                    err.message()
                ))),
            }
        });
    });

    let check = Callback::new(move |_: ()| {
        let Some(order) = selected.get_untracked() else {
            set_message.set(Some("Chọn một đơn trong hàng chờ trước.".to_string()));
            return;
        };
        let scanned = sku.get_untracked();
        if scanned.trim().is_empty() {
            set_message.set(Some("Nhập hoặc quét mã SKU.".to_string()));
            return;
        }
        set_message.set(None);
        let tracking = text(&order, "trackingCode");
        spawn_local(async move {
            match api::get(Portal::Pack, &format!("/orders/track/{tracking}")).await {
                Ok(detail) => {
                    let expected = expected_sku(&detail);
                    set_expected.set(expected.clone());
                    let verdict = compare_scan(expected.as_deref(), &scanned);
                    match verdict {
                        ScanVerdict::Match => {
                            set_notice.set(Some(format!("Khớp {scanned}. Có thể đóng kiện.")));
                            set_verdict.set(Some(ScanVerdict::Match));
                        }
                        ScanVerdict::Mismatch => {
                            set_notice.set(Some(format!(
                                "SKU quét {} khác SKU dự kiến {}.",
                                scanned,
                                expected.unwrap_or_default()
                            )));
                            set_verdict.set(Some(ScanVerdict::Mismatch));
                        }
                        ScanVerdict::MissingExpected => {
                            set_notice.set(Some(
                                "Đơn chưa có dòng hàng — không đối chiếu được.".to_string(),
                            ));
                            set_verdict.set(Some(ScanVerdict::MissingExpected));
                        }
                    }
                }
                Err(err) => set_message.set(Some(err.message())),
            }
        });
    });

    let seal = Callback::new(move |_: ()| {
        if sealing.get_untracked() {
            return;
        }
        let Some(order) = selected.get_untracked() else {
            set_message.set(Some("Chọn một đơn trong hàng chờ trước.".to_string()));
            return;
        };
        if verdict.get_untracked() != Some(ScanVerdict::Match) {
            set_message.set(Some(
                "Phải quét khớp SKU dự kiến trước khi đóng kiện.".to_string(),
            ));
            return;
        }
        let grams = weight.get_untracked().trim().replace('.', "");
        let grams = if grams.is_empty() {
            None
        } else {
            match grams.parse::<i64>() {
                Ok(value) if value > 0 => Some(value),
                _ => {
                    set_message.set(Some("Khối lượng phải là số gam lớn hơn 0.".to_string()));
                    return;
                }
            }
        };

        let order_id = text(&order, "id");
        let device = device.get_untracked().trim().to_string();
        set_sealing.set(true);
        set_message.set(None);
        spawn_local(async move {
            // `warehouseId` để trống: backend tự chọn kho mặc định của tenant.
            let body = json!({
                "barcode": "",
                "warehouseId": "",
                "orderId": order_id,
                "weightGrams": grams,
                "deviceId": if device.is_empty() { Value::Null } else { Value::String(device) },
            });
            match api::post(Portal::Pack, "/inventory/ops/pack-log", &body).await {
                Ok(_) => {
                    set_selected.set(None);
                    set_verdict.set(None);
                    set_sku.set(String::new());
                    set_weight.set(String::new());
                    set_notice.set(Some("Đã ghi nhận đóng kiện.".to_string()));
                    set_message.set(None);
                    load_queue();
                }
                Err(err) => set_message.set(Some(err.message())),
            }
            set_sealing.set(false);
        });
    });

    let pack_title = move || {
        selected
            .get()
            .as_ref()
            .map(|order| text(order, "trackingCode"))
            .filter(|code| !code.is_empty())
            .unwrap_or_else(|| "Đơn đóng kiện".to_string())
    };

    view! {
        <section class="py-2">
            <PageBar
                eyebrow="TRẠM ĐÓNG GÓI"
                title="Hàng chờ đóng gói"
                description="Chọn đơn, quét SKU đối chiếu rồi ghi nhận kiện."
            />

            <div class="mt-6 grid gap-6 lg:grid-cols-[280px_minmax(0,1fr)]">
                <Panel title="Hàng chờ" label="HÀNG CHỜ" index="01">
                    {move || {
                        if loading.get() {
                            return view! { <LoadingRows columns=2 rows=5 /> }.into_any();
                        }
                        if let Some(message) = error.get() {
                            return view! { <ErrorState message=message on_retry=reload /> }.into_any();
                        }
                        if orders.get().is_empty() {
                            return view! {
                                <EmptyState
                                    title="Không có đơn chờ đóng gói"
                                    description="Đơn sẽ xuất hiện sau khi kho soạn xong."
                                />
                            }
                            .into_any();
                        }
                        let list = orders.get();
                        view! {
                            <div class="divide-y divide-line">
                                {list.into_iter().map(|row| {
                                    let code = text(&row, "trackingCode");
                                    let status = text(&row, "status");
                                    let is_selected = selected
                                        .get()
                                        .as_ref()
                                        .map(|current| text(current, "id") == text(&row, "id"))
                                        .unwrap_or(false);
                                    let row_pick = row.clone();
                                    view! {
                                        <button
                                            type="button"
                                            class=format!(
                                                "flex w-full items-baseline gap-3 border-l-2 px-3 py-2.5 text-left {}",
                                                if is_selected {
                                                    "border-ink bg-surface-alt"
                                                } else {
                                                    "cursor-pointer border-transparent hover:bg-surface-alt"
                                                }
                                            )
                                            on:click=move |_| pick.run(row_pick.clone())
                                        >
                                            <span class="block font-mono text-[12px] text-ink">{code}</span>
                                            <StatusLabel tone=order_status_tone(&status)>
                                                {order_status_label(&status)}
                                            </StatusLabel>
                                        </button>
                                    }
                                }).collect_view()}
                            </div>
                        }
                        .into_any()
                    }}
                </Panel>

                <Panel title=pack_title() label="ĐÓNG KIỆN" index="02">
                    {move || match selected.get() {
                        None => view! {
                            <EmptyState
                                title="Chưa chọn đơn"
                                description="Chọn một đơn trong hàng chờ bên trái để bắt đầu."
                            />
                        }
                        .into_any(),
                        Some(order) => {
                            let tracking = text(&order, "trackingCode");
                            let recipient = text(&order, "recipientName");
                            let status = text(&order, "status");
                            let expected_text = expected
                                .get()
                                .clone()
                                .unwrap_or_else(|| "—".to_string());
                            view! {
                                <div class="space-y-3">
                                    <dl class="divide-y divide-line border-y border-line">
                                        <div class="flex items-baseline justify-between gap-3 py-2">
                                            <dt class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">"Mã vận đơn"</dt>
                                            <dd class="font-mono text-[11px] text-ink">{tracking}</dd>
                                        </div>
                                        <div class="flex items-baseline justify-between gap-3 py-2">
                                            <dt class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">"Người nhận"</dt>
                                            <dd class="text-[12px] text-ink">{recipient}</dd>
                                        </div>
                                        <div class="flex items-baseline justify-between gap-3 py-2">
                                            <dt class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">"Trạng thái"</dt>
                                            <dd>
                                                <StatusLabel tone=order_status_tone(&status)>
                                                    {order_status_label(&status)}
                                                </StatusLabel>
                                            </dd>
                                        </div>
                                        <div class="flex items-baseline justify-between gap-3 py-2">
                                            <dt class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">"SKU dự kiến"</dt>
                                            <dd class="font-mono text-[11px] text-ink">{expected_text}</dd>
                                        </div>
                                    </dl>

                                    <Input
                                        id="pack-weight"
                                        label="Khối lượng (gam)"
                                        type_="number"
                                        value=weight.get()
                                        placeholder="1250"
                                        disabled=sealing.get()
                                        on_input=Callback::new(move |value: String| set_weight.set(value))
                                    />
                                    <Input
                                        id="pack-device"
                                        label="Thiết bị cân (không bắt buộc)"
                                        value=device.get()
                                        placeholder="SCALE-01"
                                        disabled=sealing.get()
                                        on_input=Callback::new(move |value: String| set_device.set(value))
                                    />

                                    <div class="flex flex-wrap items-center gap-2">
                                        <Button
                                            variant=ButtonVariant::Secondary
                                            disabled=sealing.get()
                                            on_click=check
                                        >
                                            "Đối chiếu"
                                        </Button>
                                        // Nút không tự disable: `Button` nhận `bool` chứ
                                        // không nhận signal, nên trạng thái được kiểm trong
                                        // `seal` (chặn khi chưa khớp hoặc đang ghi) để không
                                        // hiển thị nút "bật" mà bấm không có tác dụng.
                                        <Button variant=ButtonVariant::Primary on_click=seal>
                                            {move || if sealing.get() { "Đang ghi…" } else { "Đóng kiện" }}
                                        </Button>
                                    </div>

                                    // Ô quét: mobile là thanh cố định ở dưới cùng để
                                    // tay quét không phải tìm lại; desktop là ô nhập
                                    // bình thường cuối khối. `-mx-4` để viền kẻ chạy
                                    // đúng mép khối như các bảng (xem `DataTable`).
                                    <div class="sticky bottom-0 -mx-4 border-t border-line bg-surface px-4 pt-2 pb-4 lg:static lg:mx-0 lg:border-t-0 lg:bg-transparent lg:px-0 lg:pt-0 lg:pb-0">
                                        <label for="pack-sku" class="text-[12px] font-medium text-ink-soft">
                                            "Mã SKU trên kiện"
                                        </label>
                                        // `Input` chưa có prop `autofocus`; viết thủ công
                                        // giống hệt class để tay quét gõ liền sau khi chọn đơn.
                                        <input
                                            id="pack-sku"
                                            type="text"
                                            autofocus
                                            class="mt-1.5 h-11 w-full rounded-[9px] border border-line bg-surface px-3.5 text-[14px] text-ink outline-none placeholder:text-ink-faint transition-colors focus:border-accent focus:ring-2 focus:ring-accent/15"
                                            value=sku.get()
                                            placeholder="SP-ARO-001"
                                            disabled=sealing.get()
                                            on:input=move |event| {
                                                set_sku.set(event_target_value(&event));
                                                set_verdict.set(None);
                                            }
                                        />
                                    </div>
                                </div>
                            }
                            .into_any()
                        }
                    }}

                    // Kết quả đối chiếu: màu theo verdict; lỗi dùng đất nung.
                    {move || {
                        if let Some(message) = message.get() {
                            return view! {
                                <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                            }
                            .into_any();
                        }
                        if let Some(verdict_now) = verdict.get() {
                            let tone = match verdict_now {
                                ScanVerdict::Match => StatusTone::Success,
                                ScanVerdict::Mismatch => StatusTone::Danger,
                                ScanVerdict::MissingExpected => StatusTone::Warning,
                            };
                            let text = notice.get().unwrap_or_default();
                            return view! { <PartialBanner tone=tone>{text}</PartialBanner> }
                                .into_any();
                        }
                        ().into_any()
                    }}

                    // Ghi chú phụ: đơn chưa có dòng hàng hoặc đã ghi nhận xong.
                    {move || {
                        notice
                            .get()
                            .filter(|_| verdict.get().is_none() && message.get().is_none())
                            .map(|value| {
                                view! {
                                    <p class="mt-3 text-[11px] leading-5 text-ink-soft">{value}</p>
                                }
                            })
                    }}
                </Panel>
            </div>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_matches_case_insensitively_and_trims() {
        assert_eq!(
            compare_scan(Some("SP-ARO-001"), " sp-aro-001 "),
            ScanVerdict::Match
        );
    }

    #[test]
    fn scan_reports_mismatch() {
        assert_eq!(
            compare_scan(Some("SP-ARO-001"), "SP-QUA-002"),
            ScanVerdict::Mismatch
        );
    }

    #[test]
    fn order_without_items_never_matches() {
        assert_eq!(compare_scan(None, ""), ScanVerdict::MissingExpected);
        assert_eq!(
            compare_scan(None, "SP-ARO-001"),
            ScanVerdict::MissingExpected
        );
    }

    #[test]
    fn expected_sku_reads_nested_product() {
        let order = json!({ "items": [{ "product": { "sku": "SP-GIA-003" } }] });
        assert_eq!(expected_sku(&order).as_deref(), Some("SP-GIA-003"));
    }

    #[test]
    fn expected_sku_skips_empty_rows() {
        let order = json!({ "items": [{ "product": { "sku": "" } }, { "sku": "SP-NON-005" }] });
        assert_eq!(expected_sku(&order).as_deref(), Some("SP-NON-005"));
        assert_eq!(expected_sku(&json!({ "items": [] })), None);
    }
}
