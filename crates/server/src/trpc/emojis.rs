//! Server emojis (`routers/emojis`, `helpers/emojis.ts`): uploads saved as emoji
//! files under unique names, renames, deletes, and a catalog for message reactions.
//! Management needs `MANAGE_EMOJIS`; the reaction catalog needs `REACT_TO_MESSAGES`.

use super::{
    Session, TrpcError,
    validation::{positive_id, size_error_at, string_length, string_length_at},
};
use crate::{
    db::now_millis,
    files::{self, SaveType},
    permissions, queries, settings,
    state::{AppState, events},
};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::LazyLock;

type Result<T> = std::result::Result<T, TrpcError>;

const MAX_EMOJIS_PER_CALL: usize = 20;
const MAX_NAME_LENGTH: usize = 24;

static WHITESPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

/// `String.prototype.substring(0, end)`, counted in UTF-16 units as JavaScript does
fn js_prefix(value: &str, end: usize) -> String {
    let mut units = 0;
    let mut out = String::new();

    for c in value.chars() {
        units += c.len_utf16();
        if units > end {
            break;
        }
        out.push(c);
    }

    out
}

async fn name_taken(
    state: &AppState,
    name: &str,
    except: Option<i64>,
) -> std::result::Result<bool, sqlx::Error> {
    Ok(
        sqlx::query("SELECT id FROM emojis WHERE name = ? AND (? IS NULL OR id <> ?) LIMIT 1")
            .bind(name)
            .bind(except)
            .bind(except)
            .fetch_optional(&state.pool)
            .await?
            .is_some(),
    )
}

/// `getUniqueEmojiName`: lowercase, spaces to underscores, at most 24 characters, with
/// `_1`, `_2`, ... until free
/// `chosen` holds names picked earlier in the same request: the reference only checks the
/// table, so two similar names in one batch both pick the same name and the insert fails
async fn unique_name(
    state: &AppState,
    base: &str,
    chosen: &[String],
) -> std::result::Result<String, sqlx::Error> {
    let mut base = WHITESPACE
        .replace_all(&base.to_lowercase(), "_")
        .into_owned();

    if base.encode_utf16().count() > MAX_NAME_LENGTH - 3 {
        base = js_prefix(&base, MAX_NAME_LENGTH - 3);
    }

    let mut name = js_prefix(&base, MAX_NAME_LENGTH);
    let mut counter = 1;

    while chosen.contains(&name) || name_taken(state, &name, None).await? {
        let suffix = format!("_{counter}");
        name = format!(
            "{}{suffix}",
            js_prefix(&base, MAX_NAME_LENGTH - suffix.len())
        );
        counter += 1;
    }

    Ok(name)
}

/// `getEmojiById`: as `emojis.getAll` lists it
async fn get_emoji(
    state: &AppState,
    emoji_id: i64,
) -> std::result::Result<Option<Value>, sqlx::Error> {
    let settings = settings::get(state).await?;

    Ok(queries::get_emojis(state, &settings)
        .await?
        .into_iter()
        .find(|emoji| emoji.get("id").and_then(Value::as_i64) == Some(emoji_id)))
}

/// `publishEmoji`
async fn publish(
    state: &AppState,
    emoji_id: i64,
    topic: &'static str,
) -> std::result::Result<(), sqlx::Error> {
    if topic == events::EMOJI_DELETE {
        state.pubsub.publish(topic, Value::from(emoji_id));
    } else if let Some(emoji) = get_emoji(state, emoji_id).await? {
        state.pubsub.publish(topic, emoji);
    }

    Ok(())
}

async fn authorize(session: &Session) -> Result<()> {
    permissions::needs_permission(&session.state().pool, session.user.id, "MANAGE_EMOJIS").await
}

/// `emojis.getAll`
pub async fn get_all(session: &Session) -> Result<Value> {
    authorize(session).await?;
    catalog(session.state()).await
}

