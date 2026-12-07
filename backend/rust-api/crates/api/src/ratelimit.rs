//! Rate limit cửa sổ cố định, in-memory, theo key (IP).
//!
//! `@nestjs/throttler` khi chạy single-instance cũng dùng storage in-memory,
//! nên hành vi tương đương cho mục tiêu triển khai hiện tại (một container).
//! Không thêm crate nào: chỉ `std::sync::Mutex` + `HashMap`.
//!
//! Đã gắn vào mọi route auth (login 5/phút, refresh 10/phút, forgot 3/phút) —
//! xem `routes/auth.rs::throttle`.
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Trần số key giữ trong bộ nhớ.
///
/// Mỗi IP/proxy khác nhau tạo một key. Không có trần thì một nguồn gửi liên tục
/// từ dải IP rộng sẽ làm `HashMap` phình mãi (kể cả sau khi cửa sổ hết hạn,
/// entry không bao giờ bị xoá) — rò rỉ bộ nhớ dần cho tới khi container OOM.
const MAX_BUCKETS: usize = 10_000;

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

    /// Lấy mutex, **không panic** khi mutex bị poison.
    ///
    /// Mutex poison nghĩa là có thread khác panic trong lúc giữ khoá. Với rate
    /// limiter, dữ liệu chỉ là bộ đếm: dùng lại được, và quan trọng hơn là một
    /// panic ở thread khác **không được** biến mọi request auth sau đó thành
    /// panic (sẽ là 500 toàn hệ thống chỉ vì một IP).
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Window>> {
        match self.buckets.lock() {
            Ok(guard) => guard,
            Err(poisoned) => {
                tracing::warn!("rate limiter mutex bị poison; dùng lại dữ liệu đếm");
                poisoned.into_inner()
            }
        }
    }

    /// Kiểm tra một request. Khi cửa sổ hiện tại hết hạn thì cửa sổ mới
    /// bắt đầu từ đầu — đúng semantic fixed-window của Nest throttler.
    pub fn check(&self, key: &str, limit: u32, window: Duration) -> bool {
        let mut buckets = self.lock();
        let now = Instant::now();

        // Dọn cửa sổ đã hết hạn khi chạm trần: giữ bộ nhớ có chặn trên mà không
        // phải chạy vòng quét định kỳ.
        if buckets.len() >= MAX_BUCKETS && !buckets.contains_key(key) {
            buckets.retain(|_, entry| now.duration_since(entry.start) < window);
        }
        // Vẫn đầy sau khi dọn (đang có nhiều IP hoạt động thật): từ chối thay vì
        // phình tiếp. Đây là fail-closed — đúng hướng cho rate limit.
        if buckets.len() >= MAX_BUCKETS && !buckets.contains_key(key) {
            tracing::warn!(key = %key, "rate limiter đầy; từ chối request mới");
            return false;
        }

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

    /// Số key đang giữ — dùng cho test giới hạn bộ nhớ.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.lock().len()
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

    /// Mutex bị poison (thread khác panic khi đang giữ khoá) không được làm
    /// panic request tiếp theo — nếu không, một lỗi cục bộ thành 500 toàn hệ
    /// thống cho mọi lần đăng nhập.
    #[test]
    fn poisoned_mutex_still_serves_requests() {
        let limiter = RateLimiter::new();
        let window = Duration::from_secs(60);

        // Làm poison mutex: panic trong lúc giữ khoá.
        let poisoned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = limiter.buckets.lock().expect("khoá lần đầu");
            panic!("giả lập panic khi đang giữ khoá");
        }));
        assert!(poisoned.is_err(), "phải panic để poison mutex");
        assert!(limiter.buckets.is_poisoned());

        // Request sau đó vẫn phải chạy bình thường.
        assert!(limiter.check("9.9.9.9", 1, window));
        assert!(!limiter.check("9.9.9.9", 1, window));
    }

    /// Key hết hạn phải được dọn khi chạm trần — chặn rò rỉ bộ nhớ.
    #[test]
    fn expired_keys_are_pruned_at_the_cap() {
        let limiter = RateLimiter::new();
        let window = Duration::from_millis(30);

        for index in 0..MAX_BUCKETS {
            assert!(limiter.check(&format!("ip-{index}"), 1, window));
        }
        assert_eq!(limiter.len(), MAX_BUCKETS);

        std::thread::sleep(Duration::from_millis(60));

        // Key mới sau khi cửa sổ cũ hết hạn ⇒ dọn được, không bị từ chối.
        assert!(
            limiter.check("ip-mới", 1, window),
            "phải dọn key hết hạn thay vì từ chối"
        );
    }
}
