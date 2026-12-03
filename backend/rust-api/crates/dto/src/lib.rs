//! DTOs — hợp đồng JSON dùng chung giữa Rust backend và Leptos frontend.
//!
//! Quy tắc cứng (xem `Cargo.toml` crate này):
//! - chỉ serde + serde_json, không sqlx / uuid / chrono;
//! - ID là `String`, thời gian là `String` ISO 8601;
//! - `#[serde(rename_all = "camelCase")]` trên mọi struct;
//! - mỗi struct có test round-trip trong chính file định nghĩa.

pub mod auth;
pub mod orders;
pub mod tenant;

pub use auth::{ClaimsView, LoginRequest, LoginResponse, RefreshResponse};
pub use orders::{OrderListMeta, OrderRow};
pub use tenant::{BranchRow, DashboardSummary, RoleRow, TenantSettingsView, TenantUserRow};
