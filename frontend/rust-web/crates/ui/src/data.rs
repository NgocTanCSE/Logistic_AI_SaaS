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

//! Chỉ số và biểu đồ nhỏ — chế độ THỂ HIỆN.
//!
//! Quy tắc "sổ": **một số lớn 32px** cho con số là câu trả lời, còn lại 15px
//! `tabular-nums`. Sparkline chỉ một đường teal, không trục, không animation.
//! BarSeries: cột ink nhạt, cột cao nhất teal — teal không bao giờ là nền khối.

use leptos::prelude::*;

use crate::tone::MetricTone;

/// Một chỉ số. `headline` đánh dấu con số lớn duy nhất của `StatRow` (32px);
/// nếu không ai đánh dấu, chỉ số đầu tiên tự trở thành headline — đây là
/// quy tắc "1 số lớn / màn hình".
#[derive(Debug, Clone, PartialEq)]
pub struct Stat {
    pub label: String,
    pub value: String,
    pub unit: String,
    pub delta: Option<String>,
    pub tone: MetricTone,
    pub headline: bool,
}

impl Stat {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            unit: String::new(),
            delta: None,
            tone: MetricTone::Default,
            headline: false,
        }
    }

    pub fn with_unit(mut self, unit: impl Into<String>) -> Self {
        self.unit = unit.into();
        self
    }

    pub fn with_delta(mut self, delta: impl Into<String>) -> Self {
        self.delta = Some(delta.into());
        self
    }

    pub fn with_tone(mut self, tone: MetricTone) -> Self {
        self.tone = tone;
        self
    }

    /// Đánh dấu con số này làm số lớn 32px của hàng.
    pub fn headline(mut self, headline: bool) -> Self {
        self.headline = headline;
        self
    }
}

/// Chỉ số đầu tiên có `headline == true`; nếu không có thì chỉ số đầu tiên.
/// Trả `None` khi danh sách rỗng.
pub fn headline_index(stats: &[Stat]) -> Option<usize> {
    stats
        .iter()
        .position(|stat| stat.headline)
        .or_else(|| (!stats.is_empty()).then_some(0))
}

/// Hàng chỉ số: 1 số lớn (32px), còn lại 15px, mobile tự xuống dòng.
#[component]
pub fn StatRow(#[prop(into)] stats: Vec<Stat>) -> impl IntoView {
    let picked = headline_index(&stats);
    let cells = stats
        .into_iter()
        .enumerate()
        .map(|(index, stat)| {
            let is_headline = picked == Some(index);
            let value_class = if is_headline {
                "text-[32px] font-semibold leading-none tabular-nums text-ink"
            } else {
                "text-[15px] font-medium tabular-nums text-ink"
            };
            view! {
                <div class="flex min-w-[200px] flex-1 flex-col gap-1.5">
                    <dt class="text-[10px] font-semibold uppercase leading-3 tracking-[0.12em] text-ink-faint">
                        {stat.label}
                    </dt>
                    <dd class="flex items-baseline gap-1.5">
                        <span class=value_class>{stat.value}</span>
                        {(!stat.unit.is_empty()).then(|| view! {
                            <span class="text-[11px] font-normal text-ink-faint">{stat.unit}</span>
                        })}
                    </dd>
                    {stat.delta.map(|text| view! {
                        <dd class=format!("text-[10px] font-normal {}", stat.tone.text_class())>
                            {text}
                        </dd>
                    })}
                </div>
            }
        })
        .collect_view();

    view! { <dl class="grid grid-cols-2 gap-x-8 gap-y-6 sm:flex sm:flex-wrap sm:gap-x-10">{cells}</dl> }
}

/// Sparkline: 1 đường teal, không trục, không animation, không marker.
/// `points` tính từ trái sang phải; viewBox cố định 240×40.
#[component]
pub fn Sparkline(#[prop(into)] points: Vec<f64>) -> impl IntoView {
    const WIDTH: f64 = 240.0;
    const HEIGHT: f64 = 40.0;
    const PAD: f64 = 2.0;

    let polyline = {
        let n = points.len();
        if n == 0 {
            String::new()
        } else {
            let min = points.iter().copied().fold(f64::INFINITY, f64::min);
            let max = points.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let span = (max - min).max(1e-9);
            let coords: Vec<String> = if n == 1 {
                // Một mốc duy nhất: đường ngang ở giữa.
                vec!["0,20".to_string(), "240,20".to_string()]
            } else {
                points
                    .iter()
                    .enumerate()
                    .map(|(i, value)| {
                        let x = i as f64 / (n - 1) as f64 * (WIDTH - 2.0 * PAD) + PAD;
                        let norm = ((*value - min) / span).clamp(0.0, 1.0);
                        let y = HEIGHT - PAD - norm * (HEIGHT - 2.0 * PAD);
                        format!("{x:.1},{y:.1}")
                    })
                    .collect()
            };
            coords.join(" ")
        }
    };

    view! {
        <svg class="h-10 w-full" viewBox="0 0 240 40" aria-hidden="true">
            <polyline
                points=polyline
                fill="none"
                class="sl-line-draw text-accent"
                stroke="currentColor"
                stroke-width="1.5"
                stroke-linecap="round"
                stroke-linejoin="round"
            ></polyline>
        </svg>
    }
}

