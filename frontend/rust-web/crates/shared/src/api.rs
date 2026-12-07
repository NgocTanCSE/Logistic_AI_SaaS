//! HTTP client tới `/api/v1`.
//!
//! Cùng origin với trang tĩnh (axum phục vụ cả API và `dist`), nên `BASE` là
//! đường dẫn tương đối — không cần biến môi trường, không CORS, không proxy.
//!
//! Envelope lỗi của backend: `{ "error": "code", "message": "...", "statusCode": 409 }`.
//! `message` được giữ nguyên vì UI hiển thị trực tiếp cho người dùng.

use gloo_net::http::Request;
use serde_json::Value;

use crate::auth::{self, Portal};
use crate::mock::{self, Mode};

/// Tiền tố chung, trùng `app.setGlobalPrefix('api/v1')` của Nest.
pub const BASE: &str = "/api/v1";

/// Cờ chọn nguồn dữ liệu. Mặc định `mock` đúng AGENTS §3: chưa set hoặc set
/// giá trị lạ đều dùng mock, để bản wasm chạy được ngay cả khi backend chưa
/// sẵn sàng. `NEXT_PUBLIC_DATA_SOURCE` đọc lúc biên dịch (wasm không có
/// `process.env`), nên đổi giá trị phải build lại — cùng hành vi Next.
fn use_mock() -> bool {
    let value = option_env!("NEXT_PUBLIC_DATA_SOURCE")
        .map(str::to_string)
        .unwrap_or_default();
    !value.trim().eq_ignore_ascii_case("api")
}

/// Gọi thẳng kho mock thay vì mạng. Trả đúng envelope như backend để page
/// không cần biết dữ liệu từ đâu.
async fn send_mock(
    portal: Portal,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<Value, ApiError> {
    let mode = Mode::read();
    if mode == Mode::Error {
        return Err(ApiError::Server(
            "Lỗi máy chủ (đang bật chế độ mô phỏng lỗi).".to_string(),
        ));
    }

    let (route, query) = match path.split_once('?') {
        Some((route, query)) => (route, query),
        None => (path, ""),
    };
    let params = mock::ListQuery::parse(query);

    let mut store = mock::load(portal);
    let result = mock::dispatch(&mut store, portal, method, route, body, &params, mode);
    mock::save(portal, &store);
    result
}

/// Lỗi đã được phân loại để UI quyết định hiển thị gì.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    /// 401 — hết phiên. Đã xoá token và chuyển trang trước khi trả về.
    Unauthorized,
    /// 403 — thiếu quyền, không phải lỗi hệ thống.
    Forbidden,
    NotFound(String),
    Conflict(String),
    BadRequest(String),
    Server(String),
    /// Không gọi được (mất mạng, DNS, CORS).
    Network(String),
}

impl ApiError {
    /// Thông điệp tiếng Việt để đặt cạnh tiêu đề lỗi trong UI.
    pub fn message(&self) -> String {
        match self {
            Self::Unauthorized => "Phiên đăng nhập đã hết. Vui lòng đăng nhập lại.".to_string(),
            Self::Forbidden => {
                "Tài khoản của bạn không có quyền thực hiện thao tác này.".to_string()
            }
            Self::NotFound(message) => message.clone(),
            Self::Conflict(message) => message.clone(),
            Self::BadRequest(message) => message.clone(),
            Self::Server(message) => message.clone(),
            Self::Network(message) => {
                format!("Không kết nối được máy chủ. {message}")
            }
        }
    }

    /// Class cho chip lỗi: 400/409 là lỗi người dùng, 500 là lỗi hệ thống.
    pub fn is_user_error(&self) -> bool {
        matches!(self, Self::Conflict(_) | Self::BadRequest(_))
    }
}

/// Chuyển response lỗi sang `ApiError`. `message` lấy từ body nếu có.
fn classify(status: u16, body: &str) -> ApiError {
    let parsed: Option<Value> = serde_json::from_str(body).ok();
    let message = parsed
        .as_ref()
        .and_then(|value| value.get("message"))
        .and_then(Value::as_str)
        .map(str::to_string);

    match status {
        401 => ApiError::Unauthorized,
        403 => ApiError::Forbidden,
        404 => ApiError::NotFound(message.unwrap_or_else(|| "Không tìm thấy dữ liệu.".to_string())),
        409 => ApiError::Conflict(
            message.unwrap_or_else(|| "Dữ liệu đã thay đổi, vui lòng tải lại.".to_string()),
        ),
        400..=499 => {
            ApiError::BadRequest(message.unwrap_or_else(|| "Yêu cầu không hợp lệ.".to_string()))
        }
        _ => ApiError::Server(
            message.unwrap_or_else(|| "Lỗi máy chủ. Vui lòng thử lại sau.".to_string()),
        ),
    }
}

