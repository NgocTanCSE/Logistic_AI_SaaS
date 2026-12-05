//! Crate dùng chung cho mọi portal Leptos.
//!
//! - `api`    : HTTP client tới `/api/v1` (Bearer, map lỗi, 401 → login)
//! - `auth`   : phiên trong `localStorage` (key giữ nguyên của 4 portal Next)
//! - `format` : tiền / số / ngày theo quy ước repo
//! - `model`  : shape JSON FE đang đọc

pub mod api;
pub mod auth;
pub mod format;
pub mod model;
