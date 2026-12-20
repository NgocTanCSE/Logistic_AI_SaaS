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

//! Upload nhiều đơn (CSV/Excel), đối soát sao kê ngân hàng (CSV), Stripe
//! payment-intent và Stripe webhook.
//!
//! **CSV và Excel:** `.csv` đọc bằng bộ tách RFC 4180 viết tay (không kéo crate
//! `csv`); `.xlsx` đọc bằng `calamine` — thư viện thuần Rust, đọc sheet đầu tiên
//! thành chuỗi, nên cả hai định dạng đi qua cùng một bước kiểm cột. `.xls` nhị phân
//! cũ (BIFF) không dùng `calamine` được ổn định, vẫn trả 400 kèm hướng dẫn xuất
//! `.xlsx`/`.csv`. Không âm thầm coi file Excel là CSV rỗng — người dùng sẽ tưởng
//! đã import thành công.
//!
//! **Stripe:** dùng REST API qua `reqwest` (không cần SDK). Webhook verify chữ
//! ký HMAC-SHA256 đúng chuẩn `v1=` của Stripe trên chuỗi `timestamp.payload`.

use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Multipart, State},
    http::HeaderMap,
    routing::post,
    Json, Router,
};
use domain::Permission;
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;
use sqlx::Postgres;

use crate::{
    auth::AuthUser,
    error::ApiError,
    routes::{
        audit::{self, Entry},
        net::ClientIp,
        support::{guard, tx_of},
    },
    state::AppState,
};

use chrono::Utc;
use infra::TenantTx;
use std::collections::BTreeMap;
use std::time::Duration;

/// Trần số ô mỗi sheet `.xlsx`. Không giới hạn thì một file nén 1 MB giải nén
/// thành bảng khổng lồ (zip bomb) và `calamine` + vòng đổi chuỗi ăn hết RAM.
const MAX_XLSX_CELLS: u64 = 200_000;

/// Trần số dòng mỗi lần đối soát, **tính cả dòng tiêu đề**. Mỗi dòng sinh ra
/// 2 query tuần tự trong cùng transaction; CSV 10 MB ≈ 200k dòng ⇒ 400k query
/// giữ connection rất lâu.
const MAX_RECONCILE_ROWS: usize = 5_000;

pub const PUBLIC_PATHS: &[&str] = &["POST /api/v1/webhooks/stripe"];

pub const PROTECTED_PATHS: &[&str] = &[
    "POST /api/v1/orders/bulk/upload",
    "POST /api/v1/logistics/finance/reconcile",
    "POST /api/v1/tenant/billing/payment-intent",
];

pub fn public_router() -> Router<AppState> {
    Router::new().route("/webhooks/stripe", post(stripe_webhook))
}

pub fn protected_router() -> Router<AppState> {
    // Axum mặc định giới hạn body **2 MB**, trong khi handler cho phép file 10 MB
    // (và multipart thêm overhead). Không nâng trần thì upload 3 MB bị chặn
    // trước khi vào handler với 413 `text/plain` ("Failed to buffer the request
    // body"), nên thông báo "File vượt quá 10MB" không bao giờ chạy tới và UI
    // hiểu nhầm là lỗi mạng. 12 MB để chừa biên multipart.
    const UPLOAD_BODY_LIMIT: usize = 12 * 1024 * 1024;
    Router::new()
        .route("/orders/bulk/upload", post(upload_orders))
        .route("/logistics/finance/reconcile", post(reconcile_statement))
        .route("/tenant/billing/payment-intent", post(payment_intent))
        .layer(DefaultBodyLimit::max(UPLOAD_BODY_LIMIT))
}

const MAX_UPLOAD_BYTES: usize = 10 * 1024 * 1024;

/// Parse một ô tiền viết theo kiểu Việt Nam **hoặc** quốc tế.
///
/// `1.250.000` (ngăn nghìn bằng `.`), `1,250,000` (bằng `,`), `1.250.000,50`
/// và `1,250,000.50` đều phải ra cùng một số. Cách cũ ở luồng upload đơn là
/// `parse::<f64>()` trực tiếp ⇒ `1.250.000` lỗi ⇒ **âm thầm** ghi COD = 0;
/// cách cũ ở luồng đối soát là `replace(['.', ','], "")` ⇒ `1500.50` thành
/// `150050`. Hai lỗi ngược nhau, nên gom một hàm để hai đường xử lý tiền khớp.
///
/// Quy tắc: chỉ nhóm 3 chữ số mới là dấu ngăn nghìn; dấu phân cách cuối cùng
/// đứng trước 1–2 chữ số là dấu thập phân.
fn parse_money(raw: &str) -> Option<f64> {
    let trimmed = raw.trim().trim_matches('"').trim();
    if trimmed.is_empty() {
        return None;
    }
    let negative = trimmed.starts_with('-');
    let digits: String = trimmed
        .chars()
        .filter(|ch| ch.is_ascii_digit() || *ch == '.' || *ch == ',')
        .collect();
    if digits.is_empty() || !digits.chars().any(|ch| ch.is_ascii_digit()) {
        return None;
    }

    let last_dot = digits.rfind('.');
    let last_comma = digits.rfind(',');
    let decimal_pos = match (last_dot, last_comma) {
        (Some(dot), Some(comma)) => Some(dot.max(comma)),
        (Some(dot), None) => Some(dot),
        (None, Some(comma)) => Some(comma),
        (None, None) => None,
    };

    // Chỉ coi là dấu thập phân khi phía sau có 1–2 chữ số; 3 chữ số là nhóm nghìn.
    let decimal = decimal_pos.filter(|pos| {
        let after = &digits[pos + 1..];
        !after.is_empty() && after.len() <= 2 && after.chars().all(|ch| ch.is_ascii_digit())
    });

    let (integer_part, fraction_part) = match decimal {
        Some(pos) => (&digits[..pos], &digits[pos + 1..]),
        None => (&digits[..], ""),
    };
    let integer_digits: String = integer_part.chars().filter(char::is_ascii_digit).collect();
    if integer_digits.is_empty() {
        return None;
    }

    let mut assembled = integer_digits;
    if !fraction_part.is_empty() {
        assembled.push('.');
        assembled.push_str(fraction_part);
    }
    let value: f64 = assembled.parse().ok()?;
    if !value.is_finite() {
        return None;
    }
    Some(if negative { -value } else { value })
}

/// Đọc một file từ multipart, giới hạn 10MB (như Nest `MAX_FILE_SIZE`).
async fn read_file(multipart: &mut Multipart, field: &str) -> Result<(String, Vec<u8>), ApiError> {
    while let Some(part) = multipart
        .next_field()
        .await
        .map_err(|_| ApiError::BadRequest("multipart không hợp lệ.".to_string()))?
    {
        if part.name() != Some(field) {
            continue;
        }

        let file_name = part.file_name().unwrap_or_default().to_string();
        let bytes = part
            .bytes()
            .await
            .map_err(|_| ApiError::BadRequest("không đọc được file.".to_string()))?;

        if bytes.len() > MAX_UPLOAD_BYTES {
            return Err(ApiError::BadRequest("File vượt quá 10MB.".to_string()));
        }

        return Ok((file_name, bytes.to_vec()));
    }

    Err(ApiError::BadRequest("Thiếu file tải lên.".to_string()))
}

