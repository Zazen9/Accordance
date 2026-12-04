//! Account removal for administrators and for the account owner.

use super::{Session, TrpcError, error::invariant, validation};
use crate::{
    auth,
    db::now_millis,
    permissions, publishers,
    queries::{DELETED_USER_IDENTITY_AND_NAME, OWNER_ROLE_ID},
    state::events,
};
use serde_json::{Value, json};
use std::time::Duration;

type Result<T> = std::result::Result<T, TrpcError>;

pub async fn delete(session: &Session, input: Option<Value>, own: bool) -> Result<()> {
    let object = input
        .as_ref()
        .and_then(Value::as_object)
        .ok_or_else(|| validation::invalid_type("object", input.as_ref(), json!([])))?;
    let mut issues = validation::Issues::default();
    let mut password = None;
    let mut target = session.user.id as f64;
    if own {
        if let Some(field) = object.get("password") {
            match field.as_str() {
                Some(value) => {
                    password = Some(value);
                    issues.check(validation::string_length("password", value, 0, 128));
                }
                None => issues.check(Err(validation::invalid_type(
                    "string",
                    Some(field),
                    json!(["password"]),
                ))),
            }
        }
    } else {
        let field = object.get("userId");
        match field.and_then(Value::as_f64) {
            Some(value) => target = value,
            None => issues.check(Err(validation::invalid_type(
                "number",
                field,
                json!(["userId"]),
            ))),
        }
    }
    let wipe = match object.get("wipe") {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(value) => {
            issues.check(Err(validation::invalid_type(
                "boolean",
                Some(value),
                json!(["wipe"]),
            )));
            false
        }
    };
    issues.finish()?;

    let state = &session.state;
    let actor = session.user.id;
    if !own {
        permissions::needs_permission(&state.pool, actor, "MANAGE_USERS").await?;
        invariant(
            target != actor as f64,
            "BAD_REQUEST",
            "You cannot delete yourself.",
        )?;
    }
    let missing = || {
        TrpcError::new(
            "NOT_FOUND",
            if own {
                "User not found"
            } else {
                "User not found."
            },
        )
    };
    let mut verified_hash = None;
    if own {
        let (hash, password_set): (String, bool) =
            sqlx::query_as("SELECT password, password_set FROM users WHERE id = ?")
                .bind(actor)
                .fetch_optional(&state.pool)
                .await?
                .ok_or_else(missing)?;
        ensure_self_removable(
            crate::queries::get_user_role_ids(&state.pool, actor)
                .await?
                .contains(&OWNER_ROLE_ID),
        )?;
        if password_set {
            let password = password
                .filter(|password| !password.is_empty())
                .ok_or_else(password_error)?
                .to_owned();
            let hash_to_check = hash.clone();
            let valid =
                tokio::task::spawn_blocking(move || auth::verify_argon2(&password, &hash_to_check))
                    .await
                    .map_err(TrpcError::internal)?;
            if !valid {
                return Err(password_error());
            }
            verified_hash = Some(hash);
        }
    }

    // Keep the permission-sensitive checks and the database changes in one write
    // transaction. Password hashing runs before taking the SQLite writer lock.
    let mut tx = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    let (user_id, identity, is_owner): (i64, String, bool) = sqlx::query_as(
        "SELECT id, identity, EXISTS (SELECT 1 FROM user_roles WHERE user_id = users.id AND role_id = ?)
         FROM users WHERE id = ?",
    )
    .bind(OWNER_ROLE_ID)
    .bind(target)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(missing)?;
    invariant(
        identity != DELETED_USER_IDENTITY_AND_NAME,
        "BAD_REQUEST",
        "Cannot delete the deleted user placeholder.",
    )?;
    if own {
        ensure_self_removable(is_owner)?;
        let still_verified: bool = sqlx::query_scalar(
            "SELECT password_set = 0 OR COALESCE(password = ?, 0) FROM users WHERE id = ?",
        )
        .bind(verified_hash)
        .bind(user_id)
        .fetch_one(&mut *tx)
        .await?;
        if !still_verified {
            return Err(password_error());
        }
    } else if is_owner || crate::db::system_user::is(&mut *tx, user_id).await? {
        let actor_is_owner: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM user_roles WHERE user_id = ? AND role_id = ?)",
        )
        .bind(actor)
        .bind(OWNER_ROLE_ID)
        .fetch_one(&mut *tx)
        .await?;
        invariant(
            actor_is_owner,
            "FORBIDDEN",
            "Only users with the owner role can act on the server owner.",
        )?;
    }

    let placeholder: Option<i64> = sqlx::query_scalar("SELECT id FROM users WHERE identity = ?")
        .bind(DELETED_USER_IDENTITY_AND_NAME)
        .fetch_optional(&mut *tx)
        .await?;
    let deleted_user_id = if let Some(id) = placeholder {
        id
    } else {
        let now = now_millis();
        sqlx::query_scalar(
            "INSERT INTO users (identity, name, password, created_at, last_login_at)
             VALUES (?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(DELETED_USER_IDENTITY_AND_NAME)
        .bind(DELETED_USER_IDENTITY_AND_NAME)
        .bind(uuid::Uuid::now_v7().to_string())
        .bind(now)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?
    };

    if !wipe {
        sqlx::query(
            "DELETE FROM message_reactions AS original WHERE user_id = ? AND EXISTS (
                SELECT 1 FROM message_reactions AS placeholder
                WHERE placeholder.user_id = ? AND placeholder.message_id = original.message_id
                  AND placeholder.emoji = original.emoji
            )",
        )
        .bind(user_id)
        .bind(deleted_user_id)
        .execute(&mut *tx)
        .await?;
        for table in ["messages", "emojis", "message_reactions", "files"] {
            sqlx::query(&format!("UPDATE {table} SET user_id = ? WHERE user_id = ?"))
                .bind(deleted_user_id)
                .bind(user_id)
                .execute(&mut *tx)
                .await?;
        }
    }
    sqlx::query("DELETE FROM users WHERE id = ?")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    const REASON: &str = "Your account has been deleted";
    if own {
        state
            .presence
            .disconnect_user_after(user_id, 4000, REASON, Duration::from_secs(1));
    } else {
        state.presence.disconnect_user(user_id, 4000, REASON);
    }
    if placeholder.is_none() {
        publishers::publish_user(state, deleted_user_id, events::USER_CREATE).await?;
    }
    state.pubsub.publish(
        events::USER_DELETE,
        json!({
            "isWipe": wipe,
            "userId": user_id,
            "deletedUserId": deleted_user_id,
        }),
    );
    // the user row is gone, so this write fails on its foreign key as the reference's
    // does; kept for parity
    state.activity.log(
        "USER_DELETED",
        Some(user_id),
        json!({ "reason": "Your account has been deleted", "deletedBy": session.user.id }),
    );
    Ok(())
}

fn ensure_self_removable(is_owner: bool) -> Result<()> {
    invariant(
        !is_owner,
        "FORBIDDEN",
        "The server owner's account can't be deleted.",
    )
}

fn password_error() -> TrpcError {
    super::profile::field_error("password", "Password is incorrect")
}
