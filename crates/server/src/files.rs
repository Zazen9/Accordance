//! Files (`helpers/file-manager.ts`, `http/upload.ts`, `http/public.ts`):
//!
//! 1. `POST /upload` streams the body into `uploads/` and registers it as a temporary
//!    file in `tmp/` (answering the `TTempFile`), which expires after a minute
//! 2. a route saves it (`save_file`): storage limits, a unique name in `public/`, a
//!    `files` row
//! 3. `GET /public/<name>` serves stored files still referenced by something, behind
//!    signed links when those are on
//!
//! Not ported: image optimization to WebP (files are kept as uploaded) and plugin
//! `beforeFileSave` hooks.

use crate::{
    auth, db::now_millis, http::json_error, permissions, queries, schema, settings,
    state::AppState, trpc::TrpcError,
};
use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, Request, StatusCode, header},
    response::{IntoResponse, Response},
};
use futures::StreamExt;
use md5::{Digest, Md5};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::HashMap,
    path::{Path as FsPath, PathBuf},
    sync::Mutex,
    time::Duration,
};
use tokio::io::AsyncWriteExt;
use tower::ServiceExt;

pub(crate) const TEMP_FILE_TTL: Duration = Duration::from_secs(60);
const MAX_FILE_NAME_BYTES: usize = 255;
const MAX_EXTENSION_BYTES: usize = 32;

/// `INLINE_MIME_TYPES`: shown in the browser; anything else downloads (SVG on purpose)
pub(crate) const INLINE_MIME_TYPES: &[&str] = &[
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "image/avif",
    "image/x-icon",
    "image/vnd.microsoft.icon",
    "video/mp4",
    "video/webm",
    "audio/mpeg",
    "audio/ogg",
    "audio/wav",
];

/// `TTempFile`, as `/upload` answers it
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TempFile {
    pub id: String,
    pub original_name: String,
    pub size: u64,
    pub md5: String,
    pub path: String,
    pub extension: String,
    pub user_id: Option<i64>,
}

/// the uploads waiting to be saved, by id
#[derive(Default)]
pub struct TempFiles {
    files: Mutex<HashMap<String, TempFile>>,
}

impl TempFiles {
    pub fn get(&self, id: &str) -> Option<TempFile> {
        self.files.lock().unwrap().get(id).cloned()
    }

    fn take(&self, id: &str) -> Option<TempFile> {
        self.files.lock().unwrap().remove(id)
    }
}

/// `fileManager.removeTemporaryFile`: forgets the upload and deletes it from disk. Its
/// expiry timer finds nothing left to remove
pub async fn remove_temporary_file(state: &AppState, id: &str) {
    if let Some(temp) = state.temp_files.take(id) {
        let _ = tokio::fs::remove_file(&temp.path).await;
    }
}

pub async fn remove_user_temporary_files(state: &AppState, user_id: i64) {
    let ids: Vec<_> = state
        .temp_files
        .files
        .lock()
        .unwrap()
        .values()
        .filter(|file| file.user_id == Some(user_id))
        .map(|file| file.id.clone())
        .collect();
    for id in ids {
        remove_temporary_file(state, &id).await;
    }
}

/// The UUIDv7 in each temporary filename records when the upload completed.
/// Recover the same deadline after a restart without a second metadata file.
fn temporary_deadline(name: &str) -> Option<(&str, Duration)> {
    let (id, extension) = name.split_at_checked(36)?;
    let uuid = uuid::Uuid::try_parse(id).ok()?;
    if uuid.get_version_num() != 7
        || uuid.to_string() != id
        || normalized_extension(name) != extension
    {
        return None;
    }
    let (seconds, nanos) = uuid.get_timestamp()?.to_unix();
    Some((id, Duration::new(seconds, nanos) + TEMP_FILE_TTL))
}

/// Active uploads have precise in-process timers. Sweep only abandoned files
/// and failed unlinks, without following links or touching other filenames.
pub(crate) async fn cleanup_temporary_files(
    directory: &FsPath,
    active: &TempFiles,
    now: Duration,
) -> std::io::Result<()> {
    let mut entries = tokio::fs::read_dir(directory).await?;
    while let Some(entry) = entries.next_entry().await? {
        let name = entry.file_name();
        let Some((id, deadline)) = name.to_str().and_then(temporary_deadline) else {
            continue;
        };
        if deadline > now || active.get(id).is_some() || !entry.file_type().await?.is_file() {
            continue;
        }
        if let Err(error) = tokio::fs::remove_file(entry.path()).await
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("temporary upload cleanup failed: {error}");
        }
    }
    Ok(())
}

/// `getSafeFileName`
fn safe_file_name(name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if (c as u32) < 0x20 || c as u32 == 0x7F => '_',
            c => c,
        })
        .collect();

    if safe.chars().all(|c| c == '.') {
        "file".into()
    } else {
        safe
    }
}

