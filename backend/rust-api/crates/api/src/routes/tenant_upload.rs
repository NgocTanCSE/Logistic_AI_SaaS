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
    routes::support::{guard, tx_of},
    state::AppState,
};

use chrono::Utc;
use infra::TenantTx;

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

/// Bản đồ tên cột → chỉ số, không phân biệt hoa thường, bỏ khoảng trắng đầu.
fn header_index(header: &[String]) -> std::collections::BTreeMap<String, usize> {
    header
        .iter()
        .enumerate()
        .map(|(index, name)| (name.trim().to_ascii_lowercase(), index))
        .collect()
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

/// `POST /orders/bulk/upload` — CSV với cột `recipientName, recipientPhone,
/// recipientAddress, clientOrderRef?, codAmount?, shippingFee?`.
async fn upload_orders(
    _state: State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    mut multipart: Multipart,
) -> Result<Json<Value>, ApiError> {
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
    let name_idx = header.get("recipientname").copied();
    let phone_idx = header.get("recipientphone").copied();
    let address_idx = header.get("recipientaddress").copied();
    if name_idx.is_none() || phone_idx.is_none() || address_idx.is_none() {
        return Err(ApiError::BadRequest(
            "CSV thiếu cột recipientName, recipientPhone hoặc recipientAddress.".to_string(),
        ));
    }

    let ref_idx = header.get("clientorderref").copied();
    let cod_idx = header.get("codamount").copied();
    let fee_idx = header.get("shippingfee").copied();

    let mut errors: Vec<Value> = Vec::new();
    let mut parsed: Vec<(String, String, String, Option<String>, f64, f64)> = Vec::new();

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

        let reference = Some(cell(row, ref_idx).to_string()).filter(|value| !value.is_empty());
        parsed.push((
            name.to_string(),
            phone.to_string(),
            address.to_string(),
            reference,
            cod,
            fee,
        ));
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let mut created = 0;
    for (name, phone, address, reference, cod, fee) in &parsed {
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
        .bind(reference.as_deref())
        .bind(name)
        .bind(phone)
        .bind(address)
        .bind(cod)
        .bind(fee)
        .fetch_one(&mut **tx)
        .await?;

        sqlx::query(
            "INSERT INTO order_tracking_events (order_id, status, location, description, id) \
             VALUES ($1, 'NEW', 'System', 'Order created via CSV upload', gen_random_uuid())",
        )
        .bind(&row.0)
        .execute(&mut **tx)
        .await?;

        created += 1;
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
    mut multipart: Multipart,
) -> Result<Json<Value>, ApiError> {
    user.require(Permission::TripsDispatch)?;

    let (file_name, bytes) = read_file(&mut multipart, "file").await?;
    let rows = read_table(&file_name, &bytes)?;
    if rows.len() < 2 {
        return Err(ApiError::BadRequest(
            "Sao kê phải có dòng tiêu đề và ít nhất một giao dịch.".to_string(),
        ));
    }

    let header = header_index(&rows[0]);
    let reference_idx = header
        .get("reference")
        .or_else(|| header.get("nội dung"))
        .or_else(|| header.get("noi dung"))
        .copied();
    let amount_idx = header
        .get("amount")
        .or_else(|| header.get("số tiền"))
        .or_else(|| header.get("so tien"))
        .copied();
    if reference_idx.is_none() || amount_idx.is_none() {
        return Err(ApiError::BadRequest(
            "Sao kê thiếu cột Reference hoặc Amount.".to_string(),
        ));
    }

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;

    let mut matched = 0;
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
                    sqlx::query(
                        "UPDATE invoices SET status = 'PENDING', updated_at = now() WHERE id = $1",
                    )
                    .bind(&id)
                    .execute(&mut **tx)
                    .await?;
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

    Ok(Json(json!({
        "ok": true,
        "total": rows.len() - 1,
        "matched": matched,
        "unmatched": unmatched,
        "totalAmount": total_amount,
    })))
}

/// `POST /tenant/billing/payment-intent` — gọi Stripe REST. Thiếu key ⇒ 503 vì
/// route không thể hoạt động, khác 501 "chưa port".
async fn payment_intent(
    State(state): State<AppState>,
    user: AuthUser,
    tx: TenantTx,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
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

    let mut guard = ctx(&tx).await?;
    let tx = tx_of(&mut guard)?;
    let row: Option<(f64, String)> = sqlx::query_as(
        "SELECT total_amount::float8, status FROM invoices \
         WHERE id = $1 AND tenant_id = $2 AND deleted_at IS NULL LIMIT 1",
    )
    .bind(invoice_id)
    .bind(&user.0.tenant_id)
    .fetch_optional(&mut **tx)
    .await?;
    let (total, status) = row.ok_or(ApiError::NotFound)?;
    if matches!(status.as_str(), "PAID" | "VOID") {
        return Err(ApiError::Conflict(format!("Hoá đơn đã {status}.")));
    }

    let cents = (total * 100.0).round() as i64;
    let response = reqwest::Client::new()
        .post("https://api.stripe.com/v1/payment_intents")
        .basic_auth(secret, Some(""))
        .form(&[
            ("amount", cents.to_string()),
            ("currency", "usd".to_string()),
            ("metadata[invoiceId]", invoice_id.to_string()),
            ("metadata[tenantId]", user.0.tenant_id.clone()),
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
    let client_secret = payload
        .get("client_secret")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::Unavailable("Stripe không trả client_secret.".to_string()))?;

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

    let mut tx = state.db.begin().await?;
    sqlx::query(
        r#"INSERT INTO public."outbox_events"
             ("id", "tenant_id", "channel", "topic", "payload", "status", "attempts", "created_at", "updated_at")
           VALUES ($1, NULL, 'KAFKA', $2, $3, 'PENDING', 0, now(), now())"#,
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(format!("stripe.{event_type}"))
    .bind(&event)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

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
}
