//! Shell: nav ngang, bảng route, layout.
//!
//! Không có sidebar dọc — bố cục lấy từ ảnh tham chiếu
//! (`tasks/design-language.md` mục 3).

pub mod layout;
pub mod nav;
pub mod password;
pub mod realtime;
pub mod resource;
pub mod theme;

pub use layout::{link_active_class, AppShell, AppShellFor, TopNav};
pub use nav::{
    active_group, is_active, NavGroup, NavItem, ADMIN_NAV, CUSTOMER_NAV, PACK_NAV, TENANT_NAV,
};
pub use password::{ForgotPassword, ResetPassword};
pub use realtime::NotificationBell;
pub use resource::{
    status_label, Cell, ColumnDef, CrudConfig, DetailField, DetailKind, DetailPage, FieldKind,
    FormField, ResourcePage,
};
pub use theme::{Theme, ThemeToggle};