/// iterating by character never splits a multibyte one
fn truncate_to_bytes(value: &str, max: usize) -> String {
    let mut out = String::new();

    for c in value.chars() {
        if out.len() + c.len_utf8() > max {
            break;
        }
        out.push(c);
    }

    out
}

/// Node's `path.extname`: from the last `.` of the base name, unless it starts the name
fn extname(name: &str) -> &str {
    let base = name.rsplit('/').next().unwrap_or(name);

    match base.rfind('.') {
        Some(0) | None => "",
        Some(index) => &base[index..],
    }
}

/// `getNormalizedExtension`
fn normalized_extension(name: &str) -> String {
    truncate_to_bytes(
        &extname(&safe_file_name(name)).to_lowercase(),
        MAX_EXTENSION_BYTES,
    )
}

/// `sanitizeFileName`: the base name of a percent-decoded header value, or `None`
fn sanitize_upload_name(name: &str) -> Option<String> {
    let decoded = percent_encoding::percent_decode_str(name)
        .decode_utf8()
        .map(|decoded| decoded.into_owned())
        .unwrap_or_else(|_| name.to_owned());

    if decoded.contains('\0') {
        return None;
    }

    let normalized = decoded.replace('\\', "/");
    let base = normalized
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("");

    if base.is_empty() || base == "." || base == ".." {
        return None;
    }

    Some(base.to_owned())
}

/// Bun's `file.type`: by extension, text types with a UTF-8 charset
fn mime_type(path: &FsPath) -> String {
    let guess = mime_guess::from_path(path).first();

    match guess {
        Some(mime)
            if mime.type_() == mime_guess::mime::TEXT
                || mime.essence_str() == "application/json"
                || mime.essence_str() == "application/javascript" =>
        {
            format!("{};charset=utf-8", mime.essence_str())
        }
        Some(mime) => mime.essence_str().to_owned(),
        None => "application/octet-stream".into(),
    }
}

async fn move_file(from: &FsPath, to: &FsPath) -> std::io::Result<()> {
    match tokio::fs::rename(from, to).await {
        Ok(()) => Ok(()),
        // across filesystems (a separate volume for the data folder)
        Err(error) if error.kind() == std::io::ErrorKind::CrossesDevices => {
            tokio::fs::copy(from, to).await?;
            tokio::fs::remove_file(from).await
        }
        Err(error) => Err(error),
    }
}

/// `POST /upload`
pub async fn upload(State(state): State<AppState>, headers: HeaderMap, body: Body) -> Response {
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());

    let mut errors = Vec::new();
    let token = header("x-token");
    let raw_name = header("x-file-name");
    let length = header("content-length").and_then(|value| value.trim().parse::<u64>().ok());
    let purpose = header("x-upload-purpose").unwrap_or("message");

    if token.is_none() {
        errors.push((
            "x-token",
            "Invalid input: expected string, received undefined".to_owned(),
        ));
    }
    if raw_name.is_none() {
        errors.push((
            "x-file-name",
            "Invalid input: expected string, received undefined".to_owned(),
        ));
    }
    if length.is_none() {
        errors.push((
            "content-length",
            "Invalid input: expected number, received NaN".to_owned(),
        ));
    }
    if !matches!(purpose, "message" | "profile-image") {
        errors.push((
            "x-upload-purpose",
            "Invalid option: expected one of \"message\"|\"profile-image\"".to_owned(),
        ));
    }
    if !errors.is_empty() {
        return crate::http::field_errors(errors);
    }

    let (token, raw_name, length) = (token.unwrap(), raw_name.unwrap(), length.unwrap());

    let Some(original_name) = sanitize_upload_name(raw_name) else {
        return json_error(StatusCode::BAD_REQUEST, "Invalid file name");
    };

    let user = match queries::get_user_by_token(&state, token).await {
        Ok(Some(user)) => user,
        Ok(None) => return json_error(StatusCode::UNAUTHORIZED, "Unauthorized"),
        Err(error) => return internal(error),
    };

    let profile_image = purpose == "profile-image";
    let permission = if profile_image {
        "SET_PROFILE_IMAGE"
    } else {
        "UPLOAD_FILES"
    };

    match permissions::user_can(&state.pool, user.id, permission).await {
        Ok(true) => {}
        Ok(false) => {
            return json_error(
                StatusCode::FORBIDDEN,
                if profile_image {
                    "You do not have permission to change your profile image"
                } else {
                    "You do not have permission to upload files"
                },
            );
        }
        Err(error) => return internal(error),
    }

    let settings = match settings::get(&state).await {
        Ok(settings) => settings,
        Err(error) => return internal(error),
    };
    let max_size = settings
        .get("storageUploadMaxFileSize")
        .and_then(Value::as_u64)
        .unwrap_or(0);

    if length > max_size {
        return json_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            &format!("File {original_name} exceeds the maximum allowed size"),
        );
    }

    if settings
        .get("storageUploadEnabled")
        .and_then(Value::as_bool)
        != Some(true)
    {
        return json_error(
            StatusCode::FORBIDDEN,
            "File uploads are disabled on this server",
        );
    }

    let extension = normalized_extension(&original_name);
    let upload_path = state
        .paths
        .uploads
        .join(format!("{}{extension}", uuid::Uuid::now_v7()));

    match receive(body, &upload_path, length).await {
        Ok(Some(md5)) => {
            let temp = add_temporary_file(
                &state,
                &upload_path,
                length,
                md5,
                original_name,
                Some(user.id),
            )
            .await;

            match temp {
                Ok(temp) => {
                    let active = sqlx::query_scalar::<_, bool>(
                        "SELECT EXISTS (SELECT 1 FROM users WHERE id = ?)",
                    )
                    .bind(user.id)
                    .fetch_one(&state.pool)
                    .await;
                    match active {
                        Ok(true) => axum::Json(temp).into_response(),
                        result => {
                            remove_temporary_file(&state, &temp.id).await;
                            match result {
                                Ok(_) => json_error(StatusCode::UNAUTHORIZED, "Unauthorized"),
                                Err(error) => internal(error),
                            }
                        }
                    }
                }
                Err(error) => {
                    tracing::error!("processing an upload: {error}");
                    json_error(StatusCode::INTERNAL_SERVER_ERROR, "File processing failed")
                }
            }
        }
        Ok(None) => json_error(
            StatusCode::BAD_REQUEST,
            "Upload did not match the declared size",
        ),
        Err(error) => {
            tracing::error!("receiving an upload: {error}");
            let _ = tokio::fs::remove_file(&upload_path).await;
            json_error(StatusCode::INTERNAL_SERVER_ERROR, "File upload failed")
        }
    }
}

