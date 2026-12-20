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

//! AI service trong binary Rust (chat, dự báo, phát hiện bất thường, VRP).
//!
//! Giữ nguyên đường dẫn mà FE/portal đang gọi:
//! - `POST /api/v1/ai/v1/chat` (chat phân tích, hỗ trợ ảnh base64)
//! - `POST /api/v1/ai/v1/predict/{demand,delivery-time,churn}`
//! - `POST /api/v1/ai/v1/detect/anomalies` (z-score, không gọi LLM)
//! - `POST /api/v1/ai/v1/analyze`
//! - `POST /api/v1/ai/v1/routing/solve`, `POST /api/v1/routing/solve`
//! - `GET|DELETE /api/v1/ai/v1/models`, `PATCH .../models/{id}/activate`
//! - `GET|POST|DELETE /api/v1/ai/v1/feedbacks`, `POST /api/v1/ai/v1/train/{type}`
//!
//! Ghi chú thiết kế:
//!
//! 1. **Dữ liệu model/feedback lấy từ PostgreSQL** (`ai_models`, `ai_feedbacks`)
//!    cùng bảng nghiệp vụ của tenant, nên không có hai nguồn sự thật.
//! 2. **Không có KV cache**: cache LLM chỉ là tối ưu chi phí; bỏ đi thì chậm hơn
//!    nhưng không sai. Tránh kéo thêm một backend nữa vào binary.
//! 3. **Không có binding inference ngoài**: gọi OpenAI nếu có `OPENAI_API_KEY`;
//!    không có thì dùng fallback tất định, **không** trả 500 (endpoint dự báo
//!    phải luôn có câu trả lời).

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

use crate::{
    auth::constant_time_eq,
    error::ApiError,
    routes::{audit, net::ClientIp},
    state::AppState,
};

/// Route public của AI (xác thực riêng bằng JWT hoặc `AI_API_KEY`).
/// Không nằm trong hợp đồng Nest — FE/portal gọi trực tiếp vào đây.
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
        "message": "routing/solve nhận POST với { locations, vehicles, depot_index }; \
                    location hỗ trợ time_window {start,end} (phút) và weight (kg)/volume (m³).",
    }))
}

/// Xác thực cho nhóm route AI.
///
/// Hợp đồng tương thích: **JWT người dùng HOẶC `AI_API_KEY`** cho service nội
/// bộ. Nhóm route AI được mount trong nhánh public của router (để không phải
/// giữ 2 bộ xác thực) nhưng tự kiểm token tại đây — JWT được verify bằng cùng
/// `JWT_SECRET`, API key so constant-time.
///
/// Danh tính actor đã xác thực cho route AI (JWT người dùng hoặc `AI_API_KEY`).
/// Cần cho audit log vì nhóm route này không đi qua middleware `authenticate`
/// (không có extractor `AuthUser`).
#[derive(Debug, Clone)]
struct Actor {
    tenant_id: String,
    actor_id: String,
    actor_email: String,
}

fn credential_headers(headers: &HeaderMap) -> (&str, &str) {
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
    (bearer, api_key_header)
}

fn system_actor() -> Actor {
    Actor {
        tenant_id: "__system__".to_string(),
        actor_id: "ai-api-key".to_string(),
        actor_email: "ai-api-key".to_string(),
    }
}

fn claims_actor(data: domain::Claims) -> Actor {
    Actor {
        tenant_id: if data.tenant_id.is_empty() {
            "__system__".to_string()
        } else {
            data.tenant_id
        },
        actor_id: data.sub,
        actor_email: data.email,
    }
}

fn authorize_actor(state: &AppState, headers: &HeaderMap) -> Result<Actor, ApiError> {
    let (bearer, api_key_header) = credential_headers(headers);

    if let Some(expected) = state.config.ai_api_key.as_deref() {
        if constant_time_eq(api_key_header, expected) || constant_time_eq(bearer, expected) {
            return Ok(system_actor());
        }
    }

    if !bearer.is_empty() {
        if let Ok(data) = crate::jwt::verify_access(bearer, &state.config.jwt_secret) {
            return Ok(claims_actor(data));
        }
    }

    Err(ApiError::Unauthorized)
}

/// Trả `tenant_id` để đọc model/feedback của đúng tenant.
fn authorize(state: &AppState, headers: &HeaderMap) -> Result<String, ApiError> {
    Ok(authorize_actor(state, headers)?.tenant_id)
}

/// Ghi model/feedback qua sub-router AI phải có quyền vận hành (giống route
/// hợp đồng `/logistics/ai/*`): API key nội bộ, SUPER_ADMIN, hoặc người dùng
/// có `trips:dispatch` / `inventory:adjust`. Chặn tài xế/khách hàng xoá model
/// hay bật/tắt model trong cùng tenant.
fn authorize_write_actor(state: &AppState, headers: &HeaderMap) -> Result<Actor, ApiError> {
    let (bearer, api_key_header) = credential_headers(headers);

    if let Some(expected) = state.config.ai_api_key.as_deref() {
        if constant_time_eq(api_key_header, expected) || constant_time_eq(bearer, expected) {
            return Ok(system_actor());
        }
    }

    if !bearer.is_empty() {
        if let Ok(data) = crate::jwt::verify_access(bearer, &state.config.jwt_secret) {
            if data.tenant_id.is_empty()
                || data.role == "SUPER_ADMIN"
                || data.allows(domain::Permission::TripsDispatch)
                || data.allows(domain::Permission::InventoryAdjust)
            {
                return Ok(claims_actor(data));
            }
            return Err(ApiError::Forbidden);
        }
    }

    Err(ApiError::Unauthorized)
}

/// Dựng `Entry` audit từ actor đã xác thực + IP client (cùng transaction ghi).
fn audit_entry(actor: &Actor, ip: &ClientIp, action: &str, resource_type: &str) -> audit::Entry {
    let tenant_id = {
        let value = actor.tenant_id.trim();
        (!value.is_empty() && value != "__system__").then(|| value.to_string())
    };
    let actor_id = if actor.actor_id.trim().is_empty() {
        "unknown".to_string()
    } else {
        actor.actor_id.clone()
    };
    let actor_email = if actor.actor_email.trim().is_empty() {
        actor_id.clone()
    } else {
        actor.actor_email.clone()
    };
    audit::Entry {
        tenant_id,
        actor_id,
        actor_email,
        action: action.to_string(),
        resource_type: resource_type.to_string(),
        resource_id: None,
        old_values: None,
        new_values: None,
        ip_address: ip.as_str().to_string(),
    }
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
    env("DEFAULT_MODEL").unwrap_or_else(|| "gpt-4o-mini".to_string())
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
/// cũ để câu trả lời không đổi sau khi chuyển sang Rust.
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

// ---------------------------------------------------------------------------
// Statistical training baselines (demand / delivery_time / churn)
// ---------------------------------------------------------------------------

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

fn round4(value: f64) -> f64 {
    (value * 10_000.0).round() / 10_000.0
}

const CHURN_THRESHOLD_DAYS: f64 = 60.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrainKind {
    Demand,
    DeliveryTime,
    Churn,
}

impl TrainKind {
    fn parse(raw: &str) -> Option<Self> {
        let normalized = raw.trim().to_ascii_lowercase().replace('-', "_");
        match normalized.as_str() {
            "demand" | "demand_forecast" => Some(Self::Demand),
            "delivery_time" | "deliverytime" => Some(Self::DeliveryTime),
            "churn" => Some(Self::Churn),
            _ => None,
        }
    }

    fn slug(self) -> &'static str {
        match self {
            Self::Demand => "demand",
            Self::DeliveryTime => "delivery_time",
            Self::Churn => "churn",
        }
    }

    fn model_name(self) -> &'static str {
        match self {
            Self::Demand => "Demand Forecast Baseline",
            Self::DeliveryTime => "Delivery Time Baseline",
            Self::Churn => "Customer Churn Baseline",
        }
    }

    /// Tên `type` tương thích ngược: model cũ/seed dùng `DEMAND_FORECAST`, UI
    /// dùng `DEMAND`/`DELIVERY_TIME`/`CHURN`, endpoint predict dùng chữ thường.
    fn aliases(self) -> &'static [&'static str] {
        match self {
            Self::Demand => &["demand", "demand_forecast"],
            Self::DeliveryTime => &["delivery_time", "deliverytime"],
            Self::Churn => &["churn"],
        }
    }
}

/// Điểm tin cậy của baseline thống kê trong 0..1 (không phải accuracy ML).
fn confidence_accuracy(cv: f64, samples: i64) -> f64 {
    if samples <= 0 {
        return 0.0;
    }
    let stability = 1.0 / (1.0 + cv.max(0.0));
    let coverage = samples as f64 / (samples as f64 + 10.0);
    round3((stability * coverage).clamp(0.0, 1.0))
}

fn metric_f64(metadata: &Value, key: &str) -> Option<f64> {
    metadata
        .get("metrics")
        .and_then(|metrics| metrics.get(key))
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
}

#[derive(Debug, Clone, Copy)]
struct DemandDay {
    orders: i64,
    items: i64,
    weight_kg: f64,
    is_weekend: bool,
}

#[derive(Debug, Clone)]
struct DemandMetrics {
    total_orders: i64,
    total_items: i64,
    total_weight_kg: f64,
    avg_items_per_order: f64,
    avg_weight_per_order: f64,
    avg_weight_per_item: f64,
    active_days: i64,
    daily_avg_orders: f64,
    daily_avg_weight_kg: f64,
    weekday_days: i64,
    weekend_days: i64,
    weekday_avg_orders: Option<f64>,
    weekend_avg_orders: Option<f64>,
    trend_ratio: f64,
    accuracy: f64,
}

