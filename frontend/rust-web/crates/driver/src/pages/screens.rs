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

//! Các màn hình của ứng dụng tài xế (bản Leptos thay app React Native/Expo cũ).
//!
//! App gốc là React Native (Expo, camera native, GPS nền). Bản này là PWA
//! cùng codebase Rust, không phụ thuộc Node/Expo nữa, nên khi dọn toolchain cũ
//! app vẫn build. Các khác biệt có chủ đích:
//!
//! - **Ảnh POD:** dùng `<input type="file" accept="image/*" capture="environment">`
//!   để mở camera trên điện thoại, gửi `multipart/form-data` lên
//!   `POST /mobile/uploads/pod/{deliveryId}`. Đây là cách duy nhất chạy được
//!   trên iOS Safari mà không cần app native.
//! - **Theo dõi GPS:** dùng `navigator.geolocation.watchPosition`, đẩy batch lên
//!   `/mobile/gps-batch`; mất mạng thì xếp hàng và gửi lại khi online (giống
//!   `OfflineSyncEngine` của bản RN).
//! - **SOS:** gửi ngay lên `/driver-app/sos`; không chờ mạng lại mới gửi lần
//!   đầu, nhưng vẫn giữ trong hàng đợi tới khi máy chủ xác nhận.
//! - **Check-in điểm dừng:** `POST /driver-app/deliveries/{id}/check-in` yêu
//!   cầu toạ độ — nút "Đã đến" lấy lại GPS ngay lúc nhấn làm bằng chứng.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use wasm_bindgen::{closure::Closure, JsCast};

use shared::api;
use shared::auth::Portal;

/// Thời điểm hiện tại dạng ISO 8601 UTC (giống `new Date().toISOString()` của JS):
/// `2026-01-31T08:15:30.123Z`. Dùng cho mốc đồng bộ ngoại tuyến và timestamp GPS.
fn now_iso() -> String {
    js_sys::Date::new_0().to_iso_string().into()
}
use shared::format::{format_currency, format_date, format_datetime, format_number};
use ui::{
    Button, ButtonVariant, ContextLine, DefinitionList, EmptyState, ErrorState, Input,
    KeyValueStrip, LoadingRows, PageBar, Panel, PartialBanner, ProgressRail, Select, StatusChip,
    StatusDot, StatusLabel, StatusTone, Textarea, Timeline, TimelineItem,
};

fn first_text(row: &Value, keys: &[&str]) -> String {
    keys.iter()
        .find_map(|key| {
            row.get(*key)
                .and_then(|value| {
                    if value.is_string() {
                        value.as_str().map(str::to_string)
                    } else if value.is_number() {
                        Some(value.to_string())
                    } else {
                        None
                    }
                })
                .filter(|value| !value.trim().is_empty())
        })
        .unwrap_or_default()
}

fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| value.as_array().cloned())
        .unwrap_or_default()
}

fn number_of(value: &Value, keys: &[&str]) -> f64 {
    keys.iter()
        .find_map(|key| value.get(*key).and_then(Value::as_f64))
        .unwrap_or(0.0)
}

/// Trạng thái chuyến: tone theo ý nghĩa (chấm + nhãn chữ, không icon).
fn trip_tone(status: &str) -> StatusTone {
    match status {
        "IN_PROGRESS" => StatusTone::Warning,
        "COMPLETED" => StatusTone::Success,
        "CANCELLED" => StatusTone::Danger,
        _ => StatusTone::Neutral,
    }
}

fn trip_label(status: &str) -> String {
    shell::resource::status_label(status)
}

/// Trạng thái điểm dừng: PENDING → chưa đến, ARRIVED → đã đến, DELIVERED →
/// đã giao. Tone riêng vì `status_label` chung không có ARRIVED.
fn stop_tone(status: &str) -> StatusTone {
    match status {
        "DELIVERED" => StatusTone::Success,
        "ARRIVED" => StatusTone::Warning,
        _ => StatusTone::Neutral,
    }
}

fn stop_label(status: &str) -> &'static str {
    match status {
        "DELIVERED" => "Đã giao",
        "ARRIVED" => "Đã đến",
        _ => "Chưa đến",
    }
}

/// Sắp xếp điểm dừng theo `sequence`; backend không đảm bảo thứ tự.
fn ordered_stops(stops: &[Value]) -> Vec<Value> {
    let mut list: Vec<Value> = stops.to_vec();
    list.sort_by_key(|stop| stop.get("sequence").and_then(Value::as_i64).unwrap_or(0));
    list
}

/// Nút "Đã đến" dùng chung màn hình hôm nay và chi tiết chuyến: lấy vị trí
/// hiện tại rồi POST check-in cho delivery. GPS là bằng chứng đến điểm —
/// nút lấy lại toạ độ ngay lúc nhấn, không dùng số ghi sẵn.
#[component]
fn CheckInButton(
    #[prop(into)] delivery_id: String,
    #[prop(optional)] on_done: Option<Callback<()>>,
) -> impl IntoView {
    let (busy, set_busy) = signal(false);
    let (error, set_error) = signal(None::<String>);

    let send = Callback::new(move |_: ()| {
        if busy.get_untracked() {
            return;
        }
        let delivery_id = delivery_id.clone();
        let Some(window) = web_sys::window() else {
            return;
        };
        let Ok(geolocation) = window.navigator().geolocation() else {
            set_error.set(Some("Thiết bị không hỗ trợ định vị.".to_string()));
            return;
        };

        let options = web_sys::PositionOptions::new();
        options.set_enable_high_accuracy(true);
        options.set_timeout(10_000);

        let on_ok = Closure::wrap(Box::new(move |position: web_sys::Position| {
            let coords = position.coords();
            let lat = coords.latitude();
            let lng = coords.longitude();
            set_busy.set(true);
            set_error.set(None);
            // Closure là `FnMut` (gọi được nhiều lần) nên phải clone id
            // cho mỗi lần gửi, không move ra khỏi closure.
            let delivery_id = delivery_id.clone();
            spawn_local(async move {
                let path = format!("/driver-app/deliveries/{delivery_id}/check-in");
                match api::post(Portal::Driver, &path, &json!({ "lat": lat, "lng": lng })).await {
                    Ok(_) => {
                        if let Some(callback) = on_done {
                            callback.run(());
                        }
                    }
                    Err(err) => set_error.set(Some(err.message())),
                }
                set_busy.set(false);
            });
        }) as Box<dyn FnMut(web_sys::Position)>);

        let on_err = Closure::wrap(Box::new(move |_| {
            set_error.set(Some(
                "Không lấy được vị trí. Kiểm tra quyền định vị của trình duyệt.".to_string(),
            ));
        }) as Box<dyn FnMut(web_sys::PositionError)>);

        let _ = geolocation.get_current_position_with_error_callback_and_options(
            on_ok.as_ref().unchecked_ref(),
            Some(on_err.as_ref().unchecked_ref()),
            &options,
        );
        on_ok.forget();
        on_err.forget();
    });

    view! {
        <>
            <Button variant=ButtonVariant::Primary disabled=busy.get() on_click=send>
                {move || if busy.get() { "Đang xác nhận…" } else { "Đã đến" }}
            </Button>
            {move || error.get().map(|message| view! {
                <p role="alert" class="mt-2 border-l-2 border-danger py-1 pl-3 text-[11px] text-danger">
                    {message}
                </p>
            })}
        </>
    }
}

// ---------------------------------------------------------------------------
// Đồng bộ ngoại tuyến — GET /mobile/sync (chuyến đang chạy + điểm dừng).
// ---------------------------------------------------------------------------

const SYNC_CACHE_KEY: &str = "smartlogi_driver_sync";

/// Đọc bản đồng bộ gần nhất từ `localStorage` (rỗng nếu chưa từng đồng bộ).
fn read_sync_cache() -> Option<Value> {
    use gloo_storage::Storage;
    gloo_storage::LocalStorage::get::<Value>(SYNC_CACHE_KEY).ok()
}

fn write_sync_cache(payload: &Value, synced_at: &str) {
    use gloo_storage::Storage;
    let cached = json!({
        "syncedAt": synced_at,
        "serverTime": payload.get("serverTime").cloned().unwrap_or(Value::Null),
        "trips": payload.get("trips").cloned().unwrap_or_else(|| json!([])),
    });
    let _ = gloo_storage::LocalStorage::set(SYNC_CACHE_KEY, cached);
}

/// Đếm số chuyến và số điểm dừng trong payload `/mobile/sync`
/// (`{ serverTime, trips: [{ tripId, tripCode, status, stops: [...] }] }`).
fn sync_counts(payload: &Value) -> (usize, usize) {
    let trips = payload
        .get("trips")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let stops: usize = trips
        .iter()
        .map(|trip| {
            trip.get("stops")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0)
        })
        .sum();
    (trips.len(), stops)
}

