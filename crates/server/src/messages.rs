//! Messages as clients receive them (`db/queries/messages.ts`, `db/queries/threads.ts`):
//! each with its files, reactions, reply preview and, for root messages, a thread
//! summary; and pages of a conversation, newest first.

use crate::{sanitize, schema, settings, state::AppState};
use serde_json::{Map, Value, json};
use sqlx::Row;
use std::collections::HashMap;

type Result<T> = std::result::Result<T, sqlx::Error>;

const THREAD_SUMMARY_USERS_LIMIT: i64 = 6;
const JUMP_CONTEXT_LIMIT: i64 = 20;
pub const DEFAULT_MESSAGES_LIMIT: i64 = 100;
const MEDIA_PROXY_PATH: &str = "/media-proxy";
const DIRECT_MEDIA_TYPES: &[&str] = &["image", "video", "audio"];

fn placeholders(count: usize) -> String {
    vec!["?"; count].join(", ")
}

async fn attached_files(
    state: &AppState,
    settings: &Map<String, Value>,
    ids: &[i64],
) -> Result<HashMap<i64, Vec<Value>>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let sql = format!(
        "SELECT mf.message_id AS message_id_, f.* FROM message_files mf
         JOIN files f ON mf.file_id = f.id WHERE mf.message_id IN ({})",
        placeholders(ids.len())
    );
    let mut query = sqlx::query(&sql);
    for id in ids {
        query = query.bind(id);
    }
    let mut files: HashMap<i64, Vec<Value>> = HashMap::new();
    for row in query.fetch_all(&state.pool).await? {
        files
            .entry(row.get("message_id_"))
            .or_default()
            .push(settings::sign_message_file(
                state,
                settings,
                Value::Object(schema::row("files", &row)),
            ));
    }
    Ok(files)
}

fn search_glob(term: &str) -> String {
    let mut pattern = String::from("*");
    for ch in term.chars() {
        let mut uppercase = ch.to_uppercase();
        let upper = uppercase
            .next()
            .expect("uppercase has at least one character");
        if upper != ch && uppercase.next().is_none() {
            pattern.extend(['[', ch, upper, ']']);
        } else if matches!(ch, '*' | '?' | '[') {
            pattern.extend(['[', ch, ']']);
        } else {
            pattern.push(ch);
        }
    }
    pattern.push('*');
    pattern
}

