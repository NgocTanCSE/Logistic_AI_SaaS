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

//! Ghi nhật ký kiểm toán tập trung vào `system_audit_logs`.
//!
//! Mọi thao tác ghi nghiệp vụ đều gọi `record` với **cùng transaction** của
//! thao tác đó. Nhờ vậy:
//! - audit lỗi ⇒ transaction rollback, thao tác ghi cũng thất bại (không có
//!   thay đổi dữ liệu mà không có dấu vết);
//! - validation/quyền lỗi trả về trước khi ghi nên không sinh dòng audit rác.
//!
//! `system_audit_logs` bật RLS theo `tenant_id`; handler tenant chạy trong
//! transaction đã đặt `app.tenant_id`, còn handler platform dùng transaction
//! `app.bypass_rls=on` (xem `routes/tenant_admin.rs::public_tx`).

use serde_json::Value;
use sqlx::{Postgres, Transaction};

use crate::{auth::AuthUser, error::ApiError, routes::net::ClientIp};

/// Một dòng audit chuẩn bị ghi. Actor/tenant lấy từ claim, IP từ `ClientIp`.
#[derive(Debug, Clone)]
pub struct Entry {
    pub tenant_id: Option<String>,
    pub actor_id: String,
    pub actor_email: String,
    pub action: String,
    pub resource_type: String,
    pub resource_id: Option<String>,
    pub old_values: Option<Value>,
    pub new_values: Option<Value>,
    pub ip_address: String,
}

impl Entry {
    pub fn new(user: &AuthUser, ip: &ClientIp, action: &str, resource_type: &str) -> Self {
        let tenant_id = {
            let value = user.0.tenant_id.trim();
            (!value.is_empty()).then(|| value.to_string())
        };
        let actor_id = user.0.sub.clone();
        let actor_email = {
            let value = user.0.email.trim();
            if value.is_empty() {
                actor_id.clone()
            } else {
                value.to_string()
            }
        };

        Self {
            tenant_id,
            actor_id,
            actor_email,
            action: action.to_string(),
            resource_type: resource_type.to_string(),
            resource_id: None,
            old_values: None,
            new_values: None,
            ip_address: ip.as_str().to_string(),
        }
    }

    /// Ghi đè tenant đích (bắt buộc với hành động platform: tenant đích hoặc
    /// `None` cho thao tác toàn nền tảng như gói dịch vụ).
    pub fn with_tenant(mut self, tenant_id: Option<&str>) -> Self {
        self.tenant_id = tenant_id
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        self
    }

    pub fn with_resource(mut self, resource_id: impl Into<String>) -> Self {
        let value = resource_id.into();
        self.resource_id = (!value.trim().is_empty()).then_some(value);
        self
    }

    pub fn with_old(mut self, value: Value) -> Self {
        self.old_values = Some(value);
        self
    }

    pub fn with_new(mut self, value: Value) -> Self {
        self.new_values = Some(value);
        self
    }
}

/// Tuần tự hoá JSON của giá trị before/after (hoặc `NULL` khi không có).
pub fn values_json(value: Option<&Value>) -> Option<String> {
    value.and_then(|item| serde_json::to_string(item).ok())
}

/// Chép giá trị JSON cũ và ghép metadata vào bản ghi mới.
///
/// Hữu ích cho handler muốn giữ nguyên object `before` rồi thêm vài trường
/// ngữ cảnh (ví dụ `reason`, `source`) vào `new_values`.
pub fn merge_metadata(base: Option<&Value>, patch: &Value) -> Value {
    let mut object = base.and_then(Value::as_object).cloned().unwrap_or_default();
    if let Some(extra) = patch.as_object() {
        for (key, value) in extra {
            object.insert(key.clone(), value.clone());
        }
    }
    Value::Object(object)
}

