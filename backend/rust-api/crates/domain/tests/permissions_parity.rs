//! Parity guards: the Rust `Permission` enum and `Role::default_permissions`
//! must match the NestJS source of truth in `packages/shared-types` exactly.
//!
//! A drift here turns into 403 for every real user after cutover, because the
//! JWT is minted by Nest with the TS strings while Rust compares against
//! `Permission::as_str()`. These tests read the TS files at compile time
//! (`include_str!`) and fail the build on any missing or extra entry.

use std::collections::BTreeSet;

use domain::{Permission, Role};

/// Extract every quoted string literal inside the `Permissions = { ... }`
/// object. The TS source is hand-maintained simple (`Key: "value",` per line),
/// so a line-based scan is enough — no regex dependency.
fn parse_permissions_object(source: &str) -> BTreeSet<String> {
    let mut inside = false;
    let mut values = BTreeSet::new();

    for line in source.lines() {
        if line.contains("Permissions = {") {
            inside = true;
            continue;
        }
        if inside && line.trim_start().starts_with("} as const") {
            break;
        }
        if !inside {
            continue;
        }
        let Some(first) = line.find('"') else {
            continue;
        };
        let rest = &line[first + 1..];
        let Some(second) = rest.find('"') else {
            continue;
        };
        values.insert(rest[..second].to_string());
    }

    values
}

/// Parse `RolePermissionMap` from the TS file: each `[Roles.X]: [ ... ]`
/// block maps one role name to its default permission strings.
fn parse_role_permission_map(source: &str) -> Vec<(String, BTreeSet<String>)> {
    let mut entries = Vec::new();
    let mut current_role: Option<String> = None;
    let mut current_values = BTreeSet::new();
    let mut in_map = false;

    for line in source.lines() {
        if line.contains("RolePermissionMap") {
            in_map = true;
        }
        if !in_map {
            continue;
        }

        // Opening line `[Roles.TENANT_ADMIN]: [` — the `]` right after the
        // role name terminates the `Roles.X` access, not the array.
        if let Some(start) = line.find("[Roles.") {
            if let Some(end) = line[start..].find(']') {
                current_role = Some(line[start + "[Roles.".len()..start + end].to_string());
                current_values = BTreeSet::new();
                continue;
            }
        }

        // Closing line `],` while a role block is open.
        if current_role.is_some() && line.contains(']') {
            let role = current_role.take().expect("role block open");
            entries.push((role, std::mem::take(&mut current_values)));
            continue;
        }

        if let Some(first) = line.find('"') {
            if let Some(second) = line[first + 1..].find('"') {
                current_values.insert(line[first + 1..first + 1 + second].to_string());
            }
        }
    }

    entries
}

fn rust_role(name: &str) -> Role {
    match name {
        "TENANT_ADMIN" => Role::TenantAdmin,
        "WAREHOUSE_MANAGER" => Role::WarehouseManager,
        "WAREHOUSE_STAFF" => Role::WarehouseStaff,
        "LOGISTICS_MANAGER" => Role::LogisticsManager,
        "DRIVER" => Role::Driver,
        "CUSTOMER_CLIENT" => Role::CustomerClient,
        "TENANT_USER" => Role::TenantUser,
        other => panic!("role {other} in role-permission-map.ts has no Rust Role variant"),
    }
}

fn ts_role_name(role: Role) -> &'static str {
    match role {
        Role::TenantAdmin => "TENANT_ADMIN",
        Role::WarehouseManager => "WAREHOUSE_MANAGER",
        Role::WarehouseStaff => "WAREHOUSE_STAFF",
        Role::LogisticsManager => "LOGISTICS_MANAGER",
        Role::Driver => "DRIVER",
        Role::CustomerClient => "CUSTOMER_CLIENT",
        Role::TenantUser => "TENANT_USER",
        Role::SuperAdmin => panic!("SUPER_ADMIN is not part of the TS RolePermissionMap"),
    }
}

#[test]
fn permission_strings_match_typescript() {
    let ts = parse_permissions_object(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../../packages/shared-types/src/permissions.ts"
    )));

    let rust: BTreeSet<String> = Permission::ALL
        .iter()
        .map(|permission| permission.as_str().to_string())
        .collect();

    let missing_in_rust: Vec<&String> = ts.difference(&rust).collect();
    let extra_in_rust: Vec<&String> = rust.difference(&ts).collect();

    assert!(
        missing_in_rust.is_empty() && extra_in_rust.is_empty(),
        "permission drift vs packages/shared-types/src/permissions.ts:\n  \
         in TS but missing in Rust: {missing_in_rust:?}\n  \
         in Rust but not in TS: {extra_in_rust:?}"
    );
}

#[test]
fn role_default_permissions_match_typescript() {
    let map = parse_role_permission_map(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../../packages/shared-types/src/role-permission-map.ts"
    )));

    let ts_roles: BTreeSet<&str> = map.iter().map(|(role, _)| role.as_str()).collect();
    let expected_roles: BTreeSet<&str> = Role::ALL
        .iter()
        .filter(|role| **role != Role::SuperAdmin)
        .map(|role| ts_role_name(*role))
        .collect();

    // Every non-super-admin Rust role must appear in the TS map, and the TS
    // map must not carry roles Rust does not know. SUPER_ADMIN is handled
    // separately on both sides and excluded from this comparison.
    assert_eq!(
        ts_roles, expected_roles,
        "role set drift vs role-permission-map.ts"
    );

    for (name, ts_permissions) in &map {
        let role = rust_role(name);
        let rust_permissions: BTreeSet<&str> = role.default_permissions().iter().copied().collect();
        let ts_set: BTreeSet<&str> = ts_permissions.iter().map(String::as_str).collect();

        let missing_in_rust: Vec<&&str> = ts_set.difference(&rust_permissions).collect();
        let extra_in_rust: Vec<&&str> = rust_permissions.difference(&ts_set).collect();

        assert!(
            missing_in_rust.is_empty() && extra_in_rust.is_empty(),
            "default permissions drift for role {name} vs \
             role-permission-map.ts:\n  in TS but missing in Rust: \
             {missing_in_rust:?}\n  in Rust but not in TS: {extra_in_rust:?}"
        );
    }

    // SUPER_ADMIN is not a CustomRole in Nest; Rust mirrors that with "*".
    assert_eq!(Role::SuperAdmin.default_permissions(), &["*"]);
}
