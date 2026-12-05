//! Reads ported from the reference server's `db/queries`, one function per query there,
//! returning the same JSON. Named after their originals so they can be compared.

use crate::{schema, settings, state::AppState};
use serde_json::{Map, Value, json};
use sqlx::{Row, SqlitePool};
use std::collections::{BTreeMap, HashMap, HashSet};

pub const DELETED_USER_IDENTITY_AND_NAME: &str = "__deleted_user__";
pub const OWNER_ROLE_ID: i64 = 1;

/// `ChannelPermission`, in declaration order
pub const CHANNEL_PERMISSIONS: &[&str] = &[
    "VIEW_CHANNEL",
    "SEND_MESSAGES",
    "JOIN",
    "SPEAK",
    "SHARE_SCREEN",
    "WEBCAM",
];

type Result<T> = std::result::Result<T, sqlx::Error>;

/// the columns of a signed-in user the server itself needs
#[derive(Debug, Clone)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub password: String,
    pub banned: bool,
    pub token_version: i64,
    pub password_set: bool,
    /// the built-in Accordance account, which nobody may sign in to
    pub system: bool,
}

fn user_from_row(row: &sqlx::sqlite::SqliteRow) -> User {
    User {
        id: row.get("id"),
        name: row.get("name"),
        password: row.get("password"),
        banned: row.get::<i64, _>("banned") != 0,
        token_version: row.get("token_version"),
        password_set: row.get::<i64, _>("password_set") != 0,
        system: row.get::<i64, _>("system") != 0,
    }
}

fn user_columns() -> String {
    format!(
        "id, name, password, banned, token_version, password_set, ({}) AS system",
        crate::db::system_user::IS_SYSTEM
    )
}

pub async fn get_user_by_id(pool: &SqlitePool, id: i64) -> Result<Option<User>> {
    let row = sqlx::query(&format!(
        "SELECT {} FROM users WHERE id = ? LIMIT 1",
        user_columns()
    ))
    .bind(id)
    .fetch_optional(pool)
    .await?;

    Ok(row.as_ref().map(user_from_row))
}

pub async fn get_user_by_identity(pool: &SqlitePool, identity: &str) -> Result<Option<User>> {
    let row = sqlx::query(&format!(
        "SELECT {} FROM users WHERE identity = ? LIMIT 1",
        user_columns()
    ))
    .bind(identity)
    .fetch_optional(pool)
    .await?;

    Ok(row.as_ref().map(user_from_row))
}

/// `getUserByToken`: the token's user while the token is valid, the user exists, is not
/// banned, and the token carries the user's current `tokenVersion`
pub async fn get_user_by_token(state: &AppState, token: &str) -> Result<Option<User>> {
    let Some(claims) = crate::auth::verify_token(&state.secret, token) else {
        return Ok(None);
    };
    get_user_by_claims(state, claims).await
}

pub async fn get_user_by_claims(
    state: &AppState,
    claims: crate::auth::Claims,
) -> Result<Option<User>> {
    let Some(user) = get_user_by_id(&state.pool, claims.user_id).await? else {
        return Ok(None);
    };

    if user.system || user.banned || claims.token_version != user.token_version {
        return Ok(None);
    }

    Ok(Some(user))
}

pub async fn get_user_role_ids(pool: &SqlitePool, user_id: i64) -> Result<Vec<i64>> {
    sqlx::query_scalar("SELECT role_id FROM user_roles WHERE user_id = ?")
        .bind(user_id)
        .fetch_all(pool)
        .await
}

/// `getDirectMessageChannelIdsForUser`
pub async fn get_dm_channel_ids_for_user(pool: &SqlitePool, user_id: i64) -> Result<Vec<i64>> {
    sqlx::query_scalar(
        "SELECT channel_id FROM direct_messages WHERE user_one_id = ? OR user_two_id = ?",
    )
    .bind(user_id)
    .bind(user_id)
    .fetch_all(pool)
    .await
}

fn placeholders(count: usize) -> String {
    vec!["?"; count].join(", ")
}

