//! Shell của portal: nav ngang + vùng nội dung.
//!
//! Bố cục theo ảnh tham chiếu (`tasks/design-language.md` mục 3): nav NGANG
//! 56px, mục active là pill nền ink chữ paper.
//!
//! **Responsive** (sửa sau khi đo hình học thấy nav tràn ở 420px):
//! - `< md`: nav ngang bị ẩn, thay bằng một nút "Menu" mở bảng dọc toàn chiều
//!   ngang. 7 nhóm + 45 mục không thể nhồi vào 420px mà không cắt chữ.
//! - `>= md`: nav ngang + dropdown `<details>`.

use leptos::prelude::*;
use leptos_router::hooks::use_location;

use crate::nav::{active_group, is_active, NavGroup, TENANT_NAV};

/// Nav ngang. `subtitle` là phụ đề portal dưới wordmark; `nav` cho phép
/// portal khác dùng cùng layout với menu riêng.
#[component]
pub fn TopNav(
    #[prop(into, default = String::from("Tenant"))] subtitle: String,
    #[prop(default = TENANT_NAV)] nav: &'static [NavGroup],
) -> impl IntoView {
    let location = use_location();
    let path = move || location.pathname.get();
    // Chỉ tenant portal có bảng `notifications`; portal khác đăng nhập bằng
    // danh tính client/tài xế riêng nên không có nguồn này.
    let is_tenant = subtitle.as_str() == "Tenant";

    // Menu desktop: 7 nhóm cấp 1.
    let desktop = nav
        .iter()
        .map(|group| {
            let group = *group;
            let active = move || active_group(&path()) == Some(group.href);
            render_group(group, active)
        })
        .collect_view();

    // Menu mobile: một panel dọc, mỗi nhóm là một khối có tiêu đề.
    let mobile = nav
        .iter()
        .map(|group| {
            let group = *group;
            let children = group
                .children
                .iter()
                .map(|item| {
                    let href = item.href;
                    let item_active = move || is_active(&path(), href);
                    view! {
                        <a
                            href=href
                            class=move || {
                                if item_active() {
                                    "block rounded-md bg-ink px-2.5 py-1.5 text-[12px] font-medium text-surface"
                                } else {
                                    "block rounded-md px-2.5 py-1.5 text-[12px] text-ink-soft hover:bg-surface-alt hover:text-ink"
                                }
                            }
                        >
                            {item.label}
                        </a>
                    }
                })
                .collect_view();

            let root_href = group.href;
            view! {
                <div class="py-2">
                    <a
                        href=root_href
                        class="block px-2.5 pb-1 text-[10px] font-semibold uppercase tracking-[0.16em] text-ink-faint hover:text-ink"
                    >
                        {group.label}
                    </a>
                    {children}
                </div>
            }
        })
        .collect_view();

    view! {
        <header class="sticky top-0 z-30 border-b border-line bg-surface">
            <div class="mx-auto flex h-14 w-full max-w-[1440px] items-center gap-3 px-4 sm:px-6">
                <div class="flex shrink-0 flex-col leading-none">
                    <span class="font-editorial text-[20px] font-semibold tracking-[-0.01em] text-ink">
                        "SmartLogi"
                    </span>
                    <span class="mt-0.5 text-[9px] font-semibold uppercase tracking-[0.18em] text-ink-faint">
                        {subtitle}
                    </span>
                </div>

                // Desktop: nav ngang. `overflow-visible` để dropdown không bị cắt.
                // `overflow-x-auto` + `min-w-0`: portal 8 mục (customer/admin) không
                // vừa 768px; cho nav tự cuộn ngang thay vì tràn đè lên ô tìm kiếm
                // và nút đổi theme.
                <nav
                    class="hidden min-w-0 flex-1 items-center gap-0.5 overflow-x-auto md:flex"
                    aria-label="Điều hướng chính"
                >
                    {desktop}
                </nav>

                // Mobile: nút Menu mở panel dọc, cùng hàng với wordmark.
                <details class="group relative md:hidden">
                    <summary class="flex cursor-pointer list-none items-center gap-1 rounded-md border border-line px-2.5 py-1.5 text-[12px] font-medium text-ink-soft">
                        "Menu"
                        <span class="text-[9px] leading-none opacity-60" aria-hidden="true">"▾"</span>
                    </summary>
                    <div class="absolute left-0 right-0 top-full z-40 max-h-[70dvh] overflow-y-auto border-b border-line bg-surface px-2 py-2 shadow-floating">
                        {mobile}
                    </div>
                </details>

                <div class="ml-auto flex shrink-0 items-center gap-2">
                    <NotificationSlot is_tenant=is_tenant />
                    <SearchBox />
                    <crate::theme::ThemeToggle />
                    <UserBadge />
                </div>
            </div>
        </header>
    }
}

