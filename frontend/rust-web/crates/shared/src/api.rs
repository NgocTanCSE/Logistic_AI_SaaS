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

//! HTTP client tới `/api/v1`.
//!
//! Luôn gọi API thật `/api/v1` cùng origin với trang tĩnh (nginx của portal
//! proxy `/api/` sang `rust-api`), nên `BASE` là đường dẫn tương đối — không
//! cần biến môi trường, không CORS, không chế độ dữ liệu mô phỏng.
//!
//! Envelope lỗi của backend: `{ "error": "code", "message": "...", "statusCode": 409 }`.
//! `message` được giữ nguyên vì UI hiển thị trực tiếp cho người dùng.

use gloo_net::http::Request;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::task::{Poll, Waker};

use crate::auth::{self, Portal, TokenPayload};

/// Tiền tố chung, trùng `app.setGlobalPrefix('api/v1')` của Nest.
pub const BASE: &str = "/api/v1";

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
    send_with_slug_and_portal(portal, method, path, body, tenant_slug, None).await
}

/// Cửa đăng nhập chung: một form nhận mọi vai trò nội bộ của tenant.
///
/// Gửi `x-portal: staff` để backend không chặn theo site, rồi FE tự chuyển về
/// đúng site theo `role` trả về. Phiên vẫn lưu vào khoá chung của nhóm nhân
/// viên nên vào site nào cũng không phải đăng nhập lại.
pub async fn post_shared_login(body: &Value, tenant_slug: &str) -> Result<Value, ApiError> {
    send_with_slug_and_portal(
        Portal::Tenant,
        "POST",
        "/tenant/auth/login",
        Some(body),
        Some(tenant_slug),
        Some("staff"),
    )
    .await
}

/// Khoá bất đồng bộ 1-lần cho luồng refresh.
///
/// Không dùng `std::sync::Mutex` giữ qua `.await` (clippy cấm và trên wasm
/// đơn luồng sẽ treo tiến trình khi có request thứ hai chờ). Thay vào đó cờ
/// `AtomicBool` + danh sách `Waker`; unlock đánh thức mọi waiter để chúng thử
/// lại — đúng cho wasm đơn luồng và không kéo thêm crate `futures`.
struct RefreshLock {
    locked: AtomicBool,
    waiters: Mutex<Vec<Waker>>,
}

impl RefreshLock {
    const fn new() -> Self {
        Self {
            locked: AtomicBool::new(false),
            waiters: Mutex::new(Vec::new()),
        }
    }

    fn try_acquire(&self) -> bool {
        self.locked
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
    }

    fn release(&self) {
        self.locked.store(false, Ordering::Release);
        let waiters = {
            let mut guard = self
                .waiters
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            std::mem::take(&mut *guard)
        };
        for waker in waiters {
            waker.wake();
        }
    }

    async fn lock(&self) -> RefreshLockGuard<'_> {
        std::future::poll_fn(|cx| {
            if self.try_acquire() {
                return Poll::Ready(());
            }
            {
                let mut guard = self
                    .waiters
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                guard.push(cx.waker().clone());
            }
            // Release có thể đã xảy ra giữa lần thử đầu và lúc đăng ký waker —
            // kiểm lại để không bỏ lỡ thông báo.
            if self.try_acquire() {
                return Poll::Ready(());
            }
            Poll::Pending
        })
        .await;
        RefreshLockGuard(self)
    }
}

struct RefreshLockGuard<'a>(&'a RefreshLock);

impl Drop for RefreshLockGuard<'_> {
    fn drop(&mut self) {
        self.0.release();
    }
}

/// Khoá 1-lần cho luồng refresh: khi nhiều request nghiệp vụ cùng nhận 401
/// (token access hết hạn đồng loạt), chỉ một request gọi `POST .../auth/refresh`
/// — nếu hai request cùng dùng một refresh token, request sau sẽ bị 401 và đá
/// người dùng về trang login dù token vừa mới làm mới.
static REFRESH_LOCK: RefreshLock = RefreshLock::new();