/// `getChannelsForUser`: public channels, the user's DMs, and private channels where the
/// user's own `VIEW_CHANNEL` override, else any of their roles', allows it. The owner
/// sees every channel but other people's DMs.
pub async fn get_channels_for_user(pool: &SqlitePool, user_id: i64) -> Result<Vec<Value>> {
    Ok(sqlx::query(&format!(
        "SELECT c.* FROM channels c WHERE {CHANNEL_VISIBLE}"
    ))
    .bind(user_id)
    .fetch_all(pool)
    .await?
    .iter()
    .map(|row| Value::Object(schema::row("channels", row)))
    .collect())
}

/// Correlated channel visibility used for bulk reads and transactional admin checks.
/// The channel row is aliased as c and ?1 is the viewer.
const CHANNEL_VISIBLE: &str = "CASE WHEN c.is_dm_channel <> 0 THEN EXISTS (
    SELECT 1 FROM settings WHERE direct_messages_enabled = 1
) AND EXISTS (
    SELECT 1 FROM direct_messages dm WHERE dm.channel_id = c.id
    AND ?1 IN (dm.user_one_id, dm.user_two_id)
) ELSE c.private = 0 OR EXISTS (
    SELECT 1 FROM user_roles ur WHERE ur.user_id = ?1 AND ur.role_id = 1
) OR COALESCE((
    SELECT cup.allow FROM channel_user_permissions cup
    WHERE cup.channel_id = c.id AND cup.user_id = ?1 AND cup.permission = 'VIEW_CHANNEL'
), EXISTS (
    SELECT 1 FROM user_roles ur JOIN channel_role_permissions crp ON crp.role_id = ur.role_id
    WHERE ur.user_id = ?1 AND crp.channel_id = c.id AND crp.permission = 'VIEW_CHANNEL'
    AND crp.allow = 1
)) END";

pub async fn can_view_channel<'e>(
    executor: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    user_id: i64,
    channel_id: i64,
) -> Result<bool> {
    sqlx::query_scalar(&format!(
        "SELECT EXISTS (SELECT 1 FROM channels c WHERE c.id = ?2 AND ({CHANNEL_VISIBLE}))"
    ))
    .bind(user_id)
    .bind(channel_id)
    .fetch_one(executor)
    .await
}

/// Viewers at the point a channel is deleted, before foreign-key cascades remove access data.
pub async fn channel_viewer_ids(
    tx: &mut sqlx::SqliteTransaction<'_>,
    channel_id: i64,
) -> Result<Vec<i64>> {
    let visibility = CHANNEL_VISIBLE.replace("?1", "viewer.id");
    sqlx::query_scalar(&format!(
        "SELECT viewer.id FROM users viewer CROSS JOIN channels c WHERE c.id = ? AND ({visibility})"
    ))
    .bind(channel_id)
    .fetch_all(&mut **tx)
    .await
}

