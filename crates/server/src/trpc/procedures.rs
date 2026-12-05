//! Procedures ported in S2 so far, each after its reference file
//! (`routers/<domain>/<file>.ts`), with the reference's check order: permission,
//! existence, channel access, settings gates, then the write.

use super::{Session, TrpcError, error::invariant};
use crate::{
    db::now_millis,
    files::{self, SaveType},
    messages::{self, Cursor, DEFAULT_MESSAGES_LIMIT},
    permissions, publishers, queries, sanitize, schema, settings,
    state::events,
    threads,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sqlx::Row;

type Result<T> = std::result::Result<T, TrpcError>;

const MESSAGE_MAX_LENGTH: usize = 10_000;
const STORAGE_MAX_FILES_PER_MESSAGE: usize = 20;

#[derive(Deserialize)]
pub struct SearchMessagesInput {
    query: String,
}

pub async fn search_messages(session: &Session, input: SearchMessagesInput) -> Result<Value> {
    let term = input
        .query
        .trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}')
        .to_lowercase();
    let length_error = match term.encode_utf16().count() {
        0..=1 => Some(json!({
            "origin": "string", "code": "too_small", "minimum": 2,
            "inclusive": true, "path": ["query"],
            "message": "Too small: expected string to have >=2 characters"
        })),
        25.. => Some(json!({
            "origin": "string", "code": "too_big", "maximum": 24,
            "inclusive": true, "path": ["query"],
            "message": "Too big: expected string to have <=24 characters"
        })),
        _ => None,
    };
    if let Some(issue) = length_error {
        return Err(TrpcError::new(
            "BAD_REQUEST",
            &serde_json::to_string_pretty(&[issue]).expect("JSON issue"),
        ));
    }
    let state = session.state();
    let settings = settings::get(state).await?;
    invariant(
        settings["enableSearch"].as_bool() == Some(true),
        "FORBIDDEN",
        "Search is disabled on this server",
    )?;
    let channels: Vec<_> = queries::get_channels_for_user(&state.pool, session.user.id)
        .await?
        .iter()
        .filter(|channel| channel["isDm"] == Value::Bool(false))
        .filter_map(|channel| channel["id"].as_i64())
        .collect();
    Ok(messages::search(state, &channels, &term).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetMessagesInput {
    channel_id: i64,
    cursor: Option<CursorInput>,
    target_message_id: Option<i64>,
    limit: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CursorInput {
    created_at: i64,
    id: i64,
}

/// `messages.get`: a page of a channel's root messages, newest first
pub async fn get_messages(session: &Session, input: GetMessagesInput) -> Result<Value> {
    let limit = input.limit.unwrap_or(DEFAULT_MESSAGES_LIMIT);
    invariant(
        (1..=DEFAULT_MESSAGES_LIMIT).contains(&limit),
        "BAD_REQUEST",
        "limit must be between 1 and 100",
    )?;

    let state = session.state();
    permissions::assert_channel_access(state, input.channel_id, session.user.id).await?;

    let exists: Option<i64> = sqlx::query_scalar("SELECT id FROM channels WHERE id = ?")
        .bind(input.channel_id)
        .fetch_optional(&state.pool)
        .await?;
    invariant(exists.is_some(), "NOT_FOUND", "Channel not found")?;

    let mut target = None;

    if let Some(target_id) = input.target_message_id.filter(|id| *id != 0) {
        let row = sqlx::query(
            "SELECT created_at, parent_message_id FROM messages WHERE id = ? AND channel_id = ?",
        )
        .bind(target_id)
        .bind(input.channel_id)
        .fetch_optional(&state.pool)
        .await?;
        let Some(row) = row else {
            return Err(TrpcError::new("NOT_FOUND", "Target message not found"));
        };

        invariant(
            row.get::<Option<i64>, _>("parent_message_id").is_none(),
            "BAD_REQUEST",
            "Target message must be a root message",
        )?;
        target = Some(row.get::<i64, _>("created_at"));
    }

    let cursor = input.cursor.map(|c| Cursor {
        created_at: c.created_at,
        id: c.id,
    });

    Ok(messages::page(
        state,
        messages::Conversation::Channel(input.channel_id),
        cursor,
        limit,
        target,
    )
    .await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendMessageInput {
    content: String,
    channel_id: i64,
    #[serde(default)]
    files: Vec<String>,
    parent_message_id: Option<i64>,
    reply_to_message_id: Option<i64>,
}

/// `messages.send`. Not yet ported: plugin commands and hooks, the send rate limit, and
/// link previews (`enqueueProcessMetadata` fetches the linked pages)
pub async fn send_message(session: &Session, input: SendMessageInput) -> Result<Value> {
    invariant(
        input.content.chars().count() <= MESSAGE_MAX_LENGTH,
        "BAD_REQUEST",
        "Too big: expected string to have <=10000 characters",
    )?;
    invariant(
        input.files.len() <= STORAGE_MAX_FILES_PER_MESSAGE,
        "BAD_REQUEST",
        "Too big: expected array to have <=20 items",
    )?;

    let state = session.state();
    let pool = &state.pool;
    let user_id = session.user.id;

    permissions::needs_permission(pool, user_id, "SEND_MESSAGES").await?;
    permissions::needs_channel_permission(pool, input.channel_id, user_id, "SEND_MESSAGES").await?;

    let parent_id = input.parent_message_id.filter(|id| *id != 0);

    if let Some(parent_id) = parent_id {
        let parent =
            sqlx::query("SELECT channel_id, parent_message_id FROM messages WHERE id = ? LIMIT 1")
                .bind(parent_id)
                .fetch_optional(pool)
                .await?;
        let Some(parent) = parent else {
            return Err(TrpcError::new("NOT_FOUND", "Parent message not found."));
        };

        invariant(
            parent.get::<i64, _>("channel_id") == input.channel_id,
            "BAD_REQUEST",
            "Parent message must be in the same channel.",
        )?;
        invariant(
            parent.get::<Option<i64>, _>("parent_message_id").is_none(),
            "BAD_REQUEST",
            "Cannot reply to a thread reply. Threads are only one level deep.",
        )?;
    }

    if let Some(reply_id) = input.reply_to_message_id.filter(|id| *id != 0) {
        let channel: Option<i64> =
            sqlx::query_scalar("SELECT channel_id FROM messages WHERE id = ? LIMIT 1")
                .bind(reply_id)
                .fetch_optional(pool)
                .await?;
        let Some(channel) = channel else {
            return Err(TrpcError::new(
                "NOT_FOUND",
                "Reply target message not found.",
            ));
        };

        invariant(
            channel == input.channel_id,
            "BAD_REQUEST",
            "Reply target message must be in the same channel.",
        )?;
    }

    let settings = settings::get(state).await?;
    let is_dm = permissions::assert_dm_channel(state, input.channel_id, user_id).await?;
    let flag = |key: &str| settings.get(key).and_then(Value::as_bool) == Some(true);
    let max_files = settings
        .get("storageMaxFilesPerMessage")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .max(0);

    invariant(
        input.files.len() as i64 <= max_files,
        "BAD_REQUEST",
        &format!("You can attach at most {max_files} file(s) per message."),
    )?;

    if !input.files.is_empty() {
        permissions::needs_permission(pool, user_id, "UPLOAD_FILES").await?;
        invariant(
            flag("storageUploadEnabled"),
            "FORBIDDEN",
            "File uploads are disabled on this server",
        )?;

        if is_dm {
            invariant(
                flag("storageFileSharingInDirectMessages"),
                "FORBIDDEN",
                "File sharing in direct messages is disabled on this server",
            )?;
        }
    }

    invariant(
        !sanitize::is_empty_message(&input.content) || !input.files.is_empty(),
        "BAD_REQUEST",
        "Message cannot be empty.",
    )?;

    let content = sanitize::sanitize_message_html(&input.content);

    invariant(
        !sanitize::is_empty_message(&content) || !input.files.is_empty(),
        "BAD_REQUEST",
        "Your message only contained unsupported or removed content, so there was nothing to send.",
    )?;

    let mut file_ids = Vec::new();

    for temp_id in &input.files {
        let file = files::save_file(state, temp_id, user_id, SaveType::Message).await?;
        file_ids.push(file.get("id").and_then(Value::as_i64).unwrap_or_default());
    }

    let created_at = now_millis();
    let mut tx = pool.begin().await?;
    let message_id: i64 = sqlx::query_scalar(
        "INSERT INTO messages (channel_id, user_id, content, editable, parent_message_id,
                               reply_to_message_id, created_at)
         VALUES (?, ?, ?, 1, ?, ?, ?) RETURNING id",
    )
    .bind(input.channel_id)
    .bind(user_id)
    .bind(&content)
    .bind(parent_id)
    .bind(input.reply_to_message_id.filter(|id| *id != 0))
    .bind(created_at)
    .fetch_one(&mut *tx)
    .await?;

    for file_id in &file_ids {
        sqlx::query("INSERT INTO message_files (message_id, file_id, created_at) VALUES (?, ?, ?)")
            .bind(message_id)
            .bind(file_id)
            .bind(now_millis())
            .execute(&mut *tx)
            .await?;
    }

    tx.commit().await?;

    if let Some(parent_id) = parent_id {
        let reply = threads::Reply {
            id: message_id,
            parent_id,
            channel_id: input.channel_id,
            user_id: Some(user_id),
            content: Some(&content),
            created_at,
        };
        threads::follow_on_reply(state, &reply).await?;
    }

    publishers::publish_message(state, message_id, input.channel_id, true).await?;

    if let Some(parent_id) = parent_id {
        threads::publish_reply_count(state, parent_id, input.channel_id).await?;
    }

    crate::media_preview::enqueue(state, message_id, input.channel_id, content, None);
    Ok(Value::from(message_id))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenDirectMessageInput {
    user_id: i64,
}

/// `dms.close` (`close-direct-message.ts`): hides the conversation from the caller's
/// list until either side writes or reopens it, and marks it read
pub async fn close_direct_message(session: &Session, input: ChannelIdInput) -> Result<()> {
    let state = session.state();
    let me = session.user.id;
    let dm = sqlx::query(
        "SELECT user_one_id, user_two_id FROM direct_messages WHERE channel_id = ? LIMIT 1",
    )
    .bind(input.channel_id)
    .fetch_optional(&state.pool)
    .await?;
    let one = dm.as_ref().map(|dm| dm.get::<i64, _>("user_one_id"));
    let two = dm.as_ref().map(|dm| dm.get::<i64, _>("user_two_id"));
    invariant(
        one == Some(me) || two == Some(me),
        "NOT_FOUND",
        "Conversation not found",
    )?;

    let settings = settings::get(state).await?;
    invariant(
        settings
            .get("directMessagesEnabled")
            .and_then(Value::as_bool)
            == Some(true),
        "FORBIDDEN",
        "Direct messages are disabled on this server",
    )?;

    // `getClosedAtKey`
    let column = if one == Some(me) {
        "user_one_closed_at"
    } else {
        "user_two_closed_at"
    };
    sqlx::query(&format!(
        "UPDATE direct_messages SET {column} = ? WHERE channel_id = ?"
    ))
    .bind(now_millis())
    .bind(input.channel_id)
    .execute(&state.pool)
    .await?;

    mark_as_read(state, me, input.channel_id).await?;
    publishers::publish_dm_conversation(state, me, input.channel_id).await?;
    Ok(())
}

/// `dms.open`: the DM channel with that user, reopened for the caller or created (the
/// other side only sees it once a message arrives)
pub async fn open_direct_message(
    session: &Session,
    input: OpenDirectMessageInput,
) -> Result<Value> {
    let state = session.state();
    let pool = &state.pool;
    let me = session.user.id;
    let settings = settings::get(state).await?;

    invariant(
        settings
            .get("directMessagesEnabled")
            .and_then(Value::as_bool)
            == Some(true),
        "FORBIDDEN",
        "Direct messages are disabled on this server",
    )?;
    invariant(
        input.user_id != me,
        "BAD_REQUEST",
        "Cannot create a direct message with yourself",
    )?;

    let banned: Option<i64> = sqlx::query_scalar("SELECT banned FROM users WHERE id = ? LIMIT 1")
        .bind(input.user_id)
        .fetch_optional(pool)
        .await?;
    invariant(
        banned == Some(0) && !crate::db::system_user::is(pool, input.user_id).await?,
        "NOT_FOUND",
        "User not found",
    )?;

    let (one, two) = if me < input.user_id {
        (me, input.user_id)
    } else {
        (input.user_id, me)
    };
    let closed_column = |user: i64| {
        if user == one {
            "user_one_closed_at"
        } else {
            "user_two_closed_at"
        }
    };

    let find = || {
        sqlx::query(
            "SELECT * FROM direct_messages WHERE user_one_id = ? AND user_two_id = ? LIMIT 1",
        )
        .bind(one)
        .bind(two)
        .fetch_optional(pool)
    };

    if let Some(existing) = find().await? {
        let channel_id: i64 = existing.get("channel_id");
        let mine = closed_column(me);

        if existing.get::<Option<i64>, _>(mine).is_some() {
            sqlx::query(&format!(
                "UPDATE direct_messages SET {mine} = NULL WHERE channel_id = ?"
            ))
            .bind(channel_id)
            .execute(pool)
            .await?;
            publishers::publish_dm_conversation(state, me, channel_id).await?;
        }

        return Ok(json!({ "channelId": channel_id }));
    }

    let now = now_millis();
    let created = async {
        let mut tx = pool.begin().await?;
        // a voice channel, to allow private calls in the future
        let channel = sqlx::query(
            "INSERT INTO channels (type, name, topic, private, is_dm_channel, position, category_id, created_at)
             VALUES ('VOICE', ?, NULL, 1, 1, 0, NULL, ?) RETURNING *",
        )
        .bind(format!("DM - {me}:{}", input.user_id))
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
        let channel_id: i64 = channel.get("id");

        sqlx::query(&format!(
            "INSERT INTO direct_messages (channel_id, user_one_id, user_two_id, {}, created_at)
             VALUES (?, ?, ?, ?, ?)",
            closed_column(input.user_id)
        ))
        .bind(channel_id)
        .bind(one)
        .bind(two)
        .bind(now)
        .bind(now)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok::<_, sqlx::Error>(schema::row("channels", &channel))
    }
    .await;

    let channel = match created {
        Ok(channel) => channel,
        Err(error) => {
            // the other side opened it at the same moment
            return match find().await? {
                Some(raced) => Ok(json!({ "channelId": raced.get::<i64, _>("channel_id") })),
                None => Err(error.into()),
            };
        }
    };

    let channel_id = channel
        .get("id")
        .and_then(Value::as_i64)
        .unwrap_or_default();
    let participants = vec![one, two];

    state.pubsub.publish_for(
        participants.clone(),
        events::CHANNEL_CREATE,
        Value::Object(channel),
    );

    for user in &participants {
        publishers::publish_dm_conversation(state, *user, channel_id).await?;
    }

    publishers::publish_channel_permissions(state, &participants).await?;

    Ok(json!({ "channelId": channel_id }))
}

/// one settable setting: its group (storage settings need `MANAGE_STORAGE`, general ones
/// `MANAGE_SETTINGS`) and validation, from `update-settings.ts`
enum Rule {
    Bool,
    Number {
        min: f64,
        max: f64,
        int: bool,
    },
    Text {
        min: usize,
        max: usize,
        nullable: bool,
    },
    Choice(&'static [&'static str]),
}

const MAX: f64 = f64::MAX;

const STORAGE_SETTINGS: &[(&str, Rule)] = &[
    ("storageUploadEnabled", Rule::Bool),
    ("storageFileSharingInDirectMessages", Rule::Bool),
    (
        "storageQuota",
        Rule::Number {
            min: 0.0,
            max: MAX,
            int: false,
        },
    ),
    (
        "storageUploadMaxFileSize",
        Rule::Number {
            min: 0.0,
            max: MAX,
            int: false,
        },
    ),
    (
        "storageMaxAvatarSize",
        Rule::Number {
            min: 0.0,
            max: MAX,
            int: false,
        },
    ),
    (
        "storageMaxBannerSize",
        Rule::Number {
            min: 0.0,
            max: MAX,
            int: false,
        },
    ),
    (
        "storageMaxFilesPerMessage",
        Rule::Number {
            min: 0.0,
            max: 20.0,
            int: true,
        },
    ),
    (
        "storageSpaceQuotaByUser",
        Rule::Number {
            min: 0.0,
            max: MAX,
            int: false,
        },
    ),
    (
        "storageOverflowAction",
        Rule::Choice(&["delete", "prevent"]),
    ),
    (
        "storageSignedUrlsTtlSeconds",
        Rule::Number {
            min: 1.0,
            max: 86_400.0,
            int: true,
        },
    ),
    ("storageSignedUrlsIncludeAssets", Rule::Bool),
    ("storageImageOptimizationEnabled", Rule::Bool),
    (
        "storageImageOptimizationQuality",
        Rule::Number {
            min: 1.0,
            max: 100.0,
            int: true,
        },
    ),
    ("storageMediaProxyEnabled", Rule::Bool),
    (
        "storageMediaProxyMaxSize",
        Rule::Number {
            min: 1048576.0,
            max: 2147483648.0,
            int: true,
        },
    ),
    (
        "storageMediaProxyTimeoutSeconds",
        Rule::Number {
            min: 1.0,
            max: 60.0,
            int: true,
        },
    ),
    (
        "storageMediaProxyCacheSeconds",
        Rule::Number {
            min: 0.0,
            max: 604800.0,
            int: true,
        },
    ),
    (
        "storageMediaProxyMaxRedirects",
        Rule::Number {
            min: 0.0,
            max: 10.0,
            int: true,
        },
    ),
];

const GENERAL_SETTINGS: &[(&str, Rule)] = &[
    (
        "name",
        Rule::Text {
            min: 2,
            max: 24,
            nullable: false,
        },
    ),
    (
        "description",
        Rule::Text {
            min: 0,
            max: 128,
            nullable: false,
        },
    ),
    (
        "password",
        Rule::Text {
            min: 1,
            max: 32,
            nullable: true,
        },
    ),
    ("onlyAskForPasswordOnFirstJoin", Rule::Bool),
    ("allowNewUsers", Rule::Bool),
    ("directMessagesEnabled", Rule::Bool),
    ("enablePlugins", Rule::Bool),
    ("webRtcSimulcastEnabled", Rule::Bool),
    ("enableSearch", Rule::Bool),
    ("enableLinkPreviews", Rule::Bool),
    ("metricsEnabled", Rule::Bool),
    ("showWelcomeDialog", Rule::Bool),
    ("serverWizardCompleted", Rule::Bool),
];

/// a setting as written in `config.ini` (`settings_file.rs`): the text read as the
/// setting's type and checked as an admin panel change is
pub(crate) fn parse_setting(key: &str, text: &str) -> std::result::Result<Value, String> {
    let rule = STORAGE_SETTINGS
        .iter()
        .chain(GENERAL_SETTINGS)
        .find(|(k, _)| *k == key)
        .map(|(_, rule)| rule)
        .ok_or_else(|| format!("{key}: unknown setting"))?;
    let value = match rule {
        Rule::Bool => match text.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => Value::Bool(true),
            "false" | "0" | "no" | "off" => Value::Bool(false),
            _ => return Err(format!("{key}: expected true or false")),
        },
        Rule::Number { .. } => {
            let number: f64 = text
                .trim()
                .parse()
                .map_err(|_| format!("{key}: expected a number"))?;
            // whole numbers as integers, as the database and JavaScript keep them
            if number.fract() == 0.0 && number.abs() < 9_007_199_254_740_992.0 {
                json!(number as i64)
            } else {
                json!(number)
            }
        }
        Rule::Text { .. } | Rule::Choice(_) => Value::String(text.to_owned()),
    };
    check(key, rule, &value).map_err(|error| error.message)?;
    Ok(value)
}

fn check(key: &str, rule: &Rule, value: &Value) -> Result<()> {
    let bad = |message: String| Err(TrpcError::new("BAD_REQUEST", &format!("{key}: {message}")));

    match (rule, value) {
        (Rule::Bool, Value::Bool(_)) => Ok(()),
        (Rule::Number { min, max, int }, Value::Number(number)) => {
            let n = number.as_f64().unwrap_or(f64::NAN);

            if *int && n.fract() != 0.0 {
                bad("expected int".into())
            } else if n < *min || n > *max {
                bad(format!("expected a number between {min} and {max}"))
            } else {
                Ok(())
            }
        }
        (Rule::Text { nullable: true, .. }, Value::Null) => Ok(()),
        (Rule::Text { min, max, .. }, Value::String(text)) => {
            let length = text.chars().count();

            if length < *min || length > *max {
                bad(format!("expected between {min} and {max} characters"))
            } else {
                Ok(())
            }
        }
        (Rule::Choice(options), Value::String(text)) if options.contains(&text.as_str()) => Ok(()),
        _ => bad("invalid input".into()),
    }
}

/// `others.updateSettings`: any subset of the settings, each group behind its permission
pub async fn update_settings(session: &Session, input: Option<Value>) -> Result<()> {
    let Some(Value::Object(input)) = input else {
        return Err(TrpcError::new(
            "BAD_REQUEST",
            "Invalid input: expected object",
        ));
    };

    // unknown keys are dropped, as zod's object schema does
    let mut values: Map<String, Value> = Map::new();
    let (mut storage, mut general) = (false, false);

    for (key, value) in input {
        let rule = STORAGE_SETTINGS
            .iter()
            .map(|(k, r)| (k, r, true))
            .chain(GENERAL_SETTINGS.iter().map(|(k, r)| (k, r, false)))
            .find(|(k, _, _)| **k == key);

        if let Some((_, rule, is_storage)) = rule {
            check(&key, rule, &value)?;
            storage |= is_storage;
            general |= !is_storage;
            values.insert(key, value);
        }
    }

    invariant(!values.is_empty(), "BAD_REQUEST", "Nothing to update.")?;

    let state = session.state();

    if storage {
        permissions::needs_permission(&state.pool, session.user.id, "MANAGE_STORAGE").await?;
    }
    if general {
        permissions::needs_permission(&state.pool, session.user.id, "MANAGE_SETTINGS").await?;
    }

    update_settings_row(state, &values).await?;
    state.settings_file.write_back(&values);

    if values.contains_key("enablePlugins") {
        tracing::warn!("plugins are not supported by this server yet; the setting is stored only");
    }

    publishers::publish_settings(state).await?;

    // the join password stays out of the log
    let mut logged = values;
    logged.remove("password");
    state.activity.log(
        "EDIT_SERVER_SETTINGS",
        Some(session.user.id),
        json!({ "values": logged }),
    );
    Ok(())
}

/// `updateSettings` (`db/mutations/server.ts`): camelCase keys to columns through the
/// schema, booleans stored as 0/1
pub(crate) async fn update_settings_row(
    state: &crate::state::AppState,
    values: &Map<String, Value>,
) -> Result<()> {
    let columns = schema::columns("settings");
    let mut assignments = Vec::new();
    let mut binds: Vec<Value> = Vec::new();

    for (key, value) in values {
        let Some(column) = columns.iter().find(|c| c.key == *key) else {
            continue;
        };

        assignments.push(format!("\"{}\" = ?", column.column));
        binds.push(value.clone());
    }

    if assignments.is_empty() {
        return Ok(());
    }

    let sql = format!(
        "UPDATE settings SET {} WHERE name IS NOT NULL",
        assignments.join(", ")
    );
    let mut query = sqlx::query(&sql);

    for value in binds {
        query = match value {
            Value::Bool(b) => query.bind(i64::from(b)),
            Value::Number(n) if n.is_i64() => query.bind(n.as_i64()),
            Value::Number(n) => query.bind(n.as_f64()),
            Value::String(s) => query.bind(s),
            _ => query.bind(Option::<String>::None),
        };
    }

    query.execute(&state.pool).await?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeLogoInput {
    file_id: Option<String>,
}

/// `others.changeLogo`: an uploaded image becomes the logo, or no file clears it
pub async fn change_logo(session: &Session, input: ChangeLogoInput) -> Result<()> {
    let state = session.state();
    permissions::needs_permission(&state.pool, session.user.id, "MANAGE_SETTINGS").await?;

    let previous: Option<i64> = sqlx::query_scalar("SELECT logo_id FROM settings LIMIT 1")
        .fetch_one(&state.pool)
        .await?;
    let next = files::save_replacement_image(
        state,
        session.user.id,
        SaveType::ServerLogo,
        input.file_id.as_deref(),
    )
    .await?;

    sqlx::query("UPDATE settings SET logo_id = ? WHERE name IS NOT NULL")
        .bind(next)
        .execute(&state.pool)
        .await?;

    if let Some(previous) = previous {
        files::remove_file(state, previous).await?;
    }

    publishers::publish_settings(state).await?;
    Ok(())
}

/// `loadMessageForWrite`: the message, after checking the caller can see its channel
pub(super) struct MessageForWrite {
    pub(super) id: i64,
    pub(super) user_id: Option<i64>,
    pub(super) channel_id: i64,
    pub(super) parent_id: Option<i64>,
    pub(super) editable: bool,
    pub(super) pinned: bool,
}

async fn load_message_for_write(session: &Session, message_id: i64) -> Result<MessageForWrite> {
    let state = session.state();
    let row = sqlx::query(
        "SELECT id, user_id, channel_id, parent_message_id, editable, pinned FROM messages WHERE id = ? LIMIT 1",
    )
    .bind(message_id)
    .fetch_optional(&state.pool)
    .await?;
    let Some(row) = row else {
        return Err(TrpcError::new("NOT_FOUND", "Message not found"));
    };

    let message = MessageForWrite {
        id: row.get("id"),
        user_id: row.get("user_id"),
        channel_id: row.get("channel_id"),
        parent_id: row.get("parent_message_id"),
        editable: row.get::<Option<i64>, _>("editable").unwrap_or(0) != 0,
        pinned: row.get::<Option<i64>, _>("pinned").unwrap_or(0) != 0,
    };

    permissions::assert_channel_access(state, message.channel_id, session.user.id).await?;
    Ok(message)
}

/// `assertCanModifyMessage`: the author, or someone who manages messages
pub(super) async fn assert_can_modify(
    session: &Session,
    message: &MessageForWrite,
    action: &str,
) -> Result<()> {
    let allowed = message.user_id == Some(session.user.id)
        || permissions::user_can(&session.state().pool, session.user.id, "MANAGE_MESSAGES").await?;

    invariant(
        allowed,
        "FORBIDDEN",
        &format!("You do not have permission to {action}"),
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageIdInput {
    message_id: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditMessageInput {
    message_id: i64,
    content: String,
}

/// `messages.edit`
pub async fn edit_message(session: &Session, input: EditMessageInput) -> Result<()> {
    invariant(
        input.content.chars().count() <= MESSAGE_MAX_LENGTH,
        "BAD_REQUEST",
        "Too big: expected string to have <=10000 characters",
    )?;

    let state = session.state();
    let message = load_message_for_write(session, input.message_id).await?;

    invariant(
        message.editable,
        "FORBIDDEN",
        "This message is not editable",
    )?;
    assert_can_modify(session, &message, "edit this message").await?;
    invariant(
        !sanitize::is_empty_message(&input.content),
        "BAD_REQUEST",
        "Message cannot be empty.",
    )?;

    let content = sanitize::sanitize_message_html(&input.content);

    invariant(
        !sanitize::is_empty_message(&content),
        "BAD_REQUEST",
        "Your message only contained unsupported or removed content, so there was nothing to send.",
    )?;

    let edited_at = now_millis();

    sqlx::query("UPDATE messages SET content = ?, updated_at = ?, edited_at = ?, edited_by = ? WHERE id = ?")
        .bind(&content)
        .bind(edited_at)
        .bind(edited_at)
        .bind(session.user.id)
        .bind(message.id)
        .execute(&state.pool)
        .await?;

    if let Some(parent_id) = message.parent_id {
        let reply = threads::Reply {
            id: message.id,
            parent_id,
            channel_id: message.channel_id,
            user_id: message.user_id,
            content: Some(&content),
            created_at: edited_at,
        };
        threads::follow_on_edit(state, &reply).await?;
    }

    publishers::publish_message(state, message.id, message.channel_id, false).await?;
    crate::media_preview::enqueue(
        state,
        message.id,
        message.channel_id,
        content,
        Some(edited_at),
    );
    Ok(())
}

/// `messages.delete` (`deleteMessage`): the message, its attachments, and the events
pub async fn delete_message(session: &Session, input: MessageIdInput) -> Result<()> {
    let state = session.state();
    let message = load_message_for_write(session, input.message_id).await?;

    assert_can_modify(session, &message, "delete this message").await?;
    remove_message(state, &message).await
}

/// `deleteMessage` (`db/mutations/messages.ts`): the message, its attachments, and the
/// events
pub(super) async fn remove_message(
    state: &crate::state::AppState,
    message: &MessageForWrite,
) -> Result<()> {
    let mut tx = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    let file_ids: Vec<i64> =
        sqlx::query_scalar("SELECT file_id FROM message_files WHERE message_id = ?")
            .bind(message.id)
            .fetch_all(&mut *tx)
            .await?;

    let removed = sqlx::query("DELETE FROM messages WHERE id = ?")
        .bind(message.id)
        .execute(&mut *tx)
        .await?;

    for file_id in file_ids {
        files::retire_attachment(&mut tx, file_id).await?;
    }
    tx.commit().await?;
    state.account_file_cleanup.notify_one();
    if removed.rows_affected() == 0 {
        return Ok(());
    }
    publish_message_deleted(state, message).await
}

pub(super) async fn publish_message_deleted(
    state: &crate::state::AppState,
    message: &MessageForWrite,
) -> Result<()> {
    let audience =
        permissions::affected_online_user_ids(state, message.channel_id, "VIEW_CHANNEL").await?;
    state.pubsub.publish_for(
        audience,
        events::MESSAGE_DELETE,
        json!({ "messageId": message.id, "channelId": message.channel_id, "parentMessageId": message.parent_id }),
    );

    if let Some(parent_id) = message.parent_id {
        threads::publish_reply_count(state, parent_id, message.channel_id).await?;
        // a deleted reply may have been unread, or the mention that made a badge red
        threads::refresh_followers(state, parent_id, message.channel_id).await?;
    }

    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReactionInput {
    message_id: i64,
    emoji: String,
}

/// `resolveKnownEmojiFileId`: a server emoji (answering its file), a standard emoji
/// character, or a standard emoji shortcode
pub(super) async fn resolve_known_emoji(
    executor: impl sqlx::SqliteExecutor<'_>,
    emoji: &str,
) -> Result<Option<i64>> {
    let file_id: Option<i64> = sqlx::query_scalar("SELECT file_id FROM emojis WHERE name = ?")
        .bind(emoji)
        .fetch_optional(executor)
        .await?;

    invariant(
        file_id.is_some() || EMOJI_CHARACTER.is_match(emoji) || EMOJI_SHORTCODE.is_match(emoji),
        "BAD_REQUEST",
        "Unknown emoji",
    )?;

    Ok(file_id)
}

static EMOJI_CHARACTER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"^(?:\p{Extended_Pictographic}|\p{Emoji_Component})+$").unwrap()
});
static EMOJI_SHORTCODE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"^[a-z0-9_+-]+$").unwrap());

/// `messages.toggleReaction`: replace the caller's reaction, or remove it if unchanged.
pub async fn toggle_reaction(session: &Session, input: ReactionInput) -> Result<()> {
    let length = input.emoji.encode_utf16().count();
    invariant(
        (1..=32).contains(&length),
        "BAD_REQUEST",
        "emoji must be 1 to 32 characters",
    )?;

    let state = session.state();
    let pool = &state.pool;
    let user_id = session.user.id;

    permissions::needs_permission(pool, user_id, "REACT_TO_MESSAGES").await?;
    let message = load_message_for_write(session, input.message_id).await?;

    let _updates = state.lock_reactions(message.id).await;
    write_reaction(pool, message.id, user_id, &input.emoji).await?;
    publishers::publish_message(state, message.id, message.channel_id, false).await?;
    Ok(())
}

async fn write_reaction(
    pool: &sqlx::SqlitePool,
    message_id: i64,
    user_id: i64,
    emoji: &str,
) -> Result<()> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let removed = sqlx::query(
        "DELETE FROM message_reactions WHERE message_id = ? AND user_id = ? AND emoji = ?",
    )
    .bind(message_id)
    .bind(user_id)
    .bind(emoji)
    .execute(&mut *tx)
    .await?;

    if removed.rows_affected() == 0 {
        let file_id = resolve_known_emoji(&mut *tx, emoji).await?;
        sqlx::query(
            "INSERT INTO message_reactions (message_id, user_id, emoji, file_id, created_at)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT (message_id, user_id) DO UPDATE
               SET emoji = excluded.emoji, file_id = excluded.file_id, created_at = excluded.created_at",
        )
        .bind(message_id)
        .bind(user_id)
        .bind(emoji)
        .bind(file_id)
        .bind(now_millis())
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod reaction_tests {
    use super::*;

    async fn fixture() -> sqlx::SqlitePool {
        let pool = crate::db::memory().await;
        sqlx::raw_sql(
            "INSERT INTO users (id, identity, name, password, created_at, last_login_at)
             VALUES (90, 'one', 'One', 'unused', 0, 0),
                    (91, 'two', 'Two', 'unused', 0, 0);
             INSERT INTO channels (id, type, name, private, position, created_at, is_dm_channel)
             VALUES (90, 'TEXT', 'Chat', 0, 0, 0, 0);
             INSERT INTO messages (id, channel_id, content, user_id, created_at)
             VALUES (90, 90, 'reaction target', 90, 0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool
    }

    #[tokio::test]
    async fn reactions_replace_and_toggle_per_member() {
        let pool = fixture().await;
        write_reaction(&pool, 90, 90, "👍").await.unwrap();
        write_reaction(&pool, 90, 91, "👍").await.unwrap();
        write_reaction(&pool, 90, 90, "🎉").await.unwrap();
        assert!(
            write_reaction(&pool, 90, 90, "invalid reaction")
                .await
                .is_err()
        );

        let reactions = || {
            sqlx::query_as::<_, (i64, String)>(
                "SELECT user_id, emoji FROM message_reactions WHERE message_id = 90 ORDER BY user_id",
            )
            .fetch_all(&pool)
        };
        assert_eq!(
            reactions().await.unwrap(),
            [(90, "🎉".into()), (91, "👍".into())]
        );
        write_reaction(&pool, 90, 90, "🎉").await.unwrap();
        assert_eq!(reactions().await.unwrap(), [(91, "👍".into())]);

        let (first, second) = tokio::join!(
            write_reaction(&pool, 90, 90, "👍"),
            write_reaction(&pool, 90, 90, "🎉"),
        );
        first.unwrap();
        second.unwrap();
        assert_eq!(reactions().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn reaction_migration_retains_newest_member_and_all_app_reactions() {
        let pool = fixture().await;
        sqlx::raw_sql(
            "DROP INDEX reaction_message_user_unique_idx;
             INSERT INTO message_reactions (message_id, user_id, plugin_id, emoji, created_at)
             VALUES (90, 90, NULL, '👍', 1), (90, 90, NULL, '🎉', 2),
                    (90, 90, NULL, '🔥', 2), (90, 91, NULL, '👍', 1),
                    (90, NULL, 'test-app', '👍', 1), (90, NULL, 'test-app', '🎉', 2);",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::raw_sql(include_str!(
            "../../migrations/0048_one_reaction_per_member.sql"
        ))
        .execute(&pool)
        .await
        .unwrap();

        let rows: Vec<(Option<i64>, String)> = sqlx::query_as(
            "SELECT user_id, emoji FROM message_reactions WHERE message_id = 90 ORDER BY rowid",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            rows,
            [
                (Some(90), "🔥".into()),
                (Some(91), "👍".into()),
                (None, "👍".into()),
                (None, "🎉".into())
            ]
        );
    }
}

/// `messages.togglePin` (`setMessagePinned`)
pub async fn toggle_pin(session: &Session, input: MessageIdInput) -> Result<()> {
    let state = session.state();
    permissions::needs_permission(&state.pool, session.user.id, "PIN_MESSAGES").await?;

    let message = load_message_for_write(session, input.message_id).await?;
    invariant(
        message.parent_id.is_none(),
        "BAD_REQUEST",
        "Cannot pin a thread message",
    )?;

    let pinned = !message.pinned;
    let now = now_millis();

    sqlx::query(
        "UPDATE messages SET pinned = ?, pinned_at = ?, pinned_by = ?, updated_at = ? WHERE id = ?",
    )
    .bind(pinned)
    .bind(pinned.then_some(now))
    .bind(pinned.then_some(session.user.id))
    .bind(now)
    .bind(message.id)
    .execute(&state.pool)
    .await?;

    publishers::publish_message(state, message.id, message.channel_id, false).await?;
    state.activity.log(
        "TOGGLED_MESSAGE_PIN",
        Some(session.user.id),
        json!({
            "messageId": message.id,
            "channelId": message.channel_id,
            "pinned": pinned,
            "pinnedBy": session.user.id,
        }),
    );
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypingInput {
    channel_id: i64,
    parent_message_id: Option<i64>,
}

/// `messages.signalTyping`. Not ported: its own rate limit
pub async fn signal_typing(session: &Session, input: TypingInput) -> Result<()> {
    let state = session.state();
    let user_id = session.user.id;

    permissions::assert_dm_channel(state, input.channel_id, user_id).await?;
    permissions::needs_permission(&state.pool, user_id, "SEND_MESSAGES").await?;
    permissions::needs_channel_permission(&state.pool, input.channel_id, user_id, "SEND_MESSAGES")
        .await?;

    let audience =
        permissions::affected_online_user_ids(state, input.channel_id, "VIEW_CHANNEL").await?;
    let mut payload = json!({ "channelId": input.channel_id, "userId": user_id });

    // `undefined` in the reference, which leaves the key out
    if let Some(parent) = input.parent_message_id {
        payload["parentMessageId"] = Value::from(parent);
    }

    state
        .pubsub
        .publish_for(audience, events::MESSAGE_TYPING, payload);
    Ok(())
}

/// `messages.getOne`
pub async fn get_message(session: &Session, input: MessageIdInput) -> Result<Value> {
    let state = session.state();
    let Some(message) = messages::get_message(state, input.message_id).await? else {
        return Err(TrpcError::new("NOT_FOUND", "Message not found"));
    };

    let channel_id = message
        .get("channelId")
        .and_then(Value::as_i64)
        .unwrap_or_default();
    permissions::assert_channel_access(state, channel_id, session.user.id).await?;
    Ok(message)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelIdInput {
    channel_id: i64,
}

/// `messages.getPinned`: newest first, without thread summaries
pub async fn get_pinned(session: &Session, input: ChannelIdInput) -> Result<Value> {
    let state = session.state();
    permissions::assert_channel_access(state, input.channel_id, session.user.id).await?;

    let rows = sqlx::query(
        "SELECT * FROM messages WHERE channel_id = ? AND pinned = 1 ORDER BY created_at DESC",
    )
    .bind(input.channel_id)
    .fetch_all(&state.pool)
    .await?;
    let rows = rows
        .iter()
        .map(|row| schema::row("messages", row))
        .collect();
    let joined = messages::join_relations(state, rows).await?;

    Ok(Value::Array(
        joined.into_iter().map(Value::Object).collect(),
    ))
}

/// `loadThreadParent`: a root message the caller can see
async fn load_thread_parent(session: &Session, parent_id: i64) -> Result<(i64, i64)> {
    let state = session.state();
    let row = sqlx::query(
        "SELECT channel_id, parent_message_id, created_at FROM messages WHERE id = ? LIMIT 1",
    )
    .bind(parent_id)
    .fetch_optional(&state.pool)
    .await?;
    let Some(row) = row else {
        return Err(TrpcError::new("NOT_FOUND", "Parent message not found"));
    };

    let channel_id: i64 = row.get("channel_id");
    permissions::assert_channel_access(state, channel_id, session.user.id).await?;
    invariant(
        row.get::<Option<i64>, _>("parent_message_id").is_none(),
        "BAD_REQUEST",
        "Cannot get thread for a reply message",
    )?;

    Ok((channel_id, row.get("created_at")))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetThreadInput {
    parent_message_id: i64,
    cursor: Option<CursorInput>,
    target_message_id: Option<i64>,
    limit: Option<i64>,
}

/// `messages.getThread`: a page of one thread's replies, newest first
pub async fn get_thread(session: &Session, input: GetThreadInput) -> Result<Value> {
    let limit = input.limit.unwrap_or(DEFAULT_MESSAGES_LIMIT);
    invariant(
        (1..=DEFAULT_MESSAGES_LIMIT).contains(&limit),
        "BAD_REQUEST",
        "limit must be between 1 and 100",
    )?;

    let state = session.state();
    load_thread_parent(session, input.parent_message_id).await?;

    let mut target = None;

    if let Some(target_id) = input.target_message_id.filter(|id| *id != 0) {
        let created: Option<i64> = sqlx::query_scalar(
            "SELECT created_at FROM messages WHERE id = ? AND parent_message_id = ?",
        )
        .bind(target_id)
        .bind(input.parent_message_id)
        .fetch_optional(&state.pool)
        .await?;
        let Some(created) = created else {
            return Err(TrpcError::new("NOT_FOUND", "Target message not found"));
        };
        target = Some(created);
    }

    let cursor = input.cursor.map(|c| Cursor {
        created_at: c.created_at,
        id: c.id,
    });
    let conversation = messages::Conversation::Thread(input.parent_message_id);

    Ok(messages::page(state, conversation, cursor, limit, target).await?)
}

/// `channels.markAsRead` (`markChannelAsRead`)
pub async fn mark_channel_as_read(session: &Session, input: ChannelIdInput) -> Result<()> {
    let state = session.state();
    let user_id = session.user.id;
    permissions::assert_channel_access(state, input.channel_id, user_id).await?;
    mark_as_read(state, user_id, input.channel_id).await
}

/// `markChannelAsRead` (`helpers/mark-channel-as-read.ts`)
pub(super) async fn mark_as_read(
    state: &crate::state::AppState,
    user_id: i64,
    channel_id: i64,
) -> Result<()> {
    let newest: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM messages WHERE channel_id = ? AND parent_message_id IS NULL ORDER BY id DESC LIMIT 1",
    )
    .bind(channel_id)
    .fetch_optional(&state.pool)
    .await?;
    let Some(newest) = newest else {
        return Ok(());
    };

    sqlx::query(
        "INSERT INTO channel_read_states (channel_id, user_id, last_read_message_id, last_read_at)
         VALUES (?, ?, ?, ?)
         ON CONFLICT (user_id, channel_id)
         DO UPDATE SET last_read_message_id = excluded.last_read_message_id, last_read_at = excluded.last_read_at",
    )
    .bind(channel_id)
    .bind(user_id)
    .bind(newest)
    .bind(now_millis())
    .execute(&state.pool)
    .await?;

    let states = crate::queries::get_channels_read_states_for_user(&state.pool, user_id).await?;
    let count = states
        .get(channel_id.to_string())
        .and_then(Value::as_i64)
        .unwrap_or(0);

    state.pubsub.publish_for(
        vec![user_id],
        events::CHANNEL_READ_STATES_UPDATE,
        json!({ "channelId": channel_id, "count": count }),
    );
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FollowedInput {
    cursor: Option<CursorInput>,
    limit: Option<i64>,
}

/// `threads.getFollowed`
pub async fn get_followed_threads(session: &Session, input: FollowedInput) -> Result<Value> {
    let limit = input.limit.unwrap_or(200);
    invariant(
        (1..=200).contains(&limit),
        "BAD_REQUEST",
        "limit must be between 1 and 200",
    )?;

    let state = session.state();
    let channels = crate::queries::get_channels_for_user(&state.pool, session.user.id).await?;
    let ids: Vec<i64> = channels
        .iter()
        .filter_map(|c| c.get("id").and_then(Value::as_i64))
        .collect();
    let cursor = input.cursor.map(|c| Cursor {
        created_at: c.created_at,
        id: c.id,
    });

    Ok(threads::followed_page(state, session.user.id, &ids, cursor, limit).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetFollowInput {
    parent_message_id: i64,
    follow: bool,
}

/// `threads.setFollow`
pub async fn set_thread_follow(session: &Session, input: SetFollowInput) -> Result<()> {
    let state = session.state();
    let user_id = session.user.id;
    let parent_id = input.parent_message_id;
    let (channel_id, parent_created) = load_thread_parent(session, parent_id).await?;

    if input.follow {
        let latest = threads::latest_reply(state, parent_id).await?;

        sqlx::query(
            "INSERT INTO thread_followers (user_id, parent_message_id, last_read_message_id, last_reply_at, created_at)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT (user_id, parent_message_id)
             DO UPDATE SET last_read_message_id = excluded.last_read_message_id, has_unread_mention = 0",
        )
        .bind(user_id)
        .bind(parent_id)
        .bind(latest.map(|(id, _)| id))
        .bind(latest.map_or(parent_created, |(_, at)| at))
        .bind(now_millis())
        .execute(&state.pool)
        .await?;
    } else {
        sqlx::query("DELETE FROM thread_followers WHERE user_id = ? AND parent_message_id = ?")
            .bind(user_id)
            .bind(parent_id)
            .execute(&state.pool)
            .await?;
    }

    let thread = if input.follow {
        threads::followed_thread(state, user_id, parent_id).await?
    } else {
        Value::Null
    };

    state.pubsub.publish_for(
        vec![user_id],
        events::THREAD_FOLLOW_UPDATE,
        json!({ "parentMessageId": parent_id, "channelId": channel_id, "unreadCount": 0, "hasUnreadMention": false, "thread": thread }),
    );
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParentInput {
    parent_message_id: i64,
}

/// `threads.markAsRead`
pub async fn mark_thread_as_read(session: &Session, input: ParentInput) -> Result<()> {
    let state = session.state();
    let user_id = session.user.id;
    let parent_id = input.parent_message_id;
    let (channel_id, _) = load_thread_parent(session, parent_id).await?;

    let Some((latest, _)) = threads::latest_reply(state, parent_id).await? else {
        return Ok(());
    };

    let updated = sqlx::query(
        "UPDATE thread_followers SET last_read_message_id = ?, has_unread_mention = 0
         WHERE user_id = ? AND parent_message_id = ?",
    )
    .bind(latest)
    .bind(user_id)
    .bind(parent_id)
    .execute(&state.pool)
    .await?;

    if updated.rows_affected() == 0 {
        return Ok(());
    }

    let thread = threads::followed_thread(state, user_id, parent_id).await?;

    state.pubsub.publish_for(
        vec![user_id],
        events::THREAD_FOLLOW_UPDATE,
        json!({ "parentMessageId": parent_id, "channelId": channel_id, "unreadCount": 0, "hasUnreadMention": false, "thread": thread }),
    );
    Ok(())
}