fn compute_demand_metrics(days: &[DemandDay]) -> Option<DemandMetrics> {
    if days.is_empty() {
        return None;
    }
    let active_days = days.len() as i64;
    let total_orders: i64 = days.iter().map(|day| day.orders.max(0)).sum();
    if total_orders <= 0 {
        return None;
    }
    let total_items: i64 = days.iter().map(|day| day.items.max(0)).sum();
    let total_weight_kg: f64 = days
        .iter()
        .map(|day| {
            if day.weight_kg.is_finite() {
                day.weight_kg.max(0.0)
            } else {
                0.0
            }
        })
        .sum();

    let avg_items_per_order = total_items as f64 / total_orders as f64;
    let avg_weight_per_order = total_weight_kg / total_orders as f64;
    let avg_weight_per_item = if total_items > 0 {
        total_weight_kg / total_items as f64
    } else {
        0.0
    };

    let mean_daily = total_orders as f64 / active_days as f64;
    let variance = days
        .iter()
        .map(|day| (day.orders.max(0) as f64 - mean_daily).powi(2))
        .sum::<f64>()
        / active_days as f64;
    let cv = if mean_daily > 0.0 {
        variance.sqrt() / mean_daily
    } else {
        0.0
    };
    let accuracy = confidence_accuracy(cv, total_orders);

    let trend_ratio = if days.len() >= 2 {
        let mid = days.len() / 2;
        let previous_avg = days[..mid]
            .iter()
            .map(|day| day.orders.max(0) as f64)
            .sum::<f64>()
            / mid as f64;
        let recent_len = (days.len() - mid) as f64;
        let recent_avg = days[mid..]
            .iter()
            .map(|day| day.orders.max(0) as f64)
            .sum::<f64>()
            / recent_len;
        if previous_avg > 0.0 {
            (recent_avg / previous_avg).clamp(0.0, 10.0)
        } else if recent_avg > 0.0 {
            10.0
        } else {
            1.0
        }
    } else {
        1.0
    };

    // Mùa vụ ngày làm việc vs cuối tuần: học từ lịch sử thay vì chỉ hệ số
    // cứng, giúp model phản ánh đúng ngày nghỉ của tenant.
    let weekday_days = days.iter().filter(|day| !day.is_weekend).count() as i64;
    let weekend_days = days.iter().filter(|day| day.is_weekend).count() as i64;
    let weekday_avg_orders = if weekday_days > 0 {
        let sum: i64 = days
            .iter()
            .filter(|day| !day.is_weekend)
            .map(|day| day.orders.max(0))
            .sum();
        Some(sum as f64 / weekday_days as f64)
    } else {
        None
    };
    let weekend_avg_orders = if weekend_days > 0 {
        let sum: i64 = days
            .iter()
            .filter(|day| day.is_weekend)
            .map(|day| day.orders.max(0))
            .sum();
        Some(sum as f64 / weekend_days as f64)
    } else {
        None
    };

    Some(DemandMetrics {
        total_orders,
        total_items,
        total_weight_kg: round2(total_weight_kg),
        avg_items_per_order: round3(avg_items_per_order),
        avg_weight_per_order: round3(avg_weight_per_order),
        avg_weight_per_item: round4(avg_weight_per_item),
        active_days,
        daily_avg_orders: round3(mean_daily),
        daily_avg_weight_kg: round3(total_weight_kg / active_days as f64),
        weekday_days,
        weekend_days,
        weekday_avg_orders: weekday_avg_orders.map(round3),
        weekend_avg_orders: weekend_avg_orders.map(round3),
        trend_ratio: round3(trend_ratio),
        accuracy,
    })
}

fn demand_metrics_json(metrics: &DemandMetrics) -> Value {
    json!({
        "total_orders": metrics.total_orders,
        "total_items": metrics.total_items,
        "total_weight_kg": metrics.total_weight_kg,
        "avg_items_per_order": metrics.avg_items_per_order,
        "avg_weight_per_order": metrics.avg_weight_per_order,
        "avg_weight_per_item": metrics.avg_weight_per_item,
        "active_days": metrics.active_days,
        "daily_avg_orders": metrics.daily_avg_orders,
        "daily_avg_weight_kg": metrics.daily_avg_weight_kg,
        "weekday_days": metrics.weekday_days,
        "weekend_days": metrics.weekend_days,
        "weekday_avg_orders": metrics.weekday_avg_orders,
        "weekend_avg_orders": metrics.weekend_avg_orders,
        "trend_ratio": metrics.trend_ratio,
        "accuracy": metrics.accuracy,
    })
}

/// Baseline demand dùng trọng lượng/đơn vị học được thay cho hằng số 12.5 kg.
pub fn baseline_demand(item_count: f64, day_of_week: f64, hour: f64, weight_per_item: f64) -> f64 {
    let weight = if weight_per_item.is_finite() && weight_per_item > 0.0 {
        weight_per_item
    } else {
        12.5
    };
    let day_factor = if day_of_week >= 5.0 { 0.8 } else { 1.1 };
    let hour_factor = if (9.0..=18.0).contains(&hour) {
        1.2
    } else {
        0.7
    };
    let value = item_count.max(0.0) * weight * day_factor * hour_factor;
    if value.is_finite() {
        round2(value)
    } else {
        0.0
    }
}

#[derive(Debug, Clone)]
struct DeliveryStats {
    samples: i64,
    avg_minutes: f64,
    median_minutes: f64,
    stddev_minutes: f64,
    min_minutes: Option<f64>,
    max_minutes: Option<f64>,
    weekend_samples: i64,
    weekend_avg_minutes: Option<f64>,
    weekday_avg_minutes: Option<f64>,
    estimated_samples: i64,
    on_time_samples: i64,
    deliveries_total: i64,
    deliveries_delivered: i64,
    deliveries_failed: i64,
}

#[derive(Debug, Clone)]
struct DeliveryMetrics {
    samples: i64,
    avg_minutes: f64,
    median_minutes: f64,
    stddev_minutes: f64,
    min_minutes: Option<f64>,
    max_minutes: Option<f64>,
    weekend_samples: i64,
    weekend_avg_minutes: Option<f64>,
    weekday_avg_minutes: Option<f64>,
    estimated_samples: i64,
    on_time_samples: i64,
    on_time_rate: Option<f64>,
    deliveries_total: i64,
    deliveries_delivered: i64,
    deliveries_failed: i64,
    accuracy: f64,
}

fn compute_delivery_metrics(stats: DeliveryStats) -> Option<DeliveryMetrics> {
    if stats.samples <= 0 || !stats.avg_minutes.is_finite() || stats.avg_minutes <= 0.0 {
        return None;
    }
    let on_time_rate = if stats.estimated_samples > 0 {
        Some(round4(
            (stats.on_time_samples.max(0) as f64 / stats.estimated_samples as f64).clamp(0.0, 1.0),
        ))
    } else {
        None
    };
    let cv = if stats.avg_minutes > 0.0 {
        stats.stddev_minutes.max(0.0) / stats.avg_minutes
    } else {
        0.0
    };
    let accuracy = confidence_accuracy(cv, stats.samples);

    Some(DeliveryMetrics {
        samples: stats.samples,
        avg_minutes: round2(stats.avg_minutes),
        median_minutes: round2(stats.median_minutes),
        stddev_minutes: round2(stats.stddev_minutes),
        min_minutes: stats.min_minutes.map(round2),
        max_minutes: stats.max_minutes.map(round2),
        weekend_samples: stats.weekend_samples,
        weekend_avg_minutes: stats.weekend_avg_minutes.map(round2),
        weekday_avg_minutes: stats.weekday_avg_minutes.map(round2),
        estimated_samples: stats.estimated_samples,
        on_time_samples: stats.on_time_samples,
        on_time_rate,
        deliveries_total: stats.deliveries_total,
        deliveries_delivered: stats.deliveries_delivered,
        deliveries_failed: stats.deliveries_failed,
        accuracy,
    })
}

fn delivery_metrics_json(metrics: &DeliveryMetrics) -> Value {
    json!({
        "samples": metrics.samples,
        "avg_minutes": metrics.avg_minutes,
        "median_minutes": metrics.median_minutes,
        "stddev_minutes": metrics.stddev_minutes,
        "min_minutes": metrics.min_minutes,
        "max_minutes": metrics.max_minutes,
        "weekend_samples": metrics.weekend_samples,
        "weekend_avg_minutes": metrics.weekend_avg_minutes,
        "weekday_avg_minutes": metrics.weekday_avg_minutes,
        "estimated_samples": metrics.estimated_samples,
        "on_time_samples": metrics.on_time_samples,
        "on_time_rate": metrics.on_time_rate,
        "deliveries_total": metrics.deliveries_total,
        "deliveries_delivered": metrics.deliveries_delivered,
        "deliveries_failed": metrics.deliveries_failed,
        "accuracy": metrics.accuracy,
    })
}

fn baseline_delivery_prediction(
    avg_minutes: f64,
    weekday_avg: Option<f64>,
    weekend_avg: Option<f64>,
    hour: f64,
    is_weekend: bool,
) -> Option<f64> {
    let base = if is_weekend {
        weekend_avg.unwrap_or(avg_minutes)
    } else {
        weekday_avg.unwrap_or(avg_minutes)
    };
    if !base.is_finite() || base <= 0.0 {
        return None;
    }
    let peak = if (9.0..=18.0).contains(&hour) {
        1.1
    } else {
        0.9
    };
    Some(round2(base * peak))
}

#[derive(Debug, Clone)]
struct ChurnStats {
    total_clients: i64,
    clients_with_orders: i64,
    clients_without_orders: i64,
    total_orders: i64,
    avg_orders_per_client: Option<f64>,
    avg_days_since_last_order: Option<f64>,
    median_days_since_last_order: Option<f64>,
    churned_clients: i64,
    avg_order_value: Option<f64>,
    avg_lifetime_days: Option<f64>,
}

#[derive(Debug, Clone)]
struct ChurnMetrics {
    total_clients: i64,
    clients_with_orders: i64,
    clients_without_orders: i64,
    total_orders: i64,
    churned_clients: i64,
    churn_rate: f64,
    churn_threshold_days: f64,
    avg_orders_per_client: f64,
    avg_days_since_last_order: Option<f64>,
    median_days_since_last_order: Option<f64>,
    avg_order_value: Option<f64>,
    avg_lifetime_days: Option<f64>,
    accuracy: f64,
}

fn compute_churn_metrics(stats: ChurnStats) -> Option<ChurnMetrics> {
    if stats.total_clients <= 0 || stats.clients_with_orders <= 0 || stats.total_orders <= 0 {
        return None;
    }
    let churned_clients = stats.churned_clients.max(0).min(stats.total_clients);
    let churn_rate = round4((churned_clients as f64 / stats.total_clients as f64).clamp(0.0, 1.0));
    let coverage = stats.clients_with_orders as f64 / stats.total_clients as f64;
    let sample_confidence = stats.total_clients as f64 / (stats.total_clients as f64 + 10.0);
    let accuracy = round3((coverage * sample_confidence).clamp(0.0, 1.0));

    Some(ChurnMetrics {
        total_clients: stats.total_clients,
        clients_with_orders: stats.clients_with_orders,
        clients_without_orders: stats.clients_without_orders,
        total_orders: stats.total_orders,
        churned_clients,
        churn_rate,
        churn_threshold_days: CHURN_THRESHOLD_DAYS,
        avg_orders_per_client: round3(stats.avg_orders_per_client.unwrap_or(0.0)),
        avg_days_since_last_order: stats.avg_days_since_last_order.map(round2),
        median_days_since_last_order: stats.median_days_since_last_order.map(round2),
        avg_order_value: stats.avg_order_value.map(round2),
        avg_lifetime_days: stats.avg_lifetime_days.map(round2),
        accuracy,
    })
}