/// Thử làm mới access token bằng refresh token đã lưu.
///
/// Trả `true` khi refresh thành công (token mới đã được ghi vào `localStorage`);
/// `false` khi không có refresh token hoặc backend từ chối — caller khi đó phải
/// đối xử như phiên hết (xoá phiên + chuyển login).
pub async fn try_refresh(portal: Portal) -> bool {
    refresh_session(portal).await.is_some()
}

/// Làm mới phiên và trả access token mới (rỗng khi thất bại).
///
/// Nếu trong lúc chờ lock, request khác đã refresh xong (token trong
/// `localStorage` khác token đã dùng để gửi request) thì coi như thành công
/// và dùng token mới, không gọi refresh lần hai với refresh token vừa xoay vòng.
async fn refresh_session(portal: Portal) -> Option<String> {
    let session = auth::current(portal)?;
    let used_access = session.token.clone();
    if auth::refresh_token(portal).is_empty() {
        return None;
    }

    let _guard = REFRESH_LOCK.lock().await;

    // Kiểm tra lại sau khi lấy lock: request trước có thể vừa refresh xong.
    let latest = auth::current(portal)?;
    if !latest.token.is_empty() && latest.token != used_access {
        return Some(latest.token);
    }
    let refresh_token = auth::refresh_token(portal);
    if refresh_token.is_empty() {
        return None;
    }

    let url = format!("{BASE}{}", portal.refresh_endpoint());
    let body = serde_json::json!({ "refreshToken": refresh_token });
    match send_refresh_request(portal, &url, &body).await {
        RefreshOutcome::Ok(payload) if payload.has_tokens() => {
            auth::update_tokens(portal, &payload.access_token, &payload.refresh_token);
            Some(payload.access_token)
        }
        _ => None,
    }
}

enum RefreshOutcome {
    Ok(TokenPayload),
    /// Token refresh không hợp lệ/hết hạn (401/403) — không thử lại.
    Unauthorized,
    /// Lỗi khác (mạng, 5xx, 400) — coi như thất bại.
    Other,
}

async fn send_refresh_request(portal: Portal, url: &str, body: &Value) -> RefreshOutcome {
    let mut request = Request::post(url).header("Content-Type", "application/json");
    // Nhóm site nhân viên dùng chung `/tenant/auth/refresh` và khai site đang
    // mở bằng `x-portal` như lúc login (`post_shared_login` gửi `staff`).
    if let Some(portal_name) = portal
        .refresh_portal_header()
        .or_else(|| portal.portal_header())
    {
        request = request.header("x-portal", portal_name);
    }
    if let Some(session) = auth::current(portal) {
        if portal.shares_staff_session() && !session.slug.is_empty() {
            request = request.header("x-tenant-slug", &session.slug);
        }
    }
    let request = match request.json(body) {
        Ok(request) => request,
        Err(_) => return RefreshOutcome::Other,
    };
    let Ok(response) = request.send().await else {
        return RefreshOutcome::Other;
    };
    let status = response.status();
    let Ok(text) = response.text().await else {
        return RefreshOutcome::Other;
    };
    if (200..300).contains(&status) {
        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            return RefreshOutcome::Other;
        };
        let payload = TokenPayload::from_value(&value);
        if payload.has_tokens() {
            return RefreshOutcome::Ok(payload);
        }
        return RefreshOutcome::Other;
    }
    if status == 401 || status == 403 {
        RefreshOutcome::Unauthorized
    } else {
        RefreshOutcome::Other
    }
}

/// `true` khi route là chính cửa xác thực (login/refresh/forgot/profile…):
/// 401 ở đó là lỗi người dùng cần hiển thị, không phải phiên hết — không
/// refresh, không chuyển trang.
fn is_auth_route(path: &str) -> bool {
    path.contains("/auth/")
}

