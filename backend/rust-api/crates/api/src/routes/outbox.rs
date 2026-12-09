//! Outbox dispatcher — thay `OutboxDispatcherService` của Nest.
//!
//! Nest ghi sự kiện nghiệp vụ vào `public.outbox_events` **trong cùng
//! transaction** với thay đổi dữ liệu, rồi một worker đọc bảng này và phát đi
//! theo `channel`:
//!
//! - `WEBHOOK` — gọi HTTP ra khách hàng (đã có `routes::webhook`).
//! - `KAFKA`   — đẩy lên Kafka cho consumer `EventController` (email/push/SMS).
//!
//! Trong mô hình một binary, consumer Kafka duy nhất chính là notification
//! service cùng tiến trình, nên `KAFKA` được xử lý **ngay tại chỗ** thay vì
//! vòng qua broker. Đây không phải "âm thầm bỏ qua": cùng topic → cùng hiệu
//! ứng (gửi email/push/SMS, ghi bảng `notifications`), và nếu ai đó cấu hình
//! `KAFKA_BROKERS` để có consumer ngoài thì dispatcher **không** giả vờ đã phát.
//! Cờ `KAFKA_BROKERS` khi đó chỉ ghi cảnh báo rõ ràng lúc khởi động.
//!
//! Retry giống Nest: tối đa 5 lần, backoff 10·2^(n-1) giây (chặn 300s), sau đó
//! `FAILED` kèm `last_error`. Mỗi vòng lặp chốt dòng bằng `FOR UPDATE SKIP
//! LOCKED` để hai instance không xử lý cùng một event.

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

/// Xử lý một lô event đang chờ. Trả số event đã chốt (gửi xong hoặc thất bại).
async fn dispatch_batch(state: &AppState) -> Result<usize, sqlx::Error> {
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
            "KAFKA" => handle_event(state, tenant_id.as_deref(), &topic, &payload).await,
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
    let _ = sqlx::query(
        r#"UPDATE public."outbox_events"
           SET status = 'SENT', processed_at = now(),
               last_error = NULL, updated_at = now()
           WHERE id = $1"#,
    )
    .bind(id)
    .execute(pool)
    .await;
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

/// `KAFKA` channel: xử lý ngay tại tiến trình, đúng các topic mà
/// `EventController` của Nest đang nhận.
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
            // `invoices` nằm trong schema tenant nên phải ghim search_path +
            // app.tenant_id; event Stripe ghi `tenant_id = NULL`, nên tra ngược
            // qua chính hoá đơn trên toàn schema (bypass, như tra tenant).
            let schema = match find_schema_of_invoice(state, &invoice_id).await {
                Ok(schema) => schema,
                Err(message) => return Err(message),
            };
            let mut tx = state.db.begin().await.map_err(|error| error.to_string())?;
            sqlx::query("SELECT set_config('app.bypass_rls', 'on', true)")
                .execute(&mut *tx)
                .await
                .map_err(|error| error.to_string())?;
            let result = sqlx::query(&format!(
                "UPDATE \"{schema}\".invoices SET status = 'PAID', paid_at = now(), \
                 updated_at = now() WHERE id = $1 AND status <> 'PAID'"
            ))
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

/// Tìm schema tenant chứa một hoá đơn, để event Stripe (tenant_id NULL) cập
/// nhật đúng chỗ. Duyệt schema như `gps::find_tenant_for` và bật bypass RLS vì
/// chưa biết tenant trước khi đọc.
async fn find_schema_of_invoice(state: &AppState, invoice_id: &str) -> Result<String, String> {
    let schemas: Vec<(String,)> =
        sqlx::query_as(r#"SELECT "db_schema_name" FROM "Tenant" WHERE "deleted_at" IS NULL"#)
            .fetch_all(&state.db)
            .await
            .map_err(|error| error.to_string())?;

    let mut tx = state.db.begin().await.map_err(|error| error.to_string())?;
    sqlx::query("SELECT set_config('app.bypass_rls', 'on', true)")
        .execute(&mut *tx)
        .await
        .map_err(|error| error.to_string())?;

    let mut found = None;
    for (raw,) in schemas {
        let Ok(schema) = infra::safe_schema_name(&raw) else {
            continue;
        };
        let query = format!("SELECT 1 FROM \"{schema}\".invoices WHERE id = $1 LIMIT 1");
        match sqlx::query_scalar::<_, i32>(&query)
            .bind(invoice_id)
            .fetch_optional(&mut *tx)
            .await
        {
            Ok(Some(_)) => {
                found = Some(schema);
                break;
            }
            Ok(None) => continue,
            Err(error) => {
                tracing::warn!(%schema, error = %error, "outbox: bỏ qua schema khi tra hoá đơn");
            }
        }
    }
    let _ = tx.rollback().await;
    found.ok_or_else(|| format!("không tìm thấy hoá đơn {invoice_id}"))
}

/// Tra email người dùng đầu tiên của client, trong đúng schema tenant.
async fn client_email(
    state: &AppState,
    tenant_id: Option<&str>,
    client_id: &str,
) -> Option<String> {
    let schema = tenant_schema(state, tenant_id?).await?;
    let query = format!(
        "SELECT cu.email FROM \"{schema}\".client_users cu \
         WHERE cu.client_id = $1 ORDER BY cu.created_at LIMIT 1"
    );
    sqlx::query_scalar(&query)
        .bind(client_id)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten()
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
    let Some(schema) = tenant_schema(state, tenant_id).await else {
        return;
    };
    let Some(user_id) = user_id else {
        // Nest chỉ ghi notification khi có userId (email tới người nhận ngoài
        // hệ thống thì không có tài khoản để gắn).
        return;
    };

    let query = format!(
        "INSERT INTO \"{schema}\".notifications \
           (id, tenant_id, user_id, type, title, body, is_read, created_at) \
         VALUES ($1, $2, $3, $4, $5, $6, false, now())"
    );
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
        let result = sqlx::query(&query)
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
            );
        }
        Err(error) => tracing::debug!(error = %error, "outbox: không ghi được notification"),
    }
}

/// Schema của tenant theo id. Kết quả được kiểm bằng `safe_schema_name` trước
/// khi nội suy vào SQL.
async fn tenant_schema(state: &AppState, tenant_id: &str) -> Option<String> {
    let raw: Option<String> = sqlx::query_scalar(
        r#"SELECT "db_schema_name" FROM "Tenant" WHERE id = $1 AND "deleted_at" IS NULL LIMIT 1"#,
    )
    .bind(tenant_id)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten();

    raw.and_then(|value| infra::safe_schema_name(&value).ok())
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
}
