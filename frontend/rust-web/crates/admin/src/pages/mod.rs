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

pub mod assistants;
pub mod audit_logs;
pub mod billing;
pub mod dashboard;
pub mod details;
pub mod generic;
pub mod login;
pub mod platform_report;
pub mod pricing;
pub mod profile;
pub mod specs;
// `new_order.rs` và `upload.rs` vẫn nằm trong cây file nhưng không được biên dịch:
// hai màn đó gọi `/products` và `/orders` — API tenant-scope, mà token nền tảng
// không có `tenant_id` nên luôn 403. Việc tạo/tải đơn thuộc app Quản trị đơn;
// admin-web dẫn sang đó bằng `HandoffCard` thay vì giữ bản sao không chạy được.
pub mod tenants;
