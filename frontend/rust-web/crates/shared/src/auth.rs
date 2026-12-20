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

//! Phiên đăng nhập giữ trong `localStorage`.
//!
//! **Key phải giữ nguyên của 4 portal Next** (`smartlogi_tenant_token`, …).
//! Nếu đổi key, người dùng đang đăng nhập sẽ bị đăng xuất ở lần cutover đầu.

use gloo_storage::{LocalStorage, Storage};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Portal {
    Tenant,
    Warehouse,
    Logistics,
    Accounting,
    Customer,
    Pack,
    Admin,
    Driver,
}

impl Portal {
    /// Mọi site trong nhóm nhân viên tenant dùng **chung** một phiên: cùng một
    /// origin nên chỉ cần đăng nhập một lần, chuyển site không phải nhập lại.
    pub fn shares_staff_session(self) -> bool {
        matches!(
            self,
            Self::Tenant | Self::Warehouse | Self::Logistics | Self::Accounting | Self::Pack
        )
    }

    pub fn token_key(self) -> &'static str {
        match self {
            Self::Customer => "smartlogi_customer_token",
            Self::Admin => "smartlogi_admin_token",
            Self::Driver => "smartlogi_driver_token",
            Self::Tenant | Self::Warehouse | Self::Logistics | Self::Accounting | Self::Pack => {
                "smartlogi_tenant_token"
            }
        }
    }

    pub fn user_key(self) -> &'static str {
        match self {
            Self::Customer => "smartlogi_customer_user",
            Self::Admin => "smartlogi_admin_user",
            Self::Driver => "smartlogi_driver_user",
            Self::Tenant | Self::Warehouse | Self::Logistics | Self::Accounting | Self::Pack => {
                "smartlogi_tenant_user"
            }
        }
    }

    pub fn slug_key(self) -> &'static str {
        if self.shares_staff_session() {
            "smartlogi_tenant_slug"
        } else {
            ""
        }
    }

    /// Khoá lưu refresh token (token xoay vòng, đổi mỗi lần refresh).
    /// Portal không có nhánh refresh (`Warehouse`/`Logistics`/`Accounting`/
    /// `Pack` share phiên nhân viên của `Tenant`) dùng chung khoá với portal
    /// gốc.
    pub fn refresh_key(self) -> &'static str {
        match self {
            Self::Customer => "smartlogi_customer_refresh",
            Self::Admin => "smartlogi_admin_refresh",
            Self::Driver => "smartlogi_driver_refresh",
            Self::Tenant | Self::Warehouse | Self::Logistics | Self::Accounting | Self::Pack => {
                "smartlogi_tenant_refresh"
            }
        }
    }

    /// Endpoint làm mới access token. `None` với site không có nhánh refresh
    /// riêng — dùng nhánh chung `shares_staff_session()` về `/tenant/auth/refresh`.
    pub fn refresh_endpoint(self) -> &'static str {
        match self {
            Self::Tenant | Self::Warehouse | Self::Logistics | Self::Accounting | Self::Pack => {
                "/tenant/auth/refresh"
            }
            Self::Customer => "/client/auth/refresh",
            Self::Driver => "/mobile/auth/refresh",
            Self::Admin => "/admin/auth/refresh",
        }
    }

    /// `x-portal` gửi khi refresh nếu khác `portal_header()` mặc định: nhóm
    /// site share phiên nhân viên gọi chung `/tenant/auth/refresh` nên phải
    /// tự khai site đang mở (giống lúc login `post_shared_login`).
    pub fn refresh_portal_header(self) -> Option<&'static str> {
        match self {
            Self::Tenant => None,
            Self::Warehouse => Some("warehouse"),
            Self::Logistics => Some("logistics"),
            Self::Accounting => Some("accounting"),
            Self::Pack => Some("pack-station"),
            Self::Customer => None,
            Self::Admin => None,
            Self::Driver => None,
        }
    }

    /// Giá trị header `x-portal` gửi lúc đăng nhập. `Driver` đăng nhập qua route
    /// riêng nên không gửi header.
    pub fn portal_header(self) -> Option<&'static str> {
        match self {
            Self::Tenant => Some("tenant"),
            Self::Warehouse => Some("warehouse"),
            Self::Logistics => Some("logistics"),
            Self::Accounting => Some("accounting"),
            Self::Pack => Some("pack-station"),
            Self::Customer => Some("customer"),
            Self::Admin | Self::Driver => None,
        }
    }

    /// Tiền tố đường dẫn công khai của site trong lần build này.
    ///
    /// Đọc lúc biên dịch (`trunk build --public-url` + `SITE_BASE`). Mặc định
    /// rỗng để cách chạy per-port hiện tại (mỗi portal một cổng, phục vụ ở `/`)
    /// vẫn đúng; khi triển khai 8 site trên một origin (C4) compose đặt
    /// `SITE_BASE=/warehouse/` và edge rewrite tiền tố đó.
    ///
    /// Luôn trả dạng `/<site>/` hoặc `""`: nơi gọi ghép thẳng chuỗi nên phải có
    /// dấu `/` ở cuối, còn `router_base()` cắt nó đi cho `<Router>`.
    pub fn site_base() -> &'static str {
        static BASE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        BASE.get_or_init(|| {
            let raw = option_env!("SITE_BASE").unwrap_or("").trim_matches('/');
            if raw.is_empty() {
                String::new()
            } else {
                format!("/{raw}/")
            }
        })
    }

    /// Như `site_base` nhưng **không** có dấu `/` ở cuối.
    ///
    /// `leptos_router` cắt `/` đầu ở cả base lẫn path rồi `strip_prefix`: base
    /// `"warehouse/"` với path `"warehouse/login"` cho ra `"login"` — mất dấu `/`
    /// đầu, nên `path!("/login")` không khớp và mọi route rơi vào fallback.
    pub fn router_base() -> &'static str {
        Self::site_base().trim_end_matches('/')
    }
    /// Ghép đường dẫn trong site với tiền tố triển khai.
    ///
    /// `<a href>` tuyệt đối **không** được router áp base (Leptos chỉ áp cho
    /// `path!()` và anchor do router bắt), nên mọi link phải đi qua hàm này hoặc
    /// trình duyệt sẽ tải lại cả trang và rơi vào 404 ở edge.
    pub fn site_href(path: &str) -> String {
        let base = Self::site_base();
        let path = path.trim_start_matches('/');
        if base.is_empty() {
            format!("/{path}")
        } else {
            format!("{base}{path}")
        }
    }

    /// Như `site_href` nhưng gắn với một portal cụ thể.
    pub fn href(self, path: &str) -> String {
        Self::site_href(path)
    }

    /// App (sản phẩm) mà site này phục vụ — khớp `id` trong `domain::app::APPS`.
    pub fn app_id(self) -> &'static str {
        match self {
            Self::Tenant => "oms",
            Self::Warehouse => "wms",
            Self::Logistics => "tms",
            Self::Accounting => "fin",
            Self::Pack => "pack",
            Self::Customer => "customer",
            Self::Admin => "platform",
            Self::Driver => "driver",
        }
    }

    /// Trang mở đầu của app khi không có `landing` từ backend.
    pub fn home(self) -> &'static str {
        match self {
            Self::Tenant => "/dashboard",
            Self::Warehouse => "/today",
            Self::Logistics => "/dashboard",
            Self::Accounting => "/dashboard",
            Self::Pack => "/dashboard",
            Self::Customer => "/dashboard",
            Self::Admin => "/dashboard",
            Self::Driver => "/",
        }
    }

    /// Trang đăng nhập của site, đã gồm tiền tố triển khai.
    pub fn login_path(self) -> &'static str {
        match (Self::site_base(), self) {
            ("", Self::Tenant) => "/login",
            ("", Self::Warehouse) => "/login",
            ("", Self::Logistics) => "/login",
            ("", Self::Accounting) => "/login",
            ("", Self::Customer) => "/client/login",
            ("", Self::Pack) => "/login",
            ("", Self::Admin) => "/admin/login",
            ("", Self::Driver) => "/login",
            ("/ops/", _) => "/ops/login",
            ("/warehouse/", _) => "/warehouse/login",
            ("/logistics/", _) => "/logistics/login",
            ("/accounting/", _) => "/accounting/login",
            ("/pack/", _) => "/pack/login",
            ("/client/", _) => "/client/login",
            ("/admin/", _) => "/admin/login",
            ("/driver/", _) => "/driver/login",
            (_, Self::Customer) => "/client/login",
            (_, Self::Admin) => "/admin/login",
            _ => "/login",
        }
    }
}

