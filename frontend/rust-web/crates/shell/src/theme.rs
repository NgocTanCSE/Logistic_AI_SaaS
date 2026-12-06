//! Chuyển sáng/tối bằng `data-theme` trên `<html>`.
//!
//! Đúng kỹ thuật trong `tasks/design-language.md` §4: đổi thuộc tính, lưu lựa
//! chọn, không animation. Toàn bộ bảng màu tối nằm trong `styles/theme.css`;
//! component không cần biết theme nào đang bật.

use leptos::prelude::*;
use wasm_bindgen::JsCast;

/// Key lưu lựa chọn. Dùng chung cho 4 portal để đổi ở portal nào cũng nhớ.
pub const THEME_KEY: &str = "smartlogi_theme";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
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

/// Theme đã lưu. Không có thì theo `prefers-color-scheme` của hệ điều hành.
pub fn current() -> Theme {
    if let Some(value) = storage().and_then(|store| store.get_item(THEME_KEY).ok().flatten()) {
        return Theme::parse(&value);
    }

    let prefers_dark = web_sys::window()
        .and_then(|window| {
            window
                .match_media("(prefers-color-scheme: dark)")
                .ok()
                .flatten()
        })
        .map(|query| query.matches())
        .unwrap_or(false);
    if prefers_dark {
        Theme::Dark
    } else {
        Theme::Light
    }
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

/// Nút chuyển theme. Chỉ chữ, không icon (AGENTS §5).
#[component]
pub fn ThemeToggle() -> impl IntoView {
    let (theme, set_theme) = signal(current());
    let toggle = move |_| {
        let next = theme.get_untracked().toggled();
        apply(next);
        set_theme.set(next);
    };

    view! {
        <button
            type="button"
            class="rounded-md border border-line px-2 py-1 text-[11px] font-medium text-ink-soft transition-colors hover:bg-surface-alt hover:text-ink"
            aria-label="Đổi giao diện sáng tối"
            title="Đổi giao diện sáng tối"
            on:click=toggle
        >
            {move || theme.get().toggle_label()}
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
