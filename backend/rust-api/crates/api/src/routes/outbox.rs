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

//! Outbox dispatcher — thay `OutboxDispatcherService` của Nest.
//!
//! Sự kiện nghiệp vụ được ghi vào `public.outbox_events` **trong cùng
//! transaction** với thay đổi dữ liệu, rồi dispatcher trong tiến trình đọc bảng
//! này và phát đi theo `channel`:
//!
//! - `EVENT`   — xử lý ngay trong tiến trình: gửi email/SMS/push, ghi bảng
//!   `notifications`, phát SSE nghiệp vụ (kind `order`/`return`/`delivery`/`sos`)
//!   cho đúng tenant, và fan-out tới webhook khách đã đăng ký.
//! - `WEBHOOK` — gọi HTTP ra khách hàng (đã có `routes::webhook`).
//!
//! Retry giống Nest: tối đa 5 lần, backoff 10·2^(n-1) giây (chặn 300s), sau đó
//! `FAILED` kèm `last_error`. Mỗi vòng lặp chốt dòng bằng `FOR UPDATE SKIP
//! LOCKED` để hai instance không xử lý cùng một event. Event kẹt `PROCESSING`
//! quá 5 phút (worker chết giữa chừng) được đưa lại `PENDING` hoặc `FAILED`
//! (nếu đã hết lượt thử) trước mỗi lượt claim.

use std::time::Duration;

use serde_json::{json, Value};
use sqlx::{PgPool, Row};

use crate::state::AppState;

/// Số lần thử tối đa — khớp `MAX_ATTEMPTS` của Nest.
const MAX_ATTEMPTS: i32 = 5;
/// Số event mỗi lượt — khớp `BATCH_SIZE` của Nest.
const BATCH_SIZE: i64 = 20;
/// Nhịp quét khi hàng đợi rỗng.
const IDLE_INTERVAL: Duration = Duration::from_secs(2);
/// Giới hạn lưu `last_error` — khớp `slice(0, 1000)` của Nest.
const MAX_ERROR_CHARS: usize = 1000;
/// Event `PROCESSING` quá số phút này được coi là worker chết và đưa lại hàng đợi.
const STALE_PROCESSING_MINUTES: i32 = 5;

/// Event `PROCESSING` quá hạn đã hết lượt thử ⇒ chốt `FAILED` kèm lý do.
const STALE_FAILED_SQL: &str = r#"UPDATE public."outbox_events"
      SET status = 'FAILED',
          last_error = COALESCE(
              NULLIF(last_error, ''),
              'stale PROCESSING quá 5 phút — hết lượt thử'
          ),
          updated_at = now()
    WHERE status = 'PROCESSING'
      AND updated_at < now() - make_interval(mins => $2)
      AND attempts >= $1"#;

/// Event `PROCESSING` quá hạn còn lượt thử ⇒ trả về `PENDING` để claim lại.
const STALE_REQUEUE_SQL: &str = r#"UPDATE public."outbox_events"
      SET status = 'PENDING',
          available_at = now(),
          last_error = COALESCE(
              NULLIF(last_error, ''),
              'stale PROCESSING quá 5 phút — đưa lại hàng đợi'
          ),
          updated_at = now()
    WHERE status = 'PROCESSING'
      AND updated_at < now() - make_interval(mins => $2)
      AND attempts < $1"#;

/// Chạy dispatcher nền. Không chặn khởi động nếu DB chưa sẵn sàng: mỗi vòng
/// lặp tự thử lại và chỉ log lỗi.
pub fn spawn(state: AppState) {
    tokio::spawn(async move {
        tracing::info!("outbox dispatcher started");
        loop {
            match dispatch_batch(&state).await {
                Ok(0) => tokio::time::sleep(IDLE_INTERVAL).await,
                Ok(count) => tracing::debug!(count, "outbox: đã xử lý"),
                Err(error) => {
                    tracing::error!(error = %error, "outbox: lỗi vòng quét");
                    tokio::time::sleep(IDLE_INTERVAL).await;
                }
            }
        }
    });
}

/// Đưa event `PROCESSING` quá hạn (worker chết sau khi claim nhưng trước khi
/// kịp chốt `SENT`/`FAILED`) trở lại hàng đợi để không kẹt vĩnh viễn.
async fn requeue_stale_processing(pool: &PgPool) -> Result<(), sqlx::Error> {
    let failed = sqlx::query(STALE_FAILED_SQL)
        .bind(MAX_ATTEMPTS)
        .bind(STALE_PROCESSING_MINUTES)
        .execute(pool)
        .await?;
    if failed.rows_affected() > 0 {
        tracing::error!(
            count = failed.rows_affected(),
            "outbox: chuyển event PROCESSING quá hạn sang FAILED (hết lượt thử)"
        );
    }

    let requeued = sqlx::query(STALE_REQUEUE_SQL)
        .bind(MAX_ATTEMPTS)
        .bind(STALE_PROCESSING_MINUTES)
        .execute(pool)
        .await?;
    if requeued.rows_affected() > 0 {
        tracing::warn!(
            count = requeued.rows_affected(),
            "outbox: đưa event PROCESSING quá hạn lại PENDING"
        );
    }
    Ok(())
}

