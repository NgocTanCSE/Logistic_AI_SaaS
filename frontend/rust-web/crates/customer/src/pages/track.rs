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

//! Trang tra cứu vận đơn công khai — chế độ THỂ HIỆN.
//!
//! Dùng `GET /public/track/{code}` để xem hành trình: backend che tên người
//! nhận và chỉ giữ đoạn cuối của địa chỉ. Timeline chỉ vẽ từ các trường thật
//! API trả (`status`, `estimatedDeliveryDate`, `deliveredAt`); không tự gọi
//! route nội bộ và không bịa mốc.
//!
//! Nút "Xác thực mã" gọi `GET /public/verify/{code}` trên cùng ô mã: BE trả
//! `{ exists, trackingCode }`, mã không tồn tại trả 404 (`NotFound`) — hiển thị
//! "Không tìm thấy mã" thay vì lỗi máy chủ, không lộ hành trình.

use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::use_location;
use serde_json::Value;

use shared::api::{self, ApiError};
use shared::auth::Portal;
use shared::format::{format_date, format_datetime};
use ui::{
    Button, ButtonVariant, DefinitionList, EmptyState, Input, PageBar, Panel, PartialBanner,
    StatusTone, Timeline, TimelineItem,
};

fn text(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Trạng thái của lần xác thực nhanh mã vận đơn (`GET /public/verify/{code}`).
#[derive(Debug, Clone, PartialEq, Eq)]
enum VerifyState {
    Idle,
    Loading,
    Valid(String),
    NotFound,
    Error(String),
}

/// Mã hoá tối thiểu một phân đoạn đường dẫn (giữ chữ/số và `-_.~`).
fn encode_path_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push_str(&format!("{byte:02X}"));
        }
    }
    out
}

/// Đường dẫn xác thực nhanh cho mã đã nhập; `None` khi mã rỗng.
fn verify_path(code: &str) -> Option<String> {
    let trimmed = code.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(format!("/public/verify/{}", encode_path_segment(trimmed)))
}

/// Chuyển response `GET /public/verify/{code}` sang trạng thái hiển thị.
/// 404 là "không tìm thấy mã", không phải lỗi máy chủ.
fn verify_outcome(result: Result<Value, ApiError>) -> VerifyState {
    match result {
        Ok(payload) => {
            let exists = payload
                .get("exists")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if exists {
                let code = text(&payload, "trackingCode").trim().to_string();
                VerifyState::Valid(code)
            } else {
                VerifyState::NotFound
            }
        }
        Err(ApiError::NotFound(_)) => VerifyState::NotFound,
        Err(other) => VerifyState::Error(other.message()),
    }
}

/// Mốc hành trình từ dữ liệu thật của `GET /public/track/{code}`. Mốc cuối
/// luôn là hiện trạng của đơn (dấu `.now()`); đơn đã giao thì mốc duy nhất là
/// giờ giao thật.
fn journey(payload: &Value) -> Vec<TimelineItem> {
    let status = text(payload, "status");
    let destination = text(payload, "destination");
    let eta = text(payload, "estimatedDeliveryDate");
    let delivered_at = text(payload, "deliveredAt");

    if status == "DELIVERED" && !delivered_at.is_empty() {
        vec![TimelineItem::new(
            format_datetime(&delivered_at),
            "Đã giao",
            if destination.is_empty() {
                String::new()
            } else {
                format!("Giao tại {destination}")
            },
            StatusTone::Success,
        )
        .now()]
    } else {
        let mut items = Vec::new();
        if !eta.is_empty() {
            items.push(TimelineItem::new(
                format_date(&eta),
                "Dự kiến giao",
                String::new(),
                StatusTone::Warning,
            ));
        }
        items.push(
            TimelineItem::new(
                "Hiện tại".to_string(),
                ui::order_status_label(&status).to_string(),
                if destination.is_empty() {
                    String::new()
                } else {
                    format!("Điểm đến: {destination}")
                },
                ui::order_status_tone(&status),
            )
            .now(),
        );
        items
    }
}

