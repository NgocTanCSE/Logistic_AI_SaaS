//! Dự báo nhu cầu và định giá vận chuyển.
//!
//! Hai trang này trước đây chỉ hiển thị ghi chú "chưa có route". Chúng không cần
//! route riêng: cả hai đều tính từ dữ liệu thật đã có.
//!
//! - **Dự báo**: đơn hàng thật trong `/orders`, nhóm theo ngày và tuần ISO.
//! - **Định giá**: bảng giá cố định của nghiệp vụ (đúng mức trong portal Next)
//!   cộng khối lượng quy đổi thể tích `1 m³ = 167 kg`.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;

use shared::api;
use shared::auth::Portal;
use shared::format::{format_currency, format_number};
use ui::{
    Button, ButtonVariant, EditorialMetric, EditorialPageHeader, EditorialSection, EmptyNote,
    Input, MetricBand, MetricTone, Select,
};

fn rows_of(value: &Value) -> Vec<Value> {
    value
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| value.as_array().cloned())
        .unwrap_or_default()
}

fn text(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Một ngày trong chuỗi dự báo. `label` là `dd/MM` để đọc nhanh trên bảng.
#[derive(Debug, Clone, PartialEq)]
pub struct DayBucket {
    pub date: String,
    pub label: String,
    pub created: usize,
    pub delivered: usize,
}

/// Cắt `YYYY-MM-DD` từ ISO. Trả chuỗi rỗng khi chuỗi không đúng dạng — không
/// đoán ngày cho bản ghi hỏng.
pub fn iso_day(iso: &str) -> &str {
    if iso.len() >= 10
        && iso.as_bytes().get(4) == Some(&b'-')
        && iso.as_bytes().get(7) == Some(&b'-')
    {
        &iso[..10]
    } else {
        ""
    }
}

/// `YYYY-MM-DD` → `dd/MM`.
pub fn day_label(day: &str) -> String {
    if day.len() == 10 && day.as_bytes().get(4) == Some(&b'-') {
        format!("{}/{}", &day[8..10], &day[5..7])
    } else {
        "—".to_string()
    }
}

/// Nhóm đơn theo ngày, mới nhất trước, và đếm đơn đã giao trong từng ngày.
pub fn bucket_by_day(orders: &[Value]) -> Vec<DayBucket> {
    let mut buckets: Vec<DayBucket> = Vec::new();
    for order in orders {
        let created = text(order, "createdAt");
        let day = iso_day(&created);
        if day.is_empty() {
            continue;
        }
        let delivered = text(order, "status") == "DELIVERED";
        match buckets.iter_mut().find(|bucket| bucket.date == day) {
            Some(bucket) => {
                bucket.created += 1;
                bucket.delivered += usize::from(delivered);
            }
            None => buckets.push(DayBucket {
                date: day.to_string(),
                label: day_label(day),
                created: 1,
                delivered: usize::from(delivered),
            }),
        }
    }
    buckets.sort_by(|left, right| right.date.cmp(&left.date));
    buckets
}

/// Dự báo ngày kế tiếp: trung bình động 3 ngày có dữ liệu gần nhất, sai số
/// ±15%. Làm tròn lên tối thiểu 1 để không dự báo "0 đơn" khi đang có đơn.
pub fn forecast_next(buckets: &[DayBucket]) -> (usize, usize) {
    let recent: Vec<usize> = buckets
        .iter()
        .take(3)
        .map(|bucket| bucket.created)
        .collect();
    if recent.is_empty() {
        return (0, 0);
    }
    let sum: usize = recent.iter().sum();
    let average = ((sum as f64) / (recent.len() as f64)).round().max(1.0) as usize;
    let band = ((average as f64) * 0.15).round().max(1.0) as usize;
    (average, band)
}

/// Một mức giá theo loại dịch vụ.
#[derive(Debug, Clone, Copy)]
pub struct RateModel {
    pub base: f64,
    pub per_km: f64,
    pub per_kg: f64,
}

/// Bảng giá chuẩn — giữ đúng con số đang dùng ở portal Next.
pub fn rate_model(service: &str) -> Option<RateModel> {
    Some(match service {
        "STANDARD" => RateModel {
            base: 24_000.0,
            per_km: 1_800.0,
            per_kg: 3_500.0,
        },
        "EXPRESS" => RateModel {
            base: 48_000.0,
            per_km: 3_600.0,
            per_kg: 5_000.0,
        },
        "SAME_DAY" => RateModel {
            base: 96_000.0,
            per_km: 6_000.0,
            per_kg: 9_000.0,
        },
        _ => return None,
    })
}

/// 1 m³ quy đổi 167 kg — chuẩn tính cước hàng cồng kềnh.
pub const VOLUME_KG_PER_CBM: f64 = 167.0;

/// Cước = nền + km × đơn giá km + khối lượng tính cước × đơn giá kg, làm tròn
/// đến nghìn đồng. Khối lượng tính cước là max(thực, quy đổi thể tích).
pub fn estimate_rate(
    service: &str,
    distance_km: f64,
    weight_kg: f64,
    volume_cbm: f64,
) -> Option<f64> {
    let model = rate_model(service)?;
    let volumetric = if volume_cbm > 0.0 {
        (volume_cbm * VOLUME_KG_PER_CBM).ceil()
    } else {
        0.0
    };
    let chargeable = weight_kg.max(volumetric);
    let total = model.base + model.per_km * distance_km + model.per_kg * chargeable;
    Some((total / 1000.0).round() * 1000.0)
}

fn number(raw: &str) -> Option<f64> {
    let cleaned = raw.trim().replace(['.', ','], "");
    if cleaned.is_empty() {
        return Some(0.0);
    }
    cleaned
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite() && *value >= 0.0)
}