/// The reference searches a bounded set of recent HTML matches, then checks their plain text.
pub async fn search(
    state: &AppState,
    settings: &Map<String, Value>,
    channels: &[i64],
    term: &str,
) -> Result<Value> {
    const RESULT_LIMIT: usize = 25;
    const CANDIDATE_LIMIT: usize = 100;
    if channels.is_empty() {
        return Ok(json!({"messages": [], "files": [], "truncated": false}));
    }
    let list = placeholders(channels.len());
    let message_sql = format!(
        "SELECT m.*, c.name AS channel_name_ FROM messages m
         JOIN channels c ON c.id = m.channel_id
         WHERE c.is_dm_channel = 0 AND m.channel_id IN ({list}) AND m.content GLOB ?
         ORDER BY m.created_at DESC LIMIT {CANDIDATE_LIMIT}"
    );
    let file_sql = format!(
        "SELECT f.*, m.id AS message_id_, m.channel_id AS channel_id_,
                m.content AS message_content_, m.created_at AS message_created_at_,
                c.name AS channel_name_
         FROM message_files mf JOIN files f ON f.id = mf.file_id
         JOIN messages m ON m.id = mf.message_id JOIN channels c ON c.id = m.channel_id
         WHERE c.is_dm_channel = 0 AND m.channel_id IN ({list}) AND f.original_name GLOB ?
         ORDER BY m.created_at DESC LIMIT {RESULT_LIMIT}"
    );
    let mut message_query = sqlx::query(&message_sql);
    let mut file_query = sqlx::query(&file_sql);
    for id in channels {
        message_query = message_query.bind(id);
        file_query = file_query.bind(id);
    }
    let pattern = search_glob(term);
    let (message_rows, file_rows) = tokio::try_join!(
        message_query.bind(&pattern).fetch_all(&state.pool),
        file_query.bind(&pattern).fetch_all(&state.pool)
    )?;
    let candidate_limit_reached = message_rows.len() == CANDIDATE_LIMIT;
    let mut messages: Vec<_> = message_rows
        .into_iter()
        .filter_map(|row| {
            let content: Option<String> = row.get("content");
            let plain = sanitize::plain_message_text(content.as_deref().unwrap_or_default());
            if !plain.to_lowercase().contains(term) {
                return None;
            }
            let mut message = schema::row("messages", &row);
            message.insert(
                "channelName".into(),
                Value::from(row.get::<String, _>("channel_name_")),
            );
            message.insert("channelIsDm".into(), Value::Bool(false));
            message.insert("plainContent".into(), Value::from(plain));
            Some((row.get::<i64, _>("id"), message))
        })
        .take(RESULT_LIMIT)
        .collect();
    let ids: Vec<_> = messages.iter().map(|(id, _)| *id).collect();
    let mut attached = attached_files(state, settings, &ids).await?;
    for (id, message) in &mut messages {
        message.insert(
            "files".into(),
            Value::Array(attached.remove(id).unwrap_or_default()),
        );
        message.insert("reactions".into(), json!([]));
    }
    let files: Vec<_> = file_rows
        .iter()
        .map(|row| json!({
            "file": settings::sign_message_file(state, settings, Value::Object(schema::row("files", row))),
            "messageId": row.get::<i64, _>("message_id_"),
            "channelId": row.get::<i64, _>("channel_id_"),
            "messageContent": row.get::<Option<String>, _>("message_content_"),
            "messageCreatedAt": row.get::<i64, _>("message_created_at_"),
            "channelName": row.get::<String, _>("channel_name_"),
            "channelIsDm": false,
        }))
        .collect();
    let truncated =
        candidate_limit_reached || files.len() == RESULT_LIMIT || messages.len() == RESULT_LIMIT;
    Ok(json!({
        "messages": messages.into_iter().map(|(_, row)| row).collect::<Vec<_>>(),
        "files": files,
        "truncated": truncated,
    }))
}

/// `signMediaUrl` / `buildMediaProxyUrl`
fn media_proxy_url(secret: &str, url: &str) -> String {
    let signature = crate::media_preview::sign(secret, url);
    let query = form_urlencoded::Serializer::new(String::new())
        .append_pair("url", url)
        .append_pair("signature", &signature)
        .finish();

    format!("{MEDIA_PROXY_PATH}?{query}")
}

/// `proxyMessageMetadata`: link preview media goes through this server's media proxy
fn proxy_metadata(secret: &str, metadata: Value) -> Value {
    let Value::Array(entries) = metadata else {
        return metadata;
    };

    Value::Array(
        entries
            .into_iter()
            .map(|entry| {
                let Value::Object(mut entry) = entry else {
                    return entry;
                };
                let is_media = entry.get("kind").and_then(Value::as_str) == Some("media")
                    || entry
                        .get("mediaType")
                        .and_then(Value::as_str)
                        .is_some_and(|kind| DIRECT_MEDIA_TYPES.contains(&kind));

                if is_media {
                    let url = entry
                        .get("url")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    entry.insert(
                        "proxyUrl".into(),
                        Value::from(media_proxy_url(secret, &url)),
                    );
                } else {
                    for key in ["images", "favicons"] {
                        if let Some(Value::Array(urls)) = entry.get(key) {
                            let proxied: Vec<Value> = urls
                                .iter()
                                .map(|url| {
                                    Value::from(media_proxy_url(secret, url.as_str().unwrap_or("")))
                                })
                                .collect();
                            entry.insert(key.into(), Value::Array(proxied));
                        }
                    }
                }

                Value::Object(entry)
            })
            .collect(),
    )
}

