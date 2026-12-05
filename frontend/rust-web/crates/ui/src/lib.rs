//! Editorial primitives dùng chung cho 4 portal.
//!
//! Port từ `packages/ui-kit` + `packages/ui-components`, giữ nguyên chuỗi class
//! Tailwind. Bố cục và màu theo `tasks/design-language.md`:
//! paper `#f6f9f6` · ink `#0c0f0e` · teal `#3f6f63`, tỉ lệ 60/30/10.

pub mod controls;
pub mod editorial;
pub mod table;
pub mod toast;
pub mod tone;

pub use controls::{Button, ButtonVariant, Input, Modal, Select};
pub use editorial::{
    EditorialMetric, EditorialPageHeader, EditorialSection, EmptyNote, MetricBand, StatusLabel,
};
pub use table::{paginate, Column, Pagination, Table, TableState};
pub use toast::{toast_tone, ToastHost, ToastItem, Toasts};
pub use tone::{order_status_label, order_status_tone, MetricTone, StatusTone};