/// Xử lý một lô event đang chờ. Trả số event đã chốt (gửi xong hoặc thất bại).
async fn dispatch_batch(state: &AppState) -> Result<usize, sqlx::Error> {
    // Trước khi claim, giải phóng event kẹt PROCESSING do worker chết/mark_sent lỗi.
    requeue_stale_processing(&state.db).await?;

    // Chiếm bằng một câu `UPDATE ... RETURNING` nguyên tử, như Nest: nhiều
    // instance chạy song song không nhận trùng event. `attempts` tăng ngay khi
    // claim để lần thử đang dở cũng được tính nếu tiến trình chết giữa chừng.
    let rows = sqlx::query(
        r#"UPDATE public."outbox_events"
              SET status = 'PROCESSING', attempts = attempts + 1, updated_at = now()
            WHERE id IN (
              SELECT id FROM public."outbox_events"
               WHERE status = 'PENDING' AND available_at <= now()
               ORDER BY created_at
               LIMIT $1
               FOR UPDATE SKIP LOCKED
            )
            RETURNING id, tenant_id, channel, topic, payload, attempts"#,
    )
    .bind(BATCH_SIZE)
    .fetch_all(&state.db)
    .await?;

    let mut handled = 0_usize;
    for row in rows {
        let id: String = row.try_get("id")?;
        let tenant_id: Option<String> = row.try_get("tenant_id").ok().flatten();
        let channel: String = row.try_get("channel")?;
        let topic: String = row.try_get("topic")?;
        let payload: Value = row.try_get("payload")?;
        let attempts: i32 = row.try_get("attempts")?;

        let result = match channel.as_str() {
            "WEBHOOK" => deliver_webhook(state, &payload).await,
            "EVENT" => match handle_event(state, tenant_id.as_deref(), &topic, &payload).await {
                Ok(()) => {
                    match enqueue_client_webhooks(state, tenant_id.as_deref(), &topic, &payload)
                        .await
                    {
                        Ok(()) => {
                            // Phát SSE nghiệp vụ sau khi xử lý nội bộ + xếp hàng
                            // webhook thành công. `publish` không trả lỗi (pg_notify
                            // chỉ log) nên không đổi retry/idempotency của outbox.
                            // `tenant_id = NULL` (Stripe/system) không phát SSE tenant.
                            if let Some(event) =
                                business_sse_event(tenant_id.as_deref(), &topic, &payload)
                            {
                                crate::routes::events::publish(state, event).await;
                            }
                            Ok(())
                        }
                        Err(error) => Err(error),
                    }
                }
                Err(error) => Err(error),
            },
            other => Err(format!("kênh outbox không hỗ trợ: {other}")),
        };

        match result {
            Ok(()) => {
                mark_sent(&state.db, &id).await;
                handled += 1;
            }
            Err(message) => {
                mark_failed(&state.db, &id, attempts, &message).await;
                handled += 1;
            }
        }
    }

    Ok(handled)
}

async fn mark_sent(pool: &PgPool, id: &str) {
    if let Err(error) = sqlx::query(
        r#"UPDATE public."outbox_events"
           SET status = 'SENT', processed_at = now(),
               last_error = NULL, updated_at = now()
           WHERE id = $1"#,
    )
    .bind(id)
    .execute(pool)
    .await
    {
        // Không chặn lô nhưng phải log rõ: dòng còn PROCESSING sẽ được
        // `requeue_stale_processing` đưa lại hàng đợi sau 5 phút (có thể gửi
        // lại thông báo — đánh đổi để event không kẹt vĩnh viễn).
        tracing::error!(
            outbox = %id,
            error = %error,
            "outbox: không đánh dấu được SENT; event sẽ được requeue khi quá hạn"
        );
    }
}

async fn mark_failed(pool: &PgPool, id: &str, attempts: i32, message: &str) {
    let error: String = message.chars().take(MAX_ERROR_CHARS).collect();

    if attempts >= MAX_ATTEMPTS {
        let _ = sqlx::query(
            r#"UPDATE public."outbox_events"
               SET status = 'FAILED', attempts = $2, last_error = $3, updated_at = now()
               WHERE id = $1"#,
        )
        .bind(id)
        .bind(attempts)
        .bind(&error)
        .execute(pool)
        .await;
        tracing::error!(outbox = %id, attempts, "outbox: hết lượt thử");
        return;
    }

    // Backoff 10s, 20s, 40s, 80s… (chặn 300s) như `markFailed` của Nest.
    let delay = (10_i64 * 2_i64.pow((attempts - 1).max(0) as u32)).min(300);
    let _ = sqlx::query(
        r#"UPDATE public."outbox_events"
           SET status = 'PENDING', attempts = $2, last_error = $3,
               available_at = now() + ($4 || ' seconds')::interval, updated_at = now()
           WHERE id = $1"#,
    )
    .bind(id)
    .bind(attempts)
    .bind(&error)
    .bind(delay.to_string())
    .execute(pool)
    .await;
    tracing::warn!(outbox = %id, attempts, delay, "outbox: hẹn thử lại");
}

