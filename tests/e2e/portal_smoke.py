#!/usr/bin/env python3
# Copyright 2026 SmartLogi contributors
#
# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at
#
#     http://www.apache.org/licenses/LICENSE-2.0
#
# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.

"""E2E smoke trình duyệt cho SmartLogi (Playwright Python, chạy trong Docker).

Kiểm các luồng chính trên edge nginx (:4200 mặc định):
- landing `/` HTTP 200 và render;
- 8 portal path tải được, title/body đúng, không lỗi wasm/uncaught;
- đăng nhập tenant admin → dashboard, health badge thật, SSE `/events`;
- orders / audit-logs / inventory: bảng dữ liệu + phân trang;
- customer login → `/api-keys` tạo rồi thu hồi key (dọn key sau);
- `/client/track` dùng PublicShell không có sidebar nhân viên;
- logistics login → `/map` tải Leaflet local, không gọi unpkg;
- drawer geofence đóng khi click backdrop.

Chạy qua `tests/e2e/run.sh`. Có thể chạy trực tiếp nếu môi trường đã có
package `playwright` và trình duyệt.
"""

from __future__ import annotations

import os
import sys
import time
import uuid
from urllib.parse import urlparse

from playwright.sync_api import Error as PlaywrightError
from playwright.sync_api import TimeoutError as PlaywrightTimeoutError
from playwright.sync_api import sync_playwright


BASE_URL = os.environ.get("E2E_BASE_URL", "http://localhost:4200").rstrip("/")
SLUG = os.environ.get("E2E_TENANT_SLUG", "demo-logistics-vn")
TENANT_EMAIL = os.environ.get("E2E_TENANT_EMAIL", "tenant.admin@smartlogi.vn")
CUSTOMER_EMAIL = os.environ.get("E2E_CUSTOMER_EMAIL", "client@customer.vn")
DISPATCH_EMAIL = os.environ.get("E2E_DISPATCH_EMAIL", "dispatch@logistics.vn")
PASSWORD = (
    os.environ.get("E2E_TENANT_PASSWORD")
    or "7AHgzNyszwzxaMlg0G2rQ7lp"
)

VIEWPORT = {"width": 1440, "height": 900}

PORTAL_PATHS = [
    "/ops/",
    "/warehouse/",
    "/logistics/",
    "/accounting/",
    "/pack/",
    "/client/",
    "/admin/",
    "/driver/",
]


def log(message: str) -> None:
    print(f"[e2e] {message}", flush=True)


def wait_until(predicate, timeout: float = 10.0, interval: float = 0.2) -> bool:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if predicate():
            return True
        time.sleep(interval)
    return bool(predicate())


def wait_body_contains(page, text: str, timeout: int = 20000) -> None:
    """Chờ body hiển thị đoạn text (dùng locator, không eval JS trong page nên CSP không chặn)."""
    page.locator("body", has_text=text).first.wait_for(state="visible", timeout=timeout)


def wait_page_with_rows(page, text: str, timeout: int = 20000) -> None:
    """Chờ trang mới hiển thị kèm bảng đã tải xong (tránh bắt nhầm lúc loading)."""
    wait_body_contains(page, text, timeout)
    page.locator("table tbody tr").first.wait_for(state="visible", timeout=timeout)


def wait_portal_ready(page, timeout: float = 30.0) -> tuple[str, str]:
    """Chờ trang portal render xong và ổn định (qua redirect 401 về login nếu có).

    Chỉ đọc title/url/inner_text qua Playwright API, không chạy eval/wait_for_function
    chuỗi JS nên không bị CSP `script-src 'self'` chặn.
    """
    deadline = time.monotonic() + timeout
    last_error: Exception | None = None
    last_href = ""
    stable = 0
    while time.monotonic() < deadline:
        try:
            title = page.title() or ""
            href = page.url
            body_state = page.locator("body")
            text = body_state.inner_text(timeout=2000) if body_state.count() else ""
            text = text.strip()
            if title and len(text) > 10:
                if href == last_href:
                    stable += 1
                    if stable >= 2:
                        return page.title(), body_state.inner_text(timeout=2000)
                else:
                    last_href = href
                    stable = 1
            else:
                stable = 0
        except PlaywrightError as exc:
            last_error = exc
            stable = 0
            last_href = ""
        time.sleep(0.25)
    raise AssertionError(
        f"trang không render/ổn định sau {timeout:.0f}s: {last_error}"
    )


