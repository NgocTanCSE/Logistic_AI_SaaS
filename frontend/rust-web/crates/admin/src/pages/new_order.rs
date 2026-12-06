//! Tạo đơn mới (Super Admin).
//!
//! `POST /orders` bắt buộc ít nhất một dòng hàng, nên form phải chọn sản phẩm
//! thật từ `/products` thay vì gửi đơn rỗng. Nhờ vậy đơn tạo ra dùng được ngay
//! cho soạn hàng, không phải sửa lại sau.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use shared::api;
use shared::auth::Portal;
use ui::{Button, ButtonVariant, EditorialPageHeader, EditorialSection, Input, Select};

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

/// Parse tiền người dùng gõ: chấp nhận `1.250.000` và `1250000`.
pub fn parse_money(raw: &str) -> Result<f64, String> {
    let cleaned = raw.trim().replace(['.', ',', ' '], "");
    if cleaned.is_empty() {
        return Ok(0.0);
    }
    match cleaned.parse::<f64>() {
        Ok(value) if value.is_finite() && value >= 0.0 => Ok(value),
        _ => Err("Số tiền phải là số không âm.".to_string()),
    }
}

#[component]
pub fn NewOrder() -> impl IntoView {
    let (products, set_products) = signal(Vec::<Value>::new());
    let (sku, set_sku) = signal(String::new());
    let (quantity, set_quantity) = signal("1".to_string());
    let (name, set_name) = signal(String::new());
    let (phone, set_phone) = signal(String::new());
    let (address, set_address) = signal(String::new());
    let (reference, set_reference) = signal(String::new());
    let (cod, set_cod) = signal(String::new());
    let (fee, set_fee) = signal(String::new());
    let (saving, set_saving) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (notice, set_notice) = signal(None::<String>);

    spawn_local(async move {
        match api::get(Portal::Admin, "/products?limit=200").await {
            Ok(value) => {
                let list = rows_of(&value);
                if let Some(first) = list
                    .first()
                    .and_then(|row| row.get("sku"))
                    .and_then(Value::as_str)
                {
                    set_sku.set(first.to_string());
                }
                set_products.set(list);
            }
            Err(err) => set_error.set(Some(format!(
                "Không tải được danh mục sản phẩm: {}",
                err.message()
            ))),
        }
    });

    let submit = Callback::new(move |_: ()| {
        if saving.get_untracked() {
            return;
        }
        let name_value = name.get_untracked().trim().to_string();
        let phone_value = phone.get_untracked().trim().to_string();
        let address_value = address.get_untracked().trim().to_string();
        let sku_value = sku.get_untracked();
        if name_value.is_empty() || phone_value.is_empty() || address_value.is_empty() {
            set_error.set(Some(
                "Người nhận, số điện thoại và địa chỉ là bắt buộc.".to_string(),
            ));
            return;
        }
        if sku_value.is_empty() {
            set_error.set(Some("Chọn một sản phẩm cho dòng hàng.".to_string()));
            return;
        }
        let quantity_value = match quantity.get_untracked().trim().parse::<i64>() {
            Ok(value) if value >= 1 => value,
            _ => {
                set_error.set(Some("Số lượng phải là số nguyên từ 1.".to_string()));
                return;
            }
        };
        let cod_value = match parse_money(&cod.get_untracked()) {
            Ok(value) => value,
            Err(message) => {
                set_error.set(Some(format!("COD: {message}")));
                return;
            }
        };
        let fee_value = match parse_money(&fee.get_untracked()) {
            Ok(value) => value,
            Err(message) => {
                set_error.set(Some(format!("Phí vận chuyển: {message}")));
                return;
            }
        };

        // Router đã tải `/products` nên tra id theo SKU ở đây, không đoán.
        let Some(product_id) = products
            .get_untracked()
            .iter()
            .find(|row| text(row, "sku") == sku_value)
            .and_then(|row| row.get("id"))
            .and_then(Value::as_str)
            .map(str::to_string)
        else {
            set_error.set(Some(format!("Không tìm thấy sản phẩm {sku_value}.")));
            return;
        };

        let body = json!({
            "clientOrderRef": reference.get_untracked().trim(),
            "recipientName": name_value,
            "recipientPhone": phone_value,
            "recipientAddress": address_value,
            "codAmount": cod_value,
            "shippingFee": fee_value,
            "items": [{ "productId": product_id, "quantity": quantity_value }],
        });

        set_saving.set(true);
        set_error.set(None);
        set_notice.set(None);
        spawn_local(async move {
            match api::post(Portal::Admin, "/orders", &body).await {
                Ok(order) => {
                    let code = text(&order, "trackingCode");
                    set_notice.set(Some(if code.is_empty() {
                        "Đã tạo đơn.".to_string()
                    } else {
                        format!("Đã tạo đơn {code}.")
                    }));
                    set_name.set(String::new());
                    set_phone.set(String::new());
                    set_address.set(String::new());
                    set_reference.set(String::new());
                    set_cod.set(String::new());
                    set_fee.set(String::new());
                }
                Err(err) => set_error.set(Some(err.message())),
            }
            set_saving.set(false);
        });
    });

    let product_options = move || {
        products
            .get()
            .into_iter()
            .map(|row| {
                let sku = text(&row, "sku");
                let label = format!("{sku} · {}", text(&row, "name"));
                (sku, label)
            })
            .collect::<Vec<_>>()
    };

    view! {
        <section class="py-2">
            <EditorialPageHeader
                eyebrow="NỀN TẢNG · ĐƠN HÀNG"
                title="Tạo đơn"
                description="Nhập người nhận và chọn sản phẩm. Mã vận đơn do hệ thống sinh."
            />

            <div class="mt-6 max-w-3xl">
                <EditorialSection title="Thông tin đơn">
                    <form class="grid gap-3 sm:grid-cols-2" on:submit=move |event| {
                        event.prevent_default();
                        submit.run(());
                    }>
                        <Input
                            id="order-name"
                            label="Người nhận"
                            value=name.get()
                            placeholder="Nguyễn Thị Lan"
                            disabled=saving.get()
                            on_input=Callback::new(move |value: String| set_name.set(value))
                        />
                        <Input
                            id="order-phone"
                            label="Số điện thoại"
                            value=phone.get()
                            placeholder="0901234567"
                            disabled=saving.get()
                            on_input=Callback::new(move |value: String| set_phone.set(value))
                        />
                        <div class="sm:col-span-2">
                            <Input
                                id="order-address"
                                label="Địa chỉ"
                                value=address.get()
                                placeholder="12 Lê Lợi, Quận 1, TP.HCM"
                                disabled=saving.get()
                                on_input=Callback::new(move |value: String| set_address.set(value))
                            />
                        </div>
                        <Input
                            id="order-ref"
                            label="Mã đơn của khách"
                            value=reference.get()
                            placeholder="PO-2026-0001"
                            disabled=saving.get()
                            on_input=Callback::new(move |value: String| set_reference.set(value))
                        />
                        <div class="flex flex-col gap-1">
                            <span class="text-[11px] font-medium text-ink-soft">"Sản phẩm"</span>
                            {move || {
                                let options = product_options();
                                if options.is_empty() {
                                    return view! {
                                        <p class="text-[11px] text-ink-faint">
                                            "Chưa có sản phẩm — thêm SKU trước khi tạo đơn."
                                        </p>
                                    }.into_any();
                                }
                                view! {
                                    <Select
                                        id="order-sku"
                                        label=""
                                        value=sku.get()
                                        options=options
                                        on_change=Callback::new(move |value: String| set_sku.set(value))
                                    />
                                }.into_any()
                            }}
                        </div>
                        <Input
                            id="order-qty"
                            label="Số lượng"
                            type_="number"
                            value=quantity.get()
                            disabled=saving.get()
                            on_input=Callback::new(move |value: String| set_quantity.set(value))
                        />
                        <Input
                            id="order-cod"
                            label="COD (VND)"
                            value=cod.get()
                            placeholder="1250000"
                            disabled=saving.get()
                            on_input=Callback::new(move |value: String| set_cod.set(value))
                        />
                        <Input
                            id="order-fee"
                            label="Phí vận chuyển (VND)"
                            value=fee.get()
                            placeholder="22000"
                            disabled=saving.get()
                            on_input=Callback::new(move |value: String| set_fee.set(value))
                        />

                        <div class="sm:col-span-2 flex flex-wrap items-center gap-3 pt-1">
                            <Button variant=ButtonVariant::Primary disabled=saving.get() on_click=submit>
                                {move || if saving.get() { "Đang tạo…" } else { "Tạo đơn" }}
                            </Button>
                            <a href="/admin/orders" class="text-[12px] font-medium text-ink-soft hover:text-ink">
                                "Về danh sách đơn"
                            </a>
                        </div>
                    </form>

                    {move || error.get().map(|message| view! {
                        <p role="alert" class="mt-3 border-l-2 border-danger py-1 pl-3 text-[12px] text-danger">
                            {message}
                        </p>
                    })}
                    {move || notice.get().map(|message| view! {
                        <p class="mt-3 border-l-2 border-accent py-1 pl-3 text-[12px] text-ink">
                            {message}
                            " "
                            <a href="/admin/orders" class="text-accent underline decoration-accent/30 underline-offset-2">
                                "Xem danh sách"
                            </a>
                        </p>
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
    fn money_accepts_thousand_separators() {
        assert_eq!(parse_money("1.250.000"), Ok(1_250_000.0));
        assert_eq!(parse_money("1250000"), Ok(1_250_000.0));
        assert_eq!(parse_money(""), Ok(0.0));
    }

    #[test]
    fn money_rejects_negative_and_text() {
        assert!(parse_money("-1").is_err());
        assert!(parse_money("một triệu").is_err());
    }
}