/// Đuôi file tải lên có thuộc nhóm đọc được không. Chỉ `.xls` (BIFF cũ) bị từ
/// chối vì `calamine` không đọc ổn định trên mọi biến thể; đổi sang `.xlsx`.
fn check_extension(file_name: &str) -> Result<(), ApiError> {
    let lower = file_name.to_ascii_lowercase();
    if lower.ends_with(".xls") {
        return Err(ApiError::BadRequest(
            "`.xls` cũ chưa đọc được; lưu lại thành `.xlsx` hoặc `.csv` rồi tải lại.".to_string(),
        ));
    }
    Ok(())
}

fn is_xlsx(file_name: &str) -> bool {
    file_name.to_ascii_lowercase().ends_with(".xlsx")
}

/// Đọc sheet đầu tiên của `.xlsx` thành bảng chuỗi giống `parse_csv`.
///
/// Ô trống thành chuỗi rỗng; số nguyên dạng `1.250000` được cắt thành `1250`
/// để `codAmount` parse được. Dòng hoàn toàn trống bị bỏ, cùng quy tắc CSV.
pub fn parse_xlsx(bytes: &[u8]) -> Result<Vec<Vec<String>>, ApiError> {
    use calamine::{open_workbook_from_rs, Reader, Xlsx};
    use std::io::Cursor;

    let cursor = Cursor::new(bytes);
    let mut workbook: Xlsx<_> = open_workbook_from_rs(cursor)
        .map_err(|error| ApiError::BadRequest(format!("Không đọc được file Excel: {error}")))?;

    let range = workbook
        .worksheet_range_at(0)
        .ok_or_else(|| ApiError::BadRequest("File Excel không có sheet nào.".to_string()))?
        .map_err(|error| ApiError::BadRequest(format!("Không đọc được sheet: {error}")))?;

    // Kiểm trần **trước** khi duyệt: `.xlsx` là zip nên 1 MB nén có thể khai
    // báo bảng hàng trăm triệu ô (zip bomb). Duyệt xong mới kiểm là đã OOM.
    if xlsx_sheet_too_large(range.height() as u64, range.width() as u64) {
        let cells = (range.height() as u64).saturating_mul(range.width() as u64);
        return Err(ApiError::BadRequest(format!(
            "File quá lớn: sheet có {cells} ô, tối đa {MAX_XLSX_CELLS} ô. \
             Chia nhỏ file rồi tải lại."
        )));
    }

    let mut rows: Vec<Vec<String>> = Vec::new();
    for row in range.rows() {
        let mut cells: Vec<String> = row.iter().map(cell_text).collect();
        while matches!(cells.last(), Some(last) if last.is_empty()) {
            cells.pop();
        }
        rows.push(cells);
    }
    rows.retain(|row| !row.iter().all(|value| value.trim().is_empty()));
    Ok(rows)
}

/// Sheet vượt trần số ô. Tách hàm để test được phép so mà không phải tạo file
/// Excel lớn thật; `u64` để phép nhân không tràn trên nền 32-bit.
fn xlsx_sheet_too_large(height: u64, width: u64) -> bool {
    height.saturating_mul(width) > MAX_XLSX_CELLS
}

/// Đổi một ô Excel thành chuỗi giống cách người dùng gõ.
fn cell_text(cell: &calamine::Data) -> String {
    use calamine::Data;
    match cell {
        Data::Empty => String::new(),
        Data::String(value) => value.trim().to_string(),
        Data::Float(value) => {
            if value.fract() == 0.0 && value.abs() < 1e15 {
                format!("{}", *value as i64)
            } else {
                value.to_string()
            }
        }
        Data::Int(value) => value.to_string(),
        Data::Bool(value) => value.to_string(),
        Data::DateTime(value) => value.to_string(),
        Data::DateTimeIso(value) => value.clone(),
        Data::DurationIso(value) => value.clone(),
        Data::Error(value) => format!("{value:?}"),
    }
}

/// Đọc bảng từ file tải lên, chọn cách đọc theo đuôi file.
fn read_table(file_name: &str, bytes: &[u8]) -> Result<Vec<Vec<String>>, ApiError> {
    check_extension(file_name)?;
    if is_xlsx(file_name) {
        parse_xlsx(bytes)
    } else {
        parse_csv(bytes)
    }
}

/// Tách CSV có hỗ trợ dấu nháy kép (RFC 4180) và BOM. Không kéo crate `csv`:
/// file ngân hàng và file đơn chỉ dùng trường đơn giản, nhưng dấu phẩy trong
/// địa chỉ vẫn phải đúng.
pub fn parse_csv(input: &[u8]) -> Result<Vec<Vec<String>>, ApiError> {
    let text = String::from_utf8_lossy(input);
    let text = text.trim_start_matches('\u{feff}');
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '"' if quoted => {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            }
            '"' if field.is_empty() => quoted = true,
            ',' if !quoted => {
                row.push(std::mem::take(&mut field));
            }
            '\r' if !quoted => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            '\n' if !quoted => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            other => field.push(other),
        }
    }

    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }

    rows.retain(|row| !row.iter().all(|value| value.trim().is_empty()));
    Ok(rows)
}

/// Khoá so khớp của một tên cột: bỏ khoảng trắng, `_`, `-` rồi lowercase.
///
/// Lý do: Nest `bulk-upload.controller.ts` so khớp **nguyên văn** với
/// `'Recipient Name'`, `'Name'`, `'Phone'`, `'Address'`, `'COD'`, `'Fee'`,
/// `'OrderRef'`, `'SKU'`, `'Qty'`; bản Rust cũ chỉ lowercase và giữ dấu cách
/// nên chỉ nhận `recipientName` ⇒ file mẫu chuẩn Nest bị 400 "thiếu cột".
/// Chuẩn hoá mạnh tay để mọi biến thể (`Recipient Name`, `recipient_name`,
/// `recipient-name`, `RECIPIENTNAME`) cùng một khoá.
fn header_key(name: &str) -> String {
    name.chars()
        .filter(|ch| !ch.is_whitespace() && *ch != '_' && *ch != '-')
        .flat_map(char::to_lowercase)
        .collect()
}

/// Bản đồ tên cột đã chuẩn hoá → chỉ số.
fn header_index(header: &[String]) -> BTreeMap<String, usize> {
    header
        .iter()
        .enumerate()
        .map(|(index, name)| (header_key(name), index))
        .collect()
}

/// Chỉ số cột đầu tiên khớp một trong các alias. Alias cũng đi qua
/// `header_key` để `'Number of items'` hay `'Số tiền'` viết tự nhiên vẫn khớp
/// tên cột đã chuẩn hoá.
fn column(index: &BTreeMap<String, usize>, aliases: &[&str]) -> Option<usize> {
    aliases
        .iter()
        .find_map(|alias| index.get(&header_key(alias)).copied())
}