async fn send_with_slug_and_portal(
    portal: Portal,
    method: &str,
    path: &str,
    body: Option<&Value>,
    tenant_slug: Option<&str>,
    portal_override: Option<&'static str>,
) -> Result<Value, ApiError> {
    let first = match send_once(portal, method, path, body, tenant_slug, portal_override).await {
        Ok(value) => {
            capture_refresh_token(portal, path, &value);
            return Ok(value);
        }
        Err(error) => error,
    };

    // 401 trên route nghiệp vụ (không phải chính `/auth/...`):
    // - Có refresh token ⇒ thử làm mới đúng portal; thành công thì gửi lại
    //   request đúng một lần (lần gửi lại đọc token mới từ `auth::current`).
    // - Không có refresh token / refresh thất bại ⇒ xoá phiên + chuyển trang
    //   đăng nhập như hành vi cũ.
    if first != ApiError::Unauthorized || is_auth_route(path) {
        return Err(first);
    }

    if refresh_session(portal).await.is_some() {
        match send_once(portal, method, path, body, tenant_slug, portal_override).await {
            Ok(value) => return Ok(value),
            Err(error) => {
                if error == ApiError::Unauthorized {
                    expire_session(portal);
                }
                return Err(error);
            }
        }
    }

    expire_session(portal);
    Err(first)
}

fn expire_session(portal: Portal) {
    auth::clear(portal);
    if let Some(window) = web_sys::window() {
        let _ = window.location().set_href(portal.login_path());
    }
}

/// `true` khi route là response đăng nhập (login/Google) có trả cặp token.
fn is_login_or_google(path: &str) -> bool {
    path.ends_with("/auth/login") || path.ends_with("/auth/google")
}