pub async fn get_for_reactions(session: &Session) -> Result<Value> {
    permissions::needs_permission(&session.state().pool, session.user.id, "REACT_TO_MESSAGES")
        .await?;
    catalog(session.state()).await
}

async fn catalog(state: &AppState) -> Result<Value> {
    let settings = settings::get(state).await?;
    Ok(Value::Array(queries::get_emojis(state, &settings).await?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewEmoji {
    file_id: String,
    name: String,
}

/// `emojis.add`: up to 20 uploaded files at once, each under a unique name
pub async fn add(session: &Session, input: Vec<NewEmoji>) -> Result<()> {
    if input.is_empty() {
        return Err(size_error_at("array", json!([]), true, 1));
    }
    if input.len() > MAX_EMOJIS_PER_CALL {
        return Err(size_error_at(
            "array",
            json!([]),
            false,
            MAX_EMOJIS_PER_CALL,
        ));
    }
    for (index, emoji) in input.iter().enumerate() {
        string_length_at(index, "name", &emoji.name, 1, 32)?;
    }

    authorize(session).await?;

    let state = session.state();
    let mut prepared: Vec<(String, i64)> = Vec::new();

    for emoji in &input {
        let file =
            files::save_file(state, &emoji.file_id, session.user.id, SaveType::Emoji).await?;
        let file_id = file.get("id").and_then(Value::as_i64).unwrap_or_default();
        let chosen: Vec<String> = prepared.iter().map(|(name, _)| name.clone()).collect();
        prepared.push((unique_name(state, &emoji.name, &chosen).await?, file_id));
    }

    let mut tx = state.pool.begin().await?;
    let mut created = Vec::new();

    for (name, file_id) in &prepared {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO emojis (name, file_id, user_id, created_at) VALUES (?, ?, ?, ?) RETURNING id",
        )
        .bind(name)
        .bind(file_id)
        .bind(session.user.id)
        .bind(now_millis())
        .fetch_one(&mut *tx)
        .await?;
        created.push(id);
    }

    tx.commit().await?;

    for (id, (name, _)) in created.into_iter().zip(&prepared) {
        publish(state, id, events::EMOJI_CREATE).await?;
        state.activity.log(
            "CREATED_EMOJI",
            Some(session.user.id),
            json!({ "name": name }),
        );
    }

    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateEmoji {
    emoji_id: i64,
    name: String,
}

/// `emojis.update`: a rename; the name must be free
pub async fn update(session: &Session, input: UpdateEmoji) -> Result<()> {
    positive_id("emojiId", input.emoji_id)?;
    string_length("name", &input.name, 1, 32)?;
    authorize(session).await?;

    let state = session.state();

    let Some(existing) = get_emoji(state, input.emoji_id).await? else {
        return Err(TrpcError::new("NOT_FOUND", "Emoji not found"));
    };
    let from_name = existing.get("name").cloned().unwrap_or(Value::Null);

    if name_taken(state, &input.name, Some(input.emoji_id)).await? {
        // `ctx.throwValidationError`: one custom issue, compact JSON
        return Err(TrpcError::new(
            "BAD_REQUEST",
            &json!([{ "code": "custom", "path": ["name"], "message": "An emoji with this name already exists." }])
                .to_string(),
        ));
    }

    sqlx::query("UPDATE emojis SET name = ?, updated_at = ? WHERE id = ?")
        .bind(&input.name)
        .bind(now_millis())
        .bind(input.emoji_id)
        .execute(&state.pool)
        .await?;

    publish(state, input.emoji_id, events::EMOJI_UPDATE).await?;
    state.activity.log(
        "UPDATED_EMOJI",
        Some(session.user.id),
        json!({ "fromName": from_name, "toName": input.name }),
    );
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmojiId {
    emoji_id: i64,
}

/// `emojis.delete` (`deleteEmoji`): the emoji, then its file
pub async fn delete(session: &Session, input: EmojiId) -> Result<()> {
    authorize(session).await?;

    let state = session.state();
    let removed: Option<(i64, String)> =
        sqlx::query_as("DELETE FROM emojis WHERE id = ? RETURNING file_id, name")
            .bind(input.emoji_id)
            .fetch_optional(&state.pool)
            .await?;
    let Some((file_id, name)) = removed else {
        return Err(TrpcError::new("NOT_FOUND", "Emoji not found"));
    };

    files::remove_file(state, file_id).await?;
    publish(state, input.emoji_id, events::EMOJI_DELETE).await?;
    state.activity.log(
        "DELETED_EMOJI",
        Some(session.user.id),
        json!({ "name": name }),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reaction_permission_exposes_catalog_without_emoji_management() {
        use super::super::{SessionState, routes::call};
        use std::sync::{Arc, Mutex};

        let state = crate::state::test_state().await;
        sqlx::raw_sql(
            "INSERT INTO users (id, identity, name, password, created_at, last_login_at)
             VALUES (10, 'reactor', 'Reactor', 'unused', 0, 0);
             INSERT INTO user_roles (user_id, role_id, created_at) VALUES (10, 2, 0);",
        )
        .execute(&state.pool)
        .await
        .unwrap();
        let user = queries::get_user_by_id(&state.pool, 10)
            .await
            .unwrap()
            .unwrap();
        let (outgoing, _receiver) = tokio::sync::mpsc::unbounded_channel();
        let session = Arc::new(Session {
            id: 1,
            state,
            user,
            address: "127.0.0.1:10000".parse().unwrap(),
            user_agent: None,
            mutable: Mutex::new(SessionState::default()),
            outgoing: outgoing.clone(),
        });
        let catalog = || call(&session, "query", "emojis.getForReactions", None);
        assert_eq!(catalog().await.unwrap_err().code, "UNAUTHORIZED");
        let details = crate::sessions::SessionDetails::new(session.address.ip(), None, None, 0);
        assert!(session.state.presence.add(10, 1, outgoing, details));
        session.mutable.lock().unwrap().authenticated = true;
        assert_eq!(catalog().await.unwrap_err().code, "FORBIDDEN");

        sqlx::raw_sql(
            "INSERT INTO role_permissions (role_id, permission, created_at)
             VALUES (2, 'REACT_TO_MESSAGES', 0);
             INSERT INTO files (id, name, original_name, md5, user_id, size, mime_type, extension, created_at)
             VALUES (10, 'party.png', 'party.png', 'fixture', 10, 10, 'image/png', 'png', 0);
             INSERT INTO emojis (name, file_id, user_id, created_at) VALUES ('party', 10, 10, 0);",
        )
        .execute(&session.state.pool)
        .await
        .unwrap();
        let available = catalog().await.unwrap().unwrap();
        assert_eq!(available[0]["name"], "party");
        assert_eq!(available[0]["file"]["name"], "party.png");
        assert_eq!(
            call(&session, "query", "emojis.getAll", None)
                .await
                .unwrap_err()
                .code,
            "FORBIDDEN"
        );

        let message_id: i64 = sqlx::query_scalar("SELECT id FROM messages LIMIT 1")
            .fetch_one(&session.state.pool)
            .await
            .unwrap();
        let toggle = || {
            call(
                &session,
                "mutation",
                "messages.toggleReaction",
                Some(json!({
                    "messageId": message_id, "emoji": "party"
                })),
            )
        };
        toggle().await.unwrap();
        let message = crate::messages::get_message(&session.state, message_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(message["reactions"][0]["emoji"], "party");
        assert_eq!(message["reactions"][0]["file"]["name"], "party.png");
        assert_eq!(message["reactions"][0]["userId"], 10);
        toggle().await.unwrap();
        let message = crate::messages::get_message(&session.state, message_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(message["reactions"], json!([]));
    }
}