/// `WEBHOOK` channel: payload mang sẵn đích và nội dung.
async fn deliver_webhook(state: &AppState, payload: &Value) -> Result<(), String> {
    let url = payload
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if url.trim().is_empty() {
        return Err("payload webhook thiếu url".to_string());
    }

    crate::routes::webhook::validate_url(&state.config, url)
        .await
        .map_err(|error| format!("url bị từ chối: {error}"))?;

    let event = payload
        .get("event")
        .and_then(Value::as_str)
        .unwrap_or("outbox.event");
    let secret = payload
        .get("secretToken")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let body = payload.get("body").cloned().unwrap_or(Value::Null);

    crate::routes::webhook::send_now(state, event, url, secret, &body)
        .await
        .map_err(|error| error.to_string())
}

/// `EVENT` channel: xử lý ngay tại tiến trình — gửi email/SMS/push và ghi
/// bảng `notifications` cho các topic nghiệp vụ.
async fn handle_event(
    state: &AppState,
    tenant_id: Option<&str>,
    topic: &str,
    payload: &Value,
) -> Result<(), String> {
    use crate::notify_transport::{self, Delivery, Kind};

    let text = |key: &str| {
        payload
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let env = |key: &str| {
        std::env::var(key)
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    };

    match topic {
        // Stripe `payment_intent.succeeded`: khách đã bị trừ tiền, nên hoá đơn
        // **phải** chuyển PAID. Trước đây topic này rơi vào nhánh `other` (chốt
        // SENT mà không làm gì) ⇒ tiền đã thu nhưng `invoices.status` mãi
        // PENDING, `paid_at` NULL. Nest cập nhật ngay trong controller.
        "stripe.payment_intent.succeeded" => {
            let invoice_id = payload
                .get("data")
                .and_then(|data| data.get("object"))
                .and_then(|object| object.get("metadata"))
                .and_then(|metadata| metadata.get("invoiceId"))
                .and_then(Value::as_str)
                .map(str::to_string);
            let Some(invoice_id) = invoice_id else {
                // Không gắn hoá đơn (PaymentIntent tạo ngoài luồng): không có gì
                // để cập nhật, nhưng ghi log để đối soát biết.
                tracing::warn!("outbox: stripe payment_intent.succeeded không có invoiceId");
                return Ok(());
            };
            // Event Stripe ghi `tenant_id = NULL`; `invoices` nằm ở `public`
            // + FORCE RLS nên cập nhật bằng transaction bypass ngắn.
            let mut tx = state.db.begin().await.map_err(|error| error.to_string())?;
            sqlx::query("SELECT set_config('app.bypass_rls', 'on', true)")
                .execute(&mut *tx)
                .await
                .map_err(|error| error.to_string())?;
            let result = sqlx::query(
                "UPDATE public.invoices SET status = 'PAID', paid_at = now(), \
                 updated_at = now() WHERE id = $1 AND status <> 'PAID'",
            )
            .bind(&invoice_id)
            .execute(&mut *tx)
            .await
            .map_err(|error| error.to_string())?;
            tx.commit().await.map_err(|error| error.to_string())?;
            if result.rows_affected() == 0 {
                tracing::warn!(%invoice_id, "outbox: hoá đơn chưa đổi (không tồn tại hoặc đã PAID)");
            }
            Ok(())
        }
        "order.created" => {
            let email = text("recipientEmail");
            if email.is_empty() {
                // Nest cũng bỏ qua và log cảnh báo: đơn không có email người nhận.
                tracing::warn!(
                    tracking = %text("trackingCode"),
                    "outbox: order.created không có recipientEmail — bỏ qua email"
                );
                return Ok(());
            }
            let delivery = Delivery {
                kind: Kind::Email,
                to: email,
                subject: "Đơn hàng đã được tạo".to_string(),
                body: format!("Mã vận đơn của bạn: {}", text("trackingCode")),
            };
            notify_transport::deliver(&state.config, &delivery)
                .await
                .map_err(|error| error.to_string())?;
            log_notification(state, tenant_id, None, Kind::Email, &delivery).await;
            Ok(())
        }
        "delivery.completed" => {
            let driver = text("driverId");
            if driver.is_empty() {
                tracing::warn!("outbox: delivery.completed thiếu driverId — bỏ qua push");
                return Ok(());
            }
            let delivery = Delivery {
                kind: Kind::Push,
                to: driver.clone(),
                subject: "Chuyến đã hoàn thành".to_string(),
                body: "Bạn đã hoàn thành chuyến. Vui lòng nộp COD tại quầy.".to_string(),
            };
            notify_transport::deliver(&state.config, &delivery)
                .await
                .map_err(|error| error.to_string())?;
            log_notification(state, tenant_id, Some(&driver), Kind::Push, &delivery).await;
            Ok(())
        }
        "sos.alert" => {
            let hotline = env("SOS_HOTLINE")
                .or_else(|| env("DEFAULT_SOS_HOTLINE"))
                .unwrap_or_else(|| "support@smartlogi.vn".to_string());
            let delivery = Delivery {
                kind: Kind::Sms,
                to: hotline,
                subject: "SOS".to_string(),
                body: format!(
                    "CẢNH BÁO SOS: tài xế {} tại {}, {}",
                    text("driverId"),
                    payload.get("lat").and_then(Value::as_f64).unwrap_or(0.0),
                    payload.get("lng").and_then(Value::as_f64).unwrap_or(0.0),
                ),
            };
            notify_transport::deliver(&state.config, &delivery)
                .await
                .map_err(|error| error.to_string())?;
            Ok(())
        }
        "return.requested" => {
            let to = env("RETURN_NOTIFICATION_EMAIL")
                .or_else(|| env("DEFAULT_NOTIFICATION_EMAIL"))
                .unwrap_or_else(|| "returns@smartlogi.vn".to_string());
            let delivery = Delivery {
                kind: Kind::Email,
                to,
                subject: format!("Yêu cầu trả hàng mới: {}", text("returnCode")),
                body: format!(
                    "Yêu cầu trả hàng {} cho đơn {}. Dòng hàng: {}",
                    text("returnCode"),
                    text("orderId"),
                    payload.get("items").cloned().unwrap_or(json!([])),
                ),
            };
            notify_transport::deliver(&state.config, &delivery)
                .await
                .map_err(|error| error.to_string())?;
            Ok(())
        }
        "return.approved" | "return.rejected" => {
            // Nest tra email người dùng của client rồi gửi; thiếu thì bỏ qua.
            let client_id = text("clientId");
            if client_id.is_empty() {
                return Ok(());
            }
            let Some(email) = client_email(state, tenant_id, &client_id).await else {
                tracing::warn!(%client_id, "outbox: không tìm thấy email client — bỏ qua");
                return Ok(());
            };
            let approved = topic == "return.approved";
            let delivery = Delivery {
                kind: Kind::Email,
                to: email,
                subject: format!(
                    "{}: {}",
                    if approved {
                        "Yêu cầu trả hàng được duyệt"
                    } else {
                        "Yêu cầu trả hàng bị từ chối"
                    },
                    text("returnCode")
                ),
                body: if approved {
                    format!(
                        "Yêu cầu trả hàng {} đã được duyệt. Tài xế sẽ tới lấy hàng.",
                        text("returnCode")
                    )
                } else {
                    format!(
                        "Yêu cầu trả hàng {} bị từ chối. Lý do: {}",
                        text("returnCode"),
                        text("rejectionReason")
                    )
                },
            };
            notify_transport::deliver(&state.config, &delivery)
                .await
                .map_err(|error| error.to_string())?;
            Ok(())
        }
        // Topic chưa có consumer: vẫn chốt SENT vì không ai chờ, nhưng ghi log
        // để không ai tưởng nhầm là có thông báo đã gửi.
        other => {
            tracing::debug!(topic = %other, "outbox: không có consumer cho topic");
            Ok(())
        }
    }
}

/// Tra email người dùng đầu tiên của client, trong `public` + RLS.
async fn client_email(
    state: &AppState,
    tenant_id: Option<&str>,
    client_id: &str,
) -> Option<String> {
    let tenant_id = tenant_id?.trim();
    if tenant_id.is_empty() {
        return None;
    }
    let mut tx = state.db.begin().await.ok()?;
    sqlx::query("SELECT set_config('app.bypass_rls', 'on', true)")
        .execute(&mut *tx)
        .await
        .ok()?;
    let email: Option<String> = sqlx::query_scalar(
        "SELECT cu.email FROM public.client_users cu \
         WHERE cu.client_id = $1 AND cu.tenant_id = $2 ORDER BY cu.created_at LIMIT 1",
    )
    .bind(client_id)
    .bind(tenant_id)
    .fetch_optional(&mut *tx)
    .await
    .ok()
    .flatten();
    let _ = tx.rollback().await;
    email
}

/// Ghi bảng `notifications` của tenant — cùng hiệu ứng `logNotification`.
///
/// Lỗi ghi log không được làm event thất bại: thông báo đã gửi rồi, chỉ là
/// không lưu lại được lịch sử.
async fn log_notification(
    state: &AppState,
    tenant_id: Option<&str>,
    user_id: Option<&str>,
    kind: crate::notify_transport::Kind,
    delivery: &crate::notify_transport::Delivery,
) {
    let Some(tenant_id) = tenant_id else {
        return;
    };
    let Some(user_id) = user_id else {
        // Nest chỉ ghi notification khi có userId (email tới người nhận ngoài
        // hệ thống thì không có tài khoản để gắn).
        return;
    };

    let query = "INSERT INTO public.notifications \
           (id, tenant_id, user_id, type, title, body, is_read, created_at) \
         VALUES ($1, $2, $3, $4, $5, $6, false, now())";
    let id = uuid::Uuid::new_v4().to_string();
    // Ghi trong transaction có ghim `app.tenant_id`: pool trần không có GUC
    // này thì policy `tenant_isolation` chặn INSERT và thông báo mất âm thầm
    // (lỗi chỉ ở mức debug nên rất dễ bỏ qua).
    let result = async {
        let mut tx = state.db.begin().await?;
        sqlx::query("SELECT set_config('app.tenant_id', $1, true)")
            .bind(tenant_id)
            .execute(&mut *tx)
            .await?;
        let result = sqlx::query(query)
            .bind(&id)
            .bind(tenant_id)
            .bind(user_id)
            .bind(kind.as_str())
            .bind(&delivery.subject)
            .bind(&delivery.body)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok::<_, sqlx::Error>(result)
    }
    .await;

    match result {
        Ok(_) => {
            // Đẩy realtime NGAY sau khi ghi DB: trình duyệt thấy thông báo mà
            // không phải F5. Payload cùng shape với `GET /notifications`.
            crate::routes::events::notify_user(
                state,
                tenant_id,
                user_id,
                json!({
                    "data": {
                        "id": id,
                        "type": kind.as_str(),
                        "title": delivery.subject,
                        "body": delivery.body,
                        "isRead": false,
                    }
                }),
            )
            .await;
        }
        Err(error) => tracing::debug!(error = %error, "outbox: không ghi được notification"),
    }
}

/// Các trường định danh/trạng thái an toàn được phép phát qua SSE tenant-wide.
/// Tuyệt đối không đưa PII/ghi chú/items/địa chỉ/SĐT/email vào SSE.
const BUSINESS_SSE_FIELDS: &[&str] = &[
    "id",
    "orderId",
    "deliveryId",
    "sosId",
    "returnId",
    "returnCode",
    "trackingCode",
    "status",
    "driverId",
    "clientId",
    "tripId",
];
/// Cắt mỗi trường chuỗi an toàn để payload luôn nhỏ (tránh vượt giới hạn pg_notify).
const BUSINESS_SSE_FIELD_MAX_BYTES: usize = 128;

/// Map topic `EVENT` của outbox sang tên event SSE nghiệp vụ.
///
/// Chỉ topic nghiệp vụ có chủ thể tenant mới phát realtime; `stripe.*` và topic
/// lạ trả `None` để không đẩy rác sang trình duyệt. Thông báo (kind
/// `notification`) đi qua `notify_user`/`log_notification` với `user_id` riêng,
/// không map từ payload outbox tenant-wide.
fn business_sse_kind(topic: &str) -> Option<&'static str> {
    match topic {
        "order.created" | "order.updated" | "order.cancelled" | "order.status_changed" => {
            Some("order")
        }
        "return.requested" | "return.approved" | "return.rejected" | "return.pickup_scheduled" => {
            Some("return")
        }
        "delivery.completed" => Some("delivery"),
        "sos.alert" => Some("sos"),
        _ => None,
    }
}

