//! The procedures ported so far, by path. Each is named after its reference file
//! (`routers/<domain>/<name>.ts`). Unknown paths answer as tRPC does.

use super::{Session, TrpcError, channel_admin, error::invariant, procedures};
use crate::{
    auth, permissions, queries,
    rate_limits::RateLimitSettings,
    settings,
    state::{Event, events},
};
use futures::{Stream, StreamExt, stream::BoxStream};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio_stream::wrappers::{BroadcastStream, errors::BroadcastStreamRecvError};

type Result<T> = std::result::Result<T, TrpcError>;

async fn presence_modes(
    state: &crate::state::AppState,
) -> Result<std::collections::HashMap<i64, String>> {
    Ok(
        sqlx::query_as("SELECT id, presence_mode FROM users WHERE presence_mode <> 'automatic'")
            .fetch_all(&state.pool)
            .await?
            .into_iter()
            .collect(),
    )
}

fn not_found(kind: &str, path: &str) -> TrpcError {
    TrpcError::new(
        "NOT_FOUND",
        &format!("No \"{kind}\"-procedure on path \"{path}\""),
    )
}

/// `protectedProcedure`'s `authMiddleware`
fn authenticated(session: &Session) -> Result<()> {
    invariant(
        session.is_authenticated(),
        "UNAUTHORIZED",
        "You must be authenticated to perform this action.",
    )
}

fn check_rate_limit(session: &Session, path: &str) -> Result<()> {
    session
        .state
        .rate_limits
        .check_procedure(path, session.user.id)
        .map_err(|_| {
            TrpcError::new(
                "TOO_MANY_REQUESTS",
                "Too many requests. Please try again shortly.",
            )
        })
}

/// for inputs whose fields are all optional, which clients may send as no input at all
fn parse_or_empty<T: for<'de> Deserialize<'de>>(input: Option<Value>) -> Result<T> {
    parse(Some(
        input.filter(|v| !v.is_null()).unwrap_or_else(|| json!({})),
    ))
}

pub(super) fn parse<T: for<'de> Deserialize<'de>>(input: Option<Value>) -> Result<T> {
    serde_json::from_value(input.unwrap_or(Value::Null))
        .map_err(|error| TrpcError::new("BAD_REQUEST", &error.to_string()))
}

fn parse_user_id(input: Option<Value>) -> Result<f64> {
    let object = input
        .as_ref()
        .and_then(Value::as_object)
        .ok_or_else(|| super::validation::invalid_type("object", input.as_ref(), json!([])))?;
    let id = object.get("userId");
    id.and_then(Value::as_f64)
        .ok_or_else(|| super::validation::invalid_type("number", id, json!(["userId"])))
}

async fn get_user_info(session: &Session, input: Option<Value>) -> Result<Value> {
    let id = parse_user_id(input)?;
    let pool = &session.state.pool;
    permissions::needs_permission(pool, session.user.id, "MANAGE_USERS").await?;
    let sensitive =
        permissions::user_can(pool, session.user.id, "VIEW_USER_SENSITIVE_DATA").await?;
    queries::get_user_info(&session.state, session.user.id, id, sensitive)
        .await?
        .ok_or_else(|| TrpcError::new("NOT_FOUND", "User not found"))
}

async fn get_user_sessions(session: &Session, input: Option<Value>) -> Result<Value> {
    let target = parse_user_id(input)?;
    let pool = &session.state.pool;
    permissions::needs_permission(pool, session.user.id, "MANAGE_USERS").await?;
    let user_id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE id = ?")
        .bind(target)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| TrpcError::new("NOT_FOUND", "User not found"))?;
    let sensitive =
        permissions::user_can(pool, session.user.id, "VIEW_USER_SENSITIVE_DATA").await?;
    Ok(session_list(session, user_id, Some(sensitive)))
}

async fn disconnect_session(session: &Session, input: Option<Value>, admin: bool) -> Result<()> {
    use super::validation::{Issues, invalid_type, size_error};

    let object = input
        .as_ref()
        .and_then(Value::as_object)
        .ok_or_else(|| invalid_type("object", input.as_ref(), json!([])))?;
    let mut issues = Issues::default();
    let mut user_id = session.user.id;
    if admin {
        let field = object.get("userId");
        match field.and_then(Value::as_f64) {
            Some(id) if id.fract() == 0.0 && id >= 1.0 && id < i64::MAX as f64 => {
                user_id = id as i64;
            }
            Some(_) => user_id = 0,
            None => issues.check(Err(invalid_type("number", field, json!(["userId"])))),
        }
    }

    let field = object.get("sessionId");
    let session_id = field.and_then(Value::as_str);
    match session_id {
        Some(id) if id.encode_utf16().count() > 64 => {
            issues.check(Err(size_error("string", "sessionId", false, 64)));
        }
        None => issues.check(Err(invalid_type("string", field, json!(["sessionId"])))),
        _ => {}
    }

    let mut reason = "Disconnected from another session.";
    let mut given_reason = None;
    if admin {
        reason = "";
        if let Some(field) = object.get("reason") {
            match field.as_str() {
                Some(value) if value.encode_utf16().count() > 256 => {
                    issues.check(Err(size_error("string", "reason", false, 256)));
                }
                Some(value) => {
                    reason = value;
                    given_reason = Some(value);
                }
                None => issues.check(Err(invalid_type("string", Some(field), json!(["reason"])))),
            }
        }
    }
    issues.finish()?;
    let session_id = session_id.expect("session ID passed validation");

    let state = &session.state;
    if admin {
        permissions::needs_permission(&state.pool, session.user.id, "MANAGE_USERS").await?;
    }
    let not_found = || TrpcError::new("NOT_FOUND", "Session not found");
    let connection = state
        .presence
        .session_connection(user_id, session_id)
        .ok_or_else(not_found)?;
    if admin {
        super::roles::assert_can_act_on_user(state, user_id).await?;
    } else {
        invariant(
            connection != session.id,
            "BAD_REQUEST",
            "You cannot disconnect the session you are using.",
        )?;
    }

    invariant(
        state
            .presence
            .disconnect_session(user_id, connection, session_id, reason),
        "NOT_FOUND",
        "Session not found",
    )?;
    if admin {
        state.activity.log(
            "USER_KICKED",
            Some(user_id),
            crate::activity_log::details([
                ("reason", given_reason.map(Value::from)),
                ("kickedBy", Some(Value::from(session.user.id))),
                ("sessionId", Some(Value::from(session_id))),
            ]),
        );
    }
    Ok(())
}

