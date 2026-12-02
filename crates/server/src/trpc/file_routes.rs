//! The `files` router: `files.delete`, `files.deleteTemporary` and `files.refreshTokens`.

use super::{
    Session, TrpcError,
    error::invariant,
    procedures::{MessageForWrite, assert_can_modify, remove_message},
    validation::{self, Issues},
};
use crate::{files, permissions, publishers, queries, sanitize, settings};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;
use std::collections::HashSet;

type Result<T> = std::result::Result<T, TrpcError>;

/// `FILE_TOKEN_REFRESH_GRACE_MS`: links up to a day past expiry can still be refreshed
const REFRESH_GRACE_MS: i64 = 86_400 * 1000;
/// `FILE_TOKEN_REFRESH_MAX_FILES`
const REFRESH_MAX_FILES: usize = 500;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileIdInput {
    file_id: i64,
}

/// `files.delete` (`delete-file.ts`): removes one attachment from a message, and the
/// message itself when nothing else is left in it
pub async fn delete(session: &Session, input: FileIdInput) -> Result<()> {
    let state = session.state();
    // `getMessageByFileId`
    let row = sqlx::query(
        "SELECT m.id, m.user_id, m.channel_id, m.parent_message_id, m.editable, m.pinned, m.content
         FROM message_files mf INNER JOIN messages m ON m.id = mf.message_id
         WHERE mf.file_id = ?",
    )
    .bind(input.file_id)
    .fetch_optional(&state.pool)
    .await?;
    let Some(row) = row else {
        return Err(TrpcError::new("NOT_FOUND", "File not found"));
    };
    let message = MessageForWrite {
        id: row.get("id"),
        user_id: row.get("user_id"),
        channel_id: row.get("channel_id"),
        parent_id: row.get("parent_message_id"),
        editable: row.get::<Option<i64>, _>("editable").unwrap_or(0) != 0,
        pinned: row.get::<Option<i64>, _>("pinned").unwrap_or(0) != 0,
    };
    let content: Option<String> = row.get("content");

    permissions::assert_channel_access(state, message.channel_id, session.user.id).await?;
    assert_can_modify(session, &message, "delete this file").await?;

    files::remove_file(state, input.file_id).await?;
    publishers::publish_message(state, message.id, message.channel_id, false).await?;

    let remaining: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM message_files WHERE message_id = ?")
            .bind(message.id)
            .fetch_one(&state.pool)
            .await?;

    if sanitize::is_empty_message(content.as_deref().unwrap_or("")) && remaining == 0 {
        remove_message(state, &message).await?;
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemporaryFileIdInput {
    file_id: String,
}

/// `files.deleteTemporary`: the caller's own upload that was never sent
pub async fn delete_temporary(session: &Session, input: TemporaryFileIdInput) -> Result<()> {
    let state = session.state();
    let Some(temp) = state.temp_files.get(&input.file_id) else {
        return Err(TrpcError::new("NOT_FOUND", "Temporary file not found"));
    };
    invariant(
        temp.user_id == Some(session.user.id),
        "FORBIDDEN",
        "You do not have permission to delete this temporary file",
    )?;

    files::remove_temporary_file(state, &input.file_id).await;
    Ok(())
}

struct SignedFile {
    id: i64,
    token: String,
    expires_at: i64,
}

/// the input schema: `files`, at most 500 of `{ id: int > 0, token: string <= 128,
/// expiresAt: int }`, every failing field reported at once
fn parse_refresh_input(input: Option<Value>) -> Result<Vec<SignedFile>> {
    let object = input
        .as_ref()
        .and_then(Value::as_object)
        .ok_or_else(|| validation::invalid_type("object", input.as_ref(), json!([])))?;
    let list = object.get("files");
    let Some(list) = list.and_then(Value::as_array) else {
        return Err(validation::invalid_type("array", list, json!(["files"])));
    };

    let mut issues = Issues::default();
    let mut parsed = Vec::with_capacity(list.len());

    for (index, item) in list.iter().enumerate() {
        let Some(item) = item.as_object() else {
            issues.check(Err(validation::invalid_type(
                "object",
                Some(item),
                json!(["files", index]),
            )));
            continue;
        };

        let id = match item.get("id").and_then(Value::as_f64) {
            None => {
                issues.check(Err(validation::invalid_type(
                    "number",
                    item.get("id"),
                    json!(["files", index, "id"]),
                )));
                None
            }
            Some(id) => {
                let int = validation::safe_int_at(id, json!(["files", index, "id"]));
                let int = match int {
                    Ok(int) => Some(int),
                    Err(error) => {
                        issues.check(Err(error));
                        None
                    }
                };
                // `.positive()`, which zod skips once `.int()` has failed
                if int.is_some() && id <= 0.0 {
                    issues.push(json!({
                        "origin": "number", "code": "too_small", "minimum": 0, "inclusive": false,
                        "path": ["files", index, "id"], "message": "Too small: expected number to be >0"
                    }));
                }
                int.filter(|_| id > 0.0)
            }
        };

        let token = match item.get("token").and_then(Value::as_str) {
            None => {
                issues.check(Err(validation::invalid_type(
                    "string",
                    item.get("token"),
                    json!(["files", index, "token"]),
                )));
                None
            }
            Some(token) if token.encode_utf16().count() > 128 => {
                issues.check(Err(validation::size_error_at(
                    "string",
                    json!(["files", index, "token"]),
                    false,
                    128,
                )));
                None
            }
            Some(token) => Some(token.to_owned()),
        };

        let expires_at = match item.get("expiresAt").and_then(Value::as_f64) {
            None => {
                issues.check(Err(validation::invalid_type(
                    "number",
                    item.get("expiresAt"),
                    json!(["files", index, "expiresAt"]),
                )));
                None
            }
            Some(value) => {
                match validation::safe_int_at(value, json!(["files", index, "expiresAt"])) {
                    Ok(int) => Some(int),
                    Err(error) => {
                        issues.check(Err(error));
                        None
                    }
                }
            }
        };

        if let (Some(id), Some(token), Some(expires_at)) = (id, token, expires_at) {
            parsed.push(SignedFile {
                id,
                token,
                expires_at,
            });
        }
    }

    if list.len() > REFRESH_MAX_FILES {
        issues.check(Err(validation::size_error_at(
            "array",
            json!(["files"]),
            false,
            REFRESH_MAX_FILES,
        )));
    }

    issues.finish()?;
    Ok(parsed)
}

/// `files.refreshTokens`: fresh links for files the caller was already given a valid
/// link to. Message attachments are checked against the channels the caller can see
/// now, so losing a channel stops its files from refreshing
pub async fn refresh_tokens(session: &Session, input: Option<Value>) -> Result<Value> {
    let files = parse_refresh_input(input)?;
    let state = session.state();
    let settings = settings::get(state).await?;

    if settings
        .get("storageSignedUrlsEnabled")
        .and_then(Value::as_bool)
        != Some(true)
    {
        return Ok(json!([]));
    }

    let now = crate::db::now_millis();
    let ttl = settings
        .get("storageSignedUrlsTtlSeconds")
        .and_then(Value::as_i64)
        .unwrap_or(3600);
    let expires_at = now + ttl * 1000;

    // `verifyFileSignature`
    let signed: Vec<i64> = files
        .iter()
        .filter(|file| {
            file.expires_at > now - REFRESH_GRACE_MS && {
                let expected = settings::file_token(&state.secret, file.id, file.expires_at);
                crate::auth::safe_compare(&expected, &file.token)
            }
        })
        .map(|file| file.id)
        .collect();

    if signed.is_empty() {
        return Ok(json!([]));
    }

    let unique: Vec<i64> = signed
        .iter()
        .copied()
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let sql = format!(
        "SELECT mf.file_id, m.channel_id FROM message_files mf
         INNER JOIN messages m ON m.id = mf.message_id
         WHERE mf.file_id IN ({})",
        vec!["?"; unique.len()].join(", ")
    );
    let mut query = sqlx::query(&sql);
    for id in &unique {
        query = query.bind(id);
    }
    let attachments = query.fetch_all(&state.pool).await?;
    let visible: HashSet<i64> = queries::get_channels_for_user(&state.pool, session.user.id)
        .await?
        .iter()
        .filter_map(|channel| channel.get("id").and_then(Value::as_i64))
        .collect();
    let hidden: HashSet<i64> = attachments
        .iter()
        .filter(|row| !visible.contains(&row.get::<i64, _>("channel_id")))
        .map(|row| row.get::<i64, _>("file_id"))
        .collect();

    Ok(Value::Array(
        signed
            .into_iter()
            .filter(|id| !hidden.contains(id))
            .map(|id| {
                json!({
                    "id": id,
                    "token": settings::file_token(&state.secret, id, expires_at),
                    "expiresAt": expires_at,
                })
            })
            .collect(),
    ))
}