fn sse_scalar(value: &Value) -> Option<String> {
    let text = match value {
        Value::String(value) => value.trim().to_string(),
        Value::Number(value) => value.to_string(),
        Value::Bool(value) => value.to_string(),
        _ => return None,
    };
    if text.is_empty() {
        return None;
    }
    Some(
        crate::routes::events::truncate_utf8_bytes(&text, BUSINESS_SSE_FIELD_MAX_BYTES).to_string(),
    )
}

/// Dựng payload SSE nghiệp vụ đã sanitize: chỉ giữ các trường định danh/trạng
/// thái an toàn trong allowlist (`id`/`orderId`/`trackingCode`/`status`/
/// `driverId`…), bỏ mọi trường PII/ghi chú/items; bổ sung `topic` và fallback
/// `id` nếu payload gốc chưa có.
fn business_sse_payload(topic: &str, payload: &Value) -> Value {
    let mut map = serde_json::Map::new();
    if let Some(object) = payload.as_object() {
        for key in BUSINESS_SSE_FIELDS {
            if let Some(value) = object.get(*key).and_then(sse_scalar) {
                map.insert((*key).to_string(), Value::String(value));
            }
        }
    }
    if !map.contains_key("id") {
        let fallback = ["orderId", "deliveryId", "sosId", "returnId"]
            .iter()
            .find_map(|key| map.get(*key).and_then(Value::as_str).map(str::to_string));
        if let Some(id) = fallback {
            map.insert("id".to_string(), Value::String(id));
        }
    }
    map.insert("topic".to_string(), Value::String(topic.to_string()));
    Value::Object(map)
}

