//! Tải đơn lên Customer Portal.
//!
//! Dán nội dung CSV (hoặc nội dung file .csv) rồi gửi từng dòng qua
//! `POST /client/orders`. Backend tự sinh mã vận đơn và gắn `clientId` theo tài
//! khoản, nên FE không gửi hai trường đó.
//!
//! Hai đường tải lên:
//! - **File CSV/Excel**: gửi thẳng `POST /client/orders/bulk-upload` dạng
//!   multipart, backend đọc `.csv` và `.xlsx` rồi trả số dòng thành công.
//! - **Dán CSV**: đọc và kiểm từng dòng ở client, rồi tạo từng đơn qua
//!   `POST /client/orders`. Đường này hữu ích khi không có file trong tay, và
//!   báo đúng dòng hỏng thay vì làm hỏng cả lô.

use js_sys::wasm_bindgen::JsCast;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::json;
use serde_json::Value;

use shared::api;
use shared::auth::Portal;
use ui::{Button, ButtonVariant, EditorialPageHeader, EditorialSection, EmptyNote};

/// Một dòng CSV đã đọc. `line` để báo lỗi đúng vị trí trong file.
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub line: usize,
    pub recipient_name: String,
    pub recipient_phone: String,
    pub recipient_address: String,
    pub client_order_ref: String,
    pub cod_amount: f64,
    pub shipping_fee: f64,
}

fn normalize_header(value: &str) -> String {
    value
        .trim()
        .trim_matches('"')
        .to_lowercase()
        .replace(['_', ' '], "")
}

/// Tách một dòng CSV có hỗ trợ trường trong ngoặc kép và `""` escape.
pub fn split_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '"' if quoted && chars.peek() == Some(&'"') => {
                current.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => {
                fields.push(current.trim().to_string());
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    fields.push(current.trim().to_string());
    fields
}

fn number(value: &str) -> f64 {
    value
        .trim()
        .replace(['.', ','], "")
        .parse::<f64>()
        .unwrap_or(0.0)
}

/// Đọc CSV. Trả lỗi có số dòng thay vì im lặng bỏ dòng thiếu.
pub fn parse_csv(text: &str) -> Result<Vec<Draft>, String> {
    let mut lines = text
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty());
    let Some((_, header_line)) = lines.next() else {
        return Err("Nội dung CSV đang trống.".to_string());
    };
    let headers: Vec<String> = split_line(header_line)
        .into_iter()
        .map(|header| normalize_header(&header))
        .collect();

    let index_of = |names: &[&str]| -> Option<usize> {
        headers
            .iter()
            .position(|header| names.contains(&header.as_str()))
    };
    let name = index_of(&["recipientname", "nguoinhan", "ten"])
        .ok_or_else(|| "Thiếu cột recipientName.".to_string())?;
    let phone = index_of(&["recipientphone", "sodienthoai", "phone", "sdt"])
        .ok_or_else(|| "Thiếu cột recipientPhone.".to_string())?;
    let address = index_of(&["recipientaddress", "diachi", "address"])
        .ok_or_else(|| "Thiếu cột recipientAddress.".to_string())?;
    let reference = index_of(&["clientorderref", "madonkhach", "reference"]);
    let cod = index_of(&["codamount", "cod", "tiencod"]);
    let fee = index_of(&["shippingfee", "phivanchuyen", "fee"]);

    let mut drafts = Vec::new();
    for (offset, line) in lines {
        let line_number = offset + 1;
        let fields = split_line(line);
        let read = |index: usize| fields.get(index).map(String::as_str).unwrap_or_default();

        let recipient_name = read(name).to_string();
        let recipient_phone = read(phone).to_string();
        let recipient_address = read(address).to_string();
        if recipient_name.is_empty() || recipient_phone.is_empty() || recipient_address.is_empty() {
            return Err(format!(
                "Dòng {line_number}: thiếu tên, số điện thoại hoặc địa chỉ người nhận."
            ));
        }
        drafts.push(Draft {
            line: line_number,
            recipient_name,
            recipient_phone,
            recipient_address,
            client_order_ref: reference.map(read).unwrap_or_default().to_string(),
            cod_amount: cod.map(read).map(number).unwrap_or(0.0),
            shipping_fee: fee.map(read).map(number).unwrap_or(0.0),
        });
        if drafts.len() > 1000 {
            return Err("Mỗi lần chỉ tải tối đa 1000 đơn.".to_string());
        }
    }

    if drafts.is_empty() {
        return Err("Không có dòng dữ liệu nào sau dòng tiêu đề.".to_string());
    }
    Ok(drafts)
}

#[derive(Debug, Clone, Default)]
struct Outcome {
    total: usize,
    created: usize,
    failed: usize,
    failures: Vec<String>,
}

