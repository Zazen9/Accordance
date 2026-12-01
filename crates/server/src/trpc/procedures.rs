//! Procedures ported in S2 so far, each after its reference file
//! (`routers/<domain>/<file>.ts`), with the reference's check order: permission,
//! existence, channel access, settings gates, then the write.

use super::{Session, TrpcError, error::invariant};
use crate::{
    db::now_millis,
    files::{self, SaveType},
    messages::{self, Cursor, DEFAULT_MESSAGES_LIMIT},
    permissions, publishers, sanitize, schema, settings,
    state::events,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sqlx::Row;

type Result<T> = std::result::Result<T, TrpcError>;

const MESSAGE_MAX_LENGTH: usize = 10_000;
const STORAGE_MAX_FILES_PER_MESSAGE: usize = 20;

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

    Ok(messages::channel_page(state, input.channel_id, cursor, limit, target).await?)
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

/// `messages.send`. Not yet ported: thread replies (`parentMessageId`, with following
/// and mentions), plugin commands and hooks, the send rate limit, and link previews
/// (`enqueueProcessMetadata` fetches the linked pages)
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
    invariant(
        input.parent_message_id.is_none(),
        "BAD_REQUEST",
        "Thread replies are not supported by this server yet.",
    )?;

    let state = session.state();
    let pool = &state.pool;
    let user_id = session.user.id;

    permissions::needs_permission(pool, user_id, "SEND_MESSAGES").await?;
    permissions::needs_channel_permission(pool, input.channel_id, user_id, "SEND_MESSAGES").await?;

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

    let mut tx = pool.begin().await?;
    let message_id: i64 = sqlx::query_scalar(
        "INSERT INTO messages (channel_id, user_id, content, editable, parent_message_id,
                               reply_to_message_id, created_at)
         VALUES (?, ?, ?, 1, NULL, ?, ?) RETURNING id",
    )
    .bind(input.channel_id)
    .bind(user_id)
    .bind(&content)
    .bind(input.reply_to_message_id.filter(|id| *id != 0))
    .bind(now_millis())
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

    publishers::publish_message(state, message_id, input.channel_id, true).await?;

    Ok(Value::from(message_id))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenDirectMessageInput {
    user_id: i64,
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
    invariant(banned == Some(0), "NOT_FOUND", "User not found")?;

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
    ("storageSignedUrlsEnabled", Rule::Bool),
    (
        "storageSignedUrlsTtlSeconds",
        Rule::Number {
            min: 0.0,
            max: MAX,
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

    if values.contains_key("enablePlugins") {
        tracing::warn!("plugins are not supported by this server yet; the setting is stored only");
    }

    publishers::publish_settings(state).await?;
    Ok(())
}

/// `updateSettings` (`db/mutations/server.ts`): camelCase keys to columns through the
/// schema, booleans stored as 0/1
async fn update_settings_row(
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