def goto_and_wait(page, url: str, heading: str, timeout: int = 30000) -> None:
    response = page.goto(url, wait_until="domcontentloaded")
    assert response is not None, f"Không có response cho {url}"
    assert response.status == 200, f"{url}: HTTP {response.status}"
    page.locator("h1", has_text=heading).first.wait_for(state="visible", timeout=timeout)


def login_staff(
    page,
    login_path: str,
    email: str,
    timeout: int = 30000,
) -> None:
    page.goto(f"{BASE_URL}{login_path}", wait_until="domcontentloaded")
    page.wait_for_selector("#login-slug", timeout=timeout)
    page.fill("#login-slug", SLUG)
    page.fill("#login-email", email)
    page.fill("#login-password", PASSWORD)
    page.get_by_role("button", name="Đăng nhập", exact=True).click()
    try:
        page.wait_for_selector("aside.sl-sidebar", state="visible", timeout=timeout)
    except PlaywrightTimeoutError as exc:
        body = ""
        try:
            body = page.inner_text("body")[:600]
        except PlaywrightError:
            pass
        raise AssertionError(
            f"Đăng nhập {email} thất bại (không thấy sidebar). URL={page.url} body={body!r}"
        ) from exc


def login_customer(page, timeout: int = 30000) -> None:
    page.goto(f"{BASE_URL}/client/login", wait_until="domcontentloaded")
    page.wait_for_selector("#customer-slug", timeout=timeout)
    page.fill("#customer-slug", SLUG)
    page.fill("#customer-email", CUSTOMER_EMAIL)
    page.fill("#customer-password", PASSWORD)
    page.get_by_role("button", name="Đăng nhập", exact=True).click()
    try:
        page.wait_for_selector("aside.sl-sidebar", state="visible", timeout=timeout)
    except PlaywrightTimeoutError as exc:
        body = ""
        try:
            body = page.inner_text("body")[:600]
        except PlaywrightError:
            pass
        raise AssertionError(
            f"Đăng nhập customer thất bại. URL={page.url} body={body!r}"
        ) from exc


def cleanup_api_key(context, name: str) -> None:
    """Dọn key còn active theo tên qua API thật (không eval JS trong page).

    Lấy token từ storage state của context rồi gọi API bằng `context.request`,
    nên không phụ thuộc CSP của trang.
    """
    try:
        token = ""
        for origin in context.storage_state().get("origins", []):
            for item in origin.get("localStorage", []):
                if item.get("name") == "smartlogi_customer_token":
                    token = item.get("value", "")
                    break
            if token:
                break
        if not token:
            return
        headers = {
            "Authorization": f"Bearer {token}",
            "x-portal": "customer",
        }
        list_res = context.request.get(
            f"{BASE_URL}/api/v1/client/api-keys", headers=headers
        )
        if not list_res.ok:
            return
        keys = list_res.json()
        removed = 0
        for item in keys if isinstance(keys, list) else []:
            if item.get("name") == name and not item.get("revokedAt"):
                del_res = context.request.delete(
                    f"{BASE_URL}/api/v1/client/api-keys/{item['id']}",
                    headers=headers,
                )
                if del_res.ok:
                    removed += 1
        if removed:
            log(f"đã dọn {removed} API key thử nghiệm '{name}'")
    except PlaywrightError as exc:
        log(f"không dọn được API key '{name}': {exc}")


def check_landing(browser) -> None:
    context = browser.new_context(viewport=VIEWPORT)
    page = context.new_page()
    try:
        response = page.goto(f"{BASE_URL}/", wait_until="domcontentloaded")
        assert response is not None and response.status == 200, (
            f"GET / trả HTTP {response.status if response else None}"
        )
        page.locator("body", has_text="SmartLogi").first.wait_for(
            state="visible", timeout=20000
        )
        title = page.title()
        body = page.inner_text("body")
        assert "SmartLogi" in title, f"title landing lạ: {title!r}"
        assert "SmartLogi" in body, "landing không render wordmark SmartLogi"
    finally:
        context.close()


