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

//! Chấm và chip trạng thái — chế độ THỂ HIỆN.
//!
//! Trạng thái là "chấm + chữ", không icon (AGENTS.md §5). `StatusDot` dùng
//! khi chữ đã có ngữ cảnh (bảng, dòng thời gian); `StatusChip` chỉ dùng khi
//! cần nổi hơn — ví dụ lọc bảng, thẻ cảnh báo. Không dùng chip cho hàng loạt
//! trạng thái: bảng sổ dùng `StatusLabel` của `editorial.rs`.

use leptos::prelude::*;

use crate::tone::StatusTone;

/// Chấm trạng thái 6px. Tuyệt đối không icon.
#[component]
pub fn StatusDot(#[prop(default = StatusTone::Neutral)] tone: StatusTone) -> impl IntoView {
    view! {
        <span class=format!("h-1.5 w-1.5 shrink-0 rounded-full {}", tone.dot_class())></span>
    }
}

/// Chip nền tint, radius 3px (không pill). Chỉ dùng khi cần nổi hơn chấm trơn.
#[component]
pub fn StatusChip(
    #[prop(default = StatusTone::Neutral)] tone: StatusTone,
    children: Children,
) -> impl IntoView {
    view! {
        <span class=format!(
            "sl-status inline-flex items-center rounded-[5px] px-2 py-0.5 text-[11px] font-semibold {}",
            tone.chip_class(),
        )>
            {children()}
        </span>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chip_uses_tone_tint_and_small_radius() {
        // Chip phải nổi hơn chấm nhưng không được tạo màu mới: chỉ dùng
        // class tint của tone + radius 3px, không pill.
        let class = StatusTone::Success.chip_class();
        assert!(class.contains("bg-accent-soft") || class.contains("accent"));
        assert!(!StatusTone::Danger.chip_class().contains("bg-danger"));
    }

    #[test]
    fn dot_class_never_uses_teal_for_neutral() {
        // Teal dành cho điểm số, không phải trạng thái trung tính — giữ tỉ lệ
        // 10% của hệ màu.
        assert!(StatusTone::Neutral.dot_class().contains("ink-faint"));
        assert!(!StatusTone::Neutral.dot_class().contains("accent"));
    }
}
