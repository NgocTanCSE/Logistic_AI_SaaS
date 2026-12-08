//! AI service — thay `workers/ai-worker` (TypeScript trên Cloudflare).
//!
//! Giữ nguyên đường dẫn mà FE/portal đang gọi qua gateway:
//! - `POST /api/v1/ai/v1/chat` (chat phân tích, hỗ trợ ảnh base64)
//! - `POST /api/v1/ai/v1/predict/{demand,delivery-time,churn}`
//! - `POST /api/v1/ai/v1/detect/anomalies` (z-score, không gọi LLM)
//! - `POST /api/v1/ai/v1/analyze`
//! - `POST /api/v1/ai/v1/routing/solve`, `POST /api/v1/routing/solve`
//! - `GET|DELETE /api/v1/ai/v1/models`, `PATCH .../models/{id}/activate`
//! - `GET|POST|DELETE /api/v1/ai/v1/feedbacks`, `POST /api/v1/ai/v1/train/{type}`
//!
//! Ba khác biệt có chủ đích so với bản Worker:
//!
//! 1. **Dữ liệu model/feedback lấy từ PostgreSQL** (`ai_models`, `ai_feedbacks`)
//!    thay vì D1 — cùng bảng mà core-api đang đọc, nên không có hai nguồn sự thật.
//! 2. **Không có KV cache**: cache LLM chỉ là tối ưu chi phí; bỏ đi thì chậm hơn
//!    nhưng không sai. Tránh kéo thêm một backend nữa vào binary.
//! 3. **Không có Workers AI binding**: gọi OpenAI nếu có `OPENAI_API_KEY`; không
//!    có thì dùng fallback tất định, **không** trả 500 (endpoint dự báo phải luôn
//!    có câu trả lời, đó là hợp đồng của bản Worker).

use std::time::Duration;

use axum::{
    extract::{Path as AxumPath, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, patch, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;

use crate::{auth::constant_time_eq, error::ApiError, state::AppState};

/// Route public của AI (xác thực riêng bằng JWT hoặc `AI_API_KEY`, giống
/// Worker). Không nằm trong hợp đồng Nest — gateway chuyển thẳng vào đây.
pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/v1/chat", post(chat))
        .route("/v1/predict/demand", post(predict_demand))
        .route("/v1/predict/delivery-time", post(predict_delivery_time))
        .route("/v1/predict/churn", post(predict_churn))
        .route("/v1/detect/anomalies", post(detect_anomalies))
        .route("/v1/analyze", post(analyze))
        .route(
            "/v1/routing/solve",
            post(solve_routing_endpoint).get(routing_help),
        )
        .route("/v1/models", get(list_models))
        .route(
            "/v1/models/{id}",
            axum::routing::delete(delete_model).patch(update_model),
        )
        .route("/v1/models/{id}/activate", patch(activate_model))
        .route("/v1/feedback", post(create_feedback))
        .route("/v1/feedbacks", get(list_feedbacks))
        .route("/v1/feedbacks/{id}", axum::routing::delete(delete_feedback))
        .route("/v1/train/{kind}", post(train))
}

/// Mount tại `/api/v1/routing/solve` (logistics-service gọi trực tiếp).
pub fn bare_routing_router() -> Router<AppState> {
    Router::new().route(
        "/routing/solve",
        post(solve_routing_endpoint).get(routing_help),
    )
}

async fn routing_help() -> Json<Value> {
    Json(json!({
        "ok": false,
        "message": "routing/solve nhận POST với { locations, vehicles, depot_index }.",
    }))
}

/// Xác thực cho nhóm route AI.
///
/// Hợp đồng của bản Worker: **JWT người dùng HOẶC `AI_API_KEY`** cho service nội
/// bộ. Ở bản Rust, nhóm route AI được mount trong nhánh public của router (để
/// gateway không phải giữ 2 bộ xác thực) nhưng tự kiểm token tại đây — JWT được
/// verify bằng cùng `JWT_SECRET`, API key so constant-time.
///
/// Trả `tenant_id` để đọc model/feedback của đúng tenant.
fn authorize(state: &AppState, headers: &HeaderMap) -> Result<String, ApiError> {
    let header = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    let bearer = header.strip_prefix("Bearer ").unwrap_or(header).trim();
    let api_key_header = headers
        .get("x-ai-api-key")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .trim();

    if let Some(expected) = state.config.ai_api_key.as_deref() {
        if constant_time_eq(api_key_header, expected) || constant_time_eq(bearer, expected) {
            return Ok("__system__".to_string());
        }
    }

    if !bearer.is_empty() {
        if let Ok(data) = crate::jwt::verify_access(bearer, &state.config.jwt_secret) {
            return Ok(if data.tenant_id.is_empty() {
                "__system__".to_string()
            } else {
                data.tenant_id
            });
        }
    }

    Err(ApiError::Unauthorized)
}

// ---------------------------------------------------------------------------
// LLM
// ---------------------------------------------------------------------------

const SYSTEM_FORECAST: &str =
    "You are SmartLogi AI, a logistics forecasting engine. Reply with a single JSON object only — no prose, no markdown.";

fn env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn llm_model() -> String {
    env("CLOUDFLARE_MODEL")
        .or_else(|| env("DEFAULT_MODEL"))
        .unwrap_or_else(|| "gpt-4o-mini".to_string())
}

struct LlmClient {
    client: reqwest::Client,
    api_key: Option<String>,
    model: String,
}

impl LlmClient {
    fn new() -> Self {
        Self {
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(60))
                .build()
                .unwrap_or_default(),
            api_key: env("OPENAI_API_KEY"),
            model: llm_model(),
        }
    }

    fn configured(&self) -> bool {
        self.api_key.is_some()
    }

    /// Gọi chat completion. Không cấu hình key ⇒ `Err` để caller dùng fallback
    /// tất định; **không** trả chuỗi rỗng giả vờ đã trả lời.
    async fn complete(&self, system: &str, user: &str) -> Result<String, String> {
        let Some(api_key) = self.api_key.as_deref() else {
            return Err("chưa cấu hình OPENAI_API_KEY".to_string());
        };

        let payload = json!({
            "model": self.model,
            "messages": [
                { "role": "system", "content": system },
                { "role": "user", "content": user },
            ],
            "max_tokens": 1024,
        });

        let response = self
            .client
            .post("https://api.openai.com/v1/chat/completions")
            .bearer_auth(api_key)
            .json(&payload)
            .send()
            .await
            .map_err(|error| format!("không gọi được OpenAI: {error}"))?;

        if !response.status().is_success() {
            let status = response.status();
            let body: String = response
                .text()
                .await
                .unwrap_or_default()
                .chars()
                .take(300)
                .collect();
            return Err(format!("OpenAI trả {status}: {body}"));
        }

        let value: Value = response
            .json()
            .await
            .map_err(|error| format!("phản hồi OpenAI không phải JSON: {error}"))?;

        Ok(value
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string())
    }

    /// Gọi vision (ảnh base64). Thiếu key ⇒ lỗi để caller trả lời không có ảnh.
    async fn complete_vision(
        &self,
        system: &str,
        user: &str,
        images: &[String],
    ) -> Result<String, String> {
        let Some(api_key) = self.api_key.as_deref() else {
            return Err("chưa cấu hình OPENAI_API_KEY".to_string());
        };

        let mut content: Vec<Value> = vec![json!({ "type": "text", "text": user })];
        for image in images {
            let url = if let Some(rest) = image.strip_prefix("data:") {
                format!("data:{rest}")
            } else {
                format!("data:image/jpeg;base64,{image}")
            };
            content.push(json!({ "type": "image_url", "image_url": { "url": url } }));
        }

        let payload = json!({
            "model": "gpt-4o-mini",
            "messages": [
                { "role": "system", "content": system },
                { "role": "user", "content": content },
            ],
            "max_tokens": 1024,
        });

        let response = self
            .client
            .post("https://api.openai.com/v1/chat/completions")
            .bearer_auth(api_key)
            .json(&payload)
            .send()
            .await
            .map_err(|error| format!("không gọi được OpenAI: {error}"))?;

        if !response.status().is_success() {
            let status = response.status();
            return Err(format!("OpenAI Vision trả {status}"));
        }

        let value: Value = response
            .json()
            .await
            .map_err(|error| format!("phản hồi OpenAI không phải JSON: {error}"))?;

        Ok(value
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string())
    }
}

