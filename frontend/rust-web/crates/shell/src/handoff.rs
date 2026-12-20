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

//! Thẻ chuyển ứng dụng — dùng chung cho mọi portal.
//!
//! Mỗi nhóm chức năng chỉ sống trong **một** app sở hữu (xem
//! `domain::app::APPS`). Portal khác không dựng bản sao rỗng: nó để một thẻ
//! dẫn sang đúng app, kèm lý do. Nhờ vậy không có hai màn hình cho một công
//! việc và người dùng luôn biết nơi xử lý thật.
//!
//! Danh mục app phía FE nằm ở `shared::auth::APP_DIRECTORY`; component này chỉ
//! đọc để dựng link nên không cần quyền.

use leptos::prelude::*;

use shared::auth::{app_directory_entry, app_path};
use ui::{PageBar, PartialBanner, StatusTone};

#[component]
pub fn HandoffCard(
    /// Mã app đích (`wms`, `tms`, `fin`, `pack`, …).
    app: &'static str,
    /// Đường dẫn bên trong app đích; rỗng = mở trang đầu của app.
    #[prop(into, optional)]
    inner: String,
    /// Mô tả ngắn việc người dùng đang tìm.
    #[prop(into)]
    reason: String,
) -> impl IntoView {
    let (label, _, _) = app_directory_entry(app).unwrap_or((app, "/", "/"));
    let target = app_path(app, &inner).unwrap_or_else(|| "/".to_string());

    view! {
        <div class="sl-stagger space-y-6">
            <PageBar
                eyebrow="CHUYỂN ỨNG DỤNG"
                title=format!("Việc này thuộc app {label}")
                description="Mỗi ứng dụng sở hữu một nhóm chức năng riêng."
            />

            <div class="max-w-2xl">
                <PartialBanner tone=StatusTone::Info>
                    <span>{reason}</span>
                </PartialBanner>
            </div>

            <a
                href=target
                class="sl-btn inline-flex h-11 items-center rounded-[9px] border border-ink bg-ink px-5 text-[13px] font-semibold text-surface hover:bg-ink/90"
            >
                {format!("Mở app {label} →")}
            </a>

            <p class="max-w-[62ch] text-[11px] leading-5 text-ink-faint">
                "Không phải đăng nhập lại: các app nhân viên dùng chung một phiên. "
                "Tài khoản chưa được gán vai trò cho app này sẽ thấy thông báo không có quyền."
            </p>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::auth::Portal;

    #[test]
    fn every_portal_app_id_has_a_directory_entry() {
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
            assert!(
                app_directory_entry(portal.app_id()).is_some(),
                "app {} chưa có trong APP_DIRECTORY",
                portal.app_id()
            );
        }
    }

    #[test]
    fn landing_targets_sit_under_their_base() {
        for (id, _, base, landing) in shared::auth::APP_DIRECTORY {
            let path = app_path(id, "").expect("mọi app có path");
            assert!(
                path.starts_with(base),
                "app {id}: landing {path} ra ngoài base {base}"
            );
            assert!(landing.is_empty() || landing.starts_with('/'));
        }
    }

    #[test]
    fn inner_path_keeps_the_app_base() {
        assert_eq!(
            app_path("wms", "inventory/stock-alerts").as_deref(),
            Some("/warehouse/inventory/stock-alerts")
        );
        assert_eq!(app_path("tms", "/sos").as_deref(), Some("/logistics/sos"));
        assert!(app_path("khong-ton-tai", "").is_none());
    }
}
