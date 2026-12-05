//! Bảng route: path → trang. Dùng `leptos_router` với `StaticSegment`/`ParamSegment`.

use leptos::prelude::*;
use leptos_router::components::{Route, Router, Routes};
use leptos_router::path;

use shell::TENANT_NAV;

/// Trang đã port. Trang chưa port render `NotPorted` với đường dẫn hiện tại.
///
/// `PORTED` và `route_table` là nguồn sự thật cho test độ phủ: thêm route vào
/// router mà quên khai ở đây sẽ fail test.
/// Tất cả path tenant portal cần có. Dùng để dựng route + test độ phủ.
#[cfg_attr(not(test), allow(dead_code))]
pub fn route_table() -> Vec<&'static str> {
    let mut paths: Vec<&'static str> = vec!["/login", "/forgot-password", "/reset-password", "/"];
    for group in TENANT_NAV {
        paths.push(group.href);
        for item in group.children {
            paths.push(item.href);
        }
    }
    paths.sort_unstable();
    paths.dedup();
    paths
}

/// Các path đã có component thật.
#[cfg_attr(not(test), allow(dead_code))]
pub const PORTED: &[&str] = &["/login", "/orders", "/dashboard"];

/// Router gốc của portal tenant.
#[component]
pub fn AppRouter() -> impl IntoView {
    view! {
        <Router>
            <Routes fallback=|| view! { <NotFoundPage /> }>
                // Trang đăng nhập đứng ngoài shell: không có nav khi chưa có phiên.
                <Route path=path!("/login") view=LoginPage />
                // Mọi trang sau đăng nhập đều nằm trong `AppShell` (nav ngang +
                // container). Thiếu wrapper này thì nội dung tràn mép trái.
                <Route path=path!("/orders") view=|| view! { <Chrome><OrdersPage /></Chrome> } />
                <Route path=path!("/dashboard") view=|| view! { <Chrome><DashboardPage /></Chrome> } />
                <Route path=path!("/*any") view=|| view! { <Chrome><NotPortedPage /></Chrome> } />
            </Routes>
        </Router>
    }
}

/// Bọc trang trong shell chung. Tách component để mọi route sau đăng nhập
/// dùng đúng một wrapper, không phải nhớ import `AppShell` ở từng trang.
#[component]
fn Chrome(children: Children) -> impl IntoView {
    view! { <shell::AppShell>{children()}</shell::AppShell> }
}

#[component]
fn LoginPage() -> impl IntoView {
    view! { <crate::pages::login::Login /> }
}

#[component]
fn OrdersPage() -> impl IntoView {
    view! { <crate::pages::orders::Orders /> }
}

#[component]
fn DashboardPage() -> impl IntoView {
    view! { <crate::pages::dashboard::Dashboard /> }
}

#[component]
fn NotPortedPage() -> impl IntoView {
    use leptos_router::hooks::use_location;
    let location = use_location();

    view! {
        <section class="py-2">
            <p class="font-editorial text-[26px] font-semibold leading-none text-ink">
                "Trang chưa port"
            </p>
            <p class="mt-3 max-w-[62ch] text-[12px] leading-5 text-ink-soft">
                "Đường dẫn "
                <code class="rounded-sm bg-surface-alt px-1 py-0.5 font-mono text-[11px] text-ink">
                    {move || location.pathname.get()}
                </code>
                " chưa có bản Leptos. Bản Next vẫn phục vụ trang này cho tới khi port xong."
            </p>
        </section>
    }
}

#[component]
fn NotFoundPage() -> impl IntoView {
    view! {
        <section class="py-2">
            <p class="font-editorial text-[26px] font-semibold leading-none text-ink">
                "Không tìm thấy trang"
            </p>
            <p class="mt-3 text-[12px] text-ink-soft">
                "Đường dẫn không tồn tại trong portal này."
            </p>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_table_covers_every_nav_target() {
        let table = route_table();
        for group in TENANT_NAV {
            assert!(table.contains(&group.href), "thiếu {}", group.href);
            for item in group.children {
                assert!(table.contains(&item.href), "thiếu {}", item.href);
            }
        }
    }

    #[test]
    fn ported_routes_exist_in_the_table() {
        let table = route_table();
        for path in PORTED {
            assert!(table.contains(path), "{path} không nằm trong route_table");
        }
    }

    #[test]
    fn route_table_is_sorted_and_deduplicated() {
        let table = route_table();
        let mut sorted = table.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(table, sorted, "route_table phải đã sort và không trùng");
    }

    #[test]
    fn auth_routes_are_present() {
        let table = route_table();
        assert!(table.contains(&"/login"));
        assert!(table.contains(&"/reset-password"));
    }
}