/// Bóc JSON khỏi văn bản LLM (model hay bọc trong ```json fences).
pub fn parse_json_payload(raw: &str) -> Option<Value> {
    let cleaned = raw
        .replace("```json", "")
        .replace("```", "")
        .trim()
        .to_string();
    serde_json::from_str(&cleaned).ok()
}

// ---------------------------------------------------------------------------
// Chat
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct ChatMessage {
    #[serde(default)]
    role: String,
    #[serde(default)]
    content: Value,
}

#[derive(Debug, Deserialize, Default)]
struct ChatBody {
    #[serde(default)]
    messages: Vec<ChatMessage>,
    #[serde(default)]
    context: Option<String>,
    #[serde(default)]
    images: Option<Vec<String>>,
    #[serde(rename = "conversation_id", default)]
    conversation_id: Option<String>,
}

async fn chat(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ChatBody>,
) -> Result<Json<Value>, ApiError> {
    authorize(&state, &headers)?;

    let system = [
        "Bạn là trợ lý AI phân tích logistics của SmartLogi. Trả lời ngắn gọn, dựa trên dữ liệu đơn hàng, tồn kho và vận chuyển.",
        body.context.as_deref().unwrap_or_default(),
    ]
    .iter()
    .filter(|line| !line.is_empty())
    .copied()
    .collect::<Vec<_>>()
    .join("\n");

    let user_text = body
        .messages
        .iter()
        .map(|message| {
            let text = message
                .content
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| message.content.to_string());
            format!("[{}] {}", message.role, text)
        })
        .collect::<Vec<_>>()
        .join("\n");

    let llm = LlmClient::new();
    let images = body.images.unwrap_or_default();

    let content = if !images.is_empty() && llm.configured() {
        match llm.complete_vision(&system, &user_text, &images).await {
            Ok(text) => text,
            Err(error) => {
                tracing::warn!(%error, "ai: vision thất bại, dùng fallback văn bản");
                let fallback = rule_based_fallback(&user_text);
                format!(
                    "{fallback}\n\n(Lưu ý: ảnh đã được tải lên nhưng không phân tích được: {error})"
                )
            }
        }
    } else {
        match llm.complete(&system, &user_text).await {
            Ok(text) if !text.trim().is_empty() => text,
            Ok(_) => rule_based_fallback(&user_text),
            Err(error) => {
                // LLM lỗi (timeout, 401, hết quota) phải để lại dấu vết: nuốt im
                // lặng khiến "chat luôn trả lời chung chung" mà không ai biết
                // khoá đã hết hạn.
                tracing::warn!(%error, "ai: gọi LLM thất bại, dùng fallback");
                rule_based_fallback(&user_text)
            }
        }
    };

    let conversation = body
        .conversation_id
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());

    Ok(Json(json!({
        "ok": true,
        "conversation_id": conversation,
        "role": "assistant",
        "content": content,
    })))
}

/// Fallback tất định, mô tả đúng chức năng hệ thống. Giữ nguyên văn bản của bản
/// Worker để câu trả lời không đổi khi chuyển sang Rust.
pub fn rule_based_fallback(user: &str) -> String {
    let text = user.to_lowercase();

    if text.contains("đơn hàng") || text.contains("order") {
        return "Trong SmartLogi, quản lý đơn hàng bao gồm: tạo đơn mới (POST /api/v1/orders), cập nhật trạng thái (PATCH /api/v1/orders/:id), huỷ đơn (POST /api/v1/orders/:id/cancel), xem tracking events (GET /api/v1/orders/:id/tracking), tra cứu công khai (GET /api/v1/public/track/:code). Trạng thái: NEW, UNASSIGNED, PENDING_PICKUP, PICKING, PACKED, IN_TRANSIT, OUT_FOR_DELIVERY, DELIVERED, FAILED, RETURN_REQUESTED, RETURNED, CANCELLED.".to_string();
    }
    if text.contains("tồn kho") || text.contains("inventory") {
        return "Hệ thống tồn kho SmartLogi hỗ trợ: xem tồn (GET /api/v1/inventory), nhận hàng (POST /api/v1/inventory/receive), điều chỉnh (POST /api/v1/inventory/adjust), chuyển kho (POST /api/v1/inventory/transfer), kiểm kê (GET/POST /api/v1/inventory/cycle-counts), và quản lý kho/zone/rack/bin.".to_string();
    }
    if text.contains("vận chuyển") || text.contains("logistics") || text.contains("trip") {
        return "Vận tải gồm quản lý chuyến (GET/POST /api/v1/logistics/trips), điều phối (POST /api/v1/trips/:id/assign), đội xe (GET /api/v1/vehicles/fleet), tài xế (GET /api/v1/drivers) và tối ưu tuyến (POST /api/v1/routing/solve). Vị trí cập nhật qua thiết bị GPS.".to_string();
    }
    if text.contains("tài khoản")
        || text.contains("auth")
        || text.contains("login")
        || text.contains("đăng nhập")
    {
        return "Xác thực qua IAM: đăng nhập (POST /api/v1/tenant/auth/login), làm mới token (POST /api/v1/tenant/auth/refresh), quên/đặt lại mật khẩu, và quản lý API key. JWT Bearer gửi trong header Authorization.".to_string();
    }
    if text.contains("admin") || text.contains("quản trị") || text.contains("dashboard") {
        return "Bảng điều khiển quản trị: người dùng (GET /api/v1/tenant/users), vai trò & quyền (GET /api/v1/tenant/roles), cài đặt tenant (GET /api/v1/tenant/settings), hoá đơn & thanh toán (GET /api/v1/tenant/billing), audit log.".to_string();
    }
    if text.contains("ai") || text.contains("predict") || text.contains("dự báo") {
        return "AI cung cấp: chat phân tích (POST /api/v1/ai/v1/chat), dự báo nhu cầu (POST /api/v1/ai/v1/predict/demand), thời gian giao (POST /api/v1/ai/v1/predict/delivery-time), churn (POST /api/v1/ai/v1/predict/churn), phát hiện bất thường (POST /api/v1/ai/v1/detect/anomalies), và quản lý model/feedback.".to_string();
    }
    if text.contains("track") || text.contains("theo dõi") {
        return "Theo dõi đơn công khai: GET /api/v1/public/track/:trackingCode, không cần đăng nhập. Trang tra cứu nằm ở /track/:code của Customer Portal.".to_string();
    }
    if text.contains("webhook") || text.contains("notification") || text.contains("thông báo") {
        return "Webhook & thông báo: đăng ký webhook nhận sự kiện đơn, nhận cảnh báo SOS, và gửi thông báo qua email/SMS/push theo cấu hình của tenant.".to_string();
    }
    if text.contains("gps") || text.contains("vị trí") {
        return "Thu thập GPS: thiết bị gửi điểm qua UDP 8091 hoặc POST /api/v1/gps/ingest bằng GPS_AUTH_TOKEN; app tài xế gửi lô qua POST /api/v1/mobile/gps-batch.".to_string();
    }
    if text.contains("help") || text.contains("giúp") || text.contains("gì") {
        return "Tôi là trợ lý AI SmartLogi. Hỏi tôi về: đơn hàng, tồn kho, vận chuyển, tài khoản, quản trị, AI dự báo, theo dõi, webhook, GPS.".to_string();
    }

    "Tôi là trợ lý AI phân tích logistics của SmartLogi. Tôi có thể giải thích chức năng hệ thống (đơn hàng, tồn kho, vận chuyển, quản trị, AI), phân tích dữ liệu và dự báo nhu cầu/thời gian giao. Bạn muốn hỏi gì?".to_string()
}

