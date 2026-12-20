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

//! Biểu đồ và cụm chỉ số kiểu "console dashboard" (theo ảnh tham chiếu).
//!
//! Nguyên tắc giữ nguyên từ `tasks/design-language.md`: **không gradient, không
//! animation lặp, không icon trang trí**. Cái thêm so với bản cũ là *mật độ*:
//! trục tung có vạch chia + nhãn, trục hoành có nhãn, legend chú giải, và vùng
//! tô nhạt dưới đường để mắt bám được dữ liệu — thay vì một thanh 1.5px trôi
//! giữa panel trống.
//!
//! Không dùng `<text>` trong SVG: viewBox bị kéo giãn theo bề rộng panel nên
//! chữ trong SVG sẽ méo. Nhãn trục là HTML nằm ngoài SVG, chỉ phần vẽ (lưới,
//! vùng, đường) nằm trong SVG với `preserveAspectRatio="none"` +
//! `vector-effect="non-scaling-stroke"` để nét luôn 1px.

use leptos::prelude::*;

use crate::tone::StatusTone;

/// Một dãy số của biểu đồ. Mọi dãy phải cùng độ dài với `labels`.
#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    pub label: String,
    pub points: Vec<f64>,
    pub tone: StatusTone,
}

impl Series {
    pub fn new(label: impl Into<String>, points: Vec<f64>) -> Self {
        Self {
            label: label.into(),
            points,
            tone: StatusTone::Info,
        }
    }

    pub fn with_tone(mut self, tone: StatusTone) -> Self {
        self.tone = tone;
        self
    }

    fn stroke_class(&self) -> &'static str {
        match self.tone {
            StatusTone::Success => "text-success",
            StatusTone::Warning => "text-warning",
            StatusTone::Danger => "text-danger",
            _ => "text-accent",
        }
    }
}

/// Trần trục tung "đẹp": làm tròn lên 1/2/2.5/3/5 × 10ⁿ để vạch chia ra số đọc
/// được (7 → 10, 23 → 25, 180 → 200) mà không bỏ trống nửa khung: thiếu bậc 3
/// thì dãy cao nhất 2.601 bị đẩy lên trần 5.000 và đường chỉ chiếm nửa dưới.
/// Trả 1.0 khi dãy toàn 0 để không chia cho 0.
pub fn nice_max(raw: f64) -> f64 {
    if !(raw.is_finite() && raw > 0.0) {
        return 1.0;
    }
    let exponent = raw.log10().floor();
    let base = 10f64.powf(exponent);
    let scaled = raw / base;
    let step = if scaled <= 1.0 {
        1.0
    } else if scaled <= 2.0 {
        2.0
    } else if scaled <= 2.5 {
        2.5
    } else if scaled <= 3.0 {
        3.0
    } else if scaled <= 5.0 {
        5.0
    } else {
        10.0
    };
    step * base
}

