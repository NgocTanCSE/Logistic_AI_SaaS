//! Shell: nav ngang, bảng route, layout.
//!
//! Không có sidebar dọc — bố cục lấy từ ảnh tham chiếu
//! (`tasks/design-language.md` mục 3).

pub mod layout;
pub mod nav;

pub use layout::{link_active_class, AppShell, TopNav};
pub use nav::{active_group, is_active, NavGroup, NavItem, TENANT_NAV};