// ---------------------------------------------------------------------------
// Dự báo
// ---------------------------------------------------------------------------

fn number_field(body: &Value, key: &str) -> Option<f64> {
    body.get(key).and_then(Value::as_f64)
}

fn boolean_field(body: &Value, key: &str) -> Option<bool> {
    body.get(key).and_then(Value::as_bool)
}

pub fn fallback_demand(item_count: f64, day_of_week: f64, hour: f64) -> f64 {
    let factor = if day_of_week >= 5.0 { 0.8 } else { 1.1 }
        * if (9.0..=18.0).contains(&hour) {
            1.2
        } else {
            0.7
        };
    (item_count * 12.5 * factor * 100.0).round() / 100.0
}

pub fn fallback_delivery(hour: f64, is_weekend: bool) -> f64 {
    let weekend: f64 = if is_weekend { 1.4 } else { 1.0 };
    let peak: f64 = if (9.0..=18.0).contains(&hour) {
        1.1
    } else {
        0.9
    };
    (40.0_f64 * weekend * peak).round()
}

pub fn fallback_churn(days_since_last_order: f64, total_orders: f64) -> f64 {
    let x = days_since_last_order / 15.0 - 4.0 + (total_orders + 1.0).ln() / 2.0;
    let probability = 1.0 / (1.0 + (-x).exp());
    (probability * 1000.0).round() / 1000.0
}

async fn latest_model_id(state: &AppState, tenant_id: &str, kind: &str) -> Option<String> {
    let schema = tenant_schema(state, tenant_id).await?;
    let query = format!(
        "SELECT id FROM \"{schema}\".ai_models \
         WHERE \"type\" = $1 AND is_current = true AND deleted_at IS NULL \
         ORDER BY trained_at DESC LIMIT 1"
    );
    match sqlx::query_scalar(&query)
        .bind(kind)
        .fetch_optional(&state.db)
        .await
    {
        Ok(id) => id,
        Err(error) => {
            // Phân biệt "không có model hiện hành" (None, bình thường) với lỗi
            // DB (schema hỏng/quyền). Gộp cả hai thành None làm endpoint trả 503
            // "không có model" sai nguyên nhân và mất dấu vết chẩn đoán.
            tracing::warn!(%error, "ai: không đọc được model hiện hành");
            None
        }
    }
}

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

async fn predict_demand(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let tenant = authorize(&state, &headers)?;
    let day = number_field(&body, "day_of_week").unwrap_or(1.0);
    let hour = number_field(&body, "hour").unwrap_or(12.0);
    let items = number_field(&body, "item_count").unwrap_or(1.0);

    let llm = LlmClient::new();
    let mut predicted = fallback_demand(items.max(0.0), day, hour);
    let mut source = "fallback";

    if llm.configured() {
        let prompt = format!(
            "Forecast demand weight in kg. day_of_week={day}, hour={hour}, item_count={items}. \
             Return JSON {{\"predicted_weight_kg\": number}}."
        );
        if let Ok(text) = llm.complete(SYSTEM_FORECAST, &prompt).await {
            if let Some(value) = parse_json_payload(&text)
                .as_ref()
                .and_then(|parsed| number_field(parsed, "predicted_weight_kg"))
            {
                if value.is_finite() && value > 0.0 {
                    predicted = value;
                    source = "llm";
                }
            }
        }
    }

    let model = latest_model_id(&state, &tenant, "demand")
        .await
        .unwrap_or_else(|| "llm-demand-v1".to_string());

    Ok(Json(json!({
        "ok": true,
        "predicted_weight_kg": predicted,
        "model_path": model,
        "features": { "day_of_week": day, "hour": hour, "item_count": items },
        "source": source,
        "model_kind": "prompt-llm",
    })))
}

async fn predict_delivery_time(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let tenant = authorize(&state, &headers)?;
    let day = number_field(&body, "day_of_week").unwrap_or(1.0);
    let hour = number_field(&body, "hour").unwrap_or(12.0);
    let weekend = boolean_field(&body, "is_weekend").unwrap_or(false);

    let llm = LlmClient::new();
    let mut predicted = fallback_delivery(hour, weekend);
    let mut source = "fallback";

    if llm.configured() {
        let prompt = format!(
            "Estimate delivery duration in minutes. day_of_week={day}, hour={hour}, \
             is_weekend={weekend}. Return JSON {{\"predicted_duration_minutes\": number}}."
        );
        if let Ok(text) = llm.complete(SYSTEM_FORECAST, &prompt).await {
            if let Some(value) = parse_json_payload(&text)
                .as_ref()
                .and_then(|parsed| number_field(parsed, "predicted_duration_minutes"))
            {
                if value.is_finite() && value > 0.0 {
                    predicted = value;
                    source = "llm";
                }
            }
        }
    }

    let model = latest_model_id(&state, &tenant, "delivery_time")
        .await
        .unwrap_or_else(|| "llm-delivery-v1".to_string());

    Ok(Json(json!({
        "ok": true,
        "predicted_duration_minutes": predicted,
        "model_path": model,
        "features": { "day_of_week": day, "hour": hour, "is_weekend": weekend },
        "source": source,
        "model_kind": "prompt-llm",
    })))
}

