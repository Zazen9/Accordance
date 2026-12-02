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

async fn get_user_info(session: &Session, input: Option<Value>) -> Result<Value> {
    let invalid_type = |expected: &str, value: Option<&Value>, path: Value| {
        let received = match value {
            None => "undefined",
            Some(Value::Null) => "null",
            Some(Value::Bool(_)) => "boolean",
            Some(Value::Number(_)) => "number",
            Some(Value::String(_)) => "string",
            Some(Value::Array(_)) => "array",
            Some(Value::Object(_)) => "object",
        };
        super::validation::issue_error(json!({
            "expected": expected, "code": "invalid_type", "path": path,
            "message": format!("Invalid input: expected {expected}, received {received}")
        }))
    };
    let object = input
        .as_ref()
        .and_then(Value::as_object)
        .ok_or_else(|| invalid_type("object", input.as_ref(), json!([])))?;
    let id = object.get("userId");
    let id = id
        .and_then(Value::as_f64)
        .ok_or_else(|| invalid_type("number", id, json!(["userId"])))?;

    let pool = &session.state.pool;
    permissions::needs_permission(pool, session.user.id, "MANAGE_USERS").await?;
    let sensitive =
        permissions::user_can(pool, session.user.id, "VIEW_USER_SENSITIVE_DATA").await?;
    queries::get_user_info(&session.state, id, sensitive)
        .await?
        .ok_or_else(|| TrpcError::new("NOT_FOUND", "User not found"))
}

/// a procedure's answer: `Some` is sent as `data`; `None` (a procedure that returns
/// nothing) leaves `data` out, as `JSON.stringify` drops `undefined`
pub type Output = Option<Value>;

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

    let known = matches!(
        (method, path),
        ("mutation", "users.renewToken")
            | ("query", "users.getAll")
            | ("query", "users.getInfo")
            | ("query", "messages.get")
            | ("query", "messages.search")
            | ("mutation", "messages.send")
            | ("mutation", "dms.open")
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
            | ("mutation", "users.update")
            | ("mutation", "users.updatePassword")
            | ("mutation", "users.changeAvatar")
            | ("mutation", "users.changeBanner")
            | ("query", "emojis.getAll")
            | ("mutation", "emojis.add")
            | ("mutation", "emojis.update")
            | ("mutation", "emojis.delete")
            | ("query", "others.getRateLimits")
            | ("mutation", "others.updateRateLimits")
            | ("query", "roles.getAll")
            | ("mutation", "roles.add")
            | ("mutation", "roles.update")
            | ("mutation", "roles.delete")
            | ("mutation", "roles.setDefault")
            | ("mutation", "users.addRole")
            | ("mutation", "users.removeRole")
    );

    if !known {
        return Err(not_found(method, path));
    }

    authenticated(session)?;
    check_rate_limit(session, path)?;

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
        "emojis.getAll" => super::emojis::get_all(session).await.map(Some),
        "emojis.add" => nothing(super::emojis::add(session, parse(input)?).await),
        "emojis.update" => nothing(super::emojis::update(session, parse(input)?).await),
        "emojis.delete" => nothing(super::emojis::delete(session, parse(input)?).await),
        "others.getRateLimits" => others_get_rate_limits(session).await.map(Some),
        "others.updateRateLimits" => others_update_rate_limits(session, parse(input)?).await,
        "roles.getAll" => super::roles::get_all(session).await.map(Some),
        "roles.add" => super::roles::add(session).await.map(Some),
        "roles.update" => nothing(super::roles::update(session, parse(input)?).await),
        "roles.delete" => nothing(super::roles::delete(session, parse(input)?).await),
        "roles.setDefault" => nothing(super::roles::set_default(session, parse(input)?).await),
        "users.addRole" => nothing(super::roles::assign(session, parse(input)?).await),
        "users.removeRole" => nothing(super::roles::remove(session, parse(input)?).await),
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
        "voice.onMoved" => (USER_VOICE_MOVED, true),
        "voice.onReaction" => (USER_VOICE_REACTION, true),
        "voice.onChannelStateUpdate" => (VOICE_CHANNEL_STATE_UPDATE, true),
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
    // producer events reach the room the connection is in when it subscribes
    // (`subscribeForChannel`); outside a room, a subscription that never yields
    let room_topic = match path {
        "voice.onNewProducer" => Some(events::VOICE_NEW_PRODUCER),
        "voice.onProducerClosed" => Some(events::VOICE_PRODUCER_CLOSED),
        _ => None,
    };

    if let Some(topic) = room_topic {
        authenticated(session)?;
        return Ok(match session.voice_channel() {
            Some(channel) => topic_stream(session, topic, Listener::Room(channel)).boxed(),
            None => futures::stream::pending().boxed(),
        });
    }

    let Some((topic, own)) = subscription_topic(path) else {
        return Err(not_found("subscription", path));
    };

    authenticated(session)?;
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
    Room(i64),
}

fn topic_stream(
    session: &Session,
    topic: &'static str,
    listener: Listener,
) -> impl Stream<Item = Value> + use<> {
    BroadcastStream::new(session.state.pubsub.receiver()).filter_map(move |event| {
        let value = match event {
            Ok(event) if is_for(&event, topic, listener) => Some(event.payload.clone()),
            Ok(_) => None,
            Err(BroadcastStreamRecvError::Lagged(skipped)) => {
                tracing::warn!("a subscriber to {topic} fell behind by {skipped} events");
                None
            }
        };

        async move { value }
    })
}

fn is_for(event: &Event, topic: &str, listener: Listener) -> bool {
    if event.topic != topic {
        return false;
    }

    match listener {
        Listener::All => event.targets.is_none() && event.channel.is_none(),
        Listener::Own(user) => event
            .targets
            .as_ref()
            .is_some_and(|targets| targets.contains(&user)),
        Listener::Room(channel) => event.channel == Some(channel),
    }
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
    state
        .presence
        .add(user_id, session.id, session.outgoing.clone());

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

    let json = serde_json::to_string(&settings)
        .map_err(|error| TrpcError::internal(&format!("serialize rate limits: {error}")))?;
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
        .map_err(|error| TrpcError::internal(&format!("update rate limits: {error}")))?;
    state.rate_limits.publish(settings);
    Ok(None)
}