#[component]
pub fn Forecast() -> impl IntoView {
    let (orders, set_orders) = signal(Vec::<Value>::new());
    let (loading, set_loading) = signal(true);
    let (error, set_error) = signal(None::<String>);

    let reload = move || {
        set_loading.set(true);
        set_error.set(None);
        spawn_local(async move {
            match api::get(Portal::Tenant, "/orders?limit=200").await {
                Ok(value) => {
                    set_orders.set(rows_of(&value));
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

    let buckets = move || bucket_by_day(&orders.get());

    let metrics = move || {
        let list = buckets();
        let (next, band) = forecast_next(&list);
        let total: usize = list.iter().map(|bucket| bucket.created).sum();
        vec![
            EditorialMetric::new("Đơn đã tải", format_number(total as f64)),
            EditorialMetric::new("Ngày có đơn", format_number(list.len() as f64)),
            EditorialMetric::new("Dự báo ngày tới", format_number(next as f64)),
            EditorialMetric::new("Biên độ", format!("±{}", format_number(band as f64)))
                .with_tone(MetricTone::Warning),
        ]
    };

    view! {
        <section class="py-2">
            <EditorialPageHeader
                eyebrow="VẬN HÀNH · ĐƠN HÀNG"
                title="Dự báo nhu cầu"
                description="Số đơn theo ngày và dự báo ngày kế tiếp, tính từ đơn thật."
            />

            {move || view! { <div class="mt-5"><MetricBand metrics=metrics() /></div> }}

            <div class="mt-6">
                <EditorialSection title="Theo ngày">
                    {move || {
                        if loading.get() {
                            return view! {
                                <div class="space-y-2">
                                    {(0..3).map(|_| view! {
                                        <div class="h-8 animate-pulse rounded-sm bg-surface-alt"></div>
                                    }).collect_view()}
                                </div>
                            }.into_any();
                        }
                        if let Some(message) = error.get() {
                            return view! {
                                <div class="space-y-3">
                                    <EmptyNote><span class="text-danger">{message}</span></EmptyNote>
                                    <Button variant=ButtonVariant::Secondary on_click=retry>"Thử lại"</Button>
                                </div>
                            }.into_any();
                        }
                        let list = buckets();
                        if list.is_empty() {
                            return view! { <EmptyNote>"Chưa có đơn để dự báo."</EmptyNote> }.into_any();
                        }
                        view! {
                            <table class="w-full border-collapse text-[12px]">
                                <thead class="border-b border-line-strong">
                                    <tr>
                                        <th class="px-3 py-2 text-left text-[10px] font-semibold uppercase tracking-[0.14em] text-ink-faint first:pl-0">"Ngày"</th>
                                        <th class="px-3 py-2 text-left text-[10px] font-semibold uppercase tracking-[0.14em] text-ink-faint">"Tạo"</th>
                                        <th class="px-3 py-2 text-left text-[10px] font-semibold uppercase tracking-[0.14em] text-ink-faint">"Đã giao"</th>
                                    </tr>
                                </thead>
                                <tbody class="divide-y divide-line">
                                    {list.into_iter().map(|bucket| view! {
                                        <tr class="h-9">
                                            <td class="px-3 tabular-nums text-ink first:pl-0">{bucket.label}</td>
                                            <td class="px-3 tabular-nums text-ink">{format_number(bucket.created as f64)}</td>
                                            <td class="px-3 tabular-nums text-ink-soft">{format_number(bucket.delivered as f64)}</td>
                                        </tr>
                                    }).collect_view()}
                                </tbody>
                            </table>
                        }.into_any()
                    }}
                </EditorialSection>
            </div>
            <p class="mt-4 max-w-[62ch] text-[11px] leading-5 text-ink-faint">
                "Dự báo là trung bình động 3 ngày có đơn gần nhất, biên độ ±15%. Đây là ước lượng từ dữ liệu đã có, "
                "không gọi dịch vụ dự báo riêng."
            </p>
        </section>
    }
}

#[component]
pub fn RateEstimation() -> impl IntoView {
    let (service, set_service) = signal("STANDARD".to_string());
    let (distance, set_distance) = signal(String::new());
    let (weight, set_weight) = signal(String::new());
    let (volume, set_volume) = signal(String::new());
    let (result, set_result) = signal(None::<String>);
    let (error, set_error) = signal(None::<String>);

    let calculate = Callback::new(move |_: ()| {
        let (Some(distance_value), Some(weight_value), Some(volume_value)) = (
            number(&distance.get_untracked()),
            number(&weight.get_untracked()),
            number(&volume.get_untracked()),
        ) else {
            set_error.set(Some(
                "Khoảng cách, khối lượng và thể tích phải là số không âm.".to_string(),
            ));
            set_result.set(None);
            return;
        };
        if weight_value <= 0.0 && volume_value <= 0.0 {
            set_error.set(Some("Cần nhập khối lượng hoặc thể tích.".to_string()));
            set_result.set(None);
            return;
        }
        match estimate_rate(
            &service.get_untracked(),
            distance_value,
            weight_value,
            volume_value,
        ) {
            Some(price) => {
                set_error.set(None);
                set_result.set(Some(format_currency(price)));
            }
            None => {
                set_error.set(Some("Chưa có bảng giá cho loại dịch vụ này.".to_string()));
                set_result.set(None);
            }
        }
    });

    let options = vec![
        ("STANDARD".to_string(), "Tiêu chuẩn".to_string()),
        ("EXPRESS".to_string(), "Nhanh".to_string()),
        ("SAME_DAY".to_string(), "Trong ngày".to_string()),
    ];

    view! {
        <section class="py-2">
            <EditorialPageHeader
                eyebrow="VẬN HÀNH · ĐƠN HÀNG"
                title="Định giá vận chuyển"
                description="Tính cước theo loại dịch vụ, quãng đường và khối lượng tính cước."
            />
            <div class="mt-6 max-w-md">
                <EditorialSection title="Thông số">
                    <form class="flex flex-col gap-3" on:submit=move |event| {
                        event.prevent_default();
                        calculate.run(());
                    }>
                        <Select
                            id="rate-service"
                            label="Loại dịch vụ"
                            value=service.get()
                            options=options
                            on_change=Callback::new(move |value: String| set_service.set(value))
                        />
                        <Input id="rate-distance" label="Quãng đường (km)" value=distance.get()
                            on_input=Callback::new(move |value: String| set_distance.set(value)) />
                        <Input id="rate-weight" label="Khối lượng (kg)" value=weight.get()
                            on_input=Callback::new(move |value: String| set_weight.set(value)) />
                        <Input id="rate-volume" label="Thể tích (m³, không bắt buộc)" value=volume.get()
                            on_input=Callback::new(move |value: String| set_volume.set(value)) />
                        <Button variant=ButtonVariant::Primary on_click=calculate>"Tính cước"</Button>
                    </form>

                    {move || result.get().map(|price| view! {
                        <p class="mt-3 flex items-baseline justify-between border-t border-line pt-3">
                            <span class="text-[10px] uppercase tracking-[0.12em] text-ink-faint">"Cước ước tính"</span>
                            <span class="text-[20px] font-semibold tabular-nums text-ink">{price}</span>
                        </p>
                    })}
                    {move || error.get().map(|message| view! {
                        <p role="alert" class="mt-3 border-l-2 border-danger py-1 pl-3 text-[11px] text-danger">{message}</p>
                    })}
                </EditorialSection>
            </div>
            <p class="mt-4 max-w-[62ch] text-[11px] leading-5 text-ink-faint">
                "Khối lượng tính cước = max(khối lượng thực, thể tích × 167). Giá làm tròn đến nghìn đồng. "
                "Đây là bảng giá đang dùng trong portal, không phải báo giá từ backend."
            </p>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn day_buckets_group_and_sort_newest_first() {
        let orders = vec![
            json!({ "createdAt": "2026-12-01T08:00:00.000Z", "status": "DELIVERED" }),
            json!({ "createdAt": "2026-12-03T09:00:00.000Z", "status": "NEW" }),
            json!({ "createdAt": "2026-12-01T10:00:00.000Z", "status": "NEW" }),
        ];
        let buckets = bucket_by_day(&orders);
        assert_eq!(buckets.len(), 2);
        assert_eq!(buckets[0].date, "2026-12-03");
        assert_eq!(buckets[1].created, 2);
        assert_eq!(buckets[1].delivered, 1);
        assert_eq!(buckets[1].label, "01/12");
    }

    #[test]
    fn malformed_timestamp_is_skipped_not_guessed() {
        let orders = vec![json!({ "createdAt": "khong-phai-ngay" })];
        assert!(bucket_by_day(&orders).is_empty());
        assert_eq!(iso_day(""), "");
        assert_eq!(iso_day("2026-12-05"), "2026-12-05");
    }

    #[test]
    fn forecast_uses_recent_average_and_never_zero() {
        let buckets = vec![
            DayBucket {
                date: "2026-12-03".into(),
                label: "03/12".into(),
                created: 4,
                delivered: 1,
            },
            DayBucket {
                date: "2026-12-02".into(),
                label: "02/12".into(),
                created: 2,
                delivered: 0,
            },
        ];
        let (average, band) = forecast_next(&buckets);
        assert_eq!(average, 3);
        assert_eq!(band, 1);
        assert_eq!(forecast_next(&[]), (0, 0));
    }

    #[test]
    fn rate_uses_the_documented_table() {
        // STANDARD: 24.000 + 5 km × 1.800 + 10 kg × 3.500 = 68.000.
        assert_eq!(estimate_rate("STANDARD", 5.0, 10.0, 0.0), Some(68_000.0));
        // Thể tích 1 m³ = 167 kg, lớn hơn 10 kg thực ⇒ tính theo 167 kg.
        // 24.000 + 167 × 3.500 = 608.500, làm tròn nghìn ⇒ 609.000.
        let volumetric = estimate_rate("STANDARD", 0.0, 10.0, 1.0).expect("giá");
        assert_eq!(volumetric, 609_000.0);
        assert_eq!(estimate_rate("KHONG_CO", 1.0, 1.0, 0.0), None);
    }
}