/// Gửi request và trả JSON gốc (không bóc `data`).
async fn send(
    portal: Portal,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<Value, ApiError> {
    send_with_slug(portal, method, path, body, None).await
}

async fn send_with_slug(
    portal: Portal,
    method: &str,
    path: &str,
    body: Option<&Value>,
    tenant_slug: Option<&str>,
) -> Result<Value, ApiError> {
    if use_mock() {
        return send_mock(portal, method, path, body).await;
    }

    let url = format!("{BASE}{path}");
    let session = auth::current(portal);

    let mut request = match method {
        "GET" => Request::get(&url),
        "POST" => Request::post(&url),
        "PATCH" => Request::patch(&url),
        "PUT" => Request::put(&url),
        "DELETE" => Request::delete(&url),
        other => {
            return Err(ApiError::BadRequest(format!(
                "Phương thức {other} không được hỗ trợ."
            )))
        }
    };

    request = request.header("Content-Type", "application/json");

    // Slug truyền tay (login) thắng slug trong phiên: lúc login chưa có phiên.
    if let Some(slug) = tenant_slug {
        if !slug.is_empty() {
            request = request.header("x-tenant-slug", slug);
        }
    }
    if let Some(session) = &session {
        if !session.token.is_empty() {
            request = request.header("Authorization", &format!("Bearer {}", session.token));
        }
        if portal == Portal::Tenant && !session.slug.is_empty() {
            request = request.header("x-tenant-slug", &session.slug);
        }
    }

    let request = match body {
        Some(payload) => request.json(payload),
        None => request.build(),
    }
    .map_err(|error| ApiError::Network(error.to_string()))?;

    let response = request
        .send()
        .await
        .map_err(|error| ApiError::Network(error.to_string()))?;
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|error| ApiError::Network(error.to_string()))?;

    if (200..300).contains(&status) {
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        return serde_json::from_str(&text)
            .map_err(|error| ApiError::Server(format!("Phản hồi không phải JSON: {error}")));
    }

    let error = classify(status, &text);

    // 401 trên route nghiệp vụ = phiên hết. Không tự chuyển trang khi chính
    // request login thất bại, vì trang login cần hiển thị lý do.
    if error == ApiError::Unauthorized && !path.contains("/auth/") {
        auth::clear(portal);
        if let Some(window) = web_sys::window() {
            let _ = window.location().set_href(portal.login_path());
        }
    }

    Err(error)
}

pub async fn get(portal: Portal, path: &str) -> Result<Value, ApiError> {
    send(portal, "GET", path, None).await
}

pub async fn post(portal: Portal, path: &str, body: &Value) -> Result<Value, ApiError> {
    send(portal, "POST", path, Some(body)).await
}

/// POST kèm `x-tenant-slug` thủ công.
///
/// Chỉ dùng cho `POST /tenant/auth/login`: lúc đó chưa có phiên nên `send`
/// không tự gắn được slug, mà backend lại bắt buộc header này.
pub async fn post_with_tenant_slug(
    portal: Portal,
    path: &str,
    body: &Value,
    tenant_slug: &str,
) -> Result<Value, ApiError> {
    send_with_slug(portal, "POST", path, Some(body), Some(tenant_slug)).await
}

pub async fn patch(portal: Portal, path: &str, body: &Value) -> Result<Value, ApiError> {
    send(portal, "PATCH", path, Some(body)).await
}

pub async fn del(portal: Portal, path: &str) -> Result<Value, ApiError> {
    send(portal, "DELETE", path, None).await
}

/// Gửi file qua `multipart/form-data` dựng tay.
///
/// `gloo-net` không có API FormData, và `web_sys::FormData` + `js_sys` là hai
/// crate mới chỉ để gửi một chuỗi. Multipart là định dạng văn bản có ranh giới
/// cố định, nên dựng thẳng bytes là đủ và vẫn khớp `multer` phía axum.
pub async fn post_file(
    portal: Portal,
    path: &str,
    field: &str,
    file_name: &str,
    content_type: &str,
    bytes: &[u8],
) -> Result<Value, ApiError> {
    post_file_with_slug(portal, path, field, file_name, content_type, bytes, None).await
}

