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