/// Khối "Đồng bộ" trên màn hình hôm nay: gọi `GET /mobile/sync` để kéo danh
/// sách chuyến đang chạy + điểm dừng về lưu ngoại tuyến (`localStorage`),
/// hiện thời điểm đồng bộ gần nhất và số chuyến/điểm.
///
/// Trước đây app lấy chuyến qua `/mobile/trips` và từng chuyến qua
/// `/mobile/trips/{id}/stops` — nhiều vòng gọi khi mất mạng giữa chừng. Một
/// lần gọi `/mobile/sync` trả đủ cả hai cho bản lưu ngoại tuyến.
#[component]
fn DriverSyncPanel() -> impl IntoView {
    let cached = read_sync_cache();
    let initial_switched = cached
        .as_ref()
        .and_then(|value| value.get("syncedAt"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let (syncing, set_syncing) = signal(false);
    let (synced_at, set_synced_at) = signal(initial_switched);
    let (counts, set_counts) = signal(cached.as_ref().map(sync_counts).unwrap_or((0, 0)));
    let (error, set_error) = signal(None::<String>);

    let sync_now = Callback::new(move |_: ()| {
        if syncing.get_untracked() {
            return;
        }
        set_syncing.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Driver, "/mobile/sync").await {
                Ok(payload) => {
                    let now = now_iso();
                    write_sync_cache(&payload, &now);
                    set_synced_at.set(now);
                    set_counts.set(sync_counts(&payload));
                }
                Err(err) => set_error.set(Some(err.message())),
            }
            set_syncing.set(false);
        });
    });

    // Đồng bộ ngay khi mở màn hình để bản ngoại tuyến luôn mới nhất; lỗi mạng
    // chỉ hiện bên trong khối này, không chặn chuyến hôm nay.
    Effect::new(move |_| {
        sync_now.run(());
    });

    view! {
        <Panel index="03" label="NGOẠI TUYẾN" title="Đồng bộ dữ liệu chuyến">
            {move || error.get().map(|message| view! {
                <div class="mb-3">
                    <PartialBanner tone=StatusTone::Danger>
                        <span class="flex-1">{message}</span>
                    </PartialBanner>
                </div>
            })}
            {move || {
                let (trip_count, stop_count) = counts.get();
                let synced = synced_at.get();
                let synced_text = if synced.is_empty() {
                    "Chưa đồng bộ lần nào".to_string()
                } else {
                    format!("Đồng bộ lúc {}", format_datetime(&synced))
                };
                view! {
                    <ContextLine items=vec![
                        ("Chuyến đang chạy".to_string(), format!("{trip_count}")),
                        ("Điểm dừng".to_string(), format!("{stop_count}")),
                        ("Lần đồng bộ gần nhất".to_string(), synced_text),
                    ] />
                }
            }}
            <div class="mt-3 flex items-center justify-end">
                <Button
                    variant=ButtonVariant::Secondary
                    disabled=syncing.get()
                    on_click=sync_now
                >
                    {move || if syncing.get() { "Đang đồng bộ…" } else { "Đồng bộ ngay" }}
                </Button>
            </div>
        </Panel>
    }
}

// ---------------------------------------------------------------------------
// Trang chủ tài xế — THỂ HIỆN + LÀM: thẻ chuyến hôm nay + dải COD.
// ---------------------------------------------------------------------------

