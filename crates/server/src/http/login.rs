//! `POST /login` (`http/login.ts`): signs in with identity and password, registering
//! unknown identities while registration is open or the invite is valid, and answers
//! `{ success: true, token }`. Plugin hooks, OIDC and activity logging follow in S4.

use super::{field_errors, json_error};
use crate::{auth, db::now_millis, queries, state::AppState};
use axum::{
    Extension, Json,
    body::Bytes,
    extract::{ConnectInfo, Request, State},
    http::StatusCode,
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::json;
use sqlx::Row;
use std::net::{IpAddr, SocketAddr};

const GENERIC_LOGIN_ERROR: &str = "Invalid credentials";

#[derive(Deserialize)]
struct Body {
    identity: Option<serde_json::Value>,
    password: Option<serde_json::Value>,
    invite: Option<String>,
}

/// the zod schema: identity trimmed, lowercased, non-empty; password 4 to 128 characters
fn validate(body: &Body) -> Result<(String, String), Box<Response>> {
    let mut errors = Vec::new();

    let identity = match &body.identity {
        Some(serde_json::Value::String(identity)) => {
            let identity = identity.trim().to_lowercase();

            if identity.is_empty() {
                errors.push((
                    "identity",
                    "Identity must be at least 1 character long".to_owned(),
                ));
            }
            identity
        }
        _ => {
            errors.push((
                "identity",
                "Invalid input: expected string, received undefined".to_owned(),
            ));
            String::new()
        }
    };

    let password = match &body.password {
        Some(serde_json::Value::String(password)) => {
            let length = password.chars().count();

            if length < 4 {
                errors.push((
                    "password",
                    "Password must be at least 4 characters long".to_owned(),
                ));
            } else if length > 128 {
                errors.push((
                    "password",
                    "Too big: expected string to have <=128 characters".to_owned(),
                ));
            }
            password.clone()
        }
        _ => {
            errors.push((
                "password",
                "Invalid input: expected string, received undefined".to_owned(),
            ));
            String::new()
        }
    };

    if errors.is_empty() {
        Ok((identity, password))
    } else {
        Err(Box::new(field_errors(errors)))
    }
}

fn invalid(field: &'static str, message: &str) -> Response {
    field_errors([(field, message.to_owned())])
}

#[derive(Clone, Copy)]
pub struct LoginIp(IpAddr);

pub async fn limit(State(state): State<AppState>, mut request: Request, next: Next) -> Response {
    use crate::login_limits::Rejection;

    if let Some(ConnectInfo(peer)) = request.extensions().get::<ConnectInfo<SocketAddr>>() {
        let ip = super::client_ip(&state, *peer, request.headers());
        if let Some(settings) = state.rate_limits.active()
            && let Err(error) = state.login_limits.check(ip, settings)
        {
            let (wait, message) = match error {
                Rejection::Rate(wait) => {
                    (wait, "Too many login attempts. Please try again shortly.")
                }
                Rejection::Lockout(wait) => (
                    wait,
                    "Too many failed login attempts. Please try again later.",
                ),
            };
            return super::too_many_requests(wait, message);
        }
        request.extensions_mut().insert(LoginIp(ip));
    }
    next.run(request).await
}

pub async fn login(
    State(state): State<AppState>,
    ip: Option<Extension<LoginIp>>,
    body: Bytes,
) -> Response {
    let body: Body = if body.is_empty() {
        Body {
            identity: None,
            password: None,
            invite: None,
        }
    } else {
        match serde_json::from_slice(&body) {
            Ok(body) => body,
            Err(_) => {
                return json_error(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error");
            }
        }
    };

    let (identity, password) = match validate(&body) {
        Ok(values) => values,
        Err(response) => return *response,
    };

    match sign_in(
        &state,
        &identity,
        &password,
        body.invite.as_deref(),
        ip.map(|Extension(ip)| ip.0),
    )
    .await
    {
        Ok(Ok(token)) => Json(json!({ "success": true, "token": token })).into_response(),
        Ok(Err(response)) => response,
        Err(error) => {
            tracing::error!("login: {error}");
            json_error(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error")
        }
    }
}

async fn sign_in(
    state: &AppState,
    identity: &str,
    password: &str,
    invite: Option<&str>,
    ip: Option<IpAddr>,
) -> Result<Result<String, Response>, String> {
    let error = |error: sqlx::Error| error.to_string();

    if identity == queries::DELETED_USER_IDENTITY_AND_NAME {
        return Ok(Err(invalid("identity", "This identity is reserved")));
    }

    let pool = &state.pool;
    let mut user = queries::get_user_by_identity(pool, identity)
        .await
        .map_err(error)?;

    if user.is_none() {
        let allow_new_users: bool =
            sqlx::query_scalar::<_, i64>("SELECT allow_new_users FROM settings LIMIT 1")
                .fetch_one(pool)
                .await
                .map_err(error)?
                != 0;
        let invite = check_invite(state, invite).await.map_err(error)?;

        if !allow_new_users && invite.is_err() {
            // as long as checking a real password, so the answer does not reveal that
            // the identity is unknown
            let password = password.to_owned();
            let _ = tokio::task::spawn_blocking(move || auth::verify_argon2(&password, DUMMY_HASH))
                .await;

            tracing::info!("login attempt for an unknown identity blocked");
            if let (Some(ip), Some(settings)) = (ip, state.rate_limits.active()) {
                state.login_limits.failure(ip, settings);
            }
            return Ok(Err(invalid("identity", GENERIC_LOGIN_ERROR)));
        }

        let hashed = {
            let password = password.to_owned();
            tokio::task::spawn_blocking(move || auth::hash_password(&password))
                .await
                .map_err(|error| error.to_string())??
        };

        let invite = invite.ok();
        let user_id = create_user(state, identity, &hashed, invite.as_ref())
            .await
            .map_err(error)?;

        let Some(created) = queries::get_user_by_id(pool, user_id)
            .await
            .map_err(error)?
        else {
            return Err("user registration failed".into());
        };

        if let Err(error) =
            crate::publishers::publish_user(state, user_id, crate::state::events::USER_CREATE).await
        {
            tracing::error!("publishing the new user: {error}");
        }
        if let Some(invite) = &invite {
            state.activity.log_with_ip(
                "USED_INVITE",
                Some(user_id),
                json!({ "code": invite.code }),
                ip.map(|ip| ip.to_canonical().to_string()),
            );
        }
        user = Some(created);
    }

    let user = user.expect("found or created above");

    let matches = if user.password.starts_with("$argon2") {
        let (password, hash) = (password.to_owned(), user.password.clone());
        tokio::task::spawn_blocking(move || auth::verify_argon2(&password, &hash))
            .await
            .unwrap_or(false)
    } else {
        // the legacy unsalted SHA-256 hashes, upgraded to argon2 on a correct password
        let matches = auth::safe_compare(&auth::sha256_hex(password), &user.password);

        if matches {
            let password = password.to_owned();
            let hashed = tokio::task::spawn_blocking(move || auth::hash_password(&password))
                .await
                .map_err(|error| error.to_string())??;

            sqlx::query("UPDATE users SET password = ? WHERE id = ?")
                .bind(hashed)
                .bind(user.id)
                .execute(pool)
                .await
                .map_err(error)?;

            tracing::info!("upgraded the legacy password hash of user {}", user.id);
        }

        matches
    };

    if !matches {
        tracing::info!("failed login attempt for user {}", user.id);
        if let (Some(ip), Some(settings)) = (ip, state.rate_limits.active()) {
            state.login_limits.failure(ip, settings);
        }
        return Ok(Err(invalid("identity", GENERIC_LOGIN_ERROR)));
    }

    if user.banned {
        let reason: Option<String> =
            sqlx::query_scalar("SELECT ban_reason FROM users WHERE id = ?")
                .bind(user.id)
                .fetch_one(pool)
                .await
                .map_err(error)?;

        return Ok(Err(invalid(
            "identity",
            &format!(
                "Identity banned: {}",
                reason
                    .filter(|r| !r.is_empty())
                    .unwrap_or_else(|| "No reason provided".into())
            ),
        )));
    }

    Ok(Ok(auth::sign_token(
        &state.secret,
        user.id,
        user.token_version,
    )?))
}

/// a fixed argon2id hash with the server's parameters, only for timing
const DUMMY_HASH: &str = "$argon2id$v=19$m=65536,t=2,p=1$noJmdE2p2OlB33GZAExx510q+tU8KKZmrZopYc9N08A$+sMXS0c1ahAXlbWkrYS6E3oKWFinoHsPL/kgNuk9I3k";

struct Invite {
    code: String,
}

/// `isInviteValid`
async fn check_invite(
    state: &AppState,
    code: Option<&str>,
) -> Result<Result<Invite, &'static str>, sqlx::Error> {
    let Some(code) = code.filter(|code| !code.is_empty()) else {
        return Ok(Err("Invalid invite code"));
    };

    let Some(row) =
        sqlx::query("SELECT code, expires_at, max_uses, uses FROM invites WHERE code = ? LIMIT 1")
            .bind(code)
            .fetch_optional(&state.pool)
            .await?
    else {
        return Ok(Err("Invite code not found"));
    };

    let expires_at: Option<i64> = row.get("expires_at");
    let max_uses: Option<i64> = row.get("max_uses");
    let uses: i64 = row.get("uses");

    if expires_at.is_some_and(|at| at != 0 && at < now_millis()) {
        return Ok(Err("Invite code has expired"));
    }

    if max_uses.is_some_and(|max| max != 0 && uses >= max) {
        return Ok(Err("Invite code has reached maximum uses"));
    }

    Ok(Ok(Invite {
        code: row.get("code"),
    }))
}

/// `createUser`: the account with the default role (and the invite's), every channel
/// marked read up to its latest top-level message, and the invite's use counted
async fn create_user(
    state: &AppState,
    identity: &str,
    hashed_password: &str,
    invite: Option<&Invite>,
) -> Result<i64, sqlx::Error> {
    let now = now_millis();
    let default_role: Option<i64> =
        sqlx::query_scalar("SELECT id FROM roles WHERE is_default = 1 LIMIT 1")
            .fetch_optional(&state.pool)
            .await?;
    let Some(default_role) = default_role else {
        return Err(sqlx::Error::RowNotFound);
    };
    // 10000 to 109998, as the reference server's Math.random based suffix
    let suffix = 10000 + (uuid::Uuid::now_v7().as_u128() % 99999) as i64;
    let name = format!("AccordanceUser{suffix}");

    let mut tx = state.pool.begin().await?;

    let invite_role = if let Some(invite) = invite {
        let (role_id,): (Option<i64>,) = sqlx::query_as(
            "UPDATE invites SET uses = uses + 1
             WHERE code = ? AND (max_uses IS NULL OR max_uses = 0 OR uses < max_uses)
               AND (expires_at IS NULL OR expires_at = 0 OR expires_at >= ?)
             RETURNING role_id",
        )
        .bind(&invite.code)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
        role_id
    } else {
        None
    };

    let user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (name, identity, password_set, created_at, last_login_at, password)
         VALUES (?, ?, 1, ?, ?, ?) RETURNING id",
    )
    .bind(&name)
    .bind(identity)
    .bind(now)
    .bind(now)
    .bind(hashed_password)
    .fetch_one(&mut *tx)
    .await?;

    let mut roles = vec![default_role];
    if let Some(role) = invite_role
        && role != default_role
    {
        roles.push(role);
    }

    for role in roles {
        sqlx::query("INSERT INTO user_roles (role_id, user_id, created_at) VALUES (?, ?, ?)")
            .bind(role)
            .bind(user_id)
            .bind(now)
            .execute(&mut *tx)
            .await?;
    }

    sqlx::query(
        "INSERT INTO channel_read_states (channel_id, user_id, last_read_message_id, last_read_at)
         SELECT c.id, ?, latest, ? FROM (
             SELECT channels.id,
                    (SELECT max(m.id) FROM messages m
                     WHERE m.channel_id = channels.id AND m.parent_message_id IS NULL) AS latest
             FROM channels
         ) c WHERE latest IS NOT NULL",
    )
    .bind(user_id)
    .bind(now)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(user_id)
}