#[component]
pub fn TrackPage() -> impl IntoView {
    let location = use_location();
    let initial = location
        .pathname
        .get_untracked()
        .strip_prefix("/track/")
        .unwrap_or_default()
        .to_string();

    let (code, set_code) = signal(initial.clone());
    let (result, set_result) = signal(None::<Value>);
    let (loading, set_loading) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (searched, set_searched) = signal(false);
    let (verify_state, set_verify_state) = signal(VerifyState::Idle);

    let lookup = move |value: String| {
        let value = value.trim().to_string();
        if value.is_empty() {
            set_error.set(Some("Vui lòng nhập mã vận đơn.".to_string()));
            return;
        }
        set_loading.set(true);
        set_error.set(None);
        set_searched.set(true);
        set_verify_state.set(VerifyState::Idle);
        spawn_local(async move {
            match api::get(
                Portal::Customer,
                &format!("/public/track/{}", encode_path_segment(&value)),
            )
            .await
            {
                Ok(payload) => set_result.set(Some(payload)),
                Err(err) => {
                    set_result.set(None);
                    set_error.set(Some(err.message()));
                }
            }
            set_loading.set(false);
        });
    };

    let verify = move |value: String| {
        let Some(path) = verify_path(&value) else {
            set_verify_state.set(VerifyState::Error("Vui lòng nhập mã vận đơn.".to_string()));
            return;
        };
        set_verify_state.set(VerifyState::Loading);
        spawn_local(async move {
            let result = api::get(Portal::Customer, &path).await;
            set_verify_state.set(verify_outcome(result));
        });
    };

    {
        let initial = initial.clone();
        Effect::new(move |_| {
            if !initial.is_empty() {
                lookup(initial.clone());
            }
        });
    }

    let submit = move |_| lookup(code.get_untracked());
    let retry = Callback::new(move |_| lookup(code.get_untracked()));
    let verifying = move || matches!(verify_state.get(), VerifyState::Loading);
    let busy = move || loading.get() || verifying();

    view! {
        <PageBar
            eyebrow="02 · TRA CỨU"
            title="Tra cứu vận đơn"
            description="Nhập mã vận đơn để xem trạng thái và hành trình. Thông tin người nhận được che để bảo vệ riêng tư."
        />

        <div class="mt-6 max-w-md">
            <form class="flex flex-col gap-3" on:submit=move |event| {
                event.prevent_default();
                submit(());
            }>
                <Input
                    id="track-code"
                    label="Mã vận đơn"
                    value=code.get()
                    placeholder="SLG-20261205-000101"
                    disabled=busy()
                    on_input=Callback::new(move |value: String| {
                        set_code.set(value);
                        set_verify_state.set(VerifyState::Idle);
                    })
                />
                <div class="flex flex-wrap gap-2">
                    <Button
                        variant=ButtonVariant::Primary
                        disabled=busy()
                        on_click=Callback::new(move |_| submit(()))
                    >
                        {move || if loading.get() { "Đang tra cứu…" } else { "Tra cứu" }}
                    </Button>
                    <Button
                        variant=ButtonVariant::Secondary
                        disabled=busy()
                        on_click=Callback::new(move |_| verify(code.get_untracked()))
                    >
                        {move || if verifying() { "Đang xác thực…" } else { "Xác thực mã" }}
                    </Button>
                </div>
            </form>
        </div>

        {move || match verify_state.get() {
            VerifyState::Idle => ().into_any(),
            VerifyState::Loading => view! {
                <div class="mt-4 max-w-2xl">
                    <PartialBanner tone=StatusTone::Neutral>
                        <span class="flex-1">"Đang xác thực mã vận đơn…"</span>
                    </PartialBanner>
                </div>
            }.into_any(),
            VerifyState::Valid(tracking) => view! {
                <div class="mt-4 max-w-2xl">
                    <PartialBanner tone=StatusTone::Success>
                        <span class="flex-1">
                            {if tracking.is_empty() {
                                "Mã hợp lệ.".to_string()
                            } else {
                                format!("Mã hợp lệ: {tracking}")
                            }}
                        </span>
                    </PartialBanner>
                </div>
            }.into_any(),
            VerifyState::NotFound => view! {
                <div class="mt-4 max-w-2xl">
                    <PartialBanner tone=StatusTone::Warning>
                        <span class="flex-1">"Không tìm thấy mã vận đơn này."</span>
                    </PartialBanner>
                </div>
            }.into_any(),
            VerifyState::Error(message) => view! {
                <div class="mt-4 max-w-2xl">
                    <PartialBanner tone=StatusTone::Danger>
                        <span class="flex-1">{message}</span>
                    </PartialBanner>
                </div>
            }.into_any(),
        }}

        {move || {
            if loading.get() {
                return view! {
                    <div class="mt-6 max-w-2xl">
                        <Panel index="01" label="HÀNH TRÌNH" title="Đang tra cứu…">
                            <div class="space-y-3">
                                {(0..3).map(|_| view! {
                                    <div class="flex items-center gap-2 py-2">
                                        <span class="h-2.5 flex-1 rounded-sm bg-surface-alt"></span>
                                    </div>
                                }).collect_view()}
                            </div>
                        </Panel>
                    </div>
                }.into_any();
            }
            if let Some(message) = error.get() {
                return view! {
                    <div class="mt-6 max-w-2xl">
                        <PartialBanner tone=StatusTone::Danger>
                            <span class="flex-1">{message}</span>
                            <button
                                type="button"
                                class="text-accent hover:text-ink"
                                on:click=move |_| retry.run(())
                            >"Thử lại"</button>
                        </PartialBanner>
                    </div>
                }.into_any();
            }
            let Some(payload) = result.get() else {
                return view! {
                    {(!searched.get()).then(|| view! {
                        <div class="mt-6 max-w-2xl">
                            <Panel index="01" label="HÀNH TRÌNH" title="Nhập mã để xem">
                                <EmptyState
                                    title="Chưa có mã vận đơn"
                                    description="Nhập mã vận đơn ở trên để xem hành trình."
                                />
                            </Panel>
                        </div>
                    })}
                }.into_any();
            };

            let code = text(&payload, "trackingCode");
            let status = text(&payload, "status");
            let recipient = text(&payload, "recipientName");
            let destination = text(&payload, "destination");
            let eta = text(&payload, "estimatedDeliveryDate");
            let journey = journey(&payload);

            view! {
                <div class="mt-6 grid gap-6 md:grid-cols-[1fr_340px]">
                    <Panel index="01" label="HÀNH TRÌNH" title="Tiến trình giao hàng">
                        <Timeline items=journey />
                    </Panel>
                    <Panel index="02" label="LIÊN HỆ GIAO HÀNG" title="Địa chỉ nhận">
                        <DefinitionList
                            items=vec![
                                ("Mã vận đơn".to_string(), code),
                                ("Trạng thái".to_string(), ui::order_status_label(&status).to_string()),
                                ("Người nhận".to_string(), if recipient.is_empty() { "—".to_string() } else { recipient }),
                                ("Điểm đến".to_string(), if destination.is_empty() { "—".to_string() } else { destination }),
                                ("Dự kiến giao".to_string(), if eta.is_empty() { "—".to_string() } else { format_date(&eta) }),
                            ]
                        />
                    </Panel>
                </div>
            }.into_any()
        }}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn path_segment_encoding_keeps_codes_safe() {
        assert_eq!(
            encode_path_segment("SLG-20261205-000101"),
            "SLG-20261205-000101"
        );
        assert_eq!(encode_path_segment("A/B"), "A%2FB");
    }

    #[test]
    fn verify_path_trims_and_encodes_code() {
        assert!(verify_path("").is_none());
        assert!(verify_path("   ").is_none());
        assert_eq!(
            verify_path("SLG-20261205-000101").as_deref(),
            Some("/public/verify/SLG-20261205-000101")
        );
        assert_eq!(
            verify_path("  A/B  ").as_deref(),
            Some("/public/verify/A%2FB")
        );
    }

    #[test]
    fn verify_outcome_maps_exists_and_404() {
        let valid = verify_outcome(Ok(json!({
            "exists": true,
            "trackingCode": "SLG-20261205-000101",
        })));
        assert_eq!(valid, VerifyState::Valid("SLG-20261205-000101".to_string()));

        // 404 nghĩa là không tìm thấy mã, không phải lỗi máy chủ.
        assert_eq!(
            verify_outcome(Err(ApiError::NotFound("Không tìm thấy.".to_string()))),
            VerifyState::NotFound
        );
        assert_eq!(
            verify_outcome(Ok(json!({ "exists": false }))),
            VerifyState::NotFound
        );
        assert_eq!(
            verify_outcome(Err(ApiError::Server("Lỗi máy chủ.".to_string()))),
            VerifyState::Error("Lỗi máy chủ.".to_string())
        );
    }
}
