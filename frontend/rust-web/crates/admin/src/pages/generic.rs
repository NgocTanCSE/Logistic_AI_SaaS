//! Render cấu hình trang admin.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;

use shared::api;
use shared::auth::Portal;
use shared::format::{format_currency, format_number};
use shell::ResourcePage;
use ui::{EditorialPageHeader, EditorialSection, EmptyNote};

use crate::pages::specs::{InfoSpec, ListSpec, ObjectSpec};

pub enum Spec {
    List(ListSpec),
    Object(ObjectSpec),
    Info(InfoSpec),
}

fn path_value<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    let mut current = root;
    for part in path.split('.') {
        current = current.get(part)?;
    }
    Some(current)
}

fn format_value(path: &str, value: &Value) -> String {
    match value {
        Value::Null => "—".to_string(),
        Value::Bool(flag) => if *flag { "Có" } else { "Không" }.to_string(),
        Value::Number(number) => {
            let raw = number.as_f64().unwrap_or_default();
            if path.to_ascii_lowercase().contains("revenue") {
                format_currency(raw)
            } else {
                format_number(raw)
            }
        }
        Value::String(text) if text.is_empty() => "—".to_string(),
        Value::String(text) => text.clone(),
        Value::Array(items) => format!("{} dòng", items.len()),
        Value::Object(object) => format!("{} trường", object.len()),
    }
}

#[component]
pub fn GenericPage(#[prop(into)] path: String) -> impl IntoView {
    match crate::pages::specs::spec_for(&path) {
        Some(Spec::List(spec)) => {
            let status_options = spec.status_options.iter().map(|v| v.to_string()).collect();
            let status_key = spec.status_key.unwrap_or_default().to_string();
            view! {
                <ResourcePage
                    eyebrow=spec.eyebrow
                    title=spec.title
                    description=spec.description
                    endpoint=spec.endpoint
                    portal=Portal::Admin
                    columns=spec.columns
                    status_key=status_key
                    status_options=status_options
                    empty_title=spec.empty_title.to_string()
                    empty_description=spec.empty_description.to_string()
                />
            }.into_any()
        }
        Some(Spec::Object(spec)) => {
            let (value, set_value) = signal(Value::Null);
            let (loading, set_loading) = signal(true);
            let (error, set_error) = signal(None::<String>);

            let load = move || {
                set_loading.set(true);
                set_error.set(None);
                spawn_local(async move {
                    match api::get(Portal::Admin, spec.endpoint).await {
                        Ok(payload) => {
                            set_value.set(payload);
                            set_loading.set(false);
                        }
                        Err(err) => {
                            set_error.set(Some(err.message()));
                            set_loading.set(false);
                        }
                    }
                });
            };
            load();

            view! {
                <section class="py-2">
                    <EditorialPageHeader eyebrow=spec.eyebrow title=spec.title description=spec.description />
                    <div class="mt-6 max-w-2xl">
                        <EditorialSection title="Tổng hợp">
                            {move || {
                                if loading.get() {
                                    return (0..4).map(|_| view! {
                                        <div class="h-9 border-b border-line py-2">
                                            <div class="h-3 w-full animate-pulse rounded-sm bg-surface-alt"></div>
                                        </div>
                                    }).collect_view().into_any();
                                }
                                if let Some(message) = error.get() {
                                    return view! { <EmptyNote><span class="text-danger">{message}</span></EmptyNote> }.into_any();
                                }
                                let payload = value.get();
                                let rows = spec.fields.iter().map(|(key, label)| {
                                    let text = path_value(&payload, key)
                                        .map(|item| format_value(key, item))
                                        .unwrap_or_else(|| "—".to_string());
                                    view! {
                                        <div class="flex items-baseline justify-between gap-4 border-b border-line py-2 last:border-b-0">
                                            <span class="text-[11px] uppercase tracking-[0.12em] text-ink-faint">{*label}</span>
                                            <span class="text-right text-[12px] font-medium tabular-nums text-ink">{text}</span>
                                        </div>
                                    }
                                }).collect_view();
                                rows.into_any()
                            }}
                        </EditorialSection>
                    </div>
                </section>
            }.into_any()
        }
        Some(Spec::Info(spec)) => view! {
            <section class="py-2">
                <EditorialPageHeader eyebrow=spec.eyebrow title=spec.title description=spec.description />
                <div class="mt-6 max-w-2xl"><EmptyNote>{spec.note}</EmptyNote></div>
            </section>
        }.into_any(),
        None => view! {
            <section class="py-2"><EditorialSection title="Chưa khai báo"><EmptyNote>{path}</EmptyNote></EditorialSection></section>
        }.into_any(),
    }
}
