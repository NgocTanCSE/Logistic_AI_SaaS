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

//! Crate dùng chung cho mọi portal Leptos.
//!
//! - `api`    : HTTP client tới `/api/v1` (Bearer, map lỗi, 401 → login)
//! - `auth`   : phiên trong `localStorage` (key giữ nguyên của 4 portal Next)
//! - `events` : realtime SSE (`/api/v1/events`) thay socket.io của Nest
//! - `format` : tiền / số / ngày theo quy ước repo
//! - `model`  : shape JSON FE đang đọc

pub mod api;
pub mod auth;
pub mod events;
pub mod format;
pub mod model;
pub mod series;