#[component]
pub fn DriverHome() -> impl IntoView {
    let (trip, set_trip) = signal(Option::<Value>::None);
    let (stops, set_stops) = signal(Vec::<Value>::new());
    let (wallet, set_wallet) = signal(Option::<Value>::None);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (notice, set_notice) = signal(None::<String>);

    let load = move || {
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Driver, "/mobile/trips?limit=1").await {
                Ok(value) => {
                    let current = rows_of(&value).into_iter().next();
                    set_trip.set(current.clone());
                    // Ví COD: backend trả phẳng `{codCollected,...}`.
                    match api::get(Portal::Driver, "/mobile/wallet").await {
                        Ok(wallet) => {
                            let data = wallet
                                .get("data")
                                .filter(|v| v.is_object())
                                .unwrap_or(&wallet);
                            set_wallet.set(Some(data.clone()));
                        }
                        Err(err) => set_error.set(Some(err.message())),
                    }
                    // Điểm dừng của chuyến: tính tiến độ và điểm kế tiếp.
                    if let Some(trip) = &current {
                        let id = first_text(trip, &["id"]);
                        if !id.is_empty() {
                            spawn_local(async move {
                                match api::get(Portal::Driver, &format!("/mobile/trips/{id}/stops"))
                                    .await
                                {
                                    Ok(stops_value) => set_stops.set(rows_of(&stops_value)),
                                    Err(err) => set_error.set(Some(err.message())),
                                }
                            });
                        }
                    }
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
    let reload = Callback::new(move |_: ()| load());

    let progress = move || {
        let list = ordered_stops(&stops.get());
        let total = list.len();
        let done = list
            .iter()
            .filter(|stop| first_text(stop, &["status"]) == "DELIVERED")
            .count();
        (done, total)
    };
    let next_stop = move || {
        ordered_stops(&stops.get())
            .into_iter()
            .find(|stop| first_text(stop, &["status"]) != "DELIVERED")
    };

    let wallet_items = move || {
        let wallet = wallet.get().unwrap_or_default();
        let get = |key: &str| number_of(&wallet, &[key]);
        vec![
            ("ĐÃ THU".to_string(), format_currency(get("codCollected"))),
            (
                "CHƯA NỘP".to_string(),
                format_currency(get("codOutstanding")),
            ),
            ("ĐÃ NỘP".to_string(), format_currency(get("codRemitted"))),
        ]
    };

    view! {
        <PageBar
            eyebrow="01 · TÀI XẾ"
            title="Hôm nay"
            description="Tiến độ chuyến đang chạy và số tiền COD phải nộp."
        />

        {move || notice.get().map(|message| view! {
            <div class="mt-3">
                <PartialBanner tone=StatusTone::Success>
                    <span class="flex-1">{message}</span>
                    <button
                        type="button"
                        class="text-ink-faint hover:text-ink"
                        aria-label="Đóng thông báo"
                        on:click=move |_| set_notice.set(None)
                    >"×"</button>
                </PartialBanner>
            </div>
        })}

        <div class="mt-6 space-y-6">
            {move || {
                if loading.get() {
                    return view! {
                        <Panel index="01" label="CHUYẾN" title="Đang tải…">
                            <LoadingRows columns=1 rows=3 />
                        </Panel>
                    }
                    .into_any();
                }
                if let Some(message) = error.get() {
                    return view! {
                        <PartialBanner tone=StatusTone::Danger>
                            <span class="flex-1">{message}</span>
                            <button
                                type="button"
                                class="text-ink-faint hover:text-ink"
                                on:click=move |_| reload.run(())
                            >"Thử lại"</button>
                        </PartialBanner>
                    }
                    .into_any();
                }
                match trip.get() {
                    None => view! {
                        <Panel index="01" label="CHUYẾN" title="Chuyến hôm nay">
                            <EmptyState
                                title="Chưa có chuyến nào được phân công"
                                description="Liên hệ bộ phận điều phối để nhận chuyến."
                            />
                        </Panel>
                    }
                    .into_any(),
                    Some(trip) => {
                        let code = first_text(&trip, &["tripCode", "code"]);
                        let status = first_text(&trip, &["status"]);
                        let route = format!(
                            "{} → {}",
                            first_text(&trip, &["origin"]),
                            first_text(&trip, &["destination"]),
                        );
                        let id = first_text(&trip, &["id"]);
                        let (done, total) = progress();
                        let next = next_stop();
                        view! {
                            <Panel index="01" label="CHUYẾN" title=format!("Chuyến {code}")>
                                <div class="flex flex-wrap items-baseline justify-between gap-2">
                                    <StatusLabel tone=trip_tone(&status)>{trip_label(&status)}</StatusLabel>
                                    <span class="font-mono text-[11px] text-ink-faint">{route}</span>
                                </div>
                                <div class="mt-4 flex items-center justify-between gap-4">
                                    <div>
                                        <p class="text-[10px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
                                            "Tiến độ"
                                        </p>
                                        <p class="mt-1 font-mono text-[32px] font-semibold tabular-nums text-ink">
                                            {format!("{done}/{total}")}
                                            <span class="ml-1 text-[12px] font-normal not-italic text-ink-soft">"/ điểm"</span>
                                        </p>
                                    </div>
                                    <a
                                        class="shrink-0 text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2 hover:decoration-accent"
                                        href=Portal::Driver.href(&format!("/trip/{id}"))
                                    >"Mở chuyến"</a>
                                </div>
                                {next.map(|stop| {
                                    let address = first_text(&stop, &["address"]);
                                    let delivery_id = first_text(&stop, &["deliveryId", "id"]);
                                    view! {
                                        <div class="mt-4 rounded-sm border border-line bg-surface px-3 py-2.5">
                                            <p class="text-[11px] font-medium uppercase tracking-[0.12em] text-ink-faint">
                                                "Điểm kế tiếp"
                                            </p>
                                            <p class="mt-1 truncate text-[13px] font-medium text-ink">{address}</p>
                                            <div class="mt-2 flex items-center justify-between">
                                                <span class="font-mono text-[11px] text-ink-faint">"mã giao: " {delivery_id.clone()}</span>
                                                <CheckInButton
                                                    delivery_id=delivery_id
                                                    on_done=Callback::new(move |_| {
                                                        reload.run(());
                                                        set_notice.set(Some("Đã ghi nhận đến điểm.".to_string()));
                                                    })
                                                />
                                            </div>
                                        </div>
                                    }
                                    .into_any()
                                }).unwrap_or_else(|| {
                                    view! {
                                        <p class="mt-4 text-[12px] text-ink-soft">
                                            "Tất cả điểm của chuyến đã giao xong."
                                        </p>
                                    }
                                    .into_any()
                                })}
                            </Panel>
                        }
                        .into_any()
                    }
                }
            }}

            {move || {
                if loading.get() || error.get().is_some() {
                    return ().into_any();
                }
                view! {
                    <Panel index="02" label="COD" title="Ví tiền hôm nay">
                        <KeyValueStrip items=wallet_items() />
                    </Panel>
                }
                .into_any()
            }}

            <DriverSyncPanel />
        </div>
    }
}

// ---------------------------------------------------------------------------
// Danh sách chuyến — ĐỌC: dòng 48px, mã chuyến làm đầu dòng.
// ---------------------------------------------------------------------------

#[component]
pub fn DriverTrips() -> impl IntoView {
    let (trips, set_trips) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);

    let reload = move || {
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Driver, "/mobile/trips").await {
                Ok(value) => {
                    set_trips.set(rows_of(&value));
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_loading.set(false);
                }
            }
        });
    };
    reload();

    view! {
            <PageBar
                eyebrow="02 · CHUYẾN"
                title="Chuyến của tôi"
                description="Mọi chuyến được phân công, mới nhất trước."
            />

            {move || {
                if loading.get() {
                    return view! {
                        <div class="mt-6">
                            <LoadingRows columns=1 rows=5 />
                        </div>
                    }
                    .into_any();
                }
                if let Some(message) = error.get() {
                    return view! {
                        <div class="mt-6 max-w-2xl">
                            <ErrorState message=message on_retry=Callback::new(move |_| reload()) />
                        </div>
                    }
                    .into_any();
                }
                if trips.get().is_empty() {
                    return view! {
                        <div class="mt-6 max-w-2xl">
                            <EmptyState
                                title="Chưa có chuyến nào"
                                description="Chuyến phân công sẽ hiển thị ở đây."
                            />
                        </div>
                    }
                    .into_any();
                }
                let count = trips.get().len();
                view! {
                    <div class="mt-6">
                        <Panel index="01" label="CHUYẾN" title="Danh sách chuyến">
                            <p class="mb-1 tabular-nums text-[11px] text-ink-faint">
                                {format!("{count} chuyến")}
                            </p>
                            <ul>
                                {trips.get().into_iter().map(|trip| {
                                    let id = first_text(&trip, &["id"]);
                                    let code = first_text(&trip, &["tripCode", "code"]);
                                    let status = first_text(&trip, &["status"]);
                                    let route = format!(
                                        "{} → {}",
                                        first_text(&trip, &["origin"]),
                                        first_text(&trip, &["destination"]),
                                    );
                                    let day = first_text(&trip, &["departureTime", "createdAt"]);
                                    view! {
                                        <li>
                                            <a
                                                class="flex h-[48px] flex-col justify-center gap-0.5 border-b border-line px-1 last:border-b-0 hover:bg-surface-alt"
                                                href=Portal::Driver.href(&format!("/trip/{id}"))
                                            >
                                                <span class="flex items-baseline justify-between gap-3">
                                                    <span class="truncate font-mono text-[12px] font-semibold text-ink">
                                                        {code}
                                                    </span>
                                                    <StatusLabel tone=trip_tone(&status)>{trip_label(&status)}</StatusLabel>
                                                </span>
                                                <span class="flex items-baseline justify-between gap-3 text-[11px]">
                                                    <span class="truncate text-ink-soft">{route}</span>
                                                    <span class="tabular-nums text-ink-faint">{format_date(&day)}</span>
                                                </span>
                                            </a>
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                        </Panel>
                    </div>
                }
                .into_any()
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Chi tiết chuyến — LÀM: điểm dừng dạng stepper dọc, nút chính dính đáy.
// ---------------------------------------------------------------------------

/// Một điểm dừng trong stepper: mục tiêu thụ, mã giao, COD phải thu và
/// hành động theo trạng thái. Điểm đang làm (đầu tiên chưa giao) dấu chấm
/// teal — một điểm teal duy nhất trên màn hình.
#[component]
fn StopRow(stop: Value, trip_id: String, is_next: bool, on_reload: Callback<()>) -> impl IntoView {
    let address = first_text(&stop, &["address"]);
    let status = first_text(&stop, &["status"]);
    let delivery_id = first_text(&stop, &["deliveryId", "id"]);
    let sequence = stop.get("sequence").and_then(Value::as_i64).unwrap_or(0);
    let cod = number_of(&stop, &["codAmountExpected"]);
    let tone = stop_tone(&status);
    // Nhãn và trạng thái tính trước khi vào `view!`: mỗi `{...}` trong view tạo
    // một closure `FnOnce`, dùng `status` ở hai closure là move hai lần.
    let status_label_text = stop_label(&status);
    let is_pending = status == "PENDING";
    let is_arrived = status == "ARRIVED";
    // Điểm đang làm dùng chấm teal, không phải tone của trạng thái.
    let dot_class = if is_next {
        "bg-accent".to_string()
    } else {
        tone.dot_class().to_string()
    };
    let navigate = leptos_router::hooks::use_navigate();

    view! {
        <li class="relative pb-6 last:pb-0">
            <span class="absolute left-1.5 top-2 bottom-5 w-px bg-line" aria-hidden="true"></span>
            <span class=format!("absolute left-1.5 top-2 h-1.5 w-1.5 rounded-full {dot_class}") aria-hidden="true"></span>
            <div class="pl-7">
                <div class="flex items-baseline justify-between gap-3">
                    <h3 class="min-w-0 font-mono text-[12px] font-semibold text-ink">
                        <span class="inline-block min-w-8">{format!("Điểm {sequence}")}</span>
                        <span class="ml-2 truncate text-[12px] text-ink-soft">{address}</span>
                    </h3>
                    <StatusLabel tone=tone>{status_label_text}</StatusLabel>
                </div>
                <p class="mt-1 font-mono text-[11px] text-ink-faint">
                    "mã giao: " {delivery_id.clone()}
                    {if cod > 0.0 {
                        view! {
                            <span class="ml-2 tabular-nums text-ink-soft">
                                {format!("COD phải thu: {}", format_currency(cod))}
                            </span>
                        }
                        .into_any()
                    } else {
                        ().into_any()
                    }}
                </p>
                <div class="mt-2">
                    {if is_pending {
                        view! {
                            <CheckInButton delivery_id=delivery_id.clone() on_done=on_reload />
                        }
                        .into_any()
                    } else if is_arrived {
                        let delivery_for_pod = delivery_id.clone();
                        view! {
                            <Button
                                variant=ButtonVariant::Secondary
                                on_click=Callback::new(move |_| {
                                    navigate(&format!("/trip/{trip_id}/stop/{delivery_for_pod}/pod"), Default::default());
                                })
                            >
                                "Chụp ảnh giao hàng"
                            </Button>
                        }
                        .into_any()
                    } else {
                        view! {
                            <span class="text-[11px] text-ink-faint">"Đã giao"</span>
                        }
                        .into_any()
                    }}
                </div>
            </div>
        </li>
    }
}

#[component]
pub fn DriverTripDetail(#[prop(into)] id: String) -> impl IntoView {
    let (stops, set_stops) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (notice, set_notice) = signal(None::<String>);
    let navigate = leptos_router::hooks::use_navigate();

    // `Callback` là `Copy`, nên mọi closure bên dưới đều `FnMut`: nếu để
    // `reload` là closure thường, closure ngoài sẽ `FnOnce` và view không
    // render lại được sau khi bấm "Đã đến".
    let id_for_load = id.clone();
    let reload_cb = Callback::new(move |_: ()| {
        let id = id_for_load.clone();
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Driver, &format!("/mobile/trips/{id}/stops")).await {
                Ok(value) => {
                    set_stops.set(rows_of(&value));
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_loading.set(false);
                }
            }
        });
    });
    let reload = move || reload_cb.run(());
    reload();

    let next = move || {
        ordered_stops(&stops.get())
            .into_iter()
            .find(|stop| first_text(stop, &["status"]) != "DELIVERED")
    };
    let totals = move || {
        let list = ordered_stops(&stops.get());
        let total = list.len();
        let done = list
            .iter()
            .filter(|stop| first_text(stop, &["status"]) == "DELIVERED")
            .count();
        let cod: f64 = list
            .iter()
            .map(|stop| number_of(stop, &["codAmountExpected"]))
            .sum();
        (done, total, cod)
    };

    // Thanh hành động dính đáy: nút chính của điểm đang làm. Nav cố định
    // chiếm ~44px + safe area nên offset bottom cho khỏi che mất nút.
    let footer_class = "sticky z-20 mt-6 border-t border-line bg-surface px-4 py-2";
    // `id` được dùng ở tiêu đề và ở hai closure render; mỗi `{...}` trong
    // view! là một closure riêng nên phải có bản sao cho từng chỗ.
    let title = format!("Điểm dừng · {id}");
    let id_for_row = id.clone();
    let id_for_footer = id.clone();

    view! {
        <PageBar
            eyebrow="TÀI XẾ · CHUYẾN"
            title=title
            description="Xác nhận điểm dừng, ghi ảnh chứng từ (POD) và thu COD tại điểm giao."
        />

        <p class="mt-2">
            <a class="text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2" href=Portal::Driver.href("/trips")>
                "← Danh sách chuyến"
            </a>
        </p>

        {move || notice.get().map(|message| view! {
            <div class="mt-3">
                <PartialBanner tone=StatusTone::Success>
                    <span class="flex-1">{message}</span>
                    <button
                        type="button"
                        class="text-ink-faint hover:text-ink"
                        aria-label="Đóng thông báo"
                        on:click=move |_| set_notice.set(None)
                    >"×"</button>
                </PartialBanner>
            </div>
        })}

        {move || {
            if loading.get() {
                return view! {
                    <div class="mt-6">
                        <LoadingRows columns=1 rows=6 />
                    </div>
                }
                .into_any();
            }
            if let Some(message) = error.get() {
                return view! {
                    <div class="mt-6 max-w-2xl">
                        <ErrorState message=message on_retry=Callback::new(move |_| reload()) />
                    </div>
                }
                .into_any();
            }
            let list = ordered_stops(&stops.get());
            if list.is_empty() {
                return view! {
                    <div class="mt-6 max-w-2xl">
                        <EmptyState
                            title="Chuyến chưa có điểm dừng nào"
                            description="Điểm dừng được tính kế hoạch sẽ hiển thị ở đây."
                        />
                    </div>
                }
                .into_any();
            }
            let (done, total, cod) = totals();
            let next_stop = next();
            // `id` là String; clone ra biến riêng để closure trong view không
            // move biến gốc (closure `FnOnce` → view không render lại được).
            let trip_id = id_for_row.clone();
            let next_key = next_stop
                .as_ref()
                .map(|stop| first_text(stop, &["deliveryId", "id"]))
                .unwrap_or_default();
            let is_next = move |stop: &Value| -> bool {
                first_text(stop, &["deliveryId", "id"]) == next_key
            };
            view! {
                <div class="mt-6">
                    <div class="flex items-baseline justify-between gap-4">
                        <p class="font-mono text-[32px] font-semibold tabular-nums text-ink">
                            {format!("{done}/{total}")}
                            <span class="ml-1 text-[12px] font-normal not-italic text-ink-soft">"/ điểm"</span>
                        </p>
                        <span class="tabular-nums text-[12px] text-ink-soft">
                            {format!("COD chuyến: {}", format_currency(cod))}
                        </span>
                    </div>
                    <Panel index="01" label="ĐIỂM DỪNG" title=format!("{total} điểm dừng")>
                        <ol class="border-l border-line py-1">
                            {list.into_iter().map(|stop| {
                                let next_here = is_next(&stop);
                                view! {
                                    <StopRow stop=stop trip_id=trip_id.clone() is_next=next_here on_reload=reload_cb />
                                }
                            }).collect_view()}
                        </ol>
                    </Panel>
                </div>
            }
            .into_any()
        }}

        // Vùng chính kết thúc; footer dính đáy bên ngoài vùng cuộn.
        <div class=footer_class style="bottom: calc(56px + env(safe-area-inset-bottom, 0px))">
            {move || {
                let list = ordered_stops(&stops.get());
                let next_stop = next();
                if list.is_empty() {
                    return ().into_any();
                }
                let (done, _, _) = totals();
                // Chốt trạng thái + id trước khi dựng view: closure view là
                // `FnOnce` khi move `id`/`reload`, và `FnMut` là bắt buộc để
                // thanh này cập nhật sau khi check-in.
                let trip_id = id_for_footer.clone();
                match next_stop {
                    Some(stop) => {
                        let status = first_text(&stop, &["status"]);
                        let delivery_id = first_text(&stop, &["deliveryId", "id"]);
                        if status == "PENDING" {
                            view! {
                                <CheckInButton
                                    delivery_id=delivery_id
                                    on_done=Callback::new(move |_| {
                                        reload_cb.run(());
                                        set_notice.set(Some("Đã ghi nhận đến điểm.".to_string()));
                                    })
                                />
                            }
                            .into_any()
                        } else {
                            // `use_navigate` trả `Fn + Clone` (không `Copy`): clone
                            // ở đây để closure ngoài vẫn là `FnMut`.
                            let go = navigate.clone();
                            view! {
                                <Button
                                    variant=ButtonVariant::Primary
                                    on_click=Callback::new(move |_| {
                                        go(&format!("/trip/{trip_id}/stop/{delivery_id}/pod"), Default::default());
                                    })
                                >
                                    "Chụp ảnh giao hàng"
                                </Button>
                            }
                            .into_any()
                        }
                    }
                    None => view! {
                        <p class="text-center text-[12px] text-ink-faint">
                            {format!("Tất cả {done} điểm đã giao")}
                        </p>
                    }
                    .into_any(),
                }
            }}
        </div>
    }
}

// ---------------------------------------------------------------------------
// Upload POD — LÀM: 3 bước ảnh → COD → xác nhận.
// ---------------------------------------------------------------------------

/// Các bước POD: chọn ảnh → nhập COD → xác nhận tải lên.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PodStep {
    Photo,
    Cod,
    Confirm,
}

/// Thanh stepper dạng sổ: chỉ mục mono, mục hiện tại gạch chân ink,
/// mục đã qua dấu chấm teal (một điểm teal duy nhất trên trang).
#[component]
fn Stepper(step: PodStep) -> impl IntoView {
    let items = [
        (PodStep::Photo, "01", "Ảnh"),
        (PodStep::Cod, "02", "COD"),
        (PodStep::Confirm, "03", "Xác nhận"),
    ];
    let nodes = items
        .into_iter()
        .map(|(value, number, label)| {
            let done = (value as u8) < (step as u8);
            let current = value == step;
            view! {
                <span
                    class=move || {
                        let class = if current {
                            "border-b-2 border-ink font-semibold text-ink"
                        } else if done {
                            "text-accent"
                        } else {
                            "text-ink-faint"
                        };
                        format!("flex items-baseline gap-1.5 py-1 text-[11px] {class}")
                    }
                >
                    {done.then(|| view! { <StatusDot tone=StatusTone::Info /> })}
                    <span class="font-mono">{number}</span>
                    {label}
                </span>
            }
        })
        .collect_view();

    view! {
        <nav class="flex items-center gap-6" aria-label="Các bước giao hàng">{nodes}</nav>
    }
}

#[component]
pub fn PodUpload(#[prop(into)] delivery_id: String) -> impl IntoView {
    let (step, set_step) = signal(PodStep::Photo);
    let (file, set_file) = signal(None::<web_sys::File>);
    let (file_name, set_file_name) = signal(String::new());
    let (cod, set_cod) = signal(String::new());
    let (busy, set_busy) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (done, set_done) = signal(None::<String>);

    let on_file = Callback::new(move |event: web_sys::Event| {
        if busy.get_untracked() {
            return;
        }
        let Some(target) = event.target() else {
            return;
        };
        let Some(input) = target.dyn_ref::<web_sys::HtmlInputElement>() else {
            return;
        };
        let Some(picked) = input.files().and_then(|files| files.get(0)) else {
            return;
        };

        let name = picked.name();
        let lower = name.to_ascii_lowercase();
        if !(lower.ends_with(".jpg")
            || lower.ends_with(".jpeg")
            || lower.ends_with(".png")
            || lower.ends_with(".webp"))
        {
            set_error.set(Some(
                "Chỉ nhận ảnh .jpg, .jpeg, .png hoặc .webp.".to_string(),
            ));
            return;
        }

        set_file.set(Some(picked));
        set_file_name.set(name);
        set_error.set(None);
        set_step.set(PodStep::Cod);
    });

    let submit = Callback::new(move |_: ()| {
        if busy.get_untracked() {
            return;
        }
        let cod_value = cod.get_untracked();
        if !cod_value.trim().is_empty() {
            // Chặn tại UI: chuỗi "12abc" hoặc số âm sẽ bị backend từ chối, nhưng
            // báo ngay tại đây thì tài xế biết phải sửa gì.
            match cod_value.trim().parse::<f64>() {
                Ok(value) if value.is_finite() && value >= 0.0 => {}
                _ => {
                    set_error.set(Some("COD thu được phải là số không âm.".to_string()));
                    return;
                }
            }
        }
        let Some(picked) = file.get_untracked() else {
            set_error.set(Some("Chưa có ảnh để tải lên.".to_string()));
            return;
        };
        let delivery = delivery_id.clone();
        let name = file_name.get_untracked();

        set_busy.set(true);
        set_error.set(None);
        set_done.set(None);

        spawn_local(async move {
            let bytes = match picked.array_buffer().await {
                Ok(buffer) => js_sys::Uint8Array::new(&buffer).to_vec(),
                Err(_) => {
                    set_error.set(Some("Không đọc được ảnh đã chọn.".to_string()));
                    set_busy.set(false);
                    return;
                }
            };

            // `codCollected` phải nằm trong multipart: backend đọc field này
            // từ chính body, không từ query string.
            let trimmed = cod_value.trim();
            let fields: Vec<(&str, String)> = if trimmed.is_empty() {
                vec![("type", "IMAGE".to_string())]
            } else {
                vec![
                    ("type", "IMAGE".to_string()),
                    ("codCollected", trimmed.to_string()),
                ]
            };

            let path = format!("/mobile/uploads/pod/{delivery}");
            match api::post_file_with_fields(
                Portal::Driver,
                &path,
                "file",
                &name,
                &picked.type_(),
                &bytes,
                &fields,
            )
            .await
            {
                Ok(value) => {
                    set_done.set(Some(
                        value
                            .get("url")
                            .and_then(Value::as_str)
                            .unwrap_or("Đã tải ảnh lên.")
                            .to_string(),
                    ));
                    set_step.set(PodStep::Confirm);
                    set_busy.set(false);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_busy.set(false);
                }
            }
        });
    });

    let error_banner = move || {
        error.get().map(|message| {
            view! {
                <PartialBanner tone=StatusTone::Danger>
                    <span class="flex-1">{message}</span>
                </PartialBanner>
            }
            .into_any()
        })
    };

    view! {
        <PageBar
            eyebrow="TÀI XẾ · CHỨNG TỪ"
            title="Ảnh giao hàng (POD)"
            description="Chụp ảnh kiện hàng tại điểm giao. Ảnh được lưu vào kho S3 qua rust-api."
        />

        <p class="mt-2">
            <a class="text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2" href=Portal::Driver.href("/trips")>
                "← Danh sách chuyến"
            </a>
        </p>

        <Stepper step=step.get() />

        // Vùng chính thay đổi theo bước; thanh hành động dính đáy ở cuối file.
        <div class="pb-24">
            {move || match step.get() {
                PodStep::Photo => view! {
                    <div class="mt-6">
                        <Panel index="01" label="ẢNH" title="Chụp ảnh kiện hàng">
                            {error_banner()}
                            <label
                                class="inline-flex h-9 cursor-pointer items-center rounded bg-ink px-3 text-[12px] font-medium text-surface disabled:opacity-50"
                                for="pod-file"
                            >
                                "Chọn / chụp ảnh"
                            </label>
                            <input
                                id="pod-file"
                                type="file"
                                accept="image/jpeg,image/png,image/webp"
                                capture="environment"
                                class="sr-only"
                                disabled=move || busy.get()
                                on:change=move |event| on_file.run(event)
                            />
                            <p class="mt-3 text-[11px] leading-5 text-ink-faint">
                                "Chụp thật ổn định tại điểm giao, không chụp màn hình hay giấy tờ khác."
                            </p>
                            {move || {
                                let name = file_name.get();
                                (!name.is_empty()).then(|| view! {
                                    <p class="mt-3 border-l-2 border-accent py-1 pl-3 font-mono text-[11px] text-ink">
                                        {name}
                                    </p>
                                })
                            }}
                        </Panel>
                    </div>
                }
                .into_any(),
                PodStep::Cod => view! {
                    <div class="mt-6 max-w-2xl">
                        <Panel index="02" label="COD" title="Thu tiền khi giao">
                            {error_banner()}
                            <Input
                                id="pod-cod"
                                label="COD thu được (VND)"
                                type_="number"
                                value=cod.get()
                                placeholder="0"
                                disabled=busy.get()
                                on_input=Callback::new(move |value: String| set_cod.set(value))
                            />
                            <p class="mt-3 text-[11px] leading-5 text-ink-faint">
                                "Để trống nếu khách không trả tiền. Số nhập không được vượt quá COD phải thu của điểm giao."
                            </p>
                        </Panel>
                    </div>
                }
                .into_any(),
                PodStep::Confirm => {
                    let cod_value = cod.get();
                    view! {
                        <div class="mt-6 max-w-2xl">
                            <Panel index="03" label="XÁC NHẬN" title="Tóm tắt trước khi tải lên">
                                {move || {
                                    if let Some(url) = done.get() {
                                        let line = format!("Đã tải ảnh lên: {url}");
                                        view! {
                                            <>
                                                <p class="font-mono text-[12px] text-ink">{line}</p>
                                                <p class="mt-2 text-[12px] text-ink-soft">
                                                    "Hệ thống lưu ảnh vào kho S3 và gắn vào mã giao."
                                                </p>
                                            </>
                                        }
                                        .into_any()
                                    } else {
                                        let name = file_name.get();
                                        let cod_display = if cod_value.trim().is_empty() {
                                            "—".to_string()
                                        } else {
                                            format_currency(cod_value.parse::<f64>().unwrap_or(0.0))
                                        };
                                        view! {
                                            <>
                                                <p class="text-[13px] font-medium text-ink">
                                                    {format!("Ảnh: {name}")}
                                                </p>
                                                <p class="mt-1 text-[13px] font-medium tabular-nums text-ink">
                                                    {format!("COD thu được: {cod_display}")}
                                                </p>
                                            </>
                                        }
                                        .into_any()
                                    }
                                }}
                                {error_banner()}
                            </Panel>
                        </div>
                    }
                    .into_any()
                }
            }}
        </div>

        // Thanh hành động dính đáy: mỗi bước một hành động chính.
        <div class="sticky z-20 border-t border-line bg-surface px-4 py-2" style="bottom: calc(56px + env(safe-area-inset-bottom, 0px))">
            {move || match step.get() {
                PodStep::Photo => view! {
                    <div class="flex items-center justify-between">
                        <p class="text-[12px] text-ink-soft">
                            "Bước 01 · Chọn ảnh"
                        </p>
                        <Button
                            variant=ButtonVariant::Primary
                            disabled=file_name.get().is_empty()
                            on_click=Callback::new(move |_| set_step.set(PodStep::Cod))
                        >
                            "Tiếp theo"
                        </Button>
                    </div>
                }
                .into_any(),
                PodStep::Cod => view! {
                    <div class="flex items-center justify-between">
                        <Button
                            variant=ButtonVariant::Secondary
                            on_click=Callback::new(move |_| set_step.set(PodStep::Photo))
                        >
                            "Quay lại"
                        </Button>
                        <Button
                            variant=ButtonVariant::Primary
                            disabled=busy.get()
                            on_click=submit
                        >
                            {move || if busy.get() { "Đang tải lên…" } else { "Xác nhận" }}
                        </Button>
                    </div>
                }
                .into_any(),
                PodStep::Confirm => view! {
                    <div class="flex items-center justify-between">
                        <p class="text-[12px] text-ink-soft">
                            "Hoàn tất bước 03 · Kết quả"
                        </p>
                        <Button
                            variant=ButtonVariant::Secondary
                            on_click=Callback::new(move |_| {
                                set_step.set(PodStep::Photo);
                                set_file.set(None);
                                set_file_name.set(String::new());
                                set_done.set(None);
                                set_error.set(None);
                            })
                        >
                            "Giao hàng tiếp"
                        </Button>
                    </div>
                }
                .into_any(),
            }}
        </div>
    }
}

// ---------------------------------------------------------------------------
// Nộp tiền (remittance) — LÀM: form số + panel biên lai.
// ---------------------------------------------------------------------------

#[component]
pub fn Remittance() -> impl IntoView {
    let (total, set_total) = signal(String::new());
    let (expenses, set_expenses) = signal(String::new());
    let (busy, set_busy) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (receipt, set_receipt) = signal(None::<Value>);

    let submit = Callback::new(move |_: ()| {
        if busy.get_untracked() {
            return;
        }
        let cod = total.get_untracked().trim().parse::<f64>().unwrap_or(0.0);
        let spent = expenses
            .get_untracked()
            .trim()
            .parse::<f64>()
            .unwrap_or(0.0);
        if !cod.is_finite() || cod <= 0.0 {
            set_error.set(Some("Số COD phải là số dương.".to_string()));
            return;
        }
        if spent < 0.0 || !spent.is_finite() || spent > cod {
            set_error.set(Some(
                "Chi phí không được âm và không vượt quá COD.".to_string(),
            ));
            return;
        }

        set_busy.set(true);
        set_error.set(None);
        let body = json!({ "totalCod": cod, "expenses": spent, "amount": cod - spent });
        spawn_local(async move {
            match api::post(Portal::Driver, "/driver-app/remittance", &body).await {
                Ok(value) => {
                    set_receipt.set(Some(value));
                    set_busy.set(false);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_busy.set(false);
                }
            }
        });
    });

    view! {
        <PageBar
            eyebrow="TÀI XẾ · QUỸ"
            title="Nộp tiền COD"
            description="Khai số COD đã thu và chi phí đã trừ; hệ thống trả mã đối soát để đưa quầy thu ngân."
        />

        <p class="mt-2">
            <a class="text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2" href=Portal::Driver.href("/")>
                "← Trang chủ tài xế"
            </a>
        </p>

        <div class="mt-6 max-w-2xl space-y-3">
            <Panel index="01" label="PHIẾU NỘP" title="Nộp tiền COD">
                {move || error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>
                        <span class="flex-1">{message}</span>
                    </PartialBanner>
                })}
                <form
                    class="flex flex-col gap-3"
                    on:submit=move |event| {
                        event.prevent_default();
                        submit.run(());
                    }
                >
                    <Input
                        id="remittance-total"
                        label="Tổng COD đã thu"
                        type_="number"
                        value=total.get()
                        placeholder="0"
                        disabled=busy.get()
                        on_input=Callback::new(move |value: String| set_total.set(value))
                    />
                    <Input
                        id="remittance-expenses"
                        label="Chi phí đã trừ"
                        type_="number"
                        value=expenses.get()
                        placeholder="0"
                        disabled=busy.get()
                        on_input=Callback::new(move |value: String| set_expenses.set(value))
                    />
                    <Button variant=ButtonVariant::Primary disabled=busy.get() on_click=submit>
                        {move || if busy.get() { "Đang gửi…" } else { "Gửi phiếu nộp" }}
                    </Button>
                </form>
            </Panel>

            {move || receipt.get().map(|value| {
                // Backend trả `{ data: [...], pendingAmount }` (không có
                // `remittanceCode`/`amount` ở tầng ngoài). Phiếu vừa tạo đứng
                // đầu danh sách vì sắp mới nhất trước.
                let newest = value
                    .get("data")
                    .and_then(Value::as_array)
                    .and_then(|rows| rows.first())
                    .cloned()
                    .unwrap_or_else(|| value.clone());
                let code = first_text(&newest, &["remittanceCode", "code", "id"]);
                let amount = number_of(&newest, &["amountRemitted", "amount", "netAmount"]);
                view! {
                    <Panel index="02" label="BIÊN LAI" title="Mã đối soát">
                        <DefinitionList items=vec![
                            ("Mã".to_string(), code),
                            ("Số tiền nộp".to_string(), format_currency(amount)),
                            (
                                "Ghi chú".to_string(),
                                "Đưa mã này cho thu ngân khi nộp tiền.".to_string(),
                            ),
                        ] />
                    </Panel>
                }
                .into_any()
            })}
        </div>
    }
}

// ---------------------------------------------------------------------------
// Báo cáo chi phí — LÀM: form số + panel biên lai.
// ---------------------------------------------------------------------------

/// Loại chi phí theo danh mục backend (`create_driver_expense`): giá trị
/// ngoài danh sách này bị backend gán thành OTHER — không để người dùng
/// chọn loại rồi bị backend ánh xạ sang giá trị khác.
const EXPENSE_CATEGORIES: &[(&str, &str)] = &[
    ("FUEL", "Nhiên liệu"),
    ("TOLL", "Cầu đường"),
    ("PARKING", "Bãi đỗ xe"),
    ("MAINTENANCE", "Bảo trì"),
    ("ALLOWANCE", "Phụ cấp"),
    ("OTHER", "Khác"),
];

#[component]
pub fn DriverExpenses() -> impl IntoView {
    let (amount, set_amount) = signal(String::new());
    let (note, set_note) = signal(String::new());
    let (category, set_category) = signal("FUEL".to_string());
    let (busy, set_busy) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (receipt, set_receipt) = signal(None::<Value>);

    let submit = Callback::new(move |_: ()| {
        if busy.get_untracked() {
            return;
        }
        let value = amount.get_untracked().trim().parse::<f64>().unwrap_or(0.0);
        let note_value = note.get_untracked();
        if !value.is_finite() || value <= 0.0 {
            set_error.set(Some("Số tiền phải lớn hơn 0.".to_string()));
            return;
        }
        if note_value.trim().is_empty() {
            set_error.set(Some("Vui lòng mô tả khoản chi.".to_string()));
            return;
        }
        if note_value.chars().count() > 500 {
            set_error.set(Some("Mô tả tối đa 500 ký tự.".to_string()));
            return;
        }

        set_busy.set(true);
        set_error.set(None);
        let body = json!({
            "category": category.get_untracked(),
            "amount": value,
            "note": note_value.trim(),
        });
        spawn_local(async move {
            match api::post(Portal::Driver, "/driver-app/expenses", &body).await {
                Ok(value) => {
                    set_receipt.set(Some(value));
                    set_amount.set(String::new());
                    set_note.set(String::new());
                    set_busy.set(false);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_busy.set(false);
                }
            }
        });
    });

    let category_options = EXPENSE_CATEGORIES
        .iter()
        .map(|(value, label)| (value.to_string(), label.to_string()))
        .collect::<Vec<_>>();
    let category_label = move || {
        EXPENSE_CATEGORIES
            .iter()
            .find(|(value, _)| *value == category.get())
            .map(|(_, label)| *label)
            .unwrap_or("Khác")
    };

    view! {
        <PageBar
            eyebrow="TÀI XẾ · CHI PHÍ"
            title="Báo cáo chi phí"
            description="Chỉ ghi khoản chi thật sự phát sinh trong chuyến; phiếu sẽ chờ kế toán duyệt."
        />

        <p class="mt-2">
            <a class="text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2" href=Portal::Driver.href("/")>
                "← Trang chủ tài xế"
            </a>
        </p>

        <div class="mt-6 max-w-2xl space-y-3">
            <Panel index="01" label="KHOẢN CHI" title="Chi phí mới">
                {move || error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>
                        <span class="flex-1">{message}</span>
                    </PartialBanner>
                })}
                <form
                    class="flex flex-col gap-3"
                    on:submit=move |event| {
                        event.prevent_default();
                        submit.run(());
                    }
                >
                    <Select
                        id="expense-category"
                        label="Loại chi phí"
                        value=category.get()
                        options=category_options
                        disabled=busy.get()
                        on_change=Callback::new(move |value: String| set_category.set(value))
                    />
                    <Input
                        id="expense-amount"
                        label="Số tiền"
                        type_="number"
                        value=amount.get()
                        placeholder="0"
                        disabled=busy.get()
                        on_input=Callback::new(move |value: String| set_amount.set(value))
                    />
                    <Textarea
                        id="expense-note"
                        label="Mô tả"
                        value=note.get()
                        disabled=busy.get()
                        on_input=Callback::new(move |value: String| set_note.set(value))
                    />
                    <Button variant=ButtonVariant::Primary disabled=busy.get() on_click=submit>
                        {move || if busy.get() { "Đang gửi…" } else { "Gửi báo cáo" }}
                    </Button>
                </form>
            </Panel>

            {move || receipt.get().map(|value| {
                let amount_value = number_of(&value, &["amount"]);
                let note_value = first_text(&value, &["note"]);
                let status = first_text(&value, &["status"]);
                view! {
                    <Panel index="02" label="KẾT QUẢ" title="Biên lai chi phí">
                        <DefinitionList items=vec![
                            ("Loại".to_string(), category_label().to_string()),
                            ("Số tiền".to_string(), format_currency(amount_value)),
                            ("Mô tả".to_string(), note_value),
                            ("Trạng thái".to_string(), if status.is_empty() { "PENDING".to_string() } else { status }),
                        ] />
                        <p class="mt-3 text-[11px] leading-5 text-ink-faint">
                            "Phiếu ở trạng thái chờ duyệt; số tiền được ghi nhận ngay."
                        </p>
                    </Panel>
                }
                .into_any()
            })}
        </div>
    }
}

