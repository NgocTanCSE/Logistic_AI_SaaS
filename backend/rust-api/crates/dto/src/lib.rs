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
