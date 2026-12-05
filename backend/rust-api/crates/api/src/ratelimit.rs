//! Rate limit cửa sổ cố định, in-memory, theo key (IP).
//!
//! `@nestjs/throttler` khi chạy single-instance cũng dùng storage in-memory,
//! nên hành vi tương đương cho mục tiêu triển khai hiện tại (một container).
//! Không thêm crate nào: chỉ `std::sync::Mutex` + `HashMap`.
//
// `dead_code`: Rate limit cho login/refresh (T2.1). Chưa gắn middleware vì login chưa có.
// Có test riêng nên logic đã được kiểm; bỏ `allow` khi gắn vào route.
#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug)]
struct Window {
    start: Instant,
    count: u32,
}

/// Trả `true` nếu request được chấp nhận, `false` nếu vượt giới hạn.
#[derive(Debug, Default)]
pub struct RateLimiter {
    buckets: Mutex<HashMap<String, Window>>,
}

impl RateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Kiểm tra một request. Khi cửa sổ hiện tại hết hạn thì cửa sổ mới
    /// bắt đầu từ đầu — đúng semantic fixed-window của Nest throttler.
    pub fn check(&self, key: &str, limit: u32, window: Duration) -> bool {
        let mut buckets = self.buckets.lock().expect("rate limiter mutex");
        let now = Instant::now();
        let entry = buckets.entry(key.to_string()).or_insert_with(|| Window {
            start: now,
            count: 0,
        });
        if now.duration_since(entry.start) >= window {
            entry.start = now;
            entry.count = 0;
        }
        if entry.count < limit {
            entry.count += 1;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_up_to_limit_then_rejects() {
        let limiter = RateLimiter::new();
        let window = Duration::from_millis(60);

        assert!(limiter.check("1.2.3.4", 2, window));
        assert!(limiter.check("1.2.3.4", 2, window));
        assert!(
            !limiter.check("1.2.3.4", 2, window),
            "third request over limit"
        );
        // Key khác có cửa sổ riêng.
        assert!(limiter.check("5.6.7.8", 2, window));
    }

    #[test]
    fn window_resets_after_ttl() {
        let limiter = RateLimiter::new();
        let window = Duration::from_millis(50);

        assert!(limiter.check("9.9.9.9", 1, window));
        assert!(!limiter.check("9.9.9.9", 1, window));

        std::thread::sleep(window);
        assert!(
            limiter.check("9.9.9.9", 1, window),
            "new window allows again"
        );
    }
}
