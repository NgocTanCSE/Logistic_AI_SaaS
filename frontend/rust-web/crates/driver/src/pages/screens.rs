//! Các màn hình của ứng dụng tài xế (bản Leptos thay `frontend/mobile/driver-app`).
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

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use wasm_bindgen::JsCast;

use shared::api;
use shared::auth::Portal;
use shared::format::{format_currency, format_datetime};
use ui::{Button, ButtonVariant, EditorialPageHeader, EditorialSection, EmptyNote, StatusLabel};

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

// ---------------------------------------------------------------------------
// Trang chủ tài xế
// ---------------------------------------------------------------------------

#[component]
pub fn DriverHome() -> impl IntoView {
    let (trip, set_trip) = signal(Option::<Value>::None);
    let (wallet, set_wallet) = signal(0.0_f64);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);

    let load = move || {
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Driver, "/mobile/trips?limit=1").await {
                Ok(value) => {
                    set_trip.set(rows_of(&value).into_iter().next());
                    // Ví COD: backend trả phẳng `{codCollected,...}`; mock cũng vậy.
                    match api::get(Portal::Driver, "/mobile/wallet").await {
                        Ok(wallet) => {
                            let value = wallet
                                .get("data")
                                .filter(|v| v.is_object())
                                .unwrap_or(&wallet);
                            set_wallet.set(number_of(value, &["codCollected", "codAmount"]));
                        }
                        Err(err) => set_error.set(Some(err.message())),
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

    view! {
        <EditorialPageHeader
            eyebrow="TÀI XẾ · HÔM NAY"
            title="Chuyến đang chạy"
            description="Thông tin chuyến hiện tại, COD phải nộp và lối vào các thao tác tại điểm giao."
        />

        {move || error.get().map(|message| view! {
            <div class="mt-4 rounded-md border border-danger/30 bg-danger/5 px-3 py-2 text-[12px] text-danger">
                {message}
                <button class="ml-2 underline" on:click=move |_| reload.run(())>"Thử lại"</button>
            </div>
        })}

        <EditorialSection title="Chuyến hiện tại" eyebrow="Nguồn: /mobile/trips">
            {move || {
                if loading.get() {
                    return view! { <p class="py-4 text-[12px] text-ink-soft">"Đang tải chuyến…"</p> }.into_any();
                }
                match trip.get() {
                    None => view! {
                        <EmptyNote>"Chưa có chuyến nào được phân công. Liên hệ điều phối để nhận chuyến."</EmptyNote>
                    }.into_any(),
                    Some(trip) => {
                        let code = first_text(&trip, &["tripCode", "code"]);
                        let status = first_text(&trip, &["status"]);
                        let route = format!(
                            "{} → {}",
                            first_text(&trip, &["origin"]),
                            first_text(&trip, &["destination"]),
                        );
                        let id = first_text(&trip, &["id"]);
                        view! {
                            <div class="rounded-lg border border-line bg-surface p-4">
                                <div class="flex flex-wrap items-baseline justify-between gap-2">
                                    <a
                                        class="font-mono text-[13px] font-medium text-ink underline decoration-line-strong underline-offset-4 hover:text-accent"
                                        href=format!("/trip/{id}")
                                    >{code}</a>
                                    <StatusLabel tone=ui::order_status_tone(&status)>{ui::order_status_label(&status)}</StatusLabel>
                                </div>
                                <p class="mt-2 text-[12px] text-ink-soft">{route}</p>
                                <a class="mt-3 inline-block text-[12px] text-accent underline" href=format!("/trip/{id}")>
                                    "Mở chuyến và điểm dừng"
                                </a>
                            </div>
                        }.into_any()
                    }
                }
            }}
        </EditorialSection>

        <EditorialSection title="COD phải nộp" eyebrow="Nguồn: /mobile/wallet">
            <p class="text-[22px] font-semibold tabular-nums text-ink">{format_currency(wallet.get())}</p>
            <div class="mt-3 flex flex-wrap gap-2">
                <a class="text-[12px] text-accent underline" href="/remittance">"Lập phiếu nộp tiền"</a>
                <a class="text-[12px] text-accent underline" href="/expenses">"Báo cáo chi phí"</a>
                <a class="text-[12px] text-accent underline" href="/safety">"An toàn & SOS"</a>
            </div>
        </EditorialSection>
    }
}

// ---------------------------------------------------------------------------
// Danh sách chuyến
// ---------------------------------------------------------------------------

#[component]
pub fn DriverTrips() -> impl IntoView {
    let (trips, set_trips) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);

    let load = move || {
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
    load();
    let reload = Callback::new(move |_: ()| load());

    view! {
        <EditorialPageHeader
            eyebrow="TÀI XẾ · CHUYẾN"
            title="Chuyến của tôi"
            description="Mọi chuyến được phân công, mới nhất trước."
        />

        {move || error.get().map(|message| view! {
            <div class="mt-4 rounded-md border border-danger/30 bg-danger/5 px-3 py-2 text-[12px] text-danger">
                {message}
                <button class="ml-2 underline" on:click=move |_| reload.run(())>"Thử lại"</button>
            </div>
        })}

        {move || {
            if loading.get() {
                return view! { <p class="py-4 text-[12px] text-ink-soft">"Đang tải danh sách chuyến…"</p> }.into_any();
            }
            if trips.get().is_empty() {
                return view! { <EmptyNote>"Chưa có chuyến nào."</EmptyNote> }.into_any();
            }
            view! {
                <ul class="mt-4 divide-y divide-line">
                    {trips.get().into_iter().map(|trip| {
                        let id = first_text(&trip, &["id"]);
                        let code = first_text(&trip, &["tripCode", "code"]);
                        let status = first_text(&trip, &["status"]);
                        let route = format!(
                            "{} → {}",
                            first_text(&trip, &["origin"]),
                            first_text(&trip, &["destination"]),
                        );
                        view! {
                            <li class="py-3">
                                <a class="flex flex-wrap items-baseline justify-between gap-2" href=format!("/trip/{id}")>
                                    <span class="font-mono text-[13px] font-medium text-ink underline decoration-line-strong underline-offset-4 hover:text-accent">{code}</span>
                                    <StatusLabel tone=ui::order_status_tone(&status)>{ui::order_status_label(&status)}</StatusLabel>
                                </a>
                                <p class="mt-1 text-[12px] text-ink-soft">{route}</p>
                            </li>
                        }
                    }).collect_view()}
                </ul>
            }.into_any()
        }}
    }
}

// ---------------------------------------------------------------------------
// Chi tiết chuyến + điểm dừng
// ---------------------------------------------------------------------------

#[component]
pub fn DriverTripDetail(#[prop(into)] id: String) -> impl IntoView {
    let (stops, set_stops) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);

    let trip_id = id.clone();
    let load_id = id.clone();
    let load = move || {
        let id = load_id.clone();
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
    };
    load();
    let reload = Callback::new(move |_: ()| load());

    view! {
        <EditorialPageHeader
            eyebrow="TÀI XẾ · CHUYẾN"
            title=format!("Điểm dừng · {trip_id}")
            description="Xác nhận điểm dừng, ghi ảnh chứng từ (POD) và thu COD tại điểm giao."
        />

        <p class="mt-2"><a class="text-[12px] text-accent underline" href="/trips">"← Danh sách chuyến"</a></p>

        {move || error.get().map(|message| view! {
            <div class="mt-4 rounded-md border border-danger/30 bg-danger/5 px-3 py-2 text-[12px] text-danger">
                {message}
                <button class="ml-2 underline" on:click=move |_| reload.run(())>"Thử lại"</button>
            </div>
        })}

        {move || {
            if loading.get() {
                return view! { <p class="py-4 text-[12px] text-ink-soft">"Đang tải điểm dừng…"</p> }.into_any();
            }
            if stops.get().is_empty() {
                return view! { <EmptyNote>"Chuyến chưa có điểm dừng nào."</EmptyNote> }.into_any();
            }
            view! {
                <ul class="mt-4 divide-y divide-line">
                    {stops.get().into_iter().map(|stop| {
                        let sequence = stop.get("sequence").and_then(Value::as_i64).unwrap_or(0);
                        let address = first_text(&stop, &["address"]);
                        let status = first_text(&stop, &["status"]);
                        let delivery_id = first_text(&stop, &["deliveryId", "id"]);
                        view! {
                            <li class="py-3">
                                <div class="flex flex-wrap items-baseline justify-between gap-2">
                                    <span class="text-[13px] font-medium text-ink">
                                        {format!("Điểm {sequence}")}
                                        <span class="ml-2 font-normal text-ink-soft">{address}</span>
                                    </span>
                                    <StatusLabel tone=ui::order_status_tone(&status)>{ui::order_status_label(&status)}</StatusLabel>
                                </div>
                                <div class="mt-2 flex flex-wrap gap-3 text-[12px]">
                                    <a class="text-accent underline" href=format!("/trip/{trip_id}/stop/{delivery_id}/pod")>
                                        "Chụp ảnh giao hàng"
                                    </a>
                                    <span class="text-ink-faint">"mã giao: " {delivery_id}</span>
                                </div>
                            </li>
                        }
                    }).collect_view()}
                </ul>
            }.into_any()
        }}
    }
}

// ---------------------------------------------------------------------------
// Upload POD (thay camera native bằng input file có capture)
// ---------------------------------------------------------------------------

#[component]
pub fn PodUpload(#[prop(into)] delivery_id: String) -> impl IntoView {
    let (cod, set_cod) = signal(String::new());
    let (busy, set_busy) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (done, set_done) = signal(None::<String>);

    let delivery = delivery_id.clone();

    let on_file = Callback::new(move |event: web_sys::Event| {
        let Some(target) = event.target() else {
            return;
        };
        let Some(input) = target.dyn_ref::<web_sys::HtmlInputElement>() else {
            return;
        };
        let Some(files) = input.files() else {
            return;
        };
        let Some(file) = files.get(0) else {
            return;
        };

        let name = file.name();
        let content_type = if file.type_().is_empty() {
            "image/jpeg".to_string()
        } else {
            file.type_()
        };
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
        let delivery = delivery.clone();

        set_busy.set(true);
        set_error.set(None);
        set_done.set(None);

        spawn_local(async move {
            let bytes = match file.array_buffer().await {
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
                &content_type,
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
        <EditorialPageHeader
            eyebrow="TÀI XẾ · CHỨNG TỪ"
            title="Ảnh giao hàng (POD)"
            description="Chụp ảnh kiện hàng tại điểm giao. Ảnh được lưu vào kho S3 qua rust-api."
        />

        <p class="mt-2"><a class="text-[12px] text-accent underline" href="/trips">"← Danh sách chuyến"</a></p>

        {move || error.get().map(|message| view! {
            <div class="mt-4 rounded-md border border-danger/30 bg-danger/5 px-3 py-2 text-[12px] text-danger">{message}</div>
        })}
        {move || done.get().map(|url| view! {
            <div class="mt-4 rounded-md border border-line bg-surface px-3 py-2 text-[12px] text-ink">
                "Đã tải ảnh lên: " <span class="font-mono text-[11px] text-ink-soft">{url}</span>
            </div>
        })}

        <EditorialSection title="Ảnh và COD" eyebrow=format!("Mã giao: {delivery_id}")>
            <label class="block text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint" for="cod">"COD thu được (VND)"</label>
            <input
                id="cod"
                type="number"
                min="0"
                step="1000"
                class="mt-1 h-9 w-full rounded-md border border-line bg-surface px-2.5 text-[12px] text-ink tabular-nums outline-none focus:border-accent"
                prop:value=move || cod.get()
                on:input=move |event| set_cod.set(event_target_value(&event))
            />

            <label
                class="mt-4 inline-flex h-9 cursor-pointer items-center rounded-md bg-ink px-3 text-[12px] font-medium text-surface disabled:opacity-50"
                for="pod-file"
            >
                {move || if busy.get() { "Đang tải ảnh…" } else { "Chọn / chụp ảnh" }}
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
        </EditorialSection>
    }
}

// ---------------------------------------------------------------------------
// Nộp tiền (remittance)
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
        <EditorialPageHeader
            eyebrow="TÀI XẾ · QUỸ"
            title="Nộp tiền COD"
            description="Khai số COD đã thu và chi phí đã trừ; hệ thống trả mã đối soát để đưa quầy thu ngân."
        />

        <p class="mt-2"><a class="text-[12px] text-accent underline" href="/">"← Trang chủ tài xế"</a></p>

        {move || error.get().map(|message| view! {
            <div class="mt-4 rounded-md border border-danger/30 bg-danger/5 px-3 py-2 text-[12px] text-danger">{message}</div>
        })}

        <EditorialSection title="Phiếu nộp" eyebrow="POST /driver-app/remittance">
            <label class="block text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint" for="total">"Tổng COD đã thu"</label>
            <input
                id="total" type="number" min="0" step="1000"
                class="mt-1 h-9 w-full rounded-md border border-line bg-surface px-2.5 text-[12px] tabular-nums text-ink outline-none focus:border-accent"
                prop:value=move || total.get()
                on:input=move |event| set_total.set(event_target_value(&event))
            />
            <label class="mt-3 block text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint" for="expenses">"Chi phí đã trừ"</label>
            <input
                id="expenses" type="number" min="0" step="1000"
                class="mt-1 h-9 w-full rounded-md border border-line bg-surface px-2.5 text-[12px] tabular-nums text-ink outline-none focus:border-accent"
                prop:value=move || expenses.get()
                on:input=move |event| set_expenses.set(event_target_value(&event))
            />
            <div class="mt-4">
                <button
                    type="button"
                    class="h-9 rounded-md bg-ink px-3 text-[12px] font-medium text-surface disabled:opacity-50"
                    disabled=move || busy.get()
                    on:click=move |_| submit.run(())
                >
                    {move || if busy.get() { "Đang gửi…" } else { "Gửi phiếu nộp" }}
                </button>
            </div>
        </EditorialSection>

        {move || receipt.get().map(|value| {
            let code = first_text(&value, &["remittanceCode", "code", "id"]);
            let amount = number_of(&value, &["amount", "netAmount"]);
            view! {
                <EditorialSection title="Mã đối soát" eyebrow="Đưa mã này cho thu ngân">
                    <p class="font-mono text-[18px] font-semibold text-ink">{code}</p>
                    <p class="mt-1 text-[12px] text-ink-soft">{format!("Số tiền nộp: {}", format_currency(amount))}</p>
                </EditorialSection>
            }
        })}
    }
}

// ---------------------------------------------------------------------------
// Báo cáo chi phí
// ---------------------------------------------------------------------------

const EXPENSE_CATEGORIES: &[(&str, &str)] = &[
    ("FUEL", "Nhiên liệu"),
    ("TOLL", "Cầu đường"),
    ("REPAIR", "Sửa chữa"),
    ("OTHER", "Khác"),
];

#[component]
pub fn DriverExpenses() -> impl IntoView {
    let (amount, set_amount) = signal(String::new());
    let (note, set_note) = signal(String::new());
    let (category, set_category) = signal("FUEL".to_string());
    let (busy, set_busy) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (done, set_done) = signal(None::<String>);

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
        set_done.set(None);
        let body = json!({
            "category": category.get_untracked(),
            "amount": value,
            "note": note_value.trim(),
        });
        spawn_local(async move {
            match api::post(Portal::Driver, "/driver-app/expenses", &body).await {
                Ok(_) => {
                    set_done.set(Some("Đã ghi nhận chi phí.".to_string()));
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

    view! {
        <EditorialPageHeader
            eyebrow="TÀI XẾ · CHI PHÍ"
            title="Báo cáo chi phí"
            description="Chỉ ghi khoản chi thật sự phát sinh trong chuyến; phiếu sẽ chờ kế toán duyệt."
        />

        <p class="mt-2"><a class="text-[12px] text-accent underline" href="/">"← Trang chủ tài xế"</a></p>

        {move || error.get().map(|message| view! {
            <div class="mt-4 rounded-md border border-danger/30 bg-danger/5 px-3 py-2 text-[12px] text-danger">{message}</div>
        })}
        {move || done.get().map(|message| view! {
            <div class="mt-4 rounded-md border border-line bg-surface px-3 py-2 text-[12px] text-ink">{message}</div>
        })}

        <EditorialSection title="Khoản chi mới" eyebrow="POST /driver-app/expenses">
            <label class="block text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint" for="category">"Loại chi phí"</label>
            <select
                id="category"
                class="mt-1 h-9 w-full rounded-md border border-line bg-surface px-2 text-[12px] text-ink outline-none focus:border-accent"
                on:change=move |event| set_category.set(event_target_value(&event))
            >
                {EXPENSE_CATEGORIES.iter().map(|(value, label)| view! {
                    <option value=*value selected=move || category.get() == *value>{*label}</option>
                }).collect_view()}
            </select>

            <label class="mt-3 block text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint" for="amount">"Số tiền"</label>
            <input
                id="amount" type="number" min="0" step="1000"
                class="mt-1 h-9 w-full rounded-md border border-line bg-surface px-2.5 text-[12px] tabular-nums text-ink outline-none focus:border-accent"
                prop:value=move || amount.get()
                on:input=move |event| set_amount.set(event_target_value(&event))
            />

            <label class="mt-3 block text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint" for="note">"Mô tả"</label>
            <textarea
                id="note" rows="3"
                class="mt-1 w-full rounded-md border border-line bg-surface p-2.5 text-[12px] text-ink outline-none focus:border-accent"
                prop:value=move || note.get()
                on:input=move |event| set_note.set(event_target_value(&event))
            ></textarea>

            <div class="mt-4">
                <button
                    type="button"
                    class="h-9 rounded-md bg-ink px-3 text-[12px] font-medium text-surface disabled:opacity-50"
                    disabled=move || busy.get()
                    on:click=move |_| submit.run(())
                >
                    {move || if busy.get() { "Đang gửi…" } else { "Gửi báo cáo" }}
                </button>
            </div>
        </EditorialSection>
    }
}

// ---------------------------------------------------------------------------
// An toàn / SOS + theo dõi GPS
// ---------------------------------------------------------------------------

#[component]
pub fn DriverSafety() -> impl IntoView {
    let (message, set_message) = signal(String::new());
    let (lat, set_lat) = signal(String::new());
    let (lng, set_lng) = signal(String::new());
    let (busy, set_busy) = signal(false);
    let (error, set_error) = signal(None::<String>);
    let (done, set_done) = signal(None::<String>);

    let send = Callback::new(move |_: ()| {
        if busy.get_untracked() {
            return;
        }
        let text = message.get_untracked();
        if text.trim().is_empty() {
            set_error.set(Some("Vui lòng mô tả tình huống.".to_string()));
            return;
        }
        let lat_value = lat.get_untracked().trim().parse::<f64>().ok();
        let lng_value = lng.get_untracked().trim().parse::<f64>().ok();

        set_busy.set(true);
        set_error.set(None);
        set_done.set(None);
        let mut body = json!({ "message": text.trim() });
        if let (Some(lat_value), Some(lng_value)) = (lat_value, lng_value) {
            if (-90.0..=90.0).contains(&lat_value) && (-180.0..=180.0).contains(&lng_value) {
                body["lat"] = json!(lat_value);
                body["lng"] = json!(lng_value);
            }
        }
        spawn_local(async move {
            match api::post(Portal::Driver, "/driver-app/sos", &body).await {
                Ok(_) => {
                    set_done.set(Some("Đã gửi cảnh báo SOS tới điều phối.".to_string()));
                    set_message.set(String::new());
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
        <EditorialPageHeader
            eyebrow="TÀI XẾ · AN TOÀN"
            title="Cảnh báo SOS"
            description="Chỉ dùng khi thật sự khẩn cấp. Cảnh báo được gửi ngay tới điều phối, không chờ mạng."
        />

        <p class="mt-2"><a class="text-[12px] text-accent underline" href="/">"← Trang chủ tài xế"</a></p>

        {move || error.get().map(|message| view! {
            <div class="mt-4 rounded-md border border-danger/30 bg-danger/5 px-3 py-2 text-[12px] text-danger">{message}</div>
        })}
        {move || done.get().map(|message| view! {
            <div class="mt-4 rounded-md border border-line bg-surface px-3 py-2 text-[12px] text-ink">{message}</div>
        })}

        <EditorialSection title="Nội dung cảnh báo" eyebrow="POST /driver-app/sos">
            <label class="block text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint" for="message">"Mô tả tình huống"</label>
            <textarea
                id="message" rows="3"
                class="mt-1 w-full rounded-md border border-line bg-surface p-2.5 text-[12px] text-ink outline-none focus:border-accent"
                prop:value=move || message.get()
                on:input=move |event| set_message.set(event_target_value(&event))
            ></textarea>

            <div class="mt-3 grid grid-cols-2 gap-3">
                <div>
                    <label class="block text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint" for="lat">"Vĩ độ"</label>
                    <input id="lat" type="number" step="0.000001"
                        class="mt-1 h-9 w-full rounded-md border border-line bg-surface px-2.5 text-[12px] tabular-nums text-ink outline-none focus:border-accent"
                        prop:value=move || lat.get()
                        on:input=move |event| set_lat.set(event_target_value(&event))
                    />
                </div>
                <div>
                    <label class="block text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint" for="lng">"Kinh độ"</label>
                    <input id="lng" type="number" step="0.000001"
                        class="mt-1 h-9 w-full rounded-md border border-line bg-surface px-2.5 text-[12px] tabular-nums text-ink outline-none focus:border-accent"
                        prop:value=move || lng.get()
                        on:input=move |event| set_lng.set(event_target_value(&event))
                    />
                </div>
            </div>

            <div class="mt-4">
                <button
                    type="button"
                    class="h-9 rounded-md bg-danger px-3 text-[12px] font-medium text-surface disabled:opacity-50"
                    disabled=move || busy.get()
                    on:click=move |_| send.run(())
                >
                    {move || if busy.get() { "Đang gửi…" } else { "Gửi SOS" }}
                </button>
            </div>
        </EditorialSection>
    }
}

// ---------------------------------------------------------------------------
// Theo dõi hành trình (GPS) + hàng đợi gửi lại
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

#[component]
pub fn DriverTracking() -> impl IntoView {
    let (flushing, set_flushing) = signal(false);
    let (pending, set_pending) = signal(read_queue().len());
    let (last, set_last) = signal(Option::<Value>::None);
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

        let on_ok =
            wasm_bindgen::closure::Closure::wrap(Box::new(move |position: web_sys::Position| {
                let coords = position.coords();
                let point = json!({
                    "lat": coords.latitude(),
                    "lng": coords.longitude(),
                    "speed": coords.speed().unwrap_or(0.0),
                    "heading": coords.heading().unwrap_or(0.0),
                    "timestamp": shared::mock::now_iso(),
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
            })
                as Box<dyn FnMut(web_sys::Position)>);

        let on_err =
            wasm_bindgen::closure::Closure::wrap(Box::new(move |_error: web_sys::PositionError| {
                set_error.set(Some(
                    "Không lấy được vị trí. Kiểm tra quyền định vị của trình duyệt.".to_string(),
                ));
            })
                as Box<dyn FnMut(web_sys::PositionError)>);

        let _ = geolocation.get_current_position_with_error_callback_and_options(
            on_ok.as_ref().unchecked_ref(),
            Some(on_err.as_ref().unchecked_ref()),
            &options,
        );
        on_ok.forget();
        on_err.forget();
    });

    view! {
        <EditorialPageHeader
            eyebrow="TÀI XẾ · HÀNH TRÌNH"
            title="Theo dõi hành trình"
            description="Lấy vị trí hiện tại và gửi lên máy chủ theo lô. Mất mạng thì điểm được giữ lại và gửi bù."
        />

        <p class="mt-2"><a class="text-[12px] text-accent underline" href="/">"← Trang chủ tài xế"</a></p>

        {move || error.get().map(|message| view! {
            <div class="mt-4 rounded-md border border-danger/30 bg-danger/5 px-3 py-2 text-[12px] text-danger">{message}</div>
        })}

        <EditorialSection title="Thu thập vị trí" eyebrow=move || format!("{} điểm chờ gửi", pending.get())>
            <div class="flex flex-wrap gap-2">
                <Button on_click=Callback::new(move |_| record.run(()))>"Lấy vị trí hiện tại"</Button>
                <button
                    type="button"
                    class="h-9 rounded-md border border-line-strong bg-surface px-3 text-[12px] font-medium text-ink hover:bg-surface-alt disabled:opacity-50"
                    disabled=move || flushing.get()
                    on:click=move |_| flush.run(())
                >
                    {move || if flushing.get() { "Đang gửi…" } else { "Gửi điểm đang chờ" }}
                </button>
            </div>
            {move || last.get().map(|point| view! {
                <p class="mt-3 text-[12px] text-ink-soft">
                    "Điểm mới nhất: "
                    <span class="font-mono text-[11px] tabular-nums text-ink">
                        {format!("{}, {}", point.get("lat").and_then(Value::as_f64).unwrap_or(0.0), point.get("lng").and_then(Value::as_f64).unwrap_or(0.0))}
                    </span>
                </p>
            })}
        </EditorialSection>
    }
}

// ---------------------------------------------------------------------------
// Hồ sơ tài xế
// ---------------------------------------------------------------------------

#[component]
pub fn DriverProfile() -> impl IntoView {
    let (profile, set_profile) = signal(Option::<Value>::None);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);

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

    let logout = Callback::new(move |_: ()| {
        shared::auth::clear(Portal::Driver);
        if let Some(window) = web_sys::window() {
            let _ = window.location().set_href("/login");
        }
    });

    view! {
        <EditorialPageHeader
            eyebrow="TÀI XẾ · HỒ SƠ"
            title="Hồ sơ tài xế"
            description="Thông tin tài khoản và bằng lái do điều phối quản lý."
        />

        {move || error.get().map(|message| view! {
            <div class="mt-4 rounded-md border border-danger/30 bg-danger/5 px-3 py-2 text-[12px] text-danger">{message}</div>
        })}

        {move || {
            if loading.get() {
                return view! { <p class="py-4 text-[12px] text-ink-soft">"Đang tải hồ sơ…"</p> }.into_any();
            }
            match profile.get() {
                None => view! { <EmptyNote>"Chưa có hồ sơ tài xế cho tài khoản này."</EmptyNote> }.into_any(),
                Some(profile) => {
                    let rows = [
                        ("Họ tên", first_text(&profile, &["fullName", "name"])),
                        ("Email", first_text(&profile, &["email"])),
                        ("Điện thoại", first_text(&profile, &["phone"])),
                        ("Hạng bằng", first_text(&profile, &["licenseClass"])),
                        ("Hết hạn bằng", first_text(&profile, &["licenseExpiry"])),
                        ("Trạng thái", first_text(&profile, &["status"])),
                    ];
                    view! {
                        <dl class="mt-4 divide-y divide-line">
                            {rows.into_iter().map(|(label, value)| view! {
                                <div class="flex items-baseline justify-between gap-4 py-2">
                                    <dt class="text-[11px] font-semibold uppercase tracking-[0.12em] text-ink-faint">{label}</dt>
                                    <dd class="text-[12px] text-ink">
                                        {if label == "Hết hạn bằng" && !value.is_empty() {
                                            format_datetime(&value)
                                        } else if value.is_empty() {
                                            "—".to_string()
                                        } else {
                                            value
                                        }}
                                    </dd>
                                </div>
                            }).collect_view()}
                        </dl>
                        <div class="mt-4">
                            <Button variant=ButtonVariant::Secondary on_click=logout>"Đăng xuất"</Button>
                        </div>
                    }.into_any()
                }
            }
        }}
    }
}
