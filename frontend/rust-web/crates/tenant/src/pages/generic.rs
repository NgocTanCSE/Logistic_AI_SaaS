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

//! Render `Spec` thành trang. Tách khỏi `specs.rs` để bảng cấu hình không phụ
//! thuộc Leptos và đọc được như tài liệu.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;

use shared::api;
use shared::auth::Portal;
use shared::format::{format_currency, format_date, format_datetime, format_number};
use ui::{DefinitionList, EmptyState, ErrorState, LoadingRows, PageBar, Panel};

use crate::pages::specs::{ListSpec, ObjectSpec, Spec};
use shell::resource::{status_label, ResourcePage};

/// Lấy giá trị theo đường dẫn `a.b.c` trong JSON.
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
        Value::Bool(flag) => {
            if *flag {
                "Có".to_string()
            } else {
                "Không".to_string()
            }
        }
        Value::Number(number) => {
            let raw = number.as_f64().unwrap_or_default();
            if path.to_ascii_lowercase().contains("rate") {
                format!("{}%", format_number(raw))
            } else if path.to_ascii_lowercase().contains("amount")
                || path.to_ascii_lowercase().contains("price")
                || path.to_ascii_lowercase().contains("revenue")
                || path.to_ascii_lowercase().contains("cost")
            {
                format_currency(raw)
            } else {
                format_number(raw)
            }
        }
        Value::String(text) => {
            let lower = path.to_ascii_lowercase();
            if lower.contains("at") && text.contains('T') {
                format_datetime(text)
            } else if text.len() == 10 && text.as_bytes().get(4) == Some(&b'-') {
                format_date(text)
            } else if text.is_empty() {
                "—".to_string()
            } else if lower == "status" || lower.ends_with("status") || lower == "role" {
                status_label(text)
            } else if matches!(
                lower.as_str(),
                "timezone" | "currency" | "locale" | "autoallocatestrategy"
            ) {
                text.clone()
            } else {
                shared::format::code_label(text)
            }
        }
        Value::Array(items) => format!("{} dòng", items.len()),
        Value::Object(_) => "—".to_string(),
    }
}

#[component]
pub fn GenericPage(#[prop(into)] path: String) -> impl IntoView {
    match crate::pages::specs::spec_for(&path) {
        Some(Spec::List(spec)) => {
            let presentation = crate::pages::specs::presentation_for(&path);
            view! { <ListPage spec=spec presentation=presentation /> }.into_any()
        }
        Some(Spec::Object(spec)) => view! { <ObjectPage spec=spec /> }.into_any(),
        None => view! { <UnknownPage path=path /> }.into_any(),
    }
}

#[component]
fn ListPage(spec: ListSpec, presentation: shell::Presentation) -> impl IntoView {
    // `spec` là `&'static` nên chuyển sang owned String cho prop component.
    let columns = spec.columns.to_vec();
    let status_options = spec
        .status_options
        .iter()
        .map(|value| value.to_string())
        .collect();
    let status_key = spec.status_key.unwrap_or_default().to_string();

    view! {
        <ResourcePage
            eyebrow=spec.eyebrow
            title=spec.title
            description=spec.description
            endpoint=spec.endpoint
            portal=Portal::Tenant
            columns=columns
            status_key=status_key
            status_options=status_options
            empty_title=spec.empty_title.to_string()
            empty_description=spec.empty_description.to_string()
            presentation=presentation
        />
    }
}

#[component]
fn ObjectPage(spec: ObjectSpec) -> impl IntoView {
    let (value, set_value) = signal(Value::Null);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);

    let load = move || {
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Tenant, spec.endpoint).await {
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
    let retry = Callback::new(move |_| load());

    let rows = move || {
        let payload = value.get();
        let items = spec
            .fields
            .iter()
            .map(|(key, label)| {
                let text = path_value(&payload, key)
                    .map(|item| format_value(key, item))
                    .unwrap_or_else(|| "—".to_string());
                ((*label).to_string(), text)
            })
            .collect::<Vec<_>>();
        view! { <DefinitionList items=items /> }
    };

    view! {
        <section class="py-2">
            {move || {
                if loading.get() {
                    return view! {
                        <>
                            <PageBar
                                eyebrow=spec.eyebrow
                                title=spec.title
                                description=spec.description
                            />
                            <div class="mt-5 max-w-3xl">
                                <LoadingRows columns=2 rows=4 />
                            </div>
                        </>
                    }
                    .into_any();
                }
                if let Some(message) = error.get() {
                    return view! {
                        <>
                            <PageBar
                                eyebrow=spec.eyebrow
                                title=spec.title
                                description=spec.description
                            />
                            <div class="mt-5 max-w-3xl">
                                <ErrorState message=message on_retry=retry />
                            </div>
                        </>
                    }
                    .into_any();
                }
                view! {
                    <>
                        <PageBar
                            eyebrow=spec.eyebrow
                            title=spec.title
                            description=spec.description
                        />
                        <div class="mt-5 max-w-3xl">
                            <Panel title="Tổng hợp" label="THÔNG SỐ">
                                {rows()}
                            </Panel>
                        </div>
                    </>
                }
                .into_any()
            }}
        </section>
    }
}

#[component]
fn UnknownPage(#[prop(into)] path: String) -> impl IntoView {
    view! {
        <section class="py-2">
            <PageBar
                eyebrow="HỆ THỐNG"
                title="Trang chưa khai báo"
                description="Đường dẫn này chưa có cấu hình trong bảng trang."
            />
            <div class="mt-5 max-w-3xl">
                <EmptyState
                    title="Chưa khai báo trang"
                    description=format!("Không tìm thấy cấu hình cho {path}")
                />
            </div>
        </section>
    }
}
