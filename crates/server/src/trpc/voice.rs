//! Voice procedures (`routers/voice`). Each acts on the room the connection joined
//! (`getCurrentVoiceRuntime`). Presence events go to the room and to everyone online who
//! can see the channel (`publishVoicePresence`); producer events go to the room only.
//!
//! Not ported: server mutes and voice disconnects (only plugins reach them in the
//! reference), plugin hooks and external streams (S5), and per-route rate limits (S4).

use super::{Session, TrpcError, error::invariant};
use crate::{
    permissions,
    state::{AppState, events},
    voice::{StreamKind, UserStateUpdate, VoiceRuntime},
};
use mediasoup::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

type Result<T> = std::result::Result<T, TrpcError>;

/// `publishVoicePresence`: the room, the user the event is about, and everyone online
/// who can see the channel
pub async fn publish_presence(
    state: &AppState,
    runtime: &VoiceRuntime,
    members: Vec<i64>,
    topic: &'static str,
    payload: Value,
) {
    let mut audience = members;

    if let Some(user) = payload.get("userId").and_then(Value::as_i64)
        && !audience.contains(&user)
    {
        audience.push(user);
    }

    match permissions::affected_online_user_ids(state, runtime.id, "VIEW_CHANNEL").await {
        Ok(viewers) => {
            for viewer in viewers {
                if !audience.contains(&viewer) {
                    audience.push(viewer);
                }
            }
        }
        Err(error) => tracing::error!("voice presence audience: {error}"),
    }

    state.pubsub.publish_for(audience, topic, payload);
}

/// `publishChannelState`: the call started (or ended)
async fn publish_channel_state(state: &AppState, runtime: &VoiceRuntime, members: Vec<i64>) {
    let active_since = runtime.voice_map_entry()["activeSince"].clone();

    publish_presence(
        state,
        runtime,
        members,
        events::VOICE_CHANNEL_STATE_UPDATE,
        json!({ "channelId": runtime.id, "state": { "activeSince": active_since } }),
    )
    .await;
}

/// `removeUserFromVoice`: out of the room, everyone told, and a channel the user can no
/// longer see taken off their list
pub async fn remove_user_from_voice(state: &AppState, runtime: &Arc<VoiceRuntime>, user_id: i64) {
    let members = runtime.user_ids();
    let (ended, was_commander) = runtime.remove_user(user_id);

    if ended {
        publish_channel_state(state, runtime, members.clone()).await;
    }

    // the Commander left: nobody is Commander until a moderator picks again
    if was_commander {
        publish_commander(state, runtime, members).await;
    }

    publish_presence(
        state,
        runtime,
        runtime.user_ids(),
        events::USER_LEAVE_VOICE,
        json!({ "channelId": runtime.id, "userId": user_id }),
    )
    .await;

    // `unpublishHiddenChannelFromUser`
    let can_view =
        permissions::channel_user_can(&state.pool, runtime.id, user_id, "VIEW_CHANNEL", false)
            .await
            .unwrap_or(true);

    if !can_view {
        state.pubsub.publish_for(
            vec![user_id],
            events::CHANNEL_DELETE,
            Value::from(runtime.id),
        );
        crate::publishers::sync_voice_state_for_viewers(state, runtime.id, &[user_id], false);
    }
}

