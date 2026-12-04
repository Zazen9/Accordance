//! Account removal for administrators and for the account owner.

use super::{Session, TrpcError, error::invariant, validation};
use crate::{
    auth,
    db::account_deletion,
    files, permissions,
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
    // Accept the old request shape. Every account removal now purges its data.
    if let Some(value) = object.get("wipe")
        && !value.is_boolean()
    {
        issues.check(Err(validation::invalid_type(
            "boolean",
            Some(value),
            json!(["wipe"]),
        )));
    }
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

    account_deletion::purge(&mut tx, user_id, false).await?;
    tx.commit().await?;
    state.account_file_cleanup.notify_one();

    const REASON: &str = "Your account has been deleted";
    if own {
        state
            .presence
            .disconnect_user_after(user_id, 4000, REASON, Duration::from_secs(1));
    } else {
        state.presence.disconnect_user(user_id, 4000, REASON);
    }
    state.pubsub.publish(
        events::USER_DELETE,
        json!({ "isWipe": true, "userId": user_id }),
    );
    files::remove_user_temporary_files(state, user_id).await;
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
