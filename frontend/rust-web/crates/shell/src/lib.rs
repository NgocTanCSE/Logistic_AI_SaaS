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

//! Shell: masthead, nav, layout, bảng route.
//!
//! Bố cục v2 (`tasks/design-language.md` §5): masthead 52px + nav tab 40px,
//! không sidebar. Teal chỉ cho link/focus/một điểm dữ liệu.

pub mod account;
pub mod handoff;
pub mod layout;
pub mod masthead;
pub mod nav;
pub mod password;
pub mod realtime;
pub mod resource;
pub mod search;
pub mod sidebar;
pub mod theme;

pub use account::AccountMenu;
pub use handoff::HandoffCard;
pub use layout::{link_active_class, AppShell, AppShellFor, PublicShell, TopNav};
pub use masthead::Masthead;
pub use nav::{
    active_group, active_group_in, is_active, item_required, visible_nav, NavGroup, NavItem,
    ACCOUNTING_NAV, ADMIN_NAV, CUSTOMER_NAV, LOGISTICS_NAV, PACK_NAV, TENANT_NAV, WAREHOUSE_NAV,
};
pub use password::{ForgotPassword, LoginSplit, ResetPassword};
pub use realtime::NotificationBell;
pub use resource::{
    status_label, Cell, ColumnDef, CrudConfig, DetailField, DetailKind, DetailPage, FieldKind,
    FormField, Presentation, ResourcePage,
};
pub use search::{percent_decode, query_param, search_placeholder, search_target, GlobalSearch};
pub use sidebar::Sidebar;
pub use theme::{Theme, ThemeToggle};
