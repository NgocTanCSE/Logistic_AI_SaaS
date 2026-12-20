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

//! Nền tảng thị giác dùng chung: chấm trạng thái, màu theo tone.
//!
//! Tỉ lệ 60/30/10 (xem `tasks/design-language.md`):
//! paper `#f6f9f6` · ink `#0c0f0e` · teal `#3f6f63`.
//! Đất nung `#a6483a` chỉ dành cho lỗi.

/// Tone của nhãn trạng thái và chỉ số.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StatusTone {
    #[default]
    Neutral,
    Success,
    Warning,
    Danger,
    Info,
}

impl StatusTone {
    /// Màu chấm 6px. Không dùng icon: trạng thái = chấm + chữ.
    pub fn dot_class(self) -> &'static str {
        match self {
            Self::Neutral => "bg-ink-faint",
            Self::Success => "bg-success",
            Self::Warning => "bg-warning",
            Self::Danger => "bg-danger",
            Self::Info => "bg-accent",
        }
    }

    pub fn text_class(self) -> &'static str {
        match self {
            Self::Neutral => "text-ink-soft",
            Self::Success => "text-success",
            Self::Warning => "text-warning",
            Self::Danger => "text-danger",
            Self::Info => "text-accent",
        }
    }

    /// Chip nền tint: dùng cho nhãn cần nổi hơn chấm trơn.
    pub fn chip_class(self) -> &'static str {
        match self {
            Self::Neutral => "bg-surface-alt text-ink-soft",
            Self::Success => "bg-accent-soft text-accent",
            Self::Warning => "bg-rose-100 text-warning",
            Self::Danger => "bg-rose-100 text-danger",
            Self::Info => "bg-accent-soft text-accent",
        }
    }

    /// Lớp viền cho `PartialBanner` (gạch 2px bên trái, không nền đậm).
    pub fn border_class(self) -> &'static str {
        match self {
            Self::Neutral => "border-ink-faint",
            Self::Success => "border-success",
            Self::Warning => "border-warning",
            Self::Danger => "border-danger",
            Self::Info => "border-accent",
        }
    }
}

/// Tone của một chỉ số trong `MetricBand`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MetricTone {
    #[default]
    Default,
    Warning,
    Danger,
    Success,
}

impl MetricTone {
    pub fn text_class(self) -> &'static str {
        match self {
            Self::Default => "text-ink",
            Self::Warning => "text-warning",
            Self::Danger => "text-danger",
            Self::Success => "text-success",
        }
    }
}

/// Tone suy ra từ chuỗi trạng thái đơn hàng của backend.
///
/// Giữ đúng 12 trạng thái trong `AGENTS.md` §4. Trạng thái lạ ⇒ Neutral, để
/// thêm trạng thái mới ở backend không làm UI vỡ.
pub fn order_status_tone(status: &str) -> StatusTone {
    match status {
        "DELIVERED" | "COMPLETED" => StatusTone::Success,
        "FAILED" | "RETURNED" | "CANCELLED" => StatusTone::Danger,
        "RETURN_REQUESTED" => StatusTone::Warning,
        // Trạng thái chuyến: đang chạy là "đang trên đường" như IN_TRANSIT.
        "IN_TRANSIT" | "OUT_FOR_DELIVERY" | "IN_PROGRESS" | "DISPATCHED" | "ARRIVED" => {
            StatusTone::Info
        }
        "PICKING" | "PACKED" | "PENDING_PICKUP" => StatusTone::Warning,
        "PLANNED" | "SCHEDULED" | "DRAFT" | "PENDING" | "NEW" | "UNASSIGNED" => StatusTone::Neutral,
        // Tài xế / phương tiện.
        "AVAILABLE" | "ACTIVE" => StatusTone::Success,
        "ON_TRIP" | "IN_USE" => StatusTone::Info,
        "OFF_DUTY" | "MAINTENANCE" | "LOW_STOCK" => StatusTone::Warning,
        "OFFLINE" | "INACTIVE" | "OUT_OF_STOCK" => StatusTone::Danger,
        _ => StatusTone::Neutral,
    }
}