// ---------------------------------------------------------------------------
// An toàn / SOS — THỂ HIỆN + LÀM: giữ-để-gửi + danh sách sự cố.
// ---------------------------------------------------------------------------

/// Nút SOS giữ-để-gửi: nhấn giữ ~2 giây mới gửi (tránh chạm nhầm khi túng
/// ngực). Kèm ProgressRail cho thấy thời gian còn lại; buông ra trước là
/// hủy. Timer dùng `setInterval` của Window — không thêm dependency.
#[component]
fn SosHoldButton(
    #[prop(into)] message: String,
    #[prop(into)] lat: String,
    #[prop(into)] lng: String,
) -> impl IntoView {
    const HOLD_MS: i64 = 2_000;
    const TICK_MS: i32 = 100;

    let (holding, set_holding) = signal(false);
    let (elapsed, set_elapsed) = signal(0i64);
    let (sending, set_sending) = signal(false);
    let (done, set_done) = signal(None::<String>);
    let (error, set_error) = signal(None::<String>);
    let (timer, set_timer) = signal(None::<i32>);

    let send = Callback::new(move |_: ()| {
        if sending.get_untracked() || holding.get_untracked() {
            return;
        }
        let message = message.trim().to_string();
        if message.is_empty() {
            set_error.set(Some("Vui lòng mô tả tình huống.".to_string()));
            return;
        }
        set_sending.set(true);
        set_error.set(None);
        set_done.set(None);
        let mut body = json!({ "message": message });
        let lat = lat.trim().parse::<f64>().ok();
        let lng = lng.trim().parse::<f64>().ok();
        if let (Some(lat), Some(lng)) = (lat, lng) {
            if (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lng) {
                body["lat"] = json!(lat);
                body["lng"] = json!(lng);
            }
        }
        spawn_local(async move {
            match api::post(Portal::Driver, "/driver-app/sos", &body).await {
                Ok(_) => {
                    set_done.set(Some("Đã gửi cảnh báo SOS tới điều phối.".to_string()));
                }
                Err(err) => set_error.set(Some(err.message())),
            }
            set_sending.set(false);
            set_holding.set(false);
            set_elapsed.set(0);
            set_timer.set(None);
        });
    });

    let clear_timer = move || {
        if let (Some(window), Some(handle)) = (web_sys::window(), timer.get_untracked()) {
            window.clear_interval_with_handle(handle);
        }
        set_timer.set(None);
    };

    let start_hold = Callback::new(move |_: web_sys::PointerEvent| {
        if sending.get_untracked() || holding.get_untracked() {
            return;
        }
        set_holding.set(true);
        set_elapsed.set(0);
        let Some(window) = web_sys::window() else {
            return;
        };
        // Signal setter và `Callback` đều `Copy`: không cần clone, clippy
        // `clone_on_copy` sẽ chặn cổng `-D warnings`.
        let fire = send;
        let tick = Closure::wrap(Box::new(move || {
            let now = elapsed.get_untracked() + i64::from(TICK_MS);
            set_elapsed.set(now);
            if now >= HOLD_MS {
                if let (Some(window), Some(handle)) = (web_sys::window(), timer.get_untracked()) {
                    window.clear_interval_with_handle(handle);
                }
                set_timer.set(None);
                set_holding.set(false);
                set_elapsed.set(0);
                fire.run(());
            }
        }) as Box<dyn FnMut()>);
        // `set_interval_with_callback` chỉ nhận 1 tham số; thời gian nằm
        // trong hằng `TICK_MS` của hàm tick.
        let handle = window
            .set_interval_with_callback_and_timeout_and_arguments_0(
                tick.as_ref().unchecked_ref(),
                TICK_MS,
            )
            .expect("hẹn giờ được trong trình duyệt");
        tick.forget();
        set_timer.set(Some(handle));
    });

    let cancel_hold = Callback::new(move |_: web_sys::PointerEvent| {
        if holding.get_untracked() {
            set_holding.set(false);
            set_elapsed.set(0);
            clear_timer();
        }
    });

    view! {
        <>
            {move || done.get().map(|message| view! {
                <PartialBanner tone=StatusTone::Success>
                    <span class="flex-1">{message}</span>
                </PartialBanner>
            })}
            {move || error.get().map(|message| view! {
                <PartialBanner tone=StatusTone::Danger>
                    <span class="flex-1">{message}</span>
                </PartialBanner>
            })}
            <div class="mt-4">
                <button
                    type="button"
                    class="h-12 w-full rounded bg-danger px-3 text-[13px] font-semibold text-surface disabled:opacity-50"
                    disabled=sending.get()
                    on:pointerdown=move |event: web_sys::PointerEvent| start_hold.run(event)
                    on:pointerup=move |event: web_sys::PointerEvent| cancel_hold.run(event)
                    on:pointercancel=move |event: web_sys::PointerEvent| cancel_hold.run(event)
                >
                    {move || if sending.get() {
                        "Đang gửi…"
                    } else if holding.get() {
                        "Giữ để gửi…"
                    } else {
                        "Giữ nút để gửi SOS"
                    }}
                </button>
                <ProgressRail value=elapsed.get() as f64 max=HOLD_MS as f64 />
                <p class="mt-2 text-[11px] leading-5 text-ink-faint">
                    "Nhấn giữ ~2 giây để gửi. Buông ra trước là hủy."
                </p>
            </div>
        </>
    }
}

