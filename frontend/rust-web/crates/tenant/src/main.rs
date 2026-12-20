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

//! Tenant portal — Leptos CSR.
//!
//! Mọi route khai trong `app.rs` render màn hình thật; đường dẫn lạ rơi vào
//! trang "không tìm thấy" có lối về tổng quan, không phải màn trắng.

mod app;
mod pages;

use leptos::mount::mount_to_body;

fn main() {
    console_error_panic_hook::set_once();
    shell::theme::init();
    mount_to_body(app::AppRouter);
}
