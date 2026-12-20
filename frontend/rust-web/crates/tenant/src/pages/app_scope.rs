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

//! Ranh giới app ở phía FE: nhóm đường dẫn nào tenant-web **không** sở hữu.
//!
//! Bản sao nhỏ của `domain::app::APPS` cho phía wasm (không import được crate
//! native). Test ở `app.rs` đối chiếu hai danh sách với nhau, nên thêm app mới
//! hay đổi đường dẫn ở backend mà quên FE là đỏ.
//!
//! Chỉ chứa **tiền tố** đường dẫn; trang cụ thể nằm ở `app.rs`.

/// Tiền tố đường dẫn do app khác sở hữu. tenant-web chỉ dựng thẻ dẫn sang.
pub const FOREIGN_PREFIXES: &[(&str, &str)] = &[
    ("/inventory", "wms"),
    ("/warehouses", "wms"),
    ("/wms", "wms"),
    ("/logistics", "tms"),
    ("/drivers", "tms"),
    ("/finance/cod", "fin"),
    ("/finance/reports", "fin"),
    ("/admin/ai-insights", "tms"),
];

/// `true` khi `path` thuộc app khác (kể cả `/logistics/trips/:id/pod`).
pub fn is_foreign(path: &str) -> bool {
    FOREIGN_PREFIXES
        .iter()
        .any(|(prefix, _)| path == *prefix || path.starts_with(&format!("{prefix}/")))
}

/// app sở hữu `path`; `None` khi tenant-web sở hữu (đơn, khách, IAM, báo cáo).
pub fn owner(path: &str) -> Option<&'static str> {
    FOREIGN_PREFIXES
        .iter()
        .find(|(prefix, _)| path == *prefix || path.starts_with(&format!("{prefix}/")))
        .map(|(_, app)| *app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oms_paths_stay_owned_by_tenant_web() {
        for path in [
            "/orders",
            "/orders/forecast",
            "/dashboard",
            "/users",
            "/roles",
            "/settings",
            "/admin/clients",
        ] {
            assert!(!is_foreign(path), "{path} là việc của tenant-web");
        }
    }

    #[test]
    fn wms_and_tms_paths_are_foreign() {
        assert_eq!(owner("/inventory/stock-alerts"), Some("wms"));
        assert_eq!(owner("/wms/waves"), Some("wms"));
        assert_eq!(owner("/logistics/sos"), Some("tms"));
        assert_eq!(owner("/drivers/ranking"), Some("tms"));
        assert_eq!(owner("/finance/cod"), Some("fin"));
        assert_eq!(owner("/logistics/trips/:id/pod"), Some("tms"));
        assert_eq!(owner("/admin/ai-insights"), Some("tms"));
    }

    #[test]
    fn prefix_match_respects_segment_boundary() {
        // `/inventoryx` không phải `/inventory`.
        assert!(!is_foreign("/inventoryx"));
        assert!(is_foreign("/inventory"));
        assert!(is_foreign("/inventory/receive"));
    }
}
