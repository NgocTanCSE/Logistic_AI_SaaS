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

//! Bản đồ đội xe — Leaflet được vendor trong asset tĩnh của portal TMS
//! (`vendor/leaflet/*`), không gọi CDN `unpkg.com`. URL tile lấy từ build
//! time `MAP_TILE_URL` (mặc định OpenStreetMap). Lỗi tải script/CSS hoặc
//! tile được báo lên UI thay vì im lặng.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use shared::api;
use shared::auth::Portal;
use ui::{ErrorState, LoadingRows, PageBar, Panel, PartialBanner, StatusDot, StatusTone};

/// URL tile mặc định khi build không truyền `MAP_TILE_URL`.
pub(crate) const DEFAULT_MAP_TILE_URL: &str = "https://{s}.tile.openstreetmap.org/{z}/{x}/{y}.png";

/// Đọc URL tile cấu hình lúc build; rỗng/khoảng trắng rơi về mặc định OSM.
fn resolve_tile_url(configured: Option<&str>) -> &str {
    match configured {
        Some(value) if !value.trim().is_empty() => value.trim(),
        _ => DEFAULT_MAP_TILE_URL,
    }
}

fn map_tile_url() -> &'static str {
    resolve_tile_url(option_env!("MAP_TILE_URL"))
}

fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| value.as_array())
        .cloned()
        .unwrap_or_default()
}