/// Đọc cặp token từ response login (camelCase chính, chấp nhận snake_case cũ).
fn extract_tokens(value: &Value) -> (String, String) {
    let access = value
        .get("accessToken")
        .or_else(|| value.get("access_token"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    let refresh = value
        .get("refreshToken")
        .or_else(|| value.get("refresh_token"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    (access, refresh)
}

/// Lưu `refreshToken` backend trả trong response đăng nhập (login/Google).
///
/// Các trang login chỉ gọi `auth::save` với `Session` (không có trường
/// refresh token), nên `api` ghi nhận ở đây — mọi portal có được nhánh refresh
/// mà không phải sửa từng trang login. Chỉ nhận route
/// `*/auth/login` hoặc `*/auth/google` để không bắt nhầm payload khác.
fn capture_refresh_token(portal: Portal, path: &str, value: &Value) {
    if !is_login_or_google(path) {
        return;
    }
    let (_, refresh) = extract_tokens(value);
    if !refresh.is_empty() {
        auth::save_refresh_token(portal, &refresh);
    }
}

/// Gửi một request thật tới `/api/v1`, không xử lý 401 (caller quyết định
/// refresh hay hết phiên).
async fn send_once(
    portal: Portal,
    method: &str,
    path: &str,
    body: Option<&Value>,
    tenant_slug: Option<&str>,
    portal_override: Option<&'static str>,
) -> Result<Value, ApiError> {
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

    // Portal do chính site đang chạy quyết định, không do query param: trước đây
    // pack lách bằng `?portal=pack-station`, nghĩa là site nào cũng tự nhận cổng
    // khác mà backend không kiểm được.
    if let Some(portal_name) = portal_override.or_else(|| portal.portal_header()) {
        request = request.header("x-portal", portal_name);
    }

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
        if portal.shares_staff_session() && !session.slug.is_empty() {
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

    // 401 được caller (`send_with_slug_and_portal` / `post_file_full`) xử lý:
    // thử refresh rồi gửi lại, hoặc xoá phiên + chuyển login nếu không refresh được.
    Err(classify(status, &text))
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

/// PUT JSON — dùng cho cập nhật toàn bộ bản ghi (vd sửa gói dịch vụ
/// `PUT /admin/billing/plans/{id}`), khác PATCH chỉ gửi trường thay đổi.
pub async fn put(portal: Portal, path: &str, body: &Value) -> Result<Value, ApiError> {
    send(portal, "PUT", path, Some(body)).await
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

    let url = format!("{BASE}{path}");
    let (status, text) = send_multipart_once(&url, &boundary, &body, portal, tenant_slug).await?;

    if (200..300).contains(&status) {
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        return serde_json::from_str(&text)
            .map_err(|error| ApiError::Server(format!("Phản hồi không phải JSON: {error}")));
    }

    if status == 401 {
        // Upload cũng đi qua luồng refresh như request JSON: mất mạng/refresh
        // lỗi thì hết phiên như cũ; refresh xong thì gửi lại tệp đúng một lần.
        if refresh_session(portal).await.is_some() {
            let (retry_status, retry_text) =
                send_multipart_once(&url, &boundary, &body, portal, tenant_slug).await?;
            if (200..300).contains(&retry_status) {
                if retry_text.trim().is_empty() {
                    return Ok(Value::Null);
                }
                return serde_json::from_str(&retry_text).map_err(|error| {
                    ApiError::Server(format!("Phản hồi không phải JSON: {error}"))
                });
            }
            if retry_status == 401 {
                expire_session(portal);
            }
            return Err(classify(retry_status, &retry_text));
        }
        expire_session(portal);
    }

    Err(classify(status, &text))
}

async fn send_multipart_once(
    url: &str,
    boundary: &str,
    body: &[u8],
    portal: Portal,
    tenant_slug: Option<&str>,
) -> Result<(u16, String), ApiError> {
    let mut request = Request::post(url).header(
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
        .body(body.to_vec())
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
    Ok((status, text))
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

    /// 401 ở chính `/auth/...` (login/refresh/forgot/change-password) không
    /// được kích hoạt refresh + redirect: trang login/cập nhật cần hiển thị
    /// lý do thất bại. Chỉ route nghiệp vụ mới đi luồng hết phiên.
    #[test]
    fn auth_routes_are_not_treated_as_expired_session() {
        assert!(is_auth_route("/admin/auth/login"));
        assert!(is_auth_route("/tenant/auth/change-password"));
        assert!(is_auth_route("/mobile/auth/login"));
        assert!(is_auth_route("/client/auth/refresh"));
        assert!(!is_auth_route("/admin/tenants?limit=100"));
        assert!(!is_auth_route("/mobile/trips"));
        assert!(!is_auth_route("/admin/billing/invoices"));
    }

    #[test]
    fn capture_refresh_token_only_reads_login_and_google_responses() {
        assert!(is_login_or_google("/admin/auth/login"));
        assert!(is_login_or_google("/tenant/auth/login"));
        assert!(is_login_or_google("/mobile/auth/login"));
        assert!(is_login_or_google("/client/auth/login"));
        assert!(is_login_or_google("/admin/auth/google"));
        assert!(!is_login_or_google("/tenant/auth/refresh"));
        assert!(!is_login_or_google("/admin/auth/change-password"));
        assert!(!is_login_or_google("/admin/billing/invoices"));

        let tokens = extract_tokens(&serde_json::json!({
            "accessToken": "a.b.c",
            "refreshToken": "d.e.f",
        }));
        assert_eq!(tokens, ("a.b.c".to_string(), "d.e.f".to_string()));

        let legacy = extract_tokens(&serde_json::json!({
            "access_token": "a.b.c",
            "refresh_token": "d.e.f",
        }));
        assert_eq!(legacy, ("a.b.c".to_string(), "d.e.f".to_string()));

        let missing = extract_tokens(&serde_json::json!({ "accessToken": "a.b.c" }));
        assert_eq!(missing, ("a.b.c".to_string(), String::new()));
    }
}