/// `getThreadSummaries`: reply count and the latest distinct repliers per thread
pub async fn thread_summaries(state: &AppState, parent_ids: &[i64]) -> Result<HashMap<i64, Value>> {
    let mut summaries: HashMap<i64, (i64, Vec<i64>)> = HashMap::new();

    if parent_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let list = placeholders(parent_ids.len());
    let counts_sql = format!(
        "SELECT parent_message_id, count(*) AS reply_count FROM messages
         WHERE parent_message_id IN ({list}) GROUP BY parent_message_id"
    );
    let repliers_sql = format!(
        "SELECT parent_message_id, user_id FROM (
             SELECT parent_message_id, user_id,
                    ROW_NUMBER() OVER (PARTITION BY parent_message_id ORDER BY MAX(id) DESC) AS position
             FROM messages
             WHERE parent_message_id IN ({list}) AND user_id IS NOT NULL
             GROUP BY parent_message_id, user_id
         ) WHERE position <= ? ORDER BY parent_message_id, position"
    );

    let mut counts = sqlx::query(&counts_sql);
    let mut repliers = sqlx::query(&repliers_sql);

    for id in parent_ids {
        counts = counts.bind(id);
        repliers = repliers.bind(id);
    }

    for row in counts.fetch_all(&state.pool).await? {
        summaries.insert(
            row.get("parent_message_id"),
            (row.get("reply_count"), Vec::new()),
        );
    }

    for row in repliers
        .bind(THREAD_SUMMARY_USERS_LIMIT)
        .fetch_all(&state.pool)
        .await?
    {
        if let Some(summary) = summaries.get_mut(&row.get::<i64, _>("parent_message_id")) {
            summary.1.push(row.get("user_id"));
        }
    }

    Ok(summaries
        .into_iter()
        .map(|(id, (count, users))| (id, json!({ "replyCount": count, "replyUserIds": users })))
        .collect())
}

pub fn summary_of(summaries: &HashMap<i64, Value>, id: i64) -> Value {
    summaries
        .get(&id)
        .cloned()
        .unwrap_or_else(|| json!({ "replyCount": 0, "replyUserIds": [] }))
}

