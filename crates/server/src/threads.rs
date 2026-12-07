//! Threads (`helpers/threads.ts`, `db/queries/threads.ts`): who follows a thread, how
//! many replies each follower has not read, and whether one of those mentions them.
//! Replying follows the thread and pulls in the parent's author (on the first reply)
//! and anyone mentioned; an edit can pull in someone newly mentioned.

use crate::{
    db::now_millis,
    messages, permissions,
    state::{AppState, events},
};
use regex::Regex;
use serde_json::{Value, json};
use sqlx::Row;
use std::{collections::HashSet, sync::LazyLock};

type Result<T> = std::result::Result<T, sqlx::Error>;

static SPAN_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<span\b[^>]*>").unwrap());
static DATA_TYPE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\bdata-type="([^"]*)""#).unwrap());
static USER_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\bdata-user-id="(\d+)""#).unwrap());
static ROLE_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\bdata-role-id="(\d+)""#).unwrap());

/// `getMentions`: user and role mentions in message HTML, each once, in order
pub fn mentions(content: Option<&str>) -> (Vec<i64>, Vec<i64>) {
    let mut users = Vec::new();
    let mut roles = Vec::new();

    for tag in SPAN_TAG.find_iter(content.unwrap_or("")) {
        let tag = tag.as_str();
        let Some(kind) = DATA_TYPE.captures(tag) else {
            continue;
        };
        let (pattern, list) = match &kind[1] {
            "mention" => (&*USER_ID, &mut users),
            "role-mention" => (&*ROLE_ID, &mut roles),
            _ => continue,
        };

        if let Some(id) = pattern.captures(tag).and_then(|c| c[1].parse::<i64>().ok())
            && !list.contains(&id)
        {
            list.push(id);
        }
    }

    (users, roles)
}

fn placeholders(count: usize) -> String {
    vec!["?"; count].join(", ")
}

async fn existing_user_ids(state: &AppState, ids: &[i64]) -> Result<Vec<i64>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }

    let sql = format!(
        "SELECT id FROM users WHERE id IN ({})",
        placeholders(ids.len())
    );
    let mut query = sqlx::query_scalar(&sql);

    for id in ids {
        query = query.bind(id);
    }

    query.fetch_all(&state.pool).await
}

/// `getLatestThreadReply`
pub async fn latest_reply(state: &AppState, parent_id: i64) -> Result<Option<(i64, i64)>> {
    let row = sqlx::query(
        "SELECT id, created_at FROM messages WHERE parent_message_id = ? ORDER BY id DESC LIMIT 1",
    )
    .bind(parent_id)
    .fetch_optional(&state.pool)
    .await?;

    Ok(row.map(|row| (row.get("id"), row.get("created_at"))))
}

const UNREAD_COUNT: &str = "(SELECT count(*) FROM (
    SELECT 1 FROM messages AS unread_replies
    WHERE unread_replies.parent_message_id = thread_followers.parent_message_id
      AND unread_replies.id > coalesce(thread_followers.last_read_message_id, 0)
      AND (unread_replies.user_id IS NULL OR unread_replies.user_id <> thread_followers.user_id)
    LIMIT 100))";

const FOLLOWED_COLUMNS: &str = "thread_followers.parent_message_id, thread_followers.last_reply_at,
    messages.channel_id, messages.user_id, messages.plugin_id, messages.content";

fn followed_row(row: &sqlx::sqlite::SqliteRow) -> serde_json::Map<String, Value> {
    let mut thread = serde_json::Map::new();
    thread.insert(
        "parentMessageId".into(),
        Value::from(row.get::<i64, _>("parent_message_id")),
    );
    thread.insert(
        "lastReplyAt".into(),
        Value::from(row.get::<i64, _>("last_reply_at")),
    );
    thread.insert(
        "channelId".into(),
        Value::from(row.get::<i64, _>("channel_id")),
    );
    thread.insert(
        "userId".into(),
        row.get::<Option<i64>, _>("user_id")
            .map_or(Value::Null, Value::from),
    );
    thread.insert(
        "pluginId".into(),
        row.get::<Option<String>, _>("plugin_id")
            .map_or(Value::Null, Value::from),
    );
    thread.insert(
        "content".into(),
        row.get::<Option<String>, _>("content")
            .map_or(Value::Null, Value::from),
    );
    thread
}

/// `withThreadSummaries`
async fn with_summaries(
    state: &AppState,
    rows: Vec<serde_json::Map<String, Value>>,
) -> Result<Vec<Value>> {
    let ids: Vec<i64> = rows
        .iter()
        .filter_map(|r| r.get("parentMessageId").and_then(Value::as_i64))
        .collect();
    let summaries = messages::thread_summaries(state, &ids).await?;

    Ok(rows
        .into_iter()
        .map(|mut row| {
            let id = row
                .get("parentMessageId")
                .and_then(Value::as_i64)
                .unwrap_or_default();
            if let Value::Object(summary) = messages::summary_of(&summaries, id) {
                row.extend(summary);
            }
            Value::Object(row)
        })
        .collect())
}

