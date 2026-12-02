//! The signed-in user's own profile (`users.update`, `users.updatePassword`,
//! `users.changeAvatar`, `users.changeBanner`; `helpers/update-user-profile.ts`,
//! `helpers/change-user-image.ts`). Not ported: plugin `beforeProfileUpdate` hooks and
//! events, the password rate limit, and the activity log (S4).

use super::{
    Session, TrpcError,
    validation::{Issues, regex_error, size_error, string_length},
};
use crate::{
    auth,
    files::{self, SaveType},
    permissions, publishers,
    state::events,
};
use serde::Deserialize;
use serde_json::json;

type Result<T> = std::result::Result<T, TrpcError>;

pub(crate) const MAX_USER_NAME_LENGTH: usize = 24;
const MAX_BIO_LENGTH: usize = 160;
const KICKED: u16 = 4000;

static HEX_COLOR: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"^#([A-Fa-f0-9]{6}|[A-Fa-f0-9]{3})$").unwrap());

/// `ctx.throwValidationError`: one custom issue, compact JSON
pub(super) fn field_error(field: &str, message: &str) -> TrpcError {
    TrpcError::new(
        "BAD_REQUEST",
        &json!([{ "code": "custom", "path": [field], "message": message }]).to_string(),
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInput {
    name: String,
    profile_color: String,
    bio: Option<String>,
}

pub(crate) fn trim_name(name: &str) -> &str {
    name.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}')
}

/// `users.update`: name (trimmed), profile colour and bio (cleared when not sent)
pub async fn update(session: &Session, input: UpdateInput) -> Result<()> {
    let name = trim_name(&input.name);

    let mut issues = Issues::default();

    issues.check(string_length("name", name, 1, MAX_USER_NAME_LENGTH));
    if name == crate::queries::DELETED_USER_IDENTITY_AND_NAME {
        issues.push(json!({ "code": "custom", "path": ["name"], "message": "Protected username" }));
    }
    if !HEX_COLOR.is_match(&input.profile_color) {
        issues.check(Err(regex_error(
            "profileColor",
            "/^#([A-Fa-f0-9]{6}|[A-Fa-f0-9]{3})$/",
            "Invalid hex color",
        )));
    }
    if let Some(bio) = &input.bio
        && bio.encode_utf16().count() > MAX_BIO_LENGTH
    {
        issues.check(Err(size_error("string", "bio", false, MAX_BIO_LENGTH)));
    }
    issues.finish()?;

    let state = session.state();
    let updated = sqlx::query("UPDATE users SET name = ?, bio = ?, profile_color = ? WHERE id = ?")
        .bind(name)
        .bind(&input.bio)
        .bind(&input.profile_color)
        .bind(session.user.id)
        .execute(&state.pool)
        .await?;

    if updated.rows_affected() == 0 {
        return Err(TrpcError::new("NOT_FOUND", "User not found"));
    }

    publishers::publish_user(state, session.user.id, events::USER_UPDATE).await?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasswordInput {
    current_password: String,
    new_password: String,
    confirm_new_password: String,
}

/// `users.updatePassword`: a new argon2 hash, and every sign-in token and connection of
/// the user ends (their token version moves on)
pub async fn update_password(session: &Session, input: PasswordInput) -> Result<()> {
    let mut issues = Issues::default();
    issues.check(string_length(
        "currentPassword",
        &input.current_password,
        4,
        128,
    ));
    issues.check(string_length("newPassword", &input.new_password, 4, 128));
    issues.check(string_length(
        "confirmNewPassword",
        &input.confirm_new_password,
        4,
        128,
    ));
    issues.finish()?;

    let state = session.state();
    let user_id = session.user.id;
    let row: Option<(String, i64)> =
        sqlx::query_as("SELECT password, password_set FROM users WHERE id = ?")
            .bind(user_id)
            .fetch_optional(&state.pool)
            .await?;
    let Some((hash, password_set)) = row else {
        return Err(TrpcError::new("NOT_FOUND", "User not found"));
    };

    if password_set == 0 {
        return Err(TrpcError::new(
            "FORBIDDEN",
            "This account signs in through an identity provider, so it has no password to change",
        ));
    }

    let current = input.current_password.clone();
    let valid = tokio::task::spawn_blocking(move || auth::verify_argon2(&current, &hash))
        .await
        .unwrap_or(false);

    if !valid {
        return Err(field_error(
            "currentPassword",
            "Current password is incorrect",
        ));
    }
    if input.new_password != input.confirm_new_password {
        return Err(field_error(
            "confirmNewPassword",
            "New password and confirmation do not match",
        ));
    }
    if input.new_password == input.current_password {
        return Err(field_error(
            "newPassword",
            "New password must be different from the current one",
        ));
    }

    let new_password = input.new_password.clone();
    let hashed = tokio::task::spawn_blocking(move || auth::hash_password(&new_password))
        .await
        .map_err(TrpcError::internal)?
        .map_err(TrpcError::internal)?;

    sqlx::query("UPDATE users SET password = ?, token_version = token_version + 1 WHERE id = ?")
        .bind(hashed)
        .bind(user_id)
        .execute(&state.pool)
        .await?;

    state.activity.log(
        "USER_UPDATED_PASSWORD",
        Some(user_id),
        crate::activity_log::empty(),
    );

    // after the answer is on its way, as the reference closes them on the next tick
    let state = state.clone();
    tokio::spawn(async move {
        tokio::task::yield_now().await;
        state
            .presence
            .disconnect_user(user_id, KICKED, "Your password was changed");
    });

    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageInput {
    file_id: Option<String>,
}

/// `changeUserImage`: a new avatar or banner from an uploaded image, or none. Setting
/// one needs `SET_PROFILE_IMAGE`; removing stays open to everyone
pub async fn change_image(session: &Session, input: ImageInput, banner: bool) -> Result<()> {
    let state = session.state();
    let user_id = session.user.id;

    if input.file_id.is_some() {
        permissions::needs_permission(&state.pool, user_id, "SET_PROFILE_IMAGE").await?;
    }

    let column = if banner { "banner_id" } else { "avatar_id" };
    let previous: Option<Option<i64>> =
        sqlx::query_scalar(&format!("SELECT {column} FROM users WHERE id = ?"))
            .bind(user_id)
            .fetch_optional(&state.pool)
            .await?;
    let Some(previous) = previous else {
        return Err(TrpcError::new("NOT_FOUND", "User not found"));
    };

    let kind = if banner {
        SaveType::Banner
    } else {
        SaveType::Avatar
    };
    let next =
        files::save_replacement_image(state, user_id, kind, input.file_id.as_deref()).await?;

    sqlx::query(&format!("UPDATE users SET {column} = ? WHERE id = ?"))
        .bind(next)
        .bind(user_id)
        .execute(&state.pool)
        .await?;

    if let Some(previous) = previous {
        files::remove_file(state, previous).await?;
    }

    publishers::publish_user(state, user_id, events::USER_UPDATE).await?;
    Ok(())
}