fn text_of(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn has_gps(vehicle: &Value) -> bool {
    vehicle.get("lat").and_then(Value::as_f64).is_some()
        && vehicle.get("lng").and_then(Value::as_f64).is_some()
}

async fn load() -> Result<Value, String> {
    let fleet = api::get(Portal::Logistics, "/gps/active-fleet")
        .await
        .map_err(|error| error.message())?;
    let geofences = api::get(Portal::Logistics, "/geofences?limit=50")
        .await
        .map_err(|error| error.message())?;

    Ok(json!({
        "vehicles": rows_of(&fleet),
        "geofences": rows_of(&geofences),
    }))
}

/// Đường dẫn asset Leaflet tĩnh, ghép theo tiền tố triển khai của portal.
/// `base` rỗng (chạy ở gốc) vẫn phải ra đường dẫn tuyệt đối.
fn leaflet_asset_paths(base: &str) -> (String, String, String) {
    let prefix = if base.is_empty() {
        "/".to_string()
    } else if base.ends_with('/') {
        base.to_string()
    } else {
        format!("{base}/")
    };
    (
        format!("{prefix}vendor/leaflet/leaflet.css"),
        format!("{prefix}vendor/leaflet/leaflet.js"),
        format!("{prefix}vendor/leaflet/map-init.js"),
    )
}

/// Nạp script khởi tạo bản đồ (hàm thuần JS gọi từ Rust, không dùng eval).
fn ensure_map_init(
    set_ready: WriteSignal<bool>,
    set_script_error: WriteSignal<Option<String>>,
    document: web_sys::Document,
    init_src: String,
) {
    let Some(window) = web_sys::window() else {
        set_script_error.set(Some("Trình duyệt không hỗ trợ bản đồ.".to_string()));
        return;
    };
    if js_sys::Reflect::has(&window, &JsValue::from_str("__smartlogiMountMap"))
        .ok()
        .unwrap_or(false)
    {
        set_ready.set(true);
        return;
    }
    if document.get_element_by_id("map-init-js").is_some() {
        set_script_error.set(Some(
            "Không tải được hàm dựng bản đồ (vendor/leaflet/map-init.js).".to_string(),
        ));
        return;
    }
    let Ok(script) = document.create_element("script") else {
        set_script_error.set(Some("Không tạo được thẻ nạp hàm dựng bản đồ.".to_string()));
        return;
    };
    let _ = script.set_attribute("id", "map-init-js");
    let _ = script.set_attribute("src", &init_src);

    let loaded = Closure::wrap(Box::new(move |_: web_sys::Event| {
        set_ready.set(true);
    }) as Box<dyn FnMut(web_sys::Event)>);
    let failed = Closure::wrap(Box::new(move |_: web_sys::Event| {
        set_script_error.set(Some(
            "Không tải được hàm dựng bản đồ (vendor/leaflet/map-init.js). Kiểm tra lại bản build portal."
                .to_string(),
        ));
    }) as Box<dyn FnMut(web_sys::Event)>);
    let _ = script.add_event_listener_with_callback("load", loaded.as_ref().unchecked_ref());
    let _ = script.add_event_listener_with_callback("error", failed.as_ref().unchecked_ref());
    loaded.forget();
    failed.forget();

    if let Some(head) = document.head() {
        let _ = head.append_child(&script);
    }
}

/// Nạp CSS/JS Leaflet từ asset tĩnh rồi nạp `map-init.js`. Script lỗi →
/// `set_script_error`; tải xong cả hai → `set_ready`. Không dùng CDN ngoài,
/// không chèn/eval script inline.
fn ensure_leaflet(set_ready: WriteSignal<bool>, set_script_error: WriteSignal<Option<String>>) {
    let Some(window) = web_sys::window() else {
        set_script_error.set(Some("Trình duyệt không hỗ trợ bản đồ.".to_string()));
        return;
    };
    let Some(document) = window.document() else {
        set_script_error.set(Some("Không truy cập được tài liệu trang.".to_string()));
        return;
    };
    let has_leaflet = js_sys::Reflect::has(&window, &JsValue::from_str("L"))
        .ok()
        .unwrap_or(false);
    let has_init = js_sys::Reflect::has(&window, &JsValue::from_str("__smartlogiMountMap"))
        .ok()
        .unwrap_or(false);
    if has_leaflet && has_init {
        set_ready.set(true);
        return;
    }

    let (css_href, js_src, init_src) = leaflet_asset_paths(Portal::site_base());

    if has_leaflet {
        ensure_map_init(set_ready, set_script_error, document, init_src);
        return;
    }

    if document.get_element_by_id("leaflet-js").is_some() {
        // Script đã được chèn trước đó nhưng L chưa có: lần nạp trước lỗi.
        set_script_error.set(Some(
            "Không tải được thư viện bản đồ Leaflet (vendor/leaflet/leaflet.js).".to_string(),
        ));
        return;
    }

    if document.get_element_by_id("leaflet-css").is_none() {
        if let Ok(link) = document.create_element("link") {
            let _ = link.set_attribute("id", "leaflet-css");
            let _ = link.set_attribute("rel", "stylesheet");
            let _ = link.set_attribute("href", &css_href);
            let css_error = set_script_error;
            let on_css_error = Closure::wrap(Box::new(move |_: web_sys::Event| {
                css_error.set(Some(
                    "Không tải được giao diện bản đồ Leaflet (vendor/leaflet/leaflet.css)."
                        .to_string(),
                ));
            }) as Box<dyn FnMut(web_sys::Event)>);
            let _ = link
                .add_event_listener_with_callback("error", on_css_error.as_ref().unchecked_ref());
            on_css_error.forget();
            if let Some(head) = document.head() {
                let _ = head.append_child(&link);
            }
        }
    }

    let Ok(script) = document.create_element("script") else {
        set_script_error.set(Some("Không tạo được thẻ nạp Leaflet.".to_string()));
        return;
    };
    let _ = script.set_attribute("id", "leaflet-js");
    let _ = script.set_attribute("src", &js_src);

    let mut document_init = Some(document.clone());
    let mut init_src_for_load = Some(init_src);
    let loaded = Closure::wrap(Box::new(move |_: web_sys::Event| {
        if let (Some(document), Some(init_src)) = (document_init.take(), init_src_for_load.take()) {
            ensure_map_init(set_ready, set_script_error, document, init_src);
        }
    }) as Box<dyn FnMut(web_sys::Event)>);
    let failed = Closure::wrap(Box::new(move |_: web_sys::Event| {
        set_script_error.set(Some(
            "Không tải được thư viện bản đồ Leaflet (vendor/leaflet/leaflet.js). Kiểm tra lại bản build portal."
                .to_string(),
        ));
    }) as Box<dyn FnMut(web_sys::Event)>);
    let _ = script.add_event_listener_with_callback("load", loaded.as_ref().unchecked_ref());
    let _ = script.add_event_listener_with_callback("error", failed.as_ref().unchecked_ref());
    loaded.forget();
    failed.forget();

    if let Some(head) = document.head() {
        let _ = head.append_child(&script);
    }
}

/// Báo lỗi bản đồ về UI qua cầu nối `window.__slMapError` (nếu đã đăng ký).
fn report_map_error(message: &str) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Ok(callback) = js_sys::Reflect::get(&window, &JsValue::from_str("__slMapError")) else {
        return;
    };
    if let Ok(function) = callback.dyn_into::<js_sys::Function>() {
        let _ = function.call1(&JsValue::UNDEFINED, &JsValue::from_str(message));
    }
}

