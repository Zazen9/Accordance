//! Who may do what: server permissions through roles (`ctx.hasPermission`, `userCan`),
//! channel permissions (`channelUserCan`), DM membership (`assertDmChannel`), and who an
//! event about a channel reaches (`getAffectedUserIdsForChannel`). The route checks and
//! the event audiences use the same precedence: owner role, then the user's own
//! override, then any role grant.

use crate::{
    queries::{self, OWNER_ROLE_ID},
    settings,
    state::AppState,
    trpc::TrpcError,
};
use serde_json::Value;
use sqlx::{Row, SqlitePool};
use std::collections::HashSet;

type Result<T> = std::result::Result<T, sqlx::Error>;

/// `userCan` / `ctx.hasPermission`: owners hold every permission
pub async fn user_can(pool: &SqlitePool, user_id: i64, permission: &str) -> Result<bool> {
    let role_ids = queries::get_user_role_ids(pool, user_id).await?;

    if role_ids.contains(&OWNER_ROLE_ID) {
        return Ok(true);
    }

    if role_ids.is_empty() {
        return Ok(false);
    }

    let sql = format!(
        "SELECT 1 FROM role_permissions WHERE role_id IN ({}) AND permission = ? LIMIT 1",
        vec!["?"; role_ids.len()].join(", ")
    );
    let mut query = sqlx::query(&sql);

    for id in &role_ids {
        query = query.bind(id);
    }

    Ok(query.bind(permission).fetch_optional(pool).await?.is_some())
}

/// `ctx.needsPermission`
pub async fn needs_permission(
    pool: &SqlitePool,
    user_id: i64,
    permission: &str,
) -> std::result::Result<(), TrpcError> {
    if user_can(pool, user_id, permission).await? {
        Ok(())
    } else {
        Err(TrpcError::new("FORBIDDEN", "Insufficient permissions"))
    }
}

