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

//! Pure domain types shared by the HTTP layer and the persistence layer.
//!
//! No database or framework dependency lives here. The NestJS implementation
//! remains the source of truth until each module is migrated.

pub mod app;
pub mod auth;
pub mod models;

pub use app::{
    app_by_id, apps_for_roles, landing_for_roles, owner_of, AppDef, AppRef, Resource, APPS,
    PLATFORM,
};
pub use auth::{group_of_app, Claims, Permission, PortalGroup, Role};
pub use models::*;
