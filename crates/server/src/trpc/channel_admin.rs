//! Channel and category management using the reference permission and event rules.

use super::{
    Session, TrpcError,
    error::invariant,
    validation::{positive_id, size_error, string_length},
};
use crate::{activity_log::details, db::now_millis, permissions, schema, state::events};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};
use sqlx::Row;

type Result<T> = std::result::Result<T, TrpcError>;

const MANAGE_CATEGORIES: &str = "MANAGE_CATEGORIES";
const MANAGE_CHANNELS: &str = "MANAGE_CHANNELS";

async fn authorize(session: &Session, permission: &str) -> Result<()> {
    permissions::needs_permission(&session.state().pool, session.user.id, permission).await
}

#[derive(Deserialize)]
pub struct AddCategory {
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryId {
    category_id: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCategory {
    category_id: i64,
    name: String,
}

pub async fn add_category(session: &Session, input: AddCategory) -> Result<Value> {
    string_length("name", &input.name, 1, 32)?;
    authorize(session, MANAGE_CATEGORIES).await?;
    let state = session.state();
    let row = sqlx::query(
        "INSERT INTO categories (name, position, created_at)
         SELECT ?, COALESCE(MAX(position), 0) + 1, ? FROM categories RETURNING *",
    )
    .bind(input.name)
    .bind(now_millis())
    .fetch_one(&state.pool)
    .await?;
    state.pubsub.publish(
        events::CATEGORY_CREATE,
        Value::Object(schema::row("categories", &row)),
    );
    state.activity.log(
        "CREATED_CATEGORY",
        Some(session.user.id),
        json!({ "categoryName": row.get::<String, _>("name"), "categoryId": row.get::<i64, _>("id") }),
    );
    Ok(Value::from(row.get::<i64, _>("id")))
}

pub async fn get_category(session: &Session, input: CategoryId) -> Result<Value> {
    positive_id("categoryId", input.category_id)?;
    authorize(session, MANAGE_CATEGORIES).await?;
    let row = sqlx::query("SELECT * FROM categories WHERE id = ?")
        .bind(input.category_id)
        .fetch_optional(&session.state().pool)
        .await?
        .ok_or_else(|| TrpcError::new("NOT_FOUND", "Category not found"))?;
    Ok(Value::Object(schema::row("categories", &row)))
}

pub async fn update_category(session: &Session, input: UpdateCategory) -> Result<()> {
    positive_id("categoryId", input.category_id)?;
    string_length("name", &input.name, 1, 32)?;
    authorize(session, MANAGE_CATEGORIES).await?;
    let state = session.state();
    let row =
        sqlx::query("UPDATE categories SET name = ?, updated_at = ? WHERE id = ? RETURNING *")
            .bind(input.name)
            .bind(now_millis())
            .bind(input.category_id)
            .fetch_optional(&state.pool)
            .await?
            .ok_or_else(|| TrpcError::new("NOT_FOUND", "Category not found."))?;
    state.pubsub.publish(
        events::CATEGORY_UPDATE,
        Value::Object(schema::row("categories", &row)),
    );
    state.activity.log(
        "UPDATED_CATEGORY",
        Some(session.user.id),
        json!({ "categoryId": input.category_id, "values": { "name": row.get::<String, _>("name") } }),
    );
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "UPPERCASE")]
enum ChannelType {
    Text,
    Voice,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddChannel {
    #[serde(rename = "type")]
    kind: ChannelType,
    name: String,
    category_id: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelId {
    channel_id: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateChannel {
    channel_id: i64,
    name: Option<String>,
    #[serde(default, deserialize_with = "nullable_topic")]
    topic: Option<Option<String>>,
    private: Option<bool>,
}

fn nullable_topic<'de, D: Deserializer<'de>>(
    value: D,
) -> std::result::Result<Option<Option<String>>, D::Error> {
    Option::deserialize(value).map(Some)
}

pub async fn add_channel(session: &Session, input: AddChannel) -> Result<Value> {
    string_length("name", &input.name, 1, 27)?;
    authorize(session, MANAGE_CHANNELS).await?;
    let state = session.state();
    let kind = match input.kind {
        ChannelType::Text => "TEXT",
        ChannelType::Voice => "VOICE",
    };
    let row = sqlx::query(
        "INSERT INTO channels (type, name, category_id, position, created_at)
         SELECT ?, ?, c.id,
            COALESCE((SELECT MAX(position) + 1 FROM channels WHERE category_id = c.id), 0), ?
         FROM categories c WHERE c.id = ? RETURNING *",
    )
    .bind(kind)
    .bind(input.name)
    .bind(now_millis())
    .bind(input.category_id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| TrpcError::new("NOT_FOUND", "Category not found"))?;
    let id = row.get::<i64, _>("id");

    // a voice channel gets its room before anyone hears of it; without one it goes again
    if kind == "VOICE"
        && let Err(error) = state.voice.create_runtime(id).await
    {
        sqlx::query("DELETE FROM channels WHERE id = ?")
            .bind(id)
            .execute(&state.pool)
            .await?;
        return Err(TrpcError::internal(error));
    }

    let audience = permissions::affected_online_user_ids(state, id, "VIEW_CHANNEL").await?;
    state.pubsub.publish_for(
        audience,
        events::CHANNEL_CREATE,
        Value::Object(schema::row("channels", &row)),
    );
    state.activity.log(
        "CREATED_CHANNEL",
        Some(session.user.id),
        json!({ "channelId": id, "channelName": row.get::<String, _>("name"), "type": kind }),
    );
    Ok(Value::from(id))
}

pub async fn get_channel(session: &Session, input: ChannelId) -> Result<Value> {
    positive_id("channelId", input.channel_id)?;
    authorize(session, MANAGE_CHANNELS).await?;
    let row = sqlx::query("SELECT * FROM channels WHERE id = ?")
        .bind(input.channel_id)
        .fetch_optional(&session.state().pool)
        .await?
        .ok_or_else(|| TrpcError::new("NOT_FOUND", "Channel not found"))?;
    invariant(
        crate::queries::can_view_channel(&session.state().pool, session.user.id, input.channel_id)
            .await?,
        "FORBIDDEN",
        "Channel access required.",
    )?;
    Ok(Value::Object(schema::row("channels", &row)))
}

pub async fn update_channel(session: &Session, input: UpdateChannel) -> Result<()> {
    positive_id("channelId", input.channel_id)?;
    if let Some(name) = &input.name {
        string_length("name", name, 2, 27)?;
    }
    if let Some(Some(topic)) = &input.topic {
        string_length("topic", topic, 0, 128)?;
    }
    authorize(session, MANAGE_CHANNELS).await?;
    let state = session.state();
    let mut tx = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    let old = sqlx::query("SELECT private, is_dm_channel FROM channels WHERE id = ?")
        .bind(input.channel_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| TrpcError::new("NOT_FOUND", "Channel not found"))?;
    invariant(
        !old.get::<bool, _>("is_dm_channel"),
        "FORBIDDEN",
        "Cannot update DM channels",
    )?;
    invariant(
        input.name.is_some() || input.topic.is_some() || input.private.is_some(),
        "BAD_REQUEST",
        "Nothing to update.",
    )?;
    invariant(
        crate::queries::can_view_channel(&mut *tx, session.user.id, input.channel_id).await?,
        "FORBIDDEN",
        "Channel access required.",
    )?;
    // `zUpdateChannel.parse(input)`: only the fields that were sent
    let logged = details([
        ("name", input.name.clone().map(Value::from)),
        (
            "topic",
            input
                .topic
                .clone()
                .map(|topic| topic.map_or(Value::Null, Value::from)),
        ),
        ("private", input.private.map(Value::from)),
    ]);
    let row = sqlx::query(
        "UPDATE channels SET name = COALESCE(?, name),
            topic = CASE WHEN ? THEN ? ELSE topic END, private = COALESCE(?, private)
         WHERE id = ? RETURNING *",
    )
    .bind(input.name)
    .bind(input.topic.is_some())
    .bind(input.topic.flatten())
    .bind(input.private)
    .bind(input.channel_id)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;

    let private = row.get::<bool, _>("private");
    let audience =
        permissions::affected_online_user_ids(state, input.channel_id, "VIEW_CHANNEL").await?;
    let channel = Value::Object(schema::row("channels", &row));
    state
        .pubsub
        .publish_for(audience.clone(), events::CHANNEL_UPDATE, channel.clone());
    if old.get::<bool, _>("private") != private {
        let users: Vec<i64> = sqlx::query_scalar("SELECT id FROM users")
            .fetch_all(&state.pool)
            .await?;
        if private {
            let lost = users
                .into_iter()
                .filter(|id| !audience.contains(id))
                .collect();
            state
                .pubsub
                .publish_for(lost, events::CHANNEL_DELETE, Value::from(input.channel_id));
        } else {
            state
                .pubsub
                .publish_for(users, events::CHANNEL_CREATE, channel);
        }

        super::voice::stop_revoked_streams(state).await?;
    }
    state.activity.log(
        "UPDATED_CHANNEL",
        Some(session.user.id),
        json!({ "channelId": input.channel_id, "values": logged }),
    );
    Ok(())
}

pub async fn delete_channel(session: &Session, input: ChannelId) -> Result<()> {
    authorize(session, MANAGE_CHANNELS).await?;
    let state = session.state();
    let mut tx = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    let channel = sqlx::query("SELECT is_dm_channel, name FROM channels WHERE id = ?")
        .bind(input.channel_id)
        .fetch_optional(&mut *tx)
        .await?;
    let channel = channel.ok_or_else(|| TrpcError::new("NOT_FOUND", "Channel not found"))?;
    invariant(
        !channel.get::<bool, _>("is_dm_channel"),
        "FORBIDDEN",
        "Cannot delete DM channels",
    )?;
    invariant(
        crate::queries::can_view_channel(&mut *tx, session.user.id, input.channel_id).await?,
        "FORBIDDEN",
        "Channel access required.",
    )?;
    let targets = crate::queries::channel_viewer_ids(&mut tx, input.channel_id).await?;
    let name: String = channel.get("name");
    sqlx::query("DELETE FROM channels WHERE id = ?")
        .bind(input.channel_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    super::voice::destroy_room(state, input.channel_id).await;
    state.pubsub.publish_for(
        targets,
        events::CHANNEL_DELETE,
        Value::from(input.channel_id),
    );
    state.activity.log(
        "DELETED_CHANNEL",
        Some(session.user.id),
        json!({ "channelId": input.channel_id, "channelName": name }),
    );
    Ok(())
}

pub async fn delete_category(session: &Session, input: CategoryId) -> Result<()> {
    authorize(session, MANAGE_CATEGORIES).await?;
    let state = session.state();
    let mut tx = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    let channels: Vec<i64> = sqlx::query_scalar("SELECT id FROM channels WHERE category_id = ?")
        .bind(input.category_id)
        .fetch_all(&mut *tx)
        .await?;
    let mut audiences = std::collections::HashMap::new();
    for id in &channels {
        invariant(
            crate::queries::can_view_channel(&mut *tx, session.user.id, *id).await?,
            "FORBIDDEN",
            "Channel access required for every channel in the category.",
        )?;
        audiences.insert(*id, crate::queries::channel_viewer_ids(&mut tx, *id).await?);
    }
    let deleted: Option<String> =
        sqlx::query_scalar("DELETE FROM categories WHERE id = ? RETURNING name")
            .bind(input.category_id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some(name) = deleted else {
        return Err(TrpcError::new("NOT_FOUND", "Category not found"));
    };
    let logged =
        json!({ "categoryId": input.category_id, "categoryName": name, "channelIds": channels });
    tx.commit().await?;
    if !channels.is_empty() {
        for id in channels {
            super::voice::destroy_room(state, id).await;
            if let Some(targets) = audiences.remove(&id) {
                state
                    .pubsub
                    .publish_for(targets, events::CHANNEL_DELETE, Value::from(id));
            }
        }
    }
    state
        .pubsub
        .publish(events::CATEGORY_DELETE, Value::from(input.category_id));
    state
        .activity
        .log("DELETED_CATEGORY", Some(session.user.id), logged);
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReorderCategories {
    category_ids: Vec<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReorderChannels {
    category_id: i64,
    channel_ids: Vec<i64>,
}

fn merge_order(existing: Vec<i64>, requested: &[i64]) -> Vec<i64> {
    let existing_set: std::collections::HashSet<_> = existing.iter().copied().collect();
    let mut taken = std::collections::HashSet::new();
    let mut order: Vec<_> = requested
        .iter()
        .copied()
        .filter(|id| existing_set.contains(id) && taken.insert(*id))
        .collect();
    order.extend(existing.into_iter().filter(|id| !taken.contains(id)));
    order
}

async fn store_order(
    tx: &mut sqlx::SqliteTransaction<'_>,
    table: &'static str,
    order: &[i64],
) -> std::result::Result<Vec<sqlx::sqlite::SqliteRow>, sqlx::Error> {
    let sql = format!("UPDATE {table} SET position = ?, updated_at = ? WHERE id = ? RETURNING *");
    let mut rows = Vec::with_capacity(order.len());
    let updated = now_millis();
    for (index, id) in order.iter().enumerate() {
        rows.push(
            sqlx::query(&sql)
                .bind(index as i64 + 1)
                .bind(updated)
                .bind(id)
                .fetch_one(&mut **tx)
                .await?,
        );
    }
    Ok(rows)
}

pub async fn reorder_categories(session: &Session, input: ReorderCategories) -> Result<()> {
    if input.category_ids.len() > 500 {
        return Err(size_error("array", "categoryIds", false, 500));
    }
    authorize(session, MANAGE_CATEGORIES).await?;
    let state = session.state();
    let mut tx = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    let existing = sqlx::query_scalar("SELECT id FROM categories ORDER BY position, id")
        .fetch_all(&mut *tx)
        .await?;
    let order = merge_order(existing, &input.category_ids);
    let rows = store_order(&mut tx, "categories", &order).await?;
    tx.commit().await?;
    if !order.is_empty() {
        state.activity.log(
            "REORDERED_CATEGORIES",
            Some(session.user.id),
            json!({ "categoryIds": order }),
        );
    }
    for row in rows {
        state.pubsub.publish(
            events::CATEGORY_UPDATE,
            Value::Object(schema::row("categories", &row)),
        );
    }
    Ok(())
}

pub async fn reorder_channels(session: &Session, input: ReorderChannels) -> Result<()> {
    if input.channel_ids.len() > 500 {
        return Err(size_error("array", "channelIds", false, 500));
    }
    authorize(session, MANAGE_CHANNELS).await?;
    let state = session.state();
    let mut tx = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    let category = sqlx::query("SELECT id FROM categories WHERE id = ?")
        .bind(input.category_id)
        .fetch_optional(&mut *tx)
        .await?;
    invariant(category.is_some(), "NOT_FOUND", "Category not found")?;

    if !input.channel_ids.is_empty() {
        let mut requested = sqlx::QueryBuilder::new(
            "SELECT id, category_id, is_dm_channel FROM channels WHERE id IN (",
        );
        let mut ids = requested.separated(", ");
        for id in &input.channel_ids {
            ids.push_bind(id);
        }
        ids.push_unseparated(")");
        let rows = requested.build().fetch_all(&mut *tx).await?;
        invariant(
            rows.iter().all(|row| !row.get::<bool, _>("is_dm_channel")),
            "FORBIDDEN",
            "Cannot move DM channels into a category",
        )?;
        let moved_at = now_millis();
        for row in rows {
            invariant(
                crate::queries::can_view_channel(&mut *tx, session.user.id, row.get("id")).await?,
                "FORBIDDEN",
                "Channel access required.",
            )?;
            if row.get::<Option<i64>, _>("category_id") != Some(input.category_id) {
                sqlx::query("UPDATE channels SET category_id = ?, updated_at = ? WHERE id = ?")
                    .bind(input.category_id)
                    .bind(moved_at)
                    .bind(row.get::<i64, _>("id"))
                    .execute(&mut *tx)
                    .await?;
            }
        }
    }

    let existing =
        sqlx::query_scalar("SELECT id FROM channels WHERE category_id = ? ORDER BY position, id")
            .bind(input.category_id)
            .fetch_all(&mut *tx)
            .await?;
    let order = merge_order(existing, &input.channel_ids);
    let rows = store_order(&mut tx, "channels", &order).await?;
    tx.commit().await?;
    if !order.is_empty() {
        state.activity.log(
            "REORDERED_CHANNELS",
            Some(session.user.id),
            json!({ "categoryId": input.category_id, "channelIds": order }),
        );
    }
    for row in rows {
        let id = row.get::<i64, _>("id");
        let audience = permissions::affected_online_user_ids(state, id, "VIEW_CHANNEL").await?;
        state.pubsub.publish_for(
            audience,
            events::CHANNEL_UPDATE,
            Value::Object(schema::row("channels", &row)),
        );
    }
    Ok(())
}

const MANAGE_CHANNEL_PERMISSIONS: &str = "MANAGE_CHANNEL_PERMISSIONS";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionTarget {
    channel_id: i64,
    user_id: Option<i64>,
    role_id: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePermissions {
    #[serde(flatten)]
    target: PermissionTarget,
    #[serde(default)]
    is_create: bool,
    #[serde(default)]
    permissions: Vec<String>,
}

enum OverrideTarget {
    User(i64),
    Role(i64),
}

impl PermissionTarget {
    fn target(&self) -> Result<OverrideTarget> {
        let error = match (
            self.user_id.filter(|id| *id != 0),
            self.role_id.filter(|id| *id != 0),
        ) {
            (Some(id), None) => return Ok(OverrideTarget::User(id)),
            (None, Some(id)) => return Ok(OverrideTarget::Role(id)),
            (None, None) => "Either userId or roleId must be provided",
            (Some(_), Some(_)) => "Cannot specify both userId and roleId",
        };
        let issue = json!([{"code": "custom", "path": [], "message": error}]);
        Err(TrpcError::new(
            "BAD_REQUEST",
            &serde_json::to_string_pretty(&issue).expect("JSON issue"),
        ))
    }
}

impl OverrideTarget {
    fn columns(self) -> (&'static str, &'static str, &'static str, &'static str, i64) {
        match self {
            Self::User(id) => (
                "channel_user_permissions",
                "user_id",
                "users",
                "User not found",
                id,
            ),
            Self::Role(id) => (
                "channel_role_permissions",
                "role_id",
                "roles",
                "Role not found",
                id,
            ),
        }
    }
}

async fn permission_channel(
    session: &Session,
    channel_id: i64,
    action: &str,
) -> Result<Option<bool>> {
    authorize(session, MANAGE_CHANNEL_PERMISSIONS).await?;
    let dm: Option<bool> = sqlx::query_scalar("SELECT is_dm_channel FROM channels WHERE id = ?")
        .bind(channel_id)
        .fetch_optional(&session.state().pool)
        .await?;
    invariant(
        dm != Some(true),
        "FORBIDDEN",
        &format!("Cannot {action} DM channel permissions"),
    )?;
    Ok(dm)
}

pub async fn get_permissions(session: &Session, input: ChannelId) -> Result<Value> {
    permission_channel(session, input.channel_id, "view").await?;
    let state = session.state();
    permissions::assert_channel_access(state, input.channel_id, session.user.id).await?;
    let roles = sqlx::query("SELECT * FROM channel_role_permissions WHERE channel_id = ?")
        .bind(input.channel_id)
        .fetch_all(&state.pool);
    let users = sqlx::query("SELECT * FROM channel_user_permissions WHERE channel_id = ?")
        .bind(input.channel_id)
        .fetch_all(&state.pool);
    let (roles, users) = tokio::try_join!(roles, users)?;
    Ok(json!({
        "rolePermissions": roles.iter().map(|row| schema::row("channel_role_permissions", row)).collect::<Vec<_>>(),
        "userPermissions": users.iter().map(|row| schema::row("channel_user_permissions", row)).collect::<Vec<_>>(),
    }))
}

pub async fn update_permissions(session: &Session, input: UpdatePermissions) -> Result<()> {
    let channel_id = input.target.channel_id;
    let target = input.target.target()?;
    let allowed = crate::queries::CHANNEL_PERMISSIONS;
    invariant(
        input
            .permissions
            .iter()
            .all(|name| allowed.contains(&name.as_str())),
        "BAD_REQUEST",
        "Invalid channel permission",
    )?;
    let channel = permission_channel(session, channel_id, "update").await?;
    invariant(channel.is_some(), "NOT_FOUND", "Channel not found")?;
    let grants = if input.is_create {
        Vec::new()
    } else {
        input.permissions
    };
    let logged = details([
        ("channelId", Some(Value::from(channel_id))),
        ("targetUserId", input.target.user_id.map(Value::from)),
        ("targetRoleId", input.target.role_id.map(Value::from)),
        (
            "permissions",
            Some(Value::Array(
                crate::queries::CHANNEL_PERMISSIONS
                    .iter()
                    .map(|permission| {
                        json!({ "permission": permission, "allow": grants.iter().any(|grant| grant == permission) })
                    })
                    .collect(),
            )),
        ),
    ]);
    change_permissions(session, channel_id, target, Some(grants)).await?;
    session
        .state()
        .activity
        .log("UPDATED_CHANNEL_PERMISSIONS", Some(session.user.id), logged);
    Ok(())
}

pub async fn delete_permissions(session: &Session, input: PermissionTarget) -> Result<()> {
    let target = input.target()?;
    permission_channel(session, input.channel_id, "delete").await?;
    change_permissions(session, input.channel_id, target, None).await?;
    session.state().activity.log(
        "DELETED_CHANNEL_PERMISSIONS",
        Some(session.user.id),
        details([
            ("channelId", Some(Value::from(input.channel_id))),
            ("targetUserId", input.user_id.map(Value::from)),
            ("targetRoleId", input.role_id.map(Value::from)),
        ]),
    );
    Ok(())
}

async fn change_permissions(
    session: &Session,
    channel_id: i64,
    target: OverrideTarget,
    grants: Option<Vec<String>>,
) -> Result<()> {
    let state = session.state();
    let (table, column, target_table, target_error, id) = target.columns();
    if grants.is_some() {
        let exists = sqlx::query(&format!("SELECT id FROM {target_table} WHERE id = ?"))
            .bind(id)
            .fetch_optional(&state.pool)
            .await?;
        invariant(exists.is_some(), "NOT_FOUND", target_error)?;
    }
    permissions::assert_channel_access(state, channel_id, session.user.id).await?;
    let before = permissions::affected_online_user_ids(state, channel_id, "VIEW_CHANNEL").await?;
    let mut tx = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query(&format!(
        "DELETE FROM {table} WHERE channel_id = ? AND {column} = ?"
    ))
    .bind(channel_id)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    if let Some(grants) = grants {
        let insert = format!(
            "INSERT INTO {table} (channel_id, {column}, permission, allow, created_at) VALUES (?, ?, ?, ?, ?)"
        );
        let created_at = now_millis();
        for permission in crate::queries::CHANNEL_PERMISSIONS {
            sqlx::query(&insert)
                .bind(channel_id)
                .bind(id)
                .bind(permission)
                .bind(grants.iter().any(|grant| grant == permission))
                .bind(created_at)
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    crate::publishers::publish_channel_access_change(state, channel_id, before).await?;
    super::voice::stop_revoked_streams(state).await?;
    Ok(())
}