#[component]
pub fn DriverSafety() -> impl IntoView {
    let (incidents, set_incidents) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (list_error, set_list_error) = signal(None::<String>);

    let (message, set_message) = signal(String::new());
    let (lat, set_lat) = signal(String::new());
    let (lng, set_lng) = signal(String::new());

    let load_incidents = move || {
        set_loading.set(true);
        set_list_error.set(None);
        spawn_local(async move {
            // Cảnh báo của **chính tài xế này**: `/logistics/sos` là màn điều
            // phối (đòi `sos:manage`) nên tài xế nhận 403 trên trang của mình.
            match api::get(Portal::Driver, "/driver-app/sos").await {
                Ok(value) => {
                    set_incidents.set(rows_of(&value));
                    set_loading.set(false);
                }
                Err(err) => {
                    set_list_error.set(Some(err.message()));
                    set_loading.set(false);
                }
            }
        });
    };
    load_incidents();
    let retry_incidents = Callback::new(move |_: ()| load_incidents());

    let incident_tone = |status: &str| match status {
        "RESOLVED" => StatusTone::Success,
        "ACKNOWLEDGED" => StatusTone::Warning,
        _ => StatusTone::Danger,
    };

    view! {
        <PageBar
            eyebrow="TÀI XẾ · AN TOÀN"
            title="An toàn"
            description="Chỉ dùng khi thật sự khẩn cấp. Cảnh báo được gửi ngay tới điều phối, không chờ mạng."
        />

        <p class="mt-2 flex flex-wrap gap-4">
            <a class="text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2" href=Portal::Driver.href("/")>
                "← Trang chủ tài xế"
            </a>
            <a class="text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2" href=Portal::Driver.href("/tracking")>
                "Theo dõi hành trình"
            </a>
        </p>

        <div class="mt-6 max-w-2xl space-y-3">
            <Panel index="01" label="CẢNH BÁO" title="Gửi SOS cho điều phối">
                <Textarea
                    id="sos-message"
                    label="Mô tả tình huống"
                    value=message.get()
                    on_input=Callback::new(move |value: String| set_message.set(value))
                />
                <div class="grid grid-cols-2 gap-3">
                    <Input
                        id="sos-lat"
                        label="Vĩ độ"
                        type_="number"
                        value=lat.get()
                        placeholder="16.0667"
                        on_input=Callback::new(move |value: String| set_lat.set(value))
                    />
                    <Input
                        id="sos-lng"
                        label="Kinh độ"
                        type_="number"
                        value=lng.get()
                        placeholder="108.2000"
                        on_input=Callback::new(move |value: String| set_lng.set(value))
                    />
                </div>
                <SosHoldButton message=message.get() lat=lat.get() lng=lng.get() />
            </Panel>

            <Panel index="02" label="SỰ CỐ" title="Lịch sử cảnh báo">
                {move || {
                    if loading.get() {
                        return view! { <LoadingRows columns=1 rows=4 /> }.into_any();
                    }
                    if let Some(err_message) = list_error.get() {
                        return view! {
                            <ErrorState message=err_message on_retry=retry_incidents />
                        }
                        .into_any();
                    }
                    if incidents.get().is_empty() {
                        return view! {
                            <EmptyState
                                title="Chưa có cảnh báo nào"
                                description="Cảnh báo SOS đã gửi sẽ hiển thị ở đây."
                            />
                        }
                        .into_any();
                    }
                    view! {
                        <ul class="divide-y divide-line border-y border-line">
                            {incidents.get().into_iter().map(|row| {
                                let code = first_text(&row, &["sosCode", "id"]);
                                let text = first_text(&row, &["message"]);
                                let status = first_text(&row, &["status"]);
                                let created = first_text(&row, &["createdAt"]);
                                view! {
                                    <li class="py-2.5">
                                        <div class="flex items-baseline justify-between gap-3">
                                            <span class="font-mono text-[11px] text-ink">{code}</span>
                                            <StatusChip tone=incident_tone(&status)>{status}</StatusChip>
                                        </div>
                                        <p class="mt-0.5 text-[12px] text-ink-soft">{text}</p>
                                        <p class="mt-0.5 font-mono text-[10px] text-ink-faint">
                                            {format_datetime(&created)}
                                        </p>
                                    </li>
                                }
                            }).collect_view()}
                        </ul>
                    }
                    .into_any()
                }}
            </Panel>
        </div>
    }
}