#[component]
pub fn UploadOrders() -> impl IntoView {
    let (csv, set_csv) = signal(String::new());
    let (loading, set_loading) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (outcome, set_outcome) = signal(Option::<Outcome>::None);

    let submit = Callback::new(move |_: ()| {
        if loading.get_untracked() {
            return;
        }
        let text = csv.get_untracked();
        let drafts = match parse_csv(&text) {
            Ok(drafts) => drafts,
            Err(message) => {
                set_error.set(Some(message));
                return;
            }
        };

        set_loading.set(true);
        set_error.set(None);
        set_outcome.set(None);
        let total = drafts.len();
        spawn_local(async move {
            let mut created = 0;
            let mut failures = Vec::new();
            for draft in &drafts {
                let body = json!({
                    "recipientName": draft.recipient_name,
                    "recipientPhone": draft.recipient_phone,
                    "recipientAddress": draft.recipient_address,
                    "clientOrderRef": draft.client_order_ref,
                    "codAmount": draft.cod_amount,
                    "shippingFee": draft.shipping_fee,
                });
                match api::post(Portal::Customer, "/client/orders", &body).await {
                    Ok(_) => created += 1,
                    Err(err) => failures.push(format!("Dòng {}: {}", draft.line, err.message())),
                }
            }
            set_outcome.set(Some(Outcome {
                total,
                created,
                failed: failures.len(),
                failures,
            }));
            set_loading.set(false);
        });
    });

    // Đọc file người dùng chọn rồi gửi nguyên bytes lên backend. `FileReader`
    // không có trong `web-sys` feature hiện tại nên dùng `Blob::text()` cho CSV;
    // file Excel phải giữ nguyên bytes, gửi qua `array_buffer()`.
    let on_file = Callback::new(move |event: web_sys::Event| {
        let Some(target) = event.target() else {
            return;
        };
        let Some(input) = target.dyn_ref::<web_sys::HtmlInputElement>() else {
            return;
        };
        let Some(files) = input.files() else {
            return;
        };
        let Some(file) = files.get(0) else {
            return;
        };
        let name = file.name();
        let lower = name.to_ascii_lowercase();
        if !(lower.ends_with(".csv") || lower.ends_with(".xlsx")) {
            set_error.set(Some(
                "Chỉ nhận file .csv hoặc .xlsx. File .xls cũ cần lưu lại thành .xlsx.".to_string(),
            ));
            return;
        }

        set_loading.set(true);
        set_error.set(None);
        set_outcome.set(None);
        let content_type = if lower.ends_with(".xlsx") {
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
        } else {
            "text/csv"
        }
        .to_string();

        spawn_local(async move {
            let bytes = match file.array_buffer().await {
                Ok(buffer) => js_sys::Uint8Array::new(&buffer).to_vec(),
                Err(_) => {
                    set_error.set(Some("Không đọc được file đã chọn.".to_string()));
                    set_loading.set(false);
                    return;
                }
            };

            match api::post_file(
                Portal::Customer,
                "/client/orders/bulk-upload",
                "file",
                &name,
                &content_type,
                &bytes,
            )
            .await
            {
                Ok(result) => {
                    let total = result
                        .get("total")
                        .and_then(serde_json::Value::as_i64)
                        .unwrap_or(0);
                    let success = result
                        .get("success")
                        .and_then(serde_json::Value::as_i64)
                        .unwrap_or(0);
                    let failed = result
                        .get("failed")
                        .and_then(serde_json::Value::as_i64)
                        .unwrap_or(0);
                    let rows = result
                        .get("errors")
                        .and_then(serde_json::Value::as_array)
                        .map(|items| {
                            items
                                .iter()
                                .map(|item| {
                                    let line = item
                                        .get("row")
                                        .and_then(serde_json::Value::as_i64)
                                        .unwrap_or(0);
                                    let message = item
                                        .get("message")
                                        .and_then(Value::as_str)
                                        .unwrap_or_default()
                                        .to_string();
                                    format!("Dòng {line}: {message}")
                                })
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    set_outcome.set(Some(Outcome {
                        total: total.max(0) as usize,
                        created: success.max(0) as usize,
                        failed: failed.max(0) as usize,
                        failures: rows,
                    }));
                }
                Err(err) => set_error.set(Some(err.message())),
            }
            set_loading.set(false);
        });
    });

    view! {
        <section class="py-2">
            <EditorialPageHeader
                eyebrow="KHÁCH HÀNG · ĐƠN HÀNG"
                title="Tải đơn lên"
                description="Chọn file .csv/.xlsx hoặc dán CSV. Tên, số điện thoại và địa chỉ người nhận là bắt buộc."
            />

            <div class="mt-6 grid max-w-3xl gap-6">
                <EditorialSection title="Tải file">
                    <label class="inline-flex cursor-pointer items-center gap-3 rounded-md border border-dashed border-line-strong px-4 py-2.5 text-[12px] font-medium text-ink-soft hover:bg-surface-alt">
                        <span>"Chọn file CSV/Excel"</span>
                        <input
                            type="file"
                            accept=".csv,.xlsx,text/csv,application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
                            class="sr-only"
                            disabled=loading.get()
                            on:change=move |event| on_file.run(event)
                        />
                    </label>
                    <p class="mt-2 text-[11px] text-ink-faint">
                        "Tối đa 1.000 đơn mỗi lần. File Excel cần có dòng tiêu đề ở sheet đầu."
                    </p>
                </EditorialSection>
                <EditorialSection title="Hoặc dán CSV">
                    <p class="mb-3 text-[12px] leading-5 text-ink-soft">
                        "Dòng tiêu đề cần có "
                        <code class="inline-block rounded-sm bg-surface-alt px-1 py-0.5 font-mono text-[11px] text-ink">
                            "recipientName, recipientPhone, recipientAddress"
                        </code>
                        ". Có thể thêm "
                        <code class="inline-block rounded-sm bg-surface-alt px-1 py-0.5 font-mono text-[11px] text-ink">
                            "clientOrderRef, codAmount, shippingFee"
                        </code>
                        "."
                    </p>
                    <textarea
                        class="h-48 w-full rounded-md border border-line bg-surface p-3 font-mono text-[11px] leading-5 text-ink outline-none placeholder:text-ink-faint focus:border-accent focus:ring-2 focus:ring-accent/15"
                        placeholder="recipientName,recipientPhone,recipientAddress,codAmount\nNguyễn Thị Lan,0901234567,12 Lê Lợi Quận 1,1250000"
                        prop:value=move || csv.get()
                        on:input=move |event| set_csv.set(event_target_value(&event))
                    ></textarea>

                    <div class="mt-3 flex flex-wrap items-center gap-3">
                        <Button
                            variant=ButtonVariant::Primary
                            disabled=loading.get()
                            on_click=submit
                        >
                            {move || if loading.get() { "Đang tải lên…" } else { "Tải đơn lên" }}
                        </Button>
                        <a href="/client/orders" class="text-[12px] font-medium text-ink-soft hover:text-ink">
                            "Về danh sách đơn"
                        </a>
                    </div>
                </EditorialSection>

                {move || error.get().map(|message| view! {
                    <EmptyNote><span class="text-danger">{message}</span></EmptyNote>
                })}

                {move || outcome.get().map(|result| {
                    let summary = if result.failed > 0 {
                        format!(
                            "Đã tạo {} / {} đơn, {} dòng lỗi.",
                            result.created, result.total, result.failed
                        )
                    } else {
                        format!("Đã tạo {} / {} đơn.", result.created, result.total)
                    };
                    let failures = result.failures.clone();
                    view! {
                        <EditorialSection title="Kết quả">
                            <p class="text-[12px] font-medium text-ink">{summary}</p>
                            {if failures.is_empty() {
                                view! {
                                    <p class="mt-2 text-[12px] text-ink-soft">
                                        "Tất cả đơn đã vào hàng chờ xử lý. "
                                        <a href="/client/orders" class="text-accent underline decoration-accent/30 underline-offset-2">
                                            "Xem danh sách"
                                        </a>
                                    </p>
                                }.into_any()
                            } else {
                                view! {
                                    <ul class="mt-3 divide-y divide-line border-y border-line">
                                        {failures.into_iter().map(|message| view! {
                                            <li class="py-2 text-[11px] text-danger">{message}</li>
                                        }).collect_view()}
                                    </ul>
                                }.into_any()
                            }}
                        </EditorialSection>
                    }
                })}
            </div>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_header_and_quoted_fields() {
        let csv = "recipientName,recipientPhone,recipientAddress,codAmount\n\
                   \"Nguyễn Thị Lan\",0901234567,\"12 Lê Lợi, Quận 1\",1250000";
        let drafts = parse_csv(csv).expect("csv hợp lệ");
        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0].recipient_name, "Nguyễn Thị Lan");
        assert_eq!(drafts[0].recipient_address, "12 Lê Lợi, Quận 1");
        assert_eq!(drafts[0].cod_amount, 1_250_000.0);
    }

    #[test]
    fn accepts_snake_case_headers() {
        let csv = "recipient_name,recipient_phone,recipient_address\nLan,0901,12 Lê Lợi";
        assert_eq!(parse_csv(csv).expect("hợp lệ").len(), 1);
    }

    #[test]
    fn missing_required_column_is_an_error() {
        let csv = "recipientName,recipientPhone\nLan,0901";
        assert!(parse_csv(csv).is_err());
    }

    #[test]
    fn missing_recipient_value_names_the_line() {
        let csv = "recipientName,recipientPhone,recipientAddress\nLan,,12 Lê Lợi";
        let error = parse_csv(csv).expect_err("phải lỗi");
        assert!(error.contains("Dòng 2"), "{error}");
    }

    #[test]
    fn empty_input_is_an_error() {
        assert!(parse_csv("").is_err());
    }

    #[test]
    fn header_only_is_an_error() {
        assert!(parse_csv("recipientName,recipientPhone,recipientAddress").is_err());
    }
}
