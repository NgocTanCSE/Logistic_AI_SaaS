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

//! `security` — kiểm quyền và cách ly tenant, thay `scripts/rust/security.mjs`.
//!
//! Kiểm: 401 thiếu token, 401 token hỏng, refresh không dùng như access,
//! cách ly tenant (không thấy/sửa chéo, slug lệch token ⇒ 401/403/404; thiếu
//! `OTHER_*` thì in `SKIPPED`/warning, `REQUIRE_ISOLATION=true` biến thành lỗi),
//! 401 sai mật khẩu, 429 quá 5 lần/phút, tra công khai không lộ dữ liệu với mã
//! tracking thật (`TRACKING_CODE` hoặc lấy từ danh sách đơn của tenant).

use std::collections::HashSet;
use std::time::Duration;

use anyhow::Result;
use reqwest::Method;
use serde_json::{json, Value};

use crate::env;
use crate::http;
use crate::results::Report;

struct Session {
    token: String,
    refresh: Option<String>,
}

pub async fn run() -> Result<bool> {
    let base = env::base_url("http://127.0.0.1:8082");
    let tenant_slug = env::opt("TENANT_SLUG").unwrap_or_default();
    let email = env::opt("EMAIL").unwrap_or_default();
    let password = env::opt("PASSWORD").unwrap_or_default();

    if tenant_slug.is_empty() || email.is_empty() || password.is_empty() {
        anyhow::bail!(
            "[security] Thiếu TENANT_SLUG/EMAIL/PASSWORD. Cần DB staging có tenant thật."
        );
    }

    let client = http::client();
    let mut report = Report::new();

    // 1. Không token.
    for path in [
        "/orders?limit=5",
        "/tenant/users?limit=5",
        "/inventory?limit=5",
        "/admin/tenants?limit=5",
    ] {
        let reply = call(&client, &base, path, None, None, None).await?;
        report.check(
            format!("không token ⇒ 401 ({path})"),
            reply.status == 401,
            format!("HTTP {}", reply.status),
        );
    }

    // 2. Token hỏng.
    {
        let reply = call(
            &client,
            &base,
            "/orders?limit=5",
            Some("Bearer khong-phai-jwt".to_string()),
            Some(&tenant_slug),
            None,
        )
        .await?;
        report.check(
            "token hỏng ⇒ 401",
            reply.status == 401,
            format!("HTTP {}", reply.status),
        );
    }

    let session = match login(&client, &base, &tenant_slug, &email, &password).await? {
        Some(session) => session,
        None => anyhow::bail!("[security] Không đăng nhập được tenant {tenant_slug} (401)"),
    };

    // 3. Refresh token không dùng như access token.
    match &session.refresh {
        Some(refresh) => {
            let reply = call(
                &client,
                &base,
                "/orders?limit=5",
                Some(format!("Bearer {refresh}")),
                Some(&tenant_slug),
                None,
            )
            .await?;
            report.check(
                "refresh token dùng như access ⇒ 401",
                reply.status == 401,
                format!("HTTP {}", reply.status),
            );
        }
        None => report.check(
            "login trả refreshToken",
            false,
            "không có refreshToken trong response",
        ),
    }

    // 4. Cách ly tenant.
    let other_slug = env::opt("OTHER_SLUG");
    let other_email = env::opt("OTHER_EMAIL");
    let other_password = env::opt("OTHER_PASSWORD");

    match (other_slug, other_email, other_password) {
        (Some(other_slug), Some(other_email), Some(other_password)) => {
            match login(&client, &base, &other_slug, &other_email, &other_password).await? {
                None => report.check(
                    format!("đăng nhập tenant thứ hai ({other_slug})"),
                    false,
                    "HTTP 401",
                ),
                Some(other) => {
                    let mine = call(
                        &client,
                        &base,
                        "/orders?limit=100",
                        Some(format!("Bearer {}", session.token)),
                        Some(&tenant_slug),
                        None,
                    )
                    .await?;
                    let theirs = call(
                        &client,
                        &base,
                        "/orders?limit=100",
                        Some(format!("Bearer {}", other.token)),
                        Some(&other_slug),
                        None,
                    )
                    .await?;

                    let mine_ids: Vec<String> = http::rows(&mine.body)
                        .iter()
                        .filter_map(|row| row.get("id").and_then(Value::as_str))
                        .map(ToString::to_string)
                        .collect();
                    let mine_set: HashSet<&str> = mine_ids.iter().map(String::as_str).collect();

                    let leaked: Vec<&str> = http::rows(&theirs.body)
                        .iter()
                        .filter_map(|row| row.get("id").and_then(Value::as_str))
                        .filter(|id| mine_set.contains(id))
                        .collect();

                    report.check(
                        "tenant khác không thấy đơn của tenant này",
                        leaked.is_empty(),
                        if leaked.is_empty() {
                            format!("{} đơn so", mine_ids.len())
                        } else {
                            format!("{} đơn rò", leaked.len())
                        },
                    );

                    if let Some(first_id) = mine_ids.first() {
                        let cross = call(
                            &client,
                            &base,
                            &format!("/orders/{first_id}"),
                            Some(format!("Bearer {}", other.token)),
                            Some(&other_slug),
                            None,
                        )
                        .await?;
                        report.check(
                            "đọc đơn chéo tenant ⇒ 404",
                            cross.status == 404,
                            format!("HTTP {}", cross.status),
                        );
                    }

                    // Token tenant A + slug tenant B phải bị chặn (chống leo thang).
                    let swapped = call(
                        &client,
                        &base,
                        "/orders?limit=5",
                        Some(format!("Bearer {}", session.token)),
                        Some(&other_slug),
                        None,
                    )
                    .await?;
                    report.check(
                        "token tenant A + slug tenant B ⇒ 401/403/404",
                        matches!(swapped.status, 401 | 403 | 404),
                        format!("HTTP {}", swapped.status),
                    );
                }
            }
        }
        _ => {
            let message =
                "SKIPPED kiểm cách ly tenant: thiếu OTHER_SLUG/OTHER_EMAIL/OTHER_PASSWORD";
            println!("[security] {message}");
            if env::flag("REQUIRE_ISOLATION") {
                report.check(
                    "cách ly tenant (bắt buộc bởi REQUIRE_ISOLATION=true)",
                    false,
                    message,
                );
            }
        }
    }

    // 5. Sai mật khẩu và rate limit (chạy sau cùng).
    {
        let reply = call(
            &client,
            &base,
            "/tenant/auth/login",
            None,
            Some(&tenant_slug),
            Some(json!({ "email": email, "password": "sai-mat-khau-123" })),
        )
        .await?;
        report.check(
            "login sai mật khẩu ⇒ 401",
            reply.status == 401,
            format!("HTTP {}", reply.status),
        );
    }

    {
        let mut saw_limit = false;
        for _ in 0..6 {
            let reply = call(
                &client,
                &base,
                "/tenant/auth/login",
                None,
                Some(&tenant_slug),
                Some(json!({ "email": email, "password": "sai-mat-khau-123" })),
            )
            .await?;
            if reply.status == 429 {
                saw_limit = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        report.check(
            "login quá 5 lần/phút ⇒ 429",
            saw_limit,
            if saw_limit {
                "đã chặn"
            } else {
                "không thấy 429"
            },
        );
    }

    // 6. Tra công khai không lộ dữ liệu với mã tracking thật.
    {
        let tracking_code = match env::opt("TRACKING_CODE") {
            Some(code) => Some(code),
            None => fetch_tracking_code(&client, &base, &session.token, &tenant_slug).await?,
        };
        match tracking_code {
            Some(tracking_code) => {
                let reply = call(
                    &client,
                    &base,
                    &format!("/public/track/{tracking_code}"),
                    None,
                    None,
                    None,
                )
                .await?;
                report.check(
                    "tra công khai mã thật trả 200",
                    reply.status == 200 && !reply.body.is_null(),
                    format!("HTTP {} (mã {tracking_code})", reply.status),
                );
                if reply.status == 200 && !reply.body.is_null() {
                    let text = reply.body.to_string();
                    report.check(
                        "tra công khai không lộ SĐT",
                        !text.contains("recipientPhone"),
                        "",
                    );
                    report.check(
                        "tra công khai không lộ COD",
                        !text.contains("codAmount"),
                        "",
                    );
                    let name = reply
                        .body
                        .get("recipientName")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    report.check(
                        "tra công khai che tên",
                        name.contains('*'),
                        name.to_string(),
                    );
                }
            }
            None => {
                let detail = format!(
                    "không lấy được mã tracking: đặt TRACKING_CODE hoặc tạo ít nhất một đơn \
                     cho tenant {tenant_slug} (GET /orders?limit=1 rỗng/lỗi)"
                );
                println!("[security] ERROR {detail}");
                report.check("tra công khai với mã tracking thật", false, detail);
            }
        }
    }

    Ok(report.finish("security"))
}

/// Lấy mã tracking thật của tenant từ danh sách đơn đã xác thực.
async fn fetch_tracking_code(
    client: &reqwest::Client,
    base: &str,
    token: &str,
    tenant_slug: &str,
) -> Result<Option<String>> {
    let reply = call(
        client,
        base,
        "/orders?limit=1",
        Some(format!("Bearer {token}")),
        Some(tenant_slug),
        None,
    )
    .await?;
    if reply.status != 200 {
        return Ok(None);
    }
    Ok(extract_tracking_code(&reply.body))
}

/// Đọc `trackingCode` của đơn đầu tiên từ envelope `{data: [...]}` (hoặc mảng trần).
fn extract_tracking_code(body: &Value) -> Option<String> {
    let rows = body
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| body.as_array())?;
    let row = rows.first()?;
    let code = row
        .get("trackingCode")
        .or_else(|| row.get("tracking_code"))
        .and_then(Value::as_str)?
        .trim();
    (!code.is_empty()).then(|| code.to_string())
}

/// Gửi request; `authorization` là chuỗi header đầy đủ nếu cần (vd token hỏng).
async fn call(
    client: &reqwest::Client,
    base: &str,
    path: &str,
    authorization: Option<String>,
    tenant_slug: Option<&str>,
    body: Option<Value>,
) -> Result<http::Reply> {
    let mut extra: Vec<(&str, &str)> = Vec::new();
    if let Some(slug) = tenant_slug {
        extra.push(("x-tenant-slug", slug));
    }

    // `http::send` ghép `Bearer <token>`; với chuỗi authorization sẵn (token hỏng
    // hoặc refresh), truyền nguyên bằng header thủ công thay vì qua tham số token.
    let token = authorization
        .as_deref()
        .and_then(|value| value.strip_prefix("Bearer "));
    let reply = http::send(
        client,
        if body.is_some() {
            Method::POST
        } else {
            Method::GET
        },
        &format!("{base}/api/v1{path}"),
        token,
        &extra,
        body,
    )
    .await?;
    Ok(reply)
}

async fn login(
    client: &reqwest::Client,
    base: &str,
    slug: &str,
    email: &str,
    password: &str,
) -> Result<Option<Session>> {
    let reply = http::send(
        client,
        Method::POST,
        &format!("{base}/api/v1/tenant/auth/login"),
        None,
        &[("x-tenant-slug", slug)],
        Some(json!({ "email": email, "password": password })),
    )
    .await?;

    if reply.status != 200 && reply.status != 201 {
        return Ok(None);
    }
    let token = http::field(&reply.body, "accessToken").map(ToString::to_string);
    let refresh = http::field(&reply.body, "refreshToken").map(ToString::to_string);
    Ok(token.map(|token| Session { token, refresh }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extracts_tracking_code_from_order_envelope() {
        let body = json!({
            "data": [{ "id": "o1", "trackingCode": "SLG-20261219-ABCDEF" }],
            "meta": { "total": 1 }
        });
        assert_eq!(
            extract_tracking_code(&body).as_deref(),
            Some("SLG-20261219-ABCDEF")
        );

        let bare = json!([{ "tracking_code": "SLG-1" }]);
        assert_eq!(extract_tracking_code(&bare).as_deref(), Some("SLG-1"));

        assert_eq!(extract_tracking_code(&json!({ "data": [] })), None);
        assert_eq!(
            extract_tracking_code(&json!({ "data": [{ "trackingCode": "  " }] })),
            None
        );
    }
}
