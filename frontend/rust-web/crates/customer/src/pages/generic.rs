//! Render cấu hình trang customer thành giao diện.

use leptos::prelude::*;

use shared::auth::Portal;
use shell::ResourcePage;
use ui::{EditorialPageHeader, EditorialSection, EmptyNote};

use crate::pages::specs::{InfoSpec, ListSpec};

pub enum Spec {
    List(ListSpec),
    Info(InfoSpec),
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
                />
            }
            .into_any()
        }
        Some(Spec::Info(spec)) => view! {
            <section class="py-2">
                <EditorialPageHeader
                    eyebrow=spec.eyebrow
                    title=spec.title
                    description=spec.description
                />
                <div class="mt-6 max-w-2xl">
                    <EmptyNote>{spec.note}</EmptyNote>
                </div>
            </section>
        }
        .into_any(),
        None => view! {
            <section class="py-2">
                <EditorialSection title="Chưa khai báo">
                    <EmptyNote>{path}</EmptyNote>
                </EditorialSection>
            </section>
        }
        .into_any(),
    }
}