/// Chuẩn hóa giá trị của dãy cột về 0..=1 (max → 1.0). Rỗng → rỗng;
/// max ≤ 0 → toàn 0.
///
/// Mốc là **0**, không phải giá trị nhỏ nhất: đây là biểu đồ độ lớn, nên cột
/// có giá trị 1 vẫn phải thấy được thay vì bị kéo về 0 khi dãy toàn số lớn.
/// Dãy chỉ toàn số bằng nhau vẫn ra cột đầy đủ (chia cho max).
pub fn bar_series_normalized(points: &[(String, f64)]) -> Vec<f64> {
    if points.is_empty() {
        return Vec::new();
    }
    let max = points
        .iter()
        .map(|(_, value)| *value)
        .fold(f64::NEG_INFINITY, f64::max);
    if !(max.is_finite() && max > 0.0) {
        return points.iter().map(|_| 0.0).collect();
    }
    points
        .iter()
        .map(|(_, value)| (value / max).clamp(0.0, 1.0))
        .collect()
}

/// Dãy cột: cột ink nhạt, cột cao nhất teal, nhãn 10px phía dưới. Mỗi mục
/// `(nhãn, giá trị)`; chiều cao từ tỉ lệ giá trị/max theo `bar_series_normalized`.
#[component]
pub fn BarSeries(#[prop(into)] points: Vec<(String, f64)>) -> impl IntoView {
    let normalized = bar_series_normalized(&points);
    let max_index = normalized
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(index, _)| index);

    let bars = points
        .into_iter()
        .enumerate()
        .map(|(index, (label, _))| {
            let pct = normalized.get(index).copied().unwrap_or(0.0);
            let is_max = max_index == Some(index);
            let bar_class = if is_max {
                "sl-bar w-full max-w-[56px] rounded-t-[4px] bg-accent"
            } else {
                "sl-bar w-full max-w-[56px] rounded-t-[4px] bg-ink-faint"
            };
            view! {
                // Cột = vùng cột (giãn hết chiều cao) + nhãn. Nhãn nằm ngoài
                // vùng cột để `height: %` tính đúng phần còn lại, không bị
                // nhãn ăn mất chiều cao.
                <div class="flex flex-1 flex-col items-center gap-1">
                    <div class="flex w-full flex-1 items-end justify-center">
                        <div
                            class=bar_class
                            style=format!("height: {:.1}%; --sl-i: {index}", pct * 100.0)
                        ></div>
                    </div>
                    <span class="w-full truncate text-center text-[10px] text-ink-soft">{label}</span>
                </div>
            }
        })
        .collect_view();

    view! {
        // `items-stretch` (không phải `items-end`): mỗi cột phải cao bằng
        // khung `h-24` thì `height: %` của cột mới có mốc để tính. Với
        // `items-end`, cột co theo nội dung nên % không resolve và biểu đồ
        // trống trơn dù có dữ liệu.
        <div class="flex h-24 items-stretch gap-3">{bars}</div>
    }
}