/// Một app trong phiên — đúng shape `apps[]` backend trả lúc đăng nhập.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppRef {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub path: String,
}

/// Bản sao danh mục app của backend (`domain::app::APPS`) cho chỗ cần dựng
/// link khi phiên chưa có `apps[]` (ví dụ trang handoff).
///
/// `(id, label, base, landing)` — giữ đúng bốn trường dùng để điều hướng; nguồn
/// chuẩn quyền vẫn ở backend.
pub const APP_DIRECTORY: &[(&str, &str, &str, &str)] = &[
    ("oms", "Quản trị đơn", "/ops/", "/dashboard"),
    ("wms", "Kho vận hành", "/warehouse/", "/today"),
    ("pack", "Trạm đóng gói", "/pack/", "/dashboard"),
    ("tms", "Điều phối", "/logistics/", "/dashboard"),
    ("fin", "Kế toán", "/accounting/", "/dashboard"),
    ("customer", "Cổng khách hàng", "/client/", "/dashboard"),
    ("platform", "Nền tảng", "/admin/", "/dashboard"),
    ("driver", "Ứng dụng tài xế", "/driver/", "/"),
];

/// Nhãn + base + landing của một app, `None` khi id lạ.
pub fn app_directory_entry(app_id: &str) -> Option<(&'static str, &'static str, &'static str)> {
    APP_DIRECTORY
        .iter()
        .find(|(id, _, _, _)| *id == app_id)
        .map(|(_, label, base, landing)| (*label, *base, *landing))
}

