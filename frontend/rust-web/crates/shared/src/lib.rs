//! Crate dùng chung cho mọi portal Leptos.
//!
//! - `api`    : HTTP client tới `/api/v1` (Bearer, map lỗi, 401 → login)
//! - `auth`   : phiên trong `localStorage` (key giữ nguyên của 4 portal Next)
//! - `events` : realtime SSE (`/api/v1/events`) thay socket.io của Nest
//! - `format` : tiền / số / ngày theo quy ước repo
//! - `model`  : shape JSON FE đang đọc
//! - `mock`   : backend mini trong trình duyệt (mặc định theo AGENTS §3)

pub mod api;
pub mod auth;
pub mod events;
pub mod format;
pub mod mock;
pub mod model;