async fn moderate_user(session: &Session, action: &str, input: Option<Value>) -> Result<()> {
    use super::validation::{Issues, invalid_type};
    let object = input
        .as_ref()
        .and_then(Value::as_object)
        .ok_or_else(|| invalid_type("object", input.as_ref(), json!([])))?;
    let mut issues = Issues::default();
    let field = object.get("userId");
    let target = field.and_then(Value::as_f64);
    if target.is_none() {
        issues.check(Err(invalid_type("number", field, json!(["userId"]))));
    }
    let mut reason = None;
    if action != "users.unban"
        && let Some(field) = object.get("reason")
    {
        reason = field.as_str();
        if reason.is_none() {
            issues.check(Err(invalid_type("string", Some(field), json!(["reason"]))));
        }
    }
    issues.finish()?;

    let state = &session.state;
    let pool = &state.pool;
    permissions::needs_permission(pool, session.user.id, "MANAGE_USERS").await?;
    let target = target.expect("user ID passed validation");
    let user = sqlx::query_scalar::<_, i64>("SELECT id FROM users WHERE id = ?")
        .bind(target)
        .fetch_optional(pool)
        .await?;
    let kicking = action == "users.kick";
    let banning = action == "users.ban";
    if !kicking {
        invariant(
            user != Some(session.user.id),
            "BAD_REQUEST",
            if banning {
                "You cannot ban yourself."
            } else {
                "You cannot unban yourself."
            },
        )?;
    }
    let Some(user_id) = user else {
        return Err(TrpcError::new(
            "NOT_FOUND",
            if kicking {
                "User is not connected"
            } else {
                "User not found."
            },
        ));
    };
    super::roles::assert_can_act_on_user(state, user_id).await?;

    if kicking {
        invariant(
            state.presence.is_online(user_id),
            "NOT_FOUND",
            "User is not connected",
        )?;
        let version: i64 = sqlx::query_scalar(
            "UPDATE users SET token_version = token_version + 1 WHERE id = ?
             AND NOT EXISTS (SELECT 1 FROM user_roles WHERE user_id = users.id AND role_id = 1)
             RETURNING token_version",
        )
        .bind(user_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| TrpcError::new("NOT_FOUND", "User is not connected"))?;
        state.presence.disconnect_user_before_version(
            user_id,
            4000,
            reason.unwrap_or_default(),
            Some(version),
        );
    } else {
        if banning {
            let version: i64 = sqlx::query_scalar(
                "UPDATE users SET banned = 1, ban_reason = ?, banned_at = ?,
                 token_version = token_version + 1 WHERE id = ?
                 AND NOT EXISTS (SELECT 1 FROM user_roles WHERE user_id = users.id AND role_id = 1)
                 RETURNING token_version",
            )
            .bind(reason)
            .bind(crate::db::now_millis())
            .bind(user_id)
            .fetch_optional(pool)
            .await?
            .ok_or_else(|| TrpcError::new("NOT_FOUND", "User not found."))?;
            state.presence.disconnect_user_before_version(
                user_id,
                4001,
                reason.unwrap_or_default(),
                Some(version),
            );
        } else {
            let result = sqlx::query(
                "UPDATE users SET banned = 0, ban_reason = NULL, banned_at = NULL WHERE id = ?",
            )
            .bind(user_id)
            .execute(pool)
            .await?;
            invariant(result.rows_affected() > 0, "NOT_FOUND", "User not found.")?;
        }
        crate::publishers::publish_user(state, user_id, events::USER_UPDATE).await?;
    }

    let actor = Some(Value::from(session.user.id));
    let reason = reason.map(Value::from);
    let (kind, details) = if kicking {
        ("USER_KICKED", [("reason", reason), ("kickedBy", actor)])
    } else if banning {
        ("USER_BANNED", [("reason", reason), ("bannedBy", actor)])
    } else {
        ("USER_UNBANNED", [("unbannedBy", actor), ("reason", None)])
    };
    state
        .activity
        .log(kind, Some(user_id), crate::activity_log::details(details));
    Ok(())
}

/// An absent admin permission flag denotes the caller's own sessions.
fn session_list(session: &Session, user_id: i64, admin_sensitive: Option<bool>) -> Value {
    let state = &session.state;
    let voice_channel = state
        .voice
        .runtime_of_user(user_id)
        .map(|runtime| runtime.id);
    Value::Array(
        state
            .presence
            .sessions(user_id, admin_sensitive == Some(true))
            .into_iter()
            .map(|(id, mut details, shared)| {
                details.voice_channel_id = details
                    .voice_channel_id
                    .filter(|channel| Some(*channel) == voice_channel);
                if admin_sensitive == Some(false) {
                    details.ip = None;
                    details.location = None;
                }
                let mut value = json!(details);
                if admin_sensitive.is_some() {
                    value["sharedIpUserIds"] = json!(shared);
                } else {
                    value["current"] = json!(id == session.id);
                }
                value
            })
            .collect(),
    )
}

/// a procedure's answer: `Some` is sent as `data`; `None` (a procedure that returns
/// nothing) leaves `data` out, as `JSON.stringify` drops `undefined`
pub type Output = Option<Value>;