def check_portals(browser) -> None:
    failures: list[str] = []
    for portal_path in PORTAL_PATHS:
        context = browser.new_context(viewport=VIEWPORT)
        page = context.new_page()
        page_errors: list[str] = []
        console_errors: list[str] = []

        def on_page_error(error, sink=page_errors):
            sink.append(str(error))

        def on_console(message, sink=console_errors):
            if message.type != "error":
                return
            text = message.text
            # 401/404 trên route API khi chưa đăng nhập là hành vi mong đợi
            # (portal chuyển về trang login); chỉ bắt lỗi wasm/JS nghiêm trọng.
            if (
                "Failed to load resource" in text
                or "net::ERR_" in text
                or "favicon" in text.lower()
            ):
                return
            sink.append(text)

        page.on("pageerror", on_page_error)
        page.on("console", on_console)
        try:
            response = page.goto(f"{BASE_URL}{portal_path}", wait_until="domcontentloaded")
            assert response is not None and response.status == 200, (
                f"HTTP {response.status if response else None}"
            )
            title, body = wait_portal_ready(page)
            assert "SmartLogi" in title, f"title lạ: {title!r}"
            assert body.strip(), "body rỗng"
            assert not page_errors, f"pageerror: {page_errors[:2]}"
            assert not console_errors, f"console error nghiêm trọng: {console_errors[:2]}"
        except (AssertionError, PlaywrightError, PlaywrightTimeoutError) as exc:
            failures.append(f"{portal_path}: {exc}")
        finally:
            context.close()
    assert not failures, "; ".join(failures)


def check_reset_prefill(browser) -> None:
    context = browser.new_context(viewport=VIEWPORT)
    page = context.new_page()
    console_messages: list[str] = []
    page.on(
        "console",
        lambda message: console_messages.append(message.text),
    )
    try:
        token_value = "prefill-token-123"
        url = (
            f"{BASE_URL}/ops/reset-password"
            f"?token={token_value}&email=tenant.admin%40smartlogi.vn"
        )
        goto_and_wait(page, url, "Đặt lại mật khẩu")
        page.wait_for_selector("#reset-email", timeout=20000)
        assert page.input_value("#reset-email") == "tenant.admin@smartlogi.vn", (
            f"Email prefill sai: {page.input_value('#reset-email')!r}"
        )
        assert page.input_value("#reset-token") == token_value, (
            f"Token prefill sai: {page.input_value('#reset-token')!r}"
        )
        # Người dùng vẫn sửa/dán tay được sau khi prefill.
        page.fill("#reset-token", "token-sua-tay")
        assert page.input_value("#reset-token") == "token-sua-tay"
        assert not any(token_value in message for message in console_messages), (
            "Token đặt lại mật khẩu bị ghi ra console"
        )

        # Không có query param: form để trống như trước.
        goto_and_wait(page, f"{BASE_URL}/ops/reset-password", "Đặt lại mật khẩu")
        page.wait_for_selector("#reset-email", timeout=20000)
        assert page.input_value("#reset-email") == ""
        assert page.input_value("#reset-token") == ""
    finally:
        context.close()


