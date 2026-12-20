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

//! Chuyển sáng/tối bằng `data-theme` trên `<html>`.
//!
//! Đúng kỹ thuật trong `tasks/design-language.md` §4: đổi thuộc tính, lưu lựa
//! chọn, không animation. Toàn bộ bảng màu tối nằm trong `styles/theme.css`;
//! component không cần biết theme nào đang bật.

use leptos::prelude::*;
use wasm_bindgen::JsCast;

use ui::{Icon, IconName};

/// Key lưu lựa chọn. Dùng chung cho 4 portal để đổi ở portal nào cũng nhớ.
pub const THEME_KEY: &str = "smartlogi_theme";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
    /// Sáng là mặc định: ảnh tham chiếu là dashboard sáng, sạch, chữ đậm trên
    /// nền giấy. Chế độ tối vẫn còn nhưng là lựa chọn, không phải cửa vào.
    #[default]
    Light,
    Dark,
}

impl Theme {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn parse(value: &str) -> Self {
        if value.eq_ignore_ascii_case("dark") {
            Self::Dark
        } else {
            Self::Light
        }
    }

    pub fn toggled(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        }
    }

    /// Nhãn nút: nói **việc nút sẽ làm**, không phải trạng thái hiện tại.
    pub fn toggle_label(self) -> &'static str {
        match self {
            Self::Light => "Tối",
            Self::Dark => "Sáng",
        }
    }
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

/// Theme đã lưu. Không có thì dùng **sáng** — bản sáng là cửa vào mặc định,
/// bản tối chỉ bật khi người dùng chọn.
pub fn current() -> Theme {
    if let Some(value) = storage().and_then(|store| store.get_item(THEME_KEY).ok().flatten()) {
        return Theme::parse(&value);
    }
    Theme::Light
}

/// Ghi `data-theme` lên `<html>` và lưu lựa chọn.
pub fn apply(theme: Theme) {
    if let Some(window) = web_sys::window() {
        if let Some(document) = window.document() {
            if let Some(root) = document.document_element() {
                if let Some(element) = root.dyn_ref::<web_sys::HtmlElement>() {
                    let _ = element.set_attribute("data-theme", theme.as_str());
                }
            }
        }
    }
    if let Some(store) = storage() {
        let _ = store.set_item(THEME_KEY, theme.as_str());
    }
}

/// Áp theme đã lưu ngay khi wasm khởi động, trước khi người dùng thấy nội dung.
pub fn init() {
    apply(current());
}

/// Nút chuyển theme: icon mặt trăng khi đang sáng (bấm để sang tối),
/// icon mặt trời khi đang tối (bấm để sang sáng).
#[component]
pub fn ThemeToggle() -> impl IntoView {
    let (theme, set_theme) = signal(current());
    let toggle = move |_| {
        let next = theme.get_untracked().toggled();
        apply(next);
        set_theme.set(next);
    };
    let next_label = move || match theme.get() {
        Theme::Light => "Chuyển sang giao diện tối",
        Theme::Dark => "Chuyển sang giao diện sáng",
    };

    view! {
        <button
            type="button"
            class="sl-icon-btn flex h-10 w-10 items-center justify-center rounded-[12px] text-ink-soft hover:text-ink"
            aria-label=next_label
            title=next_label
            on:click=toggle
        >
            {move || match theme.get() {
                Theme::Light => view! { <Icon name=IconName::Moon class="h-[18px] w-[18px]" /> }.into_any(),
                Theme::Dark => view! { <Icon name=IconName::Sun class="h-[18px] w-[18px]" /> }.into_any(),
            }}
        </button>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_dark_as_dark() {
        assert_eq!(Theme::parse("dark"), Theme::Dark);
        assert_eq!(Theme::parse("DARK"), Theme::Dark);
        assert_eq!(Theme::parse("light"), Theme::Light);
        assert_eq!(Theme::parse(""), Theme::Light);
        assert_eq!(Theme::parse("darkk"), Theme::Light);
    }

    /// Bản sáng là cửa vào mặc định: `Theme::default()` phải trùng với
    /// `current()` khi chưa có lựa chọn nào được lưu.
    #[test]
    fn default_theme_is_light_and_has_no_stored_choice() {
        assert_eq!(Theme::default(), Theme::Light);
        // Chưa từng bấm đổi thì `current()` trả mặc định, không phải tối.
        assert_eq!(Theme::default(), Theme::parse(""));
    }

    #[test]
    fn toggle_round_trips() {
        assert_eq!(Theme::Light.toggled(), Theme::Dark);
        assert_eq!(Theme::Dark.toggled(), Theme::Light);
    }

    #[test]
    fn labels_describe_the_next_action() {
        assert_eq!(Theme::Light.toggle_label(), "Tối");
        assert_eq!(Theme::Dark.toggle_label(), "Sáng");
    }
}