async fn predict_churn(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    authorize(&state, &headers)?;

    let orders = number_field(&body, "total_orders").unwrap_or(1.0);
    let days = number_field(&body, "days_since_last_order").unwrap_or(30.0);

    let llm = LlmClient::new();
    let mut source = "fallback";
    let mut probability = fallback_churn(days.max(0.0), orders.max(0.0));

    if llm.configured() {
        let prompt = format!(
            "Predict customer churn. total_orders={orders}, avg_order_value={}, total_cod={}, \
             days_since_last_order={days}, customer_lifetime_days={}, orders_per_month={}. \
             Return JSON {{\"churn_probability\":0-1,\"will_churn\":true/false,\
             \"risk_level\":\"low\"|\"medium\"|\"high\"}}.",
            number_field(&body, "avg_order_value").unwrap_or(0.0),
            number_field(&body, "total_cod").unwrap_or(0.0),
            number_field(&body, "customer_lifetime_days").unwrap_or(0.0),
            number_field(&body, "orders_per_month").unwrap_or(0.0),
        );
        if let Ok(text) = llm.complete(SYSTEM_FORECAST, &prompt).await {
            if let Some(value) = parse_json_payload(&text)
                .as_ref()
                .and_then(|parsed| number_field(parsed, "churn_probability"))
            {
                if value.is_finite() && (0.0..=1.0).contains(&value) {
                    probability = value;
                    source = "llm";
                }
            }
        }
    }

    let risk = if probability > 0.7 {
        "high"
    } else if probability > 0.4 {
        "medium"
    } else {
        "low"
    };

    Ok(Json(json!({
        "ok": true,
        "churn_probability": probability,
        "will_churn": probability > 0.5,
        "risk_level": risk,
        "model_path": "llm-churn-v1",
        "source": source,
        "model_kind": "prompt-llm",
    })))
}

// ---------------------------------------------------------------------------
// Phát hiện bất thường (z-score)
// ---------------------------------------------------------------------------

