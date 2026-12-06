//! Tenant portal — Leptos CSR.
//!
//! Phạm vi hiện tại: login, orders, dashboard. Các trang còn lại render thông
//! báo "chưa port" thay vì màn trắng, để bản Next vẫn phục vụ chúng trong lúc
//! chuyển đổi.

mod app;
mod pages;

use leptos::mount::mount_to_body;

fn main() {
    console_error_panic_hook::set_once();
    shell::theme::init();
    mount_to_body(app::AppRouter);
}
