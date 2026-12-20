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

//! Render cấu hình trang admin.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;

use shared::api;
use shared::auth::Portal;
use shared::format::{format_currency, format_number};
use shell::ResourcePage;
use ui::{DefinitionList, EmptyState, ErrorState, LoadingRows, PageBar, Panel};

use crate::pages::specs::{ListSpec, ObjectSpec};

pub enum Spec {
    List(ListSpec),
    Object(ObjectSpec),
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
            let key = path.to_ascii_lowercase();
            if key.contains("revenue") || key.contains("amount") {
                format_currency(raw)
            } else {
                format_number(raw)
            }
        }
        Value::String(text) if text.is_empty() => "—".to_string(),
        Value::String(text) => {
            let lower = path.to_ascii_lowercase();
            if lower == "status" || lower.ends_with("status") {
                shell::resource::status_label(text)
            } else {
                text.clone()
            }
        }
        // Mảng đối tượng (ví dụ `byTenant`) phải đọc được nội dung: "3 dòng"
        // không cho biết tenant nào nhiều đơn. Nhãn lấy từ khoá **chuỗi** đầu
        // tiên (không phải id), số lấy từ khoá **số** đầu tiên — không dựa vào
        // tên khoá, vì `byTenant` dùng `tenant` chứ không phải `name`.
        Value::Array(items) => {
            let parts: Vec<String> = items
                .iter()
                .take(10)
                .map(|item| match item.as_object() {
                    Some(object) => {
                        let label = object
                            .iter()
                            .find(|(key, value)| key.as_str() != "id" && value.is_string())
                            .and_then(|(_, value)| value.as_str())
                            .unwrap_or_default();
                        let number = object
                            .iter()
                            .find(|(_, value)| value.is_number())
                            .and_then(|(_, value)| value.as_f64())
                            .unwrap_or_default();
                        format!("{} {}", label, format_number(number))
                            .trim()
                            .to_string()
                    }
                    None => format_value(path, item),
                })
                .collect();
            if parts.is_empty() {
                "—".to_string()
            } else {
                parts.join(" · ")
            }
        }
        Value::Object(object) => format!("{} trường", object.len()),
    }
}

#[component]
pub fn GenericPage(#[prop(into)] path: String) -> impl IntoView {
    match crate::pages::specs::spec_for(&path) {
        Some(Spec::List(spec)) => {
            let presentation = crate::pages::specs::presentation_for(&path);
            view! { <ListPage spec=spec presentation=presentation /> }.into_any()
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
                    <PageBar
                        eyebrow=spec.eyebrow
                        title=spec.title
                        description=spec.description
                    />
                    <div class="mt-5 max-w-3xl">
                        <Panel index="01" label="TỔNG HỢP" title="Chỉ số">
                            {move || {
                                if loading.get() {
                                    return view! { <LoadingRows columns=2 rows=4 /> }.into_any();
                                }
                                if let Some(message) = error.get() {
                                    return view! {
                                        <ErrorState
                                            message=message
                                            on_retry=Callback::new(move |_| load())
                                        />
                                    }
                                    .into_any();
                                }
                                let payload = value.get();
                                // Tính trong closure: `value` chỉ có dữ liệu sau
                                // khi request xong, tính ngoài view sẽ ra bảng rỗng.
                                let items = spec
                                    .fields
                                    .iter()
                                    .map(|(key, label)| {
                                        let text = path_value(&payload, key)
                                            .map(|item| format_value(key, item))
                                            .unwrap_or_else(|| "—".to_string());
                                        (label.to_string(), text)
                                    })
                                    .collect::<Vec<_>>();
                                view! { <DefinitionList items=items /> }.into_any()
                            }}
                        </Panel>
                    </div>
                </section>
            }.into_any()
        }
        None => view! {
            <section class="py-2">
                <PageBar eyebrow="HỆ THỐNG" title="Trang chưa khai báo" description="Đường dẫn này chưa có cấu hình trong bảng trang." />
                <div class="mt-5 max-w-3xl">
                    <EmptyState
                        title="Chưa khai báo trang"
                        description=format!("Không tìm thấy cấu hình cho {path}")
                    />
                </div>
            </section>
        }.into_any(),
    }
}

#[component]
fn ListPage(spec: ListSpec, presentation: shell::Presentation) -> impl IntoView {
    // `spec` là `&'static` nên chuyển sang owned String/Vec cho prop component.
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
            presentation=presentation
        />
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// `byTenant` là mảng đối tượng: bảng "Báo cáo quản trị" phải đọc ra nội
    /// dung, không phải "3 dòng".
    #[test]
    fn object_array_reads_names_and_counts() {
        let value = json!([
            { "tenant": "Demo Logistics VN", "orders": 633 },
            { "tenant": "An Phat Staging", "orders": 0 }
        ]);
        let text = format_value("byTenant", &value);
        assert!(text.contains("Demo Logistics VN 633"), "{text}");
        assert!(text.contains("An Phat Staging 0"), "{text}");
    }

    #[test]
    fn empty_array_is_a_dash() {
        assert_eq!(format_value("byTenant", &json!([])), "—");
    }

    #[test]
    fn null_plan_renders_as_dash() {
        // Backend trả `null` khi tenant chưa gán gói; chuỗi mojibake `â€”`
        // trước đây lọt ra UI.
        assert_eq!(format_value("plan", &Value::Null), "—");
    }
}