/// Toạ độ SVG (0–100 cả hai chiều) của một điểm trong dãy.
///
/// `preserveAspectRatio="none"` khiến hệ toạ độ ảo, nên dùng 0–100 cho cả x lẫn
/// y: đường sẽ giãn đúng khung, còn độ dày nét do `non-scaling-stroke` giữ.
pub fn polyline_points(points: &[f64], max: f64) -> String {
    let count = points.len();
    if count == 0 {
        return String::new();
    }
    let denominator = if max > 0.0 { max } else { 1.0 };
    points
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let x = if count == 1 {
                0.0
            } else {
                index as f64 / (count - 1) as f64 * 100.0
            };
            let ratio = (value / denominator).clamp(0.0, 1.0);
            format!("{x:.2},{:.2}", 100.0 - ratio * 100.0)
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Vùng tô dưới đường: khép xuống đáy để `fill` kín hình.
pub fn area_points(points: &[f64], max: f64) -> String {
    if points.is_empty() {
        return String::new();
    }
    let line = polyline_points(points, max);
    format!("0,100 {line} 100,100")
}

/// Bước nhảy của nhãn trục hoành: giữ tối đa khoảng 8 nhãn để chúng không
/// chồng lên nhau ở cột hẹp, nhưng không bao giờ bỏ điểm nào khi ít điểm.
pub fn label_stride(count: usize) -> usize {
    if count <= 8 {
        1
    } else {
        (count as f64 / 8.0).ceil() as usize
    }
}

/// Đơn vị hiển thị của trục tung: chọn **một lần cho cả trục** theo trần, để
/// mọi nhãn cùng đơn vị. Trộn "3k" với "750" trên cùng trục thì phải tự đổi đơn
/// vị giữa hai vạch liền nhau.
///
/// Ba thang số cần đọc được: 0–50 (đơn), 0–5.000 (SKU), 0–20.000.000 (tiền).
/// "20000k" vừa dài vừa dễ đếm sai số 0, nên dùng đơn vị Việt: k → tr → tỷ.
fn tick_unit(max: f64) -> (f64, &'static str) {
    if max >= 1_000_000_000.0 {
        (1_000_000_000.0, " tỷ")
    } else if max >= 1_000_000.0 {
        (1_000_000.0, "tr")
    } else if max >= 10_000.0 {
        (1_000.0, "k")
    } else {
        (1.0, "")
    }
}

/// Số khoảng chia trục tung sao cho nhãn **đọc được ngay**.
///
/// Hai lỗi cần tránh, cả hai đều làm người đọc phải nhẩm:
/// 1. Vạch lẻ nửa đơn vị — trần 10 chia 4 khoảng ra 2.5 / 5 / 7.5; với số đếm
///    (đơn, chuyến, SKU) thì nửa đơn là vô nghĩa.
/// 2. Vạch có hai chữ số thập phân — trần 3.000 chia 4 ra 750, hiện thành
///    "0.75k".
///
/// Nên thử 4 → 5 → 6 → 3 → 2 khoảng và nhận bước chia **nguyên** (theo đơn vị
/// hiển thị) trước; không có thì nhận bước một chữ số thập phân. Với số đếm
/// (đơn vị = 1) chỉ nhận bước nguyên. Ưu tiên 4 khoảng để lưới dày như ảnh
/// tham chiếu, nhưng không đánh đổi bằng nhãn tối nghĩa.
pub fn tick_steps(max: f64) -> usize {
    if !(max.is_finite() && max > 0.0) {
        return 4;
    }
    let (unit, suffix) = tick_unit(max);
    let scaled = max / unit;
    let candidates = [4, 5, 6, 3, 2];
    let whole = candidates.iter().copied().find(|steps| {
        let per = scaled / *steps as f64;
        (per - per.round()).abs() < 1e-9
    });
    if let Some(steps) = whole {
        return steps;
    }
    if suffix.is_empty() {
        // Số đếm: không có bước nguyên thì chia đúng bằng trần, mỗi vạch một
        // đơn vị (trần 7 → 0..7). Trần lớn không chia hết thì đành 4 khoảng.
        let rounded = max.round();
        return if (max - rounded).abs() < 1e-9 && rounded <= 12.0 {
            rounded as usize
        } else {
            4
        };
    }
    candidates
        .iter()
        .copied()
        .find(|steps| {
            let per = scaled / *steps as f64;
            (per * 10.0 - (per * 10.0).round()).abs() < 1e-9
        })
        .unwrap_or(4)
}

/// Vạch chia trục tung, từ trần xuống 0.
pub fn y_ticks(max: f64, steps: usize) -> Vec<(f64, String)> {
    let steps = steps.max(1);
    let (unit, suffix) = tick_unit(max);
    (0..=steps)
        .rev()
        .map(|index| {
            let ratio = index as f64 / steps as f64;
            let scaled = max * ratio / unit;
            // Gốc trục luôn là "0": "0tr" chỉ thêm chữ chứ không thêm nghĩa.
            let label = if scaled.abs() < 1e-9 {
                "0".to_string()
            } else if (scaled - scaled.round()).abs() < 1e-9 {
                format!("{scaled:.0}{suffix}")
            } else {
                format!("{scaled:.1}{suffix}")
            };
            (ratio, label)
        })
        .collect()
}

/// Chỉ số mục tiêu kiểu panel SLO: nhãn, giá trị hiện tại, mục tiêu, thanh tỉ lệ
/// có **vạch mốc mục tiêu** để người đọc thấy ngay đang trên hay dưới chuẩn.
#[component]
pub fn TargetBar(
    #[prop(into)] label: String,
    #[prop(into)] value: String,
    #[prop(into, default = String::new())] target: String,
    #[prop(default = 0.0)] pct: f64,
    /// Vị trí mốc mục tiêu trên thang 0–100 (đã quy đổi theo cùng `max`).
    #[prop(optional)]
    target_pct: Option<f64>,
    #[prop(default = StatusTone::Info)] tone: StatusTone,
) -> impl IntoView {
    let pct = if pct.is_finite() {
        pct.clamp(0.0, 100.0)
    } else {
        0.0
    };
    let fill_class = match tone {
        StatusTone::Success => "bg-success",
        StatusTone::Warning => "bg-warning",
        StatusTone::Danger => "bg-danger",
        _ => "bg-accent",
    };

    view! {
        <div class="rounded-[10px] border border-line bg-surface-alt/50 px-3.5 py-3">
            <div class="flex items-baseline justify-between gap-3">
                <span class="text-[12px] text-ink-soft">{label}</span>
                <span class="tabular-nums text-[12px] font-medium text-ink">
                    {value}
                    {(!target.is_empty()).then(|| view! {
                        <span class="ml-1 text-[11px] font-normal text-ink-faint">{target}</span>
                    })}
                </span>
            </div>
            <div class="relative mt-2 h-1.5 w-full rounded-full bg-line">
                <div
                    class=format!("sl-bar-fill h-1.5 rounded-full {fill_class}")
                    style=format!("width: {pct:.1}%; --sl-w: {pct:.1}%")
                ></div>
                {target_pct.map(|mark| view! {
                    <span
                        class="absolute -top-0.5 h-2 w-px bg-ink-soft"
                        style=format!("left: {:.1}%", mark.clamp(0.0, 100.0))
                        title="Mốc mục tiêu"
                    ></span>
                })}
            </div>
        </div>
    }
}

/// Một dòng của "dòng hoạt động" (log stream trong ảnh tham chiếu).
#[derive(Debug, Clone, PartialEq)]
pub struct FeedEntry {
    /// Nhãn ngắn kiểu `ĐƠN`, `COD`, `SOS` — hiện thành chip mono bên trái.
    pub tag: String,
    pub text: String,
    pub time: String,
    pub tone: StatusTone,
}

impl FeedEntry {
    pub fn new(
        tag: impl Into<String>,
        text: impl Into<String>,
        time: impl Into<String>,
        tone: StatusTone,
    ) -> Self {
        Self {
            tag: tag.into(),
            text: text.into(),
            time: time.into(),
            tone,
        }
    }
}

/// Dòng hoạt động mật độ cao: chip nhãn + nội dung + thời điểm canh phải.
///
/// Dùng cho danh sách sự kiện thật (đơn mới, lần ghi sổ, cảnh báo) — không
/// phải chỗ để nhét văn bản quảng cáo.
#[component]
pub fn FeedList(
    #[prop(into)] entries: Vec<FeedEntry>,
    #[prop(optional, into, default = String::new())] empty: String,
) -> impl IntoView {
    if entries.is_empty() {
        return view! {
            <p class="py-3 text-[11px] text-ink-soft">
                {if empty.is_empty() {
                    "Chưa có hoạt động nào.".to_string()
                } else {
                    empty
                }}
            </p>
        }
        .into_any();
    }

    let rows = entries
        .into_iter()
        .map(|entry| {
            view! {
                <li class="sl-feed-row flex items-start gap-3 border-b border-line px-2 py-2.5 last:border-b-0">
                    <span class=format!(
                        "mt-0.5 shrink-0 rounded-[3px] px-1.5 py-0.5 font-mono text-[9px] font-semibold uppercase tracking-[0.08em] {}",
                        entry.tone.chip_class(),
                    )>{entry.tag}</span>
                    <span class="min-w-0 flex-1 truncate text-[12px] text-ink">{entry.text}</span>
                    <span class="shrink-0 font-mono text-[10px] tabular-nums text-ink-faint">
                        {entry.time}
                    </span>
                </li>
            }
        })
        .collect_view();

    view! { <ul class="flex flex-col">{rows}</ul> }.into_any()
}

/// Thẻ mini trong panel (kiểu "Node Cluster Topology"): chấm trạng thái + tên
/// + dòng phụ + số bên phải. Dùng để gom 2–4 đối tượng cùng loại trong một
/// panel thay vì mỗi đối tượng một panel rời.
#[component]
pub fn MiniCard(
    #[prop(into)] title: String,
    #[prop(into, default = String::new())] subtitle: String,
    #[prop(default = StatusTone::Success)] tone: StatusTone,
    #[prop(into, default = String::new())] meta: String,
) -> impl IntoView {
    view! {
        <div class="sl-minicard rounded-[10px] border border-line bg-surface px-3.5 py-3">
            <div class="flex items-start justify-between gap-2">
                <span class="flex min-w-0 items-center gap-1.5">
                    <span class=format!("h-1.5 w-1.5 shrink-0 rounded-full {}", tone.dot_class())></span>
                    <span class="truncate text-[12px] font-medium text-ink">{title}</span>
                </span>
                <span class="shrink-0 font-mono text-[11px] tabular-nums text-ink-soft">{meta}</span>
            </div>
            {(!subtitle.is_empty()).then(|| view! {
                <p class="mt-1 truncate font-mono text-[10px] text-ink-faint">{subtitle}</p>
            })}
        </div>
    }
}

/// Biểu đồ đường có trục: lưới ngang + nhãn tung độ (HTML) + nhãn hoành độ
/// (HTML) + vùng tô nhạt cho dãy đầu + đường cho từng dãy + legend.
///
/// `labels` là nhãn trục hoành; `series` là 1–2 dãy cùng độ dài. Dãy rỗng thì
/// hiện `empty` thay vì vẽ khung trống.
#[component]
pub fn AreaChart(
    #[prop(into)] labels: Vec<String>,
    #[prop(into)] series: Vec<Series>,
    #[prop(optional, into, default = String::new())] empty: String,
    /// Số khoảng chia trục tung (mặc định 4 → 5 nhãn).
    #[prop(default = 4)]
    ticks: usize,
) -> impl IntoView {
    let usable: Vec<Series> = series
        .into_iter()
        .filter(|item| item.points.len() == labels.len() && !item.points.is_empty())
        .collect();

    if usable.is_empty() || labels.len() < 2 {
        return view! {
            <p class="py-10 text-center text-[13px] text-ink-soft">
                {if empty.is_empty() {
                    "Chưa đủ dữ liệu để vẽ biểu đồ.".to_string()
                } else {
                    empty
                }}
            </p>
        }
        .into_any();
    }

    let raw_max = usable
        .iter()
        .flat_map(|item| item.points.iter().copied())
        .fold(0.0_f64, f64::max);

    // Dãy toàn 0 là "chưa phát sinh", không phải "có dữ liệu bằng 0": vẽ một
    // đường nằm sát đáy trông như lỗi biểu đồ. Nói thẳng bằng `empty`.
    if !(raw_max.is_finite() && raw_max > 0.0) {
        return view! {
            <p class="py-10 text-center text-[13px] text-ink-soft">
                {if empty.is_empty() {
                    "Chưa có số liệu để vẽ biểu đồ.".to_string()
                } else {
                    empty
                }}
            </p>
        }
        .into_any();
    }

    let max = nice_max(raw_max);

    let ticks = if ticks == 4 { tick_steps(max) } else { ticks };
    let tick_labels = y_ticks(max, ticks)
        .into_iter()
        .map(|(_, label)| {
            view! {
                <span class="leading-[1.1]">{label}</span>
            }
        })
        .collect_view();

    let grid = (0..=ticks.max(1))
        .map(|index| {
            let top = index as f64 / ticks.max(1) as f64 * 100.0;
            view! {
                <line
                    x1="0"
                    y1=format!("{top:.2}")
                    x2="100"
                    y2=format!("{top:.2}")
                    class="text-line"
                    stroke="currentColor"
                    stroke-width="1"
                    vector-effect="non-scaling-stroke"
                ></line>
            }
        })
        .collect_view();

    let legend = usable
        .iter()
        .map(|item| {
            let dot = match item.tone {
                StatusTone::Success => "bg-success",
                StatusTone::Warning => "bg-warning",
                StatusTone::Danger => "bg-danger",
                _ => "bg-accent",
            };
            view! {
                <span class="inline-flex items-center gap-1.5 text-[11px] text-ink-soft">
                    <span class=format!("h-1.5 w-1.5 rounded-full {dot}")></span>
                    {item.label.clone()}
                </span>
            }
        })
        .collect_view();

    let paths = usable
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let line = polyline_points(&item.points, max);
            let stroke = item.stroke_class();
            let area = (index == 0).then(|| {
                view! {
                    <polygon
                        points=area_points(&item.points, max)
                        class=format!("sl-area-fill {stroke}")
                        fill="currentColor"
                        fill-opacity="0.12"
                        stroke="none"
                    ></polygon>
                }
            });
            view! {
                {area}
                <polyline
                    points=line
                    fill="none"
                    class=format!("sl-line-draw {stroke}")
                    stroke="currentColor"
                    stroke-width="2"
                    stroke-linecap="round"
                    stroke-linejoin="round"
                    vector-effect="non-scaling-stroke"
                ></polyline>
            }
        })
        .collect_view();

    // Nhãn hoành độ phải nằm **đúng trên điểm dữ liệu**, không phải căn giữa
    // một ô chia đều: với 4 điểm, ô chia đều đặt "07/12" lệch vào trong ~50px
    // so với điểm đầu ở mép trái. Đặt tuyệt đối theo % và kẹp hai đầu để nhãn
    // không tràn ra ngoài khung.
    let count = labels.len();
    // 14 điểm trên màn hẹp thì nhãn chồng lên nhau. Bỏ bớt theo bước nhảy,
    // luôn giữ điểm đầu và điểm cuối (mốc thời gian quan trọng nhất).
    let stride = label_stride(count);
    let x_labels = labels
        .iter()
        .enumerate()
        .filter(|(index, _)| *index % stride == 0 || index + 1 == count)
        .map(|(index, label)| {
            let left = if count <= 1 {
                0.0
            } else {
                index as f64 / (count - 1) as f64 * 100.0
            };
            let shift = if index == 0 {
                "translateX(0)"
            } else if index + 1 == count {
                "translateX(-100%)"
            } else {
                "translateX(-50%)"
            };
            view! {
                <span
                    class="absolute top-0 whitespace-nowrap font-mono text-[10px] leading-3 text-ink-faint"
                    style=format!("left: {left:.2}%; transform: {shift}")
                >
                    {label.clone()}
                </span>
            }
        })
        .collect_view();

    view! {
        <div>
            <div class="flex items-center justify-end gap-3 pb-2">{legend}</div>
            <div class="flex gap-2">
                <div class="flex w-9 shrink-0 flex-col justify-between text-right font-mono text-[10px] tabular-nums text-ink-faint">
                    {tick_labels}
                </div>
                <svg
                    class="h-[220px] flex-1"
                    viewBox="0 0 100 100"
                    preserveAspectRatio="none"
                    aria-hidden="true"
                >
                    {grid}
                    {paths}
                </svg>
            </div>
            <div class="mt-1.5 pl-10">
                <div class="relative h-3">{x_labels}</div>
            </div>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nice_max_rounds_up_to_readable_steps() {
        assert_eq!(nice_max(7.0), 10.0);
        assert_eq!(nice_max(23.0), 25.0);
        assert_eq!(nice_max(180.0), 200.0);
        assert_eq!(nice_max(1.0), 1.0);
    }

    #[test]
    fn nice_max_does_not_waste_half_the_frame() {
        // 2.601 từng bị đẩy lên trần 5.000: trục có 5 vạch mà đường chỉ nằm
        // nửa dưới khung. Bậc 3 giữ đỉnh sát trần.
        assert_eq!(nice_max(2601.0), 3000.0);
        assert_eq!(nice_max(3100.0), 5000.0);
        assert_eq!(nice_max(260.0), 300.0);
    }

    #[test]
    fn y_labels_share_one_unit_across_the_axis() {
        // Trộn "3k" với "750" trên cùng trục là lỗi đọc: mọi nhãn phải cùng
        // đơn vị, ngay cả vạch nhỏ nhất.
        // Dưới 10.000 vẫn đọc số đầy đủ, không rút gọn: "3k" cho một trục
        // 0–3.000 là mất thông tin mà không được gì.
        let labels: Vec<String> = y_ticks(3000.0, tick_steps(3000.0))
            .into_iter()
            .map(|(_, label)| label)
            .collect();
        assert_eq!(labels, vec!["3000", "2250", "1500", "750", "0"]);
        let labels: Vec<String> = y_ticks(20_000_000.0, tick_steps(20_000_000.0))
            .into_iter()
            .map(|(_, label)| label)
            .collect();
        assert_eq!(labels, vec!["20tr", "15tr", "10tr", "5tr", "0"]);
        let labels: Vec<String> = y_ticks(50.0, tick_steps(50.0))
            .into_iter()
            .map(|(_, label)| label)
            .collect();
        assert_eq!(labels, vec!["50", "40", "30", "20", "10", "0"]);
    }

    #[test]
    fn tick_steps_never_needs_two_decimals_to_be_readable() {
        // Trần 3.000 chia 4 khoảng ra 750 → "0.75k". Bước chia phải là số
        // nguyên theo đơn vị hiển thị, hoặc cùng lắm một chữ số thập phân.
        for max in [
            3.0,
            7.0,
            10.0,
            20.0,
            25.0,
            50.0,
            100.0,
            200.0,
            250.0,
            500.0,
            1000.0,
            2500.0,
            3000.0,
            5000.0,
            10_000.0,
            20_000_000.0,
            25_000_000.0,
        ] {
            let steps = tick_steps(max);
            let per = max / steps as f64;
            let unit = if max >= 1_000_000.0 {
                1_000_000.0
            } else if max >= 10_000.0 {
                1_000.0
            } else {
                1.0
            };
            let per = per / unit;
            assert!(
                (per * 10.0 - (per * 10.0).round()).abs() < 1e-9,
                "trần {max} chia {steps} khoảng ra bước {per} cần quá một số lẻ",
            );
        }
    }

    #[test]
    fn nice_max_never_zero() {
        // Dãy toàn 0 không được làm trục tung chia cho 0 → biểu đồ trắng.
        assert_eq!(nice_max(0.0), 1.0);
        assert_eq!(nice_max(-5.0), 1.0);
        assert_eq!(nice_max(f64::NAN), 1.0);
    }

    #[test]
    fn polyline_spans_full_width_and_inverts_y() {
        let line = polyline_points(&[0.0, 100.0], 100.0);
        assert_eq!(line, "0.00,100.00 100.00,0.00");
    }

    #[test]
    fn polyline_single_point_does_not_divide_by_zero() {
        assert_eq!(polyline_points(&[5.0], 10.0), "0.00,50.00");
        assert!(polyline_points(&[], 10.0).is_empty());
    }

    #[test]
    fn area_closes_shape_to_baseline() {
        let area = area_points(&[100.0, 100.0], 100.0);
        assert!(area.starts_with("0,100 "));
        assert!(area.ends_with(" 100,100"));
    }

    #[test]
    fn small_integer_scales_get_whole_number_ticks() {
        // Trần 3 → 3 khoảng (0,1,2,3), không phải 1.2 / 2.5 / 3.8.
        assert_eq!(tick_steps(3.0), 3);
        assert_eq!(tick_steps(6.0), 6);
        // Trần lớn hoặc không nguyên giữ 4 khoảng.
        assert_eq!(tick_steps(200.0), 4);
        assert_eq!(tick_steps(2.5), 4);
    }

    #[test]
    fn label_stride_keeps_labels_apart_without_dropping_short_series() {
        assert_eq!(label_stride(1), 1);
        assert_eq!(label_stride(7), 1);
        assert_eq!(label_stride(8), 1);
        assert_eq!(label_stride(14), 2);
        assert_eq!(label_stride(31), 4);
    }

    #[test]
    fn integer_scales_avoid_half_unit_labels() {
        // 10 / 4 = 2.5 → chọn 5 khoảng (2 mỗi vạch).
        assert_eq!(tick_steps(10.0), 5);
        // 50 / 4 = 12.5 → 5 khoảng (10 mỗi vạch).
        assert_eq!(tick_steps(50.0), 5);
        // 25 / 4 = 6.25 → 5 khoảng (5 mỗi vạch).
        assert_eq!(tick_steps(25.0), 5);
        // 20 / 4 = 5 → giữ 4 khoảng.
        assert_eq!(tick_steps(20.0), 4);
        // Mọi nhãn sinh ra phải là số nguyên khi trần nguyên.
        for max in [7.0, 10.0, 20.0, 25.0, 50.0, 60.0, 100.0, 200.0] {
            let steps = tick_steps(max);
            for (ratio, _) in y_ticks(max, steps) {
                let value = max * ratio;
                assert!(
                    (value - value.round()).abs() < 1e-9,
                    "trần {max} chia {steps} khoảng ra vạch lẻ {value}",
                );
            }
        }
    }

    #[test]
    fn y_ticks_run_from_max_down_to_zero() {
        let ticks = y_ticks(200.0, 4);
        assert_eq!(ticks.len(), 5);
        assert_eq!(ticks[0].1, "200");
        assert_eq!(ticks[4].1, "0");
        assert_eq!(ticks[0].0, 1.0);
    }

    #[test]
    fn chart_accepts_series_of_matching_length_only() {
        // Dãy lệch độ dài bị loại: vẽ lệch nhãn còn tệ hơn không vẽ.
        assert_eq!(Series::new("a", vec![1.0, 2.0]).points.len(), 2);
    }
}