fn churn_metrics_json(metrics: &ChurnMetrics) -> Value {
    json!({
        "total_clients": metrics.total_clients,
        "clients_with_orders": metrics.clients_with_orders,
        "clients_without_orders": metrics.clients_without_orders,
        "total_orders": metrics.total_orders,
        "churned_clients": metrics.churned_clients,
        "churn_rate": metrics.churn_rate,
        "churn_threshold_days": metrics.churn_threshold_days,
        "avg_orders_per_client": metrics.avg_orders_per_client,
        "avg_days_since_last_order": metrics.avg_days_since_last_order,
        "median_days_since_last_order": metrics.median_days_since_last_order,
        "avg_order_value": metrics.avg_order_value,
        "avg_lifetime_days": metrics.avg_lifetime_days,
        "accuracy": metrics.accuracy,
    })
}

fn logit_probability(probability: f64) -> f64 {
    let p = probability.clamp(1e-4, 1.0 - 1e-4);
    (p / (1.0 - p)).ln()
}

fn sigmoid(value: f64) -> f64 {
    1.0 / (1.0 + (-value).exp())
}

/// Hiệu chỉnh xác suất churn fallback theo tỉ lệ churn và hành vi trung bình
/// học được từ dữ liệu tenant (giữ nguyên tính đơn điệu theo số ngày).
pub fn calibrated_churn(
    days_since_last_order: f64,
    total_orders: f64,
    churn_rate: f64,
    avg_days_since_last: f64,
    avg_orders: f64,
) -> f64 {
    let base = fallback_churn(days_since_last_order.max(0.0), total_orders.max(0.0));
    let reference = fallback_churn(avg_days_since_last.max(0.0), avg_orders.max(0.0));
    let shift = logit_probability(churn_rate.clamp(0.01, 0.99)) - logit_probability(reference);
    let probability = sigmoid(logit_probability(base) + shift);
    round3(probability.clamp(0.0, 1.0))
}

#[derive(Debug, Clone)]
struct ActiveModel {
    id: String,
    metadata: Value,
}

async fn active_model(state: &AppState, tenant_id: &str, aliases: &[&str]) -> Option<ActiveModel> {
    let schema = tenant_schema(state, tenant_id).await?;
    let mut tx = match state.db.begin().await {
        Ok(tx) => tx,
        Err(error) => {
            tracing::warn!(%error, "ai: không mở được transaction đọc model hiện hành");
            return None;
        }
    };
    if let Err(error) = sqlx::query(&format!("SET LOCAL search_path TO \"{schema}\", public"))
        .execute(&mut *tx)
        .await
    {
        tracing::warn!(%error, "ai: không đặt được search_path khi đọc model hiện hành");
        let _ = tx.rollback().await;
        return None;
    }
    if let Err(error) = sqlx::query("SELECT set_config('app.tenant_id', $1, true)")
        .bind(tenant_id)
        .execute(&mut *tx)
        .await
    {
        tracing::warn!(%error, "ai: không đặt được app.tenant_id khi đọc model hiện hành");
        let _ = tx.rollback().await;
        return None;
    }

    let aliases: Vec<String> = aliases.iter().map(|alias| alias.to_string()).collect();
    let query = format!(
        "SELECT id, metadata FROM \"{schema}\".ai_models \
         WHERE lower(replace(replace(\"type\", '-', '_'), ' ', '_')) = ANY($1) \
           AND is_current = true AND deleted_at IS NULL \
         ORDER BY trained_at DESC LIMIT 1"
    );
    let row = match sqlx::query(&query)
        .bind(&aliases)
        .fetch_optional(&mut *tx)
        .await
    {
        Ok(row) => row,
        Err(error) => {
            // Phân biệt "không có model hiện hành" (None, bình thường) với lỗi
            // DB (schema hỏng/quyền). Gộp cả hai thành None làm endpoint trả 503
            // "không có model" sai nguyên nhân và mất dấu vết chẩn đoán.
            tracing::warn!(%error, "ai: không đọc được model hiện hành");
            None
        }
    };
    let _ = tx.rollback().await;

    let row = row?;
    let id: String = row.try_get("id").ok()?;
    let raw_metadata: Option<String> = row.try_get("metadata").ok().flatten();
    let metadata = raw_metadata
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .unwrap_or(Value::Null);
    Some(ActiveModel { id, metadata })
}

