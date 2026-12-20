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

//! Icon vector inline (SVG 24×24, stroke 1.8) cho các nút chức năng.
//!
//! Chỉ dùng cho hành động/điều hướng thật (đổi theme, chuông, tìm kiếm,
//! đóng, menu, tab tài xế…), không icon trang trí. `aria-hidden` mặc định:
//! nhãn đọc được đặt trên nút cha bằng `aria-label`/`title` hoặc `sr-only`.

use leptos::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconName {
    Sun,
    Moon,
    Bell,
    Search,
    Menu,
    Close,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    Check,
    LogOut,
    Home,
    Route,
    Wallet,
    Shield,
    User,
}

fn icon_body(name: IconName) -> AnyView {
    match name {
        IconName::Sun => view! {
            <circle cx="12" cy="12" r="4"/>
            <path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M4.93 19.07l1.41-1.41M17.66 6.34l1.41-1.41"/>
        }.into_any(),
        IconName::Moon => view! {
            <path d="M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8Z"/>
        }.into_any(),
        IconName::Bell => view! {
            <path d="M18 8a6 6 0 0 0-12 0c0 7-3 7-3 9h18c0-2-3-2-3-9"/>
            <path d="M13.73 21a2 2 0 0 1-3.46 0"/>
        }.into_any(),
        IconName::Search => view! {
            <circle cx="11" cy="11" r="7"/>
            <path d="m20 20-4-4"/>
        }.into_any(),
        IconName::Menu => view! {
            <path d="M4 7h16M4 12h16M4 17h16"/>
        }.into_any(),
        IconName::Close => view! {
            <path d="m6 6 12 12M18 6 6 18"/>
        }.into_any(),
        IconName::ChevronDown => view! {
            <path d="m6 9 6 6 6-6"/>
        }.into_any(),
        IconName::ChevronLeft => view! {
            <path d="m15 18-6-6 6-6"/>
        }.into_any(),
        IconName::ChevronRight => view! {
            <path d="m9 18 6-6-6-6"/>
        }.into_any(),
        IconName::Check => view! {
            <path d="m5 12 4 4L19 7"/>
        }.into_any(),
        IconName::LogOut => view! {
            <path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4"/>
            <path d="m16 17 5-5-5-5M21 12H9"/>
        }.into_any(),
        IconName::Home => view! {
            <path d="m3 10.5 9-7.5 9 7.5V21h-6v-6H9v6H3z"/>
        }.into_any(),
        IconName::Route => view! {
            <circle cx="6" cy="19" r="2"/>
            <circle cx="18" cy="5" r="2"/>
            <path d="M8 19h6a4 4 0 0 0 4-4V8M16 5h-4a4 4 0 0 0-4 4v6"/>
        }.into_any(),
        IconName::Wallet => view! {
            <path d="M3 7a2 2 0 0 1 2-2h12v4"/>
            <path d="M3 7v10a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7a2 2 0 0 0-2-2H5a2 2 0 0 1-2-2Z"/>
            <path d="M16 13h2"/>
        }.into_any(),
        IconName::Shield => view! {
            <path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10Z"/>
            <path d="m9 12 2 2 4-4"/>
        }.into_any(),
        IconName::User => view! {
            <circle cx="12" cy="8" r="4"/>
            <path d="M4 21c0-4 4-6 8-6s8 2 8 6"/>
        }.into_any(),
    }
}

/// SVG inline 24×24, kế thừa màu bằng `currentColor`.
#[component]
pub fn Icon(name: IconName, #[prop(optional, into)] class: String) -> impl IntoView {
    let class = if class.is_empty() {
        "h-4 w-4".to_string()
    } else {
        class
    };
    view! {
        <svg
            xmlns="http://www.w3.org/2000/svg"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.8"
            stroke-linecap="round"
            stroke-linejoin="round"
            class=class
            aria-hidden="true"
            focusable="false"
        >
            {icon_body(name)}
        </svg>
    }
}