/// Trả danh sách bản ghi kèm `is_anomaly`, `anomaly_score`, `z_scores`.
///
/// Tách hàm để test không cần HTTP/DB.
pub fn detect_anomaly_rows(rows: &[Value]) -> Vec<Value> {
    if rows.is_empty() {
        return Vec::new();
    }

    // Cột số = cột có mặt ở mọi dòng và đều là number.
    let columns: Vec<String> = rows[0]
        .as_object()
        .map(|object| {
            object
                .keys()
                .filter(|key| {
                    rows.iter()
                        .all(|row| row.get(key.as_str()).map(Value::is_number).unwrap_or(false))
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default();

    let mut stats: Vec<(String, f64, f64)> = Vec::with_capacity(columns.len());
    for column in &columns {
        let values: Vec<f64> = rows
            .iter()
            .filter_map(|row| row.get(column).and_then(Value::as_f64))
            .collect();
        let mean = if values.is_empty() {
            0.0
        } else {
            values.iter().sum::<f64>() / values.len() as f64
        };
        let std = if values.len() < 2 {
            0.0
        } else {
            let variance = values
                .iter()
                .map(|value| (value - mean).powi(2))
                .sum::<f64>()
                / (values.len() - 1) as f64;
            variance.sqrt()
        };
        stats.push((column.clone(), mean, std));
    }

    rows.iter()
        .map(|row| {
            let mut score = 0.0_f64;
            let mut z_scores = serde_json::Map::new();
            for (column, mean, std) in &stats {
                let value = row.get(column).and_then(Value::as_f64).unwrap_or(0.0);
                let z = if *std > 0.0 {
                    ((value - mean) / std).abs()
                } else {
                    0.0
                };
                z_scores.insert(column.clone(), json!(z));
                if z > score {
                    score = z;
                }
            }

            let mut output = row.as_object().cloned().unwrap_or_default();
            output.insert("is_anomaly".to_string(), json!(score > 3.0));
            output.insert(
                "anomaly_score".to_string(),
                json!((score * 1000.0).round() / 1000.0),
            );
            output.insert("z_scores".to_string(), Value::Object(z_scores));
            Value::Object(output)
        })
        .collect()
}

async fn detect_anomalies(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    authorize(&state, &headers)?;

    let rows: Vec<Value> = body
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| {
            body.get("data")
                .and_then(|data| data.get("items"))
                .and_then(Value::as_array)
                .cloned()
        })
        .unwrap_or_default();

    let results = detect_anomaly_rows(&rows);
    let anomalies = results
        .iter()
        .filter(|row| row.get("is_anomaly").and_then(Value::as_bool) == Some(true))
        .count();

    Ok(Json(json!({
        "ok": true,
        "total_analyzed": results.len(),
        "anomalies_detected": anomalies,
        "results": results,
    })))
}

async fn analyze(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    authorize(&state, &headers)?;

    let payload = body.get("payload").cloned().unwrap_or(body);
    let llm = LlmClient::new();

    if !llm.configured() {
        return Err(ApiError::Unavailable(
            "Phân tích payload cần LLM; đặt OPENAI_API_KEY để bật.".to_string(),
        ));
    }

    let prompt = format!(
        "Analyze this logistics payload and return JSON with fields: summary, risks[], recommendations[].\n{payload}"
    );
    let text = llm
        .complete(SYSTEM_FORECAST, &prompt)
        .await
        .map_err(ApiError::Unavailable)?;

    let parsed = parse_json_payload(&text).ok_or_else(|| {
        ApiError::Unavailable("LLM không trả JSON hợp lệ cho phân tích payload.".to_string())
    })?;

    let mut output = serde_json::Map::new();
    output.insert("ok".to_string(), json!(true));
    if let Some(object) = parsed.as_object() {
        for (key, value) in object {
            output.insert(key.clone(), value.clone());
        }
    }
    Ok(Json(Value::Object(output)))
}

// ---------------------------------------------------------------------------
// VRP heuristic (nearest-neighbour + 2-opt, haversine × 1.41)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
struct RouteStop {
    id: String,
    lat: f64,
    lng: f64,
    #[serde(default)]
    demand: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
struct RouteVehicle {
    id: String,
    capacity: f64,
}

const EARTH_R: f64 = 6_371_000.0;

fn haversine(a: &RouteStop, b: &RouteStop) -> f64 {
    let to_rad = |degrees: f64| degrees * std::f64::consts::PI / 180.0;
    let d_lat = to_rad(b.lat - a.lat);
    let d_lon = to_rad(b.lng - a.lng);
    let lat1 = to_rad(a.lat);
    let lat2 = to_rad(b.lat);
    let s = (d_lat / 2.0).sin().powi(2) + (d_lon / 2.0).sin().powi(2) * lat1.cos() * lat2.cos();
    let c = 2.0 * s.sqrt().atan2((1.0 - s).sqrt());
    EARTH_R * c
}

/// Khoảng cách "đường bộ" ước lượng: haversine × 1.41 (hệ số đường vòng).
fn dist_int(a: &RouteStop, b: &RouteStop) -> i64 {
    (haversine(a, b) * 1.41).floor() as i64
}

fn route_distance(stops: &[RouteStop], order: &[usize]) -> i64 {
    if order.len() < 2 {
        return 0;
    }
    order
        .windows(2)
        .map(|pair| dist_int(&stops[pair[0]], &stops[pair[1]]))
        .sum()
}

fn two_opt(stops: &[RouteStop], order: &[usize]) -> Vec<usize> {
    let mut best = order.to_vec();
    let mut improved = true;
    while improved {
        improved = false;
        let mut i = 1;
        while i + 2 < best.len() {
            let mut k = i + 1;
            while k + 1 < best.len() {
                let a = best[i - 1];
                let b = best[i];
                let c = best[k];
                let d = best[k + 1];
                let before = dist_int(&stops[a], &stops[b]) + dist_int(&stops[c], &stops[d]);
                let after = dist_int(&stops[a], &stops[c]) + dist_int(&stops[b], &stops[d]);
                if after < before {
                    best[i..=k].reverse();
                    improved = true;
                }
                k += 1;
            }
            i += 1;
        }
    }
    best
}

fn solver_meta() -> Value {
    json!({
        "solver": "nearest-neighbour+2-opt",
        "time_windows": false,
        "road_matrix": false,
        "distance_model": "haversine*1.41",
        "capacity_unit": "demand_units",
    })
}

/// Giải tuyến. Hợp đồng giống `solveRouting` của bản Worker.
fn solve_routing(stops: &[RouteStop], vehicles: &[RouteVehicle], depot_index: usize) -> Value {
    if stops.is_empty() {
        return json!({
            "ok": false,
            "error": "Missing locations or vehicles",
            "meta": solver_meta(),
        });
    }
    if depot_index >= stops.len() {
        return json!({
            "ok": false,
            "error": format!(
                "Depot index {depot_index} out of range (0-{})",
                stops.len().saturating_sub(1)
            ),
            "meta": solver_meta(),
        });
    }

    let n = stops.len();
    let mut matrix = vec![vec![0_i64; n]; n];
    for i in 0..n {
        for j in (i + 1)..n {
            let distance = dist_int(&stops[i], &stops[j]);
            matrix[i][j] = distance;
            matrix[j][i] = distance;
        }
    }

    let mut unassigned: Vec<bool> = (0..n).map(|index| index != depot_index).collect();
    let mut routes: Vec<Value> = Vec::new();
    let mut total_distance = 0_i64;

    for vehicle in vehicles {
        if !unassigned.iter().any(|assigned| *assigned) {
            break;
        }

        let mut load = 0.0_f64;
        let mut order = vec![depot_index];
        let mut current = depot_index;

        loop {
            let mut best: Option<(usize, i64)> = None;
            for (index, pending) in unassigned.iter().enumerate() {
                if !pending {
                    continue;
                }
                let demand = stops[index].demand.unwrap_or(0.0);
                if load + demand > vehicle.capacity {
                    continue;
                }
                let distance = matrix[current][index];
                if best
                    .map(|(_, best_distance)| distance < best_distance)
                    .unwrap_or(true)
                {
                    best = Some((index, distance));
                }
            }

            let Some((index, _)) = best else { break };
            order.push(index);
            load += stops[index].demand.unwrap_or(0.0);
            unassigned[index] = false;
            current = index;
        }

        if order.len() <= 1 {
            continue;
        }
        order.push(depot_index);

        let optimized = two_opt(stops, &order);
        let distance = route_distance(stops, &optimized);

        let route: Vec<Value> = optimized[..optimized.len() - 1]
            .iter()
            .map(|index| {
                json!({
                    "id": stops[*index].id,
                    "lat": stops[*index].lat,
                    "lng": stops[*index].lng,
                })
            })
            .collect();

        routes.push(json!({
            "vehicle_id": vehicle.id,
            "route": route,
            "distance_meters": distance,
            // `route` có depot ở đầu (depot đóng vòng đã bị cắt), nên số điểm
            // giao = len - 1. Bản Worker tính `len - 2` nên báo thiếu một điểm
            // trên mỗi tuyến.
            "stops": route.len().saturating_sub(1),
        }));
        total_distance += distance;
    }

    // Bản Worker lọc `route.length > 2`, tức là **bỏ luôn** tuyến chỉ có một
    // điểm giao — điểm đó vẫn bị coi là đã gán (không còn trong `unassigned`)
    // nhưng không xuất hiện trong response: mất điểm mà vẫn báo `ok: true`.
    // Ở đây chỉ bỏ tuyến rỗng (chỉ có depot), giữ tuyến một điểm.
    let valid: Vec<Value> = routes
        .into_iter()
        .filter(|route| {
            route
                .get("route")
                .and_then(Value::as_array)
                .map(|items| items.len() > 1)
                .unwrap_or(false)
        })
        .collect();

    let left = unassigned.iter().filter(|pending| **pending).count();
    if left > 0 {
        return json!({
            "ok": false,
            "routes": valid,
            "total_distance_meters": total_distance,
            "total_vehicles": valid.len(),
            "error": format!("No feasible solution: {left} location(s) unassigned"),
            "meta": solver_meta(),
        });
    }

    json!({
        "ok": true,
        "routes": valid,
        "total_distance_meters": total_distance,
        "total_vehicles": valid.len(),
        "meta": solver_meta(),
    })
}

#[derive(Debug, Deserialize, Default)]
struct SolveBody {
    #[serde(default)]
    locations: Vec<RouteStop>,
    #[serde(default)]
    vehicles: Vec<RouteVehicle>,
    #[serde(default)]
    depot_index: Option<usize>,
}

async fn solve_routing_endpoint(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<SolveBody>,
) -> Result<Json<Value>, ApiError> {
    authorize(&state, &headers)?;

    if body.locations.is_empty() {
        return Err(ApiError::BadRequest(
            "locations là bắt buộc và không được rỗng.".to_string(),
        ));
    }
    // Chặn trước khi cấp phát ma trận n²: 60k điểm (một body ~2MB) sinh ma trận
    // 60k² × 8 byte ≈ 28 GB ⇒ OOM cả tiến trình, chỉ cần 1 JWT hợp lệ. VRP trên
    // hơn vài trăm điểm cũng không còn ý nghĩa thực tế cho một chuyến.
    const MAX_ROUTING_POINTS: usize = 500;
    if body.locations.len() > MAX_ROUTING_POINTS {
        return Err(ApiError::BadRequest(format!(
            "Tối đa {MAX_ROUTING_POINTS} điểm mỗi lần tối ưu, nhận {}.",
            body.locations.len()
        )));
    }

    Ok(Json(solve_routing(
        &body.locations,
        &body.vehicles,
        body.depot_index.unwrap_or(0),
    )))
}

// ---------------------------------------------------------------------------
// Models / feedbacks (PostgreSQL, schema tenant)
// ---------------------------------------------------------------------------

const MODEL_SELECT: &str = "id, name, version, \"type\", accuracy::float8 AS accuracy, \
     model_path, is_current, trained_at, metadata, created_at, updated_at";

fn model_json(row: &sqlx::postgres::PgRow) -> Value {
    json!({
        "id": row.try_get::<String, _>("id").unwrap_or_default(),
        "name": row.try_get::<String, _>("name").unwrap_or_default(),
        "version": row.try_get::<String, _>("version").unwrap_or_default(),
        "type": row.try_get::<String, _>("type").unwrap_or_default(),
        "accuracy": row.try_get::<Option<f64>, _>("accuracy").ok().flatten(),
        "modelPath": row.try_get::<Option<String>, _>("model_path").ok().flatten(),
        "isCurrent": row.try_get::<bool, _>("is_current").unwrap_or(false),
        "trainedAt": row.try_get::<Option<infra::DbTime>, _>("trained_at").ok().flatten().map(infra::DbTime::to_iso),
        "metadata": row.try_get::<Option<String>, _>("metadata").ok().flatten(),
        "createdAt": row.try_get::<Option<infra::DbTime>, _>("created_at").ok().flatten().map(infra::DbTime::to_iso),
        "updatedAt": row.try_get::<Option<infra::DbTime>, _>("updated_at").ok().flatten().map(infra::DbTime::to_iso),
    })
}

/// Transaction đã ghim `search_path` + `app.tenant_id` cho nhóm route AI.
///
/// Nhóm `/ai/v1/*` nằm ở `edge_public_router` nên **không** đi qua middleware
/// `tenant_scope`: nếu handler query thẳng `state.db` thì không có `app.tenant_id`,
/// và vì `ai_models`/`ai_feedbacks` bật `FORCE ROW LEVEL SECURITY`, mọi truy vấn
/// trả 0 dòng (list im lặng `[]`) hoặc `INSERT` lỗi 500 "new row violates
/// row-level security policy". Mở transaction riêng đúng như nhánh tenant.
async fn tenant_tx(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<(String, sqlx::Transaction<'static, sqlx::Postgres>), ApiError> {
    let tenant_id = authorize(state, headers)?;
    let schema = tenant_schema(state, &tenant_id).await.ok_or_else(|| {
        ApiError::Unavailable("tenant của phiên không có schema dữ liệu.".to_string())
    })?;

    let mut tx = state.db.begin().await.map_err(ApiError::Database)?;
    sqlx::query(&format!("SET LOCAL search_path TO \"{schema}\", public"))
        .execute(&mut *tx)
        .await
        .map_err(ApiError::Database)?;
    sqlx::query("SELECT set_config('app.tenant_id', $1, true)")
        .bind(&tenant_id)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::Database)?;

    // Trả cả schema để câu SQL vẫn qualify tên bảng (an toàn hơn phụ thuộc
    // search_path khi có bảng cùng tên ở `public`).
    Ok((schema, tx))
}

async fn list_models(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ModelQuery>,
) -> Result<Json<Value>, ApiError> {
    let (schema, mut tx) = tenant_tx(&state, &headers).await?;

    let kind = query.model_type.trim().to_string();
    let sql = format!(
        "SELECT {MODEL_SELECT} FROM \"{schema}\".ai_models \
         WHERE deleted_at IS NULL AND ($1 = '' OR \"type\" = $1) \
         ORDER BY trained_at DESC"
    );

    let rows = sqlx::query(&sql)
        .bind(&kind)
        .fetch_all(&mut *tx)
        .await
        .map_err(ApiError::Database)?;
    let _ = tx.rollback().await;

    Ok(Json(Value::Array(rows.iter().map(model_json).collect())))
}

#[derive(Debug, Deserialize, Default)]
struct ModelQuery {
    #[serde(rename = "type", default)]
    model_type: String,
}

async fn delete_model(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, ApiError> {
    let (schema, mut tx) = tenant_tx(&state, &headers).await?;

    let sql = format!(
        "UPDATE \"{schema}\".ai_models SET deleted_at = now(), updated_at = now() \
         WHERE id = $1 AND deleted_at IS NULL"
    );
    let result = sqlx::query(&sql)
        .bind(&id)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::Database)?;

    if result.rows_affected() == 0 {
        let _ = tx.rollback().await;
        return Err(ApiError::NotFound);
    }
    tx.commit().await.map_err(ApiError::Database)?;
    Ok(Json(json!({ "ok": true, "id": id })))
}

async fn activate_model(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, ApiError> {
    // Chỉ một mô hình hiện hành mỗi loại — hạ cờ cũ trong cùng transaction.
    let (schema, mut tx) = tenant_tx(&state, &headers).await?;

    let kind: Option<String> = sqlx::query_scalar(&format!(
        "SELECT \"type\" FROM \"{schema}\".ai_models WHERE id = $1 AND deleted_at IS NULL LIMIT 1"
    ))
    .bind(&id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(ApiError::Database)?;

    let Some(kind) = kind else {
        let _ = tx.rollback().await;
        return Err(ApiError::NotFound);
    };

    sqlx::query(&format!(
        "UPDATE \"{schema}\".ai_models SET is_current = false, updated_at = now() \
         WHERE \"type\" = $1 AND is_current"
    ))
    .bind(&kind)
    .execute(&mut *tx)
    .await
    .map_err(ApiError::Database)?;

    sqlx::query(&format!(
        "UPDATE \"{schema}\".ai_models SET is_current = true, updated_at = now() WHERE id = $1"
    ))
    .bind(&id)
    .execute(&mut *tx)
    .await
    .map_err(ApiError::Database)?;

    tx.commit().await.map_err(ApiError::Database)?;

    Ok(Json(json!({ "ok": true, "id": id, "isCurrent": true })))
}

async fn update_model(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let (schema, mut tx) = tenant_tx(&state, &headers).await?;

    let accuracy = body.get("accuracy").and_then(Value::as_f64);
    if let Some(accuracy) = accuracy {
        if !accuracy.is_finite() || !(0.0..=1.0).contains(&accuracy) {
            return Err(ApiError::BadRequest(
                "accuracy phải trong khoảng 0..1.".to_string(),
            ));
        }
    }

    let sql = format!(
        "UPDATE \"{schema}\".ai_models SET \
           name = COALESCE(NULLIF($2, ''), name), \
           version = COALESCE(NULLIF($3, ''), version), \
           accuracy = COALESCE($4, accuracy), \
           model_path = COALESCE(NULLIF($5, ''), model_path), \
           updated_at = now() \
         WHERE id = $1 AND deleted_at IS NULL RETURNING {MODEL_SELECT}"
    );

    let row = sqlx::query(&sql)
        .bind(&id)
        .bind(body.get("name").and_then(Value::as_str).unwrap_or_default())
        .bind(
            body.get("version")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        )
        .bind(accuracy)
        .bind(
            body.get("modelPath")
                .or_else(|| body.get("model_path"))
                .and_then(Value::as_str)
                .unwrap_or_default(),
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(ApiError::Database)?;

    let Some(row) = row else {
        let _ = tx.rollback().await;
        return Err(ApiError::NotFound);
    };
    tx.commit().await.map_err(ApiError::Database)?;
    Ok(Json(model_json(&row)))
}

#[derive(Debug, Deserialize, Default)]
struct FeedbackBody {
    #[serde(rename = "model_id", default)]
    model_id: Option<String>,
    #[serde(rename = "modelId", default)]
    model_id_camel: Option<String>,
    #[serde(rename = "resource_type", default)]
    resource_type: Option<String>,
    #[serde(rename = "resourceType", default)]
    resource_type_camel: Option<String>,
    #[serde(rename = "resource_id", default)]
    resource_id: Option<String>,
    #[serde(rename = "resourceId", default)]
    resource_id_camel: Option<String>,
    #[serde(rename = "ai_prediction", default)]
    ai_prediction: Option<Value>,
    #[serde(rename = "aiPrediction", default)]
    ai_prediction_camel: Option<Value>,
    #[serde(rename = "human_corrected", default)]
    human_corrected: Option<Value>,
    #[serde(rename = "humanCorrected", default)]
    human_corrected_camel: Option<Value>,
    #[serde(default)]
    confidence: Option<f64>,
}

async fn create_feedback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<FeedbackBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let (schema, mut tx) = tenant_tx(&state, &headers).await?;

    let model_id = body.model_id.or(body.model_id_camel).unwrap_or_default();
    let resource_type = body
        .resource_type
        .or(body.resource_type_camel)
        .unwrap_or_default();
    let resource_id = body
        .resource_id
        .or(body.resource_id_camel)
        .unwrap_or_default();

    if model_id.trim().is_empty()
        || resource_type.trim().is_empty()
        || resource_id.trim().is_empty()
    {
        let _ = tx.rollback().await;
        return Err(ApiError::BadRequest(
            "modelId, resourceType và resourceId là bắt buộc.".to_string(),
        ));
    }

    let ai_prediction = body
        .ai_prediction
        .or(body.ai_prediction_camel)
        .unwrap_or(Value::Null);
    let human_corrected = body
        .human_corrected
        .or(body.human_corrected_camel)
        .unwrap_or(Value::Null);
    let confidence = body.confidence.unwrap_or(1.0);
    if !confidence.is_finite() || !(0.0..=1.0).contains(&confidence) {
        let _ = tx.rollback().await;
        return Err(ApiError::BadRequest(
            "confidence phải trong khoảng 0..1.".to_string(),
        ));
    }

    let id = uuid::Uuid::new_v4().to_string();
    let sql = format!(
        "INSERT INTO \"{schema}\".ai_feedbacks \
           (id, model_id, resource_type, resource_id, ai_prediction, human_corrected, \
            confidence, is_used_for_train, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, false, now(), now())"
    );

    sqlx::query(&sql)
        .bind(&id)
        .bind(&model_id)
        .bind(&resource_type)
        .bind(&resource_id)
        .bind(serde_json::to_string(&ai_prediction).unwrap_or_else(|_| "null".to_string()))
        .bind(serde_json::to_string(&human_corrected).unwrap_or_else(|_| "null".to_string()))
        .bind(confidence)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::Database)?;
    tx.commit().await.map_err(ApiError::Database)?;

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "ok": true,
            "id": id,
            "modelId": model_id,
            "resourceType": resource_type,
            "resourceId": resource_id,
            "confidence": confidence,
        })),
    ))
}