fn known_procedure(method: &str, path: &str) -> bool {
    matches!(
        (method, path),
        ("mutation", "users.renewToken")
            | ("mutation", "users.memberPresence" | "users.memberActivity")
            | ("query", "users.getAll")
            | ("query", "users.getInfo")
            | ("query", "users.getSessions")
            | ("query", "users.getOwnSessions")
            | ("mutation", "users.disconnectSession")
            | ("mutation", "users.disconnectOwnSession")
            | ("mutation", "users.kick")
            | ("mutation", "users.ban")
            | ("mutation", "users.unban")
            | ("mutation", "users.delete")
            | ("mutation", "users.deleteOwn")
            | ("mutation", "invites.add")
            | ("mutation", "invites.delete")
            | ("query", "invites.getAll")
            | ("query", "messages.get")
            | ("query", "messages.search")
            | ("mutation", "messages.send")
            | ("mutation", "dms.open")
            | ("mutation", "dms.close")
            | ("mutation", "files.delete")
            | ("mutation", "files.deleteTemporary")
            | ("mutation", "files.refreshTokens")
            | ("mutation", "others.updateSettings")
            | ("mutation", "others.changeLogo")
            | ("mutation", "messages.edit")
            | ("mutation", "messages.delete")
            | ("mutation", "messages.toggleReaction")
            | ("mutation", "messages.togglePin")
            | ("mutation", "messages.signalTyping")
            | ("query", "messages.getOne")
            | ("query", "messages.getPinned")
            | ("query", "messages.getThread")
            | ("mutation", "channels.markAsRead")
            | ("mutation", "channels.add")
            | ("mutation", "channels.update")
            | ("mutation", "channels.delete")
            | ("mutation", "channels.reorder")
            | ("query", "channels.get")
            | ("query", "channels.getPermissions")
            | ("mutation", "channels.updatePermissions")
            | ("mutation", "channels.deletePermissions")
            | ("mutation", "categories.add")
            | ("mutation", "categories.update")
            | ("mutation", "categories.delete")
            | ("mutation", "categories.reorder")
            | ("query", "categories.get")
            | ("query", "threads.getFollowed")
            | ("mutation", "threads.setFollow")
            | ("mutation", "threads.markAsRead")
            | ("mutation", "voice.join")
            | ("mutation", "voice.leave")
            | ("mutation", "voice.createProducerTransport")
            | ("mutation", "voice.createConsumerTransport")
            | ("mutation", "voice.connectProducerTransport")
            | ("mutation", "voice.connectConsumerTransport")
            | ("mutation", "voice.produce")
            | ("mutation", "voice.consume")
            | ("query", "voice.getProducers")
            | ("mutation", "voice.closeProducer")
            | ("mutation", "voice.updateState")
            | ("mutation", "voice.setConsumerPaused")
            | ("mutation", "voice.setConsumerQuality")
            | ("mutation", "voice.sendReaction")
            | ("mutation", "voice.moveUser")
            | (
                "mutation",
                "voice.setCommander" | "voice.playSoundboard" | "voice.ring"
            )
            | ("mutation", "users.update")
            | ("mutation", "users.updatePassword")
            | ("mutation", "users.changeAvatar")
            | ("mutation", "users.changeBanner")
            | ("query", "soundboard.list" | "soundboard.audio")
            | ("mutation", "soundboard.save" | "soundboard.delete")
            | ("query", "emojis.getAll")
            | ("query", "emojis.getForReactions")
            | ("mutation", "emojis.add")
            | ("mutation", "emojis.update")
            | ("mutation", "emojis.delete")
            | ("query", "others.getRateLimits")
            | ("query", "others.getSettings")
            | ("query", "others.getStorageSettings")
            | ("mutation", "others.updateServer")
            | ("mutation", "others.useSecretToken")
            | ("mutation", "others.updateRateLimits")
            | ("query", "roles.getAll")
            | ("mutation", "roles.add")
            | ("mutation", "roles.update")
            | ("mutation", "roles.delete")
            | ("mutation", "roles.setDefault")
            | ("mutation", "users.addRole")
            | ("mutation", "users.removeRole" | "users.transferOwnership")
    )
}

#[cfg(test)]
#[test]
fn client_procedures_are_routed() {
    let calls = regex::Regex::new(
        r#"\.(query|mutation(?:_without_output)?)(?:::<[^>]+>)?\(\s*"([A-Za-z]+\.[A-Za-z]+)""#,
    )
    .unwrap();
    for source in [
        include_str!("../../../accordance-api/src/lib.rs"),
        include_str!("../../../accordance-api/src/admin.rs"),
    ] {
        for call in calls.captures_iter(source) {
            let method = call[1].trim_end_matches("_without_output");
            let path = &call[2];
            if matches!(
                (method, path),
                ("query", "others.handshake" | "others.joinServer")
            ) {
                continue;
            }
            assert!(known_procedure(method, path), "{method} {path}");
        }
    }
    // The client builds these paths dynamically.
    for path in [
        "users.kick",
        "users.ban",
        "users.addRole",
        "users.removeRole",
    ] {
        assert!(known_procedure("mutation", path), "mutation {path}");
    }
    assert!(known_procedure("mutation", "users.transferOwnership"));
    assert!(!known_procedure("query", "users.transferOwnership"));
}

#[cfg(test)]
#[test]
fn voice_takeover_notice_is_private_to_the_displaced_connection() {
    let event = Event {
        topic: events::VOICE_TAKEN_OVER,
        targets: None,
        channel: None,
        connection: Some(10),
        payload: json!({ "attempt": 100 }),
    };
    assert!(is_for(&event, event.topic, Listener::Connection(10)));
    assert!(!is_for(&event, event.topic, Listener::Connection(11)));
    assert!(!is_for(&event, event.topic, Listener::All));
}