fn internal(error: impl std::fmt::Display) -> Response {
    tracing::error!("upload: {error}");
    json_error(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error")
}

/// streams the body to `path`, hashing as it goes; `None` (and no file) when the size
/// differs from the declared one. Never holds more than one chunk in memory
async fn receive(body: Body, path: &FsPath, expected: u64) -> std::io::Result<Option<String>> {
    let mut file = tokio::fs::File::create(path).await?;
    let mut stream = body.into_data_stream();
    let mut hasher = Md5::new();
    let mut size = 0u64;

    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(std::io::Error::other)?;
        size += chunk.len() as u64;

        if size > expected {
            break;
        }

        hasher.update(&chunk);
        file.write_all(&chunk).await?;
    }

    file.flush().await?;
    drop(file);

    if size != expected {
        tokio::fs::remove_file(path).await?;
        return Ok(None);
    }

    Ok(Some(hex::encode(hasher.finalize())))
}

/// `addTemporaryFile`: moved to `tmp/`, tracked, and removed after a minute
async fn add_temporary_file(
    state: &AppState,
    from: &FsPath,
    size: u64,
    md5: String,
    original_name: String,
    user_id: Option<i64>,
) -> std::io::Result<TempFile> {
    let id = uuid::Uuid::now_v7().to_string();
    let extension = normalized_extension(&original_name);
    let path = state.paths.tmp.join(format!("{id}{extension}"));

    move_file(from, &path).await?;

    let temp = TempFile {
        id: id.clone(),
        original_name,
        size,
        md5,
        path: path.display().to_string(),
        extension,
        user_id,
    };

    state
        .temp_files
        .files
        .lock()
        .unwrap()
        .insert(id.clone(), temp.clone());

    let state = state.clone();
    tokio::spawn(async move {
        tokio::time::sleep(TEMP_FILE_TTL).await;

        if let Some(expired) = state.temp_files.take(&id) {
            let _ = tokio::fs::remove_file(&expired.path).await;
        }
    });

    Ok(temp)
}

/// `FileSaveType`
#[derive(Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum SaveType {
    Message,
    Avatar,
    Banner,
    Emoji,
    ServerLogo,
}

/// thrown as plain errors in the reference, which tRPC turns into internal errors that
/// carry the message
fn plain(message: impl Into<String>) -> TrpcError {
    TrpcError {
        code: "INTERNAL_SERVER_ERROR",
        message: message.into(),
        cause: None,
    }
}