fn cell(row: &[String], index: Option<usize>) -> &str {
    index
        .and_then(|index| row.get(index))
        .map(String::as_str)
        .unwrap_or_default()
        .trim()
}

async fn ctx(
    tx: &TenantTx,
) -> Result<tokio::sync::MutexGuard<'_, Option<sqlx::Transaction<'static, Postgres>>>, ApiError> {
    guard(tx).await
}

/// Một dòng hàng đọc từ cột `SKU`/`Qty`.
struct UploadItem {
    sku: String,
    quantity: i32,
}

/// Một dòng CSV đã kiểm xong. Gom thành struct thay tuple 6 phần tử: thêm
/// `SKU`/`Qty` vào tuple sẽ thành 8 phần tử và đọc `order.4` không ai hiểu.
struct ParsedOrder {
    /// Số dòng trong file (1-based, tính cả tiêu đề) để báo lỗi khớp Excel.
    line: usize,
    name: String,
    phone: String,
    address: String,
    reference: Option<String>,
    cod: f64,
    fee: f64,
    item: Option<UploadItem>,
}

/// `POST /orders/bulk/upload` — CSV/Excel với cột người nhận
/// (`Recipient Name`/`Name`, `Phone`, `Address`), tuỳ chọn `COD`, `Fee`,
/// `OrderRef`, `SKU`, `Qty`.
async fn upload_orders(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    mut multipart: Multipart,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["oms", "tms"])?;
    user.require(Permission::OrdersCreate)?;

    let (file_name, bytes) = read_file(&mut multipart, "file").await?;
    let rows = read_table(&file_name, &bytes)?;
    if rows.len() < 2 {
        return Err(ApiError::BadRequest(
            "CSV phải có dòng tiêu đề và ít nhất một đơn.".to_string(),
        ));
    }
    if rows.len() > 1_001 {
        return Err(ApiError::BadRequest(
            "Tối đa 1.000 đơn mỗi lần tải lên.".to_string(),
        ));
    }

    let header = header_index(&rows[0]);
    // Alias lấy đúng bộ Nest đọc: tên cột mẫu (`Recipient Name`) và camelCase
    // cũ (`recipientName`) cùng được nhận nhờ `header_key`.
    let name_idx = column(&header, &["recipientname", "name"]);
    let phone_idx = column(&header, &["recipientphone", "phone"]);
    let address_idx = column(&header, &["recipientaddress", "address"]);
    if name_idx.is_none() || phone_idx.is_none() || address_idx.is_none() {
        return Err(ApiError::BadRequest(
            "CSV thiếu cột người nhận: cần Name/Recipient Name, Phone và Address.".to_string(),
        ));
    }

    let ref_idx = column(&header, &["clientorderref", "orderref"]);
    let cod_idx = column(&header, &["codamount", "cod"]);
    let fee_idx = column(&header, &["shippingfee", "fee"]);
    // `SKU`/`Qty` là phần tuỳ chọn: có thì tạo dòng hàng, không có thì đơn
    // vẫn hợp lệ như trước (Nest cũng chỉ tạo orderItem khi cả hai cùng có).
    let sku_idx = column(&header, &["sku"]);
    let qty_idx = column(&header, &["qty", "quantity"]);

    let mut errors: Vec<Value> = Vec::new();
    let mut parsed: Vec<ParsedOrder> = Vec::new();

    for (index, row) in rows.iter().enumerate().skip(1) {
        let line = index + 1;
        let name = cell(row, name_idx);
        let phone = cell(row, phone_idx);
        let address = cell(row, address_idx);

        if name.is_empty() || phone.is_empty() || address.is_empty() {
            errors.push(json!({ "row": line, "message": "Thiếu thông tin người nhận." }));
            continue;
        }

        // Ô rỗng ⇒ 0 (đơn không thu hộ). Ô **có nội dung** mà không đọc được số
        // thì phải báo lỗi dòng, không được âm thầm ghi 0 — nếu không kế toán
        // đối soát thiếu tiền mà không ai biết.
        let cod_raw = cell(row, cod_idx);
        let cod = if cod_raw.is_empty() {
            0.0
        } else {
            match parse_money(cod_raw) {
                Some(value) if value >= 0.0 => value,
                _ => {
                    errors.push(json!({ "row": line, "message": "codAmount không hợp lệ." }));
                    continue;
                }
            }
        };
        let fee_raw = cell(row, fee_idx);
        let fee = if fee_raw.is_empty() {
            0.0
        } else {
            match parse_money(fee_raw) {
                Some(value) if value >= 0.0 => value,
                _ => {
                    errors.push(json!({ "row": line, "message": "shippingFee không hợp lệ." }));
                    continue;
                }
            }
        };

        // `SKU`/`Qty` phải đi cùng nhau: Qty không phải số nguyên dương thì báo
        // lỗi dòng, vì ghi số lượng 0 hoặc cắt thành 1 sẽ sai tồn kho.
        let item = match (cell(row, sku_idx), cell(row, qty_idx)) {
            ("", _) => None,
            (sku, "") => {
                errors.push(json!({
                    "row": line,
                    "message": format!("Có SKU {sku} nhưng thiếu Qty."),
                }));
                continue;
            }
            (sku, qty) => match qty.parse::<i64>() {
                Ok(quantity) if quantity > 0 && quantity <= i32::MAX as i64 => Some(UploadItem {
                    sku: sku.to_string(),
                    quantity: quantity as i32,
                }),
                _ => {
                    errors.push(json!({ "row": line, "message": "Qty không hợp lệ." }));
                    continue;
                }
            },
        };

        let reference = Some(cell(row, ref_idx).to_string()).filter(|value| !value.is_empty());
        parsed.push(ParsedOrder {
            line,
            name: name.to_string(),
            phone: phone.to_string(),
            address: address.to_string(),
            reference,
            cod,
            fee,
            item,
        });
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    // Tra sản phẩm một lượt cho cả file: mỗi dòng 1 query sẽ thành 1.000 query
    // trong cùng transaction (giữ connection lâu), mà chỉ cần vài SKU.
    let skus: Vec<String> = parsed
        .iter()
        .filter_map(|order| order.item.as_ref().map(|item| item.sku.clone()))
        .collect();
    let products: BTreeMap<String, String> = if skus.is_empty() {
        BTreeMap::new()
    } else {
        sqlx::query_as::<_, (String, String)>(
            "SELECT sku, id FROM products WHERE sku = ANY($1) AND deleted_at IS NULL",
        )
        .bind(&skus)
        .fetch_all(&mut **tx)
        .await?
        .into_iter()
        .collect()
    };

    let mut created = 0;
    for order in &parsed {
        // SKU không có trong danh mục ⇒ bỏ cả dòng: tạo đơn thiếu hàng còn tệ
        // hơn báo lỗi, vì đơn sẽ không bao giờ pick được.
        let product_id = match &order.item {
            Some(item) => match products.get(&item.sku) {
                Some(id) => Some(id.clone()),
                None => {
                    errors.push(json!({
                        "row": order.line,
                        "message": format!("SKU {} không tồn tại trong danh mục sản phẩm.", item.sku),
                    }));
                    continue;
                }
            },
            None => None,
        };

        let code = format!(
            "SLG-{}-{}",
            Utc::now().format("%Y%m%d"),
            &uuid::Uuid::new_v4().simple().to_string()[..6].to_uppercase()
        );
        let row: (String,) = sqlx::query_as(
            "INSERT INTO orders (tracking_code, client_order_ref, status, recipient_name, \
                 recipient_phone, recipient_address, cod_amount, shipping_fee, id, updated_at) \
             VALUES ($1, $2, 'NEW', $3, $4, $5, $6, $7, gen_random_uuid(), now()) RETURNING id",
        )
        .bind(&code)
        .bind(order.reference.as_deref())
        .bind(&order.name)
        .bind(&order.phone)
        .bind(&order.address)
        .bind(order.cod)
        .bind(order.fee)
        .fetch_one(&mut **tx)
        .await?;

        // Dòng hàng chỉ insert khi SKU đã tra được. `unit_price`/`line_total`
        // không có trong bảng order_items của schema hiện tại (chỉ quantity),
        // nên không bịa cột — xem model OrderItem trong schema.prisma.
        if let (Some(product_id), Some(item)) = (&product_id, &order.item) {
            sqlx::query(
                "INSERT INTO order_items (order_id, product_id, quantity, id) \
                 VALUES ($1, $2, $3, gen_random_uuid())",
            )
            .bind(&row.0)
            .bind(product_id)
            .bind(item.quantity)
            .execute(&mut **tx)
            .await?;
        }

        sqlx::query(
            "INSERT INTO order_tracking_events (order_id, status, location, description, id) \
             VALUES ($1, 'NEW', 'System', 'Order created via CSV upload', gen_random_uuid())",
        )
        .bind(&row.0)
        .execute(&mut **tx)
        .await?;

        created += 1;
    }

    if created > 0 {
        audit::record(
            tx,
            Entry::new(&user, &ip, "ORDERS_BULK_UPLOADED", "Order").with_new(json!({
                "fileName": &file_name,
                "total": rows.len() - 1,
                "success": created,
                "failed": errors.len(),
                "source": "csv-upload",
            })),
        )
        .await?;
    }

    Ok(Json(json!({
        "ok": true,
        "total": rows.len() - 1,
        "success": created,
        "failed": errors.len(),
        "errors": errors,
    })))
}