pub async fn call(
    session: &Arc<Session>,
    method: &str,
    path: &str,
    input: Option<Value>,
) -> Result<Output> {
    // the two public procedures: the handshake and join are what authenticate
    match (method, path) {
        ("query", "others.handshake") => {
            check_rate_limit(session, path)?;
            return handshake(session).await.map(Some);
        }
        ("query", "others.joinServer") => {
            check_rate_limit(session, path)?;
            return join_server(session, input).await.map(Some);
        }
        _ => {}
    }

    if !known_procedure(method, path) {
        return Err(not_found(method, path));
    }

    authenticated(session)?;
    if matches!(path, "users.memberPresence" | "users.memberActivity") {
        check_rate_limit(session, path)?;
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Input {
            had_input: bool,
            mode: Option<String>,
            activity: Option<crate::state::Activity>,
        }
        let Input {
            had_input,
            mode,
            activity,
        } = parse(input)?;
        let user_id = session.user.id;
        let state = &session.state;
        let detailed = path == "users.memberActivity";
        if detailed && let Some(mode) = mode {
            invariant(
                matches!(mode.as_str(), "automatic" | "away" | "offline" | "dynamic"),
                "BAD_REQUEST",
                "Unknown presence mode.",
            )?;
            sqlx::query("UPDATE users SET presence_mode = ? WHERE id = ?")
                .bind(&mode)
                .bind(user_id)
                .execute(&state.pool)
                .await?;
            if mode != "dynamic" {
                state.presence.clear_activity(user_id);
            }
        }
        let modes = presence_modes(state).await?;
        let own_mode = modes.get(&user_id).map_or("automatic", String::as_str);
        let mut statuses = state
            .presence
            .member_statuses(user_id, session.id, had_input);
        for (id, status) in &mut statuses {
            match modes.get(id).map(String::as_str) {
                Some("offline") => *status = "offline",
                Some("away") => *status = "away",
                _ => {}
            }
        }
        if !detailed {
            return Ok(Some(json!(statuses)));
        }
        let clean = |text: String| {
            let text: String = text.chars().filter(|c| !c.is_control()).take(160).collect();
            let text = text.trim();
            (!text.is_empty()).then(|| text.to_owned())
        };
        state.presence.set_activity(
            user_id,
            session.id,
            activity
                .filter(|_| own_mode == "dynamic")
                .map(|activity| crate::state::Activity {
                    game: activity.game.and_then(clean),
                    game_on_steam: activity.game_on_steam,
                    music: activity.music.and_then(clean),
                }),
        );
        let dynamic = modes
            .iter()
            .filter_map(|(&id, mode)| (mode == "dynamic").then_some(id))
            .collect();
        return Ok(Some(json!({
            "mode": own_mode,
            "statuses": statuses,
            "activities": state.presence.activities(&dynamic),
        })));
    }
    session.state.presence.touch(session.user.id, session.id);
    check_rate_limit(session, path)?;

    let _voice = if path.starts_with("voice.") {
        let guard = session.state.presence.lock_voice(session.user.id).await;
        authenticated(session)?;
        Some(guard)
    } else {
        None
    };

    let nothing = |result: Result<()>| result.map(|()| None);

    match path {
        "users.getAll" => {
            permissions::needs_permission(&session.state.pool, session.user.id, "MANAGE_USERS")
                .await?;
            Ok(Some(Value::Array(
                queries::get_users(&session.state).await?,
            )))
        }
        "users.getInfo" => get_user_info(session, input).await.map(Some),
        "users.getSessions" => get_user_sessions(session, input).await.map(Some),
        "users.getOwnSessions" => Ok(Some(session_list(session, session.user.id, None))),
        "users.disconnectSession" => nothing(disconnect_session(session, input, true).await),
        "users.disconnectOwnSession" => nothing(disconnect_session(session, input, false).await),
        "users.kick" | "users.ban" | "users.unban" => {
            nothing(moderate_user(session, path, input).await)
        }
        "users.delete" | "users.deleteOwn" => {
            nothing(super::accounts::delete(session, input, path == "users.deleteOwn").await)
        }
        "invites.add" => super::invites::add(session, input).await.map(Some),
        "invites.delete" => nothing(super::invites::delete(session, input).await),
        "invites.getAll" => super::invites::get_all(session).await.map(Some),
        "users.renewToken" => renew_token(session).await.map(Some),
        "channels.add" => channel_admin::add_channel(session, parse(input)?)
            .await
            .map(Some),
        "channels.update" => nothing(channel_admin::update_channel(session, parse(input)?).await),
        "channels.delete" => nothing(channel_admin::delete_channel(session, parse(input)?).await),
        "channels.reorder" => {
            nothing(channel_admin::reorder_channels(session, parse(input)?).await)
        }
        "channels.get" => channel_admin::get_channel(session, parse(input)?)
            .await
            .map(Some),
        "channels.getPermissions" => channel_admin::get_permissions(session, parse(input)?)
            .await
            .map(Some),
        "channels.updatePermissions" => {
            nothing(channel_admin::update_permissions(session, parse(input)?).await)
        }
        "channels.deletePermissions" => {
            nothing(channel_admin::delete_permissions(session, parse(input)?).await)
        }
        "categories.add" => channel_admin::add_category(session, parse(input)?)
            .await
            .map(Some),
        "categories.update" => {
            nothing(channel_admin::update_category(session, parse(input)?).await)
        }
        "categories.delete" => {
            nothing(channel_admin::delete_category(session, parse(input)?).await)
        }
        "categories.reorder" => {
            nothing(channel_admin::reorder_categories(session, parse(input)?).await)
        }
        "categories.get" => channel_admin::get_category(session, parse(input)?)
            .await
            .map(Some),
        "messages.get" => procedures::get_messages(session, parse(input)?)
            .await
            .map(Some),
        "messages.search" => procedures::search_messages(session, parse(input)?)
            .await
            .map(Some),
        "messages.send" => procedures::send_message(session, parse(input)?)
            .await
            .map(Some),
        "messages.edit" => nothing(procedures::edit_message(session, parse(input)?).await),
        "messages.delete" => nothing(procedures::delete_message(session, parse(input)?).await),
        "messages.toggleReaction" => {
            nothing(procedures::toggle_reaction(session, parse(input)?).await)
        }
        "messages.togglePin" => nothing(procedures::toggle_pin(session, parse(input)?).await),
        "messages.signalTyping" => nothing(procedures::signal_typing(session, parse(input)?).await),
        "messages.getOne" => procedures::get_message(session, parse(input)?)
            .await
            .map(Some),
        "messages.getPinned" => procedures::get_pinned(session, parse(input)?)
            .await
            .map(Some),
        "messages.getThread" => procedures::get_thread(session, parse(input)?)
            .await
            .map(Some),
        "channels.markAsRead" => {
            nothing(procedures::mark_channel_as_read(session, parse(input)?).await)
        }
        "threads.getFollowed" => procedures::get_followed_threads(session, parse_or_empty(input)?)
            .await
            .map(Some),
        "threads.setFollow" => nothing(procedures::set_thread_follow(session, parse(input)?).await),
        "threads.markAsRead" => {
            nothing(procedures::mark_thread_as_read(session, parse(input)?).await)
        }
        "voice.join" => super::voice::join(session, parse(input)?).await.map(Some),
        "voice.leave" => nothing(super::voice::leave(session).await),
        "voice.createProducerTransport" => super::voice::create_transport(session, true)
            .await
            .map(Some),
        "voice.createConsumerTransport" => super::voice::create_transport(session, false)
            .await
            .map(Some),
        "voice.connectProducerTransport" => {
            nothing(super::voice::connect_transport(session, parse(input)?, true).await)
        }
        "voice.connectConsumerTransport" => {
            nothing(super::voice::connect_transport(session, parse(input)?, false).await)
        }
        "voice.produce" => super::voice::produce(session, parse(input)?)
            .await
            .map(Some),
        "voice.consume" => super::voice::consume(session, parse(input)?)
            .await
            .map(Some),
        "voice.getProducers" => super::voice::get_producers(session).await.map(Some),
        "voice.closeProducer" => {
            nothing(super::voice::close_producer(session, parse(input)?).await)
        }
        "voice.updateState" => {
            nothing(super::voice::update_state(session, parse_or_empty(input)?).await)
        }
        "voice.setConsumerPaused" => {
            nothing(super::voice::set_consumer_paused(session, parse(input)?).await)
        }
        "voice.setConsumerQuality" => {
            nothing(super::voice::set_consumer_quality(session, parse(input)?).await)
        }
        "voice.sendReaction" => nothing(super::voice::send_reaction(session, parse(input)?).await),
        "voice.moveUser" => nothing(super::voice::move_user(session, parse(input)?).await),
        "voice.playSoundboard" => {
            nothing(super::voice::play_soundboard(session, parse(input)?).await)
        }
        "voice.ring" => nothing(super::voice::ring(session, parse(input)?).await),
        "voice.setCommander" => nothing(super::voice::set_commander(session, parse(input)?).await),
        "users.update" => nothing(super::profile::update(session, parse(input)?).await),
        "users.updatePassword" => {
            nothing(super::profile::update_password(session, parse(input)?).await)
        }
        "users.changeAvatar" => {
            nothing(super::profile::change_image(session, parse(input)?, false).await)
        }
        "users.changeBanner" => {
            nothing(super::profile::change_image(session, parse(input)?, true).await)
        }
        "soundboard.list" => super::soundboard::list(session).await.map(Some),
        "soundboard.audio" => super::soundboard::audio(session, parse(input)?)
            .await
            .map(Some),
        "soundboard.save" => nothing(super::soundboard::save(session, parse(input)?).await),
        "soundboard.delete" => nothing(super::soundboard::delete(session, parse(input)?).await),
        "emojis.getAll" => super::emojis::get_all(session).await.map(Some),
        "emojis.getForReactions" => super::emojis::get_for_reactions(session).await.map(Some),
        "emojis.add" => nothing(super::emojis::add(session, parse(input)?).await),
        "emojis.update" => nothing(super::emojis::update(session, parse(input)?).await),
        "emojis.delete" => nothing(super::emojis::delete(session, parse(input)?).await),
        "others.getRateLimits" => others_get_rate_limits(session).await.map(Some),
        "others.getSettings" => super::server_admin::get_settings(session).await.map(Some),
        "others.updateServer" => nothing(super::server_admin::update_server(session).await),
        "others.useSecretToken" => super::server_admin::use_secret_token(session, input)
            .await
            .map(Some),
        "others.getStorageSettings" => super::server_admin::get_storage_settings(session)
            .await
            .map(Some),
        "others.updateRateLimits" => others_update_rate_limits(session, parse(input)?).await,
        "roles.getAll" => super::roles::get_all(session).await.map(Some),
        "roles.add" => super::roles::add(session).await.map(Some),
        "roles.update" => nothing(super::roles::update(session, parse(input)?).await),
        "roles.delete" => nothing(super::roles::delete(session, parse(input)?).await),
        "roles.setDefault" => nothing(super::roles::set_default(session, parse(input)?).await),
        "users.transferOwnership" => {
            nothing(super::roles::transfer_ownership(session, parse(input)?).await)
        }
        "users.addRole" => nothing(super::roles::assign(session, parse(input)?).await),
        "users.removeRole" => nothing(super::roles::remove(session, parse(input)?).await),
        "dms.close" => nothing(procedures::close_direct_message(session, parse(input)?).await),
        "files.delete" => nothing(super::file_routes::delete(session, parse(input)?).await),
        "files.deleteTemporary" => {
            nothing(super::file_routes::delete_temporary(session, parse(input)?).await)
        }
        "files.refreshTokens" => super::file_routes::refresh_tokens(session, input)
            .await
            .map(Some),
        "dms.open" => procedures::open_direct_message(session, parse(input)?)
            .await
            .map(Some),
        "others.updateSettings" => nothing(procedures::update_settings(session, input).await),
        "others.changeLogo" => nothing(procedures::change_logo(session, parse(input)?).await),
        _ => Err(not_found(method, path)),
    }
}

