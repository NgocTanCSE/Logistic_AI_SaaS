//! Trạm đóng gói: chọn đơn trong hàng chờ, quét SKU, đối chiếu rồi chốt kiện.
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
use shared::format::{format_currency, format_datetime};
use ui::{
    Button, ButtonVariant, EditorialPageHeader, EditorialSection, EmptyNote, Input, StatusLabel,
    Table, TableState,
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
        set_sku.set(String::new());
        set_selected.set(Some(row));
        // Nạp chi tiết để có dòng hàng; lỗi thì hiện thông điệp chứ không chặn
        // hoàn toàn việc xem đơn.
        spawn_local(async move {
            match api::get(Portal::Pack, &format!("/orders/track/{code}")).await {
                Ok(detail) => {
                    if let Some(expected) = expected_sku(&detail) {
                        set_notice.set(Some(format!("SKU dự kiến cho đơn: {expected}")));
                    } else {
                        set_notice.set(Some(
                            "Đơn chưa có dòng hàng nên không đối chiếu được SKU.".to_string(),
                        ));
                    }
                }
                Err(err) => set_notice.set(Some(format!(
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
                    set_notice.set(None);
                    set_message.set(Some("Đã ghi nhận đóng kiện.".to_string()));
                    load_queue();
                }
                Err(err) => set_message.set(Some(err.message())),
            }
            set_sealing.set(false);
        });
    });

    view! {
        <section class="py-2">
            <EditorialPageHeader
                eyebrow="TRẠM ĐÓNG GÓI"
                title="Hàng chờ đóng gói"
                description="Chọn đơn, quét SKU đối chiếu rồi ghi nhận kiện."
            />

            <div class="mt-6 grid gap-6 lg:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
                <EditorialSection title="Hàng chờ">
                    <Table columns=vec![
                        ui::Column::from_lg("Mã vận đơn"),
                        ui::Column::always("Người nhận"),
                        ui::Column::from_sm("COD"),
                        ui::Column::from_lg("Ngày tạo"),
                        ui::Column::always(""),
                    ]
                    >
                        <TableState
                            col_span=5
                            loading=Signal::derive(move || loading.get())
                            empty=Signal::derive(move || !loading.get() && orders.get().is_empty())
                            error=Signal::derive(move || error.get().unwrap_or_default())
                            empty_title="Không có đơn chờ đóng gói"
                            empty_description="Đơn sẽ xuất hiện sau khi kho soạn xong."
                            on_retry=reload
                        >
                            {move || orders.get().into_iter().map(|row| {
                                let code = text(&row, "trackingCode");
                                let recipient = text(&row, "recipientName");
                                let cod = format_currency(row.get("codAmount").and_then(Value::as_f64).unwrap_or(0.0));
                                let created = format_datetime(&text(&row, "createdAt"));
                                let row_for_pick = row.clone();
                                let is_selected = selected.get()
                                    .as_ref()
                                    .map(|current| text(current, "id") == text(&row, "id"))
                                    .unwrap_or(false);
                                let tone = if is_selected { "bg-surface-alt" } else { "" };
                                view! {
                                    <tr class=format!("h-9 hover:bg-surface-alt/60 {tone}")>
                                        <td class="hidden px-3 font-mono text-[11px] text-ink lg:table-cell first:pl-0">{code}</td>
                                        <td class="px-3 text-[12px] text-ink-soft">{recipient}</td>
                                        <td class="hidden px-3 tabular-nums text-ink sm:table-cell">{cod}</td>
                                        <td class="hidden px-3 tabular-nums text-[10px] text-ink-faint lg:table-cell">{created}</td>
                                        <td class="px-3 text-right last:pr-0">
                                            <button
                                                type="button"
                                                class="text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2"
                                                on:click=move |_| pick.run(row_for_pick.clone())
                                            >
                                                {if is_selected { "Đang chọn" } else { "Chọn" }}
                                            </button>
                                        </td>
                                    </tr>
                                }
                            }).collect_view()}
                        </TableState>
                    </Table>
                </EditorialSection>

                <EditorialSection title="Quét và đóng kiện">
                    {move || match selected.get() {
                        None => view! {
                            <EmptyNote>"Chọn một đơn ở cột bên trái để bắt đầu."</EmptyNote>
                        }.into_any(),
                        Some(order) => {
                            let tracking = text(&order, "trackingCode");
                            let recipient = text(&order, "recipientName");
                            let status = text(&order, "status");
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
                                            <dd><StatusLabel tone=ui::order_status_tone(&status)>{ui::order_status_label(&status)}</StatusLabel></dd>
                                        </div>
                                    </dl>

                                    <Input
                                        id="pack-sku"
                                        label="Mã SKU trên kiện"
                                        value=sku.get()
                                        placeholder="SP-ARO-001"
                                        disabled=sealing.get()
                                        on_input=Callback::new(move |value: String| {
                                            set_sku.set(value);
                                            set_verdict.set(None);
                                        })
                                    />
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
                                        >"Đối chiếu"</Button>
                                        // Nút không tự disable: `Button` nhận `bool` chứ
                                        // không nhận signal, nên trạng thái được kiểm trong
                                        // `seal` (chặn khi chưa khớp hoặc đang ghi) để không
                                        // hiển thị nút "bật" mà bấm không có tác dụng.
                                        <Button
                                            variant=ButtonVariant::Primary
                                            on_click=seal
                                        >
                                            {move || if sealing.get() { "Đang ghi…" } else { "Đóng kiện" }}
                                        </Button>
                                    </div>
                                </div>
                            }.into_any()
                        }
                    }}

                    {move || notice.get().map(|value| view! {
                        <p class="mt-3 text-[11px] text-ink-soft">{value}</p>
                    })}
                    {move || message.get().map(|value| view! {
                        <p role="alert" class="mt-3 border-l-2 border-danger py-1 pl-3 text-[11px] text-danger">{value}</p>
                    })}
                </EditorialSection>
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