/// `joinMessagesWithRelations`
pub async fn join_relations(
    state: &AppState,
    rows: Vec<Map<String, Value>>,
) -> Result<Vec<Map<String, Value>>> {
    if rows.is_empty() {
        return Ok(rows);
    }

    let settings = settings::get(state).await?;
    let flag = |key: &str| settings.get(key).and_then(Value::as_bool) == Some(true);
    let ids: Vec<i64> = rows
        .iter()
        .filter_map(|row| row.get("id").and_then(Value::as_i64))
        .collect();
    let list = placeholders(ids.len());

    let reactions_sql = format!(
        "SELECT mr.message_id, mr.user_id, mr.plugin_id, mr.emoji, mr.created_at, mr.file_id, {}
         FROM message_reactions mr LEFT JOIN files f ON mr.file_id = f.id
         WHERE mr.message_id IN ({list})",
        schema::select_list("files", "f", "file_")
    );

    let mut reactions_query = sqlx::query(&reactions_sql);
    for id in &ids {
        reactions_query = reactions_query.bind(id);
    }
    let mut files = attached_files(state, &settings, &ids).await?;

    let mut reactions: HashMap<i64, Vec<Value>> = HashMap::new();

    for row in reactions_query.fetch_all(&state.pool).await? {
        let message_id: i64 = row.get("message_id");
        reactions.entry(message_id).or_default().push(json!({
            "messageId": message_id,
            "userId": row.get::<Option<i64>, _>("user_id"),
            "pluginId": row.get::<Option<String>, _>("plugin_id"),
            "emoji": row.get::<String, _>("emoji"),
            "createdAt": row.get::<i64, _>("created_at"),
            "fileId": row.get::<Option<i64>, _>("file_id"),
            "file": settings::sign_asset(state, &settings, schema::joined("files", &row, "file_")),
        }));
    }

    // `getReplyPreviewByMessageId`
    let mut reply_ids: Vec<i64> = rows
        .iter()
        .filter_map(|row| row.get("replyToMessageId").and_then(Value::as_i64))
        .collect();
    reply_ids.sort_unstable();
    reply_ids.dedup();

    let mut replies: HashMap<i64, Value> = HashMap::new();

    if !reply_ids.is_empty() {
        let sql = format!(
            "SELECT id, content, user_id, plugin_id FROM messages WHERE id IN ({})",
            placeholders(reply_ids.len())
        );
        let mut query = sqlx::query(&sql);

        for id in &reply_ids {
            query = query.bind(id);
        }

        for row in query.fetch_all(&state.pool).await? {
            let id: i64 = row.get("id");
            replies.insert(
                id,
                json!({
                    "id": id,
                    "content": row.get::<Option<String>, _>("content"),
                    "userId": row.get::<Option<i64>, _>("user_id"),
                    "pluginId": row.get::<Option<String>, _>("plugin_id"),
                }),
            );
        }
    }

    let link_previews = flag("enableLinkPreviews");
    let media_proxy = flag("storageMediaProxyEnabled");

    Ok(rows
        .into_iter()
        .map(|mut message| {
            let id = message
                .get("id")
                .and_then(Value::as_i64)
                .unwrap_or_default();
            let metadata = message.remove("metadata").unwrap_or(Value::Null);
            let metadata = match (link_previews, media_proxy) {
                (false, _) => Value::Null,
                (true, true) => proxy_metadata(&state.secret, metadata),
                (true, false) => metadata,
            };
            let reply_to = message
                .get("replyToMessageId")
                .and_then(Value::as_i64)
                .map(|reply| replies.get(&reply).cloned().unwrap_or(Value::Null))
                .unwrap_or(Value::Null);

            message.insert("metadata".into(), metadata);
            message.insert(
                "files".into(),
                Value::Array(files.remove(&id).unwrap_or_default()),
            );
            message.insert(
                "reactions".into(),
                Value::Array(reactions.remove(&id).unwrap_or_default()),
            );
            message.insert("replyTo".into(), reply_to);
            message
        })
        .collect())
}

fn with_summary(mut message: Map<String, Value>, summaries: &HashMap<i64, Value>) -> Value {
    let id = message
        .get("id")
        .and_then(Value::as_i64)
        .unwrap_or_default();

    if let Value::Object(summary) = summary_of(summaries, id) {
        message.extend(summary);
    }

    Value::Object(message)
}

/// `getMessage`: one message as published, with its thread summary unless it is a reply
pub async fn get_message(state: &AppState, message_id: i64) -> Result<Option<Value>> {
    let Some(row) = sqlx::query("SELECT * FROM messages WHERE id = ? LIMIT 1")
        .bind(message_id)
        .fetch_optional(&state.pool)
        .await?
    else {
        return Ok(None);
    };

    let row = schema::row("messages", &row);
    let is_reply = !row.get("parentMessageId").unwrap_or(&Value::Null).is_null();
    let Some(joined) = join_relations(state, vec![row]).await?.pop() else {
        return Ok(None);
    };

    if is_reply {
        return Ok(Some(Value::Object(joined)));
    }

    let summaries = thread_summaries(state, &[message_id]).await?;
    Ok(Some(with_summary(joined, &summaries)))
}

#[derive(Clone, Copy)]
pub struct Cursor {
    pub created_at: i64,
    pub id: i64,
}

/// which messages a page walks: a channel's root messages (with thread summaries, as
/// `messages.get` adds them) or one thread's replies (`messages.getThread`)
#[derive(Clone, Copy)]
pub enum Conversation {
    Channel(i64),
    Thread(i64),
}