/// every subscription and its topic: `All` for `pubsub.subscribe`, `Own` for
/// `pubsub.subscribeFor(ctx.userId)`. Voice and plugin subscriptions whose payloads are
/// built per subscriber come with their phases
fn subscription_topic(path: &str) -> Option<(&'static str, bool)> {
    use events::*;

    Some(match path {
        "categories.onCreate" => (CATEGORY_CREATE, false),
        "categories.onUpdate" => (CATEGORY_UPDATE, false),
        "categories.onDelete" => (CATEGORY_DELETE, false),
        "channels.onCreate" => (CHANNEL_CREATE, true),
        "channels.onUpdate" => (CHANNEL_UPDATE, true),
        "channels.onDelete" => (CHANNEL_DELETE, true),
        "channels.onPermissionsUpdate" => (CHANNEL_PERMISSIONS_UPDATE, true),
        "channels.onReadStateUpdate" => (CHANNEL_READ_STATES_UPDATE, true),
        "channels.onReadStateDelta" => (CHANNEL_READ_STATES_DELTA, true),
        "dms.onConversationUpdate" => (DM_CONVERSATION_UPDATE, true),
        "emojis.onCreate" => (EMOJI_CREATE, false),
        "emojis.onUpdate" => (EMOJI_UPDATE, false),
        "emojis.onDelete" => (EMOJI_DELETE, false),
        "messages.onNew" => (NEW_MESSAGE, true),
        "messages.onUpdate" => (MESSAGE_UPDATE, true),
        "messages.onDelete" => (MESSAGE_DELETE, true),
        "messages.onTyping" => (MESSAGE_TYPING, true),
        "messages.onThreadReplyCountUpdate" => (THREAD_REPLY_COUNT_UPDATE, true),
        "others.onServerSettingsUpdate" => (SERVER_SETTINGS_UPDATE, false),
        "plugins.onCapabilityAccessChange" => (PLUGIN_CAPABILITY_ACCESS_CHANGE, false),
        "plugins.onCommandsChange" => (PLUGIN_COMMANDS_CHANGE, false),
        "plugins.onComponentsChange" => (PLUGIN_COMPONENTS_CHANGE, false),
        "plugins.onMetadataChange" => (PLUGIN_METADATA_CHANGE, false),
        "plugins.onPush" => (PLUGIN_PUSH, true),
        "plugins.onEphemeralResponse" => (PLUGIN_EPHEMERAL_RESPONSE, true),
        "roles.onCreate" => (ROLE_CREATE, false),
        "roles.onUpdate" => (ROLE_UPDATE, false),
        "roles.onDelete" => (ROLE_DELETE, false),
        "threads.onFollowUpdate" => (THREAD_FOLLOW_UPDATE, true),
        "users.onJoin" => (USER_JOIN, false),
        "users.onLeave" => (USER_LEAVE, false),
        "users.onCreate" => (USER_CREATE, false),
        "users.onUpdate" => (USER_UPDATE, false),
        "users.onDelete" => (USER_DELETE, false),
        "voice.onJoin" => (USER_JOIN_VOICE, true),
        "voice.onLeave" => (USER_LEAVE_VOICE, true),
        "voice.onUpdateState" => (USER_VOICE_STATE_UPDATE, true),
        "voice.onRing" => (VOICE_RING, true),
        "voice.onMoved" => (USER_VOICE_MOVED, true),
        "voice.onReaction" => (USER_VOICE_REACTION, true),
        "voice.onChannelStateUpdate" => (VOICE_CHANNEL_STATE_UPDATE, true),
        "voice.onCommanderUpdate" => (VOICE_COMMANDER_UPDATE, true),
        "voice.onAddExternalStream" => (VOICE_ADD_EXTERNAL_STREAM, true),
        "voice.onUpdateExternalStream" => (VOICE_UPDATE_EXTERNAL_STREAM, true),
        "voice.onRemoveExternalStream" => (VOICE_REMOVE_EXTERNAL_STREAM, true),
        _ => return None,
    })
}

