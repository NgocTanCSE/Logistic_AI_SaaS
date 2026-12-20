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

//! Persistence primitives: pool, tenant transaction (RLS) và kiểu thời gian.
//! Schema do `backend/rust-api/migrations` quản lý; crate này không định nghĩa bảng.

pub mod db;
pub mod tenancy;
pub mod tenant_scope;
pub mod time;

pub use db::{connect, ping};
pub use tenancy::safe_schema_name;
pub use tenant_scope::{open_tenant_tx, tenant_scope, DbPoolProvider, TenantTx};
pub use time::{DbInt, DbTime};