pub async fn is_user_dm_participant(
    pool: &SqlitePool,
    channel_id: i64,
    user_id: i64,
) -> Result<bool> {
    Ok(sqlx::query(
        "SELECT channel_id FROM direct_messages
         WHERE channel_id = ? AND (user_one_id = ? OR user_two_id = ?) LIMIT 1",
    )
    .bind(channel_id)
    .bind(user_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await?
    .is_some())
}

/// one permission on one channel for the user's overrides, else their roles OR-ed
async fn resolve(
    pool: &SqlitePool,
    user_id: i64,
    role_ids: &[i64],
    permission: &str,
    channel_id: i64,
) -> Result<bool> {
    let own: Option<i64> = sqlx::query_scalar(
        "SELECT allow FROM channel_user_permissions
         WHERE user_id = ? AND permission = ? AND channel_id = ?",
    )
    .bind(user_id)
    .bind(permission)
    .bind(channel_id)
    .fetch_optional(pool)
    .await?;

    if let Some(allow) = own {
        return Ok(allow != 0);
    }

    if role_ids.is_empty() {
        return Ok(false);
    }

    let sql = format!(
        "SELECT 1 FROM channel_role_permissions
         WHERE role_id IN ({}) AND permission = ? AND channel_id = ? AND allow = 1 LIMIT 1",
        vec!["?"; role_ids.len()].join(", ")
    );
    let mut query = sqlx::query(&sql);

    for id in role_ids {
        query = query.bind(id);
    }

    Ok(query
        .bind(permission)
        .bind(channel_id)
        .fetch_optional(pool)
        .await?
        .is_some())
}

/// `channelUserCan`: DMs by membership; public channels allow everything; private
/// channels need the owner role, or `VIEW_CHANNEL` and then the permission itself.
/// `ignore_view` is for voice moves, where being in the room is the access proof
pub async fn channel_user_can(
    pool: &SqlitePool,
    channel_id: i64,
    user_id: i64,
    permission: &str,
    ignore_view: bool,
) -> Result<bool> {
    let Some(channel) =
        sqlx::query("SELECT private, is_dm_channel FROM channels WHERE id = ? LIMIT 1")
            .bind(channel_id)
            .fetch_optional(pool)
            .await?
    else {
        return Ok(false);
    };

    if channel.get::<i64, _>("is_dm_channel") != 0 {
        return is_user_dm_participant(pool, channel_id, user_id).await;
    }

    if channel.get::<i64, _>("private") == 0 {
        return Ok(true);
    }

    let role_ids = queries::get_user_role_ids(pool, user_id).await?;

    if role_ids.contains(&OWNER_ROLE_ID) {
        return Ok(true);
    }

    let is_view = permission == "VIEW_CHANNEL";

    if !(ignore_view && !is_view)
        && !resolve(pool, user_id, &role_ids, "VIEW_CHANNEL", channel_id).await?
    {
        return Ok(false);
    }

    if is_view {
        return Ok(true);
    }

    resolve(pool, user_id, &role_ids, permission, channel_id).await
}

/// `ctx.needsChannelPermission`
pub async fn needs_channel_permission(
    pool: &SqlitePool,
    channel_id: i64,
    user_id: i64,
    permission: &str,
) -> std::result::Result<(), TrpcError> {
    if channel_user_can(pool, channel_id, user_id, permission, false).await? {
        Ok(())
    } else {
        Err(TrpcError::new(
            "FORBIDDEN",
            "Insufficient channel permissions",
        ))
    }
}

/// `assertDmChannel`: for a DM, DMs must be on and the user a participant. Answers
/// whether the channel is a DM
pub async fn assert_dm_channel(
    state: &AppState,
    channel_id: i64,
    user_id: i64,
) -> std::result::Result<bool, TrpcError> {
    let pool = &state.pool;
    let is_dm: Option<i64> =
        sqlx::query_scalar("SELECT is_dm_channel FROM channels WHERE id = ? LIMIT 1")
            .bind(channel_id)
            .fetch_optional(pool)
            .await?;

    if is_dm.unwrap_or(0) == 0 {
        return Ok(false);
    }

    let settings = settings::get(state).await?;

    if settings
        .get("directMessagesEnabled")
        .and_then(Value::as_bool)
        != Some(true)
    {
        return Err(TrpcError::new(
            "FORBIDDEN",
            "Direct messages are disabled on this server",
        ));
    }

    if !is_user_dm_participant(pool, channel_id, user_id).await? {
        return Err(TrpcError::new(
            "FORBIDDEN",
            "You are not a participant in this DM channel",
        ));
    }

    Ok(true)
}

/// `assertChannelAccess`: DM membership, then `VIEW_CHANNEL`
pub async fn assert_channel_access(
    state: &AppState,
    channel_id: i64,
    user_id: i64,
) -> std::result::Result<(), TrpcError> {
    assert_dm_channel(state, channel_id, user_id).await?;
    needs_channel_permission(&state.pool, channel_id, user_id, "VIEW_CHANNEL").await
}

/// `getAffectedUserIdsForChannel`: everyone the permission reaches on the channel
pub async fn affected_user_ids(
    pool: &SqlitePool,
    channel_id: i64,
    permission: &str,
) -> Result<Vec<i64>> {
    let Some(channel) =
        sqlx::query("SELECT private, is_dm_channel FROM channels WHERE id = ? LIMIT 1")
            .bind(channel_id)
            .fetch_optional(pool)
            .await?
    else {
        return Ok(Vec::new());
    };

    if channel.get::<i64, _>("is_dm_channel") != 0 {
        let row = sqlx::query(
            "SELECT user_one_id, user_two_id FROM direct_messages WHERE channel_id = ?",
        )
        .bind(channel_id)
        .fetch_optional(pool)
        .await?;

        return Ok(row
            .map(|row| vec![row.get("user_one_id"), row.get("user_two_id")])
            .unwrap_or_default());
    }

    if channel.get::<i64, _>("private") == 0 {
        return sqlx::query_scalar("SELECT id FROM users")
            .fetch_all(pool)
            .await;
    }

    let overrides = sqlx::query(
        "SELECT user_id, allow FROM channel_user_permissions WHERE channel_id = ? AND permission = ?",
    )
    .bind(channel_id)
    .bind(permission)
    .fetch_all(pool)
    .await?;
    let denied: HashSet<i64> = overrides
        .iter()
        .filter(|row| row.get::<i64, _>("allow") == 0)
        .map(|row| row.get("user_id"))
        .collect();

    let mut users: Vec<i64> = overrides
        .iter()
        .filter(|row| row.get::<i64, _>("allow") != 0)
        .map(|row| row.get("user_id"))
        .collect();

    let by_role: Vec<i64> = sqlx::query_scalar(
        "SELECT ur.user_id FROM user_roles ur
         JOIN channel_role_permissions crp ON crp.role_id = ur.role_id
         WHERE crp.channel_id = ? AND crp.permission = ? AND crp.allow = 1",
    )
    .bind(channel_id)
    .bind(permission)
    .fetch_all(pool)
    .await?;

    users.extend(by_role.into_iter().filter(|id| !denied.contains(id)));
    if permission != "VIEW_CHANNEL" {
        let viewers: HashSet<i64> = Box::pin(affected_user_ids(pool, channel_id, "VIEW_CHANNEL"))
            .await?
            .into_iter()
            .collect();
        users.retain(|id| viewers.contains(id));
    }
    users.extend(
        sqlx::query_scalar::<_, i64>("SELECT user_id FROM user_roles WHERE role_id = ?")
            .bind(OWNER_ROLE_ID)
            .fetch_all(pool)
            .await?,
    );

    let mut seen = HashSet::new();
    users.retain(|id| seen.insert(*id));
    Ok(users)
}

/// `getAffectedOnlineUserIdsForChannel`
pub async fn affected_online_user_ids(
    state: &AppState,
    channel_id: i64,
    permission: &str,
) -> Result<Vec<i64>> {
    let online = state.presence.online_user_ids();

    if online.is_empty() {
        return Ok(online);
    }

    let channel = sqlx::query("SELECT private, is_dm_channel FROM channels WHERE id = ? LIMIT 1")
        .bind(channel_id)
        .fetch_optional(&state.pool)
        .await?;
    let Some(channel) = channel else {
        return Ok(Vec::new());
    };

    if channel.get::<i64, _>("private") == 0 && channel.get::<i64, _>("is_dm_channel") == 0 {
        return Ok(online);
    }

    let affected: HashSet<i64> = affected_user_ids(&state.pool, channel_id, permission)
        .await?
        .into_iter()
        .collect();

    Ok(online
        .into_iter()
        .filter(|id| affected.contains(id))
        .collect())
}