pub fn subscribe(
    session: &Arc<Session>,
    path: &str,
    _input: Option<Value>,
) -> Result<BoxStream<'static, Value>> {
    if path == "voice.onTakenOver" {
        authenticated(session)?;
        return Ok(topic_stream(
            session,
            events::VOICE_TAKEN_OVER,
            Listener::Connection(session.id),
        )
        .boxed());
    }

    let room_topic = match path {
        "voice.onSoundboard" => Some(events::VOICE_SOUNDBOARD),
        "voice.onNewProducer" => Some(events::VOICE_NEW_PRODUCER),
        "voice.onProducerClosed" => Some(events::VOICE_PRODUCER_CLOSED),
        _ => None,
    };

    if let Some(topic) = room_topic {
        authenticated(session)?;
        session.state.presence.touch(session.user.id, session.id);
        return Ok(topic_stream(session, topic, Listener::Room).boxed());
    }

    let Some((topic, own)) = subscription_topic(path) else {
        return Err(not_found("subscription", path));
    };

    authenticated(session)?;
    session.state.presence.touch(session.user.id, session.id);
    let listener = if own {
        Listener::Own(session.user.id)
    } else {
        Listener::All
    };
    Ok(topic_stream(session, topic, listener).boxed())
}

/// `pubsub.subscribe(topic)` (untargeted events) or, with a user,
/// `pubsub.subscribeFor(user, topic)` (events targeted at them)
/// who a subscription listens as: everyone (`subscribe`), one user (`subscribeFor`) or
/// one voice room (`subscribeForChannel`)
#[derive(Clone, Copy)]
enum Listener {
    All,
    Own(i64),
    Connection(u64),
    Room,
}

fn topic_stream(
    session: &Arc<Session>,
    topic: &'static str,
    listener: Listener,
) -> impl Stream<Item = Value> + use<> {
    let session = session.clone();
    BroadcastStream::new(session.state.pubsub.receiver()).filter_map(move |event| {
        let value = match event {
            Ok(event) if is_for(&event, topic, listener) => Some(event),
            Ok(_) => None,
            Err(BroadcastStreamRecvError::Lagged(skipped)) => {
                tracing::warn!("a subscriber to {topic} fell behind by {skipped} events");
                None
            }
        };

        let session = session.clone();
        async move {
            let event = value?;
            let payload = &event.payload;
            let channel = match topic {
                events::CHANNEL_CREATE | events::CHANNEL_UPDATE => payload["id"].as_i64(),
                events::VOICE_RING
                | events::NEW_MESSAGE
                | events::MESSAGE_UPDATE
                | events::MESSAGE_DELETE
                | events::MESSAGE_TYPING
                | events::THREAD_REPLY_COUNT_UPDATE
                | events::CHANNEL_READ_STATES_DELTA
                | events::CHANNEL_READ_STATES_UPDATE
                | events::THREAD_FOLLOW_UPDATE
                | events::DM_CONVERSATION_UPDATE => payload["channelId"].as_i64(),
                events::VOICE_NEW_PRODUCER
                | events::VOICE_PRODUCER_CLOSED
                | events::VOICE_SOUNDBOARD => {
                    let channel = event.channel?;
                    if session.voice_channel() != Some(channel) {
                        return None;
                    }
                    if session.has_voice_move_access(channel) {
                        return Some(payload.clone());
                    }
                    Some(channel)
                }
                _ => None,
            };
            if let Some(channel) = channel
                && !(topic == events::CHANNEL_CREATE
                    && session.state.voice.has_move_grant(session.user.id, channel))
                && permissions::assert_channel_access(&session.state, channel, session.user.id)
                    .await
                    .is_err()
            {
                return None;
            }
            Some(payload.clone())
        }
    })
}

