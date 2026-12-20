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

//! Hàm dùng chung cho các trang Kho tự vẽ bảng (đọc JSON, dựng ô bảng).

use leptos::prelude::*;
use serde_json::Value;
use std::sync::Arc;

use shell::resource::status_label;
use ui::{StatusDot, StatusTone};

pub fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| value.as_array())
        .cloned()
        .unwrap_or_default()
}

pub fn text_of(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

pub fn nested_text_of(row: &Value, parent: &str, key: &str) -> String {
    row.get(parent)
        .and_then(|value| value.get(key))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

pub fn int_of(row: &Value, key: &str) -> i64 {
    row.get(key).and_then(Value::as_i64).unwrap_or(0)
}

pub fn num_text_of(row: &Value, key: &str) -> String {
    match row.get(key) {
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::String(text)) => text.clone(),
        _ => String::new(),
    }
}

pub fn dash(value: &str) -> String {
    if value.trim().is_empty() {
        "—".to_string()
    } else {
        value.to_string()
    }
}

pub fn status_tone(status: &str) -> StatusTone {
    match status {
        "COMPLETED" | "ACTIVE" | "AVAILABLE" | "READY" | "ALLOCATED" | "PAID" | "APPROVED"
        | "DELIVERED" => StatusTone::Success,
        "PENDING" | "ASSIGNED" | "ALLOCATING" | "PLANNED" | "DRAFT" | "LOW_STOCK" => {
            StatusTone::Warning
        }
        "IN_PROGRESS" | "DISPATCHED" | "PICKING" | "IN_TRANSIT" | "OUT_FOR_DELIVERY" => {
            StatusTone::Info
        }
        "FAILED" | "INACTIVE" | "CANCELLED" | "OUT_OF_STOCK" | "RETURNED" => StatusTone::Danger,
        _ => StatusTone::Neutral,
    }
}

pub fn cell_text(value: String) -> ChildrenFn {
    Arc::new(move || view! { <span class="text-[12px] text-ink">{value.clone()}</span> }.into_any())
        as ChildrenFn
}

pub fn cell_mono(value: String) -> ChildrenFn {
    Arc::new(move || {
        view! { <span class="font-mono text-[12px] text-ink">{value.clone()}</span> }.into_any()
    }) as ChildrenFn
}

pub fn cell_number(value: String) -> ChildrenFn {
    Arc::new(move || {
        view! { <span class="font-mono text-[12px] tabular-nums text-ink">{value.clone()}</span> }
            .into_any()
    }) as ChildrenFn
}

pub fn cell_status(status: String) -> ChildrenFn {
    Arc::new(move || {
        let tone = status_tone(&status);
        let label = status_label(&status);
        view! {
            <span class="inline-flex items-center gap-1.5">
                <StatusDot tone=tone />
                <span class="text-[12px] text-ink">{label}</span>
            </span>
        }
        .into_any()
    }) as ChildrenFn
}