// ---------------------------------------------------------------------------
// Theo dõi hành trình (GPS) — THỂ HIỆN: Timeline + lần gửi GPS gần nhất.
// ---------------------------------------------------------------------------

const GPS_QUEUE_KEY: &str = "smartlogi_driver_gps_queue";

/// Một điểm chờ gửi. Lưu `localStorage` để không mất khi đóng tab.
pub fn read_queue() -> Vec<Value> {
    use gloo_storage::Storage;
    gloo_storage::LocalStorage::get::<Vec<Value>>(GPS_QUEUE_KEY).unwrap_or_default()
}

pub fn write_queue(points: &[Value]) {
    use gloo_storage::Storage;
    let _ = gloo_storage::LocalStorage::set(GPS_QUEUE_KEY, points);
}

/// Một điểm hàng đợi → một mốc Timeline (cũ → mới theo thứ tự lưu).
fn timeline_items(queue: &[Value]) -> Vec<TimelineItem> {
    queue
        .iter()
        .map(|point| {
            let time = point
                .get("timestamp")
                .and_then(Value::as_str)
                .map(format_datetime)
                .unwrap_or_else(|| "—".to_string());
            let lat = point.get("lat").and_then(Value::as_f64).unwrap_or(0.0);
            let lng = point.get("lng").and_then(Value::as_f64).unwrap_or(0.0);
            let mut detail = format!("vĩ độ {lat}, kinh độ {lng}");
            if let Some(speed) = point.get("speed").and_then(Value::as_f64) {
                if speed > 0.0 {
                    detail = format!("{detail} · {} km/h", format_number(speed));
                }
            }
            TimelineItem::new(time, "Ghi nhận vị trí", detail, StatusTone::Info)
        })
        .collect()
}