/// Ghi một dòng `system_audit_logs` trong transaction đang mở.
///
/// Lỗi DB được trả lên handler (`?`) để transaction rollback cùng thao tác ghi.
pub async fn record(tx: &mut Transaction<'static, Postgres>, entry: Entry) -> Result<(), ApiError> {
    let id = uuid::Uuid::new_v4().to_string();
    let old_values = values_json(entry.old_values.as_ref());
    let new_values = values_json(entry.new_values.as_ref());

    sqlx::query(
        r#"INSERT INTO system_audit_logs
             (id, tenant_id, actor_id, actor_email, action, resource_type, resource_id,
              old_values, new_values, ip_address, created_at)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, now())"#,
    )
    .bind(&id)
    .bind(entry.tenant_id.as_deref())
    .bind(&entry.actor_id)
    .bind(&entry.actor_email)
    .bind(&entry.action)
    .bind(&entry.resource_type)
    .bind(entry.resource_id.as_deref())
    .bind(old_values)
    .bind(new_values)
    .bind(&entry.ip_address)
    .execute(&mut **tx)
    .await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::Claims;
    use serde_json::json;

    fn auth_user(role: &str, email: &str, tenant_id: &str) -> AuthUser {
        AuthUser(Claims {
            sub: "user-1".into(),
            email: email.into(),
            role: role.into(),
            tenant_id: tenant_id.into(),
            tenant_slug: "demo".into(),
            schema_name: "public".into(),
            roles: vec![role.into()],
            permissions: Vec::new(),
            portal: "tenant".into(),
            apps: Vec::new(),
            iat: 0,
            exp: 0,
        })
    }

    #[test]
    fn entry_captures_actor_tenant_and_ip() {
        let user = auth_user("TENANT_ADMIN", "admin@demo.vn", "tenant-1");
        let ip = ClientIp("198.51.100.7".into());
        let entry = Entry::new(&user, &ip, "ORDER_CREATED", "Order")
            .with_resource("order-42")
            .with_old(json!({"status": "NEW"}))
            .with_new(json!({"status": "PACKED"}));

        assert_eq!(entry.tenant_id.as_deref(), Some("tenant-1"));
        assert_eq!(entry.actor_id, "user-1");
        assert_eq!(entry.actor_email, "admin@demo.vn");
        assert_eq!(entry.action, "ORDER_CREATED");
        assert_eq!(entry.resource_type, "Order");
        assert_eq!(entry.resource_id.as_deref(), Some("order-42"));
        assert_eq!(entry.ip_address, "198.51.100.7");
        assert_eq!(entry.old_values, Some(json!({"status": "NEW"})));
        assert_eq!(entry.new_values, Some(json!({"status": "PACKED"})));
    }

    #[test]
    fn entry_platform_actor_has_no_tenant_and_falls_back_email_to_sub() {
        let user = auth_user("SUPER_ADMIN", "", "");
        let ip = ClientIp("10.0.0.1".into());
        let entry = Entry::new(&user, &ip, "PLAN_UPDATED", "SubscriptionPlan");
        assert_eq!(entry.tenant_id, None);
        assert_eq!(entry.actor_email, "user-1");

        let scoped = entry.with_tenant(Some("tenant-9"));
        assert_eq!(scoped.tenant_id.as_deref(), Some("tenant-9"));
        assert_eq!(scoped.with_tenant(Some("  ")).tenant_id, None);
    }

    #[test]
    fn values_json_serializes_before_and_after() {
        let value = json!({"status": "NEW", "items": [1, 2]});
        assert_eq!(
            values_json(Some(&value)),
            Some(r#"{"items":[1,2],"status":"NEW"}"#.to_string())
        );
        assert_eq!(values_json(None), None);
        assert_eq!(values_json(Some(&json!(null))), Some("null".to_string()));
    }

    #[test]
    fn merge_metadata_keeps_base_and_overrides_patch_keys() {
        let base = json!({"status": "PENDING", "amount": 100});
        let merged = merge_metadata(Some(&base), &json!({"status": "APPROVED", "actor": "a"}));
        assert_eq!(
            merged,
            json!({"status": "APPROVED", "amount": 100, "actor": "a"})
        );
        assert_eq!(
            merge_metadata(None, &json!({"reason": "manual"})),
            json!({"reason": "manual"})
        );
    }
}
