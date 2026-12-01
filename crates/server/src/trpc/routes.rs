//! The procedures ported so far, by path. Each is named after its reference file
//! (`routers/<domain>/<name>.ts`). Unknown paths answer as tRPC does.

use super::{Session, TrpcError, error::invariant};
use crate::{
    auth, queries, settings,
    state::{Event, events},
};
use futures::{Stream, StreamExt, stream::BoxStream};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio_stream::wrappers::{BroadcastStream, errors::BroadcastStreamRecvError};

type Result<T> = std::result::Result<T, TrpcError>;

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

fn parse<T: for<'de> Deserialize<'de>>(input: Option<Value>) -> Result<T> {
    serde_json::from_value(input.unwrap_or(Value::Null))
        .map_err(|error| TrpcError::new("BAD_REQUEST", &error.to_string()))
}

pub async fn call(
    session: &Arc<Session>,
    method: &str,
    path: &str,
    input: Option<Value>,
) -> Result<Value> {
    match (method, path) {
        ("query", "others.handshake") => handshake(session).await,
        ("query", "others.joinServer") => join_server(session, input).await,
        ("mutation", "users.renewToken") => {
            authenticated(session)?;
            renew_token(session).await
        }
        _ => Err(not_found(method, path)),
    }
}

pub fn subscribe(
    session: &Arc<Session>,
    path: &str,
    _input: Option<Value>,
) -> Result<BoxStream<'static, Value>> {
    let topic = match path {
        "users.onJoin" => events::USER_JOIN,
        "users.onLeave" => events::USER_LEAVE,
        "users.onCreate" => events::USER_CREATE,
        _ => return Err(not_found("subscription", path)),
    };

    authenticated(session)?;
    Ok(topic_stream(session, topic).boxed())
}

/// `pubsub.subscribe(topic)`: every untargeted event on the topic
fn topic_stream(session: &Session, topic: &'static str) -> impl Stream<Item = Value> + use<> {
    BroadcastStream::new(session.state.pubsub.receiver()).filter_map(move |event| {
        let value = match event {
            Ok(event) if is_for(&event, topic) => Some(event.payload.clone()),
            Ok(_) => None,
            Err(BroadcastStreamRecvError::Lagged(skipped)) => {
                tracing::warn!("a subscriber to {topic} fell behind by {skipped} events");
                None
            }
        };

        async move { value }
    })
}

fn is_for(event: &Event, topic: &str) -> bool {
    event.topic == topic && event.targets.is_none()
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
        "serverVersion": env!("CARGO_PKG_VERSION"),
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
    #[allow(dead_code)]
    client_version: Option<String>,
}

/// `others.joinServer` (public: it is what authenticates the connection). Not yet
/// ported: the join rate limit, session details (location, device), the login and
/// activity log queues, plugins, and voice and external stream state (empty until S3).
async fn join_server(session: &Session, input: Option<Value>) -> Result<Value> {
    let input: JoinInput = parse(input)?;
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

    session.mutable.lock().unwrap().authenticated = true;
    state.presence.add(user_id, session.id);

    let pool = &state.pool;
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

    // every non-DM voice channel has a voice runtime (`initVoiceRuntimes`); until voice is
    // ported (S3) each is idle: no users, no external streams
    let mut voice_map = serde_json::Map::new();
    let mut external_streams_map = serde_json::Map::new();

    for channel in &channels {
        let is_voice = channel.get("type").and_then(Value::as_str) == Some("VOICE");
        let is_dm = channel.get("isDm").and_then(Value::as_bool) == Some(true);

        if let (true, false, Some(id)) =
            (is_voice, is_dm, channel.get("id").and_then(Value::as_i64))
        {
            voice_map.insert(id.to_string(), json!({ "users": {}, "activeSince": null }));
            external_streams_map.insert(id.to_string(), json!([]));
        }
    }

    let show_welcome_dialog =
        settings.get("showWelcomeDialog").and_then(Value::as_bool) == Some(true) && !joined_before;

    let users: Vec<serde_json::Map<String, Value>> = users
        .into_iter()
        .map(|mut user| {
            user.remove("_identity");
            let id = user.get("id").and_then(Value::as_i64).unwrap_or_default();
            let status = if state.presence.is_online(id) {
                "online"
            } else {
                "offline"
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

    record_login(session);

    sqlx::query("UPDATE users SET last_login_at = ? WHERE id = ?")
        .bind(crate::db::now_millis())
        .bind(user_id)
        .execute(pool)
        .await?;

    let categories: Vec<Value> = categories
        .iter()
        .map(|row| Value::Object(crate::schema::row("categories", row)))
        .collect();

    Ok(json!({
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
/// also decides `showWelcomeDialog`). The reference server adds the operating system and
/// device from the user agent and location from an IP lookup service; neither is ported
fn record_login(session: &Session) {
    let pool = session.state.pool.clone();
    let user_id = session.user.id;
    let ip = session.address.ip().to_canonical().to_string();
    let user_agent = session.user_agent.clone();

    tokio::spawn(async move {
        let result = sqlx::query(
            "INSERT INTO logins (user_id, ip, user_agent, created_at) VALUES (?, ?, ?, ?)",
        )
        .bind(user_id)
        .bind(ip)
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
    let Some(user) = user.filter(|user| !user.banned) else {
        return Err(TrpcError::new("UNAUTHORIZED", "User not found"));
    };

    let token = auth::sign_token(&session.state.secret, user.id, user.token_version)
        .map_err(TrpcError::internal)?;

    Ok(json!({ "token": token }))
}
