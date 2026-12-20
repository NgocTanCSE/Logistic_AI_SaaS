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

//! Tạo đơn mới cho khách hàng doanh nghiệp — chế độ LÀM.
//!
//! `POST /client/orders` đã có handler (`tenant_client.rs::create_order`) nhưng
//! cổng khách hàng chỉ có hai màn đọc (danh sách, tải CSV): khách muốn tạo một
//! đơn lẻ phải gọi API tay. Trang này bù đúng phần đó, gửi đúng năm trường
//! backend nhận: mã tham chiếu, người nhận, điện thoại, địa chỉ, COD và phí.
//!
//! Không tự sinh `trackingCode`: backend sinh mã `TRK-…` và trả về; hiện lại mã
//! thật để người dùng tra cứu được ngay.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use shared::api;
use shared::auth::Portal;
use ui::{Button, ButtonVariant, Input, PageBar, Panel, PartialBanner, StatusTone};

/// Số tiền từ ô nhập: bỏ dấu phân cách nghìn người dùng hay gõ.
/// Chuỗi rỗng → `None` (backend mặc định 0), chuỗi hỏng → `Err`.
fn parse_amount(raw: &str) -> Result<Option<f64>, String> {
    let cleaned = raw.trim().replace(['.', ',', ' '], "");
    if cleaned.is_empty() {
        return Ok(None);
    }
    match cleaned.parse::<f64>() {
        Ok(value) if value.is_finite() && value >= 0.0 => Ok(Some(value)),
        _ => Err("Số tiền phải là số không âm.".to_string()),
    }
}