/// Kiến trúc một schema `public` + RLS: mọi tenant dùng chung `public`.
/// Trả `Some("public")` khi tenant tồn tại (và chưa xoá) để giữ nguyên kiểm
/// tra quyền/tenant hiện có; `__system__` (AI_API_KEY) không có tenant cụ thể.
async fn tenant_schema(state: &AppState, tenant_id: &str) -> Option<String> {
    if tenant_id == "__system__" {
        return None;
    }
    let exists: Option<String> = sqlx::query_scalar(
        r#"SELECT id FROM "Tenant" WHERE id = $1 AND "deleted_at" IS NULL LIMIT 1"#,
    )
    .bind(tenant_id)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten();
    exists.map(|_| "public".to_string())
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

    let model = active_model(&state, &tenant, TrainKind::Demand.aliases()).await;
    let learned_weight = model
        .as_ref()
        .and_then(|model| metric_f64(&model.metadata, "avg_weight_per_item"))
        .filter(|value| *value > 0.0);
    let mut predicted = match learned_weight {
        Some(weight) => baseline_demand(items.max(0.0), day, hour, weight),
        None => fallback_demand(items.max(0.0), day, hour),
    };
    let mut source = if learned_weight.is_some() {
        "model"
    } else {
        "fallback"
    };

    let llm = LlmClient::new();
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

    let model = model
        .map(|model| model.id)
        .unwrap_or_else(|| "llm-demand-v1".to_string());
    let model_kind = match source {
        "llm" => "prompt-llm",
        "model" => "statistical-baseline",
        _ => "fallback",
    };

    Ok(Json(json!({
        "ok": true,
        "predicted_weight_kg": predicted,
        "model_path": model,
        "features": { "day_of_week": day, "hour": hour, "item_count": items },
        "source": source,
        "model_kind": model_kind,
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

    let model = active_model(&state, &tenant, TrainKind::DeliveryTime.aliases()).await;
    let learned = model.as_ref().and_then(|model| {
        let avg = metric_f64(&model.metadata, "avg_minutes")?;
        let weekday = metric_f64(&model.metadata, "weekday_avg_minutes");
        let weekend_avg = metric_f64(&model.metadata, "weekend_avg_minutes");
        baseline_delivery_prediction(avg, weekday, weekend_avg, hour, weekend)
    });
    let mut predicted = learned.unwrap_or_else(|| fallback_delivery(hour, weekend));
    let mut source = if learned.is_some() {
        "model"
    } else {
        "fallback"
    };

    let llm = LlmClient::new();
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

    let model = model
        .map(|model| model.id)
        .unwrap_or_else(|| "llm-delivery-v1".to_string());
    let model_kind = match source {
        "llm" => "prompt-llm",
        "model" => "statistical-baseline",
        _ => "fallback",
    };

    Ok(Json(json!({
        "ok": true,
        "predicted_duration_minutes": predicted,
        "model_path": model,
        "features": { "day_of_week": day, "hour": hour, "is_weekend": weekend },
        "source": source,
        "model_kind": model_kind,
    })))
}

async fn predict_churn(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let tenant = authorize(&state, &headers)?;

    let orders = number_field(&body, "total_orders").unwrap_or(1.0);
    let days = number_field(&body, "days_since_last_order").unwrap_or(30.0);

    let model = active_model(&state, &tenant, TrainKind::Churn.aliases()).await;
    let calibrated = model.as_ref().and_then(|model| {
        let churn_rate = metric_f64(&model.metadata, "churn_rate")?;
        let avg_days = metric_f64(&model.metadata, "avg_days_since_last_order")?;
        let avg_orders = metric_f64(&model.metadata, "avg_orders_per_client")?;
        Some(calibrated_churn(
            days.max(0.0),
            orders.max(0.0),
            churn_rate,
            avg_days,
            avg_orders,
        ))
    });

    let llm = LlmClient::new();
    let mut source = if calibrated.is_some() {
        "model"
    } else {
        "fallback"
    };
    let mut probability =
        calibrated.unwrap_or_else(|| fallback_churn(days.max(0.0), orders.max(0.0)));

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
    let model_kind = match source {
        "llm" => "prompt-llm",
        "model" => "statistical-baseline",
        _ => "fallback",
    };

    Ok(Json(json!({
        "ok": true,
        "churn_probability": probability,
        "will_churn": probability > 0.5,
        "risk_level": risk,
        "model_path": model.map(|model| model.id).unwrap_or_else(|| "llm-churn-v1".to_string()),
        "source": source,
        "model_kind": model_kind,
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
// VRP heuristic (nearest-neighbour + 2-opt, time windows, capacity, OSRM optional)
// ---------------------------------------------------------------------------

/// Cửa sổ thời gian (phút, tính từ lúc xe rời depot). Chấp nhận `time_window`
/// dạng `{ start, end }` hoặc hai field phẳng `time_window_start/end`.
#[derive(Debug, Clone, Default, Deserialize)]
struct TimeWindow {
    #[serde(default)]
    start: Option<f64>,
    #[serde(default)]
    end: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
struct RouteStop {
    id: String,
    lat: f64,
    lng: f64,
    #[serde(default)]
    demand: Option<f64>,
    /// Khối lượng giao (kg). Có thì ràng buộc `capacity_weight` của xe.
    #[serde(default, alias = "weight_kg", alias = "weightKg")]
    weight: Option<f64>,
    /// Thể tích giao (m³). Có thì ràng buộc `capacity_volume` của xe.
    #[serde(
        default,
        alias = "volume_cbm",
        alias = "volume_m3",
        alias = "volumeCbm",
        alias = "volumeM3"
    )]
    volume: Option<f64>,
    #[serde(default, alias = "timeWindow")]
    time_window: Option<TimeWindow>,
    #[serde(default, alias = "timeWindowStart")]
    time_window_start: Option<f64>,
    #[serde(default, alias = "timeWindowEnd")]
    time_window_end: Option<f64>,
}

impl RouteStop {
    fn has_time_window(&self) -> bool {
        self.time_window.is_some()
            || self.time_window_start.is_some()
            || self.time_window_end.is_some()
    }
}

#[derive(Debug, Clone, Deserialize)]
struct RouteVehicle {
    id: String,
    /// Trần `demand` kiểu cũ; nếu thiếu (mặc định 0) thì chỉ ràng buộc
    /// `weight`/`volume` khi stop có khai.
    #[serde(default)]
    capacity: f64,
    #[serde(
        default,
        alias = "capacityWeight",
        alias = "capacity_kg",
        alias = "capacityKg",
        alias = "weight_capacity",
        alias = "weightCapacity"
    )]
    capacity_weight: Option<f64>,
    #[serde(
        default,
        alias = "capacityVolume",
        alias = "capacity_cbm",
        alias = "capacityCbm",
        alias = "volume_capacity",
        alias = "volumeCapacity"
    )]
    capacity_volume: Option<f64>,
}

const EARTH_R: f64 = 6_371_000.0;
const FALLBACK_ROAD_FACTOR: f64 = 1.41;
/// Tốc độ ước lượng khi OSRM không trả `durations`: 30 km/h = 500 m/phút.
const FALLBACK_SPEED_M_PER_MIN: f64 = 500.0;
const OSRM_TIMEOUT: Duration = Duration::from_secs(5);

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
    (haversine(a, b) * FALLBACK_ROAD_FACTOR).floor() as i64
}

#[derive(Debug, Clone)]
struct RouteMatrix {
    distances_m: Vec<Vec<i64>>,
    durations_min: Vec<Vec<f64>>,
    /// `true` khi lấy từ OSRM; `false` khi fallback haversine × 1.41.
    road_matrix: bool,
    distance_model: &'static str,
}

impl RouteMatrix {
    fn haversine(stops: &[RouteStop]) -> Self {
        let n = stops.len();
        let mut distances_m = vec![vec![0_i64; n]; n];
        let mut durations_min = vec![vec![0.0_f64; n]; n];
        for i in 0..n {
            for j in (i + 1)..n {
                let distance = dist_int(&stops[i], &stops[j]);
                distances_m[i][j] = distance;
                distances_m[j][i] = distance;
                let minutes = distance as f64 / FALLBACK_SPEED_M_PER_MIN;
                durations_min[i][j] = minutes;
                durations_min[j][i] = minutes;
            }
        }
        Self {
            distances_m,
            durations_min,
            road_matrix: false,
            distance_model: "haversine*1.41",
        }
    }

    fn distance(&self, a: usize, b: usize) -> i64 {
        self.distances_m[a][b]
    }

    fn duration(&self, a: usize, b: usize) -> f64 {
        self.durations_min[a][b]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum StopWindow {
    None,
    Window { start: f64, end: f64 },
    Invalid,
}

/// Đọc cửa sổ thời gian của một stop. Thiếu một đầu ⇒ mở vô cực; giá trị
/// không hữu hạn hoặc `end < start` ⇒ đánh dấu `Invalid` để stop không được
/// gán thay vì âm thầm bỏ qua ràng buộc.
fn stop_window(stop: &RouteStop) -> StopWindow {
    let (start_raw, end_raw) = if let Some(window) = &stop.time_window {
        (window.start, window.end)
    } else if stop.time_window_start.is_some() || stop.time_window_end.is_some() {
        (stop.time_window_start, stop.time_window_end)
    } else {
        return StopWindow::None;
    };
    if start_raw.is_none() && end_raw.is_none() {
        return StopWindow::Invalid;
    }
    let start = start_raw.unwrap_or(0.0);
    let end = end_raw.unwrap_or(f64::INFINITY);
    if !start.is_finite() || end.is_nan() || end < start {
        return StopWindow::Invalid;
    }
    StopWindow::Window { start, end }
}

#[derive(Debug, Clone, Copy, Default)]
struct StopLoad {
    demand: f64,
    weight: f64,
    volume: f64,
}

impl StopLoad {
    fn add(self, other: Self) -> Self {
        Self {
            demand: self.demand + other.demand,
            weight: self.weight + other.weight,
            volume: self.volume + other.volume,
        }
    }
}

fn stop_load(stop: &RouteStop) -> StopLoad {
    StopLoad {
        demand: stop.demand.unwrap_or(0.0),
        weight: stop.weight.unwrap_or(0.0),
        volume: stop.volume.unwrap_or(0.0),
    }
}

fn vehicle_accepts(vehicle: &RouteVehicle, load: StopLoad) -> bool {
    let epsilon = 1e-9;
    let demand_ok = load.demand <= vehicle.capacity + epsilon;
    // Nếu xe không khai `capacity_weight`/`capacity_volume`, dùng `capacity`
    // chung làm trần (khi > 0) cho chiều đó — tương thích payload chỉ có
    // `capacity` cũ nhưng stop đã chuyển sang `weight`/`volume`.
    let fallback_cap =
        (vehicle.capacity.is_finite() && vehicle.capacity > 0.0).then_some(vehicle.capacity);
    let weight_cap = vehicle.capacity_weight.or(fallback_cap);
    let weight_ok = weight_cap
        .map(|cap| load.weight <= cap + epsilon)
        .unwrap_or(true);
    let volume_cap = vehicle.capacity_volume.or(fallback_cap);
    let volume_ok = volume_cap
        .map(|cap| load.volume <= cap + epsilon)
        .unwrap_or(true);
    demand_ok && weight_ok && volume_ok
}

fn capacity_unit_label(stops: &[RouteStop], vehicles: &[RouteVehicle]) -> &'static str {
    let weight = stops.iter().any(|stop| stop.weight.is_some())
        || vehicles
            .iter()
            .any(|vehicle| vehicle.capacity_weight.is_some());
    let volume = stops.iter().any(|stop| stop.volume.is_some())
        || vehicles
            .iter()
            .any(|vehicle| vehicle.capacity_volume.is_some());
    match (weight, volume) {
        (true, true) => "kg+m3",
        (true, false) => "kg",
        (false, true) => "m3",
        (false, false) => "demand_units",
    }
}

fn solver_meta_for(stops: &[RouteStop], vehicles: &[RouteVehicle], matrix: &RouteMatrix) -> Value {
    json!({
        "solver": "nearest-neighbour+2-opt",
        "time_windows": stops.iter().any(RouteStop::has_time_window),
        "road_matrix": matrix.road_matrix,
        "distance_model": matrix.distance_model,
        "capacity_unit": capacity_unit_label(stops, vehicles),
    })
}

fn depot_start_time(windows: &[StopWindow], depot: usize) -> Option<f64> {
    match windows.get(depot).copied().unwrap_or(StopWindow::None) {
        StopWindow::Invalid => None,
        StopWindow::Window { start, end } => {
            let start = start.max(0.0);
            (start <= end + 1e-9).then_some(start)
        }
        StopWindow::None => Some(0.0),
    }
}

/// Thời điểm phục vụ stop `to` khi đi từ `from` lúc `current_time`. Trả
/// `None` nếu không kịp cửa sổ đóng hoặc không kịp quay về depot (nếu depot
/// có giờ đóng). Đến sớm hơn `start` thì chờ.
fn next_service_time(
    current_time: f64,
    from: usize,
    to: usize,
    windows: &[StopWindow],
    matrix: &RouteMatrix,
    depot: usize,
) -> Option<f64> {
    let arrival = current_time + matrix.duration(from, to);
    if !arrival.is_finite() {
        return None;
    }
    let service_time = match windows.get(to).copied().unwrap_or(StopWindow::None) {
        StopWindow::Invalid => return None,
        StopWindow::Window { start, end } => {
            if arrival > end + 1e-9 {
                return None;
            }
            arrival.max(start)
        }
        StopWindow::None => arrival,
    };
    if let Some(StopWindow::Window { end, .. }) = windows.get(depot).copied() {
        if service_time + matrix.duration(to, depot) > end + 1e-9 {
            return None;
        }
    }
    Some(service_time)
}

fn route_schedule_feasible(order: &[usize], windows: &[StopWindow], matrix: &RouteMatrix) -> bool {
    if order.is_empty() {
        return true;
    }
    let depot = order[0];
    let mut time = match depot_start_time(windows, depot) {
        Some(time) => time,
        None => return false,
    };
    for pair in order.windows(2) {
        let from = pair[0];
        let to = pair[1];
        let Some(next) = next_service_time(time, from, to, windows, matrix, depot) else {
            return false;
        };
        time = next;
    }
    if order.len() >= 2 && order[order.len() - 1] == depot {
        if let Some(StopWindow::Window { end, .. }) = windows.get(depot).copied() {
            if time > end + 1e-9 {
                return false;
            }
        }
    }
    true
}

fn route_distance(order: &[usize], matrix: &RouteMatrix) -> i64 {
    if order.len() < 2 {
        return 0;
    }
    order
        .windows(2)
        .map(|pair| matrix.distance(pair[0], pair[1]))
        .sum()
}

fn two_opt(order: &[usize], windows: &[StopWindow], matrix: &RouteMatrix) -> Vec<usize> {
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
                let before = matrix.distance(a, b) + matrix.distance(c, d);
                let after = matrix.distance(a, c) + matrix.distance(b, d);
                if after < before {
                    best[i..=k].reverse();
                    if route_schedule_feasible(&best, windows, matrix) {
                        improved = true;
                    } else {
                        best[i..=k].reverse();
                    }
                }
                k += 1;
            }
            i += 1;
        }
    }
    best
}

fn parse_matrix_numbers(value: &Value, key: &str, n: usize) -> Result<Vec<Vec<f64>>, String> {
    let rows = value
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("OSRM thiếu `{key}`"))?;
    if rows.len() != n {
        return Err(format!("OSRM `{key}` có {} hàng, cần {n}", rows.len()));
    }
    let mut matrix = Vec::with_capacity(n);
    for row in rows {
        let columns = row
            .as_array()
            .ok_or_else(|| format!("OSRM `{key}` không phải ma trận"))?;
        if columns.len() != n {
            return Err(format!("OSRM `{key}` có {} cột, cần {n}", columns.len()));
        }
        let mut parsed = Vec::with_capacity(n);
        for cell in columns {
            let number = cell
                .as_f64()
                .ok_or_else(|| format!("OSRM `{key}` chứa giá trị không phải số"))?;
            if !number.is_finite() || number < 0.0 {
                return Err(format!("OSRM `{key}` chứa giá trị không hợp lệ"));
            }
            parsed.push(number);
        }
        matrix.push(parsed);
    }
    Ok(matrix)
}

/// Parse phản hồi OSRM table (`distances` tính bằng mét, `durations` giây).
/// Thiếu `distances` ⇒ lỗi để caller fallback haversine; thiếu `durations`
/// thì ước lượng phút theo tốc độ fallback.
fn parse_osrm_table(value: &Value, n: usize) -> Result<RouteMatrix, String> {
    if let Some(code) = value.get("code").and_then(Value::as_str) {
        if code != "Ok" {
            return Err(format!("OSRM trả code `{code}`"));
        }
    }
    let distances = parse_matrix_numbers(value, "distances", n)?;
    let durations = match value.get("durations") {
        None | Some(Value::Null) => None,
        Some(_) => Some(parse_matrix_numbers(value, "durations", n)?),
    };

    let mut distances_m = vec![vec![0_i64; n]; n];
    let mut durations_min = vec![vec![0.0_f64; n]; n];
    for i in 0..n {
        for j in 0..n {
            let distance = distances[i][j];
            let meters = distance.round();
            if !meters.is_finite() || meters > i64::MAX as f64 {
                return Err("OSRM `distances` quá lớn".to_string());
            }
            distances_m[i][j] = meters as i64;
            durations_min[i][j] = match &durations {
                Some(seconds) => seconds[i][j] / 60.0,
                None => distance / FALLBACK_SPEED_M_PER_MIN,
            };
        }
    }
    Ok(RouteMatrix {
        distances_m,
        durations_min,
        road_matrix: true,
        distance_model: "osrm",
    })
}