/// `POST /logistics/finance/reconcile` — CSV với cột `Reference, Amount, Date`.
/// Trả số dòng khớp/không khớp; **không** tự đánh dấu PAID để tránh ghi nhận
/// tiền chưa về.
async fn reconcile_statement(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    ip: ClientIp,
    mut multipart: Multipart,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["fin", "tms"])?;
    user.require(Permission::FinanceReconcile)?;

    let (file_name, bytes) = read_file(&mut multipart, "file").await?;
    let rows = read_table(&file_name, &bytes)?;
    if rows.len() < 2 {
        return Err(ApiError::BadRequest(
            "Sao kê phải có dòng tiêu đề và ít nhất một giao dịch.".to_string(),
        ));
    }
    // Trần dòng: mỗi dòng sinh 2 query tuần tự trong **cùng** transaction nên
    // 200k dòng giữ connection DB rất lâu và chặn cả pool của tenant. Đếm cả
    // dòng tiêu đề để con số khớp với số dòng người dùng thấy trong file.
    if rows.len() > MAX_RECONCILE_ROWS {
        return Err(ApiError::BadRequest(
            "Tối đa 5.000 dòng mỗi lần đối soát.".to_string(),
        ));
    }

    let header = header_index(&rows[0]);
    let reference_idx = column(&header, &["reference", "nội dung"]);
    let amount_idx = column(&header, &["amount", "số tiền"]);
    if reference_idx.is_none() || amount_idx.is_none() {
        return Err(ApiError::BadRequest(
            "Sao kê thiếu cột Reference hoặc Amount.".to_string(),
        ));
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let mut matched = 0;
    let mut updated_invoices = 0_i64;
    let mut unmatched: Vec<Value> = Vec::new();
    let mut total_amount = 0.0;

    for (index, row) in rows.iter().enumerate().skip(1) {
        let line = index + 1;
        let reference = cell(row, reference_idx);
        let amount = match parse_money(cell(row, amount_idx)) {
            Some(value) if value.is_finite() => value,
            _ => {
                unmatched.push(json!({ "row": line, "reference": reference, "reason": "Số tiền không hợp lệ." }));
                continue;
            }
        };
        total_amount += amount;

        if reference.is_empty() {
            unmatched.push(
                json!({ "row": line, "reference": "", "reason": "Thiếu nội dung chuyển khoản." }),
            );
            continue;
        }

        // Khớp theo mã hoá đơn hoặc mã vận đơn xuất hiện trong nội dung.
        let found: Option<(String, f64, String)> = sqlx::query_as(
            "SELECT id, total_amount::float8, status FROM invoices \
             WHERE invoice_number = $1 AND deleted_at IS NULL LIMIT 1",
        )
        .bind(reference)
        .fetch_optional(&mut **tx)
        .await?;

        let found = match found {
            Some(found) => Some(found),
            None => {
                let order: Option<(String, f64)> = sqlx::query_as(
                    "SELECT id, cod_amount::float8 FROM orders WHERE tracking_code = $1 LIMIT 1",
                )
                .bind(reference)
                .fetch_optional(&mut **tx)
                .await?;
                order.map(|(id, amount)| (id, amount, "ORDER".to_string()))
            }
        };

        match found {
            Some((id, expected, status)) if (expected - amount).abs() <= 0.01 => {
                matched += 1;
                if status != "ORDER" && status != "PAID" {
                    // Ghi nhận đối soát nhưng **không** đặt PAID: kế toán phải
                    // xác nhận vì còn chênh lệch phí/hoàn tiền.
                    let update = sqlx::query(
                        "UPDATE invoices SET status = 'PENDING', updated_at = now() WHERE id = $1",
                    )
                    .bind(&id)
                    .execute(&mut **tx)
                    .await?;
                    if update.rows_affected() > 0 {
                        updated_invoices += 1;
                    }
                }
            }
            Some((_, expected, _)) => {
                unmatched.push(json!({
                    "row": line, "reference": reference,
                    "reason": format!("Số tiền lệch: sao kê {amount}, chứng từ {expected}."),
                }));
            }
            None => {
                unmatched.push(json!({ "row": line, "reference": reference, "reason": "Không tìm thấy chứng từ." }));
            }
        }
    }

    if updated_invoices > 0 {
        audit::record(
            tx,
            Entry::new(&user, &ip, "INVOICES_RECONCILED", "Invoice").with_new(json!({
                "fileName": &file_name,
                "total": rows.len() - 1,
                "matched": matched,
                "unmatched": unmatched.len(),
                "updatedInvoices": updated_invoices,
                "totalAmount": total_amount,
                "source": "bank-statement",
            })),
        )
        .await?;
    }

    Ok(Json(json!({
        "ok": true,
        "total": rows.len() - 1,
        "matched": matched,
        "unmatched": unmatched,
        "totalAmount": total_amount,
    })))
}

