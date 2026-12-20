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

//! Ghép router công khai và router cần JWT.
//!
//! Mỗi nhóm nghiệp vụ là một module riêng, tự khai báo `router()` và danh sách
//! path đã port. `MODULES` là bảng đăng ký duy nhất — thêm nhóm mới chỉ cần
//! thêm một dòng vào đây, không phải sửa logic ghép router.
//!
//! Path chưa port lấy từ `contract.rs` (sinh từ controller Nest): đúng method +
//! path, handler trả 501. Nhờ vậy FE không bao giờ gặp 404 vì gõ sai route.

#[path = "../audit.rs"]
pub mod audit;
#[path = "../net.rs"]
pub mod net;

pub mod ai;
pub mod auth;
pub mod client_api;
pub mod contract;
pub mod events;
pub mod google;
pub mod gps;
pub mod health;
pub mod meta;
pub mod orders;
pub mod outbox;
pub mod support;
pub mod tenant_admin;
pub mod tenant_client;
pub mod tenant_crm;
pub mod tenant_finance;
pub mod tenant_fleet;
pub mod tenant_iam;
pub mod tenant_notify;
pub mod tenant_settings;
pub mod tenant_trips;
pub mod tenant_units;
pub mod tenant_upload;
pub mod tenant_wms_ops;
pub mod webhook;

use axum::{
    routing::{delete, get, patch, post, put, MethodRouter},
    Router,
};

use crate::{auth::AuthUser, error::ApiError, state::AppState};

pub struct RouteModule {
    pub public: fn() -> Router<AppState>,

    pub protected: fn() -> Router<AppState>,

    pub public_paths: &'static [&'static str],

    pub protected_paths: &'static [&'static str],
}
pub static MODULES: &[RouteModule] = &[
    RouteModule {
        public: health::router,
        protected: empty,
        public_paths: health::PATHS,
        protected_paths: &[],
    },
    RouteModule {
        public: meta::router,
        protected: empty,
        public_paths: meta::PATHS,
        protected_paths: &[],
    },
    RouteModule {
        public: auth::public_router,
        protected: auth::protected_router,
        public_paths: auth::PUBLIC_PATHS,
        protected_paths: auth::PROTECTED_PATHS,
    },
    RouteModule {
        public: tenant_iam::public_router,
        protected: tenant_iam::protected_router,
        public_paths: tenant_iam::PUBLIC_PATHS,
        protected_paths: tenant_iam::PROTECTED_PATHS,
    },
    RouteModule {
        public: orders::public_router,
        protected: orders::protected_router,
        public_paths: orders::PUBLIC_PATHS,
        protected_paths: orders::PROTECTED_PATHS,
    },
    RouteModule {
        public: tenant_notify::public_router,
        protected: tenant_notify::protected_router,
        public_paths: tenant_notify::PUBLIC_PATHS,
        protected_paths: tenant_notify::PROTECTED_PATHS,
    },
    RouteModule {
        public: tenant_settings::public_router,
        protected: tenant_settings::protected_router,
        public_paths: tenant_settings::PUBLIC_PATHS,
        protected_paths: tenant_settings::PROTECTED_PATHS,
    },
    RouteModule {
        public: tenant_admin::public_router,
        protected: tenant_admin::protected_router,
        public_paths: tenant_admin::PUBLIC_PATHS,
        protected_paths: tenant_admin::PROTECTED_PATHS,
    },
    RouteModule {
        public: tenant_client::public_router,
        protected: tenant_client::protected_router,
        public_paths: tenant_client::PUBLIC_PATHS,
        protected_paths: tenant_client::PROTECTED_PATHS,
    },
    RouteModule {
        public: client_api::public_router,
        protected: client_api::protected_router,
        public_paths: client_api::PUBLIC_PATHS,
        protected_paths: client_api::PROTECTED_PATHS,
    },
    RouteModule {
        public: tenant_crm::public_router,
        protected: tenant_crm::protected_router,
        public_paths: tenant_crm::PUBLIC_PATHS,
        protected_paths: tenant_crm::PROTECTED_PATHS,
    },
    RouteModule {
        public: tenant_finance::public_router,
        protected: tenant_finance::protected_router,
        public_paths: tenant_finance::PUBLIC_PATHS,
        protected_paths: tenant_finance::PROTECTED_PATHS,
    },
    RouteModule {
        public: tenant_fleet::public_router,
        protected: tenant_fleet::protected_router,
        public_paths: tenant_fleet::PUBLIC_PATHS,
        protected_paths: tenant_fleet::PROTECTED_PATHS,
    },
    RouteModule {
        public: tenant_upload::public_router,
        protected: tenant_upload::protected_router,
        public_paths: tenant_upload::PUBLIC_PATHS,
        protected_paths: tenant_upload::PROTECTED_PATHS,
    },
    RouteModule {
        public: tenant_trips::public_router,
        protected: tenant_trips::protected_router,
        public_paths: tenant_trips::PUBLIC_PATHS,
        protected_paths: tenant_trips::PROTECTED_PATHS,
    },
    RouteModule {
        public: tenant_units::public_router,
        protected: tenant_units::protected_router,
        public_paths: tenant_units::PUBLIC_PATHS,
        protected_paths: tenant_units::PROTECTED_PATHS,
    },
    RouteModule {
        public: tenant_wms_ops::public_router,
        protected: tenant_wms_ops::protected_router,
        public_paths: tenant_wms_ops::PUBLIC_PATHS,
        protected_paths: tenant_wms_ops::PROTECTED_PATHS,
    },
];