/// Tỉ lệ phần trăm của rail, clamp 0–100. `max` ≤ 0 → 0%.
pub fn progress_pct(value: f64, max: f64) -> f64 {
    if max > 0.0 {
        (value / max * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    }
}

/// Thanh tiến độ 2px, fill teal, không bo tròn. Không label: số tiến độ để
/// ở `StatRow`, rail chỉ thể hiện tỉ lệ.
#[component]
pub fn ProgressRail(
    #[prop(default = 0.0)] value: f64,
    #[prop(default = 100.0)] max: f64,
) -> impl IntoView {
    let pct = progress_pct(value, max);

    view! {
        <div class="h-1 w-full overflow-hidden rounded-full bg-line">
            <div
                class="sl-rail-fill h-1 rounded-full bg-accent"
                style=format!("width: {pct:.1}%; --sl-w: {pct:.1}%")
            ></div>
        </div>
    }
}

/// Gauge nửa vòng: cung 180° vẽ bằng SVG, phần đã đạt tô teal.
///
/// `pct` 0–100. Không animation, không kim, không gradient — chỉ một cung nền
/// `line` và một cung teal chồng lên đúng tỉ lệ. Con số hiển thị nằm ở giữa
/// (do caller đặt vào `label`/`value`) để gauge chỉ làm một việc là thể hiện tỉ lệ.
#[component]
pub fn Gauge(
    #[prop(default = 0.0)] pct: f64,
    #[prop(into, default = String::new())] caption: String,
) -> impl IntoView {
    let pct = if pct.is_finite() {
        pct.clamp(0.0, 100.0)
    } else {
        0.0
    };
    // Nửa vòng: bán kính 80, tâm (100, 100). Độ dài cung = πr ≈ 251.327.
    const R: f64 = 80.0;
    const ARC: f64 = std::f64::consts::PI * R;
    let dash = ARC * pct / 100.0;
    let path = format!(
        "M {x0} {y} A {r} {r} 0 0 1 {x1} {y}",
        x0 = 100.0 - R,
        x1 = 100.0 + R,
        y = 100.0,
        r = R
    );

    view! {
        <div class="flex flex-col items-center">
            <svg class="h-[72px] w-full max-w-[220px]" viewBox="0 0 200 108" aria-hidden="true">
                // `currentColor` + lớp Tailwind để vòng nền và cung tiến độ đổi
                // theo theme; hex cứng trước đây làm gauge sáng loá ở dark mode.
                // `pathLength="100"` chuẩn hoá độ dài cung để animation vẽ theo
                // tỉ lệ, không phụ thuộc bán kính cứng.
                <path
                    d=path.clone()
                    fill="none"
                    class="text-line"
                    stroke="currentColor"
                    stroke-width="10"
                    stroke-linecap="butt"
                    pathLength="100"
                ></path>
                <path
                    d=path
                    fill="none"
                    class="sl-gauge-arc text-accent"
                    stroke="currentColor"
                    stroke-width="10"
                    stroke-linecap="round"
                    pathLength="100"
                    style=format!("--sl-gauge: {:.2}", 100.0 - dash / ARC * 100.0)
                ></path>
            </svg>
            {(!caption.is_empty()).then(|| view! {
                <p class="mt-1 text-[10px] uppercase tracking-[0.12em] text-ink-faint">{caption}</p>
            })}
        </div>
    }
}

/// Thẻ chỉ số cho dải KPI đầu dashboard.
///
/// Bố cục theo ảnh tham chiếu: nhãn nhỏ trên, số lớn, dòng đơn vị, rồi slot
/// xu hướng (rail hoặc sparkline) ở đáy thẻ. `icon` là nhãn ngắn một hai ký tự
/// (không phải icon trang trí — dùng để phân biệt nhanh bốn thẻ cạnh nhau).
#[component]
pub fn MetricCard(
    #[prop(into)] label: String,
    #[prop(into)] value: String,
    #[prop(into, optional)] unit: String,
    #[prop(default = MetricTone::Default)] tone: MetricTone,
    #[prop(into, optional)] icon: String,
    #[prop(optional)] rail: Option<AnyView>,
    #[prop(optional)] spark: Option<AnyView>,
    /// Nhãn xu hướng dưới số lớn, ví dụ `"+12% so với hôm qua"`.
    ///
    /// Ảnh tham chiếu đặt một dòng so sánh ngay dưới số để người đọc biết con
    /// số này tốt lên hay xấu đi. Chuỗi phải do nơi gọi **tính từ dữ liệu
    /// thật**; thẻ không tự suy ra xu hướng khi không có kỳ trước để so.
    #[prop(into, optional)]
    delta: String,
    /// Màu của `delta`: `Success` = tốt lên, `Danger` = xấu đi, `Default` =
    /// trung tính ("không đổi"). Truyền tone thay vì `Option<bool>` để nơi gọi
    /// chọn màu theo đúng quy ước nghiệp vụ, không phải thẻ tự đoán.
    #[prop(default = MetricTone::Default)]
    delta_tone: MetricTone,
    /// Thẻ điểm nhấn (một thẻ ink mỗi hàng KPI: con số chính của màn hình).
    /// Viền và chữ đổi sang token nền tối qua CSS `.sl-kpi-featured`.
    #[prop(default = false)]
    featured: bool,
) -> impl IntoView {
    let delta_class = delta_tone.text_class();
    let card_class = if featured {
        "sl-kpi sl-kpi-featured flex flex-col gap-3 rounded-card border border-line bg-surface px-5 pb-5 pt-4 shadow-panel"
    } else {
        "sl-kpi flex flex-col gap-3 rounded-card border border-line bg-surface px-5 pb-5 pt-4 shadow-panel"
    };

    view! {
        <div class=card_class>
            <div class="flex items-start justify-between gap-3">
                <p class="sl-kpi-label text-[11px] font-semibold uppercase leading-4 tracking-[0.12em] text-ink-faint">
                    {label}
                </p>
                {(!icon.is_empty()).then(|| view! {
                    <span class="sl-kpi-icon flex h-8 min-w-8 shrink-0 items-center justify-center rounded-[8px] bg-surface-alt px-1.5 font-mono text-[10px] font-semibold text-ink-soft">
                        {icon}
                    </span>
                })}
            </div>
            <div class="flex flex-col gap-1.5">
                <p class="flex items-baseline gap-1.5 whitespace-nowrap">
                    <span class=format!("sl-kpi-value text-[30px] font-semibold leading-none tabular-nums tracking-[-0.03em] {}", tone.text_class())>
                        {value}
                    </span>
                    {(!unit.is_empty()).then(|| view! {
                        <span class="sl-kpi-unit shrink-0 text-[12px] text-ink-faint">{unit}</span>
                    })}
                </p>
                {(!delta.is_empty()).then(|| view! {
                    <p class=format!("sl-kpi-delta text-[12px] font-medium leading-4 {delta_class}")>{delta}</p>
                })}
                {rail}
            </div>
            {spark}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_row_picks_explicit_headline_over_first() {
        let stats = vec![
            Stat::new("Đơn hôm nay", "41"),
            Stat::new("Đang mở", "128").headline(true),
            Stat::new("Doanh thu", "84,2tr"),
        ];
        assert_eq!(headline_index(&stats), Some(1));
    }

    #[test]
    fn stat_row_falls_back_to_first_stat() {
        // Quy tắc 1 số lớn / màn hình: nếu caller không chọn, số đầu tiên là
        // số lớn — dashboard luôn có câu trả lời ở vị trí đầu.
        let stats = vec![Stat::new("Tổng đơn", "128"), Stat::new("Đang giao", "12")];
        assert_eq!(headline_index(&stats), Some(0));
    }

    #[test]
    fn stat_row_empty_has_no_headline() {
        assert_eq!(headline_index(&[]), None);
    }

    #[test]
    fn bar_series_keeps_small_values_visible() {
        // Biểu đồ độ lớn: cột 1 trong dãy toàn số lớn vẫn phải > 0,
        // nếu không nó biến mất khỏi biểu đồ dù có dữ liệu.
        let points = vec![
            ("07".to_string(), 200.0),
            ("10".to_string(), 1.0),
            ("11".to_string(), 1.0),
        ];
        let norm = bar_series_normalized(&points);
        assert!(norm[1] > 0.0, "cột nhỏ bị kéo về 0");
        assert!(norm[2] > 0.0, "cột nhỏ bị kéo về 0");
        assert!((norm[1] - 0.005).abs() < 1e-6);
    }

    #[test]
    fn bar_series_all_equal_values_fill_the_chart() {
        let points = vec![("a".to_string(), 3.0), ("b".to_string(), 3.0)];
        let norm = bar_series_normalized(&points);
        assert_eq!(norm, vec![1.0, 1.0]);
    }

    #[test]
    fn bar_series_normalized_max_maps_to_one() {
        let points = vec![
            ("T2".to_string(), 10.0),
            ("T3".to_string(), 30.0),
            ("T4".to_string(), 20.0),
        ];
        let norm = bar_series_normalized(&points);
        assert_eq!(norm.len(), 3);
        assert_eq!(norm[1], 1.0);
        assert!(norm[0] < norm[2] && norm[2] < norm[1]);
    }

    #[test]
    fn bar_series_normalized_handles_empty_and_non_positive_max() {
        assert!(bar_series_normalized(&[]).is_empty());
        let points = vec![("A".to_string(), -5.0), ("B".to_string(), -2.0)];
        assert_eq!(bar_series_normalized(&points), vec![0.0, 0.0]);
    }

    #[test]
    fn progress_rail_clamps_to_zero_to_hundred() {
        // Quy tắc clamp của rail: value > max → 100%, max ≤ 0 → 0%.
        assert_eq!(progress_pct(150.0, 100.0), 100.0);
        assert_eq!(progress_pct(50.0, 100.0), 50.0);
        assert_eq!(progress_pct(-5.0, 100.0), 0.0);
        assert_eq!(progress_pct(10.0, 0.0), 0.0);
        assert_eq!(progress_pct(10.0, -3.0), 0.0);
    }
}
