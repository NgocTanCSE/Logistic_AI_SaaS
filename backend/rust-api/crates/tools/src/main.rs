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

//! Script vận hành thay `scripts/rust/*.mjs`.
//!
//! Mỗi lệnh con tương ứng một file `.mjs` cũ; cùng tham số qua biến môi trường
//! và cùng mã thoát (0 = đạt, 1 = lỗi, 2 = thiếu cấu hình) để thay được trong
//! CI và runbook mà không phải sửa lệnh gọi.
//!
//! ```bash
//! smartlogi-tools smoke
//! smartlogi-tools load
//! smartlogi-tools soak
//! smartlogi-tools security
//! smartlogi-tools sweep
//! smartlogi-tools write-sweep
//! smartlogi-tools seed-tenant
//! smartlogi-tools sql-check
//! ```

mod env;
mod http;
mod load;
mod results;
mod security;
mod seed_tenant;
mod smoke;
mod soak;
mod sql_check;
mod sweep;
mod write_sweep;

use std::process::ExitCode;

const USAGE: &str = "\
smartlogi-tools — script vận hành SmartLogi (thay scripts/rust/*.mjs)

Dùng: smartlogi-tools <lệnh>

Lệnh:
  smoke        Kiểm end-to-end nhanh (health, login, list, validate)
  load         Đo tải p50/p95/p99 + error rate
  soak         Soak nhiều giờ, ghi JSONL mỗi cửa sổ
  security     Kiểm 401/403/429 và cách ly tenant
  sweep        Quét mọi route GET, báo 5xx
  write-sweep  Quét thao tác ghi (POST/PATCH/DELETE)
  seed-tenant  Tạo tenant thứ hai qua API admin
  sql-check    Kiểm tĩnh SQL trong Rust ↔ migration

Biến môi trường: xem từng mô-đun (BASE/RUST_URL, TOKEN, EMAIL, PASSWORD...).";

#[tokio::main]
async fn main() -> ExitCode {
    dotenvy::dotenv().ok();

    let command = match std::env::args().nth(1) {
        Some(value) => value,
        None => {
            println!("{USAGE}");
            return ExitCode::from(2);
        }
    };

    let outcome = match command.as_str() {
        "smoke" => smoke::run().await,
        "load" => load::run().await,
        "soak" => soak::run().await,
        "security" => security::run().await,
        "sweep" => sweep::run().await,
        "write-sweep" => write_sweep::run().await,
        "seed-tenant" => seed_tenant::run().await,
        "sql-check" => Ok(sql_check::run().await),
        "-h" | "--help" | "help" => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        other => {
            eprintln!("lệnh không tồn tại: {other}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };

    match outcome {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            eprintln!("{error:#}");
            ExitCode::from(2)
        }
    }
}