/// `fileManager.saveFile`: the user's temporary file stored for good, as a `files` row
pub async fn save_file(
    state: &AppState,
    temp_id: &str,
    user_id: i64,
    kind: SaveType,
) -> Result<Value, TrpcError> {
    let Some(temp) = state.temp_files.get(temp_id) else {
        return Err(plain("File not found"));
    };

    if temp.user_id != Some(user_id) {
        return Err(plain("You don't have permission to access this file"));
    }

    let settings = settings::get(state).await?;
    let number = |key: &str| settings.get(key).and_then(Value::as_i64).unwrap_or(0);
    let size = temp.size as i64;

    if settings
        .get("storageImageOptimizationEnabled")
        .and_then(Value::as_bool)
        == Some(true)
    {
        tracing::warn!(
            "image optimization is on but not supported by this server; storing the original"
        );
    }

    // `validateFinalFileSize`
    if kind == SaveType::Avatar && size > number("storageMaxAvatarSize") {
        return Err(plain(format!(
            "Avatar file exceeds the configured maximum size of {} MB",
            megabytes(number("storageMaxAvatarSize"))
        )));
    }
    if kind == SaveType::Banner && size > number("storageMaxBannerSize") {
        return Err(plain(format!(
            "Banner file exceeds the configured maximum size of {} MB",
            megabytes(number("storageMaxBannerSize"))
        )));
    }

    // sqlite reads a leading U+FEFF or U+FFFE as a byte order mark and alters the name
    let original_name = temp
        .original_name
        .trim_start_matches(['\u{FEFF}', '\u{FFFE}'])
        .to_owned();
    let name = claim_unique_name(state, &original_name).await?;
    let destination = state.paths.public.join(&name);

    if let Err(error) = move_file(FsPath::new(&temp.path), &destination).await {
        let _ = tokio::fs::remove_file(&destination).await;
        return Err(TrpcError::internal(error));
    }

    state.temp_files.take(temp_id);

    let row = async {
        let mut tx = state.pool.begin_with("BEGIN IMMEDIATE").await?;
        let evicted = storage_limits(&mut tx, &settings, user_id, size).await?;
        let row = sqlx::query(
            "INSERT INTO files (name, extension, md5, size, original_name, user_id, plugin_id, mime_type, created_at)
             SELECT ?, ?, ?, ?, ?, id, NULL, ?, ? FROM users WHERE id = ? RETURNING *",
        )
        .bind(&name)
        .bind(&temp.extension)
        .bind(&temp.md5)
        .bind(size)
        .bind(&original_name)
        .bind(mime_type(&destination))
        .bind(now_millis())
        .bind(user_id)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        if evicted {
            state.account_file_cleanup.notify_one();
        }
        Ok::<_, TrpcError>(row)
    }
    .await;

    let row = match row {
        Ok(row) => row,
        Err(error) => {
            let _ = tokio::fs::remove_file(&destination).await;
            return Err(error);
        }
    };

    Ok(Value::Object(schema::row("files", &row)))
}

/// JavaScript's number formatting for `size / (1024 * 1024)`
fn megabytes(bytes: i64) -> String {
    let value = bytes as f64 / (1024.0 * 1024.0);

    if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        value.to_string()
    }
}

/// `handleStorageLimits`: the user's quota (from their roles' overrides, else the
/// server's per-user quota), then the server's, deleting the oldest message attachments
/// when the server is set to make room
async fn storage_limits(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    settings: &serde_json::Map<String, Value>,
    user_id: i64,
    size: i64,
) -> Result<bool, TrpcError> {
    const ATTACHMENT_PROTECTION_MS: i64 = 60 * 24 * 60 * 60 * 1000;
    let number = |key: &str| settings.get(key).and_then(Value::as_i64).unwrap_or(0);

    let used: i64 =
        sqlx::query_scalar("SELECT coalesce(sum(size), 0) FROM files WHERE user_id = ?")
            .bind(user_id)
            .fetch_one(&mut **tx)
            .await?;
    let quota =
        crate::queries::user_storage_quota(&mut **tx, user_id, number("storageSpaceQuotaByUser"))
            .await?;

    if quota > 0 && used.saturating_add(size) > quota {
        return Err(plain("User storage limit exceeded"));
    }

    let server_quota = number("storageQuota");
    if server_quota <= 0 {
        return Ok(false);
    }
    let server_used: i64 = sqlx::query_scalar("SELECT coalesce(sum(size), 0) FROM files")
        .fetch_one(&mut **tx)
        .await?;
    let mut remaining = server_used.saturating_add(size) - server_quota;
    if remaining <= 0 {
        return Ok(false);
    }

    if settings
        .get("storageOverflowAction")
        .and_then(Value::as_str)
        != Some("delete")
    {
        return Err(plain("Server storage limit exceeded."));
    }

    let candidates: Vec<i64> = sqlx::query_scalar(
        "SELECT f.id FROM files f
         WHERE f.created_at <= ?1
           AND EXISTS (SELECT 1 FROM message_files mf WHERE mf.file_id = f.id)
           AND NOT EXISTS (SELECT 1 FROM message_files mf WHERE mf.file_id = f.id AND mf.created_at > ?1)
           AND NOT EXISTS (SELECT 1 FROM users u WHERE u.avatar_id = f.id OR u.banner_id = f.id)
           AND NOT EXISTS (SELECT 1 FROM emojis e WHERE e.file_id = f.id)
           AND NOT EXISTS (SELECT 1 FROM message_reactions mr WHERE mr.file_id = f.id)
           AND NOT EXISTS (SELECT 1 FROM settings s WHERE s.logo_id = f.id)
         ORDER BY f.created_at, f.id",
    )
    .bind(now_millis() - ATTACHMENT_PROTECTION_MS)
    .fetch_all(&mut **tx)
    .await?;
    for id in candidates {
        let (name, freed): (String, i64) =
            sqlx::query_as("DELETE FROM files WHERE id = ? RETURNING name, size")
                .bind(id)
                .fetch_one(&mut **tx)
                .await?;
        sqlx::query("INSERT OR IGNORE INTO account_file_deletions (name) VALUES (?)")
            .bind(name)
            .execute(&mut **tx)
            .await?;
        remaining -= freed;
        if remaining <= 0 {
            return Ok(true);
        }
    }

    // Returning an error rolls back every attempted eviction with the upload.
    Err(plain(
        "Server storage limit exceeded. Attachments less than 60 days old are protected.",
    ))
}