/// Đường dẫn tuyệt đối tới một màn trong app đích.
///
/// `inner` rỗng → trang mở đầu của app. Dùng để dựng thẻ handoff mà không phải
/// hard-code tiền tố `/warehouse/`, `/logistics/` ở từng trang.
pub fn app_path(app_id: &str, inner: &str) -> Option<String> {
    let (_, base, landing) = app_directory_entry(app_id)?;
    let inner = inner.trim();
    if inner.is_empty() {
        Some(format!("{base}{}", landing.trim_start_matches('/')))
    } else {
        Some(format!("{base}{}", inner.trim_start_matches('/')))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub permissions: Vec<String>,
    /// App tài khoản vào được, do backend tính từ toàn bộ vai trò. Phiên cũ
    /// chưa có trường này (rỗng) thì launcher suy từ `role` như trước.
    #[serde(default)]
    pub apps: Vec<AppRef>,
}

impl Session {
    /// Quyền của phiên. `SUPER_ADMIN` được backend cấp `permissions: []` vì
    /// `Claims::allows` bỏ qua danh sách cho vai trò này; FE phải giữ đúng hợp
    /// đồng đó, nếu không nav của app Nền tảng bị lọc sạch (chỉ còn Hồ sơ).
    pub fn allows(&self, permission: &str) -> bool {
        if self.role == "SUPER_ADMIN" || self.permissions.iter().any(|value| value == "*") {
            return true;
        }
        self.permissions.iter().any(|value| value == permission)
    }

    pub fn can_enter(&self, app_id: &str) -> bool {
        self.apps.iter().any(|app| app.id == app_id)
    }

    /// Trang mở đầu tiên trong phiên; rỗng khi phiên chưa có `apps`.
    pub fn landing(&self) -> String {
        self.apps
            .first()
            .map(|app| app.path.clone())
            .unwrap_or_default()
    }
}

/// Đích chuyển sau đăng nhập.
///
/// `landing` backend trả là đường dẫn **tuyệt đối theo tiền tố edge**, ví dụ
/// `/warehouse/today` hay `/admin/dashboard`. Site đang chạy có thể phục vụ ở
/// gốc (`/`, chế độ mỗi portal một cổng) hoặc dưới một tiền tố (`/warehouse/`).
///
/// Vì vậy luôn cắt base của **chính app** khỏi landing rồi ghép lại bằng
/// `site_href` — một công thức đúng cho cả hai chế độ, và landing của app khác
/// vẫn giữ nguyên tuyệt đối vì base không khớp.
pub fn landing_target(portal: Portal, landing: &str) -> String {
    landing_target_in(portal, landing, Portal::site_base())
}

/// Đích chuyển sau khi đăng nhập **tại một site cụ thể**.
///
/// Khác `landing_target`: `landing` backend tính theo toàn bộ vai trò, nên một
/// quản lý kho đăng nhập ở trạm đóng gói nhận `/warehouse/today` và bị đá sang
/// site kho — người dùng vừa mở `/pack/login` lại thấy màn của site khác.
/// Landing ngoài app của site này thì rơi về trang mở đầu của chính site.
pub fn landing_target_own(portal: Portal, landing: &str) -> String {
    match own_landing_inner(portal, landing.trim()) {
        Some(_) => landing_target(portal, landing),
        None => landing_target(portal, ""),
    }
}

fn landing_target_in(portal: Portal, landing: &str, base: &str) -> String {
    let landing = landing.trim();
    let inner = own_landing_inner(portal, landing);
    match inner {
        Some(inner) => {
            let inner = format!("/{}", inner.trim_start_matches('/'));
            if base.is_empty() {
                inner
            } else {
                format!("{base}{}", inner.trim_start_matches('/'))
            }
        }
        None if landing.is_empty() => {
            if base.is_empty() {
                portal.home().to_string()
            } else {
                format!("{base}{}", portal.home().trim_start_matches('/'))
            }
        }
        None => landing.to_string(),
    }
}

/// Landing có thuộc app của portal này không; `Some` là phần bên trong base.
fn own_landing_inner(portal: Portal, landing: &str) -> Option<&str> {
    if landing.is_empty() {
        return None;
    }
    let app_base = APP_DIRECTORY
        .iter()
        .find(|(id, _, _, _)| *id == portal.app_id())
        .map(|(_, _, base, _)| *base)?;
    landing.strip_prefix(app_base)
}

pub fn current(portal: Portal) -> Option<Session> {
    let token: String = LocalStorage::get(portal.token_key()).ok()?;
    if token.trim().is_empty() {
        return None;
    }

    let mut session: Session = LocalStorage::get(portal.user_key())
        .ok()
        .and_then(|raw: serde_json::Value| match raw {
            serde_json::Value::String(inner) => serde_json::from_str(&inner).ok(),
            object => serde_json::from_value(object).ok(),
        })
        .unwrap_or_default();
    session.token = token;

    if session.slug.is_empty() {
        let slug_key = portal.slug_key();
        if !slug_key.is_empty() {
            session.slug = LocalStorage::get::<String>(slug_key).unwrap_or_default();
        }
    }

    Some(session)
}

pub fn save(portal: Portal, session: &Session) {
    let _ = LocalStorage::set(portal.token_key(), session.token.as_str());

    let user = serde_json::json!({
        "email": session.email,
        "role": session.role,
        "tenantId": if portal.shares_staff_session() { session.slug.as_str() } else { "" },
        "permissions": session.permissions,
        "apps": session.apps,
    });
    let _ = LocalStorage::set(portal.user_key(), user);

    let slug_key = portal.slug_key();
    if !slug_key.is_empty() {
        let _ = LocalStorage::set(slug_key, session.slug.as_str());
    }
}

/// Refresh token đang lưu cho portal (rỗng khi chưa có / phiên cũ).
///
/// Không nằm trong `Session` để không phá struct literal của các trang login
/// (mọi portal tạo `Session { token, role, slug, email, permissions, apps }`
/// mà không cần biết refresh token); `api::send_with_slug_and_portal` tự ghi
/// `refreshToken` vào đây từ response login.
pub fn refresh_token(portal: Portal) -> String {
    LocalStorage::get::<String>(portal.refresh_key())
        .map(|value| value.trim().to_string())
        .unwrap_or_default()
}

/// Lưu refresh token mới (sau login/refresh). Chuỗi rỗng thì xoá.
pub fn save_refresh_token(portal: Portal, token: &str) {
    let token = token.trim();
    if token.is_empty() {
        LocalStorage::delete(portal.refresh_key());
    } else {
        let _ = LocalStorage::set(portal.refresh_key(), token);
    }
}

/// Cập nhật cặp token sau khi refresh thành công, giữ nguyên phần hồ sơ
/// (role, email, slug, permissions, apps) đã lưu.
///
/// Refresh response backend chỉ có `accessToken`/`refreshToken` (+ role,
/// permissions, apps) nên không gọi lại `save` với hồ sơ rỗng — nếu không
/// email, slug người dùng đang đăng nhập sẽ bị xoá khỏi `localStorage`.
pub fn update_tokens(portal: Portal, token: &str, refresh_token: &str) {
    if token.trim().is_empty() {
        return;
    }
    let _ = LocalStorage::set(portal.token_key(), token);
    if !refresh_token.trim().is_empty() {
        let _ = LocalStorage::set(portal.refresh_key(), refresh_token.trim());
    }
}

/// Slug doanh nghiệp đã đăng nhập thành công lần trước.
///
/// Dùng để **điền sẵn** ô "Mã doanh nghiệp" khi người dùng quay lại. Lần đầu
/// (chưa từng đăng nhập) trả chuỗi rỗng: điền sẵn một slug mẫu khiến người dùng
/// gõ thêm vào ô đã có giá trị và nhận 401 dù gõ đúng.
pub fn remembered_slug() -> String {
    LocalStorage::get::<String>(Portal::Tenant.slug_key()).unwrap_or_default()
}

pub fn clear(portal: Portal) {
    LocalStorage::delete(portal.token_key());
    LocalStorage::delete(portal.user_key());
    LocalStorage::delete(portal.refresh_key());
    let slug_key = portal.slug_key();
    if !slug_key.is_empty() {
        LocalStorage::delete(slug_key);
    }
}

/// Thông tin hồ sơ trích từ response login/refresh của backend.
///
/// `refreshToken` đến từ cùng response; nếu thiếu (phiên cũ / backend chưa
/// nâng cấp) thì rỗng và `api::send` không thử refresh — giữ đúng hành vi cũ.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenPayload {
    #[serde(default, rename = "accessToken")]
    pub access_token: String,
    #[serde(default, rename = "refreshToken")]
    pub refresh_token: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub apps: Vec<AppRef>,
    #[serde(default)]
    pub landing: String,
    #[serde(default)]
    pub slug: String,
}