/// `getCurrentVoiceRuntime`
pub(super) async fn current_runtime(session: &Session) -> Result<(Arc<VoiceRuntime>, i64)> {
    let state = session.state();
    permissions::needs_permission(&state.pool, session.user.id, "JOIN_VOICE_CHANNELS").await?;

    let Some(channel_id) = session.voice_channel() else {
        return Err(TrpcError::new(
            "BAD_REQUEST",
            "User is not in a voice channel",
        ));
    };
    let Some(runtime) = state.voice.runtime(channel_id) else {
        return Err(TrpcError::new(
            "INTERNAL_SERVER_ERROR",
            "Voice runtime not found for this channel",
        ));
    };

    Ok((runtime, channel_id))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RingInput {
    user_id: i64,
}

pub async fn ring(session: &Session, input: RingInput) -> Result<()> {
    let (runtime, channel_id) = current_runtime(session).await?;
    let state = session.state();
    let caller = session.user.id;
    let recipient = input.user_id;
    invariant(caller != recipient, "BAD_REQUEST", "Choose another member.")?;
    permissions::assert_channel_access(state, channel_id, caller).await?;

    // A ring is a notification only. It conveys no permission to enter a room.
    // Use one response for the recipient's private presence and access state.
    let unavailable = || TrpcError::new("BAD_REQUEST", "This member is unavailable to ring.");
    let visible_presence: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM users WHERE id = ? AND presence_mode <> 'offline')",
    )
    .bind(recipient)
    .fetch_one(&state.pool)
    .await?;
    if !visible_presence
        || !state.presence.is_online(recipient)
        || !permissions::user_can(&state.pool, recipient, "JOIN_VOICE_CHANNELS").await?
        || !channel_can(state, channel_id, recipient, "VIEW_CHANNEL").await?
        || !channel_can(state, channel_id, recipient, "JOIN").await?
    {
        return Err(unavailable());
    }
    let members = runtime.user_ids();
    invariant(
        session.voice_channel() == Some(channel_id) && members.contains(&caller),
        "BAD_REQUEST",
        "You left the voice channel.",
    )?;
    if members.contains(&recipient) {
        return Err(unavailable());
    }
    invariant(
        state
            .presence
            .allow_voice_ring(caller, recipient, std::time::Instant::now()),
        "TOO_MANY_REQUESTS",
        "Please wait before ringing again.",
    )?;
    state.pubsub.publish_for(
        vec![recipient],
        events::VOICE_RING,
        json!({ "channelId": channel_id, "callerId": caller }),
    );
    Ok(())
}

#[derive(Deserialize)]
pub struct SoundboardInput {
    clip: String,
}

pub async fn play_soundboard(session: &Session, input: SoundboardInput) -> Result<()> {
    let (runtime, channel_id) = current_runtime(session).await?;
    let state = session.state();
    let user_id = session.user.id;
    invariant(
        channel_can(state, channel_id, user_id, "SPEAK").await?,
        "FORBIDDEN",
        "You cannot speak in this channel.",
    )?;
    let (clip, audio_id, bytes): (Option<String>, Option<String>, Option<i64>) =
        sqlx::query_as("SELECT preset, audio_id, length(pcm) FROM soundboard_items WHERE id = ?")
            .bind(input.clip)
            .fetch_optional(&state.pool)
            .await?
            .ok_or_else(|| TrpcError::new("NOT_FOUND", "Soundboard item not found."))?;
    invariant(
        session.voice_channel() == Some(channel_id),
        "BAD_REQUEST",
        "You left the voice channel.",
    )?;
    invariant(
        runtime.allow_soundboard(
            user_id,
            std::time::Duration::from_micros(bytes.unwrap_or(0).max(0) as u64 * 1_000_000 / 96_000),
        ),
        "TOO_MANY_REQUESTS",
        "Soundboard is muted or a clip was just played.",
    )?;
    state.pubsub.publish_for_channel(
        channel_id,
        events::VOICE_SOUNDBOARD,
        json!({ "channelId": channel_id, "userId": user_id, "clip": clip, "audioId": audio_id }),
    );
    Ok(())
}

