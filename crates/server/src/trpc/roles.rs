//! Roles (`routers/roles`, `helpers/roles.ts`, `helpers/user-roles.ts`) and assigning
//! them (`users.addRole`, `users.removeRole`). Nobody can grant, remove or hand out
//! permissions they do not hold, only owners touch the owner role, and only owners act
//! on an owner. Assignment changes channel access at once: the member is told which
//! channels appeared or went away and gets their new channel permissions.
//!
//! Not ported: stopping voice streams a change revokes (S3), plugin events and the
//! activity log (S4).

use super::{
    Session, TrpcError,
    error::invariant,
    validation::{enum_error, positive_id, regex_error, size_error, string_length},
};
use crate::{
    db::{ALL_PERMISSIONS, now_millis, system_user},
    permissions, publishers,
    queries::{self, OWNER_ROLE_ID},
    state::{AppState, events},
};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::LazyLock;

type Result<T> = std::result::Result<T, TrpcError>;

const MAX_ROLES: i64 = 100;
const STORAGE_MAX_QUOTA_PER_USER: f64 = 100.0 * 1024.0 * 1024.0 * 1024.0;

static HEX_COLOR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^#([A-Fa-f0-9]{6}|[A-Fa-f0-9]{3})$").unwrap());

/// `getRole`: one role with its permissions
pub async fn get_role(
    state: &AppState,
    role_id: i64,
) -> std::result::Result<Option<Value>, sqlx::Error> {
    Ok(queries::get_roles(&state.pool)
        .await?
        .into_iter()
        .find(|role| role.get("id").and_then(Value::as_i64) == Some(role_id)))
}