async fn fetch_osrm_table(base_url: &str, stops: &[RouteStop]) -> Result<RouteMatrix, String> {
    let coordinates = stops
        .iter()
        .map(|stop| format!("{},{}", stop.lng, stop.lat))
        .collect::<Vec<_>>()
        .join(";");
    let url = format!(
        "{}/table/v1/driving/{coordinates}?annotations=distance",
        base_url.trim_end_matches('/')
    );
    let client = reqwest::Client::builder()
        .timeout(OSRM_TIMEOUT)
        .build()
        .map_err(|error| format!("không tạo được HTTP client OSRM: {error}"))?;
    let response = client
        .get(&url)
        .send()
        .await
        .map_err(|error| format!("không gọi được OSRM: {error}"))?;
    if !response.status().is_success() {
        return Err(format!("OSRM trả {}", response.status()));
    }
    let payload: Value = response
        .json()
        .await
        .map_err(|error| format!("phản hồi OSRM không phải JSON: {error}"))?;
    parse_osrm_table(&payload, stops.len())
}

/// Giải tuyến. Hợp đồng giống `solveRouting` của bản cũ (mở rộng thêm
/// `time_window`, `weight`/`volume`; payload cũ vẫn hợp lệ).
fn solve_routing(stops: &[RouteStop], vehicles: &[RouteVehicle], depot_index: usize) -> Value {
    let matrix = RouteMatrix::haversine(stops);
    solve_routing_with_matrix(stops, vehicles, depot_index, &matrix)
}