/// `getAllChannelUserPermissions`: every channel's resolved channel permissions for the
/// user (user override, else roles OR-ed, else false; all true in the user's DMs)
pub async fn get_all_channel_user_permissions(pool: &SqlitePool, user_id: i64) -> Result<Value> {
    let role_ids = get_user_role_ids(pool, user_id).await?;
    let dm_ids: HashSet<i64> = get_dm_channel_ids_for_user(pool, user_id)
        .await?
        .into_iter()
        .collect();
    let channels = sqlx::query(&format!(
        "SELECT c.id, c.is_dm_channel FROM channels c WHERE {CHANNEL_VISIBLE}"
    ))
    .bind(user_id)
    .fetch_all(pool)
    .await?;

    let mut user_map: HashMap<(i64, String), bool> = HashMap::new();

    for row in sqlx::query(
        "SELECT channel_id, permission, allow FROM channel_user_permissions WHERE user_id = ?",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?
    {
        user_map.insert(
            (row.get("channel_id"), row.get("permission")),
            row.get::<i64, _>("allow") != 0,
        );
    }

    let mut role_map: HashMap<(i64, String), bool> = HashMap::new();

    if !role_ids.is_empty() {
        let sql = format!(
            "SELECT channel_id, permission, allow FROM channel_role_permissions WHERE role_id IN ({})",
            placeholders(role_ids.len())
        );
        let mut query = sqlx::query(&sql);

        for id in &role_ids {
            query = query.bind(id);
        }

        for row in query.fetch_all(pool).await? {
            let entry = role_map
                .entry((row.get("channel_id"), row.get("permission")))
                .or_insert(false);
            *entry = *entry || row.get::<i64, _>("allow") != 0;
        }
    }

    let mut result = Map::new();

    for row in channels {
        let id: i64 = row.get("id");
        let dm_member = row.get::<i64, _>("is_dm_channel") != 0 && dm_ids.contains(&id);
        let mut permissions = Map::new();

        for permission in CHANNEL_PERMISSIONS {
            let key = (id, (*permission).to_owned());
            let allowed = dm_member
                || user_map
                    .get(&key)
                    .or_else(|| role_map.get(&key))
                    .copied()
                    .unwrap_or(false);

            permissions.insert((*permission).to_owned(), Value::Bool(allowed));
        }

        result.insert(
            id.to_string(),
            json!({ "channelId": id, "permissions": permissions }),
        );
    }

    Ok(Value::Object(result))
}

/// `getChannelsReadStatesForUser`: unread top-level messages from others per channel that
/// has any message, leaving out DMs the user is not part of
pub async fn get_channels_read_states_for_user(pool: &SqlitePool, user_id: i64) -> Result<Value> {
    let sql = format!(
        "SELECT c.id AS channel_id, COUNT(m.id) AS unread_count
         FROM channels c
         LEFT JOIN channel_read_states rs ON rs.channel_id = c.id AND rs.user_id = ?1
         LEFT JOIN messages m ON m.channel_id = c.id
             AND (m.user_id IS NULL OR m.user_id <> ?1)
             AND m.parent_message_id IS NULL
             AND (rs.last_read_message_id IS NULL OR m.id > rs.last_read_message_id)
         WHERE EXISTS (SELECT 1 FROM messages mm WHERE mm.channel_id = c.id)
           AND ({CHANNEL_VISIBLE})
         GROUP BY c.id"
    );
    let query = sqlx::query(&sql).bind(user_id);

    let mut map = Map::new();

    for row in query.fetch_all(pool).await? {
        map.insert(
            row.get::<i64, _>("channel_id").to_string(),
            Value::from(row.get::<i64, _>("unread_count")),
        );
    }

    Ok(Value::Object(map))
}

/// `getPublicUsers(true)`: everyone, with avatar, banner, role ids and (for status) the
/// identity under `_identity`
pub async fn get_public_users(
    state: &AppState,
    settings: &Map<String, Value>,
) -> Result<Vec<Map<String, Value>>> {
    let sql = format!(
        "SELECT users.id, users.name, users.profile_color, users.bio, users.banned,
                users.avatar_id, users.banner_id, users.created_at, users.identity,
                ({}) AS is_system, {}, {}
         FROM users
         LEFT JOIN files a ON a.id = users.avatar_id
         LEFT JOIN files b ON b.id = users.banner_id",
        crate::db::system_user::IS_SYSTEM,
        schema::select_list("files", "a", "avatar_"),
        schema::select_list("files", "b", "banner_")
    );
    let rows = sqlx::query(&sql).fetch_all(&state.pool).await?;

    let roles_by_user = get_roles_by_user(&state.pool).await?;

    Ok(rows
        .iter()
        .map(|row| {
            let id: i64 = row.get("id");
            let mut user = Map::new();

            user.insert("id".into(), Value::from(id));
            user.insert("name".into(), Value::from(row.get::<String, _>("name")));
            user.insert(
                "profileColor".into(),
                Value::from(row.get::<String, _>("profile_color")),
            );
            user.insert(
                "bio".into(),
                row.get::<Option<String>, _>("bio")
                    .map_or(Value::Null, Value::from),
            );
            user.insert(
                "banned".into(),
                Value::Bool(row.get::<i64, _>("banned") != 0),
            );
            user.insert(
                "avatarId".into(),
                row.get::<Option<i64>, _>("avatar_id")
                    .map_or(Value::Null, Value::from),
            );
            user.insert(
                "bannerId".into(),
                row.get::<Option<i64>, _>("banner_id")
                    .map_or(Value::Null, Value::from),
            );
            user.insert(
                "avatar".into(),
                settings::sign_asset(state, settings, schema::joined("files", row, "avatar_")),
            );
            user.insert(
                "banner".into(),
                settings::sign_asset(state, settings, schema::joined("files", row, "banner_")),
            );
            user.insert(
                "createdAt".into(),
                Value::from(row.get::<i64, _>("created_at")),
            );
            user.insert(
                "_identity".into(),
                Value::from(row.get::<String, _>("identity")),
            );
            user.insert(
                "roleIds".into(),
                json!(roles_by_user.get(&id).cloned().unwrap_or_default()),
            );
            if row.get::<i64, _>("is_system") != 0 {
                user.insert("isSystem".into(), Value::Bool(true));
            }
            user
        })
        .collect())
}

async fn get_roles_by_user(pool: &SqlitePool) -> Result<HashMap<i64, Vec<i64>>> {
    let mut roles_by_user: HashMap<i64, Vec<i64>> = HashMap::new();

    for row in sqlx::query("SELECT user_id, role_id FROM user_roles")
        .fetch_all(pool)
        .await?
    {
        roles_by_user
            .entry(row.get("user_id"))
            .or_default()
            .push(row.get("role_id"));
    }
    Ok(roles_by_user)
}

/// `getUsers`: the administration list, with a projection that excludes credentials.
pub async fn get_users(state: &AppState) -> Result<Vec<Value>> {
    let settings = settings::get(state).await?;
    let sql = admin_users_sql("");
    let rows = sqlx::query(&sql).fetch_all(&state.pool).await?;
    let roles_by_user = get_roles_by_user(&state.pool).await?;
    let session_counts = state.presence.session_counts();

    Ok(rows
        .iter()
        .map(|row| {
            let id: i64 = row.get("id");
            let roles = roles_by_user
                .get(&id)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let mut user = admin_user(state, &settings, row, roles);
            user["sessionCount"] = json!(session_counts.get(&id).copied().unwrap_or_default());
            user
        })
        .collect())
}

fn admin_users_sql(extra_fields: &str) -> String {
    format!(
        "SELECT u.id, u.name, u.profile_color, u.bio, u.avatar_id, u.banner_id,
                u.created_at, u.updated_at, u.last_login_at, u.banned, u.ban_reason,
                u.banned_at, u.password_set, {extra_fields}{}, {}
         FROM users u
         LEFT JOIN files a ON a.id = u.avatar_id
         LEFT JOIN files b ON b.id = u.banner_id",
        schema::select_list("files", "a", "avatar_"),
        schema::select_list("files", "b", "banner_")
    )
}

fn admin_user(
    state: &AppState,
    settings: &Map<String, Value>,
    row: &sqlx::sqlite::SqliteRow,
    role_ids: &[i64],
) -> Value {
    json!({
        "id": row.get::<i64, _>("id"),
        "name": row.get::<String, _>("name"),
        "profileColor": row.get::<String, _>("profile_color"),
        "bio": row.get::<Option<String>, _>("bio"),
        "avatarId": row.get::<Option<i64>, _>("avatar_id"),
        "bannerId": row.get::<Option<i64>, _>("banner_id"),
        "avatar": settings::sign_asset(state, settings, schema::joined("files", row, "avatar_")),
        "banner": settings::sign_asset(state, settings, schema::joined("files", row, "banner_")),
        "createdAt": row.get::<i64, _>("created_at"),
        "updatedAt": row.get::<Option<i64>, _>("updated_at"),
        "lastLoginAt": row.get::<Option<i64>, _>("last_login_at"),
        "banned": row.get::<bool, _>("banned"),
        "banReason": row.get::<Option<String>, _>("ban_reason"),
        "bannedAt": row.get::<Option<i64>, _>("banned_at"),
        "passwordSet": row.get::<bool, _>("password_set"),
        "roleIds": role_ids,
    })
}

/// Administrative user details, with a separate permission for sensitive fields.
pub async fn get_user_info(
    state: &AppState,
    viewer: i64,
    user_id: f64,
    can_see_sensitive_data: bool,
) -> Result<Option<Value>> {
    let pool = &state.pool;
    let identity = if can_see_sensitive_data {
        "u.identity"
    } else {
        "NULL AS identity"
    };
    let sql = admin_users_sql(&format!(
        "{identity}, COALESCE(u.oidc_sub <> '', 0) AS is_oidc_user, "
    ));
    let Some(row) = sqlx::query(&format!("{sql} WHERE u.id = ?"))
        .bind(user_id)
        .fetch_optional(pool)
        .await?
    else {
        return Ok(None);
    };
    let user_id: i64 = row.get("id");
    let settings = settings::get(state).await?;
    let role_ids = sqlx::query_scalar::<_, i64>("SELECT role_id FROM user_roles WHERE user_id = ?")
        .bind(user_id)
        .fetch_all(pool)
        .await?;
    let mut user = admin_user(state, &settings, &row, &role_ids);
    user["identity"] = json!(row.get::<Option<String>, _>("identity"));
    user["isOidcUser"] = json!(row.get::<bool, _>("is_oidc_user"));

    let logins = sqlx::query(
        "SELECT id, user_id, user_agent, os, device, hostname, city, region, country,
                org, postal, timezone, created_at, updated_at,
                CASE WHEN ? THEN ip END AS ip, CASE WHEN ? THEN loc END AS loc
         FROM logins WHERE user_id = ? ORDER BY created_at DESC LIMIT 6",
    )
    .bind(can_see_sensitive_data)
    .bind(can_see_sensitive_data)
    .bind(user_id)
    .fetch_all(pool)
    .await?
    .iter()
    .map(|row| schema::row("logins", row))
    .collect::<Vec<_>>();
    let mut shared_users = if can_see_sensitive_data {
        sqlx::query(
            "SELECT DISTINCT user_id AS id FROM logins
             WHERE ip IN (SELECT DISTINCT ip FROM logins WHERE user_id = ?) AND user_id <> ?
             LIMIT 6",
        )
        .bind(user_id)
        .bind(user_id)
        .fetch_all(pool)
        .await?
        .iter()
        .map(|row| json!({"id": row.get::<i64, _>("id")}))
        .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let has_more = shared_users.len() > 5;
    shared_users.truncate(5);

    let used_storage: i64 =
        sqlx::query_scalar("SELECT COALESCE(SUM(size), 0) FROM files WHERE user_id = ?")
            .bind(user_id)
            .fetch_one(pool)
            .await?;
    let files = sqlx::query(&format!(
        "SELECT f.* FROM files f WHERE f.user_id = ?2 AND EXISTS (
             SELECT 1 FROM message_files mf
             JOIN messages m ON m.id = mf.message_id
             JOIN channels c ON c.id = m.channel_id
             WHERE mf.file_id = f.id AND ({CHANNEL_VISIBLE})
         )
         ORDER BY f.created_at DESC LIMIT 100",
    ))
    .bind(viewer)
    .bind(user_id)
    .fetch_all(pool)
    .await?
    .iter()
    .map(|row| Value::Object(schema::row("files", row)))
    .collect::<Vec<_>>();
    let messages = sqlx::query(&format!(
        "SELECT m.* FROM messages m JOIN channels c ON c.id = m.channel_id
         WHERE m.user_id = ?2 AND c.is_dm_channel = 0 AND ({CHANNEL_VISIBLE})
         ORDER BY m.created_at DESC LIMIT 100",
    ))
    .bind(viewer)
    .bind(user_id)
    .fetch_all(pool)
    .await?
    .iter()
    .map(|row| schema::row("messages", row))
    .collect::<Vec<_>>();
    let fallback = settings
        .get("storageSpaceQuotaByUser")
        .and_then(Value::as_i64)
        .unwrap_or_default();
    let quota = user_storage_quota(pool, user_id, fallback).await?;

    Ok(Some(json!({
        "user": user,
        "logins": logins,
        "sharedIp": {"users": shared_users, "hasMore": has_more},
        "files": files,
        "messages": messages,
        "storage": {"userId": user_id, "fileCount": files.len(), "usedStorage": used_storage, "quota": quota}
    })))
}

pub async fn user_storage_quota(
    executor: impl sqlx::SqliteExecutor<'_>,
    user_id: i64,
    fallback: i64,
) -> Result<i64> {
    let overrides: Vec<i64> = sqlx::query_scalar(
        "SELECT r.storage_space_quota FROM user_roles ur JOIN roles r ON ur.role_id = r.id
         WHERE ur.user_id = ? AND r.storage_quota_override_enabled = 1",
    )
    .bind(user_id)
    .fetch_all(executor)
    .await?;
    Ok(if overrides.contains(&0) {
        0
    } else {
        overrides.into_iter().max().unwrap_or(fallback)
    })
}

/// `getRoles`: every role with its permissions as a list
pub async fn get_roles(pool: &SqlitePool) -> Result<Vec<Value>> {
    let rows = sqlx::query(
        "SELECT r.*, group_concat(rp.permission, ',') AS permissions
         FROM roles r LEFT JOIN role_permissions rp ON r.id = rp.role_id
         GROUP BY r.id",
    )
    .fetch_all(pool)
    .await?;

    Ok(rows
        .iter()
        .map(|row| {
            let mut role = schema::row("roles", row);
            let permissions: Vec<String> = row
                .get::<Option<String>, _>("permissions")
                .map(|list| list.split(',').map(str::to_owned).collect())
                .unwrap_or_default();

            role.insert("permissions".into(), json!(permissions));
            Value::Object(role)
        })
        .collect())
}

/// `getEmojis`: each emoji with its file and a short form of its creator
pub async fn get_emojis(state: &AppState, settings: &Map<String, Value>) -> Result<Vec<Value>> {
    let sql = format!(
        "SELECT e.*, {}, u.id AS user_id_, u.name AS user_name, u.profile_color AS user_profile_color,
                u.bio AS user_bio, u.created_at AS user_created_at, u.banned AS user_banned,
                u.avatar_id AS user_avatar_id, u.banner_id AS user_banner_id
         FROM emojis e
         JOIN files f ON e.file_id = f.id
         JOIN users u ON e.user_id = u.id",
        schema::select_list("files", "f", "file_")
    );
    let rows = sqlx::query(&sql).fetch_all(&state.pool).await?;

    Ok(rows
        .iter()
        .map(|row| {
            let mut emoji = schema::row("emojis", row);

            emoji.insert(
                "file".into(),
                settings::sign_asset(
                    state,
                    settings,
                    Value::Object(schema::row_prefixed("files", row, "file_")),
                ),
            );
            emoji.insert(
                "user".into(),
                json!({
                    "id": row.get::<i64, _>("user_id_"),
                    "name": row.get::<String, _>("user_name"),
                    "profileColor": row.get::<String, _>("user_profile_color"),
                    "bio": row.get::<Option<String>, _>("user_bio"),
                    "createdAt": row.get::<i64, _>("user_created_at"),
                    "banned": row.get::<i64, _>("user_banned") != 0,
                    "avatarId": row.get::<Option<i64>, _>("user_avatar_id"),
                    "bannerId": row.get::<Option<i64>, _>("user_banner_id"),
                    "avatar": null,
                    "banner": null,
                }),
            );
            Value::Object(emoji)
        })
        .collect())
}

/// `getFollowedThreadsForUser`: unread replies (capped at 100) and mention flag per
/// followed thread in the given channels
pub async fn get_followed_threads_for_user(
    pool: &SqlitePool,
    user_id: i64,
    channel_ids: &[i64],
) -> Result<Value> {
    if channel_ids.is_empty() {
        return Ok(json!({}));
    }

    let sql = format!(
        "SELECT thread_followers.parent_message_id,
                (SELECT count(*) FROM (
                    SELECT 1 FROM messages AS unread_replies
                    WHERE unread_replies.parent_message_id = thread_followers.parent_message_id
                      AND unread_replies.id > coalesce(thread_followers.last_read_message_id, 0)
                      AND (unread_replies.user_id IS NULL
                           OR unread_replies.user_id <> thread_followers.user_id)
                    LIMIT 100)) AS unread_count,
                thread_followers.has_unread_mention
         FROM thread_followers
         JOIN messages ON messages.id = thread_followers.parent_message_id
             AND messages.channel_id IN ({})
         WHERE thread_followers.user_id = ?",
        placeholders(channel_ids.len())
    );
    let mut query = sqlx::query(&sql);

    for id in channel_ids {
        query = query.bind(id);
    }

    let mut map = Map::new();

    for row in query.bind(user_id).fetch_all(pool).await? {
        map.insert(
            row.get::<i64, _>("parent_message_id").to_string(),
            json!({
                "unreadCount": row.get::<i64, _>("unread_count"),
                "hasUnreadMention": row.get::<i64, _>("has_unread_mention") != 0,
            }),
        );
    }

    Ok(Value::Object(map))
}

/// `getDirectMessageConversations`: the user's DMs, most recent first
pub async fn get_direct_message_conversations(
    pool: &SqlitePool,
    user_id: i64,
) -> Result<Vec<Value>> {
    let sql = format!(
        "SELECT dm.* FROM direct_messages dm
         WHERE (dm.user_one_id = ? OR dm.user_two_id = ?)
           AND NOT EXISTS (
               SELECT 1 FROM users
               WHERE users.id = CASE WHEN dm.user_one_id = ? THEN dm.user_two_id ELSE dm.user_one_id END
                 AND ({})
           )",
        crate::db::system_user::IS_SYSTEM
    );
    let rows = sqlx::query(&sql)
        .bind(user_id)
        .bind(user_id)
        .bind(user_id)
        .fetch_all(pool)
        .await?;

    if rows.is_empty() {
        return Ok(Vec::new());
    }

    let channel_ids: Vec<i64> = rows.iter().map(|row| row.get("channel_id")).collect();
    let sql = format!(
        "SELECT channel_id, max(created_at) AS last FROM messages
         WHERE channel_id IN ({}) GROUP BY channel_id",
        placeholders(channel_ids.len())
    );
    let mut query = sqlx::query(&sql);

    for id in &channel_ids {
        query = query.bind(id);
    }

    let last: HashMap<i64, i64> = query
        .fetch_all(pool)
        .await?
        .iter()
        .map(|row| {
            (
                row.get("channel_id"),
                row.get::<Option<i64>, _>("last").unwrap_or(0),
            )
        })
        .collect();

    let mut conversations: Vec<(i64, Value)> = rows
        .iter()
        .map(|row| {
            let channel_id: i64 = row.get("channel_id");
            let one: i64 = row.get("user_one_id");
            let two: i64 = row.get("user_two_id");
            let (other, closed) = if one == user_id {
                (two, "user_one_closed_at")
            } else {
                (one, "user_two_closed_at")
            };
            let last_message_at = last
                .get(&channel_id)
                .copied()
                .unwrap_or_else(|| row.get("created_at"));

            (
                last_message_at,
                json!({
                    "channelId": channel_id,
                    "userId": other,
                    "lastMessageAt": last_message_at,
                    "closedAt": row.get::<Option<i64>, _>(closed),
                }),
            )
        })
        .collect();

    // stable, like Array.prototype.sort
    conversations.sort_by_key(|(last, _)| std::cmp::Reverse(*last));
    Ok(conversations.into_iter().map(|(_, value)| value).collect())
}

/// `hasUserJoinedBefore`
pub async fn has_user_joined_before(pool: &SqlitePool, user_id: i64) -> Result<bool> {
    Ok(
        sqlx::query("SELECT id FROM logins WHERE user_id = ? LIMIT 1")
            .bind(user_id)
            .fetch_optional(pool)
            .await?
            .is_some(),
    )
}

/// `getCapabilityAccessRules` without plugins loaded: the stored restricted rules
pub async fn get_capability_access_rules(pool: &SqlitePool) -> Result<Vec<Value>> {
    let modes = sqlx::query("SELECT plugin_id, type, name, mode FROM plugin_capabilities")
        .fetch_all(pool)
        .await?;
    let grants = sqlx::query("SELECT plugin_id, type, name, role_id FROM plugin_capability_roles")
        .fetch_all(pool)
        .await?;

    let mut by_capability: BTreeMap<(String, String, String), Vec<i64>> = BTreeMap::new();

    for grant in &grants {
        by_capability
            .entry((grant.get("plugin_id"), grant.get("type"), grant.get("name")))
            .or_default()
            .push(grant.get("role_id"));
    }

    Ok(modes
        .iter()
        .filter(|row| row.get::<String, _>("mode") == "restricted")
        .map(|row| {
            let key: (String, String, String) =
                (row.get("plugin_id"), row.get("type"), row.get("name"));
            let role_ids = by_capability.get(&key).cloned().unwrap_or_default();

            json!({ "pluginId": key.0, "type": key.1, "name": key.2, "roleIds": role_ids })
        })
        .collect())
}

#[cfg(test)]
mod visibility_tests {
    #[tokio::test]
    async fn hidden_channels_and_nonparticipant_dms_are_absent_from_bulk_reads() {
        let state = crate::state::test_state().await;
        let pool = &state.pool;
        sqlx::raw_sql(
            "UPDATE settings SET direct_messages_enabled = 1;
             INSERT INTO users (id, identity, name, password, created_at, last_login_at)
             VALUES (10, 'viewer', 'Viewer', 'unused', 0, 0),
                    (11, 'sender', 'Sender', 'unused', 0, 0),
                    (12, 'recipient', 'Recipient', 'unused', 0, 0);
             INSERT INTO channels (id, type, name, private, position, created_at, is_dm_channel)
             VALUES (90, 'TEXT', 'Private', 1, 0, 0, 0),
                    (91, 'TEXT', 'DM', 0, 0, 0, 1);
             INSERT INTO direct_messages (channel_id, user_one_id, user_two_id, created_at)
             VALUES (91, 11, 12, 0);
             INSERT INTO messages (id, channel_id, content, user_id, created_at)
             VALUES (90, 90, 'private', 11, 0), (91, 91, 'dm', 11, 0);
             INSERT INTO files (id, name, original_name, md5, user_id, size, mime_type, extension, created_at)
             VALUES (90, 'private.txt', 'private.txt', 'private', 11, 1, 'text/plain', 'txt', 0),
                    (91, 'dm.txt', 'dm.txt', 'dm', 11, 1, 'text/plain', 'txt', 0);
             INSERT INTO message_files (message_id, file_id, created_at) VALUES (90, 90, 0), (91, 91, 0);",
        )
        .execute(pool)
        .await
        .unwrap();
        let permissions = super::get_all_channel_user_permissions(pool, 10)
            .await
            .unwrap();
        let read_states = super::get_channels_read_states_for_user(pool, 10)
            .await
            .unwrap();
        assert!(permissions.get("90").is_none() && permissions.get("91").is_none());
        assert!(read_states.get("90").is_none() && read_states.get("91").is_none());
        assert!(super::can_view_channel(pool, 11, 91).await.unwrap());
        let info = super::get_user_info(&state, 10, 11.0, false)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(info["messages"], serde_json::json!([]));
        assert_eq!(info["files"], serde_json::json!([]));
        sqlx::query(
            "INSERT INTO channel_user_permissions (channel_id, user_id, permission, allow, created_at)
             VALUES (90, 10, 'VIEW_CHANNEL', 1, 0)",
        )
        .execute(pool)
        .await
        .unwrap();
        let permissions = super::get_all_channel_user_permissions(pool, 10)
            .await
            .unwrap();
        let read_states = super::get_channels_read_states_for_user(pool, 10)
            .await
            .unwrap();
        assert_eq!(permissions["90"]["permissions"]["VIEW_CHANNEL"], true);
        assert_eq!(read_states["90"], 1);
        let info = super::get_user_info(&state, 10, 11.0, false)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(info["messages"].as_array().unwrap().len(), 1);
        assert_eq!(info["files"].as_array().unwrap().len(), 1);
        assert_eq!(info["files"][0]["id"], 90);
    }
}