fn is_for(event: &Event, topic: &str, listener: Listener) -> bool {
    if event.topic != topic {
        return false;
    }

    match listener {
        Listener::All => {
            event.targets.is_none() && event.channel.is_none() && event.connection.is_none()
        }
        Listener::Connection(id) => event.connection == Some(id),
        Listener::Own(user) => event
            .targets
            .as_ref()
            .is_some_and(|targets| targets.contains(&user)),
        Listener::Room => event.channel.is_some(),
    }
}

#[cfg(test)]
#[test]
fn ring_subscription_is_targeted_to_the_recipient() {
    let (topic, own) = subscription_topic("voice.onRing").unwrap();
    assert!(own);
    let ring = Event {
        topic,
        targets: Some(vec![2]),
        channel: None,
        connection: None,
        payload: json!({ "channelId": 10, "callerId": 1 }),
    };
    assert!(is_for(&ring, topic, Listener::Own(2)));
    assert!(!is_for(&ring, topic, Listener::Own(1)));
    assert!(!is_for(&ring, topic, Listener::All));
}

/// `others.handshake` (public: it starts the join)
async fn handshake(session: &Session) -> Result<Value> {
    let settings = settings::get(&session.state).await?;
    let hash = uuid::Uuid::now_v7().to_string();
    let ask = should_ask_server_password(session, &settings).await?;

    session.mutable.lock().unwrap().handshake_hash = hash.clone();

    Ok(json!({
        "handshakeHash": hash,
        "hasPassword": ask,
        "serverVersion": env!("ACCORDANCE_SERVER_VERSION"),
    }))
}