def check_tenant_admin(browser) -> None:
    failures: list[str] = []

    def step(name, fn):
        try:
            fn()
            log(f"PASS tenant: {name}")
        except (AssertionError, PlaywrightError, PlaywrightTimeoutError) as exc:
            failures.append(f"{name}: {exc}")
            log(f"FAIL tenant: {name}: {exc}")

    context = browser.new_context(viewport=VIEWPORT)
    page = context.new_page()
    requests: list[str] = []
    page.on("request", lambda request: requests.append(request.url))

    def login_and_dashboard():
        login_staff(page, "/ops/login", TENANT_EMAIL)
        page.locator("h1", has_text="Tổng quan").first.wait_for(
            state="visible", timeout=30000
        )
        page.locator("span[title='Sức khoẻ API: Trực tuyến']").first.wait_for(
            state="visible", timeout=20000
        )
        assert wait_until(
            lambda: any(url.endswith("/api/v1/events") for url in requests),
            timeout=10.0,
        ), "Không thấy kết nối SSE /api/v1/events trên dashboard tenant"

    def orders_and_pagination():
        goto_and_wait(page, f"{BASE_URL}/ops/orders", "Đơn hàng")
        page.locator("table tbody tr").first.wait_for(state="visible", timeout=20000)
        assert page.locator("table tbody tr").count() > 0, "Bảng đơn rỗng"
        wait_body_contains(page, "Trang 1/")
        page.get_by_role("button", name="Sau", exact=True).click()
        wait_page_with_rows(page, "Trang 2/")
        assert page.locator("table tbody tr").count() > 0, "Trang 2 đơn không có dòng"

    def audit_logs_and_pagination():
        goto_and_wait(page, f"{BASE_URL}/ops/admin/audit-logs", "Audit log")
        page.locator("table tbody tr").first.wait_for(state="visible", timeout=20000)
        wait_body_contains(page, "Trang 1/")
        page.get_by_role("button", name="Sau", exact=True).click()
        wait_page_with_rows(page, "Trang 2/")
        assert page.locator("table tbody tr").count() > 0, "Trang 2 audit log rỗng"

    def inventory_and_pagination():
        goto_and_wait(page, f"{BASE_URL}/warehouse/inventory", "Sổ tồn kho")
        page.locator("table tbody tr").first.wait_for(state="visible", timeout=20000)
        wait_body_contains(page, "Trang 1/")
        assert page.locator("table tbody tr").count() > 0, "Bảng tồn kho rỗng"
        page.get_by_role("button", name="Sau", exact=True).click()
        wait_page_with_rows(page, "Trang 2/")
        assert page.locator("table tbody tr").count() > 0, "Trang 2 tồn kho rỗng"

    try:
        step("đăng nhập + dashboard + health badge + SSE", login_and_dashboard)
        step("orders render + phân trang", orders_and_pagination)
        step("audit-logs render + phân trang", audit_logs_and_pagination)
        step("inventory render + phân trang server-side", inventory_and_pagination)
    finally:
        context.close()

    assert not failures, "; ".join(failures)


def check_customer(browser) -> None:
    failures: list[str] = []
    key_name = f"e2e-smoke-{uuid.uuid4().hex[:8]}"

    def step(name, fn):
        try:
            fn()
            log(f"PASS customer: {name}")
        except (AssertionError, PlaywrightError, PlaywrightTimeoutError) as exc:
            failures.append(f"{name}: {exc}")
            log(f"FAIL customer: {name}: {exc}")

    context = browser.new_context(viewport=VIEWPORT)
    page = context.new_page()

    def login_and_dashboard():
        login_customer(page)
        assert "/client/" in page.url and "/login" not in page.url, (
            f"Sau đăng nhập customer ở URL lạ: {page.url}"
        )
        page.locator("h1", has_text="Tổng quan").first.wait_for(
            state="visible", timeout=30000
        )

    def api_keys_create_and_revoke():
        goto_and_wait(page, f"{BASE_URL}/client/api-keys", "API key")
        page.wait_for_selector("#api-key-name", timeout=20000)
        page.fill("#api-key-name", key_name)
        page.get_by_role("button", name="Tạo khoá", exact=True).click()
        wait_body_contains(page, "Đã tạo API key.", timeout=20000)
        page.locator("code").first.wait_for(state="visible", timeout=20000)
        row = page.locator("table tbody tr").filter(has_text=key_name).first
        row.wait_for(state="visible", timeout=20000)
        assert "Đang hoạt động" in row.inner_text(), "Key mới không ở trạng thái hoạt động"
        row.get_by_role("button", name="Thu hồi", exact=True).click()
        dialog = page.locator("dialog.smartlogi-dialog[open]").first
        dialog.wait_for(state="visible", timeout=10000)
        dialog.get_by_role("button", name="Thu hồi", exact=True).click()
        wait_body_contains(page, "Đã thu hồi API key.", timeout=20000)
        row = page.locator("table tbody tr").filter(has_text=key_name).first
        row.wait_for(state="visible", timeout=20000)
        assert "Đã thu hồi" in row.inner_text(), "Key sau thu hồi không đổi trạng thái"

    def public_track_without_staff_sidebar():
        goto_and_wait(page, f"{BASE_URL}/client/track", "Tra cứu vận đơn")
        assert page.locator("aside.sl-sidebar").count() == 0, (
            "Trang /client/track không được có sidebar nhân viên"
        )
        assert page.locator("nav[aria-label='Điều hướng chính']").count() == 0, (
            "Trang /client/track không được có nav nhân viên"
        )
        assert page.locator("#track-code").is_visible(), "Thiếu ô mã vận đơn"
        wait_body_contains(page, "Tra cứu vận đơn")

    try:
        step("đăng nhập + dashboard", login_and_dashboard)
        try:
            step("api-keys tạo + thu hồi", api_keys_create_and_revoke)
        finally:
            cleanup_api_key(context, key_name)
        step("/client/track dùng PublicShell", public_track_without_staff_sidebar)
    finally:
        context.close()

    assert not failures, "; ".join(failures)