impl TokenPayload {
    /// Đọc response refresh: chấp nhận cả camelCase lẫn snake_case (nhánh
    /// legacy `refresh-token` trước đây trả `access_token`).
    pub fn from_value(value: &serde_json::Value) -> Self {
        let access = value
            .get("accessToken")
            .or_else(|| value.get("access_token"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string();
        let refresh = value
            .get("refreshToken")
            .or_else(|| value.get("refresh_token"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string();
        let role = value
            .get("role")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string();
        let permissions = value
            .get("permissions")
            .and_then(serde_json::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let apps: Vec<AppRef> = value
            .get("apps")
            .cloned()
            .and_then(|raw| serde_json::from_value(raw).ok())
            .unwrap_or_default();
        let landing = value
            .get("landing")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string();
        let slug = value
            .get("slug")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string();
        Self {
            access_token: access,
            refresh_token: refresh,
            role,
            permissions,
            apps,
            landing,
            slug,
        }
    }

    pub fn has_tokens(&self) -> bool {
        !self.access_token.trim().is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_keys_match_the_next_portals() {
        assert_eq!(Portal::Tenant.token_key(), "smartlogi_tenant_token");
        assert_eq!(Portal::Customer.token_key(), "smartlogi_customer_token");
        assert_eq!(Portal::Admin.token_key(), "smartlogi_admin_token");
        assert_eq!(Portal::Driver.token_key(), "smartlogi_driver_token");
    }

    #[test]
    fn refresh_keys_and_endpoints_follow_the_portal() {
        assert_eq!(Portal::Tenant.refresh_key(), "smartlogi_tenant_refresh");
        assert_eq!(Portal::Customer.refresh_key(), "smartlogi_customer_refresh");
        assert_eq!(Portal::Admin.refresh_key(), "smartlogi_admin_refresh");
        assert_eq!(Portal::Driver.refresh_key(), "smartlogi_driver_refresh");
        // Các site share phiên nhân viên dùng chung khoá refresh và nhánh
        // `/tenant/auth/refresh`, tự khai `x-portal` theo site đang mở.
        for portal in [
            Portal::Warehouse,
            Portal::Logistics,
            Portal::Accounting,
            Portal::Pack,
        ] {
            assert_eq!(portal.refresh_key(), Portal::Tenant.refresh_key());
            assert_eq!(portal.refresh_endpoint(), "/tenant/auth/refresh");
            assert!(portal.refresh_portal_header().is_some());
        }

        assert_eq!(Portal::Customer.refresh_endpoint(), "/client/auth/refresh");
        assert_eq!(Portal::Driver.refresh_endpoint(), "/mobile/auth/refresh");
        assert_eq!(Portal::Admin.refresh_endpoint(), "/admin/auth/refresh");
        assert_eq!(Portal::Tenant.refresh_portal_header(), None);
        assert_eq!(Portal::Admin.refresh_portal_header(), None);
    }

    #[test]
    fn token_payload_reads_camel_and_legacy_snake_case() {
        let camel = serde_json::json!({
            "ok": true,
            "accessToken": "a.b.c",
            "refreshToken": "d.e.f",
            "role": "TENANT_ADMIN",
            "permissions": ["orders:read"],
            "landing": "/ops/dashboard",
            "apps": [{ "id": "oms", "label": "Quản trị đơn", "path": "/ops/dashboard" }],
        });
        let payload = TokenPayload::from_value(&camel);
        assert_eq!(payload.access_token, "a.b.c");
        assert_eq!(payload.refresh_token, "d.e.f");
        assert_eq!(payload.role, "TENANT_ADMIN");
        assert_eq!(payload.permissions, vec!["orders:read".to_string()]);
        assert_eq!(payload.apps.len(), 1);
        assert_eq!(payload.landing, "/ops/dashboard");
        assert!(payload.has_tokens());

        let legacy = serde_json::json!({
            "access_token": "x.y.z",
            "refresh_token": "r.s.t",
        });
        let payload = TokenPayload::from_value(&legacy);
        assert_eq!(payload.access_token, "x.y.z");
        assert_eq!(payload.refresh_token, "r.s.t");
        assert!(payload.apps.is_empty());

        // Response lõi: không access token ⇒ caller không được coi là thành công.
        let broken = serde_json::json!({ "ok": true });
        assert!(!TokenPayload::from_value(&broken).has_tokens());
    }

    #[test]
    fn session_struct_literal_keeps_its_legacy_fields() {
        // Các trang login tạo `Session { token, role, slug, email, permissions,
        // apps }` không có `refresh_token` — refresh token lưu riêng ở
        // `Portal::refresh_key()` để không phá struct literal ngoài phạm vi.
        let session = Session {
            token: "a.b.c".into(),
            role: "SUPER_ADMIN".into(),
            slug: String::new(),
            email: "admin@smartlogi.vn".into(),
            permissions: Vec::new(),
            apps: Vec::new(),
        };
        assert_eq!(session.token, "a.b.c");
    }

    #[test]
    fn staff_sites_share_one_session() {
        for portal in [
            Portal::Tenant,
            Portal::Warehouse,
            Portal::Logistics,
            Portal::Accounting,
            Portal::Pack,
        ] {
            assert!(portal.shares_staff_session());
            assert_eq!(portal.token_key(), "smartlogi_tenant_token");
            assert_eq!(portal.user_key(), "smartlogi_tenant_user");
            assert_eq!(portal.slug_key(), "smartlogi_tenant_slug");
        }
    }

    #[test]
    fn other_sites_keep_their_own_session() {
        for portal in [Portal::Customer, Portal::Admin, Portal::Driver] {
            assert!(!portal.shares_staff_session());
            assert_ne!(portal.token_key(), "smartlogi_tenant_token");
            assert_eq!(portal.slug_key(), "");
        }

        let keys = [
            Portal::Customer.token_key(),
            Portal::Admin.token_key(),
            Portal::Driver.token_key(),
            Portal::Tenant.token_key(),
        ];
        let unique: std::collections::HashSet<_> = keys.iter().collect();
        assert_eq!(unique.len(), keys.len());
    }

    #[test]
    fn login_paths_match_route_table() {
        assert_eq!(Portal::Tenant.login_path(), "/login");
        assert_eq!(Portal::Customer.login_path(), "/client/login");
        assert_eq!(Portal::Pack.login_path(), "/login");
        assert_eq!(Portal::Admin.login_path(), "/admin/login");
        assert_eq!(Portal::Driver.login_path(), "/login");
        assert_eq!(Portal::Warehouse.login_path(), "/login");
    }

    #[test]
    fn href_uses_the_build_time_site_base() {
        let base = Portal::site_base();
        let expected = |path: &str| {
            if base.is_empty() {
                format!("/{path}")
            } else {
                format!("{base}{path}")
            }
        };
        // Base rỗng (chạy per-portal) vẫn phải là đường dẫn tuyệt đối,
        // nếu không `<a href>` thành link tương đối và hỏng khi đang ở
        // đường dẫn sâu (ví dụ `/orders/SLG-...`).
        assert_eq!(Portal::Warehouse.href("/inventory"), expected("inventory"));
        assert_eq!(Portal::Warehouse.href("inventory"), expected("inventory"));
        assert_eq!(
            Portal::Driver.href("/"),
            if base.is_empty() {
                "/".to_string()
            } else {
                base.to_string()
            }
        );
    }

    #[test]
    fn site_base_is_empty_for_the_per_portal_deployment() {
        assert_eq!(Portal::site_base(), "");
    }

    #[test]
    fn router_base_has_no_trailing_slash() {
        let base = Portal::site_base();
        let router = Portal::router_base();
        assert_eq!(router, base.trim_end_matches('/'));
        assert!(!router.ends_with('/'), "router base không được có / cuối");
        if base.is_empty() {
            assert_eq!(router, "");
        } else {
            assert!(router.starts_with('/'), "router base phải bắt đầu bằng /");
        }
    }

    #[test]
    fn portal_header_matches_the_login_allow_list() {
        assert_eq!(Portal::Tenant.portal_header(), Some("tenant"));
        assert_eq!(Portal::Warehouse.portal_header(), Some("warehouse"));
        assert_eq!(Portal::Logistics.portal_header(), Some("logistics"));
        assert_eq!(Portal::Accounting.portal_header(), Some("accounting"));
        assert_eq!(Portal::Pack.portal_header(), Some("pack-station"));
        assert_eq!(Portal::Customer.portal_header(), Some("customer"));
        assert_eq!(Portal::Admin.portal_header(), None);
        assert_eq!(Portal::Driver.portal_header(), None);
    }

    #[test]
    fn session_payload_round_trips_as_object_and_legacy_string() {
        let payload = serde_json::json!({
            "email": "tenant.admin@smartlogi.vn",
            "role": "TENANT_ADMIN",
            "tenantId": "demo-logistics-vn",
        });

        let from_object: Session = serde_json::from_value(payload.clone()).unwrap();
        assert_eq!(from_object.email, "tenant.admin@smartlogi.vn");
        assert_eq!(from_object.role, "TENANT_ADMIN");

        let legacy = serde_json::Value::String(payload.to_string());
        let inner = match legacy {
            serde_json::Value::String(text) => text,
            other => panic!("kỳ vọng chuỗi, nhận {other:?}"),
        };
        let from_legacy: Session = serde_json::from_str(&inner).unwrap();
        assert_eq!(from_legacy.email, "tenant.admin@smartlogi.vn");
        assert_eq!(from_legacy.role, "TENANT_ADMIN");
    }

    #[test]
    fn each_portal_declares_its_app() {
        assert_eq!(Portal::Tenant.app_id(), "oms");
        assert_eq!(Portal::Warehouse.app_id(), "wms");
        assert_eq!(Portal::Logistics.app_id(), "tms");
        assert_eq!(Portal::Accounting.app_id(), "fin");
        assert_eq!(Portal::Pack.app_id(), "pack");
        assert_eq!(Portal::Customer.app_id(), "customer");
        assert_eq!(Portal::Admin.app_id(), "platform");
        assert_eq!(Portal::Driver.app_id(), "driver");
    }

    #[test]
    fn landing_target_works_per_portal_and_under_a_site_base() {
        // Mỗi portal một cổng (base rỗng): cắt base của app rồi phục vụ ở gốc.
        assert_eq!(
            landing_target_in(Portal::Tenant, "/ops/dashboard", ""),
            "/dashboard"
        );
        assert_eq!(
            landing_target_in(Portal::Warehouse, "/warehouse/today", ""),
            "/today"
        );
        assert_eq!(
            landing_target_in(Portal::Admin, "/admin/dashboard", ""),
            "/dashboard"
        );
        assert_eq!(landing_target_in(Portal::Driver, "/driver/", ""), "/");

        // C4 nhiều site chung một origin: ghép lại đúng tiền tố của site.
        assert_eq!(
            landing_target_in(Portal::Warehouse, "/warehouse/today", "/warehouse/"),
            "/warehouse/today"
        );
        assert_eq!(
            landing_target_in(Portal::Tenant, "/ops/dashboard", "/ops/"),
            "/ops/dashboard"
        );

        // Landing của app khác giữ nguyên tuyệt đối.
        assert_eq!(
            landing_target_in(Portal::Tenant, "/warehouse/today", "/ops/"),
            "/warehouse/today"
        );
        assert_eq!(
            landing_target_in(Portal::Tenant, "/warehouse/today", ""),
            "/warehouse/today"
        );
    }

    #[test]
    fn landing_target_falls_back_to_the_app_home() {
        assert_eq!(landing_target_in(Portal::Warehouse, "", ""), "/today");
        assert_eq!(
            landing_target_in(Portal::Warehouse, "", "/warehouse/"),
            "/warehouse/today"
        );
        assert_eq!(landing_target_in(Portal::Driver, "", ""), "/");
    }

    /// Đăng nhập ở trạm đóng gói bằng tài khoản quản lý kho: backend trả landing
    /// `/warehouse/today` (app đầu tiên theo vai trò) và người dùng bị đá sang
    /// site kho. Landing ngoài site đang mở phải rơi về trang đầu của site đó.
    #[test]
    fn own_landing_keeps_the_user_on_the_site_they_logged_in() {
        assert_eq!(
            landing_target_own(Portal::Pack, "/warehouse/today"),
            "/dashboard"
        );
        assert_eq!(
            landing_target_own(Portal::Warehouse, "/warehouse/today"),
            "/today"
        );
        assert_eq!(
            landing_target_own(Portal::Admin, "/admin/dashboard"),
            "/dashboard"
        );
        assert_eq!(landing_target_own(Portal::Pack, ""), "/dashboard");
    }

    #[test]
    fn session_exposes_apps_and_landing() {
        let session = Session {
            apps: vec![
                AppRef {
                    id: "wms".into(),
                    label: "Kho vận hành".into(),
                    path: "/warehouse/today".into(),
                },
                AppRef {
                    id: "pack".into(),
                    label: "Trạm đóng gói".into(),
                    path: "/pack/dashboard".into(),
                },
            ],
            ..Default::default()
        };

        assert!(session.can_enter("wms"));
        assert!(session.can_enter("pack"));
        assert!(!session.can_enter("fin"));
        assert_eq!(session.landing(), "/warehouse/today");
    }

    #[test]
    fn session_allows_wildcard_and_exact_permission() {
        let session = Session {
            permissions: vec!["orders:read".into()],
            ..Session::default()
        };
        assert!(session.allows("orders:read"));
        assert!(!session.allows("orders:create"));

        let wildcard = Session {
            permissions: vec!["*".into()],
            ..Session::default()
        };
        assert!(wildcard.allows("anything:at:all"));
    }

    /// Backend cấp `permissions: []` cho SUPER_ADMIN vì `Claims::allows` bỏ qua
    /// danh sách cho vai trò này. FE phải giữ đúng hợp đồng: nếu không, nav app
    /// Nền tảng bị lọc sạch và người dùng chỉ còn mục Hồ sơ.
    #[test]
    fn super_admin_allows_everything_with_empty_permissions() {
        let session = Session {
            role: "SUPER_ADMIN".into(),
            permissions: Vec::new(),
            ..Session::default()
        };
        assert!(session.allows("tenants:manage"));
        assert!(session.allows("billing:read"));
        assert!(session.allows("audit-logs:read"));
        assert!(session.allows("never:declared"));
    }

    #[test]
    fn empty_permissions_for_tenant_role_denies() {
        let session = Session {
            role: "WAREHOUSE_STAFF".into(),
            permissions: Vec::new(),
            ..Session::default()
        };
        assert!(!session.allows("tenants:manage"));
    }

    /// Trang mở đầu của app khách hàng là dashboard của chính nó, không phải
    /// danh sách đơn — landing thiếu phải rơi về đây.
    #[test]
    fn customer_home_is_its_dashboard() {
        assert_eq!(Portal::Customer.home(), "/dashboard");
    }

    /// `Portal::home()` và `APP_DIRECTORY` phải cùng một nguồn với `app_id()`:
    /// lệch một ô là wordmark và landing sau đăng nhập mở hai màn khác nhau.
    #[test]
    fn portal_home_matches_the_directory_landing() {
        for portal in [
            Portal::Tenant,
            Portal::Warehouse,
            Portal::Pack,
            Portal::Logistics,
            Portal::Accounting,
            Portal::Customer,
            Portal::Admin,
            Portal::Driver,
        ] {
            let app_id = portal.app_id();
            let (label, base, landing) =
                app_directory_entry(app_id).expect("portal phải có trong APP_DIRECTORY");
            assert!(!label.is_empty());
            assert_eq!(portal.home(), landing, "home của {portal:?}");
            assert_eq!(
                app_path(app_id, "").as_deref(),
                Some(format!("{base}{}", landing.trim_start_matches('/'))).as_deref(),
                "path của {portal:?}"
            );
        }
    }
}