fn empty() -> Router<AppState> {
    Router::new()
}

pub fn edge_public_router() -> Router<AppState> {
    Router::new()
        .nest("/gps", gps::public_router())
        .nest("/inbound/webhooks", webhook::public_router())
        .nest("/ai", ai::public_router())
        .merge(ai::bare_routing_router())
}

pub const EXTENSIONS: &[&str] = &[
    // Ca đang mở của người dùng: hợp đồng Nest chỉ có start/end, thiếu bước đọc
    // trạng thái ca nên trang ca không biết đang mở ca nào.
    "GET /api/v1/inventory/ops/shift/current",
    // Danh sách lần tối ưu tuyến: hợp đồng Nest chỉ có `/{jobId}`, nhưng màn
    // `/logistics/optimize` cần đọc cả lịch sử.
    "GET /api/v1/logistics/routing/jobs",
    "POST /api/v1/finance/cod",
    "PATCH /api/v1/finance/cod/{id}/settle",
    "GET /api/v1/inventory/putaway",
    "GET /api/v1/inventory/stock-alerts",
    // Lịch sử nộp COD của tài xế: hợp đồng Nest chỉ có `POST`, nhưng màn Thu
    // nhập đọc lịch sử bằng GET. Thiếu route thì trang nhận 405 vĩnh viễn.
    "GET /api/v1/driver-app/remittance",
    // Cảnh báo SOS của chính tài xế: hợp đồng chỉ có `GET /logistics/sos`
    // (đòi `sos:manage`, tài xế không có), nên trang An toàn của app tài xế
    // nhận 403 vĩnh viễn. Route này lọc theo `driver_id` của phiên.
    "GET /api/v1/driver-app/sos",
    // Quản lý API key khách hàng (Customer Portal) — hợp đồng Nest chưa có,
    // frontend dùng để list/create/revoke key tích hợp của khách.
    "GET /api/v1/client/api-keys",
    "POST /api/v1/client/api-keys",
    "DELETE /api/v1/client/api-keys/{id}",
];

pub fn real_paths() -> Vec<&'static str> {
    MODULES
        .iter()
        .flat_map(|module| module.public_paths.iter().chain(module.protected_paths))
        .copied()
        .collect()
}

pub fn public_router() -> Router<AppState> {
    let mut router = Router::new();
    for module in MODULES {
        router = router.merge((module.public)());
    }
    router
        .merge(contract_router(true))
        .merge(edge_public_router())
}

pub fn protected_router() -> Router<AppState> {
    let mut router = Router::new();
    for module in MODULES {
        router = router.merge((module.protected)());
    }
    router.merge(contract_router(false))
}

fn contract_router(public: bool) -> Router<AppState> {
    let done: std::collections::HashSet<String> =
        real_paths().into_iter().map(str::to_string).collect();
    let mut router = Router::new();

    for def in contract::ROUTES {
        let key = format!("{} {}", def.method, def.path);
        if def.public != public || done.contains(&key) {
            continue;
        }

        let path = def.path.strip_prefix("/api/v1").unwrap_or(def.path);
        router = router.route(path, method_router(def.method, public));
    }

    router
}

fn method_router(method: &str, public: bool) -> MethodRouter<AppState> {
    match (method, public) {
        ("GET", true) => get(public_pending),
        ("POST", true) => post(public_pending),
        ("PATCH", true) => patch(public_pending),
        ("PUT", true) => put(public_pending),
        ("DELETE", true) => delete(public_pending),
        ("GET", false) => get(protected_pending),
        ("POST", false) => post(protected_pending),
        ("PATCH", false) => patch(protected_pending),
        ("PUT", false) => put(protected_pending),
        ("DELETE", false) => delete(protected_pending),
        _ => get(protected_pending),
    }
}

async fn public_pending() -> ApiError {
    ApiError::NotImplemented
}

async fn protected_pending(_user: AuthUser) -> ApiError {
    ApiError::NotImplemented
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ported_paths_are_unique() {
        let paths = real_paths();
        let unique: std::collections::HashSet<_> = paths.iter().collect();
        assert_eq!(
            unique.len(),
            paths.len(),
            "có path khai trùng giữa các module"
        );
    }

    #[test]
    fn ported_paths_exist_in_contract() {
        let contract: std::collections::HashSet<String> = contract::ROUTES
            .iter()
            .map(|route| format!("{} {}", route.method, route.path))
            .collect();
        let stray: Vec<_> = real_paths()
            .into_iter()
            .filter(|entry| {
                !contract.contains(*entry)
                    && !EXTENSIONS.contains(entry)
                    && !meta::PATHS.contains(entry)
            })
            .collect();
        assert!(
            stray.is_empty(),
            "route đã port nhưng không có trong hợp đồng Nest: {stray:?}"
        );
    }

    #[test]
    fn extension_paths_are_implemented() {
        let done: std::collections::HashSet<&str> = real_paths().into_iter().collect();
        for entry in EXTENSIONS {
            assert!(
                done.contains(entry),
                "route mở rộng chưa có handler: {entry}"
            );
        }
    }
}
