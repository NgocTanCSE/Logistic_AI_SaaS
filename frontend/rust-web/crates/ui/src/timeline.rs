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

//! Dòng thời gian — chế độ THỂ HIỆN.
//!
//! Câu hỏi là "đã xảy ra chuyện gì": dòng dọc, đường 1px, chấm 6px theo
//! tone của mốc. Mốc hiện tại dấu bằng chấm teal + nhãn "Hiện tại".

use leptos::prelude::*;

use crate::tone::StatusTone;

/// Một mốc thời gian. `time` là chuỗi hiển thị (đã định dạng `HH:mm` hay
/// `dd/MM` bởi caller); `is_now` đánh dấu mốc hiện tại.
#[derive(Debug, Clone, PartialEq)]
pub struct TimelineItem {
    pub time: String,
    pub title: String,
    pub detail: String,
    pub tone: StatusTone,
    pub is_now: bool,
}

impl TimelineItem {
    pub fn new(
        time: impl Into<String>,
        title: impl Into<String>,
        detail: impl Into<String>,
        tone: StatusTone,
    ) -> Self {
        Self {
            time: time.into(),
            title: title.into(),
            detail: detail.into(),
            tone,
            is_now: false,
        }
    }

    /// Đánh dấu mốc này là "hiện tại": chấm teal + nhãn.
    pub fn now(mut self) -> Self {
        self.is_now = true;
        self
    }
}

/// Dòng thời gian dọc. `items` theo thứ tự thời gian tăng dần (cũ → mới).
#[component]
pub fn Timeline(#[prop(into)] items: Vec<TimelineItem>) -> impl IntoView {
    let nodes = items
        .into_iter()
        .map(|item| {
            let dot_class = if item.is_now {
                "bg-accent"
            } else {
                item.tone.dot_class()
            };
            view! {
                <li class="relative pb-5 last:pb-0">
                    <span
                        class="absolute left-0 top-1.5 h-full w-px bg-line"
                        aria-hidden="true"
                    ></span>
                    <span
                        class=format!(
                            "absolute left-0 top-1.5 h-1.5 w-1.5 rounded-full {}{}",
                            dot_class,
                            if item.is_now { " sl-now-dot" } else { "" }
                        )
                        aria-hidden="true"
                    ></span>
                    <div class="pl-7">
                        <p class="font-mono text-[10px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                            {item.time}
                            {item.is_now.then(|| view! {
                                <span class="ml-1 normal-case text-accent">"Hiện tại"</span>
                            })}
                        </p>
                        <p class="mt-1 text-[12px] font-medium text-ink">{item.title}</p>
                        {(!item.detail.is_empty()).then(|| view! {
                            <p class="mt-0.5 text-[12px] text-ink-soft">{item.detail}</p>
                        })}
                    </div>
                </li>
            }
        })
        .collect_view();

    view! {
        <ol class="sl-timeline border-l border-line py-1">{nodes}</ol>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeline_item_now_marks_current_milestone() {
        let item = TimelineItem::new("14:32", "Đã giao", "Giao thành công", StatusTone::Success);
        assert!(!item.is_now);
        let now = item.now();
        assert!(now.is_now);
        assert_eq!(now.tone, StatusTone::Success);
    }
}