/// `getFollowedThread`
pub async fn followed_thread(state: &AppState, user_id: i64, parent_id: i64) -> Result<Value> {
    let sql = format!(
        "SELECT {FOLLOWED_COLUMNS} FROM thread_followers
         JOIN messages ON messages.id = thread_followers.parent_message_id
         WHERE thread_followers.user_id = ? AND thread_followers.parent_message_id = ? LIMIT 1"
    );
    let Some(row) = sqlx::query(&sql)
        .bind(user_id)
        .bind(parent_id)
        .fetch_optional(&state.pool)
        .await?
    else {
        return Ok(Value::Null);
    };

    Ok(with_summaries(state, vec![followed_row(&row)])
        .await?
        .pop()
        .unwrap_or(Value::Null))
}

/// `getFollowedThreadsPage`: the user's followed threads in visible channels, latest
/// reply first
pub async fn followed_page(
    state: &AppState,
    user_id: i64,
    channel_ids: &[i64],
    cursor: Option<messages::Cursor>,
    limit: i64,
) -> Result<Value> {
    if channel_ids.is_empty() {
        return Ok(json!({ "threads": [], "nextCursor": null }));
    }

    let cursor_filter = if cursor.is_some() {
        "AND (thread_followers.last_reply_at < ? OR (thread_followers.last_reply_at = ? AND thread_followers.parent_message_id < ?))"
    } else {
        ""
    };
    let sql = format!(
        "SELECT {FOLLOWED_COLUMNS} FROM thread_followers
         JOIN messages ON messages.id = thread_followers.parent_message_id AND messages.channel_id IN ({})
         WHERE thread_followers.user_id = ? {cursor_filter}
         ORDER BY thread_followers.last_reply_at DESC, thread_followers.parent_message_id DESC LIMIT ?",
        placeholders(channel_ids.len())
    );
    let mut query = sqlx::query(&sql);

    for id in channel_ids {
        query = query.bind(id);
    }

    query = query.bind(user_id);

    if let Some(cursor) = cursor {
        query = query
            .bind(cursor.created_at)
            .bind(cursor.created_at)
            .bind(cursor.id);
    }

    let mut rows: Vec<_> = query
        .bind(limit + 1)
        .fetch_all(&state.pool)
        .await?
        .iter()
        .map(followed_row)
        .collect();
    let mut next_cursor = Value::Null;

    if rows.len() as i64 > limit {
        rows.pop();

        if let Some(last) = rows.last() {
            next_cursor =
                json!({ "createdAt": last["lastReplyAt"], "id": last["parentMessageId"] });
        }
    }

    Ok(json!({ "threads": with_summaries(state, rows).await?, "nextCursor": next_cursor }))
}

/// `publishThreadFollowers`: each follower who can still see the channel gets their
/// unread count and mention flag
pub async fn publish_followers(state: &AppState, parent_id: i64, channel_id: i64) -> Result<()> {
    let sql = format!(
        "SELECT user_id, {UNREAD_COUNT} AS unread_count, has_unread_mention
         FROM thread_followers WHERE parent_message_id = ?"
    );
    let followers = sqlx::query(&sql)
        .bind(parent_id)
        .fetch_all(&state.pool)
        .await?;
    let viewers: HashSet<i64> =
        permissions::affected_online_user_ids(state, channel_id, "VIEW_CHANNEL")
            .await?
            .into_iter()
            .collect();

    let Some(first) = followers.first() else {
        return Ok(());
    };

    let thread = followed_thread(state, first.get("user_id"), parent_id).await?;

    for follower in &followers {
        let user_id: i64 = follower.get("user_id");

        if !viewers.contains(&user_id) {
            continue;
        }

        state.pubsub.publish_for(
            vec![user_id],
            events::THREAD_FOLLOW_UPDATE,
            json!({
                "parentMessageId": parent_id,
                "channelId": channel_id,
                "unreadCount": follower.get::<i64, _>("unread_count"),
                "hasUnreadMention": follower.get::<i64, _>("has_unread_mention") != 0,
                "thread": thread,
            }),
        );
    }

    Ok(())
}

pub struct Reply<'a> {
    pub id: i64,
    pub parent_id: i64,
    pub channel_id: i64,
    pub user_id: Option<i64>,
    pub content: Option<&'a str>,
    pub created_at: i64,
}