/// `claimUniqueName`: the safe name, or `name-2.ext`, `name-3.ext`, ... free both in the
/// database and on disk; the empty file reserves it
async fn claim_unique_name(state: &AppState, original_name: &str) -> Result<String, TrpcError> {
    let safe = safe_file_name(original_name);
    let extension = normalized_extension(&safe);
    let raw_extension = extname(&safe);
    let base = &safe[..safe.len() - raw_extension.len()];
    let build = |suffix: &str| {
        let max = MAX_FILE_NAME_BYTES.saturating_sub(suffix.len() + extension.len());
        format!("{}{suffix}{extension}", truncate_to_bytes(base, max))
    };

    let mut name = build("");
    let mut counter = 2;

    loop {
        let taken: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM files WHERE name = ?1
                            UNION ALL SELECT 1 FROM account_file_deletions WHERE name = ?1)",
        )
        .bind(&name)
        .fetch_one(&state.pool)
        .await?;

        if !taken {
            match tokio::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(state.paths.public.join(&name))
                .await
            {
                Ok(_) => return Ok(name),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(TrpcError::internal(error)),
            }
        }

        name = build(&format!("-{counter}"));
        counter += 1;
    }
}

/// Queue deletion in the same commit that retires the database row.
pub async fn remove_file(state: &AppState, file_id: i64) -> Result<(), sqlx::Error> {
    let mut tx = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    retire_file(&mut tx, file_id).await?;
    tx.commit().await?;
    state.account_file_cleanup.notify_one();
    Ok(())
}