/// Như `post_file` nhưng gửi kèm field chữ thường (ví dụ `codCollected`,
/// `type` cho upload POD).
///
/// Không nhét các field này vào query string: backend đọc chúng từ chính
/// multipart (`UploadController.uploadPOD` của Nest cũng vậy). Đặt sai chỗ thì
/// giá trị bị **bỏ im lặng** — COD tài xế nhập không được lưu, không báo lỗi.
pub async fn post_file_with_fields(
    portal: Portal,
    path: &str,
    field: &str,
    file_name: &str,
    content_type: &str,
    bytes: &[u8],
    fields: &[(&str, String)],
) -> Result<Value, ApiError> {
    post_file_full(
        portal,
        path,
        field,
        file_name,
        content_type,
        bytes,
        fields,
        None,
    )
    .await
}

/// Như `post_file` nhưng gửi kèm `x-tenant-slug` tường minh.
///
/// Super admin không có tenant trong token; tải đơn lên tenant cụ thể phải nói
/// rõ tenant. Không mượn storage của portal tenant để tránh ghi đè phiên người
/// dùng đang mở ở tab khác.
pub async fn post_file_with_slug(
    portal: Portal,
    path: &str,
    field: &str,
    file_name: &str,
    content_type: &str,
    bytes: &[u8],
    tenant_slug: Option<&str>,
) -> Result<Value, ApiError> {
    post_file_full(
        portal,
        path,
        field,
        file_name,
        content_type,
        bytes,
        &[],
        tenant_slug,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn post_file_full(
    portal: Portal,
    path: &str,
    field: &str,
    file_name: &str,
    content_type: &str,
    bytes: &[u8],
    fields: &[(&str, String)],
    tenant_slug: Option<&str>,
) -> Result<Value, ApiError> {
    // Ranh giới phải không xuất hiện trong nội dung file.
    let mut boundary = "----smartlogi-upload".to_string();
    let mut counter = 0;
    while contains_bytes(bytes, boundary.as_bytes()) {
        counter += 1;
        boundary = format!("----smartlogi-upload-{counter}");
    }

    let body =
        build_multipart_with_fields(&boundary, field, file_name, content_type, bytes, fields);

    // Mock: chuyển cho backend mini trong trình duyệt, để luồng tải tệp (POD,
    // nhập đơn) vẫn bấm được và phản ánh lên UI. Route nào chưa mô phỏng được
    // (vd nhập đơn CSV) thì mock tự trả lỗi có lý do, không trả thành công giả.
    if use_mock() {
        let mut payload = serde_json::json!({
            "fileName": file_name,
            "contentType": content_type,
            "size": bytes.len(),
        });
        if let Some(object) = payload.as_object_mut() {
            for (key, value) in fields {
                object.insert((*key).to_string(), Value::String(value.clone()));
            }
        }
        return send_mock(portal, "POST", path, Some(&payload)).await;
    }

    let url = format!("{BASE}{path}");
    let mut request = Request::post(&url).header(
        "Content-Type",
        &format!("multipart/form-data; boundary={boundary}"),
    );
    if let Some(session) = auth::current(portal) {
        if !session.token.is_empty() {
            request = request.header("Authorization", &format!("Bearer {}", session.token));
        }
        if portal == Portal::Tenant && !session.slug.is_empty() {
            request = request.header("x-tenant-slug", &session.slug);
        }
    }
    if let Some(slug) = tenant_slug.filter(|slug| !slug.trim().is_empty()) {
        request = request.header("x-tenant-slug", slug.trim());
    }

    let request = request
        .body(body)
        .map_err(|error| ApiError::Network(error.to_string()))?;
    let response = request
        .send()
        .await
        .map_err(|error| ApiError::Network(error.to_string()))?;
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|error| ApiError::Network(error.to_string()))?;

    if (200..300).contains(&status) {
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        return serde_json::from_str(&text)
            .map_err(|error| ApiError::Server(format!("Phản hồi không phải JSON: {error}")));
    }

    Err(classify(status, &text))
}

/// Dựng thân multipart. Tách khỏi `post_file` để test được không cần wasm.
pub fn build_multipart(
    boundary: &str,
    field: &str,
    file_name: &str,
    content_type: &str,
    bytes: &[u8],
) -> Vec<u8> {
    build_multipart_with_fields(boundary, field, file_name, content_type, bytes, &[])
}

/// Như `build_multipart` nhưng có thêm các field chữ đứng trước phần tệp.
pub fn build_multipart_with_fields(
    boundary: &str,
    field: &str,
    file_name: &str,
    content_type: &str,
    bytes: &[u8],
    fields: &[(&str, String)],
) -> Vec<u8> {
    let mut body: Vec<u8> = Vec::with_capacity(bytes.len() + 256 + fields.len() * 96);
    for (name, value) in fields {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
        );
        body.extend_from_slice(value.as_bytes());
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        format!("Content-Disposition: form-data; name=\"{field}\"; filename=\"{file_name}\"\r\n")
            .as_bytes(),
    );
    body.extend_from_slice(format!("Content-Type: {content_type}\r\n\r\n").as_bytes());
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_matches_nest_global_prefix() {
        assert_eq!(BASE, "/api/v1");
    }

    #[test]
    fn classify_maps_status_to_variant_and_keeps_server_message() {
        let body = r#"{"error":"conflict","message":"Đơn đã giao","statusCode":409}"#;
        assert_eq!(
            classify(409, body),
            ApiError::Conflict("Đơn đã giao".to_string())
        );

        assert_eq!(classify(401, ""), ApiError::Unauthorized);
        assert_eq!(classify(403, ""), ApiError::Forbidden);
        assert_eq!(
            classify(404, r#"{"message":"Không tìm thấy đơn"}"#),
            ApiError::NotFound("Không tìm thấy đơn".to_string())
        );
        assert_eq!(
            classify(422, r#"{"message":"Sai định dạng"}"#),
            ApiError::BadRequest("Sai định dạng".to_string())
        );
    }

    #[test]
    fn classify_falls_back_when_body_is_not_json() {
        match classify(500, "<html>502 Bad Gateway</html>") {
            ApiError::Server(message) => assert!(message.contains("Lỗi máy chủ")),
            other => panic!("phải là Server, nhận {other:?}"),
        }
    }

    #[test]
    fn multipart_body_is_well_formed() {
        // Không có DOM nên test phần dựng bytes qua hàm thuần.
        let bytes = build_multipart("----b", "file", "orders.csv", "text/csv", b"a,b\n1,2\n");
        let text = String::from_utf8(bytes).expect("utf8");
        assert!(text.starts_with("------b\r\n"));
        assert!(text.contains("name=\"file\"; filename=\"orders.csv\""));
        assert!(text.contains("Content-Type: text/csv"));
        assert!(text.contains("a,b\n1,2\n"));
        assert!(text.trim_end().ends_with("------b--"));
    }

    /// `POST /mobile/uploads/pod/{id}` đọc `type`/`codCollected` từ multipart,
    /// không từ query string. Field phải đứng **trước** phần tệp và có đúng
    /// `Content-Disposition` không kèm `filename`, nếu không `multer`/axum coi
    /// đó là tệp và COD bị bỏ qua.
    #[test]
    fn multipart_carries_text_fields_before_the_file() {
        let fields = [
            ("type", "IMAGE".to_string()),
            ("codCollected", "1250000".to_string()),
        ];
        let bytes = build_multipart_with_fields(
            "----b",
            "file",
            "pod_1.jpg",
            "image/jpeg",
            b"jpgbytes",
            &fields,
        );
        let text = String::from_utf8(bytes).expect("utf8");

        let type_at = text.find("name=\"type\"").expect("field type");
        let cod_at = text.find("name=\"codCollected\"").expect("field cod");
        let file_at = text.find("name=\"file\"").expect("field file");
        assert!(
            type_at < file_at && cod_at < file_at,
            "field phải trước tệp"
        );
        assert!(
            !text[type_at..file_at].contains("filename="),
            "field chữ không được có filename"
        );
        assert!(text.contains("1250000"));
        assert!(text.contains("jpgbytes"));
        assert!(text.trim_end().ends_with("------b--"));
    }

    #[test]
    fn multipart_without_fields_matches_the_simple_builder() {
        let plain = build_multipart("----b", "file", "a.csv", "text/csv", b"x");
        let empty = build_multipart_with_fields("----b", "file", "a.csv", "text/csv", b"x", &[]);
        assert_eq!(plain, empty);
    }

    #[test]
    fn boundary_collision_is_detected() {
        assert!(contains_bytes(
            b"xx----smartlogi-uploadxx",
            b"----smartlogi-upload"
        ));
        assert!(!contains_bytes(b"abc", b"----smartlogi-upload"));
        assert!(!contains_bytes(b"", b"x"));
    }

    #[test]
    fn user_errors_are_distinguished_from_server_errors() {
        assert!(ApiError::Conflict("x".into()).is_user_error());
        assert!(ApiError::BadRequest("x".into()).is_user_error());
        assert!(!ApiError::Server("x".into()).is_user_error());
        assert!(!ApiError::Network("x".into()).is_user_error());
        assert!(!ApiError::Forbidden.is_user_error());
    }
}