pub(super) fn role_permissions(role: &Value) -> Vec<String> {
    role.get("permissions")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|p| p.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// `ctx.hasPermission(list)`: owners hold everything, others need every one
pub(super) async fn has_all(
    state: &AppState,
    user_id: i64,
    wanted: &[String],
) -> std::result::Result<bool, sqlx::Error> {
    for permission in wanted {
        if !permissions::user_can(&state.pool, user_id, permission).await? {
            return Ok(false);
        }
    }

    Ok(true)
}

async fn is_owner(state: &AppState, user_id: i64) -> std::result::Result<bool, sqlx::Error> {
    Ok(queries::get_user_role_ids(&state.pool, user_id)
        .await?
        .contains(&OWNER_ROLE_ID))
}

/// `assertCanModifyOwnerRole`
pub(super) async fn assert_can_modify_owner_role(
    state: &AppState,
    actor: i64,
    role_id: i64,
    action: &str,
) -> Result<()> {
    if role_id != OWNER_ROLE_ID {
        return Ok(());
    }

    invariant(
        is_owner(state, actor).await?,
        "FORBIDDEN",
        &format!("Only users with the owner role can {action} the owner role"),
    )
}

/// Protect owner and system accounts from member administration.
pub(super) async fn assert_can_act_on_user(state: &AppState, target: i64) -> Result<()> {
    invariant(
        !is_owner(state, target).await? && !system_user::is(&state.pool, target).await?,
        "FORBIDDEN",
        "The server owner and Accordance account cannot be moderated.",
    )
}

/// `publishRole` with `publishCapabilityAccess`
async fn publish_role(
    state: &AppState,
    role_id: i64,
    topic: &'static str,
) -> std::result::Result<(), sqlx::Error> {
    let rules = queries::get_capability_access_rules(&state.pool).await?;
    state
        .pubsub
        .publish(events::PLUGIN_CAPABILITY_ACCESS_CHANGE, Value::Array(rules));

    if topic == events::ROLE_DELETE {
        state.pubsub.publish(topic, Value::from(role_id));
    } else if let Some(role) = get_role(state, role_id).await? {
        state.pubsub.publish(topic, role);
    }

    Ok(())
}

/// `syncRolePermissions`
async fn sync_permissions(
    state: &AppState,
    role_id: i64,
    list: &[String],
) -> std::result::Result<(), sqlx::Error> {
    let mut tx = state.pool.begin().await?;
    let now = now_millis();

    sqlx::query("DELETE FROM role_permissions WHERE role_id = ?")
        .bind(role_id)
        .execute(&mut *tx)
        .await?;

    for permission in list {
        sqlx::query("INSERT INTO role_permissions (role_id, permission, created_at, updated_at) VALUES (?, ?, ?, ?)")
            .bind(role_id)
            .bind(permission)
            .bind(now)
            .bind(now)
            .execute(&mut *tx)
            .await?;
    }

    tx.commit().await
}

/// `roles.getAll`
pub async fn get_all(session: &Session) -> Result<Value> {
    let state = session.state();
    permissions::needs_permission(&state.pool, session.user.id, "MANAGE_ROLES").await?;

    Ok(Value::Array(queries::get_roles(&state.pool).await?))
}

/// `roles.add`: a "New Role" without permissions; answers its id
pub async fn add(session: &Session) -> Result<Value> {
    let state = session.state();
    permissions::needs_permission(&state.pool, session.user.id, "MANAGE_ROLES").await?;

    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM roles")
        .fetch_one(&state.pool)
        .await?;
    invariant(
        total < MAX_ROLES,
        "BAD_REQUEST",
        &format!("This server cannot have more than {MAX_ROLES} roles."),
    )?;

    let role_id: i64 = sqlx::query_scalar(
        "INSERT INTO roles (name, color, is_default, is_persistent, storage_quota_override_enabled,
                            storage_space_quota, created_at)
         VALUES ('New Role', '#ffffff', 0, 0, 0, 0, ?) RETURNING id",
    )
    .bind(now_millis())
    .fetch_one(&state.pool)
    .await?;

    publish_role(state, role_id, events::ROLE_CREATE).await?;
    state.activity.log(
        "CREATED_ROLE",
        Some(session.user.id),
        json!({ "roleId": role_id, "roleName": "New Role" }),
    );
    Ok(Value::from(role_id))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInput {
    role_id: i64,
    name: String,
    color: String,
    permissions: Vec<String>,
    storage_quota_override_enabled: bool,
    storage_space_quota: f64,
}

/// `roles.update`: name, colour, storage quota and permissions (the owner role keeps
/// all of its permissions whatever is sent)
pub async fn update(session: &Session, input: UpdateInput) -> Result<()> {
    positive_id("roleId", input.role_id)?;
    string_length("name", &input.name, 1, 26)?;

    if !HEX_COLOR.is_match(&input.color) {
        return Err(regex_error(
            "color",
            "/^#([A-Fa-f0-9]{6}|[A-Fa-f0-9]{3})$/",
            "Invalid hex color",
        ));
    }

    if let Some(index) = input
        .permissions
        .iter()
        .position(|p| !ALL_PERMISSIONS.contains(&p.as_str()))
    {
        return Err(enum_error(
            serde_json::json!(["permissions", index]),
            ALL_PERMISSIONS,
        ));
    }

    if input.storage_space_quota < 0.0 {
        return Err(size_error("number", "storageSpaceQuota", true, 0));
    }
    if input.storage_space_quota > STORAGE_MAX_QUOTA_PER_USER {
        return Err(size_error(
            "number",
            "storageSpaceQuota",
            false,
            STORAGE_MAX_QUOTA_PER_USER as usize,
        ));
    }

    let state = session.state();
    let actor = session.user.id;
    permissions::needs_permission(&state.pool, actor, "MANAGE_ROLES").await?;

    let Some(role) = get_role(state, input.role_id).await? else {
        return Err(TrpcError::new("NOT_FOUND", "Role not found."));
    };

    assert_can_modify_owner_role(state, actor, input.role_id, "edit").await?;

    let current = role_permissions(&role);
    let added: Vec<String> = input
        .permissions
        .iter()
        .filter(|p| !current.contains(p))
        .cloned()
        .collect();
    let removed: Vec<String> = current
        .iter()
        .filter(|p| !input.permissions.contains(p))
        .cloned()
        .collect();

    invariant(
        has_all(state, actor, &added).await?,
        "FORBIDDEN",
        "You cannot grant permissions that you do not have.",
    )?;
    invariant(
        has_all(state, actor, &removed).await?,
        "FORBIDDEN",
        "You cannot remove permissions that you do not have.",
    )?;

    sqlx::query(
        "UPDATE roles SET name = ?, color = ?, storage_quota_override_enabled = ?, storage_space_quota = ?
         WHERE id = ?",
    )
    .bind(&input.name)
    .bind(&input.color)
    .bind(input.storage_quota_override_enabled)
    .bind(input.storage_space_quota as i64)
    .bind(input.role_id)
    .execute(&state.pool)
    .await?;

    if input.role_id != OWNER_ROLE_ID {
        // unique, in the order given. The reference inserts duplicates as sent and fails
        // on the primary key after it has already saved the name and colour
        let mut unique: Vec<String> = Vec::new();
        for permission in &input.permissions {
            if !unique.contains(permission) {
                unique.push(permission.clone());
            }
        }
        sync_permissions(state, input.role_id, &unique).await?;
        super::voice::stop_revoked_streams(state).await?;
    }

    publish_role(state, input.role_id, events::ROLE_UPDATE).await?;

    let permissions = get_role(state, input.role_id)
        .await?
        .map(|role| role_permissions(&role))
        .unwrap_or_default();
    // whole quotas as JSON integers, as JavaScript numbers print
    let quota = if input.storage_space_quota.fract() == 0.0 {
        json!(input.storage_space_quota as i64)
    } else {
        json!(input.storage_space_quota)
    };
    state.activity.log(
        "UPDATED_ROLE",
        Some(actor),
        json!({
            "roleId": input.role_id,
            "permissions": permissions,
            "values": {
                "name": input.name,
                "color": input.color,
                "storageQuotaOverrideEnabled": input.storage_quota_override_enabled,
                "storageSpaceQuota": quota,
            },
        }),
    );
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleIdInput {
    role_id: i64,
}

/// `roles.delete`: its members fall back to the default role
pub async fn delete(session: &Session, input: RoleIdInput) -> Result<()> {
    let state = session.state();
    permissions::needs_permission(&state.pool, session.user.id, "MANAGE_ROLES").await?;

    let Some(role) = get_role(state, input.role_id).await? else {
        return Err(TrpcError::new("NOT_FOUND", "Role not found"));
    };
    let flag = |key: &str| role.get(key).and_then(Value::as_bool) == Some(true);

    invariant(
        !flag("isPersistent"),
        "FORBIDDEN",
        "Cannot delete a persistent role",
    )?;
    invariant(
        !flag("isDefault"),
        "FORBIDDEN",
        "Cannot delete the default role",
    )?;

    let default: Option<i64> =
        sqlx::query_scalar("SELECT id FROM roles WHERE is_default = 1 LIMIT 1")
            .fetch_optional(&state.pool)
            .await?;
    let Some(default) = default.filter(|id| *id != OWNER_ROLE_ID) else {
        return Err(TrpcError::new("NOT_FOUND", "Default role not found"));
    };

    let mut tx = state.pool.begin().await?;
    let members: Vec<i64> = sqlx::query_scalar("SELECT user_id FROM user_roles WHERE role_id = ?")
        .bind(input.role_id)
        .fetch_all(&mut *tx)
        .await?;

    sqlx::query("DELETE FROM user_roles WHERE role_id = ?")
        .bind(input.role_id)
        .execute(&mut *tx)
        .await?;

    for member in &members {
        sqlx::query("INSERT INTO user_roles (user_id, role_id, created_at) VALUES (?, ?, ?) ON CONFLICT DO NOTHING")
            .bind(member)
            .bind(default)
            .bind(now_millis())
            .execute(&mut *tx)
            .await?;
    }

    sqlx::query("DELETE FROM roles WHERE id = ?")
        .bind(input.role_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    publish_role(state, input.role_id, events::ROLE_DELETE).await?;
    super::voice::stop_revoked_streams(state).await?;
    state.activity.log(
        "DELETED_ROLE",
        Some(session.user.id),
        json!({ "roleId": input.role_id, "roleName": role.get("name") }),
    );
    Ok(())
}

/// `roles.setDefault`: the role new members get
pub async fn set_default(session: &Session, input: RoleIdInput) -> Result<()> {
    positive_id("roleId", input.role_id)?;

    let state = session.state();
    permissions::needs_permission(&state.pool, session.user.id, "MANAGE_ROLES").await?;

    invariant(
        input.role_id != OWNER_ROLE_ID,
        "FORBIDDEN",
        "Owner cannot be the default role",
    )?;
    let mut tx = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    let default: Option<(i64, String)> =
        sqlx::query_as("SELECT id, name FROM roles WHERE is_default = 1 LIMIT 1")
            .fetch_optional(&mut *tx)
            .await?;
    let Some((default, old_name)) = default else {
        return Err(TrpcError::new("NOT_FOUND", "Default role not found"));
    };
    if input.role_id == default {
        return Ok(());
    }
    let new_name: String = sqlx::query_scalar("SELECT name FROM roles WHERE id = ?")
        .bind(input.role_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| TrpcError::new("NOT_FOUND", "Role not found"))?;
    let allowed: bool = sqlx::query_scalar(
        "WITH actor_permissions AS (
            SELECT rp.permission FROM user_roles ur
            JOIN role_permissions rp ON rp.role_id = ur.role_id WHERE ur.user_id = ?1
         )
         SELECT EXISTS (SELECT 1 FROM user_roles WHERE user_id = ?1 AND role_id = 1)
             OR (EXISTS (SELECT 1 FROM actor_permissions WHERE permission = 'MANAGE_ROLES')
                 AND NOT EXISTS (
                     SELECT permission FROM role_permissions WHERE role_id = ?2
                     EXCEPT SELECT permission FROM actor_permissions
                 ))",
    )
    .bind(session.user.id)
    .bind(input.role_id)
    .fetch_one(&mut *tx)
    .await?;
    invariant(
        allowed,
        "FORBIDDEN",
        "You cannot select a default role with permissions you do not have.",
    )?;
    sqlx::query("UPDATE roles SET is_default = 0 WHERE id = ?")
        .bind(default)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE roles SET is_default = 1 WHERE id = ?")
        .bind(input.role_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    publish_role(state, default, events::ROLE_UPDATE).await?;
    publish_role(state, input.role_id, events::ROLE_UPDATE).await?;
    state.activity.log(
        "UPDATED_DEFAULT_ROLE",
        Some(session.user.id),
        json!({
            "newRoleId": input.role_id,
            "oldRoleId": default,
            "newRoleName": new_name,
            "oldRoleName": old_name,
        }),
    );
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssignInput {
    user_id: i64,
    role_id: i64,
}

/// the checks `users.addRole` and `users.removeRole` share, in their order
async fn check_assignment(
    session: &Session,
    input: &AssignInput,
    action: &str,
    verb: &str,
) -> Result<()> {
    let state = session.state();
    let actor = session.user.id;
    permissions::needs_permission(&state.pool, actor, "MANAGE_USERS").await?;

    let role = get_role(state, input.role_id).await?;

    if action == "assign" {
        invariant(
            !system_user::is(&state.pool, input.user_id).await?,
            "FORBIDDEN",
            "The Accordance account cannot be given a role.",
        )?;
        let exists: Option<i64> = sqlx::query_scalar("SELECT id FROM users WHERE id = ? LIMIT 1")
            .bind(input.user_id)
            .fetch_optional(&state.pool)
            .await?;
        invariant(exists.is_some(), "NOT_FOUND", "User not found.")?;
    }

    let Some(role) = role else {
        return Err(TrpcError::new("NOT_FOUND", "Role not found"));
    };

    invariant(
        input.role_id != OWNER_ROLE_ID,
        "FORBIDDEN",
        "Use ownership transfer to change the server owner.",
    )?;
    invariant(
        has_all(state, actor, &role_permissions(&role)).await?,
        "FORBIDDEN",
        &format!("You cannot {verb} a role with permissions that you do not have."),
    )?;
    assert_can_act_on_user(state, input.user_id).await
}

async fn holds_role(
    state: &AppState,
    user_id: i64,
    role_id: i64,
) -> std::result::Result<bool, sqlx::Error> {
    Ok(
        sqlx::query("SELECT role_id FROM user_roles WHERE user_id = ? AND role_id = ? LIMIT 1")
            .bind(user_id)
            .bind(role_id)
            .fetch_optional(&state.pool)
            .await?
            .is_some(),
    )
}

pub(super) async fn visible_channel_ids(
    state: &AppState,
    user_id: i64,
) -> std::result::Result<Vec<i64>, sqlx::Error> {
    Ok(queries::get_channels_for_user(&state.pool, user_id)
        .await?
        .iter()
        .filter_map(|channel| channel.get("id").and_then(Value::as_i64))
        .collect())
}

/// `users.addRole` (`assignRole`)
pub async fn assign(session: &Session, input: AssignInput) -> Result<()> {
    check_assignment(session, &input, "assign", "assign").await?;

    let state = session.state();
    invariant(
        !holds_role(state, input.user_id, input.role_id).await?,
        "CONFLICT",
        "User already has this role",
    )?;

    let before = visible_channel_ids(state, input.user_id).await?;

    let changed = sqlx::query(
        "INSERT INTO user_roles (user_id, role_id, created_at)
         SELECT ?1, ?2, ?3 WHERE NOT EXISTS (
             SELECT 1 FROM user_roles WHERE user_id = ?1 AND role_id = 1
         )",
    )
    .bind(input.user_id)
    .bind(input.role_id)
    .bind(now_millis())
    .execute(&state.pool)
    .await?;
    invariant(
        changed.rows_affected() != 0,
        "FORBIDDEN",
        "Cannot manage the server owner.",
    )?;

    publishers::publish_user(state, input.user_id, events::USER_UPDATE).await?;
    publishers::publish_channel_list_change(state, input.user_id, before).await?;
    Ok(())
}

/// `users.removeRole` (`removeRole`)
pub async fn remove(session: &Session, input: AssignInput) -> Result<()> {
    check_assignment(session, &input, "remove", "remove").await?;

    let state = session.state();
    invariant(
        holds_role(state, input.user_id, input.role_id).await?,
        "NOT_FOUND",
        "User does not have this role",
    )?;

    let before = visible_channel_ids(state, input.user_id).await?;

    let changed = sqlx::query(
        "DELETE FROM user_roles WHERE user_id = ?1 AND role_id = ?2 AND NOT EXISTS (
             SELECT 1 FROM user_roles WHERE user_id = ?1 AND role_id = 1
         )",
    )
    .bind(input.user_id)
    .bind(input.role_id)
    .execute(&state.pool)
    .await?;
    invariant(
        changed.rows_affected() != 0,
        "FORBIDDEN",
        "Cannot manage the server owner.",
    )?;

    publishers::publish_user(state, input.user_id, events::USER_UPDATE).await?;
    publishers::publish_channel_list_change(state, input.user_id, before).await?;
    super::voice::stop_revoked_streams(state).await?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferInput {
    user_id: i64,
}

pub async fn transfer_ownership(session: &Session, input: TransferInput) -> Result<()> {
    use crate::db::ownership::{self, Transfer};

    positive_id("userId", input.user_id)?;
    let state = session.state();
    let actor = session.user.id;
    invariant(
        is_owner(state, actor).await?,
        "FORBIDDEN",
        "Only the owner can transfer ownership.",
    )?;
    let mut users: Vec<i64> =
        sqlx::query_scalar("SELECT user_id FROM user_roles WHERE role_id = ?")
            .bind(OWNER_ROLE_ID)
            .fetch_all(&state.pool)
            .await?;
    if !users.contains(&input.user_id) {
        users.push(input.user_id);
    }
    let mut channels_before = std::collections::HashMap::new();
    for user in users {
        channels_before.insert(user, visible_channel_ids(state, user).await?);
    }
    let (outcome, mut previous) = ownership::transfer(&state.pool, actor, input.user_id).await?;
    match outcome {
        Transfer::Forbidden => {
            return Err(TrpcError::new(
                "FORBIDDEN",
                "Only the owner can transfer ownership.",
            ));
        }
        Transfer::InvalidTarget => {
            return Err(TrpcError::new("BAD_REQUEST", "Choose an eligible member."));
        }
        Transfer::Done => {}
    }
    if !previous.contains(&input.user_id) {
        previous.push(input.user_id);
    }
    state.activity.log(
        "TRANSFERRED_OWNERSHIP",
        Some(actor),
        json!({ "userId": input.user_id }),
    );
    for user in previous {
        publishers::publish_user(state, user, events::USER_UPDATE).await?;
        if let Some(before) = channels_before.remove(&user) {
            publishers::publish_channel_list_change(state, user, before).await?;
        }
    }
    super::voice::stop_revoked_streams(state).await?;
    Ok(())
}