def check_logistics(browser) -> None:
    failures: list[str] = []

    def step(name, fn):
        try:
            fn()
            log(f"PASS logistics: {name}")
        except (AssertionError, PlaywrightError, PlaywrightTimeoutError) as exc:
            failures.append(f"{name}: {exc}")
            log(f"FAIL logistics: {name}: {exc}")

    context = browser.new_context(viewport=VIEWPORT)
    page = context.new_page()
    requests: list[str] = []
    responses: list[tuple[str, int]] = []
    page.on("request", lambda request: requests.append(request.url))
    page.on(
        "response",
        lambda response: responses.append((response.url, response.status)),
    )

    def login_and_map_local_leaflet():
        login_staff(page, "/logistics/login", DISPATCH_EMAIL)
        goto_and_wait(page, f"{BASE_URL}/logistics/map", "Bản đồ đội xe")
        # Leaflet gắn class `leaflet-container` lên #fleet-map khi map dựng xong.
        page.wait_for_selector(
            "#fleet-map.leaflet-container", state="visible", timeout=30000
        )
        assert any("unpkg.com" in url.lower() for url in requests) is False, (
            "Bản đồ còn gọi CDN unpkg.com"
        )
        leaflet_js = [
            status
            for (url, status) in responses
            if urlparse(url).path == "/logistics/vendor/leaflet/leaflet.js"
        ]
        leaflet_css = [
            status
            for (url, status) in responses
            if urlparse(url).path == "/logistics/vendor/leaflet/leaflet.css"
        ]
        assert leaflet_js, "Không thấy request Leaflet local leaflet.js"
        assert 200 in leaflet_js, f"leaflet.js không trả 200: {leaflet_js}"
        assert leaflet_css, "Không thấy request Leaflet local leaflet.css"
        assert 200 in leaflet_css, f"leaflet.css không trả 200: {leaflet_css}"

    def geofence_drawer_backdrop_closes():
        goto_and_wait(page, f"{BASE_URL}/logistics/geofences", "Geofence")
        page.get_by_role("button", name="Thêm geofence", exact=True).click()
        page.wait_for_selector(
            "dialog.smartlogi-dialog[open]", state="visible", timeout=10000
        )
        # Click ra ngoài panel (vùng ::backdrop của <dialog> native).
        page.mouse.click(10, 10)
        page.wait_for_selector(
            "dialog.smartlogi-dialog[open]", state="hidden", timeout=10000
        )

    try:
        step("map Leaflet local, không unpkg", login_and_map_local_leaflet)
        step("drawer geofence đóng khi click backdrop", geofence_drawer_backdrop_closes)
    finally:
        context.close()

    assert not failures, "; ".join(failures)


def main() -> int:
    log(f"base={BASE_URL} slug={SLUG}")
    failures: list[str] = []
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(headless=True, args=["--no-sandbox"])
        try:
            checks = [
                ("landing /", lambda: check_landing(browser)),
                ("8 portal load", lambda: check_portals(browser)),
                ("reset-password prefill", lambda: check_reset_prefill(browser)),
                ("tenant admin flows", lambda: check_tenant_admin(browser)),
                ("customer flows", lambda: check_customer(browser)),
                ("logistics map + drawer", lambda: check_logistics(browser)),
            ]
            for name, fn in checks:
                try:
                    fn()
                    log(f"PASS nhóm: {name}")
                except (AssertionError, PlaywrightError, PlaywrightTimeoutError) as exc:
                    failures.append(f"{name}: {exc}")
                    log(f"FAIL nhóm: {name}: {exc}")
        finally:
            browser.close()

    if failures:
        log("CÓ KIỂM TRA THẤT BẠI:")
        for failure in failures:
            log(f" - {failure}")
        return 1
    log("TẤT CẢ KIỂM TRA E2E ĐẠT")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Exception as exc:  # noqa: BLE001 - báo lỗi rõ khi chạy trong CI
        log(f"LỖI KHÔNG MONG ĐỢI: {exc}")
        sys.exit(1)