/// Gọi hàm JS tĩnh `window.__smartlogiMountMap(payloadJson, tileUrl)` đã nạp
/// từ `vendor/leaflet/map-init.js` — không dùng `eval`/script inline nên hợp
/// lệ CSP `script-src 'self' 'wasm-unsafe-eval'`.
fn mount(payload_json: &str, tile_url: &str) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Ok(function) = js_sys::Reflect::get(&window, &JsValue::from_str("__smartlogiMountMap"))
    else {
        report_map_error("Không tải được hàm dựng bản đồ (vendor/leaflet/map-init.js).");
        return;
    };
    let Ok(function) = function.dyn_into::<js_sys::Function>() else {
        report_map_error("Không tải được hàm dựng bản đồ (vendor/leaflet/map-init.js).");
        return;
    };
    let _ = function.call2(
        &JsValue::UNDEFINED,
        &JsValue::from_str(payload_json),
        &JsValue::from_str(tile_url),
    );
}

#[component]
pub fn MapPage() -> impl IntoView {
    let (payload, set_payload) = signal(None::<Value>);
    let (error, set_error) = signal(None::<String>);
    let (loading, set_loading) = signal(true);
    let (reload, set_reload) = signal(0_u32);
    let (script_ready, set_script_ready) = signal(false);
    let (script_error, set_script_error) = signal(None::<String>);
    let (map_error, set_map_error) = signal(None::<String>);

    // Cầu nối JS → Rust để lỗi tile/dựng bản đồ hiện thành thông báo UI.
    Effect::new(move |_| {
        let Some(window) = web_sys::window() else {
            return;
        };
        let on_map_error = Closure::wrap(Box::new(move |message: String| {
            set_map_error.set(Some(message));
        }) as Box<dyn FnMut(String)>);
        let _ = js_sys::Reflect::set(
            &window,
            &JsValue::from_str("__slMapError"),
            on_map_error.as_ref(),
        );
        on_map_error.forget();
        on_cleanup(move || {
            if let Some(window) = web_sys::window() {
                let _ =
                    js_sys::Reflect::delete_property(&window, &JsValue::from_str("__slMapError"));
            }
        });
    });

    Effect::new(move |_| {
        ensure_leaflet(set_script_ready, set_script_error);
    });

    Effect::new(move |_| {
        let _ = reload.get();
        set_loading.set(true);
        set_error.set(None);
        set_map_error.set(None);
        spawn_local(async move {
            match load().await {
                Ok(value) => {
                    set_payload.set(Some(value));
                    set_error.set(None);
                }
                Err(message) => {
                    set_error.set(Some(message));
                    set_payload.set(None);
                }
            }
            set_loading.set(false);
        });
    });

    // Chỉ dựng bản đồ khi Leaflet đã tải xong và dữ liệu đã về.
    Effect::new(move |_| {
        if script_ready.get() {
            if let Some(value) = payload.get() {
                if let Ok(payload_json) = serde_json::to_string(&value) {
                    set_map_error.set(None);
                    // Effect có thể chạy cùng tick với lúc nhánh payload render
                    // `#fleet-map`; đợi frame kế tiếp để phần tử đã có trong DOM.
                    let payload_json = payload_json.clone();
                    let tile_url = map_tile_url().to_string();
                    request_animation_frame(move || mount(&payload_json, &tile_url));
                }
            }
        }
    });

    view! {
        <PageBar
            eyebrow="ĐIỀU PHỐI · BẢN ĐỒ"
            title="Bản đồ đội xe"
            description="Vị trí xe đang chạy và vùng geofence."
        />

        {move || {
            if loading.get() {
                return view! { <LoadingRows columns=2 rows=4 /> }.into_any();
            }
            if let Some(message) = error.get() {
                let retry = Callback::new(move |_: ()| set_reload.update(|value| *value += 1));
                return view! { <ErrorState message=message on_retry=retry /> }.into_any();
            }
            let Some(value) = payload.get() else {
                return view! {
                    <PartialBanner tone=StatusTone::Info>
                        "Chưa tải được bản đồ đội xe."
                    </PartialBanner>
                }
                .into_any();
            };

            let vehicles: Vec<Value> = value
                .get("vehicles")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();

            view! {
                <div class="space-y-4">
                    {move || script_error.get().map(|message| view! {
                        <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                    })}
                    {move || map_error.get().map(|message| view! {
                        <PartialBanner tone=StatusTone::Warning>{message}</PartialBanner>
                    })}
                    <div class="grid gap-4 lg:grid-cols-[2fr_1fr]">
                        <div
                            id="fleet-map"
                            class="h-[520px] w-full border border-line"
                            style="background:#ecefec"
                        ></div>

                        <Panel title="Xe đang chạy" label="ĐỘI XE">
                            {if vehicles.is_empty() {
                                view! {
                                    <p class="py-3 text-[12px] text-ink-soft">
                                        "Không có xe nào đang chạy."
                                    </p>
                                }
                                .into_any()
                            } else {
                                view! {
                                    <ul class="divide-y divide-line border-y border-line">
                                        {vehicles.iter().map(|vehicle| {
                                            let gps = has_gps(vehicle);
                                            view! {
                                                <li class="space-y-1.5 py-2.5">
                                                    <div class="flex items-center justify-between gap-3">
                                                        <span class="flex items-center gap-2">
                                                            <StatusDot
                                                                tone=if gps {
                                                                    StatusTone::Success
                                                                } else {
                                                                    StatusTone::Neutral
                                                                }
                                                            />
                                                            <span class="font-mono text-[12px] text-ink">
                                                                {text_of(vehicle, "plateNumber")}
                                                            </span>
                                                        </span>
                                                        {if gps {
                                                            view! {
                                                                <span class="text-[11px] text-ink-faint">
                                                                    "Có GPS"
                                                                </span>
                                                            }
                                                            .into_any()
                                                        } else {
                                                            view! {
                                                                <span class="text-[11px] text-ink-faint">
                                                                    "Chưa có GPS"
                                                                </span>
                                                            }
                                                            .into_any()
                                                        }}
                                                    </div>
                                                    <div class="flex items-center justify-between gap-3">
                                                        <span class="text-[11px] text-ink-soft">
                                                            {text_of(vehicle, "driver")}
                                                        </span>
                                                        <span class="font-mono text-[11px] text-ink-faint">
                                                            {text_of(vehicle, "tripCode")}
                                                        </span>
                                                    </div>
                                                </li>
                                            }
                                        }).collect_view()}
                                    </ul>
                                }
                                .into_any()
                            }}
                        </Panel>
                    </div>
                </div>
            }
            .into_any()
        }}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaflet_assets_are_local_and_follow_site_base() {
        let (css, js, init) = leaflet_asset_paths("");
        assert_eq!(css, "/vendor/leaflet/leaflet.css");
        assert_eq!(js, "/vendor/leaflet/leaflet.js");
        assert_eq!(init, "/vendor/leaflet/map-init.js");
        let (css, js, init) = leaflet_asset_paths("/logistics/");
        assert_eq!(css, "/logistics/vendor/leaflet/leaflet.css");
        assert_eq!(js, "/logistics/vendor/leaflet/leaflet.js");
        assert_eq!(init, "/logistics/vendor/leaflet/map-init.js");
        assert!(!css.contains("unpkg") && !js.contains("unpkg") && !init.contains("unpkg"));
    }

    #[test]
    fn tile_url_is_configurable_with_osm_default() {
        assert_eq!(resolve_tile_url(None), DEFAULT_MAP_TILE_URL);
        assert_eq!(resolve_tile_url(Some("")), DEFAULT_MAP_TILE_URL);
        assert_eq!(resolve_tile_url(Some("   ")), DEFAULT_MAP_TILE_URL);
        assert_eq!(
            resolve_tile_url(Some(" https://tiles.example.vn/{z}/{x}/{y}.png ")),
            "https://tiles.example.vn/{z}/{x}/{y}.png"
        );
        assert_eq!(
            resolve_tile_url(Some("https://{s}.tile.openstreetmap.org/{z}/{x}/{y}.png")),
            DEFAULT_MAP_TILE_URL
        );
        assert!(DEFAULT_MAP_TILE_URL.contains("tile.openstreetmap.org"));
        assert!(DEFAULT_MAP_TILE_URL.contains("{z}/{x}/{y}"));
    }

    #[test]
    fn map_init_asset_is_static_local_and_never_evals() {
        let script = include_str!("../../assets/leaflet/map-init.js");
        assert!(script.contains("__smartlogiMountMap"));
        assert!(script.contains("fleet-map"));
        assert!(script.contains("__slMapError"));
        assert!(script.contains("tileerror"));
        assert!(script.contains("L.tileLayer"));
        assert!(script.contains("tile.openstreetmap.org"));
        assert!(script.contains("VN_BOUNDS"));
        assert!(script.contains("maxBounds: VN_BOUNDS"));
        assert!(script.contains("maxBoundsViscosity: 1.0"));
        assert!(script.contains("getBoundsZoom(VN_BOUNDS, true)"));
        assert!(script.contains("JSON.parse"));
        assert!(!script.contains("eval("));
        assert!(!script.contains("new Function"));
        assert!(!script.contains("unpkg"));
        assert!(!script.contains("unpkg.com"));
    }
}