#[component]
pub fn DriverTracking() -> impl IntoView {
    let (flushing, set_flushing) = signal(false);
    let (pending, set_pending) = signal(read_queue().len());
    let (last, set_last) = signal(Option::<Value>::None);
    let (last_sent, set_last_sent) = signal(Option::<Value>::None);
    let (error, set_error) = signal(None::<String>);

    let flush = Callback::new(move |_: ()| {
        if flushing.get_untracked() {
            return;
        }
        let queue = read_queue();
        if queue.is_empty() {
            set_pending.set(0);
            return;
        }
        set_flushing.set(true);
        spawn_local(async move {
            let body = json!({ "points": queue.clone() });
            match api::post(Portal::Driver, "/mobile/gps-batch", &body).await {
                Ok(_) => {
                    // Chỉ xoá hàng đợi khi máy chủ đã nhận: mất mạng giữa chừng
                    // mà xoá trước là mất điểm của tài xế.
                    write_queue(&[]);
                    set_last_sent.set(queue.last().cloned());
                    set_pending.set(0);
                    set_error.set(None);
                }
                Err(err) => {
                    set_pending.set(read_queue().len());
                    set_error.set(Some(err.message()));
                }
            }
            set_flushing.set(false);
        });
    });

    let record = Callback::new(move |_: ()| {
        let Some(window) = web_sys::window() else {
            return;
        };
        let Ok(geolocation) = window.navigator().geolocation() else {
            set_error.set(Some("Thiết bị không hỗ trợ định vị.".to_string()));
            return;
        };

        let options = web_sys::PositionOptions::new();
        options.set_enable_high_accuracy(true);
        options.set_timeout(10_000);

        let on_ok = Closure::wrap(Box::new(move |position: web_sys::Position| {
            let coords = position.coords();
            let point = json!({
                "lat": coords.latitude(),
                "lng": coords.longitude(),
                "speed": coords.speed().unwrap_or(0.0),
                "heading": coords.heading().unwrap_or(0.0),
                "timestamp": now_iso(),
            });
            let mut queue = read_queue();
            queue.push(point.clone());
            // Giữ tối đa 500 điểm mỗi lần gửi (giới hạn backend).
            if queue.len() > 500 {
                let overflow = queue.len() - 500;
                queue.drain(0..overflow);
            }
            write_queue(&queue);
            set_last.set(Some(point));
            set_pending.set(queue.len());
        }) as Box<dyn FnMut(web_sys::Position)>);

        let on_err = Closure::wrap(Box::new(move |_error: web_sys::PositionError| {
            set_error.set(Some(
                "Không lấy được vị trí. Kiểm tra quyền định vị của trình duyệt.".to_string(),
            ));
        }) as Box<dyn FnMut(web_sys::PositionError)>);

        let _ = geolocation.get_current_position_with_error_callback_and_options(
            on_ok.as_ref().unchecked_ref(),
            Some(on_err.as_ref().unchecked_ref()),
            &options,
        );
        on_ok.forget();
        on_err.forget();
    });

    let recent_point = move || last_sent.get().or_else(|| last.get());

    view! {
        <PageBar
            eyebrow="TÀI XẾ · HÀNH TRÌNH"
            title="Theo dõi hành trình"
            description="Lấy vị trí hiện tại và gửi lên máy chủ theo lô. Mất mạng thì điểm được giữ lại và gửi bù."
        />

        <p class="mt-2">
            <a class="text-[11px] font-medium text-accent underline decoration-accent/30 underline-offset-2" href=Portal::Driver.href("/")>
                "← Trang chủ tài xế"
            </a>
        </p>

        <div class="mt-6 max-w-2xl space-y-3">
            <Panel index="01" label="THU THẬP" title="Ghi và gửi vị trí">
                {move || error.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Danger>
                        <span class="flex-1">{message}</span>
                    </PartialBanner>
                })}
                <div class="flex flex-wrap items-center justify-between gap-2">
                    <Button on_click=Callback::new(move |_| record.run(()))>
                        "Lấy vị trí hiện tại"
                    </Button>
                    <Button
                        variant=ButtonVariant::Secondary
                        disabled=flushing.get()
                        on_click=Callback::new(move |_| flush.run(()))
                    >
                        {move || if flushing.get() { "Đang gửi…" } else { "Gửi điểm đang chờ" }}
                    </Button>
                    <span class="font-mono text-[11px] tabular-nums text-ink-faint">
                        {move || format!("{} điểm chờ gửi", pending.get())}
                    </span>
                </div>
                {move || recent_point().map(|point| {
                    let time = point
                        .get("timestamp")
                        .and_then(Value::as_str)
                        .map(format_datetime)
                        .unwrap_or_else(|| "—".to_string());
                    let lat = point.get("lat").and_then(Value::as_f64).unwrap_or(0.0);
                    let lng = point.get("lng").and_then(Value::as_f64).unwrap_or(0.0);
                    view! {
                        <ContextLine items=vec![
                            ("Lần gửi gần nhất".to_string(), format!("{time} · {lat}, {lng}")),
                        ] />
                    }
                })}
            </Panel>

            <Panel index="02" label="HÀNH TRÌNH" title="Các điểm đã ghi">
                {move || {
                    let queue = read_queue();
                    if queue.is_empty() {
                        return view! {
                            <EmptyState
                                title="Không có điểm nào chờ gửi"
                                description="Ghi vị trí ở trên sẽ xuất hiện ở đây cho tới khi gửi thành công."
                            />
                        }
                        .into_any();
                    }
                    view! { <Timeline items=timeline_items(&queue) /> }
                        .into_any()
                }}
            </Panel>
        </div>
    }
}

