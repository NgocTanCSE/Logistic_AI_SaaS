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

//! Editorial primitives dùng chung cho 4 portal.
//!
//! Port từ UI kit của bản Next cũ (đã xoá), giữ nguyên chuỗi class
//! Tailwind. Bố cục và màu theo `tasks/design-language.md`:
//! paper `#f6f9f6` · ink `#0c0f0e` · teal `#3f6f63`, tỉ lệ 60/30/10.
//!
//! Bộ "Sổ vận hành" (P1) thêm các module mới: `page`, `panel`, `data`,
//! `states`, `timeline`, `dialog`, `status`. Các export cũ của `editorial`,
//! `table`, `controls`, `toast`, `tone` giữ nguyên để 50 trang generic và
//! các portal không vỡ.

pub mod chart;
pub mod controls;
pub mod data;
pub mod dialog;
pub mod editorial;
pub mod icon;
pub mod page;
pub mod panel;
pub mod states;
pub mod status;
pub mod table;
pub mod timeline;
pub mod toast;
pub mod tone;

pub use chart::{
    area_points, nice_max, polyline_points, y_ticks, AreaChart, FeedEntry, FeedList, MiniCard,
    Series, TargetBar,
};
pub use controls::{
    Button, ButtonSize, ButtonVariant, Checkbox, Input, Menu, Modal, SearchInput, Segmented,
    Select, Textarea,
};
pub use data::headline_index;
pub use data::{
    bar_series_normalized, BarSeries, Gauge, MetricCard, ProgressRail, Sparkline, Stat, StatRow,
};
pub use dialog::{ConfirmDialog, Drawer};
pub use editorial::{
    EditorialMetric, EditorialPageHeader, EditorialSection, EmptyNote, MetricBand, StatusLabel,
};
pub use icon::{Icon, IconName};
pub use page::{ContextLine, PageBar};
pub use panel::{DefinitionList, KeyValueStrip, Panel};
pub use states::{EmptyState, ErrorState, LoadingRows, PartialBanner};
pub use status::{StatusChip, StatusDot};
pub use table::{
    page_range, paginate, Column, DataTable, PaginationInfo, SegmentedFilter, TableToolbar,
};
pub use timeline::{Timeline, TimelineItem};
pub use toast::{toast_tone, ToastHost, ToastItem, Toasts};
pub use tone::{order_status_label, order_status_tone, MetricTone, StatusTone};