fn solve_routing_with_matrix(
    stops: &[RouteStop],
    vehicles: &[RouteVehicle],
    depot_index: usize,
    matrix: &RouteMatrix,
) -> Value {
    let meta = solver_meta_for(stops, vehicles, matrix);
    if stops.is_empty() {
        return json!({
            "ok": false,
            "error": "Missing locations or vehicles",
            "meta": meta,
        });
    }
    if depot_index >= stops.len() {
        return json!({
            "ok": false,
            "error": format!(
                "Depot index {depot_index} out of range (0-{})",
                stops.len().saturating_sub(1)
            ),
            "meta": meta,
        });
    }

    let n = stops.len();
    if matrix.distances_m.len() != n || matrix.durations_min.len() != n {
        let fallback = RouteMatrix::haversine(stops);
        return solve_routing_with_matrix(stops, vehicles, depot_index, &fallback);
    }

    let windows: Vec<StopWindow> = stops.iter().map(stop_window).collect();
    let mut unassigned: Vec<bool> = (0..n).map(|index| index != depot_index).collect();
    let mut routes: Vec<Value> = Vec::new();
    let mut total_distance = 0_i64;

    for vehicle in vehicles {
        if !unassigned.iter().any(|pending| *pending) {
            break;
        }
        let Some(mut current_time) = depot_start_time(&windows, depot_index) else {
            break;
        };

        let mut load = StopLoad::default();
        let mut order = vec![depot_index];
        let mut current = depot_index;

        loop {
            let mut best: Option<(usize, i64, f64)> = None;
            for (index, pending) in unassigned.iter().enumerate() {
                if !pending {
                    continue;
                }
                let next_load = load.add(stop_load(&stops[index]));
                if !vehicle_accepts(vehicle, next_load) {
                    continue;
                }
                let Some(service_time) =
                    next_service_time(current_time, current, index, &windows, matrix, depot_index)
                else {
                    continue;
                };
                let distance = matrix.distance(current, index);
                let better = match best {
                    None => true,
                    Some((_, best_distance, best_time)) => {
                        distance < best_distance
                            || (distance == best_distance && service_time < best_time)
                    }
                };
                if better {
                    best = Some((index, distance, service_time));
                }
            }

            let Some((index, _, service_time)) = best else {
                break;
            };
            load = load.add(stop_load(&stops[index]));
            order.push(index);
            unassigned[index] = false;
            current = index;
            current_time = service_time;
        }

        if order.len() <= 1 {
            continue;
        }
        order.push(depot_index);

        let optimized = two_opt(&order, &windows, matrix);
        let final_order = if route_schedule_feasible(&optimized, &windows, matrix) {
            optimized
        } else {
            order
        };
        let distance = route_distance(&final_order, matrix);

        let route: Vec<Value> = final_order[..final_order.len() - 1]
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
            // giao = len - 1. Bản cũ tính `len - 2` nên báo thiếu một điểm
            // trên mỗi tuyến.
            "stops": route.len().saturating_sub(1),
        }));
        total_distance += distance;
    }

    // Bản cũ lọc `route.length > 2`, tức là **bỏ luôn** tuyến chỉ có một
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
            "meta": meta,
        });
    }

    json!({
        "ok": true,
        "routes": valid,
        "total_distance_meters": total_distance,
        "total_vehicles": valid.len(),
        "meta": meta,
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

/// Chạy solver với ma trận OSRM nếu `osrm_base` có cấu hình; mọi lỗi/timeout
/// đều fallback haversine × 1.41 và meta ghi đúng nguồn ma trận đã dùng.
async fn solve_routing_http(
    stops: &[RouteStop],
    vehicles: &[RouteVehicle],
    depot_index: usize,
    osrm_base: Option<&str>,
) -> Value {
    if stops.is_empty() || depot_index >= stops.len() {
        return solve_routing(stops, vehicles, depot_index);
    }
    if let Some(base) = osrm_base.map(str::trim).filter(|base| !base.is_empty()) {
        match fetch_osrm_table(base, stops).await {
            Ok(matrix) => {
                return solve_routing_with_matrix(stops, vehicles, depot_index, &matrix);
            }
            Err(error) => {
                tracing::warn!(%error, "vrp: OSRM thất bại, fallback haversine*1.41");
            }
        }
    }
    solve_routing(stops, vehicles, depot_index)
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

    let osrm_base = state.config.osrm_base_url();
    Ok(Json(
        solve_routing_http(
            &body.locations,
            &body.vehicles,
            body.depot_index.unwrap_or(0),
            osrm_base.as_deref(),
        )
        .await,
    ))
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
    tenant_tx_for(state, &tenant_id).await
}

async fn tenant_tx_for(
    state: &AppState,
    tenant_id: &str,
) -> Result<(String, sqlx::Transaction<'static, sqlx::Postgres>), ApiError> {
    let schema = tenant_schema(state, tenant_id).await.ok_or_else(|| {
        ApiError::Unavailable("tenant của phiên không có schema dữ liệu.".to_string())
    })?;

    let mut tx = state.db.begin().await.map_err(ApiError::Database)?;
    sqlx::query(&format!("SET LOCAL search_path TO \"{schema}\", public"))
        .execute(&mut *tx)
        .await
        .map_err(ApiError::Database)?;
    sqlx::query("SELECT set_config('app.tenant_id', $1, true)")
        .bind(tenant_id)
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
    ip: ClientIp,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, ApiError> {
    let actor = authorize_write_actor(&state, &headers)?;
    let (schema, mut tx) = tenant_tx_for(&state, &actor.tenant_id).await?;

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
    audit::record(
        &mut tx,
        audit_entry(&actor, &ip, "AI_MODEL_DELETED", "AiModel")
            .with_resource(id.as_str())
            .with_new(json!({ "id": id, "deleted": true })),
    )
    .await?;
    tx.commit().await.map_err(ApiError::Database)?;
    Ok(Json(json!({ "ok": true, "id": id })))
}

async fn activate_model(
    State(state): State<AppState>,
    headers: HeaderMap,
    ip: ClientIp,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, ApiError> {
    let actor = authorize_write_actor(&state, &headers)?;
    // Chỉ một mô hình hiện hành mỗi loại — hạ cờ cũ trong cùng transaction.
    let (schema, mut tx) = tenant_tx_for(&state, &actor.tenant_id).await?;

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

    audit::record(
        &mut tx,
        audit_entry(&actor, &ip, "AI_MODEL_ACTIVATED", "AiModel")
            .with_resource(id.as_str())
            .with_new(json!({ "id": id, "type": kind, "isCurrent": true })),
    )
    .await?;
    tx.commit().await.map_err(ApiError::Database)?;

    Ok(Json(json!({ "ok": true, "id": id, "isCurrent": true })))
}

async fn update_model(
    State(state): State<AppState>,
    headers: HeaderMap,
    ip: ClientIp,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let actor = authorize_write_actor(&state, &headers)?;
    let (schema, mut tx) = tenant_tx_for(&state, &actor.tenant_id).await?;

    let accuracy = body.get("accuracy").and_then(Value::as_f64);
    if let Some(accuracy) = accuracy {
        if !accuracy.is_finite() || !(0.0..=1.0).contains(&accuracy) {
            let _ = tx.rollback().await;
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
    audit::record(
        &mut tx,
        audit_entry(&actor, &ip, "AI_MODEL_UPDATED", "AiModel")
            .with_resource(id.as_str())
            .with_new(json!({
                "id": id,
                "name": body.get("name"),
                "version": body.get("version"),
                "accuracy": accuracy,
                "modelPath": body.get("modelPath").or_else(|| body.get("model_path")),
            })),
    )
    .await?;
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
    ip: ClientIp,
    Json(body): Json<FeedbackBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let actor = authorize_actor(&state, &headers)?;
    let (schema, mut tx) = tenant_tx_for(&state, &actor.tenant_id).await?;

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
    audit::record(
        &mut tx,
        audit_entry(&actor, &ip, "AI_FEEDBACK_CREATED", "AiFeedback")
            .with_resource(id.as_str())
            .with_new(json!({
                "id": id,
                "modelId": model_id,
                "resourceType": resource_type,
                "resourceId": resource_id,
                "confidence": confidence,
            })),
    )
    .await?;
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
    ip: ClientIp,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, ApiError> {
    let actor = authorize_write_actor(&state, &headers)?;
    let (schema, mut tx) = tenant_tx_for(&state, &actor.tenant_id).await?;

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
    audit::record(
        &mut tx,
        audit_entry(&actor, &ip, "AI_FEEDBACK_DELETED", "AiFeedback")
            .with_resource(id.as_str())
            .with_new(json!({ "id": id, "deleted": true })),
    )
    .await?;
    tx.commit().await.map_err(ApiError::Database)?;
    Ok(Json(json!({ "ok": true, "deleted": true })))
}

async fn train_demand_metrics(
    schema: &str,
    conn: &mut sqlx::PgConnection,
) -> Result<Option<DemandMetrics>, ApiError> {
    let sql = format!(
        "SELECT o.created_at::date::text AS day, \
                (EXTRACT(ISODOW FROM o.created_at::date) IN (6, 7)) AS is_weekend, \
                COUNT(DISTINCT o.id)::bigint AS orders, \
                COALESCE(SUM(oi.quantity), 0)::bigint AS items, \
                COALESCE(SUM(oi.quantity * COALESCE(p.weight_kg, 0)), 0)::float8 AS weight_kg \
         FROM \"{schema}\".orders o \
         LEFT JOIN \"{schema}\".order_items oi ON oi.order_id = o.id \
         LEFT JOIN \"{schema}\".products p ON p.id = oi.product_id \
         WHERE o.deleted_at IS NULL AND o.status <> 'CANCELLED' \
         GROUP BY 1, 2 ORDER BY 1"
    );
    let rows = sqlx::query(&sql)
        .fetch_all(&mut *conn)
        .await
        .map_err(ApiError::Database)?;

    let mut days = Vec::with_capacity(rows.len());
    for row in rows {
        days.push(DemandDay {
            orders: row
                .try_get::<i64, _>("orders")
                .map_err(ApiError::Database)?,
            items: row.try_get::<i64, _>("items").map_err(ApiError::Database)?,
            weight_kg: row
                .try_get::<f64, _>("weight_kg")
                .map_err(ApiError::Database)?,
            is_weekend: row
                .try_get::<bool, _>("is_weekend")
                .map_err(ApiError::Database)?,
        });
    }
    Ok(compute_demand_metrics(&days))
}

async fn train_delivery_metrics(
    schema: &str,
    conn: &mut sqlx::PgConnection,
) -> Result<Option<DeliveryMetrics>, ApiError> {
    let sql = format!(
        "SELECT COUNT(*)::bigint AS samples, \
                CAST(COALESCE(AVG(mins), 0) AS double precision) AS avg_minutes, \
                CAST(COALESCE(PERCENTILE_CONT(0.5) WITHIN GROUP (ORDER BY mins), 0) \
                     AS double precision) AS median_minutes, \
                CAST(COALESCE(STDDEV_POP(mins), 0) AS double precision) AS stddev_minutes, \
                CAST(MIN(mins) AS double precision) AS min_minutes, \
                CAST(MAX(mins) AS double precision) AS max_minutes, \
                COUNT(*) FILTER (WHERE is_weekend)::bigint AS weekend_samples, \
                CAST(AVG(mins) FILTER (WHERE is_weekend) AS double precision) AS weekend_avg_minutes, \
                CAST(AVG(mins) FILTER (WHERE NOT is_weekend) AS double precision) AS weekday_avg_minutes, \
                COUNT(*) FILTER (WHERE estimated_delivery_date IS NOT NULL)::bigint AS estimated_samples, \
                COUNT(*) FILTER ( \
                    WHERE estimated_delivery_date IS NOT NULL \
                      AND actual_delivery_time <= estimated_delivery_date \
                )::bigint AS on_time_samples \
         FROM ( \
             SELECT o.actual_delivery_time, o.estimated_delivery_date, \
                    CAST( \
                        EXTRACT(EPOCH FROM (o.actual_delivery_time - o.created_at)) / 60.0 \
                        AS double precision \
                    ) AS mins, \
                    EXTRACT(ISODOW FROM o.created_at) IN (6, 7) AS is_weekend \
             FROM \"{schema}\".orders o \
             WHERE o.deleted_at IS NULL \
               AND o.actual_delivery_time IS NOT NULL \
               AND o.actual_delivery_time > o.created_at \
         ) t"
    );
    let row = sqlx::query(&sql)
        .fetch_one(&mut *conn)
        .await
        .map_err(ApiError::Database)?;

    let delivery_sql = format!(
        "SELECT COUNT(*)::bigint AS total, \
                COUNT(*) FILTER (WHERE status = 'DELIVERED')::bigint AS delivered, \
                COUNT(*) FILTER (WHERE status = 'FAILED')::bigint AS failed \
         FROM \"{schema}\".deliveries WHERE deleted_at IS NULL"
    );
    let deliveries = sqlx::query(&delivery_sql)
        .fetch_one(&mut *conn)
        .await
        .map_err(ApiError::Database)?;

    let stats = DeliveryStats {
        samples: row
            .try_get::<i64, _>("samples")
            .map_err(ApiError::Database)?,
        avg_minutes: row
            .try_get::<f64, _>("avg_minutes")
            .map_err(ApiError::Database)?,
        median_minutes: row
            .try_get::<f64, _>("median_minutes")
            .map_err(ApiError::Database)?,
        stddev_minutes: row
            .try_get::<f64, _>("stddev_minutes")
            .map_err(ApiError::Database)?,
        min_minutes: row
            .try_get::<Option<f64>, _>("min_minutes")
            .map_err(ApiError::Database)?,
        max_minutes: row
            .try_get::<Option<f64>, _>("max_minutes")
            .map_err(ApiError::Database)?,
        weekend_samples: row
            .try_get::<i64, _>("weekend_samples")
            .map_err(ApiError::Database)?,
        weekend_avg_minutes: row
            .try_get::<Option<f64>, _>("weekend_avg_minutes")
            .map_err(ApiError::Database)?,
        weekday_avg_minutes: row
            .try_get::<Option<f64>, _>("weekday_avg_minutes")
            .map_err(ApiError::Database)?,
        estimated_samples: row
            .try_get::<i64, _>("estimated_samples")
            .map_err(ApiError::Database)?,
        on_time_samples: row
            .try_get::<i64, _>("on_time_samples")
            .map_err(ApiError::Database)?,
        deliveries_total: deliveries
            .try_get::<i64, _>("total")
            .map_err(ApiError::Database)?,
        deliveries_delivered: deliveries
            .try_get::<i64, _>("delivered")
            .map_err(ApiError::Database)?,
        deliveries_failed: deliveries
            .try_get::<i64, _>("failed")
            .map_err(ApiError::Database)?,
    };
    Ok(compute_delivery_metrics(stats))
}

async fn train_churn_metrics(
    schema: &str,
    conn: &mut sqlx::PgConnection,
) -> Result<Option<ChurnMetrics>, ApiError> {
    let sql = format!(
        "WITH client_orders AS ( \
             SELECT o.client_id, \
                    COUNT(*)::bigint AS total_orders, \
                    AVG(o.cod_amount::float8) AS avg_order_value, \
                    CAST( \
                        EXTRACT(EPOCH FROM (now()::timestamp - MAX(o.created_at))) / 86400.0 \
                        AS double precision \
                    ) AS days_since_last, \
                    CAST( \
                        EXTRACT(EPOCH FROM (MAX(o.created_at) - MIN(o.created_at))) / 86400.0 + 1.0 \
                        AS double precision \
                    ) AS lifetime_days \
             FROM \"{schema}\".orders o \
             WHERE o.deleted_at IS NULL \
               AND o.status <> 'CANCELLED' \
               AND o.client_id IS NOT NULL \
             GROUP BY o.client_id \
         ) \
         SELECT COUNT(*)::bigint AS total_clients, \
                COUNT(co.client_id)::bigint AS clients_with_orders, \
                COUNT(*) FILTER (WHERE co.client_id IS NULL)::bigint AS clients_without_orders, \
                COALESCE(SUM(co.total_orders), 0)::bigint AS total_orders, \
                CAST(AVG(COALESCE(co.total_orders, 0)::float8) AS double precision) \
                    AS avg_orders_per_client, \
                CAST(AVG(co.days_since_last) AS double precision) \
                    AS avg_days_since_last_order, \
                CAST(PERCENTILE_CONT(0.5) WITHIN GROUP (ORDER BY co.days_since_last) \
                    AS double precision) AS median_days_since_last_order, \
                COUNT(*) FILTER ( \
                    WHERE co.client_id IS NULL OR co.days_since_last > $1 \
                )::bigint AS churned_clients, \
                CAST(AVG(co.avg_order_value) AS double precision) AS avg_order_value, \
                CAST(AVG(co.lifetime_days) AS double precision) AS avg_lifetime_days \
         FROM \"{schema}\".clients c \
         LEFT JOIN client_orders co ON co.client_id = c.id \
         WHERE c.deleted_at IS NULL"
    );
    let row = sqlx::query(&sql)
        .bind(CHURN_THRESHOLD_DAYS)
        .fetch_one(&mut *conn)
        .await
        .map_err(ApiError::Database)?;

    let stats = ChurnStats {
        total_clients: row
            .try_get::<i64, _>("total_clients")
            .map_err(ApiError::Database)?,
        clients_with_orders: row
            .try_get::<i64, _>("clients_with_orders")
            .map_err(ApiError::Database)?,
        clients_without_orders: row
            .try_get::<i64, _>("clients_without_orders")
            .map_err(ApiError::Database)?,
        total_orders: row
            .try_get::<i64, _>("total_orders")
            .map_err(ApiError::Database)?,
        avg_orders_per_client: row
            .try_get::<Option<f64>, _>("avg_orders_per_client")
            .map_err(ApiError::Database)?,
        avg_days_since_last_order: row
            .try_get::<Option<f64>, _>("avg_days_since_last_order")
            .map_err(ApiError::Database)?,
        median_days_since_last_order: row
            .try_get::<Option<f64>, _>("median_days_since_last_order")
            .map_err(ApiError::Database)?,
        churned_clients: row
            .try_get::<i64, _>("churned_clients")
            .map_err(ApiError::Database)?,
        avg_order_value: row
            .try_get::<Option<f64>, _>("avg_order_value")
            .map_err(ApiError::Database)?,
        avg_lifetime_days: row
            .try_get::<Option<f64>, _>("avg_lifetime_days")
            .map_err(ApiError::Database)?,
    };
    Ok(compute_churn_metrics(stats))
}

async fn train(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(kind): AxumPath<String>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    // Giữ xác thực JWT/AI_API_KEY như nhóm route AI; sau đó `tenant_tx` kiểm
    // tra tenant và ghim `app.tenant_id` để RLS áp đúng khi đọc dữ liệu/ghi model.
    authorize(&state, &headers)?;
    let kind = TrainKind::parse(&kind).ok_or_else(|| {
        ApiError::BadRequest(format!(
            "kind '{kind}' không được hỗ trợ. Giá trị hợp lệ: demand, delivery_time, churn."
        ))
    })?;
    let (schema, mut tx) = tenant_tx(&state, &headers).await?;

    let (metrics, accuracy) = match kind {
        TrainKind::Demand => match train_demand_metrics(&schema, &mut tx).await? {
            Some(metrics) => (demand_metrics_json(&metrics), metrics.accuracy),
            None => {
                let _ = tx.rollback().await;
                return Err(ApiError::BadRequest(
                    "Không đủ dữ liệu để huấn luyện mô hình demand: tenant chưa có đơn hàng hợp lệ."
                        .to_string(),
                ));
            }
        },
        TrainKind::DeliveryTime => match train_delivery_metrics(&schema, &mut tx).await? {
            Some(metrics) => (delivery_metrics_json(&metrics), metrics.accuracy),
            None => {
                let _ = tx.rollback().await;
                return Err(ApiError::BadRequest(
                    "Không đủ dữ liệu để huấn luyện mô hình delivery_time: chưa có đơn giao thành công với thời điểm giao."
                        .to_string(),
                ));
            }
        },
        TrainKind::Churn => match train_churn_metrics(&schema, &mut tx).await? {
            Some(metrics) => (churn_metrics_json(&metrics), metrics.accuracy),
            None => {
                let _ = tx.rollback().await;
                return Err(ApiError::BadRequest(
                    "Không đủ dữ liệu để huấn luyện mô hình churn: cần khách hàng có đơn hàng hợp lệ."
                        .to_string(),
                ));
            }
        },
    };

    let aliases: Vec<String> = kind
        .aliases()
        .iter()
        .map(|alias| alias.to_string())
        .collect();
    let existing: i64 = sqlx::query_scalar(&format!(
        "SELECT COUNT(*) FROM \"{schema}\".ai_models \
         WHERE lower(replace(replace(\"type\", '-', '_'), ' ', '_')) = ANY($1)"
    ))
    .bind(&aliases)
    .fetch_one(&mut *tx)
    .await
    .map_err(ApiError::Database)?;
    let version = format!("1.0.{existing}");

    let metadata = json!({
        "kind": kind.slug(),
        "algorithm": "statistical-baseline",
        "metrics": metrics,
    });
    let metadata_raw = serde_json::to_string(&metadata)
        .map_err(|error| ApiError::Internal(format!("không mã hoá metadata model: {error}")))?;
    let model_path = format!("baseline://{}/{}", kind.slug(), version);
    let id = uuid::Uuid::new_v4().to_string();

    sqlx::query(&format!(
        "UPDATE \"{schema}\".ai_models SET is_current = false, updated_at = now() \
         WHERE lower(replace(replace(\"type\", '-', '_'), ' ', '_')) = ANY($1) \
           AND is_current AND deleted_at IS NULL"
    ))
    .bind(&aliases)
    .execute(&mut *tx)
    .await
    .map_err(ApiError::Database)?;

    let insert = format!(
        "INSERT INTO \"{schema}\".ai_models \
           (id, name, version, \"type\", accuracy, model_path, is_current, trained_at, \
            metadata, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, true, now(), $7, now(), now()) \
         RETURNING {MODEL_SELECT}"
    );
    let row = sqlx::query(&insert)
        .bind(&id)
        .bind(kind.model_name())
        .bind(&version)
        .bind(kind.slug())
        .bind(accuracy)
        .bind(&model_path)
        .bind(&metadata_raw)
        .fetch_one(&mut *tx)
        .await
        .map_err(ApiError::Database)?;

    tx.commit().await.map_err(ApiError::Database)?;
    let model = model_json(&row);

    Ok((
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "kind": kind.slug(),
            "modelId": id,
            "model": model,
            "metrics": metadata["metrics"],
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

    fn stop(id: &str, lat: f64, lng: f64, demand: Option<f64>) -> RouteStop {
        RouteStop {
            id: id.into(),
            lat,
            lng,
            demand,
            weight: None,
            volume: None,
            time_window: None,
            time_window_start: None,
            time_window_end: None,
        }
    }

    fn stops() -> Vec<RouteStop> {
        vec![
            stop("depot", 10.7769, 106.7009, Some(0.0)),
            stop("a", 10.7800, 106.7040, Some(2.0)),
            stop("b", 10.7900, 106.7100, Some(3.0)),
            stop("c", 10.8100, 106.7300, Some(4.0)),
        ]
    }

    fn vehicle(id: &str, capacity: f64) -> RouteVehicle {
        RouteVehicle {
            id: id.to_string(),
            capacity,
            capacity_weight: None,
            capacity_volume: None,
        }
    }

    fn vehicle_with_caps(
        id: &str,
        capacity: f64,
        capacity_weight: Option<f64>,
        capacity_volume: Option<f64>,
    ) -> RouteVehicle {
        RouteVehicle {
            id: id.to_string(),
            capacity,
            capacity_weight,
            capacity_volume,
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
        let a = stop("a", 10.0, 106.0, None);
        let b = stop("b", 10.01, 106.01, None);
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

    #[test]
    fn train_kind_accepts_supported_names_and_rejects_unknown() {
        assert_eq!(TrainKind::parse("demand"), Some(TrainKind::Demand));
        assert_eq!(TrainKind::parse(" DEMAND "), Some(TrainKind::Demand));
        assert_eq!(
            TrainKind::parse("delivery-time"),
            Some(TrainKind::DeliveryTime)
        );
        assert_eq!(
            TrainKind::parse("delivery_time"),
            Some(TrainKind::DeliveryTime)
        );
        assert_eq!(TrainKind::parse("churn"), Some(TrainKind::Churn));
        assert_eq!(TrainKind::parse("routing"), None);
        assert_eq!(TrainKind::parse(""), None);
    }

    #[test]
    fn demand_baseline_metrics_require_orders_and_compute_trend() {
        assert!(compute_demand_metrics(&[]).is_none());
        assert!(compute_demand_metrics(&[DemandDay {
            orders: 0,
            items: 0,
            weight_kg: 0.0,
            is_weekend: false,
        }])
        .is_none());

        let metrics = compute_demand_metrics(&[
            DemandDay {
                orders: 2,
                items: 4,
                weight_kg: 20.0,
                is_weekend: false,
            },
            DemandDay {
                orders: 2,
                items: 2,
                weight_kg: 10.0,
                is_weekend: false,
            },
            DemandDay {
                orders: 4,
                items: 6,
                weight_kg: 60.0,
                is_weekend: true,
            },
            DemandDay {
                orders: 4,
                items: 8,
                weight_kg: 80.0,
                is_weekend: true,
            },
        ])
        .expect("metrics");
        assert_eq!(metrics.total_orders, 12);
        assert_eq!(metrics.total_items, 20);
        assert_eq!(metrics.avg_weight_per_item, 8.5);
        assert_eq!(metrics.trend_ratio, 2.0);
        assert_eq!(metrics.weekday_days, 2);
        assert_eq!(metrics.weekend_days, 2);
        assert_eq!(metrics.weekday_avg_orders, Some(2.0));
        assert_eq!(metrics.weekend_avg_orders, Some(4.0));
        assert!((0.0..=1.0).contains(&metrics.accuracy));
        let value = demand_metrics_json(&metrics);
        assert_eq!(value["total_orders"], json!(12));
        assert_eq!(value["avg_weight_per_item"], json!(8.5));
        assert_eq!(value["weekend_avg_orders"], json!(4.0));
    }

    #[test]
    fn demand_baseline_uses_learned_weight_per_item() {
        // 10 item * 8.5 kg * 1.1 (thứ Hai) * 1.2 (trong giờ) = 112.2
        assert_eq!(baseline_demand(10.0, 1.0, 12.0, 8.5), 112.2);
        // Trọng lượng vô lý/không dương ⇒ rơi về hằng số 12.5 kg.
        assert_eq!(
            baseline_demand(10.0, 1.0, 12.0, 0.0),
            fallback_demand(10.0, 1.0, 12.0)
        );
    }

    #[test]
    fn delivery_baseline_metrics_and_prediction() {
        assert!(compute_delivery_metrics(DeliveryStats {
            samples: 0,
            avg_minutes: 0.0,
            median_minutes: 0.0,
            stddev_minutes: 0.0,
            min_minutes: None,
            max_minutes: None,
            weekend_samples: 0,
            weekend_avg_minutes: None,
            weekday_avg_minutes: None,
            estimated_samples: 0,
            on_time_samples: 0,
            deliveries_total: 0,
            deliveries_delivered: 0,
            deliveries_failed: 0,
        })
        .is_none());

        let metrics = compute_delivery_metrics(DeliveryStats {
            samples: 4,
            avg_minutes: 40.0,
            median_minutes: 38.0,
            stddev_minutes: 8.0,
            min_minutes: Some(30.0),
            max_minutes: Some(52.0),
            weekend_samples: 1,
            weekend_avg_minutes: Some(50.0),
            weekday_avg_minutes: Some(36.666),
            estimated_samples: 4,
            on_time_samples: 3,
            deliveries_total: 6,
            deliveries_delivered: 4,
            deliveries_failed: 1,
        })
        .expect("metrics");
        assert_eq!(metrics.on_time_rate, Some(0.75));
        assert_eq!(metrics.avg_minutes, 40.0);
        assert!((0.0..=1.0).contains(&metrics.accuracy));
        assert_eq!(
            baseline_delivery_prediction(
                metrics.avg_minutes,
                metrics.weekday_avg_minutes,
                metrics.weekend_avg_minutes,
                12.0,
                false
            ),
            Some(40.34)
        );
        assert_eq!(
            baseline_delivery_prediction(
                metrics.avg_minutes,
                metrics.weekday_avg_minutes,
                metrics.weekend_avg_minutes,
                22.0,
                true
            ),
            Some(45.0)
        );
    }

    #[test]
    fn churn_baseline_metrics_and_calibration() {
        assert!(compute_churn_metrics(ChurnStats {
            total_clients: 0,
            clients_with_orders: 0,
            clients_without_orders: 0,
            total_orders: 0,
            avg_orders_per_client: None,
            avg_days_since_last_order: None,
            median_days_since_last_order: None,
            churned_clients: 0,
            avg_order_value: None,
            avg_lifetime_days: None,
        })
        .is_none());

        let metrics = compute_churn_metrics(ChurnStats {
            total_clients: 10,
            clients_with_orders: 8,
            clients_without_orders: 2,
            total_orders: 24,
            avg_orders_per_client: Some(2.4),
            avg_days_since_last_order: Some(45.0),
            median_days_since_last_order: Some(35.0),
            churned_clients: 3,
            avg_order_value: Some(120_000.0),
            avg_lifetime_days: Some(90.0),
        })
        .expect("metrics");
        assert_eq!(metrics.churn_rate, 0.3);
        assert_eq!(metrics.avg_orders_per_client, 2.4);
        assert!((0.0..=1.0).contains(&metrics.accuracy));

        let calibrated = calibrated_churn(45.0, 2.4, 0.3, 45.0, 2.4);
        assert!((calibrated - 0.3).abs() < 0.01, "churn={calibrated}");
        let low = calibrated_churn(5.0, 2.4, 0.3, 45.0, 2.4);
        let high = calibrated_churn(120.0, 2.4, 0.3, 45.0, 2.4);
        assert!(low < calibrated && calibrated < high);
        assert!((0.0..=1.0).contains(&low) && (0.0..=1.0).contains(&high));
    }

    #[test]
    fn active_model_metric_reader_reads_nested_metrics() {
        let metadata = json!({
            "kind": "demand",
            "metrics": { "avg_weight_per_item": 8.5, "bad": "x" }
        });
        assert_eq!(metric_f64(&metadata, "avg_weight_per_item"), Some(8.5));
        assert_eq!(metric_f64(&metadata, "bad"), None);
        assert_eq!(metric_f64(&metadata, "missing"), None);
    }

    fn with_window(mut stop: RouteStop, start: f64, end: f64) -> RouteStop {
        stop.time_window = Some(TimeWindow {
            start: Some(start),
            end: Some(end),
        });
        stop
    }

    fn weighted_stops() -> Vec<RouteStop> {
        let mut locations = stops();
        for location in &mut locations {
            location.demand = None;
        }
        locations[1].weight = Some(6.0);
        locations[1].volume = Some(0.4);
        locations[2].weight = Some(5.0);
        locations[2].volume = Some(0.7);
        locations[3].weight = Some(1.0);
        locations[3].volume = Some(0.2);
        locations
    }

    #[test]
    fn routing_waits_for_time_window_start_and_reports_meta() {
        let mut locations = stops();
        // Đến sớm (~1 phút) phải chờ tới start=30, end=60 vẫn kịp.
        locations[1] = with_window(locations[1].clone(), 30.0, 60.0);
        let result = solve_routing(&locations, &[vehicle("v1", 20.0)], 0);
        assert_eq!(result["ok"], json!(true));
        assert_eq!(result["meta"]["time_windows"], json!(true));
        assert_eq!(result["meta"]["road_matrix"], json!(false));
        assert_eq!(result["meta"]["distance_model"], json!("haversine*1.41"));
        assert_eq!(result["total_vehicles"], json!(1));
    }

    #[test]
    fn routing_reports_infeasible_when_time_window_cannot_be_met() {
        let mut locations = stops();
        // Cửa sổ quá hẹp (end=0.001 phút) ⇒ không thể tới kịp.
        locations[1] = with_window(locations[1].clone(), 0.0, 0.001);
        let result = solve_routing(&locations, &[vehicle("v1", 20.0)], 0);
        assert_eq!(result["ok"], json!(false));
        assert!(result["error"]
            .as_str()
            .unwrap_or_default()
            .contains("unassigned"));
        assert_eq!(result["meta"]["time_windows"], json!(true));
    }

    #[test]
    fn routing_rejects_inverted_time_window_as_unassigned() {
        let mut locations = stops();
        locations[2] = with_window(locations[2].clone(), 10.0, 5.0);
        let result = solve_routing(&locations, &[vehicle("v1", 20.0)], 0);
        assert_eq!(result["ok"], json!(false));
        assert!(result["error"]
            .as_str()
            .unwrap_or_default()
            .contains("unassigned"));
    }

    #[test]
    fn routing_enforces_weight_and_volume_capacity() {
        let locations = weighted_stops();

        // Một xe: tổng weight 12 > 10 và volume 1.3 > 1.0 ⇒ còn điểm chưa gán.
        let one = solve_routing(
            &locations,
            &[vehicle_with_caps("v1", 0.0, Some(10.0), Some(1.0))],
            0,
        );
        assert_eq!(one["ok"], json!(false));
        assert!(one["error"]
            .as_str()
            .unwrap_or_default()
            .contains("unassigned"));
        assert_eq!(one["meta"]["capacity_unit"], json!("kg+m3"));

        // Hai xe cùng ràng buộc ⇒ chia tải được và gán hết.
        let two = solve_routing(
            &locations,
            &[
                vehicle_with_caps("v1", 0.0, Some(10.0), Some(1.0)),
                vehicle_with_caps("v2", 0.0, Some(10.0), Some(1.0)),
            ],
            0,
        );
        assert_eq!(two["ok"], json!(true));
        assert_eq!(two["meta"]["capacity_unit"], json!("kg+m3"));
        assert_eq!(two["total_vehicles"], json!(2));
    }

    #[test]
    fn routing_meta_reflects_weight_only_and_volume_only_units() {
        let mut weight_only = weighted_stops();
        for location in &mut weight_only {
            location.volume = None;
        }
        let result = solve_routing(
            &weight_only,
            &[vehicle_with_caps("v1", 0.0, Some(50.0), None)],
            0,
        );
        assert_eq!(result["ok"], json!(true));
        assert_eq!(result["meta"]["capacity_unit"], json!("kg"));

        let mut volume_only = weighted_stops();
        for location in &mut volume_only {
            location.weight = None;
        }
        let result = solve_routing(
            &volume_only,
            &[vehicle_with_caps("v1", 0.0, None, Some(5.0))],
            0,
        );
        assert_eq!(result["ok"], json!(true));
        assert_eq!(result["meta"]["capacity_unit"], json!("m3"));
    }

    #[test]
    fn routing_payload_parses_time_window_and_capacity_aliases() {
        let body: SolveBody = serde_json::from_value(json!({
            "locations": [
                { "id": "depot", "lat": 10.77, "lng": 106.70 },
                {
                    "id": "a",
                    "lat": 10.78,
                    "lng": 106.71,
                    "weight_kg": 4.5,
                    "volume_cbm": 0.8,
                    "timeWindow": { "start": 10, "end": 20 }
                }
            ],
            "vehicles": [{
                "id": "v1",
                "capacityWeight": 100,
                "capacityVolume": 2.5
            }],
            "depot_index": 0
        }))
        .expect("payload hợp lệ");
        assert_eq!(body.locations[1].weight, Some(4.5));
        assert_eq!(body.locations[1].volume, Some(0.8));
        assert_eq!(
            stop_window(&body.locations[1]),
            StopWindow::Window {
                start: 10.0,
                end: 20.0
            }
        );
        assert_eq!(body.vehicles[0].capacity_weight, Some(100.0));
        assert_eq!(body.vehicles[0].capacity_volume, Some(2.5));
    }

    #[test]
    fn osrm_table_parser_reads_meters_and_duration_minutes() {
        let payload = json!({
            "code": "Ok",
            "distances": [[0, 1500], [1600, 0]],
            "durations": [[0, 180], [200, 0]]
        });
        let matrix = parse_osrm_table(&payload, 2).expect("ma trận hợp lệ");
        assert!(matrix.road_matrix);
        assert_eq!(matrix.distance_model, "osrm");
        assert_eq!(matrix.distances_m[0][1], 1500);
        assert_eq!(matrix.distances_m[1][0], 1600);
        assert!((matrix.durations_min[0][1] - 3.0).abs() < 1e-9);
        assert!((matrix.durations_min[1][0] - 200.0 / 60.0).abs() < 1e-9);

        // Không có durations ⇒ ước lượng phút từ mét theo tốc độ fallback.
        let payload = json!({
            "code": "Ok",
            "distances": [[0, 1000], [1000, 0]]
        });
        let matrix = parse_osrm_table(&payload, 2).expect("ma trận hợp lệ");
        assert!((matrix.durations_min[0][1] - 2.0).abs() < 1e-9);
    }

    #[test]
    fn osrm_table_parser_rejects_invalid_payloads() {
        assert!(parse_osrm_table(&json!({ "code": "InvalidQuery" }), 2).is_err());
        assert!(parse_osrm_table(&json!({ "code": "Ok" }), 2).is_err());
        assert!(parse_osrm_table(&json!({ "code": "Ok", "distances": [[0, 10]] }), 2).is_err());
        assert!(parse_osrm_table(
            &json!({
                "code": "Ok",
                "distances": [[0, 10], [10, 0]],
                "durations": [[0, "bad"], [1, 0]]
            }),
            2
        )
        .is_err());
        assert!(
            parse_osrm_table(&json!({ "code": "Ok", "distances": [[0, -1], [1, 0]] }), 2).is_err()
        );
    }

    async fn mock_http_once(
        status_line: &'static str,
        body: &str,
    ) -> (String, tokio::task::JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind localhost");
        let addr = listener.local_addr().expect("local addr");
        let body = body.to_string();
        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut data = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let read = socket.read(&mut buf).await.expect("read request");
                if read == 0 {
                    break;
                }
                data.extend_from_slice(&buf[..read]);
                if data.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            let request = String::from_utf8_lossy(&data).into_owned();
            let response = format!(
                "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
            let _ = socket.shutdown().await;
            request
        });
        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn routing_uses_osrm_matrix_when_configured() {
        let (base, handle) = mock_http_once(
            "200 OK",
            r#"{"code":"Ok","distances":[[0,1200],[1200,0]],"durations":[[0,120],[120,0]]}"#,
        )
        .await;
        let locations = vec![
            stop("depot", 10.7769, 106.7009, Some(0.0)),
            stop("a", 10.7800, 106.7040, Some(1.0)),
        ];

        let result =
            solve_routing_http(&locations, &[vehicle("v1", 10.0)], 0, Some(base.as_str())).await;
        assert_eq!(result["ok"], json!(true));
        // 1200 (depot→a) + 1200 (a→depot) theo ma trận OSRM.
        assert_eq!(result["total_distance_meters"], json!(2400));
        assert_eq!(result["meta"]["road_matrix"], json!(true));
        assert_eq!(result["meta"]["distance_model"], json!("osrm"));

        let request = handle.await.expect("mock server");
        assert!(request.starts_with("GET /table/v1/driving/"));
        // OSRM nhận toạ độ lng,lat ngăn bằng `;` và annotations=distance.
        assert!(request.contains("106.7009,10.7769;106.704,10.78?annotations=distance"));
    }

    #[tokio::test]
    async fn routing_falls_back_to_haversine_when_osrm_fails() {
        let (base, handle) = mock_http_once("503 Service Unavailable", "down").await;
        let result =
            solve_routing_http(&stops(), &[vehicle("v1", 20.0)], 0, Some(base.as_str())).await;
        assert_eq!(result["ok"], json!(true));
        assert_eq!(result["meta"]["road_matrix"], json!(false));
        assert_eq!(result["meta"]["distance_model"], json!("haversine*1.41"));
        let _ = handle.await;
    }

    #[test]
    fn audit_entry_captures_actor_tenant_and_ip() {
        let actor = Actor {
            tenant_id: "tenant-1".into(),
            actor_id: "user-1".into(),
            actor_email: "admin@example.vn".into(),
        };
        let ip = ClientIp("198.51.100.7".into());
        let entry = audit_entry(&actor, &ip, "AI_MODEL_DELETED", "AiModel");
        assert_eq!(entry.tenant_id.as_deref(), Some("tenant-1"));
        assert_eq!(entry.actor_id, "user-1");
        assert_eq!(entry.actor_email, "admin@example.vn");
        assert_eq!(entry.action, "AI_MODEL_DELETED");
        assert_eq!(entry.resource_type, "AiModel");
        assert_eq!(entry.ip_address, "198.51.100.7");

        let system = Actor {
            tenant_id: "__system__".into(),
            actor_id: "ai-api-key".into(),
            actor_email: String::new(),
        };
        let entry = audit_entry(&system, &ip, "AI_FEEDBACK_DELETED", "AiFeedback");
        assert_eq!(entry.tenant_id, None);
        assert_eq!(entry.actor_email, "ai-api-key");
    }
}
