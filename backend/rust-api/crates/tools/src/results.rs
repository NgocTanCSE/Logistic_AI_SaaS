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

//! Ghi nhận kết quả kiểm + in bảng tổng kết (thay `record()`/`results` trong .mjs).

pub struct Check {
    pub ok: bool,
}

#[derive(Default)]
pub struct Report {
    checks: Vec<Check>,
}

impl Report {
    pub fn new() -> Self {
        Self::default()
    }

    /// Ghi một kiểm và in ngay dạng `[PASS] tên — chi tiết`.
    pub fn check(&mut self, name: impl Into<String>, ok: bool, detail: impl Into<String>) {
        let name = name.into();
        let detail = detail.into();
        println!(
            "[{}] {}{}",
            if ok { "PASS" } else { "FAIL" },
            name,
            if detail.is_empty() {
                String::new()
            } else {
                format!(" — {detail}")
            }
        );
        self.checks.push(Check { ok });
    }

    pub fn passed(&self) -> usize {
        self.checks.iter().filter(|check| check.ok).count()
    }

    pub fn failed(&self) -> usize {
        self.checks.len() - self.passed()
    }

    /// In dòng tổng kết `x/y kiểm đạt` và trả `true` khi không có lỗi.
    pub fn finish(&self, label: &str) -> bool {
        println!(
            "\n[{label}] {}/{} kiểm đạt",
            self.passed(),
            self.checks.len()
        );
        self.failed() == 0
    }
}

/// Phân vị trên mảng đã sắp xếp tăng dần (nội suy tuyến tính), giống `percentile()` của JS.
pub fn percentile(sorted: &[f64], fraction: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let index = (sorted.len() - 1) as f64 * fraction;
    let low = index.floor() as usize;
    let high = index.ceil() as usize;
    if low == high {
        return sorted[low];
    }
    sorted[low] + (sorted[high] - sorted[low]) * (index - low as f64)
}

/// Làm tròn 1 chữ số thập phân như `Math.round(x*10)/10` của JS.
pub fn round1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}
