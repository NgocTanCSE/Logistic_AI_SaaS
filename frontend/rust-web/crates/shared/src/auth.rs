//! Phiên đăng nhập giữ trong `localStorage`.
//!
//! **Key phải giữ nguyên của 4 portal Next** (`smartlogi_tenant_token`, …).
//! Nếu đổi key, người dùng đang đăng nhập sẽ bị đăng xuất ở lần cutover đầu.

use gloo_storage::{LocalStorage, Storage};
use serde::{Deserialize, Serialize};

/// Portal đang chạy — quyết định key lưu và trang login.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Portal {
    Tenant,
    Customer,
    Pack,
    Admin,
    /// App tài xế (PWA thay bản React Native `frontend/mobile/driver-app`).
    /// Giữ key riêng để đăng nhập tài xế không đá phiên tenant/admin trên cùng
    /// một trình duyệt.
    Driver,
}

impl Portal {
    pub fn token_key(self) -> &'static str {
        match self {
            Self::Tenant => "smartlogi_tenant_token",
            Self::Customer => "smartlogi_customer_token",
            Self::Pack => "smartlogi_pack_token",
            Self::Admin => "smartlogi_admin_token",
            Self::Driver => "smartlogi_driver_token",
        }
    }

    pub fn user_key(self) -> &'static str {
        match self {
            Self::Tenant => "smartlogi_tenant_user",
            Self::Customer => "smartlogi_customer_user",
            Self::Pack => "smartlogi_pack_user",
            Self::Admin => "smartlogi_admin_user",
            Self::Driver => "smartlogi_driver_user",
        }
    }

    /// Chỉ portal tenant lưu slug tenant; ba portal còn lại trả chuỗi rỗng.
    pub fn slug_key(self) -> &'static str {
        match self {
            Self::Tenant => "smartlogi_tenant_slug",
            _ => "",
        }
    }

    pub fn login_path(self) -> &'static str {
        match self {
            Self::Tenant => "/login",
            Self::Customer => "/client/login",
            Self::Pack => "/login",
            Self::Admin => "/admin/login",
            Self::Driver => "/login",
        }
    }
}

/// Phiên đang đăng nhập. `token` là access token JWT do backend phát.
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
}

/// Đọc phiên hiện tại. Thiếu token hoặc JSON hỏng ⇒ `None` (không panic).
pub fn current(portal: Portal) -> Option<Session> {
    let token: String = LocalStorage::get(portal.token_key()).ok()?;
    if token.trim().is_empty() {
        return None;
    }

    let mut session: Session = LocalStorage::get(portal.user_key())
        .ok()
        .and_then(|raw: serde_json::Value| serde_json::from_value(raw).ok())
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

/// Ghi phiên. Lỗi storage (chế độ riêng tư, quota) bị bỏ qua một cách có chủ
/// đích: người dùng vẫn dùng được trong phiên hiện tại, chỉ mất khi tải lại.
pub fn save(portal: Portal, session: &Session) {
    let _ = LocalStorage::set(portal.token_key(), session.token.as_str());

    let user = serde_json::json!({
        "email": session.email,
        "role": session.role,
        "tenantId": if portal == Portal::Tenant { session.slug.as_str() } else { "" },
    });
    let _ = LocalStorage::set(portal.user_key(), user.to_string());

    let slug_key = portal.slug_key();
    if !slug_key.is_empty() {
        let _ = LocalStorage::set(slug_key, session.slug.as_str());
    }
}

/// Xoá phiên. Dùng khi logout và khi nhận 401.
pub fn clear(portal: Portal) {
    LocalStorage::delete(portal.token_key());
    LocalStorage::delete(portal.user_key());
    let slug_key = portal.slug_key();
    if !slug_key.is_empty() {
        LocalStorage::delete(slug_key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_keys_match_the_next_portals() {
        // Đây là hợp đồng với 4 portal Next đang chạy. Đổi key = đăng xuất
        // toàn bộ người dùng ở lần cutover, nên ghim bằng test.
        assert_eq!(Portal::Tenant.token_key(), "smartlogi_tenant_token");
        assert_eq!(Portal::Customer.token_key(), "smartlogi_customer_token");
        assert_eq!(Portal::Pack.token_key(), "smartlogi_pack_token");
        assert_eq!(Portal::Admin.token_key(), "smartlogi_admin_token");
        assert_eq!(Portal::Driver.token_key(), "smartlogi_driver_token");
    }

    #[test]
    fn driver_portal_has_its_own_session() {
        // Tài xế đăng nhập trên cùng điện thoại dùng chung với portal khác
        // không được ghi đè phiên: 5 key phải đôi một khác nhau.
        let keys = [
            Portal::Tenant.token_key(),
            Portal::Customer.token_key(),
            Portal::Pack.token_key(),
            Portal::Admin.token_key(),
            Portal::Driver.token_key(),
        ];
        let unique: std::collections::HashSet<_> = keys.iter().collect();
        assert_eq!(unique.len(), keys.len());
    }

    #[test]
    fn tenant_owns_the_slug_key() {
        assert_eq!(Portal::Tenant.slug_key(), "smartlogi_tenant_slug");
        assert_eq!(Portal::Customer.slug_key(), "");
        assert_eq!(Portal::Pack.slug_key(), "");
        assert_eq!(Portal::Admin.slug_key(), "");
        assert_eq!(Portal::Driver.slug_key(), "");
    }

    #[test]
    fn login_paths_match_route_table() {
        assert_eq!(Portal::Tenant.login_path(), "/login");
        assert_eq!(Portal::Customer.login_path(), "/client/login");
        assert_eq!(Portal::Admin.login_path(), "/admin/login");
    }
}
