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

//! Cấu hình tenant — chế độ ĐỌC + LÀM.
//!
//! `GET /tenant/settings` trả tên tenant, slug, `updatedAt` và khối cấu hình
//! (`timezone`, `currency`, `locale`, `address`, `contactName`, `contactEmail`,
//! `autoAllocateStrategy`, `codCutoffHour`, `lowStockThreshold`,
//! `notifyChannels`). `PATCH /tenant/settings` gộp các key hợp lệ vào rồi trả
//! lại toàn bộ settings đã merge (`tenant_settings.rs::update_settings`) — chỉ
//! các key trong danh sách trắng mới được nhận, nên FE chỉ gửi đúng các key đó.
//!
//! Cả `GET` lẫn `PATCH` đều đòi `settings:manage` (`tenant_settings.rs:283`),
//! riêng `PATCH` còn đòi app `oms`. Thiếu quyền thì trang vẫn mở nhưng hiện
//! thông báo cần quyền thay vì để người dùng bấm nút rồi ăn 403.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use shared::api;
use shared::auth::{self, Portal};
use shared::format::format_datetime;
use ui::{
    Button, ButtonVariant, Checkbox, DefinitionList, EmptyState, ErrorState, Input, LoadingRows,
    PageBar, Panel, PartialBanner, Select, StatusTone,
};

/// Múi giờ phổ biến cho doanh nghiệp Việt Nam; mã lạ giữ nguyên trong ô chọn.
const TIMEZONES: &[&str] = &[
    "Asia/Ho_Chi_Minh",
    "Asia/Bangkok",
    "Asia/Singapore",
    "Asia/Hong_Kong",
    "Asia/Tokyo",
    "UTC",
];

const CURRENCIES: &[(&str, &str)] = &[("VND", "VND — Việt Nam Đồng"), ("USD", "USD — Đô la Mỹ")];

const LOCALES: &[(&str, &str)] = &[
    ("vi-VN", "vi-VN — Tiếng Việt"),
    ("en-US", "en-US — English"),
];

/// Giá trị `autoAllocateStrategy` mà `tenant_wms_ops.rs:2586` hiểu được:
/// `LIFO`, `FEFO`, còn rỗng/`FIFO` đều quy về `FIFO`.
const ALLOCATE_STRATEGIES: &[(&str, &str)] = &[
    ("FIFO", "FIFO — Nhập trước xuất trước"),
    ("FEFO", "FEFO — Hết hạn trước xuất trước"),
    ("LIFO", "LIFO — Nhập sau xuất trước"),
];

/// Kênh nhận thông báo. Backend chỉ kiểm phần tử là chuỗi (không cố định mã),
/// nên dùng các mã đang dùng trong `notify_transport` / seed; giá trị khác
/// ngoài danh sách được giữ lại khi hiển thị, không làm mất dữ liệu cũ.
const NOTIFY_CHANNELS: &[(&str, &str)] = &[("email", "Email"), ("sms", "SMS"), ("push", "Push")];