/// `shouldAskServerPassword`
async fn should_ask_server_password(
    session: &Session,
    settings: &serde_json::Map<String, Value>,
) -> Result<bool> {
    let password = settings
        .get("password")
        .and_then(Value::as_str)
        .unwrap_or("");

    if password.is_empty() {
        return Ok(false);
    }

    if settings
        .get("onlyAskForPasswordOnFirstJoin")
        .and_then(Value::as_bool)
        != Some(true)
    {
        return Ok(true);
    }

    Ok(!queries::has_user_joined_before(&session.state.pool, session.user.id).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JoinInput {
    handshake_hash: String,
    password: Option<String>,
    #[allow(dead_code)]
    locale: Option<String>,
    client_version: Option<String>,
}

/// `others.joinServer` (public: it is what authenticates the connection). Not yet
/// ported: the external session geolocation lookup, activity log queue and plugins.
/// the socket went away during the join; the token itself is fine
fn connection_closed() -> TrpcError {
    TrpcError::new("CLIENT_CLOSED_REQUEST", "Connection closed")
        .because("join", "connection_closed")
}

async fn join_server(session: &Session, input: Option<Value>) -> Result<Value> {
    let input: JoinInput = parse(input)?;
    if let Some(version) = &input.client_version {
        let length = version.encode_utf16().count();
        if length > 32 {
            return Err(super::validation::size_error(
                "string",
                "clientVersion",
                false,
                32,
            ));
        }
    }
    let state = &session.state;
    let user_id = session.user.id;
    let settings = settings::get(state).await?;
    let ask = should_ask_server_password(session, &settings).await?;

    let expected = session.mutable.lock().unwrap().handshake_hash.clone();
    invariant(
        !input.handshake_hash.is_empty()
            && !expected.is_empty()
            && input.handshake_hash == expected,
        "FORBIDDEN",
        "Invalid handshake hash",
    )?;

    let server_password = settings
        .get("password")
        .and_then(Value::as_str)
        .unwrap_or("");
    let password_matches = !server_password.is_empty()
        && input
            .password
            .as_deref()
            .is_some_and(|given| !given.is_empty() && auth::safe_compare(given, server_password));

    invariant(!ask || password_matches, "FORBIDDEN", "Invalid password")?;

    let details = crate::sessions::SessionDetails::new(
        session.address.ip(),
        session.user_agent.as_deref(),
        input.client_version,
        session.user.token_version,
    );
    {
        let connection = session.mutable.lock().unwrap();
        if connection.closed
            || !state
                .presence
                .add(user_id, session.id, session.outgoing.clone(), details)
        {
            return Err(connection_closed());
        }
    }

    let pool = &state.pool;
    let valid = session.credentials_current().await;
    if !matches!(valid, Ok(true)) {
        state.presence.remove(user_id, session.id);
        valid?;
        return Err(
            TrpcError::new("UNAUTHORIZED", "Invalid authentication token")
                .because("join", "credentials_rejected"),
        );
    }
    {
        let mut connection = session.mutable.lock().unwrap();
        if connection.closed {
            return Err(connection_closed());
        }
        connection.authenticated = true;
    }
    let (
        categories,
        channels,
        users,
        roles,
        emojis,
        permissions,
        read_states,
        capability,
        joined_before,
        direct_messages,
    ) = tokio::try_join!(
        async {
            sqlx::query("SELECT * FROM categories")
                .fetch_all(pool)
                .await
        },
        queries::get_channels_for_user(pool, user_id),
        queries::get_public_users(state, &settings),
        queries::get_roles(pool),
        queries::get_emojis(state, &settings),
        queries::get_all_channel_user_permissions(pool, user_id),
        queries::get_channels_read_states_for_user(pool, user_id),
        queries::get_capability_access_rules(pool),
        queries::has_user_joined_before(pool, user_id),
        queries::get_direct_message_conversations(pool, user_id),
    )?;

    let channel_ids: Vec<i64> = channels
        .iter()
        .filter_map(|channel| channel.get("id").and_then(Value::as_i64))
        .collect();
    let followed_threads =
        queries::get_followed_threads_for_user(pool, user_id, &channel_ids).await?;

    // `getVoiceMap` and `getExternalStreamsMap` over the visible voice rooms; external
    // (plugin) streams come with S5
    let mut voice_map = serde_json::Map::new();
    let mut external_streams_map = serde_json::Map::new();

    for channel in &channels {
        let is_voice = channel.get("type").and_then(Value::as_str) == Some("VOICE");
        let is_dm = channel.get("isDm").and_then(Value::as_bool) == Some(true);

        if let (true, false, Some(id)) =
            (is_voice, is_dm, channel.get("id").and_then(Value::as_i64))
            && let Some(runtime) = state.voice.runtime(id)
        {
            voice_map.insert(id.to_string(), runtime.voice_map_entry());
            external_streams_map.insert(id.to_string(), json!({}));
        }
    }

    let show_welcome_dialog =
        settings.get("showWelcomeDialog").and_then(Value::as_bool) == Some(true) && !joined_before;

    let modes = presence_modes(state).await?;
    let users: Vec<serde_json::Map<String, Value>> = users
        .into_iter()
        .map(|mut user| {
            user.remove("_identity");
            let id = user.get("id").and_then(Value::as_i64).unwrap_or_default();
            let status = match (
                state.presence.is_online(id),
                modes.get(&id).map(String::as_str),
            ) {
                (false, _) | (_, Some("offline")) => "offline",
                (_, Some("away")) => "away",
                _ => "online",
            };
            user.insert("status".into(), Value::from(status));
            user
        })
        .collect();

    let own = users
        .iter()
        .find(|user| user.get("id").and_then(Value::as_i64) == Some(user_id))
        .cloned();
    let Some(mut own) = own else {
        return Err(TrpcError::new(
            "NOT_FOUND",
            "User not present in public users",
        ));
    };

    tracing::info!("{} joined the server", session.user.name);

    own.insert("status".into(), Value::from("online"));
    state.pubsub.publish(events::USER_JOIN, Value::Object(own));

    // `saveUserIp`
    let ip = session.address.ip().to_canonical().to_string();
    state.activity.save_user_ip(user_id, ip.clone());

    record_login(session);
    state.activity.log_with_ip(
        "USER_JOINED",
        Some(user_id),
        crate::activity_log::empty(),
        Some(ip),
    );

    sqlx::query("UPDATE users SET last_login_at = ? WHERE id = ?")
        .bind(crate::db::now_millis())
        .bind(user_id)
        .execute(pool)
        .await?;

    let categories: Vec<Value> = categories
        .iter()
        .map(|row| Value::Object(crate::schema::row("categories", row)))
        .collect();

    let can_claim_ownership = crate::db::ownership::can_claim(pool).await?;
    Ok(json!({
        "canClaimOwnership": can_claim_ownership,
        "categories": categories,
        "channels": channels,
        "users": users,
        "serverId": settings.get("serverId"),
        "serverName": settings.get("name"),
        "ownUserId": user_id,
        "ownUserPasswordSet": session.user.password_set,
        "voiceMap": voice_map,
        "roles": roles,
        "emojis": emojis,
        "publicSettings": settings::public(state, &settings),
        "channelPermissions": permissions,
        "readStates": read_states,
        "followedThreads": followed_threads,
        "directMessages": direct_messages,
        "commands": {},
        "pluginIdsWithComponents": [],
        "pluginCapabilityAccess": capability,
        "pluginsMetadata": [],
        "externalStreamsMap": external_streams_map,
        "showWelcomeDialog": show_welcome_dialog,
    }))
}

/// `enqueueLogin`, off the request path: the join in the user's login history (which
/// also decides `showWelcomeDialog`), with the operating system and device from the user
/// agent. The reference also asks an outside IP lookup service for the location; that
/// was dropped (the user's call), so the location columns stay empty
fn record_login(session: &Session) {
    let pool = session.state.pool.clone();
    let user_id = session.user.id;
    let ip = session.address.ip().to_canonical().to_string();
    let user_agent = session.user_agent.clone().filter(|agent| !agent.is_empty());
    let (os, device, _) =
        crate::sessions::describe_agent(user_agent.as_deref().unwrap_or_default());

    tokio::spawn(async move {
        let result = sqlx::query(
            "INSERT INTO logins (user_id, ip, os, device, user_agent, created_at) VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(user_id)
        .bind(ip)
        .bind(os)
        .bind(device)
        .bind(user_agent)
        .bind(crate::db::now_millis())
        .execute(&pool)
        .await;

        if let Err(error) = result {
            tracing::error!("login history not recorded: {error}");
        }
    });
}

/// `users.renewToken`: a fresh token for the signed-in user, same `tokenVersion`
async fn renew_token(session: &Session) -> Result<Value> {
    let user = queries::get_user_by_id(&session.state.pool, session.user.id).await?;
    let Some(user) =
        user.filter(|user| !user.banned && user.token_version == session.user.token_version)
    else {
        return Err(TrpcError::new("UNAUTHORIZED", "User not found"));
    };

    let token = auth::sign_token(&session.state.secret, user.id, user.token_version)
        .map_err(TrpcError::internal)?;

    Ok(json!({ "token": token }))
}

async fn others_get_rate_limits(session: &Session) -> Result<Value> {
    permissions::needs_permission(&session.state.pool, session.user.id, "MANAGE_SETTINGS").await?;
    Ok(json!({
        "rateLimits": session.state.rate_limits.settings(),
        "enabledInConfig": session.state.rate_limits.enabled_in_config(),
    }))
}

async fn others_update_rate_limits(
    session: &Session,
    settings: RateLimitSettings,
) -> Result<Output> {
    let state = &session.state;
    permissions::needs_permission(&state.pool, session.user.id, "MANAGE_SETTINGS").await?;
    invariant(
        settings.valid(),
        "BAD_REQUEST",
        "Invalid rate limit settings",
    )?;

    let logged = serde_json::to_value(settings)
        .map_err(|error| TrpcError::internal(format!("serialize rate limits: {error}")))?;
    let json = logged.to_string();
    let _update = state
        .rate_limits
        .updates
        .acquire()
        .await
        .expect("updates semaphore remains open");
    sqlx::query("UPDATE settings SET rate_limiters = ?")
        .bind(json)
        .execute(&state.pool)
        .await
        .map_err(|error| TrpcError::internal(format!("update rate limits: {error}")))?;
    state.rate_limits.publish(settings);
    state.activity.log(
        "EDIT_SERVER_SETTINGS",
        Some(session.user.id),
        json!({ "values": { "rateLimiters": logged } }),
    );
    Ok(None)
}