/// Đọc tiền tệ của tenant từ `settings_json.currency`, mặc định `VND`.
///
/// Không hardcode: số tiền trong `invoices.total_amount` là VND, nên gửi
/// `currency=usd` biến hoá đơn 1.250.000 ₫ thành PaymentIntent 1.250.000 USD.
/// Settings hỏng/thiếu thì `VND` là mặc định của `tenant_settings`.
fn tenant_currency(raw: Option<&str>) -> String {
    // Cột `Tenant.settings_json` là `String` trong schema, nhưng driver cũ có
    // thể trả `NULL`; cả hai trường hợp đều rơi về mặc định.
    let parsed: Option<Value> = raw
        .map(str::trim)
        .filter(|raw| !raw.is_empty())
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok());
    parsed
        .as_ref()
        .and_then(|value| value.get("currency"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|currency| !currency.is_empty())
        .map(str::to_lowercase)
        .unwrap_or_else(|| "vnd".to_string())
}

/// Endpoint Stripe payment-intent theo base URL (mặc định production
/// `https://api.stripe.com`, override `STRIPE_API_BASE` cho test/mock).
fn payment_intent_url(base: &str) -> String {
    format!("{}/v1/payment_intents", base.trim_end_matches('/'))
}

async fn request_payment_intent(
    base_url: &str,
    secret: &str,
    invoice_id: &str,
    tenant_id: &str,
    total: f64,
    currency: &str,
) -> Result<String, ApiError> {
    // Client dùng chung timeout ngắn: `reqwest::Client::new()` mỗi request
    // không có timeout nào, nên Stripe treo là request treo vô hạn. 10 s đủ cho
    // API Stripe bình thường (p99 ~1 s) và chưa để client phải chờ lâu.
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|error| ApiError::Internal(format!("không tạo được HTTP client: {error}")))?;

    let cents = (total * 100.0).round() as i64;
    let url = payment_intent_url(base_url);
    let response = client
        .post(&url)
        .basic_auth(secret, Some(""))
        // Khoá idempotency theo hoá đơn: người dùng bấm "thanh toán" hai lần
        // (hoặc mạng retry) sẽ nhận **cùng** một PaymentIntent thay vì hai
        // intent cùng trỏ một hoá đơn ⇒ tránh thu tiền hai lần.
        .header("Idempotency-Key", format!("payment-intent-{invoice_id}"))
        .form(&[
            ("amount", cents.to_string()),
            ("currency", currency.to_string()),
            ("metadata[invoiceId]", invoice_id.to_string()),
            ("metadata[tenantId]", tenant_id.to_string()),
        ])
        .send()
        .await
        .map_err(|error| ApiError::Unavailable(format!("không gọi được Stripe: {error}")))?;

    if !response.status().is_success() {
        return Err(ApiError::Unavailable(format!(
            "Stripe trả {}",
            response.status()
        )));
    }

    let payload: Value = response
        .json()
        .await
        .map_err(|_| ApiError::Unavailable("Stripe trả JSON hỏng.".to_string()))?;
    payload
        .get("client_secret")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| ApiError::Unavailable("Stripe không trả client_secret.".to_string()))
}