fn text_of(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn int_of(value: &Value, key: &str) -> i64 {
    value
        .get(key)
        .and_then(Value::as_i64)
        .or_else(|| {
            value
                .get(key)
                .and_then(Value::as_f64)
                .map(|raw| raw.round() as i64)
        })
        .unwrap_or_default()
}

fn channels_of(value: &Value) -> Vec<String> {
    value
        .get("notifyChannels")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Thêm giá trị hiện tại vào cuối danh sách lựa chọn nếu chưa có, để
/// `<Select>` luôn hiển thị đúng giá trị backend trả thay vì rơi về phần tử
/// đầu tiên.
fn with_current(options: &[(&str, &str)], current: &str) -> Vec<(String, String)> {
    let mut choices: Vec<(String, String)> = options
        .iter()
        .map(|(value, label)| ((*value).to_string(), (*label).to_string()))
        .collect();
    if !current.is_empty() && !choices.iter().any(|(value, _)| value == current) {
        choices.push((current.to_string(), current.to_string()));
    } else if current.is_empty() {
        choices.insert(0, (String::new(), "— Chưa đặt —".to_string()));
    }
    choices
}

/// `true` khi phiên có quyền `settings:manage` — khớp cả `GET` lẫn `PATCH`
/// (`tenant_settings.rs::get_settings`, `update_settings`).
fn allows_settings_manage() -> bool {
    auth::current(Portal::Tenant).is_some_and(|session| session.allows("settings:manage"))
}

/// Parse một ô số; trả `None` khi rỗng/không phải số nguyên.
fn parse_int(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    trimmed.parse::<i64>().ok()
}

#[component]
pub fn Settings() -> impl IntoView {
    let can_manage = allows_settings_manage();

    let (settings, set_settings) = signal(Value::Null);
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);
    let (saving, set_saving) = signal(false);
    let (form_error, set_form_error) = signal(None::<String>);
    let (notice, set_notice) = signal(None::<String>);

    // Trường cấu hình.
    let (name, set_name) = signal(String::new());
    let (timezone, set_timezone) = signal(String::new());
    let (currency, set_currency) = signal(String::new());
    let (locale, set_locale) = signal(String::new());
    let (address, set_address) = signal(String::new());
    let (contact_name, set_contact_name) = signal(String::new());
    let (contact_email, set_contact_email) = signal(String::new());
    let (allocate_strategy, set_allocate_strategy) = signal(String::new());
    let (cod_cutoff, set_cod_cutoff) = signal(String::new());
    let (low_stock, set_low_stock) = signal(String::new());
    let (channels, set_channels) = signal(Vec::<String>::new());

    let fill = move |value: &Value| {
        set_name.set(text_of(value, "name"));
        set_timezone.set(text_of(value, "timezone"));
        set_currency.set(text_of(value, "currency"));
        set_locale.set(text_of(value, "locale"));
        set_address.set(text_of(value, "address"));
        set_contact_name.set(text_of(value, "contactName"));
        set_contact_email.set(text_of(value, "contactEmail"));
        set_allocate_strategy.set(text_of(value, "autoAllocateStrategy"));
        set_cod_cutoff.set(int_of(value, "codCutoffHour").to_string());
        set_low_stock.set(int_of(value, "lowStockThreshold").to_string());
        set_channels.set(channels_of(value));
    };

    let reload = move || {
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Tenant, "/tenant/settings").await {
                Ok(value) => {
                    if value.is_null() || value.as_object().is_none() {
                        set_settings.set(Value::Null);
                    } else {
                        fill(&value);
                        set_settings.set(value);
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
    reload();
    let retry = Callback::new(move |_| reload());

    let submit = Callback::new(move |_: ()| {
        if !can_manage || saving.get_untracked() {
            return;
        }
        let name_value = name.get_untracked().trim().to_string();
        if name_value.is_empty() {
            set_form_error.set(Some("Tên tenant không được để trống.".to_string()));
            return;
        }
        let Some(cod_cutoff_value) = parse_int(&cod_cutoff.get_untracked()) else {
            set_form_error.set(Some("Giờ chốt COD phải là số nguyên.".to_string()));
            return;
        };
        if !(0..=23).contains(&cod_cutoff_value) {
            set_form_error.set(Some("Giờ chốt COD nằm trong khoảng 0–23.".to_string()));
            return;
        }
        let Some(low_stock_value) = parse_int(&low_stock.get_untracked()) else {
            set_form_error.set(Some("Ngưỡng tồn thấp phải là số nguyên.".to_string()));
            return;
        };
        if low_stock_value < 0 {
            set_form_error.set(Some("Ngưỡng tồn thấp không được âm.".to_string()));
            return;
        }
        let email_value = contact_email.get_untracked().trim().to_string();
        if !email_value.is_empty() && !email_value.contains('@') {
            set_form_error.set(Some("Email liên hệ không hợp lệ.".to_string()));
            return;
        }

        let body = json!({
            "name": name_value,
            "timezone": timezone.get_untracked().trim(),
            "currency": currency.get_untracked().trim(),
            "locale": locale.get_untracked().trim(),
            "address": address.get_untracked().trim(),
            "contactName": contact_name.get_untracked().trim(),
            "contactEmail": email_value,
            "autoAllocateStrategy": allocate_strategy.get_untracked().trim(),
            "codCutoffHour": cod_cutoff_value,
            "lowStockThreshold": low_stock_value,
            "notifyChannels": channels.get_untracked(),
        });

        set_saving.set(true);
        set_form_error.set(None);
        set_notice.set(None);
        spawn_local(async move {
            match api::patch(Portal::Tenant, "/tenant/settings", &body).await {
                Ok(value) => {
                    if value.as_object().is_some() {
                        fill(&value);
                        set_settings.set(value);
                    }
                    set_notice.set(Some("Đã lưu cấu hình tenant.".to_string()));
                }
                Err(err) => set_form_error.set(Some(err.message())),
            }
            set_saving.set(false);
        });
    });

    let meta_rows = move || {
        let value = settings.get();
        if value.as_object().is_none() {
            return Vec::new();
        }
        let updated = text_of(&value, "updatedAt");
        vec![
            ("Mã tenant".to_string(), text_of(&value, "slug")),
            (
                "Cập nhật lúc".to_string(),
                if updated.is_empty() {
                    "—".to_string()
                } else {
                    format_datetime(&updated)
                },
            ),
        ]
    };

    view! {
        <section class="py-2">
            <PageBar
                eyebrow="QUẢN TRỊ · CẤU HÌNH"
                title="Cấu hình tenant"
                description="Tên doanh nghiệp, múi giờ, tiền tệ, chiến lược phân bổ, ngưỡng tồn và kênh thông báo."
            />

            <div class="mt-4 max-w-3xl space-y-4">
                {move || notice.get().map(|message| view! {
                    <PartialBanner tone=StatusTone::Success>
                        <span class="flex-1">{message}</span>
                        <button
                            type="button"
                            class="ml-auto text-ink-faint hover:text-ink"
                            aria-label="Đóng thông báo"
                            on:click=move |_| set_notice.set(None)
                        >"×"</button>
                    </PartialBanner>
                })}

                {move || {
                    if loading.get() {
                        return view! {
                            <Panel index="01" label="CẤU HÌNH" title="Thông số tenant">
                                <LoadingRows columns=2 rows=6 />
                            </Panel>
                        }
                        .into_any();
                    }
                    if let Some(message) = error.get() {
                        return view! {
                            <Panel index="01" label="CẤU HÌNH" title="Thông số tenant">
                                <ErrorState message=message on_retry=retry />
                            </Panel>
                        }
                        .into_any();
                    }
                    if settings.get().as_object().is_none() {
                        return view! {
                            <Panel index="01" label="CẤU HÌNH" title="Thông số tenant">
                                <EmptyState
                                    title="Chưa có cấu hình"
                                    description="Tenant chưa có bản ghi cấu hình để hiển thị."
                                />
                            </Panel>
                        }
                        .into_any();
                    }
                    if !can_manage {
                        return view! {
                            <PartialBanner tone=StatusTone::Warning>
                                "Cần quyền quản lý cấu hình (settings:manage) để xem và sửa cấu hình tenant."
                            </PartialBanner>
                        }
                        .into_any();
                    }
                    let timezone_choices = with_current(
                        &TIMEZONES
                            .iter()
                            .map(|tz| (*tz, *tz))
                            .collect::<Vec<_>>(),
                        &timezone.get(),
                    );
                    let currency_choices = with_current(CURRENCIES, &currency.get());
                    let locale_choices = with_current(LOCALES, &locale.get());
                    let strategy_choices = with_current(ALLOCATE_STRATEGIES, &allocate_strategy.get());
                    let channel_codes: Vec<String> = channels.get();
                    // Kênh lạ ngoài danh sách chuẩn (dữ liệu cũ) vẫn hiện checkbox để giữ nguyên.
                    let mut all_channels: Vec<(String, String)> = NOTIFY_CHANNELS
                        .iter()
                        .map(|(code, label)| ((*code).to_string(), (*label).to_string()))
                        .collect();
                    for code in &channel_codes {
                        if !all_channels.iter().any(|(value, _)| value == code) {
                            all_channels.push((code.clone(), code.clone()));
                        }
                    }
                    view! {
                        <Panel index="02" label="THÔNG TIN" title="Định danh tenant">
                            <DefinitionList items=meta_rows() />
                        </Panel>
                        <Panel index="03" label="CẤU HÌNH" title="Thông số tenant">
                            <form
                                class="flex flex-col gap-4"
                                on:submit=move |event| {
                                    event.prevent_default();
                                    submit.run(());
                                }
                            >
                                <div class="grid gap-3 sm:grid-cols-2">
                                    <Input
                                        id="settings-name"
                                        label="Tên tenant"
                                        value=name.get()
                                        placeholder="SmartLogi Demo"
                                        disabled=saving.get()
                                        on_input=Callback::new(move |value| {
                                            set_name.set(value);
                                            set_form_error.set(None);
                                        })
                                    />
                                    <Input
                                        id="settings-contact-name"
                                        label="Người liên hệ"
                                        value=contact_name.get()
                                        placeholder="Nguyễn Thị Lan"
                                        disabled=saving.get()
                                        on_input=Callback::new(move |value| set_contact_name.set(value))
                                    />
                                    <Input
                                        id="settings-contact-email"
                                        label="Email liên hệ"
                                        type_="email"
                                        value=contact_email.get()
                                        placeholder="lienhe@doanh nghiep.vn"
                                        disabled=saving.get()
                                        on_input=Callback::new(move |value| {
                                            set_contact_email.set(value);
                                            set_form_error.set(None);
                                        })
                                    />
                                    <Input
                                        id="settings-address"
                                        label="Địa chỉ"
                                        value=address.get()
                                        placeholder="12 Lê Lợi, Quận 1, TP.HCM"
                                        disabled=saving.get()
                                        on_input=Callback::new(move |value| set_address.set(value))
                                    />
                                </div>
                                <div class="grid gap-3 sm:grid-cols-2">
                                    <Select
                                        id="settings-timezone"
                                        label="Múi giờ"
                                        value=timezone.get()
                                        options=timezone_choices
                                        disabled=saving.get()
                                        on_change=Callback::new(move |value| set_timezone.set(value))
                                    />
                                    <Select
                                        id="settings-currency"
                                        label="Tiền tệ"
                                        value=currency.get()
                                        options=currency_choices
                                        disabled=saving.get()
                                        on_change=Callback::new(move |value| set_currency.set(value))
                                    />
                                    <Select
                                        id="settings-locale"
                                        label="Ngôn ngữ"
                                        value=locale.get()
                                        options=locale_choices
                                        disabled=saving.get()
                                        on_change=Callback::new(move |value| set_locale.set(value))
                                    />
                                    <Select
                                        id="settings-allocate"
                                        label="Chiến lược phân bổ"
                                        value=allocate_strategy.get()
                                        options=strategy_choices
                                        disabled=saving.get()
                                        on_change=Callback::new(move |value| set_allocate_strategy.set(value))
                                    />
                                    <Input
                                        id="settings-cod-cutoff"
                                        label="Giờ chốt COD (0–23)"
                                        type_="number"
                                        value=cod_cutoff.get()
                                        placeholder="17"
                                        disabled=saving.get()
                                        on_input=Callback::new(move |value| {
                                            set_cod_cutoff.set(value);
                                            set_form_error.set(None);
                                        })
                                    />
                                    <Input
                                        id="settings-low-stock"
                                        label="Ngưỡng tồn thấp"
                                        type_="number"
                                        value=low_stock.get()
                                        placeholder="20"
                                        disabled=saving.get()
                                        on_input=Callback::new(move |value| {
                                            set_low_stock.set(value);
                                            set_form_error.set(None);
                                        })
                                    />
                                </div>
                                <div class="flex flex-col gap-2">
                                    <p class="text-[12px] font-medium text-ink-soft">"Kênh nhận thông báo"</p>
                                    <div class="grid gap-2 sm:grid-cols-3">
                                        {all_channels.into_iter().map(|(code, label)| {
                                            let code_for_check = code.clone();
                                            let checked = move || {
                                                channels.get().iter().any(|item| item == &code_for_check)
                                            };
                                            let toggle = {
                                                let code = code.clone();
                                                Callback::new(move |on: bool| {
                                                    set_channels.update(|list| {
                                                        if on {
                                                            if !list.contains(&code) {
                                                                list.push(code.clone());
                                                            }
                                                        } else {
                                                            list.retain(|item| item != &code);
                                                        }
                                                    });
                                                })
                                            };
                                            view! {
                                                <Checkbox
                                                    id=format!("settings-channel-{code}")
                                                    label=label
                                                    checked=checked()
                                                    on_change=toggle
                                                />
                                            }
                                        }).collect_view()}
                                    </div>
                                </div>

                                {move || form_error.get().map(|message| view! {
                                    <PartialBanner tone=StatusTone::Danger>{message}</PartialBanner>
                                })}

                                <div class="flex items-center justify-end gap-2">
                                    <Button
                                        variant=ButtonVariant::Primary
                                        disabled=saving.get()
                                        on_click=Callback::new(move |_: ()| submit.run(()))
                                    >
                                        {move || if saving.get() { "Đang lưu…" } else { "Lưu cấu hình" }}
                                    </Button>
                                </div>
                            </form>
                        </Panel>
                    }
                    .into_any()
                }}
            </div>
        </section>
    }
}