/// `followThreadOnReply`
pub async fn follow_on_reply(state: &AppState, reply: &Reply<'_>) -> Result<()> {
    let (user_mentions, role_mentions) = mentions(reply.content);
    let pool = &state.pool;

    let parent_author: Option<Option<i64>> =
        sqlx::query_scalar("SELECT user_id FROM messages WHERE id = ? LIMIT 1")
            .bind(reply.parent_id)
            .fetch_optional(pool)
            .await?;
    let earlier: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM messages WHERE parent_message_id = ? AND id < ? LIMIT 1",
    )
    .bind(reply.parent_id)
    .bind(reply.id)
    .fetch_optional(pool)
    .await?;
    let mentioned = existing_user_ids(state, &user_mentions).await?;

    let mut pulled_in: Vec<i64> = mentioned.clone();

    // only the first reply pulls in the parent's author, otherwise every later reply
    // would follow them again after they unfollowed
    if let Some(Some(author)) = parent_author
        && earlier.is_none()
        && !pulled_in.contains(&author)
    {
        pulled_in.push(author);
    }

    if let Some(author) = reply.user_id {
        pulled_in.retain(|id| *id != author);
    }

    let now = now_millis();
    let mut tx = pool.begin().await?;

    sqlx::query("UPDATE thread_followers SET last_reply_at = ? WHERE parent_message_id = ?")
        .bind(reply.created_at)
        .bind(reply.parent_id)
        .execute(&mut *tx)
        .await?;

    for user in &pulled_in {
        // ids only grow, so this marks everything before the reply that pulled them in
        // as read, and only the reply itself as unread
        sqlx::query(
            "INSERT INTO thread_followers (user_id, parent_message_id, last_read_message_id, last_reply_at, created_at)
             VALUES (?, ?, ?, ?, ?) ON CONFLICT DO NOTHING",
        )
        .bind(user)
        .bind(reply.parent_id)
        .bind(reply.id - 1)
        .bind(reply.created_at)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    }

    if let Some(author) = reply.user_id {
        sqlx::query(
            "INSERT INTO thread_followers (user_id, parent_message_id, last_read_message_id, last_reply_at, created_at)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT (user_id, parent_message_id)
             DO UPDATE SET last_read_message_id = excluded.last_read_message_id, has_unread_mention = 0",
        )
        .bind(author)
        .bind(reply.parent_id)
        .bind(reply.id)
        .bind(reply.created_at)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    }

    // after the inserts, so the users this reply pulled in are flagged too
    if !mentioned.is_empty() || !role_mentions.is_empty() {
        let mut conditions = Vec::new();

        if !mentioned.is_empty() {
            conditions.push(format!("user_id IN ({})", placeholders(mentioned.len())));
        }
        if !role_mentions.is_empty() {
            conditions.push(format!(
                "user_id IN (SELECT user_id FROM user_roles WHERE role_id IN ({}))",
                placeholders(role_mentions.len())
            ));
        }

        let author_filter = if reply.user_id.is_some() {
            "AND user_id <> ?"
        } else {
            ""
        };
        let sql = format!(
            "UPDATE thread_followers SET has_unread_mention = 1
             WHERE parent_message_id = ? {author_filter} AND ({})",
            conditions.join(" OR ")
        );
        let mut query = sqlx::query(&sql).bind(reply.parent_id);

        if let Some(author) = reply.user_id {
            query = query.bind(author);
        }
        for id in mentioned.iter().chain(role_mentions.iter()) {
            query = query.bind(id);
        }

        query.execute(&mut *tx).await?;
    }

    tx.commit().await?;
    publish_followers(state, reply.parent_id, reply.channel_id).await
}

/// an unread reply that mentions someone: id, author, user and role mentions
type MentioningReply = (i64, Option<i64>, Vec<i64>, Vec<i64>);