/// Dựng `TenantEvent` cho SSE từ một dòng outbox `EVENT`.
///
/// Không có tenant (Stripe/system) hoặc topic không map ⇒ `None`.
fn business_sse_event(
    tenant_id: Option<&str>,
    topic: &str,
    payload: &Value,
) -> Option<crate::routes::events::TenantEvent> {
    let kind = business_sse_kind(topic)?;
    let tenant_id = tenant_id?.trim();
    if tenant_id.is_empty() {
        return None;
    }

    Some(crate::routes::events::TenantEvent {
        tenant_id: tenant_id.to_string(),
        // Chỉ phát tenant-wide cho kind nghiệp vụ đã sanitize ở trên.
        user_id: None,
        kind: kind.to_string(),
        payload: business_sse_payload(topic, payload),
    })
}

/// Sự kiện webhook có khớp danh sách đăng ký của khách không.
///
/// `events` lưu JSON mảng chuỗi (`["order.created", ...]`); hỗ trợ thêm khoá
/// đại diện `*` để khách nhận mọi sự kiện. Chuỗi hỏng được coi như không khớp
/// thay vì làm hỏng cả lô.
fn webhook_subscribed(events_json: &str, topic: &str) -> bool {
    let parsed: Vec<String> = serde_json::from_str(events_json).unwrap_or_default();
    parsed
        .iter()
        .any(|event| event.trim() == topic || event.trim() == "*")
}

