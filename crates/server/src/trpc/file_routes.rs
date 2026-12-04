//! The `files` router: `files.delete`, `files.deleteTemporary` and `files.refreshTokens`.

use super::{
    Session, TrpcError,
    error::invariant,
    procedures::{MessageForWrite, assert_can_modify, remove_message},
    validation::{self, Issues},
};
use crate::{files, permissions, publishers, sanitize, settings};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;
use std::collections::{HashMap, HashSet};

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

    let now = crate::db::now_millis();
    let expires_at = settings::file_expiry(&settings, now);
    let signed: Vec<_> = files
        .into_iter()
        .filter(|file| file.expires_at > now - REFRESH_GRACE_MS)
        .filter_map(|file| {
            [true, false].into_iter().find_map(|attachment| {
                let expected =
                    settings::file_token(&state.secret, file.id, file.expires_at, attachment);
                crate::auth::safe_compare(&expected, &file.token).then_some((file.id, attachment))
            })
        })
        .collect();
    if signed.is_empty() {
        return Ok(json!([]));
    }

    let unique: HashSet<_> = signed.iter().map(|(id, _)| *id).collect();
    let sql = format!(
        "SELECT f.id, m.channel_id FROM files f
         LEFT JOIN message_files mf ON mf.file_id = f.id
         LEFT JOIN messages m ON m.id = mf.message_id
         WHERE f.id IN ({})",
        vec!["?"; unique.len()].join(", ")
    );
    let mut query = sqlx::query(&sql);
    for id in unique {
        query = query.bind(id);
    }

    let mut channels_by_file: HashMap<i64, Vec<i64>> = HashMap::new();
    for row in query.fetch_all(&state.pool).await? {
        let channels = channels_by_file.entry(row.get("id")).or_default();
        channels.extend(row.get::<Option<i64>, _>("channel_id"));
    }

    let mut channel_access = HashMap::new();
    let mut refreshed = Vec::new();
    for (id, attachment) in signed {
        let Some(channels) = channels_by_file.get(&id) else {
            continue;
        };
        let is_attachment = !channels.is_empty();
        if attachment != is_attachment {
            continue;
        }

        let mut allowed = !attachment;
        for &channel_id in channels {
            let can_view = match channel_access.get(&channel_id) {
                Some(&can_view) => can_view,
                None => {
                    let can_view = match permissions::assert_channel_access(
                        state,
                        channel_id,
                        session.user.id,
                    )
                    .await
                    {
                        Ok(()) => true,
                        Err(error) if matches!(error.code, "FORBIDDEN" | "NOT_FOUND") => false,
                        Err(error) => return Err(error),
                    };
                    channel_access.insert(channel_id, can_view);
                    can_view
                }
            };
            allowed |= can_view;
        }
        if allowed {
            refreshed.push(json!({
                "id": id,
                "token": settings::file_token(&state.secret, id, expires_at, attachment),
                "expiresAt": expires_at,
            }));
        }
    }

    Ok(Value::Array(refreshed))
}