/// `POST /tenant/billing/payment-intent` — gọi Stripe REST. Thiếu key ⇒ 503 vì
/// route không thể hoạt động.
async fn payment_intent(
    State(state): State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    user.require_any_app(&["fin", "oms", "customer"])?;
    user.require(Permission::BillingRead)?;

    let Some(secret) = state.config.stripe_secret_key.as_deref() else {
        return Err(ApiError::Unavailable(
            "Stripe chưa cấu hình (thiếu STRIPE_SECRET_KEY).".to_string(),
        ));
    };

    let invoice_id = body
        .get("invoiceId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ApiError::BadRequest("invoiceId là bắt buộc.".to_string()))?;

    let (total, status, currency) = {
        let mut guard = ctx(&tx).await?;
        let tx = tx_of(&mut guard)?;
        // `LEFT JOIN` thay vì query thứ hai: một lượt round-trip, không cần mở
        // transaction thứ hai chỉ để đọc settings.
        let row: Option<(f64, String, Option<String>)> = sqlx::query_as(
            "SELECT i.total_amount::float8, i.status, t.settings_json \
               FROM invoices i LEFT JOIN public.\"Tenant\" t ON t.id = i.tenant_id \
              WHERE i.id = $1 AND i.tenant_id = $2 AND i.deleted_at IS NULL LIMIT 1",
        )
        .bind(invoice_id)
        .bind(&user.0.tenant_id)
        .fetch_optional(&mut **tx)
        .await?;
        let (total, status, settings) = row.ok_or(ApiError::NotFound)?;

        // Transaction của middleware chỉ commit **sau khi handler trả về** —
        // đúng lúc này nó vẫn đang giữ một connection. Gọi Stripe trong lúc đó
        // sẽ ghim connection suốt thời gian chờ HTTP (tới 30 s), và vài request
        // song song là cạn pool của mọi tenant. Đọc xong thì `take()` +
        // `rollback` để nhả connection ngay: bước này chỉ đọc, không có gì để
        // commit. Middleware thấy `Option` là `None` nên không commit lần nữa.
        if let Some(tx) = guard.take() {
            let _ = tx.rollback().await;
        }
        (total, status, tenant_currency(settings.as_deref()))
    };

    if matches!(status.as_str(), "PAID" | "VOID") {
        return Err(ApiError::Conflict(format!("Hoá đơn đã {status}.")));
    }

    let client_secret = request_payment_intent(
        &state.config.stripe_api_base(),
        secret,
        invoice_id,
        &user.0.tenant_id,
        total,
        &currency,
    )
    .await?;

    Ok(Json(json!({ "clientSecret": client_secret })))
}

/// Verify chữ ký Stripe: header `stripe-signature: t=...,v1=...`, HMAC-SHA256
/// trên `"{t}.{raw body}"`, so sánh hằng thời gian.
fn verify_stripe_signature(header: &str, payload: &[u8], secret: &str) -> bool {
    let mut timestamp = None;
    let mut signatures: Vec<&str> = Vec::new();

    for part in header.split(',') {
        let mut pair = part.splitn(2, '=');
        match (pair.next(), pair.next()) {
            (Some("t"), Some(value)) => timestamp = Some(value.trim()),
            (Some("v1"), Some(value)) => signatures.push(value.trim()),
            _ => {}
        }
    }

    let Some(timestamp) = timestamp else {
        return false;
    };
    if signatures.is_empty() {
        return false;
    }

    // Chống replay: chữ ký quá 5 phút bị từ chối như khuyến nghị của Stripe.
    if let Ok(seconds) = timestamp.parse::<i64>() {
        if (Utc::now().timestamp() - seconds).abs() > 300 {
            return false;
        }
    } else {
        return false;
    }

    let mut mac = match Hmac::<Sha256>::new_from_slice(secret.as_bytes()) {
        Ok(mac) => mac,
        Err(_) => return false,
    };
    mac.update(timestamp.as_bytes());
    mac.update(b".");
    mac.update(payload);
    let expected = mac.finalize().into_bytes();

    signatures.iter().any(|signature| {
        let Ok(bytes) = hex::decode(signature) else {
            return false;
        };
        bytes.len() == expected.len() && bytes.iter().zip(expected.iter()).all(|(a, b)| a == b)
    })
}

/// Loại event Stripe mà worker thật sự xử lý (`outbox::handle_event`). Event
/// khác (invoice.paid, charge.refunded, …) chỉ làm rác bảng outbox và khiến
/// dispatcher đánh `SENT` cho một việc không ai làm — bỏ ngay tại cửa.
fn is_handled_stripe_event(event_type: &str) -> bool {
    matches!(
        event_type,
        "payment_intent.succeeded" | "payment_intent.payment_failed"
    )
}

/// Stripe webhook: verify chữ ký rồi ghi outbox. Không xử lý nghiệp vụ đồng bộ
/// trong request — worker đọc outbox, đúng kiến trúc Nest.
async fn stripe_webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let Some(secret) = state.config.stripe_webhook_secret.as_deref() else {
        // Không cấu hình secret thì **từ chối**, không nhận event chưa xác thực:
        // ai cũng có thể POST payload giả để đánh dấu hoá đơn đã trả.
        return Err(ApiError::Unavailable(
            "Stripe webhook chưa cấu hình (thiếu STRIPE_WEBHOOK_SECRET).".to_string(),
        ));
    };

    let signature = headers
        .get("stripe-signature")
        .and_then(|value| value.to_str().ok())
        .ok_or(ApiError::Unauthorized)?;

    if !verify_stripe_signature(signature, &body, secret) {
        return Err(ApiError::Unauthorized);
    }

    let event: Value = serde_json::from_slice(&body)
        .map_err(|_| ApiError::BadRequest("Payload không phải JSON.".to_string()))?;
    let event_type = event
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("unknown");

    // Event không có `id` thì không thể chống trùng; Stripe luôn gửi `evt_...`
    // nên thiếu id nghĩa là payload không đúng chuẩn ⇒ từ chối thay vì ghi mù.
    let event_id = event
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ApiError::BadRequest("Payload thiếu event id.".to_string()))?;

    if !is_handled_stripe_event(event_type) {
        // 200 như Nest (`default` chỉ log): Stripe không được retry một event
        // mà ta cố tình bỏ qua.
        tracing::info!(%event_type, %event_id, "stripe webhook: bỏ qua event không xử lý");
        return Ok(Json(json!({ "received": true, "ignored": true })));
    }

    let topic = format!("stripe.{event_type}");

    let mut tx = state.db.begin().await?;
    // Stripe retry tới vài ngày với cùng `event.id`. Không dedupe thì mỗi lần
    // retry thêm một dòng outbox ⇒ (khi có consumer) một lần trả tiền bị áp
    // dụng nhiều lần (hoá đơn PAID nhiều lượt, email/COD cộng dồn).
    let exists: Option<i32> = sqlx::query_scalar(
        r#"SELECT 1 FROM public."outbox_events"
            WHERE topic = $1 AND payload->>'id' = $2 LIMIT 1"#,
    )
    .bind(&topic)
    .bind(event_id)
    .fetch_optional(&mut *tx)
    .await?;
    if exists.is_some() {
        tx.rollback().await?;
        return Ok(Json(json!({ "received": true, "duplicate": true })));
    }

    // `WHERE NOT EXISTS` để hai request trùng chạy song song vẫn chỉ ghi một
    // dòng: kiểm tra ở trên là best-effort, câu INSERT mới là chốt chặn.
    let inserted = sqlx::query(
        r#"INSERT INTO public."outbox_events"
             ("id", "tenant_id", "channel", "topic", "payload", "status", "attempts", "created_at", "updated_at")
           SELECT $1, NULL, 'EVENT', $2, $3, 'PENDING', 0, now(), now()
            WHERE NOT EXISTS (
              SELECT 1 FROM public."outbox_events" WHERE topic = $2 AND payload->>'id' = $4
            )"#,
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(&topic)
    .bind(&event)
    .bind(event_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    if inserted.rows_affected() == 0 {
        return Ok(Json(json!({ "received": true, "duplicate": true })));
    }

    Ok(Json(json!({ "received": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hồi quy: hai đường xử lý tiền từng hiểu dấu phân cách khác nhau —
    /// upload đơn `parse::<f64>()` biến `1.250.000` thành lỗi ⇒ COD = 0 âm thầm;
    /// đối soát `replace(['.', ','])` biến `1500.50` thành `150050`. Cả hai đều
    /// là tiền, nên phải cùng một hàm.
    #[test]
    fn parse_money_handles_vietnamese_and_international_grouping() {
        // Ngăn nghìn kiểu VN và kiểu quốc tế, cùng giá trị.
        assert_eq!(parse_money("1.250.000"), Some(1_250_000.0));
        assert_eq!(parse_money("1,250,000"), Some(1_250_000.0));
        assert_eq!(parse_money("1250000"), Some(1_250_000.0));

        // Có phần thập phân: dấu cuối cùng + 1–2 chữ số mới là dấu thập phân.
        assert_eq!(parse_money("1.250.000,50"), Some(1_250_000.5));
        assert_eq!(parse_money("1,250,000.50"), Some(1_250_000.5));
        assert_eq!(parse_money("1500.50"), Some(1500.5));
        assert_eq!(parse_money("1500,50"), Some(1500.5));
        // Nhóm 3 chữ số KHÔNG phải thập phân.
        assert_eq!(parse_money("1.500"), Some(1500.0));

        // Đơn giản / có khoảng trắng, dấu âm.
        assert_eq!(parse_money(" 25000 "), Some(25_000.0));
        assert_eq!(parse_money("-25000"), Some(-25_000.0));

        // Không đọc được số.
        assert_eq!(parse_money(""), None);
        assert_eq!(parse_money("abc"), None);
    }

    #[test]
    fn csv_handles_quotes_and_commas() {
        let input = "name,address\r\n\"Nguyễn\",\"12 Lê Lợi, Quận 1\"\r\n";
        let rows = parse_csv(input.as_bytes()).expect("parse");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1][0], "Nguyễn");
        assert_eq!(rows[1][1], "12 Lê Lợi, Quận 1");
    }

    #[test]
    fn csv_handles_bom_and_trailing_newline() {
        let input = "\u{feff}a,b\n1,2\n".as_bytes();
        let rows = parse_csv(input).expect("parse");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][0], "a");
    }

    #[test]
    fn csv_keeps_empty_middle_field() {
        let rows = parse_csv(b"a,b,c\n1,,3\n").expect("parse");
        assert_eq!(rows[1], vec!["1", "", "3"]);
    }

    #[test]
    fn only_legacy_xls_is_rejected() {
        // `.xlsx` đi qua `calamine`; `.xls` BIFF cũ vẫn bị từ chối kèm hướng dẫn.
        assert!(check_extension("orders.xlsx").is_ok());
        assert!(check_extension("orders.XLS").is_err());
        assert!(check_extension("orders.csv").is_ok());
        assert!(is_xlsx("orders.XLSX"));
        assert!(!is_xlsx("orders.csv"));
    }

    #[test]
    fn xlsx_fixture_reads_cells_and_numbers() {
        // Fixture là zip + sheet XML tạo tay: chạy offline, không cần Excel.
        let bytes = include_bytes!("../../tests/fixtures/orders.xlsx");
        let rows = parse_xlsx(bytes).expect("đọc được xlsx");
        assert_eq!(rows.len(), 3, "1 tiêu đề + 2 đơn");
        assert_eq!(
            rows[0],
            vec![
                "recipientName",
                "recipientPhone",
                "recipientAddress",
                "codAmount"
            ]
        );
        assert_eq!(rows[1][0], "Nguyễn Thị Lan");
        assert_eq!(rows[1][2], "12 Lê Lợi, Quận 1");
        // Ô số là float trong Excel; phải ra "1250000" để parse tiền được.
        assert_eq!(rows[1][3], "1250000");
    }

    #[test]
    fn xlsx_reading_reports_corrupt_file_instead_of_empty_success() {
        // File rác không được coi là "0 dòng" rồi báo import thành công.
        assert!(parse_xlsx(b"khong-phai-zip").is_err());
    }

    #[test]
    fn stripe_signature_round_trips() {
        let secret = "whsec_test";
        let payload = br#"{"type":"invoice.paid"}"#;
        let timestamp = Utc::now().timestamp().to_string();

        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("key");
        mac.update(timestamp.as_bytes());
        mac.update(b".");
        mac.update(payload);
        let signature = hex::encode(mac.finalize().into_bytes());

        let header = format!("t={timestamp},v1={signature}");
        assert!(verify_stripe_signature(&header, payload, secret));
    }

    #[test]
    fn stripe_signature_rejects_tampering() {
        let secret = "whsec_test";
        let payload = br#"{"type":"invoice.paid"}"#;
        let timestamp = Utc::now().timestamp().to_string();

        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("key");
        mac.update(timestamp.as_bytes());
        mac.update(b".");
        mac.update(payload);
        let signature = hex::encode(mac.finalize().into_bytes());

        let header = format!("t={timestamp},v1={signature}");
        assert!(!verify_stripe_signature(
            &header,
            br#"{"type":"invoice.paid","amount":999}"#,
            secret
        ));
        assert!(!verify_stripe_signature(&header, payload, "whsec_other"));
    }

    #[test]
    fn stripe_signature_rejects_old_timestamp() {
        let secret = "whsec_test";
        let payload = br#"{"type":"invoice.paid"}"#;
        let timestamp = (Utc::now().timestamp() - 3_600).to_string();

        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("key");
        mac.update(timestamp.as_bytes());
        mac.update(b".");
        mac.update(payload);
        let signature = hex::encode(mac.finalize().into_bytes());

        let header = format!("t={timestamp},v1={signature}");
        assert!(!verify_stripe_signature(&header, payload, secret));
    }

    #[test]
    fn stripe_signature_rejects_missing_parts() {
        assert!(!verify_stripe_signature("", b"{}", "whsec"));
        assert!(!verify_stripe_signature("v1=abc", b"{}", "whsec"));
        assert!(!verify_stripe_signature("t=123", b"{}", "whsec"));
        assert!(!verify_stripe_signature("t=abc,v1=00", b"{}", "whsec"));
    }

    /// Hồi quy: file mẫu chuẩn Nest dùng tiêu đề `Recipient Name,Phone,Address`
    /// (có dấu cách, chữ hoa). Bản cũ chỉ lowercase nên khoá là
    /// `"recipient name"`, tra `"recipientname"` không thấy ⇒ 400 "thiếu cột".
    #[test]
    fn header_alias_accepts_nest_sample_columns() {
        let rows = parse_csv(
            b"Recipient Name,Phone,Address,COD,Fee,OrderRef,SKU,Qty\n\
              Nguyen Van A,0901234567,12 Le Loi Q1,1.250.000,20000,REF-1,SKU-A,2\n",
        )
        .expect("parse");
        let header = header_index(&rows[0]);

        assert_eq!(column(&header, &["recipientname", "name"]), Some(0));
        assert_eq!(column(&header, &["recipientphone", "phone"]), Some(1));
        assert_eq!(column(&header, &["recipientaddress", "address"]), Some(2));
        assert_eq!(column(&header, &["codamount", "cod"]), Some(3));
        assert_eq!(column(&header, &["shippingfee", "fee"]), Some(4));
        assert_eq!(column(&header, &["clientorderref", "orderref"]), Some(5));
        assert_eq!(column(&header, &["sku"]), Some(6));
        assert_eq!(column(&header, &["qty", "quantity"]), Some(7));

        // Đọc ra đúng giá trị, không chỉ đúng chỉ số.
        assert_eq!(cell(&rows[1], Some(0)), "Nguyen Van A");
        assert_eq!(parse_money(cell(&rows[1], Some(3))), Some(1_250_000.0));
    }

    /// Hồi quy: bộ cột camelCase cũ vẫn phải chạy — chuẩn hoá là nới, không
    /// thay hợp đồng cũ. `_`/`-`/khoảng trắng đều quy về cùng một khoá.
    #[test]
    fn header_alias_accepts_camel_and_snake_variants() {
        for header in [
            vec!["recipientName", "recipientPhone", "recipientAddress"],
            vec!["recipient_name", "recipient-phone", "RECIPIENT ADDRESS"],
            vec!["Name", "Phone", "Address"],
        ] {
            let header: Vec<String> = header.into_iter().map(str::to_string).collect();
            let index = header_index(&header);
            assert!(
                column(&index, &["recipientname", "name"]).is_some()
                    && column(&index, &["recipientphone", "phone"]).is_some()
                    && column(&index, &["recipientaddress", "address"]).is_some(),
                "bộ cột {header:?} phải nhận được"
            );
        }

        // Cột lạ không được khớp nhầm thành cột người nhận.
        let index = header_index(&["Full Name".to_string()]);
        assert_eq!(column(&index, &["recipientname", "name"]), None);
    }

    /// Hồi quy: CSV 10 MB ≈ 200k dòng ⇒ 400k query trong một transaction. Trần
    /// 5.000 dòng (đếm cả header) chặn trước khi vào vòng query.
    #[test]
    fn reconcile_row_cap_counts_header() {
        // Trần phải đúng 5.000 dòng, tính cả header.
        assert_eq!(MAX_RECONCILE_ROWS, 5_000);

        // Dựng file thật để chắc trần so trên `rows.len()` (gồm header).
        let mut csv = String::from("Reference,Amount\n");
        for index in 0..MAX_RECONCILE_ROWS {
            csv.push_str(&format!("INV-{index},1000\n"));
        }
        let rows = parse_csv(csv.as_bytes()).expect("parse");
        assert_eq!(rows.len(), MAX_RECONCILE_ROWS + 1);
        assert!(
            rows.len() > MAX_RECONCILE_ROWS,
            "header + 5.000 giao dịch phải vượt trần 5.000 dòng"
        );

        // File đúng trần thì vẫn nhận.
        let mut ok = String::from("Reference,Amount\n");
        for index in 0..MAX_RECONCILE_ROWS - 1 {
            ok.push_str(&format!("INV-{index},1000\n"));
        }
        let exact = parse_csv(ok.as_bytes()).expect("parse");
        assert_eq!(exact.len(), MAX_RECONCILE_ROWS);
        assert!(
            exact.len() <= MAX_RECONCILE_ROWS,
            "đúng trần phải được nhận"
        );
    }

    /// Hồi quy: `1.250.000 ₫` từng thành PaymentIntent 1.250.000 **USD** vì
    /// currency hardcode `usd`. Settings thiếu/hỏng cũng phải về VND.
    #[test]
    fn tenant_currency_defaults_to_vnd() {
        assert_eq!(tenant_currency(None), "vnd");
        assert_eq!(tenant_currency(Some("")), "vnd");
        assert_eq!(tenant_currency(Some("{}")), "vnd");
        assert_eq!(tenant_currency(Some("khong-phai-json")), "vnd");
        assert_eq!(tenant_currency(Some(r#"{"currency":null}"#)), "vnd");
        assert_eq!(tenant_currency(Some(r#"{"currency":"  "}"#)), "vnd");
        // Chữ hoa trong settings phải ra chữ thường — Stripe yêu cầu ISO thường.
        assert_eq!(tenant_currency(Some(r#"{"currency":"VND"}"#)), "vnd");
        assert_eq!(tenant_currency(Some(r#"{"currency":"usd"}"#)), "usd");
    }

    /// Trần ô sheet: zip bomb 1 MB khai báo bảng lớn phải bị 400 **trước** khi
    /// vật chất hoá từng ô, không phải OOM.
    #[test]
    fn xlsx_cell_cap_rejects_oversized_sheet() {
        assert_eq!(MAX_XLSX_CELLS, 200_000);
        // 500.000 dòng × 10 cột = 5 triệu ô, vượt trần nhiều lần.
        assert!(xlsx_sheet_too_large(500_000, 10));
        // 200.001 ô là vượt; đúng 200.000 ô vẫn nhận.
        assert!(xlsx_sheet_too_large(1, MAX_XLSX_CELLS + 1));
        assert!(!xlsx_sheet_too_large(1, MAX_XLSX_CELLS));
        // Bảng 1.000 × 30 = 30.000 ô nằm dưới trần.
        assert!(!xlsx_sheet_too_large(1_000, 30));
        // Nhân không được tràn: u64::MAX × 2 vẫn phải là "quá lớn".
        assert!(xlsx_sheet_too_large(u64::MAX, 2));
        assert!(!xlsx_sheet_too_large(0, u64::MAX));
    }

    /// Chỉ 2 event Stripe có nhánh xử lý trong `outbox::handle_event`; event
    /// khác bị bỏ tại cửa để outbox không đầy rác.
    #[test]
    fn only_handled_stripe_events_are_enqueued() {
        assert!(is_handled_stripe_event("payment_intent.succeeded"));
        assert!(is_handled_stripe_event("payment_intent.payment_failed"));
        assert!(!is_handled_stripe_event("invoice.paid"));
        assert!(!is_handled_stripe_event("charge.refunded"));
        assert!(!is_handled_stripe_event("unknown"));
    }

    #[test]
    fn payment_intent_url_uses_base_and_trims_slash() {
        assert_eq!(
            payment_intent_url("https://api.stripe.com"),
            "https://api.stripe.com/v1/payment_intents"
        );
        assert_eq!(
            payment_intent_url("http://127.0.0.1:9000/"),
            "http://127.0.0.1:9000/v1/payment_intents"
        );
    }

    async fn mock_http_once(
        status_line: &'static str,
        body: &str,
    ) -> (String, tokio::task::JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind localhost");
        let addr = listener.local_addr().expect("local addr");
        let body = body.to_string();
        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut data = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let read = socket.read(&mut buf).await.expect("read request");
                if read == 0 {
                    break;
                }
                data.extend_from_slice(&buf[..read]);
                if let Some(pos) = data.windows(4).position(|window| window == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&data[..pos]);
                    let content_length = head
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            if name.trim().eq_ignore_ascii_case("content-length") {
                                value.trim().parse::<usize>().ok()
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    if data.len() >= pos + 4 + content_length {
                        break;
                    }
                }
            }
            let response = format!(
                "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
            let _ = socket.shutdown().await;
            String::from_utf8_lossy(&data).into_owned()
        });
        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn stripe_payment_intent_request_uses_configured_base_and_expected_form() {
        let (base, handle) =
            mock_http_once("200 OK", r#"{"id":"pi_1","client_secret":"pi_secret_123"}"#).await;

        let secret = request_payment_intent(
            &base,
            "sk_test_secret",
            "inv-42",
            "tenant-7",
            1_250_000.0,
            "vnd",
        )
        .await
        .expect("Stripe 200 hợp lệ");
        assert_eq!(secret, "pi_secret_123");

        let request = handle.await.expect("mock server");
        assert!(request.starts_with("POST /v1/payment_intents "));
        let lower = request.to_ascii_lowercase();
        assert!(lower.contains("authorization: basic "));
        assert!(lower.contains("idempotency-key: payment-intent-inv-42"));
        let (_, body) = request.split_once("\r\n\r\n").expect("body");
        assert!(body.contains("amount=125000000"));
        assert!(body.contains("currency=vnd"));
        assert!(body.contains("metadata%5BinvoiceId%5D=inv-42"));
        assert!(body.contains("metadata%5BtenantId%5D=tenant-7"));
    }

    #[tokio::test]
    async fn stripe_payment_intent_maps_http_and_parse_errors() {
        let (base, handle) = mock_http_once("502 Bad Gateway", "bad gateway").await;
        let error = request_payment_intent(&base, "sk_test_secret", "inv-1", "t", 10.0, "vnd")
            .await
            .expect_err("502 phải lỗi");
        assert!(matches!(error, ApiError::Unavailable(ref m) if m.contains("Stripe trả 502")));
        assert!(!error.to_string().contains("sk_test_secret"));
        let _ = handle.await;

        let (base, handle) = mock_http_once("200 OK", "not-json").await;
        let error = request_payment_intent(&base, "sk_test_secret", "inv-1", "t", 10.0, "vnd")
            .await
            .expect_err("JSON hỏng phải lỗi");
        assert!(
            matches!(error, ApiError::Unavailable(ref m) if m.contains("Stripe trả JSON hỏng"))
        );
        let _ = handle.await;

        let (base, handle) = mock_http_once("200 OK", "{}").await;
        let error = request_payment_intent(&base, "sk_test_secret", "inv-1", "t", 10.0, "vnd")
            .await
            .expect_err("thiếu client_secret phải lỗi");
        assert!(matches!(
            error,
            ApiError::Unavailable(ref m) if m.contains("client_secret")
        ));
        let _ = handle.await;
    }
}