impl Conversation {
    fn filter(self) -> (&'static str, i64) {
        match self {
            Conversation::Channel(id) => ("channel_id = ? AND parent_message_id IS NULL", id),
            Conversation::Thread(id) => ("parent_message_id = ?", id),
        }
    }
}

/// `getMessagesPage`, newest first. With `target` (a message's `createdAt`) the page is
/// a window around it: up to 20 older messages and `limit` from it towards the present
pub async fn page(
    state: &AppState,
    conversation: Conversation,
    cursor: Option<Cursor>,
    limit: i64,
    target: Option<i64>,
) -> Result<Value> {
    let (filter, key) = conversation.filter();
    let pool = &state.pool;
    let mut next_cursor = Value::Null;
    let mut has_newer = false;
    let to_rows = |rows: Vec<sqlx::sqlite::SqliteRow>| -> Vec<Map<String, Value>> {
        rows.iter()
            .map(|row| schema::row("messages", row))
            .collect()
    };

    let rows = if let Some(target) = target {
        let older_sql = format!(
            "SELECT * FROM messages WHERE {filter} AND created_at < ?
             ORDER BY created_at DESC, id DESC LIMIT ?"
        );
        let newer_sql = format!(
            "SELECT * FROM messages WHERE {filter} AND created_at >= ?
             ORDER BY created_at ASC, id ASC LIMIT ?"
        );
        let older = sqlx::query(&older_sql)
            .bind(key)
            .bind(target)
            .bind(JUMP_CONTEXT_LIMIT + 1)
            .fetch_all(pool);
        let newer = sqlx::query(&newer_sql)
            .bind(key)
            .bind(target)
            .bind(limit + 1)
            .fetch_all(pool);
        let (older, newer) = tokio::try_join!(older, newer)?;
        let (mut older, mut newer) = (to_rows(older), to_rows(newer));

        has_newer = newer.len() as i64 > limit;
        if has_newer {
            newer.pop();
        }
        newer.reverse();

        let has_older = older.len() as i64 > JUMP_CONTEXT_LIMIT;
        if has_older {
            older.pop();
        }

        newer.extend(older);

        if has_older && let Some(oldest) = newer.last() {
            next_cursor = json!({ "createdAt": oldest["createdAt"], "id": oldest["id"] });
        }

        newer
    } else {
        let rows = match cursor {
            Some(cursor) => {
                let sql = format!(
                    "SELECT * FROM messages WHERE {filter}
                     AND (created_at < ? OR (created_at = ? AND id < ?))
                     ORDER BY created_at DESC, id DESC LIMIT ?"
                );
                sqlx::query(&sql)
                    .bind(key)
                    .bind(cursor.created_at)
                    .bind(cursor.created_at)
                    .bind(cursor.id)
                    .bind(limit + 1)
                    .fetch_all(pool)
                    .await?
            }
            None => {
                let sql = format!(
                    "SELECT * FROM messages WHERE {filter} ORDER BY created_at DESC, id DESC LIMIT ?"
                );
                sqlx::query(&sql)
                    .bind(key)
                    .bind(limit + 1)
                    .fetch_all(pool)
                    .await?
            }
        };
        let mut rows = to_rows(rows);

        if rows.len() as i64 > limit {
            rows.pop();

            if let Some(last) = rows.last() {
                next_cursor = json!({ "createdAt": last["createdAt"], "id": last["id"] });
            }
        }

        rows
    };

    let joined = join_relations(state, rows).await?;
    let messages: Vec<Value> = match conversation {
        Conversation::Channel(_) => {
            let ids: Vec<i64> = joined
                .iter()
                .filter_map(|m| m.get("id").and_then(Value::as_i64))
                .collect();
            let summaries = thread_summaries(state, &ids).await?;
            joined
                .into_iter()
                .map(|m| with_summary(m, &summaries))
                .collect()
        }
        Conversation::Thread(_) => joined.into_iter().map(Value::Object).collect(),
    };

    Ok(json!({ "messages": messages, "nextCursor": next_cursor, "hasNewer": has_newer }))
}