/// Recheck references inside the transaction, even for a periodic cleanup
/// candidate. Keep its disk name reserved until the unlink succeeds.
pub async fn retire_file(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    file_id: i64,
) -> Result<(), sqlx::Error> {
    let name: Option<String> = sqlx::query_scalar(
        "DELETE FROM files WHERE id = ?1
         AND NOT EXISTS (SELECT 1 FROM message_files WHERE file_id = ?1)
         AND NOT EXISTS (SELECT 1 FROM users WHERE avatar_id = ?1 OR banner_id = ?1)
         AND NOT EXISTS (SELECT 1 FROM emojis WHERE file_id = ?1)
         AND NOT EXISTS (SELECT 1 FROM message_reactions WHERE file_id = ?1)
         AND NOT EXISTS (SELECT 1 FROM settings WHERE logo_id = ?1)
         RETURNING name",
    )
    .bind(file_id)
    .fetch_optional(&mut **tx)
    .await?;
    if let Some(name) = name {
        sqlx::query("INSERT OR IGNORE INTO account_file_deletions (name) VALUES (?)")
            .bind(name)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

/// `saveReplacementImage`: an image upload saved for an avatar, banner or logo; no file
/// id clears it
pub async fn save_replacement_image(
    state: &AppState,
    user_id: i64,
    kind: SaveType,
    file_id: Option<&str>,
) -> Result<Option<i64>, TrpcError> {
    let Some(file_id) = file_id else {
        return Ok(None);
    };

    let is_image = state
        .temp_files
        .get(file_id)
        .is_some_and(|temp| mime_type(FsPath::new(&temp.path)).starts_with("image/"));

    if !is_image {
        return Err(TrpcError::new(
            "BAD_REQUEST",
            "Invalid file type. Please try again.",
        ));
    }

    let file = save_file(state, file_id, user_id, kind).await?;
    Ok(file.get("id").and_then(Value::as_i64))
}

/// `encodeURIComponent`, plus `'`
const URI_COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'(')
    .remove(b')');

/// `GET /public/<name>`
pub async fn public(
    State(state): State<AppState>,
    Path(path): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    request: Request<Body>,
) -> Response {
    let mut response = match serve_public(&state, &path, &query, request).await {
        Ok(response) => response,
        Err(error) => {
            tracing::error!("public file: {error}");
            json_error(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error")
        }
    };
    if response.status().is_client_error() || response.status().is_server_error() {
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-store"),
        );
    }
    response
}

async fn serve_public(
    state: &AppState,
    path: &str,
    query: &HashMap<String, String>,
    request: Request<Body>,
) -> Result<Response, sqlx::Error> {
    use sqlx::Row;

    // the last segment, as `path.basename` of the already percent-decoded path
    let name = path.rsplit('/').next().unwrap_or("").to_owned();

    let Some(file) = sqlx::query(
        "SELECT id, name, md5, mime_type, original_name, created_at FROM files WHERE name = ?",
    )
    .bind(&name)
    .fetch_optional(&state.pool)
    .await?
    else {
        return Ok(json_error(StatusCode::NOT_FOUND, "File not found"));
    };

    let id: i64 = file.get("id");
    let (orphaned, attachment): (bool, bool) = sqlx::query_as(
        "SELECT
            NOT EXISTS (SELECT 1 FROM message_files mf WHERE mf.file_id = ?1)
            AND NOT EXISTS (SELECT 1 FROM users u WHERE u.avatar_id = ?1 OR u.banner_id = ?1)
            AND NOT EXISTS (SELECT 1 FROM emojis e WHERE e.file_id = ?1)
            AND NOT EXISTS (SELECT 1 FROM message_reactions mr WHERE mr.file_id = ?1)
            AND NOT EXISTS (SELECT 1 FROM settings s WHERE s.logo_id = ?1),
            EXISTS (SELECT 1 FROM message_files mf WHERE mf.file_id = ?1)",
    )
    .bind(id)
    .fetch_one(&state.pool)
    .await?;

    if orphaned {
        return Ok(json_error(StatusCode::NOT_FOUND, "File not found"));
    }

    if attachment {
        use crate::http::attachment_session;
        let Some(user) = attachment_session::viewer(state, request.headers()).await? else {
            return Ok(attachment_session::prompt(&name, false));
        };
        let channels: Vec<i64> = sqlx::query_scalar(
            "SELECT DISTINCT m.channel_id FROM message_files mf
             JOIN messages m ON m.id = mf.message_id WHERE mf.file_id = ?",
        )
        .bind(id)
        .fetch_all(&state.pool)
        .await?;
        let mut allowed = false;
        for channel in channels {
            if permissions::assert_channel_access(state, channel, user.id)
                .await
                .is_ok()
            {
                allowed = true;
                break;
            }
        }
        if !allowed {
            return Ok(json_error(
                StatusCode::FORBIDDEN,
                "You cannot view this attachment",
            ));
        }
    }

    let settings = settings::get(state).await?;
    let flag = |key: &str| settings.get(key).and_then(Value::as_bool) == Some(true);
    let logo_id = settings.get("logoId").and_then(Value::as_i64);

    let signed_asset = !attachment && flag("storageSignedUrlsIncludeAssets") && Some(id) != logo_id;
    let protected = attachment || signed_asset;

    if signed_asset {
        let (Some(token), Some(expires)) = (query.get("accessToken"), query.get("expires")) else {
            return Ok(json_error(StatusCode::FORBIDDEN, "Forbidden"));
        };
        let Ok(expires) = expires.trim().parse::<i64>() else {
            return Ok(json_error(StatusCode::FORBIDDEN, "Forbidden"));
        };

        let expected = settings::file_token(&state.secret, id, expires);

        if now_millis() >= expires || !auth::safe_compare(&expected, token) {
            return Ok(json_error(StatusCode::FORBIDDEN, "Forbidden"));
        }
    }

    let cache_control = if protected {
        "private, no-store"
    } else {
        "public, max-age=3600, must-revalidate"
    };

    let mime: String = file.get("mime_type");
    let original: String = file.get("original_name");
    let disposition = if INLINE_MIME_TYPES.contains(&mime.as_str()) {
        "inline"
    } else {
        "attachment"
    };
    let safe_name: String = original
        .chars()
        .filter(|c| *c != '\r' && *c != '\n')
        .map(|c| {
            if (' '..='~').contains(&c) && c != '\\' {
                c
            } else {
                '_'
            }
        })
        .collect::<String>()
        .replace('"', "\\\"");
    let encoded = utf8_percent_encode(&original, URI_COMPONENT)
        .to_string()
        .replace('\'', "%27");
    let etag = format!("\"{}\"", file.get::<String, _>("md5"));

    let file_path: PathBuf = state.paths.public.join(file.get::<String, _>("name"));

    if !tokio::fs::metadata(&file_path)
        .await
        .is_ok_and(|m| m.is_file())
    {
        tracing::error!("file {name} exists in the database but not on disk");
        return Ok(json_error(StatusCode::NOT_FOUND, "File not found on disk"));
    }

    if attachment
        && query.get("thumbnail").is_some_and(|value| value == "1")
        && (crate::thumbnails::supports(&mime, &name)
            || crate::thumbnails::supports(&mime, &original))
    {
        let revision = format!("{}:{etag}", file.get::<i64, _>("created_at"));
        let Some(thumbnail) = state.thumbnails.get(id, revision, file_path).await else {
            return Ok(json_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "Image could not be thumbnailed",
            ));
        };
        return Ok((
            [
                (header::CONTENT_TYPE, HeaderValue::from_static("image/png")),
                (
                    header::CACHE_CONTROL,
                    HeaderValue::from_static("private, no-store"),
                ),
                (
                    header::HeaderName::from_static("cross-origin-resource-policy"),
                    HeaderValue::from_static("same-origin"),
                ),
                (
                    header::REFERRER_POLICY,
                    HeaderValue::from_static("no-referrer"),
                ),
                (
                    header::CONTENT_SECURITY_POLICY,
                    HeaderValue::from_static("default-src 'none'; sandbox"),
                ),
            ],
            thumbnail,
        )
            .into_response());
    }

    let has_range = request.headers().contains_key(header::RANGE);
    let not_modified = !has_range
        && request
            .headers()
            .get(header::IF_NONE_MATCH)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| {
                value.split(',').any(|tag| {
                    let tag = tag.trim();
                    tag == "*" || tag.trim_start_matches("W/") == etag
                })
            });

    let mut response = if not_modified {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        // ranges, Last-Modified and If-Modified-Since
        match tower_http::services::ServeFile::new(&file_path)
            .oneshot(request)
            .await
        {
            Ok(response) => response.map(Body::new).into_response(),
            Err(error) => match error {},
        }
    };

    let headers = response.headers_mut();
    let value = |text: &str| HeaderValue::from_str(text).unwrap_or(HeaderValue::from_static(""));

    if !not_modified {
        headers.insert(header::CONTENT_TYPE, value(&mime));
        headers.insert(
            header::CONTENT_DISPOSITION,
            value(&format!(
                "{disposition}; filename=\"{safe_name}\"; filename*=UTF-8''{encoded}"
            )),
        );
        headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    }

    headers.insert(header::ETAG, value(&etag));
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control),
    );
    if attachment {
        headers.insert(
            "cross-origin-resource-policy",
            HeaderValue::from_static("same-origin"),
        );
    }
    if protected {
        headers.insert(
            header::REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        );
    }
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; sandbox"),
    );
    headers.insert(header::VARY, HeaderValue::from_static("Range"));

    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn expired_uploads_are_recovered_after_restart() {
        let dir = tempfile::tempdir().unwrap();
        let name = format!("{}.png", uuid::Uuid::now_v7());
        let path = dir.path().join(&name);
        let other = dir.path().join("unrelated.txt");
        std::fs::write(&path, b"temporary").unwrap();
        std::fs::write(&other, b"keep").unwrap();
        let (id, deadline) = temporary_deadline(&name).unwrap();
        let active = TempFiles::default();
        cleanup_temporary_files(dir.path(), &active, deadline - Duration::from_millis(1))
            .await
            .unwrap();
        assert!(path.exists());
        active.files.lock().unwrap().insert(
            id.to_owned(),
            TempFile {
                id: id.into(),
                original_name: "example.png".into(),
                size: 9,
                md5: String::new(),
                path: path.display().to_string(),
                extension: ".png".into(),
                user_id: None,
            },
        );
        cleanup_temporary_files(dir.path(), &active, deadline)
            .await
            .unwrap();
        assert!(path.exists());
        cleanup_temporary_files(dir.path(), &TempFiles::default(), deadline)
            .await
            .unwrap();
        assert!(!path.exists());
        assert!(other.exists());
    }

    #[tokio::test]
    async fn asset_deletion_retries_failed_unlinks_and_protects_references() {
        let state = crate::state::test_state().await;
        let public = &state.paths.public;
        let path = public.join("old.png");
        std::fs::create_dir_all(&path).unwrap(); // a directory forces unlink to fail
        sqlx::raw_sql(
            "INSERT INTO users (id, identity, name, password, created_at, last_login_at)
             VALUES (10, 'sender', 'Sender', 'unused', 0, 0);
             INSERT INTO files (id, name, original_name, md5, user_id, size, mime_type, extension, created_at)
             VALUES (90, 'old.png', 'old.png', 'old', 10, 5, 'image/png', '.png', 0);
             UPDATE settings SET logo_id = 90;"
        ).execute(&state.pool).await.unwrap();
        remove_file(&state, 90).await.unwrap();
        let count = |table| {
            let pool = &state.pool;
            async move {
                sqlx::query_scalar::<_, i64>(&format!("SELECT count(*) FROM {table}"))
                    .fetch_one(pool)
                    .await
                    .unwrap()
            }
        };
        assert_eq!(count("files").await, 1);
        sqlx::query("UPDATE settings SET logo_id = NULL")
            .execute(&state.pool)
            .await
            .unwrap();
        sqlx::query("CREATE TRIGGER refuse_queue BEFORE INSERT ON account_file_deletions BEGIN SELECT RAISE(ABORT, 'test refusal'); END")
            .execute(&state.pool).await.unwrap();
        assert!(remove_file(&state, 90).await.is_err());
        assert_eq!(count("files").await, 1);
        sqlx::query("DROP TRIGGER refuse_queue")
            .execute(&state.pool)
            .await
            .unwrap();
        remove_file(&state, 90).await.unwrap();
        assert_eq!(count("files").await, 0);
        crate::jobs::cleanup_account_files(&state.pool, public)
            .await
            .unwrap();
        assert_eq!(count("account_file_deletions").await, 1);
        std::fs::remove_dir(&path).unwrap();
        let reserved = claim_unique_name(&state, "old.png").await.unwrap();
        assert_ne!(reserved, "old.png");
        std::fs::write(&path, b"retry").unwrap();
        crate::jobs::cleanup_account_files(&state.pool, public)
            .await
            .unwrap();
        assert!(!path.exists());
        assert_eq!(count("account_file_deletions").await, 0);
        std::fs::remove_file(public.join(reserved)).unwrap();
        std::fs::remove_dir(public).unwrap();
        std::fs::remove_dir(&state.paths.data).unwrap();
    }

    #[tokio::test]
    async fn quota_eviction_protects_recent_attachments_and_rolls_back_if_insufficient() {
        let pool = crate::db::memory().await;
        sqlx::raw_sql(
            "INSERT INTO users (id, identity, name, password, created_at, last_login_at)
             VALUES (10, 'sender', 'Sender', 'unused', 0, 0);
             INSERT INTO channels (id, type, name, private, position, created_at, is_dm_channel)
             VALUES (90, 'TEXT', 'Chat', 0, 0, 0, 0);
             INSERT INTO messages (id, channel_id, content, user_id, created_at)
             VALUES (90, 90, 'attachment', 10, 0);
             INSERT INTO files (id, name, original_name, md5, user_id, size, mime_type, extension, created_at)
             VALUES (90, 'old.txt', 'old.txt', 'old', 10, 5, 'text/plain', 'txt', 0),
                    (91, 'recent.txt', 'recent.txt', 'recent', 10, 5, 'text/plain', 'txt', 0);
             INSERT INTO message_files (message_id, file_id, created_at)
             VALUES (90, 90, 0), (90, 91, 0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("UPDATE message_files SET created_at = ? WHERE file_id = 91")
            .bind(now_millis() - 59 * 24 * 60 * 60 * 1000)
            .execute(&pool)
            .await
            .unwrap();
        let settings = serde_json::json!({"storageQuota": 10, "storageOverflowAction": "delete"});
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
        assert!(
            storage_limits(&mut tx, settings.as_object().unwrap(), 10, 6)
                .await
                .is_err()
        );
        tx.rollback().await.unwrap();
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM files WHERE id >= 90")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 2);
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
        assert!(
            storage_limits(&mut tx, settings.as_object().unwrap(), 10, 5)
                .await
                .unwrap()
        );
        tx.commit().await.unwrap();

        let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM files WHERE id >= 90")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(ids, [91]);
        let queued: Vec<String> = sqlx::query_scalar("SELECT name FROM account_file_deletions")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(queued, ["old.txt"]);
    }

    #[test]
    fn names() {
        assert_eq!(
            sanitize_upload_name("..%2F..%2Fetc%2Fpasswd").as_deref(),
            Some("passwd")
        );
        assert_eq!(
            sanitize_upload_name("a\\b\\c.txt").as_deref(),
            Some("c.txt")
        );
        assert_eq!(sanitize_upload_name(".."), None);
        assert_eq!(safe_file_name("a:b?.png"), "a_b_.png");
        assert_eq!(safe_file_name("..."), "file");
        assert_eq!(normalized_extension("Photo.JPG"), ".jpg");
        assert_eq!(normalized_extension(".bashrc"), "");
        assert_eq!(extname("archive.tar.gz"), ".gz");
        assert_eq!(megabytes(3 * 1024 * 1024), "3");
        assert_eq!(mime_type(FsPath::new("a.png")), "image/png");
        assert_eq!(mime_type(FsPath::new("a.txt")), "text/plain;charset=utf-8");
    }
}