/// `refreshThreadFollowers`: works out every follower's mention flag again from the
/// replies they have not read, after a reply changed or went away
pub async fn refresh_followers(state: &AppState, parent_id: i64, channel_id: i64) -> Result<()> {
    let mut tx = state.pool.begin().await?;

    let followers: Vec<(i64, Option<i64>)> = sqlx::query_as(
        "SELECT user_id, last_read_message_id FROM thread_followers WHERE parent_message_id = ?",
    )
    .bind(parent_id)
    .fetch_all(&mut *tx)
    .await?;

    if followers.is_empty() {
        tx.commit().await?;
        return publish_followers(state, parent_id, channel_id).await;
    }

    let oldest_read = followers
        .iter()
        .map(|(_, read)| read.unwrap_or(0))
        .min()
        .unwrap_or(0);
    let unread: Vec<(i64, Option<i64>, Option<String>)> = sqlx::query_as(
        "SELECT id, user_id, content FROM messages WHERE parent_message_id = ? AND id > ?",
    )
    .bind(parent_id)
    .bind(oldest_read)
    .fetch_all(&mut *tx)
    .await?;

    let mentioning: Vec<MentioningReply> = unread
        .into_iter()
        .filter_map(|(id, author, content)| {
            let (users, roles) = mentions(content.as_deref());
            (!users.is_empty() || !roles.is_empty()).then_some((id, author, users, roles))
        })
        .collect();

    let mut mentioned_users = Vec::new();

    if !mentioning.is_empty() {
        let sql = format!(
            "SELECT user_id, role_id FROM user_roles WHERE user_id IN ({})",
            placeholders(followers.len())
        );
        let mut query = sqlx::query_as::<_, (i64, i64)>(&sql);

        for (user, _) in &followers {
            query = query.bind(user);
        }

        let roles: HashSet<(i64, i64)> = query.fetch_all(&mut *tx).await?.into_iter().collect();

        for (user, read) in &followers {
            let is_mentioned = mentioning.iter().any(|(id, author, users, role_ids)| {
                *id > read.unwrap_or(0)
                    && *author != Some(*user)
                    && (users.contains(user)
                        || role_ids.iter().any(|role| roles.contains(&(*user, *role))))
            });

            if is_mentioned {
                mentioned_users.push(*user);
            }
        }
    }

    sqlx::query("UPDATE thread_followers SET has_unread_mention = 0 WHERE parent_message_id = ?")
        .bind(parent_id)
        .execute(&mut *tx)
        .await?;

    if !mentioned_users.is_empty() {
        let sql = format!(
            "UPDATE thread_followers SET has_unread_mention = 1 WHERE parent_message_id = ? AND user_id IN ({})",
            placeholders(mentioned_users.len())
        );
        let mut query = sqlx::query(&sql).bind(parent_id);

        for user in &mentioned_users {
            query = query.bind(user);
        }

        query.execute(&mut *tx).await?;
    }

    tx.commit().await?;
    publish_followers(state, parent_id, channel_id).await
}

/// `followThreadOnEdit`
pub async fn follow_on_edit(state: &AppState, reply: &Reply<'_>) -> Result<()> {
    let (users, _) = mentions(reply.content);
    let pulled_in: Vec<i64> = existing_user_ids(state, &users)
        .await?
        .into_iter()
        .filter(|id| Some(*id) != reply.user_id)
        .collect();

    if !pulled_in.is_empty() {
        let now = now_millis();
        let last_reply_at = latest_reply(state, reply.parent_id)
            .await?
            .map_or(now, |(_, at)| at);

        for user in pulled_in {
            sqlx::query(
                "INSERT INTO thread_followers (user_id, parent_message_id, last_read_message_id, last_reply_at, created_at)
                 VALUES (?, ?, ?, ?, ?) ON CONFLICT DO NOTHING",
            )
            .bind(user)
            .bind(reply.parent_id)
            .bind(reply.id - 1)
            .bind(last_reply_at)
            .bind(now)
            .execute(&state.pool)
            .await?;
        }
    }

    refresh_followers(state, reply.parent_id, reply.channel_id).await
}

/// `publishReplyCount`
pub async fn publish_reply_count(state: &AppState, parent_id: i64, channel_id: i64) -> Result<()> {
    let summaries = messages::thread_summaries(state, &[parent_id]).await?;
    let audience = permissions::affected_online_user_ids(state, channel_id, "VIEW_CHANNEL").await?;
    let mut payload = json!({ "messageId": parent_id, "channelId": channel_id });

    if let (Value::Object(payload), Value::Object(summary)) =
        (&mut payload, messages::summary_of(&summaries, parent_id))
    {
        payload.extend(summary);
    }

    state
        .pubsub
        .publish_for(audience, events::THREAD_REPLY_COUNT_UPDATE, payload);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::mentions;

    #[test]
    fn finds_mentions() {
        let html = r#"<p><span data-type="mention" data-user-id="3">@a</span> <span class="role-mention" data-type="role-mention" data-role-id="2">@r</span><span data-type="mention" data-user-id="3">@a</span></p>"#;

        assert_eq!(mentions(Some(html)), (vec![3], vec![2]));
        assert_eq!(mentions(None), (vec![], vec![]));
    }

    #[test]
    fn preserves_client_user_mention_through_message_sanitizer() {
        let html = r#"<p>Hi <span class="mention" data-type="mention" data-user-id="42">@Ada &amp; Co</span> &lt;span data-type="mention" data-user-id="9"&gt;</p>"#;
        let sanitized = crate::sanitize::sanitize_message_html(html);
        assert!(sanitized.contains("@Ada &amp; Co"));
        assert_eq!(mentions(Some(&sanitized)), (vec![42], vec![]));
    }
}