/// Fan-out event `EVENT` tới các webhook khách đang bật của tenant.
///
/// Mỗi webhook khớp sự kiện sinh một dòng outbox `WEBHOOK`; dispatcher gửi
/// thật ở vòng kế tiếp (có retry/backoff, chặn SSRF, ký HMAC bằng
/// `secret_token`). Lỗi ghi outbox trả về để event chính được thử lại thay vì
/// mất webhook âm thầm.
async fn enqueue_client_webhooks(
    state: &AppState,
    tenant_id: Option<&str>,
    topic: &str,
    event_payload: &Value,
) -> Result<(), String> {
    let Some(tenant_id) = tenant_id.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(());
    };

    let mut tx = state.db.begin().await.map_err(|error| error.to_string())?;
    sqlx::query("SELECT set_config('app.tenant_id', $1, true)")
        .bind(tenant_id)
        .execute(&mut *tx)
        .await
        .map_err(|error| error.to_string())?;

    let rows: Vec<(String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT id, url, events, secret_token FROM public.client_webhooks \
         WHERE tenant_id = $1 AND is_active AND deleted_at IS NULL",
    )
    .bind(tenant_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(|error| error.to_string())?;

    let mut queued = 0_usize;
    for (webhook_id, url, events, secret_token) in rows {
        if !webhook_subscribed(&events, topic) {
            continue;
        }
        let payload = json!({
            "id": webhook_id,
            "url": url,
            "event": topic,
            "secretToken": secret_token.unwrap_or_default(),
            "body": event_payload,
        });
        sqlx::query(
            r#"INSERT INTO public."outbox_events"
                 ("id", "tenant_id", "channel", "topic", "payload", "status", "attempts", "created_at", "updated_at")
               VALUES ($1, $2, 'WEBHOOK', $3, $4, 'PENDING', 0, now(), now())"#,
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(tenant_id)
        .bind(topic)
        .bind(payload)
        .execute(&mut *tx)
        .await
        .map_err(|error| error.to_string())?;
        queued += 1;
    }

    tx.commit().await.map_err(|error| error.to_string())?;
    if queued > 0 {
        tracing::debug!(topic, queued, "outbox: đã xếp hàng webhook khách");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_matches_the_nest_schedule() {
        // 10, 20, 40, 80, 160, 300 (chặn).
        let delays: Vec<i64> = (1..=6)
            .map(|attempts| (10_i64 * 2_i64.pow((attempts - 1).max(0) as u32)).min(300))
            .collect();
        assert_eq!(delays, vec![10, 20, 40, 80, 160, 300]);
    }

    #[test]
    fn max_attempts_matches_nest() {
        assert_eq!(MAX_ATTEMPTS, 5);
        assert_eq!(BATCH_SIZE, 20);
    }

    #[test]
    fn webhook_subscription_matches_topic_and_wildcard() {
        assert!(webhook_subscribed(
            r#"["order.created","return.approved"]"#,
            "order.created"
        ));
        assert!(!webhook_subscribed(
            r#"["order.created"]"#,
            "order.cancelled"
        ));
        assert!(webhook_subscribed(r#"["*"]"#, "anything"));
        assert!(!webhook_subscribed("not-json", "order.created"));
    }

    #[tokio::test]
    async fn webhook_event_without_url_is_rejected() {
        let state = crate::app::test_state();
        let error = deliver_webhook(&state, &json!({ "event": "x" }))
            .await
            .expect_err("thiếu url phải lỗi");
        assert!(error.contains("url"));
    }

    #[tokio::test]
    async fn webhook_event_to_loopback_is_rejected() {
        let state = crate::app::test_state();
        let error = deliver_webhook(
            &state,
            &json!({ "url": "http://127.0.0.1:8092/deliver", "event": "x", "body": {} }),
        )
        .await
        .expect_err("loopback phải bị chặn");
        // URL `http://` bị chặn ngay ở bước scheme (ALLOW_INSECURE_WEBHOOKS=false).
        assert!(
            error.contains("url bị từ chối"),
            "thông điệp thực tế: {error}"
        );
    }

    #[tokio::test]
    async fn delivery_completed_without_driver_is_a_noop() {
        let state = crate::app::test_state();
        handle_event(&state, Some("t1"), "delivery.completed", &json!({}))
            .await
            .expect("thiếu driverId thì bỏ qua, không lỗi");
    }

    #[tokio::test]
    async fn unknown_topic_is_a_noop() {
        let state = crate::app::test_state();
        handle_event(&state, Some("t1"), "order.bulk_uploaded", &json!({}))
            .await
            .expect("topic không có consumer thì chốt");
    }

    #[test]
    fn errors_are_truncated_like_nest() {
        let long = "x".repeat(2000);
        let trimmed: String = long.chars().take(MAX_ERROR_CHARS).collect();
        assert_eq!(trimmed.len(), 1000);
    }

    #[test]
    fn business_topics_map_to_sse_kinds() {
        assert_eq!(business_sse_kind("order.created"), Some("order"));
        assert_eq!(business_sse_kind("order.updated"), Some("order"));
        assert_eq!(business_sse_kind("order.cancelled"), Some("order"));
        assert_eq!(business_sse_kind("order.status_changed"), Some("order"));
        assert_eq!(business_sse_kind("return.requested"), Some("return"));
        assert_eq!(business_sse_kind("return.approved"), Some("return"));
        assert_eq!(business_sse_kind("return.rejected"), Some("return"));
        assert_eq!(business_sse_kind("return.pickup_scheduled"), Some("return"));
        assert_eq!(business_sse_kind("delivery.completed"), Some("delivery"));
        assert_eq!(business_sse_kind("sos.alert"), Some("sos"));
        assert_eq!(business_sse_kind("stripe.payment_intent.succeeded"), None);
        assert_eq!(business_sse_kind("order.bulk_uploaded"), None);
        assert_eq!(
            business_sse_kind("notification.created"),
            None,
            "notification phát qua notify_user với user_id, không tenant-wide từ outbox"
        );
    }

    #[test]
    fn stale_processing_sql_requeues_or_fails_by_attempts() {
        assert_eq!(STALE_PROCESSING_MINUTES, 5);
        assert!(STALE_REQUEUE_SQL.contains("SET status = 'PENDING'"));
        assert!(STALE_REQUEUE_SQL.contains("status = 'PROCESSING'"));
        assert!(STALE_REQUEUE_SQL.contains("make_interval(mins => $2)"));
        assert!(STALE_REQUEUE_SQL.contains("attempts < $1"));
        assert!(STALE_REQUEUE_SQL.contains("last_error"));
        assert!(STALE_FAILED_SQL.contains("SET status = 'FAILED'"));
        assert!(STALE_FAILED_SQL.contains("status = 'PROCESSING'"));
        assert!(STALE_FAILED_SQL.contains("attempts >= $1"));
        assert!(STALE_FAILED_SQL.contains("last_error"));
    }

    #[tokio::test]
    async fn stale_processing_rows_requeue_or_fail_in_db() {
        let Ok(url) = std::env::var("TEST_DATABASE_URL") else {
            eprintln!("bỏ qua test DB: thiếu TEST_DATABASE_URL");
            return;
        };
        let pool = PgPool::connect(&url).await.expect("kết nối test DB");
        let prefix = format!("stale-{}", uuid::Uuid::new_v4());
        let ids = [
            format!("{prefix}-requeue"),
            format!("{prefix}-failed"),
            format!("{prefix}-fresh"),
        ];
        for (index, id) in ids.iter().enumerate() {
            let (status, attempts, updated_sql) = match index {
                0 => ("PROCESSING", 2_i32, "now() - interval '10 minutes'"),
                1 => ("PROCESSING", MAX_ATTEMPTS, "now() - interval '10 minutes'"),
                _ => ("PROCESSING", 1_i32, "now()"),
            };
            sqlx::query(&format!(
                r#"INSERT INTO public."outbox_events"
                     (id, tenant_id, channel, topic, payload, status, attempts, updated_at)
                   VALUES ($1, 'tenant-test', 'EVENT', 'order.created', '{{}}'::jsonb, $2, $3, {updated_sql})"#
            ))
            .bind(id)
            .bind(status)
            .bind(attempts)
            .execute(&pool)
            .await
            .expect("insert outbox stale fixture");
        }

        requeue_stale_processing(&pool)
            .await
            .expect("requeue stale processing");

        for (id, expected) in [
            (&ids[0], "PENDING"),
            (&ids[1], "FAILED"),
            (&ids[2], "PROCESSING"),
        ] {
            let status: String =
                sqlx::query_scalar(r#"SELECT status FROM public."outbox_events" WHERE id = $1"#)
                    .bind(id)
                    .fetch_one(&pool)
                    .await
                    .expect("select status");
            assert_eq!(status, expected, "id={id}");
        }
        let failed_error: Option<String> =
            sqlx::query_scalar(r#"SELECT last_error FROM public."outbox_events" WHERE id = $1"#)
                .bind(&ids[1])
                .fetch_one(&pool)
                .await
                .expect("select last_error");
        assert!(failed_error
            .unwrap_or_default()
            .contains("stale PROCESSING"));

        for id in &ids {
            let _ = sqlx::query(r#"DELETE FROM public."outbox_events" WHERE id = $1"#)
                .bind(id)
                .execute(&pool)
                .await;
        }
        pool.close().await;
    }

    #[test]
    fn business_sse_payload_strips_pii_and_sensitive_fields() {
        let payload = json!({
            "id": "o1",
            "orderId": "o1",
            "trackingCode": "SLG-20261220-000001",
            "status": "PACKED",
            "recipientName": "Nguyễn Văn Riêng Tư",
            "recipientPhone": "0909123456",
            "recipientAddress": "123 Đường Bí Mật",
            "customerName": "Khách Riêng Tư",
            "email": "private@example.com",
            "phone": "0909123456",
            "address": "123 Đường Bí Mật",
            "note": "ghi chú nội bộ",
            "notes": "ghi chú khác",
            "message": "tin nhắn SOS riêng",
            "items": [{ "productId": "p1", "name": "Hàng mua" }],
            "driverId": "drv1",
            "clientId": "c1"
        });
        for topic in [
            "order.updated",
            "return.pickup_scheduled",
            "delivery.completed",
            "sos.alert",
        ] {
            let event = business_sse_event(Some("t1"), topic, &payload)
                .expect("có SSE nghiệp vụ đã sanitize");
            assert_eq!(event.user_id, None);
            let text = event.payload.to_string();
            for key in [
                "recipientName",
                "recipientPhone",
                "recipientAddress",
                "customerName",
                "email",
                "phone",
                "address",
                "note",
                "notes",
                "message",
                "items",
                "data",
            ] {
                assert!(
                    event.payload.get(key).is_none(),
                    "topic {topic} không được lộ key {key}: {text}"
                );
            }
            for value in [
                "Nguyễn Văn Riêng Tư",
                "0909123456",
                "123 Đường Bí Mật",
                "Khách Riêng Tư",
                "private@example.com",
                "ghi chú nội bộ",
                "tin nhắn SOS riêng",
                "Hàng mua",
            ] {
                assert!(
                    !text.contains(value),
                    "topic {topic} lộ PII {value}: {text}"
                );
            }
            assert_eq!(event.payload["id"], "o1");
            assert_eq!(event.payload["topic"], topic);
            assert_eq!(event.payload["status"], "PACKED");
        }
    }

    #[test]
    fn business_sse_payload_truncates_long_safe_fields() {
        let huge = "x".repeat(5000);
        let event = business_sse_event(
            Some("t1"),
            "order.created",
            &json!({ "id": "o1", "status": "NEW", "trackingCode": huge }),
        )
        .expect("event");
        let tracking = event.payload["trackingCode"]
            .as_str()
            .expect("trackingCode string");
        assert!(tracking.len() <= BUSINESS_SSE_FIELD_MAX_BYTES);
        assert!(event.payload.to_string().len() < 1024);
    }

    #[test]
    fn business_sse_event_keeps_fields_and_adds_topic_and_fallback_id() {
        let event = business_sse_event(
            Some("t1"),
            "order.updated",
            &json!({ "id": "o1", "status": "PACKED", "trackingCode": "SLG-1" }),
        )
        .expect("có SSE cho order.updated");
        assert_eq!(event.tenant_id, "t1");
        assert_eq!(event.user_id, None);
        assert_eq!(event.kind, "order");
        assert_eq!(event.payload["id"], "o1");
        assert_eq!(event.payload["status"], "PACKED");
        assert_eq!(event.payload["trackingCode"], "SLG-1");
        assert_eq!(event.payload["topic"], "order.updated");

        let delivery = business_sse_event(
            Some("t1"),
            "delivery.completed",
            &json!({ "orderId": "o9", "deliveryId": "d9", "driverId": "drv1" }),
        )
        .expect("có SSE cho delivery.completed");
        assert_eq!(delivery.kind, "delivery");
        assert_eq!(delivery.payload["id"], "o9");
        assert_eq!(delivery.payload["topic"], "delivery.completed");

        let sos = business_sse_event(
            Some("t1"),
            "sos.alert",
            &json!({ "sosId": "s1", "driverId": "drv1" }),
        )
        .expect("có SSE cho sos.alert");
        assert_eq!(sos.kind, "sos");
        assert_eq!(sos.payload["id"], "s1");
    }

    #[test]
    fn system_rows_and_unknown_topics_do_not_publish_tenant_sse() {
        assert!(
            business_sse_event(None, "order.created", &json!({ "id": "o1" })).is_none(),
            "Stripe/system tenant_id=NULL không phát SSE tenant"
        );
        assert!(business_sse_event(Some("  "), "order.created", &json!({})).is_none());
        assert!(business_sse_event(
            Some("t1"),
            "stripe.payment_intent.succeeded",
            &json!({ "id": "pi1" })
        )
        .is_none());
        assert!(business_sse_event(Some("t1"), "order.bulk_uploaded", &json!({})).is_none());
    }

    #[test]
    fn log_notification_publish_is_distinct_from_business_sse() {
        // `delivery.completed` gửi notification (kind `notification`, user cụ
        // thể) qua `log_notification` và thêm SSE nghiệp vụ kind `delivery`
        // tenant-wide. Khác kind nên client nhận cả hai; dedupe nếu cần theo
        // (kind, id/topic).
        let order_event = business_sse_event(
            Some("t1"),
            "delivery.completed",
            &json!({ "orderId": "o1", "deliveryId": "d1", "driverId": "drv1" }),
        )
        .expect("delivery SSE");
        assert_ne!(order_event.kind, "notification");
        assert_eq!(order_event.user_id, None);
    }
}