/// Nhãn tiếng Việt của trạng thái đơn.
pub fn order_status_label(status: &str) -> &'static str {
    match status {
        "NEW" => "Mới",
        "UNASSIGNED" => "Chưa gán chuyến",
        "PENDING_PICKUP" => "Chờ lấy hàng",
        "PICKING" => "Đang soạn",
        "PACKED" => "Đã đóng gói",
        "IN_TRANSIT" => "Đang vận chuyển",
        "OUT_FOR_DELIVERY" => "Đang giao",
        "DELIVERED" => "Đã giao",
        "FAILED" => "Giao thất bại",
        "RETURN_REQUESTED" => "Yêu cầu trả",
        "RETURNED" => "Đã trả hàng",
        "CANCELLED" => "Đã huỷ",
        // Trạng thái chuyến (TRP-xxxx) và điểm dừng.
        "PLANNED" => "Đã lên kế hoạch",
        "SCHEDULED" => "Đã lên lịch",
        "DRAFT" => "Bản nháp",
        "DISPATCHED" => "Đã điều phối",
        "IN_PROGRESS" => "Đang chạy",
        "COMPLETED" => "Đã hoàn thành",
        "PENDING" => "Chờ xử lý",
        "ARRIVED" => "Đã tới điểm",
        // Trạng thái tài xế / phương tiện / tồn kho.
        "AVAILABLE" => "Sẵn sàng",
        "ON_TRIP" => "Đang chạy chuyến",
        "OFF_DUTY" => "Nghỉ ca",
        "OFFLINE" => "Ngoại tuyến",
        "ACTIVE" => "Đang hoạt động",
        "INACTIVE" => "Ngừng hoạt động",
        "IN_USE" => "Đang sử dụng",
        "MAINTENANCE" => "Bảo trì",
        "LOW_STOCK" => "Sắp hết",
        "OUT_OF_STOCK" => "Hết hàng",
        _ => "Không xác định",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Trạng thái chuyến/tài xế không được rơi về "Không xác định": app tài xế
    /// hiển thị nhãn này trực tiếp cho người dùng.
    #[test]
    fn trip_and_driver_statuses_have_labels() {
        for status in [
            "PLANNED",
            "SCHEDULED",
            "DRAFT",
            "DISPATCHED",
            "IN_PROGRESS",
            "COMPLETED",
            "PENDING",
            "ARRIVED",
            "AVAILABLE",
            "ON_TRIP",
            "OFF_DUTY",
            "OFFLINE",
            "ACTIVE",
            "INACTIVE",
            "IN_USE",
            "MAINTENANCE",
            "LOW_STOCK",
            "OUT_OF_STOCK",
        ] {
            assert_ne!(
                order_status_label(status),
                "Không xác định",
                "thiếu nhãn cho trạng thái {status}"
            );
        }
    }

    #[test]
    fn trip_status_tone_is_not_neutral_when_running() {
        assert_eq!(order_status_tone("IN_PROGRESS"), StatusTone::Info);
        assert_eq!(order_status_tone("COMPLETED"), StatusTone::Success);
    }

    #[test]
    fn status_tone_covers_all_twelve_order_states() {
        let cases = [
            ("NEW", StatusTone::Neutral),
            ("UNASSIGNED", StatusTone::Neutral),
            ("PENDING_PICKUP", StatusTone::Warning),
            ("PICKING", StatusTone::Warning),
            ("PACKED", StatusTone::Warning),
            ("IN_TRANSIT", StatusTone::Info),
            ("OUT_FOR_DELIVERY", StatusTone::Info),
            ("DELIVERED", StatusTone::Success),
            ("FAILED", StatusTone::Danger),
            ("RETURN_REQUESTED", StatusTone::Warning),
            ("RETURNED", StatusTone::Danger),
            ("CANCELLED", StatusTone::Danger),
        ];
        for (status, expected) in cases {
            assert_eq!(order_status_tone(status), expected, "trạng thái {status}");
        }
    }

    #[test]
    fn unknown_status_falls_back_to_neutral() {
        assert_eq!(order_status_tone("SOMETHING_NEW"), StatusTone::Neutral);
        assert_eq!(order_status_label("SOMETHING_NEW"), "Không xác định");
        assert_eq!(order_status_tone(""), StatusTone::Neutral);
    }

    #[test]
    fn every_known_status_has_a_vietnamese_label() {
        for status in [
            "NEW",
            "UNASSIGNED",
            "PENDING_PICKUP",
            "PICKING",
            "PACKED",
            "IN_TRANSIT",
            "OUT_FOR_DELIVERY",
            "DELIVERED",
            "FAILED",
            "RETURN_REQUESTED",
            "RETURNED",
            "CANCELLED",
        ] {
            let label = order_status_label(status);
            assert_ne!(label, "Không xác định", "{status} phải có nhãn");
            assert!(!label.is_empty());
        }
    }
}