async fn list_feedbacks(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<FeedbackQuery>,
) -> Result<Json<Value>, ApiError> {
    let (schema, mut tx) = tenant_tx(&state, &headers).await?;

    let sql = format!(
        "SELECT id, model_id, resource_type, resource_id, ai_prediction, human_corrected, \
                confidence::float8 AS confidence, is_used_for_train, created_at, updated_at \
         FROM \"{schema}\".ai_feedbacks \
         WHERE ($1 = '' OR model_id = $1) \
           AND ($2::bool IS NULL OR is_used_for_train = $2::bool) \
         ORDER BY created_at DESC LIMIT 100"
    );

    let rows = sqlx::query(&sql)
        .bind(query.model_id.trim())
        .bind(query.is_used)
        .fetch_all(&mut *tx)
        .await
        .map_err(ApiError::Database)?;
    let _ = tx.rollback().await;

    let items: Vec<Value> = rows
        .iter()
        .map(|row| {
            json!({
                "id": row.try_get::<String, _>("id").unwrap_or_default(),
                "modelId": row.try_get::<String, _>("model_id").unwrap_or_default(),
                "resourceType": row.try_get::<String, _>("resource_type").unwrap_or_default(),
                "resourceId": row.try_get::<String, _>("resource_id").unwrap_or_default(),
                "aiPrediction": row.try_get::<Option<String>, _>("ai_prediction").ok().flatten().and_then(|raw| serde_json::from_str::<Value>(&raw).ok()),
                "humanCorrected": row.try_get::<Option<String>, _>("human_corrected").ok().flatten().and_then(|raw| serde_json::from_str::<Value>(&raw).ok()),
                "confidence": row.try_get::<Option<f64>, _>("confidence").ok().flatten(),
                "isUsedForTrain": row.try_get::<bool, _>("is_used_for_train").unwrap_or(false),
                "createdAt": row.try_get::<Option<infra::DbTime>, _>("created_at").ok().flatten().map(infra::DbTime::to_iso),
                "updatedAt": row.try_get::<Option<infra::DbTime>, _>("updated_at").ok().flatten().map(infra::DbTime::to_iso),
            })
        })
        .collect();

    Ok(Json(json!({ "ok": true, "data": items })))
}