// ---------------------------------------------------------------------------
// Hồ sơ tài xế — ĐỌC + LÀM: bản ghi + đăng xuất.
//
// Không có route PATCH /driver-app/profile trong hợp đồng nên không vẽ form
// sửa: nút lưu gọi endpoint chưa tồn tại sẽ là control rỗng. Thông tin đổi
// (hạng bằng, trạng thái) do điều phối cập nhật ở phía backend.
// ---------------------------------------------------------------------------

#[component]
pub fn DriverProfile() -> impl IntoView {
    let (profile, set_profile) = signal(Option::<Value>::None);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);

    let reload = move || {
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Driver, "/driver-app/profile").await {
                Ok(value) => {
                    set_profile.set(Some(value));
                    set_loading.set(false);
                }
                Err(err) => {
                    set_error.set(Some(err.message()));
                    set_loading.set(false);
                }
            }
        });
    };
    reload();
    let retry = Callback::new(move |_| reload());

    let logout = Callback::new(move |_: ()| {
        shared::auth::clear(Portal::Driver);
        if let Some(window) = web_sys::window() {
            let _ = window
                .location()
                .set_href(&shared::auth::Portal::Driver.href("/login"));
        }
    });

    let rows = move || {
        let profile = profile.get().unwrap_or_default();
        let get = |keys: &[&str]| first_text(&profile, keys);
        let expiry = get(&["licenseExpiry"]);
        vec![
            ("Họ tên".to_string(), get(&["fullName", "name"])),
            ("Email".to_string(), get(&["email"])),
            ("Điện thoại".to_string(), get(&["phone"])),
            ("Hạng bằng".to_string(), get(&["licenseClass"])),
            (
                "Hết hạn bằng".to_string(),
                if expiry.is_empty() {
                    "—".to_string()
                } else {
                    format_datetime(&expiry)
                },
            ),
            ("Trạng thái".to_string(), get(&["status"])),
        ]
    };

    view! {
        <PageBar
            eyebrow="TÀI XẾ · HỒ SƠ"
            title="Hồ sơ tài xế"
            description="Thông tin tài khoản và bằng lái do điều phối quản lý."
        />

        {move || {
            if loading.get() {
                return view! {
                    <div class="mt-6 max-w-2xl">
                        <LoadingRows columns=2 rows=5 />
                    </div>
                }
                .into_any();
            }
            if let Some(message) = error.get() {
                return view! {
                    <div class="mt-6 max-w-2xl">
                        <ErrorState message=message on_retry=retry />
                    </div>
                }
                .into_any();
            }
            match profile.get() {
                None => view! {
                    <div class="mt-6 max-w-2xl">
                        <EmptyState
                            title="Chưa có hồ sơ tài xế"
                            description="Hồ sơ được điều phối cập nhật sau khi phân công."
                        />
                    </div>
                }
                .into_any(),
                Some(_) => view! {
                    <div class="mt-6 max-w-2xl space-y-3">
                        <Panel index="01" label="THÔNG TIN" title="Bản ghi">
                            <DefinitionList items=rows() />
                        </Panel>
                        <Panel index="02" label="HÀNH ĐỘNG" title="Tài khoản">
                            <Button variant=ButtonVariant::Secondary on_click=logout>
                                "Đăng xuất"
                            </Button>
                        </Panel>
                    </div>
                }
                .into_any(),
            }
        }}
    }
}

#[cfg(test)]
mod tests {
    use super::sync_counts;
    use serde_json::json;

    #[test]
    fn sync_counts_reads_trips_and_stops() {
        let payload = json!({
            "serverTime": "2026-12-05T09:00:00.000Z",
            "trips": [
                { "tripId": "t-1", "tripCode": "TRP-0001", "status": "DISPATCHED", "stops": [{ "id": "s1" }, { "id": "s2" }] },
                { "tripId": "t-2", "tripCode": "TRP-0002", "status": "IN_PROGRESS", "stops": [{ "id": "s3" }] }
            ]

        });
        assert_eq!(sync_counts(&payload), (2, 3));
        assert_eq!(sync_counts(&json!({ "trips": [] })), (0, 0));
        assert_eq!(sync_counts(&json!({})), (0, 0));
    }
}
