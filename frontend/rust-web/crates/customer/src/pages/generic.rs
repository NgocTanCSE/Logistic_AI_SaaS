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

//! Render cấu hình trang customer thành giao diện.

use leptos::prelude::*;

use shared::auth::Portal;
use shell::ResourcePage;
use ui::EmptyState;

use crate::pages::specs::ListSpec;

pub enum Spec {
    List(ListSpec),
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
                    portal=Portal::Customer
                    columns=spec.columns
                    status_key=status_key
                    status_options=status_options
                    empty_title=spec.empty_title.to_string()
                    empty_description=spec.empty_description.to_string()
                    presentation=spec.presentation
                />
            }
            .into_any()
        }
        None => view! {
            <section class="py-2">
                <EmptyState
                    title="Chưa khai báo"
                    description=path
                />
            </section>
        }
        .into_any(),
    }
}
