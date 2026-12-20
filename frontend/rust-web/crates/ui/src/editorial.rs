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

//! Nguyên thuỷ editorial. Port từ `packages/ui-kit` của bản Next cũ, giữ
//! nguyên chuỗi class Tailwind để 4 portal nhìn giống nhau.
//!
//! Quy tắc (AGENTS.md §5, `tasks/design-language.md`):
//! - page title 28px Cormorant Garamond; phụ đề 12px ink-soft.
//! - `MetricBand` là MỘT hàng liền mạch chia bằng hairline, không phải 4 card rời.
//! - Card phẳng: chỉ hairline, radius 8–12px, không shadow.
//! - Không icon, không emoji, không gradient, không pill tròn.

use leptos::prelude::*;

use crate::tone::{MetricTone, StatusTone};

/// Tiêu đề trang. `title` dùng serif; `actions` nằm bên phải.
#[component]
pub fn EditorialPageHeader(
    #[prop(into)] title: String,
    #[prop(optional, into)] eyebrow: Signal<String>,
    #[prop(optional, into)] description: Signal<String>,
    #[prop(optional)] actions: Option<AnyView>,
) -> impl IntoView {
    view! {
        <header class="flex flex-wrap items-end justify-between gap-4 pb-1">
            <div class="min-w-0">
                {move || (!eyebrow.get().is_empty()).then(|| view! {
                    <p class="font-mono text-[11px] font-semibold uppercase tracking-[0.14em] text-accent">
                        {eyebrow.get()}
                    </p>
                })}
                <h1 class="mt-2 text-[28px] font-semibold leading-[34px] tracking-[-0.03em] text-ink">
                    {title}
                </h1>
                {move || (!description.get().is_empty()).then(|| view! {
                    <p class="mt-2 max-w-[70ch] text-[14px] leading-6 text-ink-soft">
                        {description.get()}
                    </p>
                })}
            </div>
            <div class="flex shrink-0 items-center gap-3">{actions}</div>
        </header>
    }
}

/// Một ô chỉ số trong `MetricBand`.
#[derive(Debug, Clone, PartialEq)]
pub struct EditorialMetric {
    pub label: String,
    pub value: String,
    pub meta: Option<String>,
    pub tone: MetricTone,
}

impl EditorialMetric {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            meta: None,
            tone: MetricTone::Default,
        }
    }

    pub fn with_meta(mut self, meta: impl Into<String>) -> Self {
        self.meta = Some(meta.into());
        self
    }

    pub fn with_tone(mut self, tone: MetricTone) -> Self {
        self.tone = tone;
        self
    }
}

/// Hàng chỉ số liền mạch, chia bằng hairline dọc (không card, không shadow).
#[component]
pub fn MetricBand(metrics: Vec<EditorialMetric>) -> impl IntoView {
    // Grid 2 cột ở mobile, 4 ở desktop — đúng ảnh tham chiếu.
    let items = metrics
        .into_iter()
        .map(|metric| {
            view! {
                <div class="border-b border-r border-line bg-surface px-5 py-4">
                    <p class="text-[11px] font-semibold uppercase leading-4 tracking-[0.14em] text-ink-faint">
                        {metric.label}
                    </p>
                    <p class=format!(
                        "mt-2 text-[30px] font-semibold leading-none tracking-[-0.03em] tabular-nums {}",
                        metric.tone.text_class(),
                    )>{metric.value}</p>
                    {metric.meta.map(|text| view! {
                        <p class="mt-1.5 truncate text-[12px] leading-4 text-ink-soft">{text}</p>
                    })}
                </div>
            }
        })
        .collect_view();

    // Dùng border trên từng ô thay vì `divide-y`: `divide-y-0` ở breakpoint
    // không tắt được `divide-y` đã đặt trước đó, nên hàng 2 mất hairline.
    view! {
        <div class="grid grid-cols-2 border-l border-t border-line sm:grid-cols-4">
            {items}
        </div>
    }
}

/// Khối nội dung có tiêu đề nhỏ, hairline dưới tiêu đề.
#[component]
pub fn EditorialSection(
    #[prop(into)] title: String,
    #[prop(optional, into)] eyebrow: Signal<String>,
    #[prop(optional)] action: Option<AnyView>,
    children: Children,
) -> impl IntoView {
    view! {
        <section>
            <div class="flex items-end justify-between gap-3 border-b border-line pb-2">
                <div class="min-w-0">
                    {move || (!eyebrow.get().is_empty()).then(|| view! {
                        <p class="text-[10px] font-semibold uppercase tracking-[0.14em] text-ink-faint">
                            {eyebrow.get()}
                        </p>
                    })}
                    <h2 class="mt-0.5 text-[15px] font-semibold leading-5 tracking-[-0.01em] text-ink">
                        {title}
                    </h2>
                </div>
                {action.map(|node| view! { <div class="shrink-0 text-[12px]">{node}</div> })}
            </div>
            <div class="pt-3">{children()}</div>
        </section>
    }
}

/// Nhãn trạng thái: chấm 6px + chữ. Không icon (AGENTS.md §5).
#[component]
pub fn StatusLabel(
    #[prop(default = StatusTone::Neutral)] tone: StatusTone,
    children: Children,
) -> impl IntoView {
    view! {
        <span class="inline-flex items-center gap-1.5 text-[13px] leading-5">
            <span class=format!("h-1.5 w-1.5 shrink-0 rounded-full {}", tone.dot_class())></span>
            <span class=tone.text_class()>{children()}</span>
        </span>
    }
}

/// Ghi chú trạng thái rỗng. Một dòng, không minh hoạ.
#[component]
pub fn EmptyNote(children: Children) -> impl IntoView {
    view! {
        <p class="text-[13px] leading-5 text-ink-soft">{children()}</p>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metric_builder_sets_optional_fields() {
        let metric = EditorialMetric::new("Tổng đơn", "128")
            .with_meta("trong 24 giờ")
            .with_tone(MetricTone::Success);

        assert_eq!(metric.label, "Tổng đơn");
        assert_eq!(metric.value, "128");
        assert_eq!(metric.meta.as_deref(), Some("trong 24 giờ"));
        assert_eq!(metric.tone, MetricTone::Success);
    }

    #[test]
    fn metric_defaults_to_neutral_tone_and_no_meta() {
        let metric = EditorialMetric::new("Đang giao", "12");
        assert_eq!(metric.tone, MetricTone::Default);
        assert!(metric.meta.is_none());
    }
}