#[component]
pub fn CreateOrder() -> impl IntoView {
    let (reference, set_reference) = signal(String::new());
    let (name, set_name) = signal(String::new());
    let (phone, set_phone) = signal(String::new());
    let (address, set_address) = signal(String::new());
    let (cod, set_cod) = signal(String::new());
    let (fee, set_fee) = signal(String::new());
    let (busy, set_busy) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (created, set_created) = signal(None::<(String, String)>);

    let submit = Callback::new(move |_: ()| {
        if busy.get_untracked() {
            return;
        }
        let name_value = name.get_untracked().trim().to_string();
        let phone_value = phone.get_untracked().trim().to_string();
        let address_value = address.get_untracked().trim().to_string();
        if name_value.is_empty() || phone_value.is_empty() || address_value.is_empty() {
            set_error.set(Some(
                "Tên, số điện thoại và địa chỉ người nhận là bắt buộc.".to_string(),
            ));
            return;
        }

        let cod_value = match parse_amount(&cod.get_untracked()) {
            Ok(value) => value,
            Err(message) => {
                set_error.set(Some(format!("COD: {message}")));
                return;
            }
        };
        let fee_value = match parse_amount(&fee.get_untracked()) {
            Ok(value) => value,
            Err(message) => {
                set_error.set(Some(format!("Phí vận chuyển: {message}")));
                return;
            }
        };

        let reference_value = reference.get_untracked().trim().to_string();
        set_busy.set(true);
        set_error.set(None);
        set_created.set(None);

        spawn_local(async move {
            let mut body = json!({
                "recipientName": name_value,
                "recipientPhone": phone_value,
                "recipientAddress": address_value,
            });
            if !reference_value.is_empty() {
                body["clientOrderRef"] = Value::String(reference_value);
            }
            if let Some(value) = cod_value {
                body["codAmount"] = json!(value);
            }
            if let Some(value) = fee_value {
                body["shippingFee"] = json!(value);
            }

            match api::post(Portal::Customer, "/client/orders", &body).await {
                Ok(value) => {
                    let code = value
                        .get("trackingCode")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let id = value
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    set_created.set(Some((code, id)));
                    // Xoá nội dung đơn vừa gửi để tránh tạo trùng lần hai.
                    set_reference.set(String::new());
                    set_name.set(String::new());
                    set_phone.set(String::new());
                    set_address.set(String::new());
                    set_cod.set(String::new());
                    set_fee.set(String::new());
                }
                Err(err) => set_error.set(Some(err.message())),
            }
            set_busy.set(false);
        });
    });

    view! {
        <section class="py-2">
            <PageBar
                eyebrow="KHÁCH HÀNG · TẠO ĐƠN"
                title="Tạo đơn mới"
                description="Nhập thông tin người nhận; hệ thống cấp mã vận đơn ngay khi lưu."
            />

            <div class="mt-5 max-w-2xl space-y-3">
                <Panel title="Thông tin người nhận" label="BẮT BUỘC">
                    <div class="sl-stagger grid gap-4 sm:grid-cols-2">
                        <Input
                            id="order-name"
                            label="Tên người nhận"
                            value=name.get()
                            placeholder="Nguyễn Văn A"
                            disabled=busy.get_untracked()
                            on_input=Callback::new(move |value| set_name.set(value))
                        />
                        <Input
                            id="order-phone"
                            label="Số điện thoại"
                            value=phone.get()
                            placeholder="09xx xxx xxx"
                            disabled=busy.get_untracked()
                            on_input=Callback::new(move |value| set_phone.set(value))
                        />
                        <div class="sm:col-span-2">
                            <Input
                                id="order-address"
                                label="Địa chỉ giao"
                                value=address.get()
                                placeholder="Số nhà, đường, phường, quận, tỉnh"
                                disabled=busy.get_untracked()
                                on_input=Callback::new(move |value| set_address.set(value))
                            />
                        </div>
                    </div>
                </Panel>

                <Panel title="Thông tin đơn" label="TUỲ CHỌN">
                    <div class="sl-stagger grid gap-3 sm:grid-cols-3">
                        <Input
                            id="order-ref"
                            label="Mã tham chiếu của bạn"
                            value=reference.get()
                            placeholder="PO-2026-001"
                            disabled=busy.get_untracked()
                            on_input=Callback::new(move |value| set_reference.set(value))
                        />
                        <Input
                            id="order-cod"
                            label="Tiền thu hộ (VND)"
                            value=cod.get()
                            placeholder="0"
                            disabled=busy.get_untracked()
                            on_input=Callback::new(move |value| set_cod.set(value))
                        />
                        <Input
                            id="order-fee"
                            label="Phí vận chuyển (VND)"
                            value=fee.get()
                            placeholder="0"
                            disabled=busy.get_untracked()
                            on_input=Callback::new(move |value| set_fee.set(value))
                        />
                    </div>
                </Panel>

                {move || error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                })}

                {move || created.get().map(|(code, id)| {
                    if code.is_empty() {
                        return view! {
                            <PartialBanner tone=StatusTone::Success>
                                "Đã tạo đơn."
                            </PartialBanner>
                        }.into_any();
                    }
                    view! {
                        <PartialBanner tone=StatusTone::Success>
                            <span>"Đã tạo đơn " <span class="font-mono">{code.clone()}</span>". "</span>
                            <a
                                class="font-medium underline decoration-success/30 underline-offset-2"
                                href=Portal::Customer.href(&format!("/orders/{id}"))
                            >
                                "Mở chi tiết"
                            </a>
                        </PartialBanner>
                    }.into_any()
                })}

                <div class="flex items-center gap-3">
                    <Button
                        variant=ButtonVariant::Primary
                        disabled=busy.get_untracked()
                        on_click=submit
                    >
                        "Lưu đơn"
                    </Button>
                    <a
                        class="text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2"
                        href=Portal::Customer.href("/orders/upload")
                    >
                        "Tải nhiều đơn bằng CSV"
                    </a>
                </div>
            </div>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::parse_amount;

    #[test]
    fn parse_amount_accepts_common_vietnamese_grouping() {
        assert_eq!(parse_amount("1.250.000"), Ok(Some(1_250_000.0)));
        assert_eq!(parse_amount("1,250,000"), Ok(Some(1_250_000.0)));
        assert_eq!(parse_amount(" 500000 "), Ok(Some(500_000.0)));
        assert_eq!(parse_amount("0"), Ok(Some(0.0)));
    }

    #[test]
    fn parse_amount_treats_blank_as_absent() {
        // Rỗng nghĩa là "không khai", không phải 0: backend mặc định 0 và
        // không cần FE gửi khoá rỗng.
        assert_eq!(parse_amount(""), Ok(None));
        assert_eq!(parse_amount("   "), Ok(None));
    }

    #[test]
    fn parse_amount_rejects_junk_and_negatives() {
        assert!(parse_amount("abc").is_err());
        assert!(parse_amount("-5").is_err());
    }
}