/// Một nhóm nav desktop: lá thì là link, có con thì `<details>` + dropdown.
fn render_group(group: NavGroup, active: impl Fn() -> bool + Copy + Send + 'static) -> AnyView {
    if group.children.is_empty() {
        let href = group.href;
        return view! {
            <a
                href=href
                class=move || {
                    if active() {
                        "shrink-0 rounded-md bg-ink px-2.5 py-1.5 text-[12px] font-medium text-surface"
                    } else {
                        "shrink-0 rounded-md px-2.5 py-1.5 text-[12px] font-medium text-ink-soft hover:bg-surface-alt hover:text-ink"
                    }
                }
            >
                {group.label}
            </a>
        }
        .into_any();
    }

    let items = group
        .children
        .iter()
        .map(|item| {
            let href = item.href;
            view! {
                <a
                    href=href
                    class="block whitespace-nowrap rounded-md px-2.5 py-1.5 text-[12px] text-ink-soft hover:bg-surface-alt hover:text-ink"
                >
                    {item.label}
                </a>
            }
        })
        .collect_view();

    view! {
        <details class="group relative shrink-0">
            <summary class=move || {
                let base = "flex cursor-pointer list-none items-center gap-1 whitespace-nowrap rounded-md px-2.5 py-1.5 text-[12px] font-medium";
                if active() {
                    format!("{base} bg-ink text-surface")
                } else {
                    format!("{base} text-ink-soft hover:bg-surface-alt hover:text-ink")
                }
            }>
                {group.label}
                <span class="text-[9px] leading-none opacity-60" aria-hidden="true">"▾"</span>
            </summary>
            // `absolute` để không đẩy layout; `z-40` + `bg-surface` để không
            // chồng lên chữ khác. `min-w` giữ nhãn dài trên một dòng.
            <div class="absolute left-0 top-full z-40 mt-1 min-w-[190px] rounded-md border border-line bg-surface p-1 shadow-floating">
                {items}
            </div>
        </details>
    }
    .into_any()
}

/// Badge thông báo realtime — chỉ render ở tenant portal.
#[component]
fn NotificationSlot(#[prop(into)] is_tenant: bool) -> impl IntoView {
    if is_tenant {
        view! { <crate::realtime::NotificationBell /> }.into_any()
    } else {
        ().into_any()
    }
}

/// Ô tìm kiếm. Ẩn dưới `md` để nhường chỗ cho nút Menu.
#[component]
fn SearchBox() -> impl IntoView {
    view! {
        <input
            type="search"
            class="hidden h-8 w-[200px] rounded-md border border-line bg-surface-alt px-2.5 text-[12px] text-ink outline-none placeholder:text-ink-faint focus:border-accent focus:ring-2 focus:ring-accent/15 lg:block"
            placeholder="Tìm mã vận đơn, khách hàng"
            aria-label="Tìm kiếm"
        />
    }
}

/// Avatar chữ cái. Không ảnh, không icon.
#[component]
fn UserBadge() -> impl IntoView {
    view! {
        <span
            class="flex h-7 w-7 items-center justify-center rounded-full bg-ink text-[11px] font-semibold text-surface"
            aria-hidden="true"
        >
            "SL"
        </span>
    }
}

/// Khung trang: nav trên, nội dung canh giữa. Page KHÔNG tự thêm padding.
#[component]
pub fn AppShell(children: Children) -> impl IntoView {
    view! { <AppShellFor nav=TENANT_NAV subtitle="Tenant">{children()}</AppShellFor> }
}

/// Như `AppShell` nhưng đổi menu + phụ đề — dùng cho customer/pack/admin.
#[component]
pub fn AppShellFor(
    nav: &'static [NavGroup],
    #[prop(into)] subtitle: String,
    children: Children,
) -> impl IntoView {
    view! {
        <div class="min-h-[100dvh] bg-canvas text-ink">
            <TopNav subtitle=subtitle nav=nav />
            <main class="mx-auto w-full max-w-[1440px] px-4 py-6 sm:px-6">{children()}</main>
        </div>
    }
}

/// Class cho một link nav tuỳ biến (dùng trong trang nếu cần).
pub fn link_active_class(path: &str, href: &str) -> &'static str {
    if is_active(path, href) {
        "rounded-md bg-ink px-2.5 py-1.5 text-[12px] font-medium text-surface"
    } else {
        "rounded-md px-2.5 py-1.5 text-[12px] font-medium text-ink-soft hover:bg-surface-alt hover:text-ink"
    }
}