async fn channel_can(
    state: &AppState,
    channel_id: i64,
    user_id: i64,
    permission: &str,
) -> Result<bool> {
    Ok(permissions::channel_user_can(&state.pool, channel_id, user_id, permission, true).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinState {
    #[serde(default)]
    mic_muted: bool,
    #[serde(default)]
    sound_muted: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinInput {
    channel_id: i64,
    state: JoinState,
    attempt: Option<u64>,
    #[serde(default)]
    resume_only: bool,
}

/// `voice.join`: into the room (out of any other), answering the router's capabilities
pub async fn join(session: &Session, input: JoinInput) -> Result<Value> {
    let state = session.state();
    let pool = &state.pool;
    let user_id = session.user.id;

    permissions::needs_permission(pool, user_id, "JOIN_VOICE_CHANNELS").await?;

    // a moderator move lets the user in without `JOIN`
    let moved = state.voice.has_move_grant(user_id, input.channel_id);

    if !moved {
        permissions::needs_channel_permission(pool, input.channel_id, user_id, "JOIN").await?;
    }

    let channel: Option<(String, i64, String)> =
        sqlx::query_as("SELECT type, is_dm_channel, name FROM channels WHERE id = ?")
            .bind(input.channel_id)
            .fetch_optional(pool)
            .await?;
    let Some((kind, is_dm, name)) = channel else {
        return Err(TrpcError::new("NOT_FOUND", "Channel not found"));
    };

    invariant(
        kind == "VOICE",
        "BAD_REQUEST",
        "Channel is not a voice channel",
    )?;
    invariant(
        is_dm == 0,
        "BAD_REQUEST",
        "Cannot join a direct message channel as a voice channel",
    )?;

    let can_speak = channel_can(state, input.channel_id, user_id, "SPEAK").await?;

    let Some(runtime) = state.voice.runtime(input.channel_id) else {
        return Err(TrpcError::new(
            "INTERNAL_SERVER_ERROR",
            "Voice runtime not found for this channel",
        ));
    };

    if let Some(previous) = state.voice.runtime_of_user(user_id) {
        invariant(
            !input.resume_only || session.voice_channel() == Some(previous.id),
            "CONFLICT",
            "Voice is already active on another device.",
        )?;
        remove_user_from_voice(state, &previous, user_id).await;
    }

    let started = runtime.add_user(
        user_id,
        crate::voice::UserState {
            mic_muted: input.state.mic_muted || !can_speak,
            sound_muted: input.state.sound_muted,
            ..Default::default()
        },
    );

    if moved {
        state.voice.consume_move_grant(user_id);
    }

    session.set_voice_membership(Some(input.channel_id), moved, input.attempt);

    if started {
        publish_channel_state(state, &runtime, runtime.user_ids()).await;
    }

    publish_presence(
        state,
        &runtime,
        runtime.user_ids(),
        events::USER_JOIN_VOICE,
        json!({ "channelId": input.channel_id, "userId": user_id, "state": runtime.user_state(user_id) }),
    )
    .await;

    tracing::info!("{} joined voice channel {name}", session.user.name);

    Ok(json!({ "routerRtpCapabilities": runtime.rtp_capabilities() }))
}

/// `voice.leave`
pub async fn leave(session: &Session) -> Result<()> {
    let state = session.state();
    let (runtime, channel_id) = current_runtime(session).await?;

    let kind: Option<String> = sqlx::query_scalar("SELECT type FROM channels WHERE id = ?")
        .bind(channel_id)
        .fetch_optional(&state.pool)
        .await?;
    let Some(kind) = kind else {
        return Err(TrpcError::new("NOT_FOUND", "Channel not found"));
    };

    invariant(
        kind == "VOICE",
        "BAD_REQUEST",
        "Channel is not a voice channel",
    )?;
    invariant(
        runtime.has_user(session.user.id),
        "BAD_REQUEST",
        "User not in voice channel",
    )?;

    remove_user_from_voice(state, &runtime, session.user.id).await;
    session.set_voice_membership(None, false, None);
    Ok(())
}

/// `voice.createProducerTransport` / `voice.createConsumerTransport`
pub async fn create_transport(session: &Session, producing: bool) -> Result<Value> {
    let (runtime, _) = current_runtime(session).await?;

    runtime
        .create_user_transport(session.user.id, producing)
        .await
        .map_err(TrpcError::internal)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectInput {
    dtls_parameters: Value,
}

/// `voice.connectProducerTransport` / `voice.connectConsumerTransport`
pub async fn connect_transport(
    session: &Session,
    input: ConnectInput,
    producing: bool,
) -> Result<()> {
    let (runtime, _) = current_runtime(session).await?;
    let Some(transport) = runtime.transport(session.user.id, producing) else {
        let side = if producing { "Producer" } else { "Consumer" };
        return Err(TrpcError::new(
            "NOT_FOUND",
            &format!("{side} transport not found"),
        ));
    };

    let dtls_parameters: DtlsParameters = serde_json::from_value(input.dtls_parameters)
        .map_err(|error| TrpcError::new("INTERNAL_SERVER_ERROR", &error.to_string()))?;

    transport
        .connect(WebRtcTransportRemoteParameters { dtls_parameters })
        .await
        .map_err(|error| TrpcError::new("INTERNAL_SERVER_ERROR", &error.to_string()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProduceInput {
    #[allow(dead_code)]
    transport_id: String,
    kind: StreamKind,
    rtp_parameters: Value,
    quality_layers: Option<Value>,
}

/// `STREAM_KIND_PERMISSIONS`: the channel permission, and the server one, to send a kind
fn stream_permissions(kind: StreamKind) -> Option<(&'static str, Option<&'static str>)> {
    match kind {
        StreamKind::Audio => Some(("SPEAK", None)),
        StreamKind::Video => Some(("WEBCAM", Some("ENABLE_WEBCAM"))),
        StreamKind::Screen | StreamKind::ScreenAudio => {
            Some(("SHARE_SCREEN", Some("SHARE_SCREEN")))
        }
        _ => None,
    }
}

/// `voice.produce`: a stream from the user; the room hears of it
pub async fn produce(session: &Session, input: ProduceInput) -> Result<Value> {
    let Some((channel_permission, server_permission)) = stream_permissions(input.kind) else {
        return Err(TrpcError::new("BAD_REQUEST", "Invalid stream kind"));
    };

    let state = session.state();
    let user_id = session.user.id;
    let (runtime, channel_id) = current_runtime(session).await?;

    invariant(
        channel_can(state, channel_id, user_id, channel_permission).await?,
        "FORBIDDEN",
        "Insufficient channel permissions",
    )?;

    if let Some(permission) = server_permission {
        permissions::needs_permission(&state.pool, user_id, permission).await?;
    }

    let Some(transport) = runtime.transport(user_id, true) else {
        return Err(TrpcError::new("NOT_FOUND", "Producer transport not found"));
    };

    let rtp_parameters: RtpParameters = serde_json::from_value(input.rtp_parameters)
        .map_err(|error| TrpcError::new("INTERNAL_SERVER_ERROR", &error.to_string()))?;
    let mut options = ProducerOptions::new(input.kind.media_kind(), rtp_parameters);
    options.app_data = AppData::new(json!({ "kind": input.kind.as_str(), "userId": user_id }));

    let producer = transport
        .produce(options)
        .await
        .map_err(|error| TrpcError::new("INTERNAL_SERVER_ERROR", &error.to_string()))?;
    let producer_id = producer.id().to_string();

    // as the reference, which throws once the producer exists; dropping it here closes
    // it instead of leaving it open
    let layers = VoiceRuntime::validate_quality_layers(&producer, input.quality_layers.as_ref())
        .map_err(|message| TrpcError::new("INTERNAL_SERVER_ERROR", &message))?;

    runtime.add_producer(user_id, input.kind, producer, layers);

    state.pubsub.publish_for_channel(
        channel_id,
        events::VOICE_NEW_PRODUCER,
        json!({ "channelId": channel_id, "remoteId": user_id, "kind": input.kind.as_str() }),
    );

    Ok(Value::from(producer_id))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsumeInput {
    kind: StreamKind,
    remote_id: i64,
    rtp_capabilities: Value,
    paused: Option<bool>,
    #[serde(default)]
    resume_by_id: bool,
}

/// Marks screen consumers that require their own ID on pause/resume requests.
struct ResumeById;

/// `voice.consume`: a stream of someone in the room, for this user
pub async fn consume(session: &Session, input: ConsumeInput) -> Result<Value> {
    let user_id = session.user.id;
    let (runtime, _) = current_runtime(session).await?;

    let Some(producer) = runtime.producer(input.remote_id, input.kind) else {
        return Err(TrpcError::new("NOT_FOUND", "Producer not found"));
    };
    let Some(transport) = runtime.transport(user_id, false) else {
        return Err(TrpcError::new("NOT_FOUND", "Consumer transport not found"));
    };

    let capabilities: RtpCapabilities =
        serde_json::from_value(input.rtp_capabilities).unwrap_or_default();

    if !runtime.can_consume(&producer.id(), &capabilities) {
        tracing::warn!(
            "user {user_id} cannot consume the {} stream of user {}",
            input.kind.as_str(),
            input.remote_id
        );
        return Err(TrpcError::new(
            "PRECONDITION_FAILED",
            "Your browser can't play the video codec this stream uses.",
        ));
    }

    let mut options = ConsumerOptions::new(producer.id(), capabilities);
    let resume_by_id = input.resume_by_id && input.kind == StreamKind::Screen;
    options.paused = resume_by_id || input.paused.unwrap_or(false);
    if resume_by_id {
        options.app_data = AppData::new(ResumeById);
    }

    let consumer = transport
        .consume(options)
        .await
        .map_err(|error| TrpcError::new("INTERNAL_SERVER_ERROR", &error.to_string()))?;

    let mut answer = json!({
        "producerId": producer.id().to_string(),
        "consumerId": consumer.id().to_string(),
        "consumerKind": input.kind.as_str(),
        "consumerRtpParameters": crate::voice::rtp_parameters_json(consumer.rtp_parameters()),
        "consumerType": consumer.r#type(),
        "qualityLayers": runtime.quality_layers(input.remote_id, input.kind),
    });

    if resume_by_id {
        answer["resumeById"] = Value::Bool(true);
    }

    runtime.add_consumer(
        user_id,
        input.remote_id,
        input.kind,
        consumer,
        producer.id(),
    );
    Ok(answer)
}

/// `voice.getProducers`
pub async fn get_producers(session: &Session) -> Result<Value> {
    let (runtime, _) = current_runtime(session).await?;
    Ok(runtime.remote_ids(session.user.id))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KindInput {
    kind: StreamKind,
}

// Permission checks can outlast a client retry. Snapshot only the ID before
// awaiting them so a delayed request cannot affect a replacement producer.
fn producer_at_start(session: &Session, kind: StreamKind) -> Option<ProducerId> {
    session
        .state()
        .voice
        .runtime(session.voice_channel()?)?
        .producer(session.user.id, kind)
        .map(|producer| producer.id())
}

/// `voice.closeProducer`: quietly nothing when the user already left or the stream is
/// already gone
pub async fn close_producer(session: &Session, input: KindInput) -> Result<()> {
    let state = session.state();
    let expected = producer_at_start(session, input.kind);
    permissions::needs_permission(&state.pool, session.user.id, "JOIN_VOICE_CHANNELS").await?;

    let Some(channel_id) = session.voice_channel() else {
        return Ok(());
    };
    let Some(runtime) = state.voice.runtime(channel_id) else {
        return Err(TrpcError::new(
            "INTERNAL_SERVER_ERROR",
            "Voice runtime not found for this channel",
        ));
    };
    let Some(expected) = expected else {
        return Ok(());
    };
    let Some(producer) = runtime.remove_producer(session.user.id, input.kind, Some(expected))
    else {
        return Ok(());
    };

    let producer_id = producer.id().to_string();
    drop(producer);

    state.pubsub.publish_for_channel(
        channel_id,
        events::VOICE_PRODUCER_CLOSED,
        json!({
            "channelId": channel_id,
            "remoteId": session.user.id,
            "kind": input.kind.as_str(),
            "producerId": producer_id,
        }),
    );
    Ok(())
}

/// `voice.updateState`: fields the user may not change here are ignored
pub async fn update_state(session: &Session, input: UserStateUpdate) -> Result<()> {
    let state = session.state();
    let user_id = session.user.id;
    let screen = if input.sharing_screen == Some(false) {
        producer_at_start(session, StreamKind::Screen)
    } else {
        None
    };
    let (runtime, channel_id) = current_runtime(session).await?;

    let mut update = input;

    if !channel_can(state, channel_id, user_id, "SPEAK").await? {
        update.mic_muted = None;
    }
    if !channel_can(state, channel_id, user_id, "WEBCAM").await? {
        update.webcam_enabled = None;
    }
    if !channel_can(state, channel_id, user_id, "SHARE_SCREEN").await? {
        update.sharing_screen = None;
    }

    runtime.update_user_state(user_id, update, screen);

    publish_presence(
        state,
        &runtime,
        runtime.user_ids(),
        events::USER_VOICE_STATE_UPDATE,
        json!({ "channelId": channel_id, "userId": user_id, "state": runtime.user_state(user_id) }),
    )
    .await;
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PausedInput {
    consumer_id: Option<ConsumerId>,
    remote_id: i64,
    kind: StreamKind,
    paused: bool,
}

/// `voice.setConsumerPaused`
pub async fn set_consumer_paused(session: &Session, input: PausedInput) -> Result<()> {
    invariant(
        !matches!(input.kind, StreamKind::Audio | StreamKind::ExternalAudio),
        "BAD_REQUEST",
        "Invalid stream kind",
    )?;

    let (runtime, _) = current_runtime(session).await?;
    let Some(consumer) = runtime.consumer(session.user.id, input.remote_id, input.kind) else {
        return Err(TrpcError::new("NOT_FOUND", "Consumer not found"));
    };

    // Check the same handle we operate on, even if the room replaces its entry.
    let matches_consumer = match input.consumer_id {
        Some(id) => id == consumer.id(),
        None => !consumer.app_data().is::<ResumeById>(),
    };
    if !matches_consumer {
        return Err(TrpcError::new("NOT_FOUND", "Consumer was replaced"));
    }

    let result = if input.paused {
        consumer.pause().await
    } else {
        consumer.resume().await
    };
    result.map_err(|error| TrpcError::new("INTERNAL_SERVER_ERROR", &error.to_string()))
}

/// `runtime.destroy()` for a deleted voice channel: everyone in the call is told they
/// left, then the room (and its media) closes
pub async fn destroy_room(state: &AppState, channel_id: i64) {
    let Some(runtime) = state.voice.remove_runtime(channel_id) else {
        return;
    };

    let members = runtime.user_ids();

    for member in &members {
        publish_presence(
            state,
            &runtime,
            members.clone(),
            events::USER_LEAVE_VOICE,
            json!({ "channelId": channel_id, "userId": member }),
        )
        .await;
    }

    for member in members {
        runtime.remove_user(member);
    }
}

/// tells the room and everyone who can see the channel who its Commander is now
async fn publish_commander(state: &AppState, runtime: &VoiceRuntime, members: Vec<i64>) {
    publish_presence(
        state,
        runtime,
        members,
        events::VOICE_COMMANDER_UPDATE,
        json!({ "channelId": runtime.id, "commanderId": runtime.commander() }),
    )
    .await;
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommanderInput {
    channel_id: i64,
    /// the new Commander; `null` clears the role
    user_id: Option<i64>,
}

/// `voice.setCommander` (`SET_COMMANDER`): makes a member of the call its Commander,
/// replacing any other, or clears the role. Sent as the wanted end state rather than a
/// toggle, so a repeated or crossed click cannot flip it back
pub async fn set_commander(session: &Session, input: CommanderInput) -> Result<()> {
    let state = session.state();
    permissions::needs_permission(&state.pool, session.user.id, "SET_COMMANDER").await?;
    permissions::assert_channel_access(state, input.channel_id, session.user.id).await?;

    let Some(runtime) = state.voice.runtime(input.channel_id) else {
        return Err(TrpcError::new("NOT_FOUND", "No call in this channel"));
    };
    let before = runtime.commander();

    if runtime.set_commander(input.user_id).is_none() {
        return Err(TrpcError::new(
            "BAD_REQUEST",
            "User is not in this voice channel",
        ));
    }

    if before != input.user_id {
        publish_commander(state, &runtime, runtime.user_ids()).await;
        tracing::info!(
            "{} set the commander of voice channel {} to {:?}",
            session.user.name,
            input.channel_id,
            input.user_id
        );
    }

    Ok(())
}

/// `REVOCABLE_STREAMS`: the kinds a permission change can take away, whether they are
/// the camera (else the screen share), and the channel and server permissions they need
const REVOCABLE: &[(&[StreamKind], bool, &str, &str)] = &[
    (&[StreamKind::Video], true, "WEBCAM", "ENABLE_WEBCAM"),
    (
        &[StreamKind::Screen, StreamKind::ScreenAudio],
        false,
        "SHARE_SCREEN",
        "SHARE_SCREEN",
    ),
];

/// `stopRevokedVoiceStreams`: after a role or channel permission change, cameras and
/// screen shares whose senders lost the right stop, and everyone is told
pub async fn stop_revoked_streams(state: &AppState) -> std::result::Result<(), sqlx::Error> {
    for runtime in state.voice.runtimes() {
        for (kinds, camera, channel_permission, server_permission) in REVOCABLE {
            let streaming: Vec<i64> = runtime
                .user_ids()
                .into_iter()
                .filter(|id| {
                    let user_state = runtime.user_state(*id);
                    let flagged = if *camera {
                        user_state.webcam_enabled
                    } else {
                        user_state.sharing_screen
                    };
                    flagged
                        || kinds
                            .iter()
                            .any(|kind| runtime.producer(*id, *kind).is_some())
                })
                .collect();

            if streaming.is_empty() {
                continue;
            }

            let channel_allowed =
                permissions::affected_user_ids(&state.pool, runtime.id, channel_permission).await?;

            for user_id in streaming {
                let allowed = channel_allowed.contains(&user_id)
                    && permissions::user_can(&state.pool, user_id, server_permission).await?;

                if allowed {
                    continue;
                }

                for kind in *kinds {
                    if let Some(producer) = runtime.remove_producer(user_id, *kind, None) {
                        let producer_id = producer.id().to_string();
                        drop(producer);

                        state.pubsub.publish_for_channel(
                            runtime.id,
                            events::VOICE_PRODUCER_CLOSED,
                            json!({
                                "channelId": runtime.id,
                                "remoteId": user_id,
                                "kind": kind.as_str(),
                                "producerId": producer_id,
                            }),
                        );
                    }
                }

                runtime.update_user_state(
                    user_id,
                    UserStateUpdate {
                        webcam_enabled: camera.then_some(false),
                        sharing_screen: (!camera).then_some(false),
                        ..Default::default()
                    },
                    None,
                );

                publish_presence(
                    state,
                    &runtime,
                    runtime.user_ids(),
                    events::USER_VOICE_STATE_UPDATE,
                    json!({ "channelId": runtime.id, "userId": user_id, "state": runtime.user_state(user_id) }),
                )
                .await;
            }
        }
    }

    Ok(())
}

#[derive(Deserialize)]
pub struct ReactionInput {
    emoji: String,
}

/// `voice.sendReaction`: a known emoji shown on the sender's card
pub async fn send_reaction(session: &Session, input: ReactionInput) -> Result<()> {
    let length = input.emoji.encode_utf16().count();
    invariant(
        (1..=32).contains(&length),
        "BAD_REQUEST",
        "emoji must be 1 to 32 characters",
    )?;

    let state = session.state();
    permissions::needs_permission(&state.pool, session.user.id, "SEND_VOICE_REACTION").await?;

    let (runtime, channel_id) = current_runtime(session).await?;
    super::procedures::resolve_known_emoji(&state.pool, &input.emoji).await?;

    publish_presence(
        state,
        &runtime,
        runtime.user_ids(),
        events::USER_VOICE_REACTION,
        json!({ "channelId": channel_id, "userId": session.user.id, "emoji": input.emoji }),
    )
    .await;
    Ok(())
}

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "lowercase")]
pub enum Quality {
    Auto,
    Layer {
        #[serde(rename = "spatialLayer")]
        spatial_layer: u8,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QualityInput {
    remote_id: i64,
    kind: StreamKind,
    quality: Quality,
}

/// `voice.setConsumerQuality`: the simulcast layer to receive, or the best one (`auto`)
pub async fn set_consumer_quality(session: &Session, input: QualityInput) -> Result<()> {
    invariant(
        matches!(
            input.kind,
            StreamKind::Video | StreamKind::Screen | StreamKind::ExternalVideo
        ),
        "BAD_REQUEST",
        "Invalid stream kind",
    )?;

    let state = session.state();
    let (runtime, _) = current_runtime(session).await?;
    let settings = crate::settings::get(state).await?;

    invariant(
        settings
            .get("webRtcSimulcastEnabled")
            .and_then(Value::as_bool)
            == Some(true),
        "BAD_REQUEST",
        "Simulcast is not enabled on this server",
    )?;

    let Some(consumer) = runtime.consumer(session.user.id, input.remote_id, input.kind) else {
        return Err(TrpcError::new("NOT_FOUND", "Consumer not found"));
    };

    if consumer.r#type() != mediasoup::consumer::ConsumerType::Simulcast {
        return Ok(());
    }

    let layers: Vec<u64> = runtime
        .quality_layers(input.remote_id, input.kind)
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|layer| layer["spatialLayer"].as_u64())
                .collect()
        })
        .unwrap_or_default();

    invariant(
        !layers.is_empty(),
        "BAD_REQUEST",
        "Consumer quality layers are not available",
    )?;

    let spatial = match input.quality {
        Quality::Auto => *layers.last().unwrap_or(&0) as u8,
        Quality::Layer { spatial_layer } => spatial_layer,
    };

    invariant(
        layers.contains(&u64::from(spatial)),
        "BAD_REQUEST",
        "Invalid consumer quality layer",
    )?;

    consumer
        .set_preferred_layers(ConsumerLayers {
            spatial_layer: spatial,
            temporal_layer: None,
        })
        .await
        .map_err(|error| TrpcError::new("INTERNAL_SERVER_ERROR", &error.to_string()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveInput {
    user_id: i64,
    channel_id: i64,
}

/// `voice.move`: a moderator sends someone in a call to another voice channel; their
/// client then joins it, allowed by a 30 s grant even without `JOIN` there
pub async fn move_user(session: &Session, input: MoveInput) -> Result<()> {
    let state = session.state();
    let pool = &state.pool;
    permissions::needs_permission(pool, session.user.id, "MOVE_MEMBERS").await?;

    // `loadVoiceMoveDestination`
    let channel: Option<(String, i64)> =
        sqlx::query_as("SELECT type, is_dm_channel FROM channels WHERE id = ? LIMIT 1")
            .bind(input.channel_id)
            .fetch_optional(pool)
            .await?;
    let Some((kind, is_dm)) = channel else {
        return Err(TrpcError::new("NOT_FOUND", "Channel not found"));
    };

    invariant(
        kind == "VOICE",
        "BAD_REQUEST",
        "Channel is not a voice channel",
    )?;
    invariant(
        is_dm == 0,
        "BAD_REQUEST",
        "Cannot move a user into a direct message call",
    )?;

    // the mover must see the destination themselves; the target need not
    permissions::assert_channel_access(state, input.channel_id, session.user.id).await?;
    permissions::needs_channel_permission(pool, input.channel_id, session.user.id, "JOIN").await?;

    // `moveVoiceUser`
    invariant(
        permissions::user_can(pool, input.user_id, "JOIN_VOICE_CHANNELS").await?,
        "FORBIDDEN",
        "Target user is not allowed to use voice channels",
    )?;

    let Some(runtime) = state.voice.runtime_of_user(input.user_id) else {
        return Err(TrpcError::new(
            "BAD_REQUEST",
            "User is not in a voice channel",
        ));
    };

    invariant(
        runtime.id != input.channel_id,
        "BAD_REQUEST",
        "User is already in that channel",
    )?;

    state.voice.grant_move(input.user_id, input.channel_id);
    publish_hidden_channel_to_user(state, input.user_id, input.channel_id).await?;

    state.pubsub.publish_for(
        vec![input.user_id],
        events::USER_VOICE_MOVED,
        json!({ "channelId": input.channel_id, "fromChannelId": runtime.id }),
    );

    tracing::info!(
        "{} moved user {} to voice channel {}",
        session.user.name,
        input.user_id,
        input.channel_id
    );
    Ok(())
}

/// `publishHiddenChannelToUser`: a channel the user cannot see appears for them, with
/// its call
async fn publish_hidden_channel_to_user(
    state: &AppState,
    user_id: i64,
    channel_id: i64,
) -> Result<()> {
    if permissions::channel_user_can(&state.pool, channel_id, user_id, "VIEW_CHANNEL", false)
        .await?
    {
        return Ok(());
    }

    let Some(row) = sqlx::query("SELECT * FROM channels WHERE id = ?")
        .bind(channel_id)
        .fetch_optional(&state.pool)
        .await?
    else {
        return Ok(());
    };

    state.pubsub.publish_for(
        vec![user_id],
        events::CHANNEL_CREATE,
        Value::Object(crate::schema::row("channels", &row)),
    );
    crate::publishers::sync_voice_state_for_viewers(state, channel_id, &[user_id], true);
    Ok(())
}
