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
        "DELIVERED" => StatusTone::Success,
        "FAILED" | "RETURNED" | "CANCELLED" => StatusTone::Danger,
        "RETURN_REQUESTED" => StatusTone::Warning,
        "IN_TRANSIT" | "OUT_FOR_DELIVERY" => StatusTone::Info,
        "PICKING" | "PACKED" | "PENDING_PICKUP" => StatusTone::Warning,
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
        _ => "Không xác định",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