#[derive(Debug, Deserialize, Default)]
struct FeedbackQuery {
    #[serde(rename = "model_id", alias = "modelId", default)]
    model_id: String,
    #[serde(rename = "is_used", alias = "isUsed", default)]
    is_used: Option<bool>,
}

async fn delete_feedback(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, ApiError> {
    let (schema, mut tx) = tenant_tx(&state, &headers).await?;

    let sql = format!("DELETE FROM \"{schema}\".ai_feedbacks WHERE id = $1");
    let result = sqlx::query(&sql)
        .bind(&id)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::Database)?;

    if result.rows_affected() == 0 {
        let _ = tx.rollback().await;
        return Err(ApiError::NotFound);
    }
    tx.commit().await.map_err(ApiError::Database)?;
    Ok(Json(json!({ "ok": true, "deleted": true })))
}

async fn train(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(kind): AxumPath<String>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    authorize(&state, &headers)?;

    // Chưa có pipeline huấn luyện trong binary (không có nơi lưu trọng số).
    // Trả 501 kèm lý do thay vì "queued" để client không tưởng model đã train.
    Ok((
        StatusCode::NOT_IMPLEMENTED,
        Json(json!({
            "ok": false,
            "error": "not_implemented",
            "message": format!(
                "Chưa có pipeline huấn luyện cho mô hình {kind}. Đăng ký model qua POST /ai/v1/models; \
                 feedback dùng cho huấn luyện ngoài service."
            ),
        })),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demand_fallback_matches_the_worker_formula() {
        // item_count=10, day_of_week=1 (thứ Hai), hour=12 → 10*12.5*1.1*1.2
        assert_eq!(fallback_demand(10.0, 1.0, 12.0), 165.0);
        // Cuối tuần (dow>=5) và ngoài giờ: 10*12.5*0.8*0.7
        assert_eq!(fallback_demand(10.0, 6.0, 22.0), 70.0);
    }

    #[test]
    fn delivery_fallback_matches_the_worker_formula() {
        assert_eq!(fallback_delivery(12.0, false), 44.0);
        assert_eq!(fallback_delivery(22.0, false), 36.0);
        assert_eq!(fallback_delivery(12.0, true), 62.0);
    }

    #[test]
    fn churn_fallback_is_a_probability() {
        for days in [0.0, 7.0, 30.0, 90.0, 365.0] {
            let probability = fallback_churn(days, 3.0);
            assert!(
                (0.0..=1.0).contains(&probability),
                "churn ngoài khoảng: {probability}"
            );
        }
        // Càng lâu không mua càng dễ rời bỏ.
        assert!(fallback_churn(120.0, 3.0) > fallback_churn(5.0, 3.0));
    }

    #[test]
    fn anomaly_detection_uses_z_score_threshold() {
        let mut rows: Vec<Value> = (0..10)
            .map(|index| json!({ "weight": 100.0 + index as f64 }))
            .collect();
        // Một điểm lệch hẳn ra ngoài dải bình thường.
        rows.push(json!({ "weight": 5000.0 }));

        let results = detect_anomaly_rows(&rows);
        assert_eq!(results.len(), rows.len());
        let flagged = results
            .iter()
            .filter(|row| row.get("is_anomaly").and_then(Value::as_bool) == Some(true))
            .count();
        assert_eq!(flagged, 1, "chỉ điểm 5000 bị đánh dấu");
    }

    #[test]
    fn anomaly_detection_handles_empty_and_single_row() {
        assert!(detect_anomaly_rows(&[]).is_empty());

        let single = detect_anomaly_rows(&[json!({ "x": 1.0 })]);
        assert_eq!(single.len(), 1);
        // Không đủ mẫu để có độ lệch chuẩn ⇒ không kết luận bất thường.
        assert_eq!(single[0]["is_anomaly"], json!(false));
    }

    #[test]
    fn anomaly_detection_ignores_non_numeric_columns() {
        let rows = vec![
            json!({ "sku": "A", "qty": 10.0 }),
            json!({ "sku": "B", "qty": 11.0 }),
            json!({ "sku": "C", "qty": 12.0 }),
        ];
        let results = detect_anomaly_rows(&rows);
        for result in &results {
            let z = result.get("z_scores").and_then(Value::as_object).unwrap();
            assert!(z.contains_key("qty"));
            assert!(!z.contains_key("sku"), "cột chuỗi không được tính z-score");
        }
    }

    fn stops() -> Vec<RouteStop> {
        vec![
            RouteStop {
                id: "depot".into(),
                lat: 10.7769,
                lng: 106.7009,
                demand: Some(0.0),
            },
            RouteStop {
                id: "a".into(),
                lat: 10.7800,
                lng: 106.7040,
                demand: Some(2.0),
            },
            RouteStop {
                id: "b".into(),
                lat: 10.7900,
                lng: 106.7100,
                demand: Some(3.0),
            },
            RouteStop {
                id: "c".into(),
                lat: 10.8100,
                lng: 106.7300,
                demand: Some(4.0),
            },
        ]
    }

    fn vehicle(id: &str, capacity: f64) -> RouteVehicle {
        RouteVehicle {
            id: id.to_string(),
            capacity,
        }
    }

    #[test]
    fn routing_serves_all_stops_when_capacity_is_enough() {
        let result = solve_routing(&stops(), &[vehicle("v1", 20.0)], 0);
        assert_eq!(result["ok"], json!(true));
        assert_eq!(result["total_vehicles"], json!(1));
        let route = result["routes"][0]["route"].as_array().unwrap();
        assert_eq!(route.len(), 4);
        // 1 depot + 3 điểm giao.
        assert_eq!(result["routes"][0]["stops"], json!(3));
        assert!(result["meta"]["time_windows"].as_bool() == Some(false));
    }

    #[test]
    fn routing_reports_infeasible_when_capacity_is_short() {
        // Tổng demand = 9; xe 4 đơn vị không chở hết được trong một chuyến nhưng
        // 3 xe thì đủ. Thiếu xe ⇒ báo rõ số điểm chưa phục vụ.
        let result = solve_routing(&stops(), &[vehicle("v1", 4.0)], 0);
        assert_eq!(result["ok"], json!(false));
        assert!(result["error"]
            .as_str()
            .unwrap_or_default()
            .contains("unassigned"));
    }

    #[test]
    fn routing_splits_between_two_vehicles() {
        let result = solve_routing(&stops(), &[vehicle("v1", 5.0), vehicle("v2", 5.0)], 0);
        assert_eq!(result["ok"], json!(true));
        assert_eq!(result["total_vehicles"], json!(2));
    }

    #[test]
    fn routing_rejects_out_of_range_depot() {
        let result = solve_routing(&stops(), &[vehicle("v1", 20.0)], 99);
        assert_eq!(result["ok"], json!(false));
        assert!(result["error"]
            .as_str()
            .unwrap_or_default()
            .contains("out of range"));
    }

    #[test]
    fn routing_distance_is_symmetric_haversine_times_rounding() {
        let a = RouteStop {
            id: "a".into(),
            lat: 10.0,
            lng: 106.0,
            demand: None,
        };
        let b = RouteStop {
            id: "b".into(),
            lat: 10.01,
            lng: 106.01,
            demand: None,
        };
        assert_eq!(dist_int(&a, &b), dist_int(&b, &a));
        assert!(dist_int(&a, &b) > 0);
    }

    #[test]
    fn empty_locations_is_an_error() {
        let result = solve_routing(&[], &[vehicle("v1", 1.0)], 0);
        assert_eq!(result["ok"], json!(false));
    }

    #[test]
    fn json_payload_is_unwrapped_from_markdown_fences() {
        let parsed = parse_json_payload("```json\n{\"a\":1}\n```").expect("json");
        assert_eq!(parsed["a"], json!(1));

        let plain = parse_json_payload("  {\"b\":2}  ").expect("json");
        assert_eq!(plain["b"], json!(2));

        assert!(parse_json_payload("không phải json").is_none());
    }

    #[test]
    fn rule_based_fallback_answers_each_topic() {
        for prompt in [
            "quản lý đơn hàng thế nào",
            "tồn kho",
            "vận chuyển",
            "đăng nhập",
            "admin",
            "dự báo",
            "theo dõi",
            "webhook",
            "gps",
            "giúp",
        ] {
            let answer = rule_based_fallback(prompt);
            assert!(
                !answer.trim().is_empty(),
                "prompt {prompt} không có trả lời"
            );
        }
    }
}
