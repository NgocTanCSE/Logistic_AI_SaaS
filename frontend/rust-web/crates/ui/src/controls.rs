//! Form controls + modal + toast. Port từ `packages/ui-components`, giữ class.

use leptos::prelude::*;

/// Kiểu nút. Primary dùng **ink đặc** (giống CTA đen trong ảnh tham chiếu),
/// không dùng teal — teal để dành cho link và chỉ số.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonVariant {
    #[default]
    Primary,
    Secondary,
    Ghost,
    Danger,
}

impl ButtonVariant {
    pub fn class(self) -> &'static str {
        match self {
            Self::Primary => "bg-ink text-surface hover:bg-ink/90",
            Self::Secondary => "border border-line-strong bg-surface text-ink hover:bg-surface-alt",
            Self::Ghost => "text-ink-soft hover:bg-surface-alt hover:text-ink",
            Self::Danger => "bg-danger text-surface hover:bg-danger/90",
        }
    }
}

#[component]
pub fn Button(
    #[prop(default = ButtonVariant::Primary)] variant: ButtonVariant,
    #[prop(default = false)] disabled: bool,
    #[prop(optional)] on_click: Option<Callback<()>>,
    children: Children,
) -> impl IntoView {
    let class = format!(
        "inline-flex h-9 items-center justify-center gap-1.5 rounded-md px-3 text-[12px] font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/30 {}",
        variant.class(),
    );

    view! {
        <button
            type="button"
            class=class
            disabled=disabled
            on:click=move |_| {
                if let Some(callback) = on_click {
                    callback.run(())
                }
            }
        >
            {children()}
        </button>
    }
}

/// Ô nhập có nhãn phía trên, lỗi phía dưới.
#[component]
pub fn Input(
    #[prop(into)] id: String,
    #[prop(into)] label: String,
    #[prop(into, default = "text".to_string())] type_: String,
    #[prop(into, default = String::new())] value: String,
    #[prop(optional, into, default = String::new())] placeholder: String,
    #[prop(default = false)] disabled: bool,
    #[prop(optional, into)] error: Signal<String>,
    #[prop(optional)] on_input: Option<Callback<String>>,
) -> impl IntoView {
    let has_error = move || !error.get().is_empty();
    let input_class = if has_error() {
        "h-9 w-full rounded-md border border-danger bg-surface px-2.5 text-[12px] text-ink outline-none focus:ring-2 focus:ring-danger/20"
    } else {
        "h-9 w-full rounded-md border border-line bg-surface px-2.5 text-[12px] text-ink outline-none placeholder:text-ink-faint focus:border-accent focus:ring-2 focus:ring-accent/15"
    };

    let error_id = format!("{id}-error");
    let described_by = if has_error() {
        error_id.clone()
    } else {
        String::new()
    };

    view! {
        <div class="flex flex-col gap-1">
            <label for=id.clone() class="text-[11px] font-medium text-ink-soft">{label}</label>
            <input
                id=id
                type=type_
                class=input_class
                value=value
                placeholder=placeholder
                disabled=disabled
                aria-invalid=has_error().to_string()
                aria-describedby=described_by
                on:input=move |event| {
                    if let Some(callback) = on_input {
                        callback.run(event_target_value(&event))
                    }
                }
            />
            {move || has_error().then(|| view! {
                <span id=error_id.clone() class="text-[11px] text-danger">{error.get()}</span>
            })}
        </div>
    }
}

/// Ô chọn. `options` là `(value, label)`.
#[component]
pub fn Select(
    #[prop(into)] id: String,
    #[prop(into)] label: String,
    #[prop(into, default = String::new())] value: String,
    #[prop(default = false)] disabled: bool,
    #[prop(default = Vec::new())] options: Vec<(String, String)>,
    #[prop(optional)] on_change: Option<Callback<String>>,
) -> impl IntoView {
    let rendered = options
        .into_iter()
        .map(|(option_value, option_label)| {
            let selected = option_value == value;
            view! {
                <option value=option_value.clone() selected=selected>
                    {option_label}
                </option>
            }
        })
        .collect_view();

    view! {
        <div class="flex flex-col gap-1">
            <label for=id.clone() class="text-[11px] font-medium text-ink-soft">{label}</label>
            <select
                id=id
                class="h-9 w-full rounded-md border border-line bg-surface px-2 text-[12px] text-ink outline-none focus:border-accent focus:ring-2 focus:ring-accent/15"
                disabled=disabled
                on:change=move |event| {
                    if let Some(callback) = on_change {
                        callback.run(event_target_value(&event))
                    }
                }
            >
                {rendered}
            </select>
        </div>
    }
}

/// Modal. Chỉ modal và toast được dùng shadow (theo AGENTS.md §5).
#[component]
pub fn Modal(
    #[prop(default = false)] open: bool,
    #[prop(into)] title: String,
    on_close: Callback<()>,
    children: Children,
) -> impl IntoView {
    if !open {
        return ().into_any();
    }

    let close = on_close;

    view! {
        <div class="fixed inset-0 z-50 flex items-start justify-center overflow-y-auto bg-ink/40 p-4 sm:p-8">
            <div
                class="w-full max-w-lg rounded-lg border border-line bg-surface shadow-floating"
                role="dialog"
                aria-modal="true"
            >
                <div class="flex items-center justify-between border-b border-line px-4 py-3">
                    <h2 class="text-[13px] font-semibold text-ink">{title}</h2>
                    <button
                        type="button"
                        class="rounded-md px-2 py-1 text-[16px] leading-none text-ink-soft hover:bg-surface-alt hover:text-ink"
                        aria-label="Đóng"
                        on:click=move |_| close.run(())
                    >
                        "×"
                    </button>
                </div>
                <div class="px-4 py-4">{children()}</div>
            </div>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_button_uses_ink_not_teal() {
        // CTA chính trong ảnh tham chiếu là nền đen, không phải teal. Nếu ai
        // đổi sang bg-accent, mọi nút chính sẽ thành màu nhấn và phá tỉ lệ 10%.
        assert!(ButtonVariant::Primary.class().contains("bg-ink"));
        assert!(!ButtonVariant::Primary.class().contains("bg-accent"));
    }

    #[test]
    fn danger_button_uses_clay() {
        assert!(ButtonVariant::Danger.class().contains("bg-danger"));
    }
}
