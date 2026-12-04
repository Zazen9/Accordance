//! The server settings row (`db/queries/server.ts`): the full joined settings for the
//! server's own use, and the public subset sent to clients.

use crate::{schema, state::AppState};
use serde_json::{Map, Value, json};

/// `getSettings`: the settings row with its `logo` file (or null)
pub async fn get(state: &AppState) -> Result<Map<String, Value>, sqlx::Error> {
    let sql = format!(
        "SELECT s.*, {} FROM settings s LEFT JOIN files f ON f.id = s.logo_id LIMIT 1",
        schema::select_list("files", "f", "logo_")
    );
    let row = sqlx::query(&sql).fetch_one(&state.pool).await?;
    let mut settings = schema::row("settings", &row);

    settings.insert("logo".into(), schema::joined("files", &row, "logo_"));
    // Keep the legacy field for clients while applying the same policy to old databases.
    settings.insert("storageSignedUrlsEnabled".into(), Value::Bool(true));
    Ok(settings)
}

fn field<'a>(settings: &'a Map<String, Value>, key: &str) -> &'a Value {
    settings.get(key).unwrap_or(&Value::Null)
}

/// `getPublicSettings`
pub fn public(state: &AppState, settings: &Map<String, Value>) -> Value {
    let description = match field(settings, "description") {
        Value::Null => Value::from(""),
        other => other.clone(),
    };

    json!({
        "description": description,
        "name": field(settings, "name"),
        "serverId": field(settings, "serverId"),
        "storageUploadEnabled": field(settings, "storageUploadEnabled"),
        "directMessagesEnabled": field(settings, "directMessagesEnabled"),
        "storageQuota": field(settings, "storageQuota"),
        "storageUploadMaxFileSize": field(settings, "storageUploadMaxFileSize"),
        "storageFileSharingInDirectMessages": field(settings, "storageFileSharingInDirectMessages"),
        "storageMaxAvatarSize": field(settings, "storageMaxAvatarSize"),
        "storageMaxBannerSize": field(settings, "storageMaxBannerSize"),
        "storageMaxFilesPerMessage": field(settings, "storageMaxFilesPerMessage"),
        "storageSpaceQuotaByUser": field(settings, "storageSpaceQuotaByUser"),
        "storageOverflowAction": field(settings, "storageOverflowAction"),
        "enablePlugins": field(settings, "enablePlugins"),
        "webRtcSimulcastEnabled": field(settings, "webRtcSimulcastEnabled"),
        "webRtcMaxBitrate": state.config.web_rtc.max_bitrate,
        "enableSearch": field(settings, "enableSearch"),
        "showWelcomeDialog": field(settings, "showWelcomeDialog"),
        "storageSignedUrlsEnabled": field(settings, "storageSignedUrlsEnabled"),
    })
}

/// `signAsset` (`helpers/files-crypto.ts`): adds a time-limited access token to a public
/// asset (avatar, banner, logo, emoji) when signed links cover assets
pub fn sign_asset(state: &AppState, settings: &Map<String, Value>, file: Value) -> Value {
    if field(settings, "storageSignedUrlsIncludeAssets").as_bool() == Some(true) {
        sign_file(state, settings, file, false)
    } else {
        file
    }
}

pub fn sign_message_file(state: &AppState, settings: &Map<String, Value>, file: Value) -> Value {
    sign_file(state, settings, file, true)
}

pub fn file_expiry(settings: &Map<String, Value>, now: i64) -> i64 {
    let ttl = field(settings, "storageSignedUrlsTtlSeconds")
        .as_i64()
        .filter(|ttl| *ttl > 0)
        .unwrap_or(3600)
        .min(86_400);
    now + ttl * 1000
}

fn sign_file(
    state: &AppState,
    settings: &Map<String, Value>,
    file: Value,
    attachment: bool,
) -> Value {
    let Value::Object(mut file) = file else {
        return file;
    };

    if let Some(id) = file.get("id").and_then(Value::as_i64) {
        let expires_at = file_expiry(settings, crate::db::now_millis());

        file.insert(
            "_accessToken".into(),
            Value::from(file_token(&state.secret, id, expires_at, attachment)),
        );
        file.insert("_accessTokenExpiresAt".into(), Value::from(expires_at));
    }

    Value::Object(file)
}

/// HMAC-SHA256 over the file ID and expiry. Attachments use a distinct scope
/// so signatures issued for profile or emoji assets cannot unlock them.
pub fn file_token(secret: &str, file_id: i64, expires_at: i64, attachment: bool) -> String {
    use hmac::{Hmac, Mac};

    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).expect("any key length");
    if attachment {
        mac.update(b"message-attachment:");
    }
    mac.update(format!("{file_id}:{expires_at}").as_bytes());
    hex::encode(mac.finalize().into_bytes())
}
