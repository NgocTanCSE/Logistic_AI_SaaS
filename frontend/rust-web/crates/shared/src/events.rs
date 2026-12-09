//! Realtime một chiều từ `GET /api/v1/events` (Server-Sent Events).
//!
//! Thay socket.io `/notifications` của Nest. Dùng `fetch` + `ReadableStream`
//! chứ **không** `EventSource`: `EventSource` không gửi được header
//! `Authorization`, nên token phải nhét vào query string — token lọt vào log
//! access của nginx và lịch sử trình duyệt. Đọc stream bằng fetch giữ nguyên
//! cách xác thực Bearer như mọi lời gọi API khác.
//!
//! Cách dùng trong một trang:
//! ```ignore
//! leptos::task::spawn_local(shared::events::subscribe(
//!     Portal::Tenant,
//!     move |kind, data| { /* cập nhật signal */ },
//! ));
//! ```
//!
//! Trình duyệt không tự reconnect khi dùng fetch; hàm trả về khi stream đóng và
//! trang quyết định mở lại. Mất mạng thì `send()` lỗi ngay — trang hiện toast,
//! không treo.

use gloo_net::http::Request;
use serde_json::Value;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{ReadableStreamDefaultReader, TextDecoder};

use crate::auth::{self, Portal};

/// Kết nối và đọc event cho tới khi server đóng stream.
///
/// `on_event(kind, data)` được gọi cho mỗi frame hoàn chỉnh. Không panic khi
/// JSON hỏng: frame đó bị bỏ qua (server có thể đổi định dạng).
pub async fn subscribe(portal: Portal, mut on_event: impl FnMut(&str, Value) + 'static) {
    let Some(session) = auth::current(portal) else {
        return;
    };
    if session.token.is_empty() {
        return;
    }

    let response = match Request::get("/api/v1/events")
        .header("Authorization", &format!("Bearer {}", session.token))
        .header("Accept", "text/event-stream")
        .send()
        .await
    {
        Ok(response) => response,
        Err(error) => {
            // Mất mạng/lỗi kết nối: caller hiển thị toast rồi thử lại sau.
            leptos::logging::warn!("events: không kết nối được: {error}");
            return;
        }
    };

    if !response.ok() {
        leptos::logging::warn!("events: HTTP {}", response.status());
        return;
    }

    let Some(body) = response.body() else {
        return;
    };
    let reader: ReadableStreamDefaultReader = body.get_reader().unchecked_into();
    // `stream` để ký tự UTF-8 (tiếng Việt) bị cắt giữa hai chunk vẫn ghép đúng
    // thay vì hiện ký tự lỗi. web-sys không expose `stream` trong options, nên
    // dùng hàm decode 2 tham số `{ stream: true }` — tương đương.
    let decoder = TextDecoder::new().ok();

    let mut buffer = String::new();
    loop {
        let chunk = match JsFuture::from(reader.read()).await {
            Ok(value) => value,
            Err(_) => break,
        };

        // `{ done: true }` — server đóng kết nối (deploy/restart).
        let done = js_sys::Reflect::get(&chunk, &"done".into())
            .ok()
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        if done {
            break;
        }

        let value = match js_sys::Reflect::get(&chunk, &"value".into()) {
            Ok(value) => value,
            Err(_) => continue,
        };
        let Ok(bytes) = value.dyn_into::<js_sys::Uint8Array>() else {
            continue;
        };

        let Some(decoder) = decoder.as_ref() else {
            continue;
        };
        let options = web_sys::TextDecodeOptions::new();
        options.set_stream(true);
        let text = match decoder
            .decode_with_u8_array_and_options(&bytes.to_vec(), &options)
            .ok()
        {
            Some(text) => text,
            None => continue,
        };
        buffer.push_str(&text);

        // SSE phân tách frame bằng dòng trống. Giữ phần dư cho lần đọc sau:
        // một frame có thể bị cắt giữa hai chunk.
        while let Some(index) = buffer.find("\n\n") {
            let frame: String = buffer.drain(..index + 2).collect();
            if let Some((kind, data)) = parse_frame(&frame) {
                on_event(&kind, data);
            }
        }
    }
}

/// Đọc một frame SSE: dòng `event:` là tên, các dòng `data:` nối bằng `\n`.
fn parse_frame(frame: &str) -> Option<(String, Value)> {
    let mut kind = "message".to_string();
    let mut data = String::new();

    for line in frame.lines() {
        if let Some(value) = line.strip_prefix("event:") {
            kind = value.trim().to_string();
        } else if let Some(value) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(value.trim_start());
        }
    }

    if data.is_empty() {
        return None;
    }
    let parsed = serde_json::from_str::<Value>(&data).ok()?;
    Some((kind, parsed))
}

#[cfg(test)]
mod tests {
    use super::parse_frame;

    #[test]
    fn parses_notification_frame() {
        let frame = "event:notification\ndata:{\"title\":\"Đơn mới\"}\n\n";
        let (kind, data) = parse_frame(frame).expect("frame hợp lệ");
        assert_eq!(kind, "notification");
        assert_eq!(data["title"], "Đơn mới");
    }

    #[test]
    fn keep_alive_comment_is_ignored() {
        assert!(parse_frame(": keep-alive\n\n").is_none());
    }

    #[test]
    fn invalid_json_is_skipped_not_panicking() {
        assert!(parse_frame("event:notification\ndata:not-json\n\n").is_none());
    }
}
