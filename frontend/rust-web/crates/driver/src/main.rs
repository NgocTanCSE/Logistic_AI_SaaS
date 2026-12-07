//! Ứng dụng tài xế — Leptos CSR/PWA.
//!
//! Thay `frontend/mobile/driver-app` (React Native/Expo) để toàn bộ frontend
//! dùng một toolchain Rust. Chạy `./build.sh driver` ở `frontend/rust-web`.

mod app;
mod pages;

use leptos::mount::mount_to_body;

fn main() {
    console_error_panic_hook::set_once();
    shell::theme::init();
    mount_to_body(app::AppRouter);
}
