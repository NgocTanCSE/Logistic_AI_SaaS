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

//! Ô tìm kiếm toàn cục trên masthead — chế độ ĐỌC.
//!
//! Bản cũ để input không có hành động. Bản này nối thật: Enter chuyển sang
//! trang danh sách của portal kèm `?q=`, trang đọc tham số đó vào bộ lọc.
//! Pack và Driver không có danh sách cần tìm nên **không render ô** (không để
//! control chết).

use leptos::prelude::*;
use leptos_router::hooks::use_navigate;
use wasm_bindgen::JsCast;

use shared::auth::Portal;
use ui::{Icon, IconName};

/// Trang đích cho từng portal. `None` nghĩa là portal không dùng tìm kiếm.
///
/// Path phải là đường **bên trong site** (router đã có `base`), không kèm tiền
/// tố `/client/`, `/admin/`, `/finance/`: trước đây trộn cả hai kiểu nên ba
/// portal điều hướng tới `/client/client/orders` và rơi vào trang 404.
pub fn search_target(portal: Portal) -> Option<&'static str> {
    match portal {
        Portal::Tenant => Some("/orders"),
        Portal::Warehouse => Some("/inventory"),
        Portal::Logistics => Some("/drivers"),
        // Kế toán không có danh sách đơn; `/cod` là bảng nghiệp vụ không đọc
        // `?q=`, nên đích tìm kiếm là danh sách hoá đơn (có bộ lọc thật).
        Portal::Accounting => Some("/invoices"),
        Portal::Customer => Some("/orders"),
        Portal::Admin => Some("/orders"),
        Portal::Pack | Portal::Driver => None,
    }
}

/// Gợi ý trong ô tìm kiếm theo thứ mà portal thật sự có.
///
/// Một câu "Tìm mã đơn, người nhận…" ở portal kho khiến người dùng gõ SKU rồi
/// bị đưa sang trang tồn kho trống — nhãn phải khớp nội dung đích.
pub fn search_placeholder(portal: Portal) -> &'static str {
    match portal {
        Portal::Warehouse => "Tìm SKU, tên sản phẩm…",
        Portal::Logistics => "Tìm tài xế, biển số…",
        Portal::Accounting => "Tìm hoá đơn, khách hàng…",
        _ => "Tìm mã đơn, người nhận…",
    }
}

/// Giải mã `%20`, `%C3%A9`… trong query. Viết tay để test được trên host
/// (không gọi `js_sys::decode_uri_component`, hàm đó chỉ chạy trong wasm).
pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = &input[index + 1..index + 3];
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                out.push(byte);
                index += 3;
                continue;
            }
        }
        if bytes[index] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[index]);
        }
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Đọc một tham số từ query string dạng `a=1&b=2` (đã hoặc chưa mã hoá).
pub fn query_param(query: &str, name: &str) -> Option<String> {
    let query = query.trim_start_matches('?');
    for pair in query.split('&') {
        let mut parts = pair.splitn(2, '=');
        let key = parts.next().unwrap_or_default();
        if key == name {
            return Some(percent_decode(parts.next().unwrap_or_default()));
        }
    }
    None
}

#[component]
pub fn GlobalSearch(portal: Portal) -> impl IntoView {
    let Some(target) = search_target(portal) else {
        return ().into_any();
    };

    let placeholder = search_placeholder(portal);
    let (text, set_text) = signal(String::new());
    let navigate = use_navigate();

    let submit = move || {
        let value = text.get_untracked();
        let value = value.trim();
        if value.is_empty() {
            return;
        }
        let encoded = js_sys::encode_uri_component(value)
            .as_string()
            .unwrap_or_else(|| value.to_string());
        navigate(&format!("{target}?q={encoded}"), Default::default());
    };

    view! {
        <div class="relative w-[240px] lg:w-[300px] xl:w-[400px] 2xl:w-[460px]">
            <Icon
                name=IconName::Search
                class="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-ink-faint"
            />
            <input
                type="search"
                class="sl-glass-input h-10 w-full rounded-[12px] border border-line bg-surface pl-9 pr-3.5 text-[13px] text-ink outline-none transition-colors placeholder:text-ink-faint focus:border-accent focus:ring-2 focus:ring-accent/15"
                placeholder=placeholder
                aria-label="Tìm kiếm"
                prop:value=move || text.get()
                on:input=move |event| {
                    let target = event
                        .target()
                        .and_then(|target| target.dyn_into::<web_sys::HtmlInputElement>().ok());
                    if let Some(input) = target {
                        set_text.set(input.value());
                    }
                }
                on:keydown=move |event| {
                    if event.key() == "Enter" {
                        event.prevent_default();
                        submit();
                    }
                }
            />
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_vietnamese_query() {
        assert_eq!(percent_decode("Nguy%E1%BB%85n"), "Nguyễn");
        assert_eq!(percent_decode("SLG+001"), "SLG 001");
        // Chuỗi hỏng vẫn trả về nguyên trạng, không panic.
        assert_eq!(percent_decode("100%"), "100%");
    }

    #[test]
    fn reads_only_the_requested_param() {
        assert_eq!(
            query_param("?q=SLG-1&page=2", "q"),
            Some("SLG-1".to_string())
        );
        assert_eq!(query_param("page=2&q=abc", "q"), Some("abc".to_string()));
        assert_eq!(query_param("page=2", "q"), None);
    }

    /// Đích tìm kiếm phải nằm trong chính site đang mở: không bắt đầu bằng
    /// `/client/`, `/admin/`, `/warehouse/`… vì `use_navigate` đã tính base.
    #[test]
    fn search_target_stays_inside_the_site() {
        for portal in [
            Portal::Tenant,
            Portal::Warehouse,
            Portal::Logistics,
            Portal::Accounting,
            Portal::Customer,
            Portal::Admin,
        ] {
            let target = search_target(portal).expect("portal có tìm kiếm");
            assert!(
                !target.starts_with("/client/")
                    && !target.starts_with("/admin/")
                    && !target.starts_with("/warehouse/")
                    && !target.starts_with("/logistics/")
                    && !target.starts_with("/finance/")
                    && !target.starts_with("/ops/"),
                "đích tìm kiếm của {portal:?} chứa tiền tố site: {target}"
            );
            assert!(target.starts_with('/'), "đích tương đối: {target}");
        }
    }

    #[test]
    fn pack_and_driver_have_no_search_target() {
        assert_eq!(search_target(Portal::Pack), None);
        assert_eq!(search_target(Portal::Driver), None);
        assert_eq!(search_target(Portal::Tenant), Some("/orders"));
    }

    #[test]
    fn placeholder_names_what_the_target_holds() {
        assert_eq!(
            search_placeholder(Portal::Warehouse),
            "Tìm SKU, tên sản phẩm…"
        );
        assert_eq!(
            search_placeholder(Portal::Accounting),
            "Tìm hoá đơn, khách hàng…"
        );
        assert_eq!(
            search_placeholder(Portal::Tenant),
            "Tìm mã đơn, người nhận…"
        );
    }
}
