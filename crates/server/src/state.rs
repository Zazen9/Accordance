//! What every request shares: the database, the configuration, the server's signing
//! secret, who is online, and the event bus behind tRPC subscriptions.

use crate::{
    config::{Config, Paths},
    files::TempFiles,
    voice::Voice,
};
use serde_json::Value;
use sqlx::SqlitePool;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::sync::broadcast;

#[derive(Clone)]
pub struct AppState(Arc<Inner>);

pub struct Inner {
    pub pool: SqlitePool,
    pub config: Config,
    pub paths: Paths,
    pub temp_files: TempFiles,
    /// `settings.secret_token`: signs sign-in tokens and file links; never changes
    pub secret: String,
    pub presence: Presence,
    pub pubsub: PubSub,
    pub voice: Voice,
    pub login_limits: crate::login_limits::LoginLimits,
    pub rate_limits: crate::rate_limits::RateLimits,
}

impl std::ops::Deref for AppState {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl AppState {
    pub async fn new(pool: SqlitePool, config: Config, paths: Paths) -> Result<Self, String> {
        let secret: Option<String> =
            sqlx::query_scalar("SELECT secret_token FROM settings LIMIT 1")
                .fetch_one(&pool)
                .await
                .map_err(|error| format!("server settings: {error}"))?;

        let stored_limits: Option<String> =
            sqlx::query_scalar("SELECT rate_limiters FROM settings LIMIT 1")
                .fetch_one(&pool)
                .await
                .map_err(|error| format!("rate limiter settings: {error}"))?;
        let login_limits = crate::login_limits::LoginLimits::new();
        let rate_limits = crate::rate_limits::RateLimits::new(
            config.server.rate_limiters_enabled,
            stored_limits.as_deref(),
        );
        let pubsub = PubSub::new();
        let voice = Voice::start(&config, pubsub.clone()).await?;

        // `initVoiceRuntimes`: every voice channel but DMs gets a room
        let voice_channels: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM channels WHERE type = 'VOICE' AND is_dm_channel = 0",
        )
        .fetch_all(&pool)
        .await
        .map_err(|error| format!("voice channels: {error}"))?;

        for channel_id in voice_channels {
            voice.create_runtime(channel_id).await?;
        }

        Ok(Self(Arc::new(Inner {
            pool,
            login_limits,
            rate_limits,
            config,
            paths,
            temp_files: TempFiles::default(),
            secret: secret.ok_or("secret token not found in the server settings")?,
            presence: Presence::default(),
            pubsub,
            voice,
        })))
    }
}

/// signed-in WebSocket connections per user (`userSockets` in `utils/wss.ts`); a user is
/// online while they have at least one. Each connection keeps the sender of its outgoing
/// queue, so the server can close a user's connections (`disconnectUser`)
#[derive(Default)]
pub struct Presence {
    sockets: Mutex<HashMap<i64, HashMap<u64, Outgoing>>>,
}

pub type Outgoing = tokio::sync::mpsc::UnboundedSender<axum::extract::ws::Message>;

impl Presence {
    pub fn add(&self, user_id: i64, connection: u64, outgoing: Outgoing) {
        self.sockets
            .lock()
            .unwrap()
            .entry(user_id)
            .or_default()
            .insert(connection, outgoing);
    }

    /// true when that was the user's last connection
    pub fn remove(&self, user_id: i64, connection: u64) -> bool {
        let mut sockets = self.sockets.lock().unwrap();

        let Some(connections) = sockets.get_mut(&user_id) else {
            return false;
        };

        connections.remove(&connection);

        if connections.is_empty() {
            sockets.remove(&user_id);
            return true;
        }

        false
    }

    /// closes every connection of the user with `code` (4000 kicked, 4001 banned)
    pub fn disconnect_user(&self, user_id: i64, code: u16, reason: &str) {
        use axum::extract::ws::{CloseFrame, Message};

        let senders: Vec<Outgoing> = self
            .sockets
            .lock()
            .unwrap()
            .get(&user_id)
            .map(|connections| connections.values().cloned().collect())
            .unwrap_or_default();

        for sender in senders {
            let _ = sender.send(Message::Close(Some(CloseFrame {
                code,
                reason: reason.into(),
            })));
        }
    }

    pub fn session_counts(&self) -> HashMap<i64, usize> {
        self.sockets
            .lock()
            .unwrap()
            .iter()
            .map(|(&user_id, connections)| (user_id, connections.len()))
            .collect()
    }

    pub fn online_user_ids(&self) -> Vec<i64> {
        self.sockets.lock().unwrap().keys().copied().collect()
    }

    pub fn is_online(&self, user_id: i64) -> bool {
        self.sockets.lock().unwrap().contains_key(&user_id)
    }
}

/// one published event: to every `subscribe` listener of the topic, or (with `targets`)
/// only to those users' `subscribe_for` listeners, as `utils/pubsub.ts`
#[derive(Debug)]
pub struct Event {
    pub topic: &'static str,
    pub targets: Option<Vec<i64>>,
    /// for `subscribeForChannel` listeners: the voice room it concerns
    pub channel: Option<i64>,
    pub payload: Value,
}

#[derive(Clone)]
pub struct PubSub {
    sender: broadcast::Sender<Arc<Event>>,
}

impl PubSub {
    fn new() -> Self {
        // a slow subscriber skips ahead rather than holding memory for everyone
        let (sender, _) = broadcast::channel(1024);
        Self { sender }
    }

    pub fn publish(&self, topic: &'static str, payload: Value) {
        let _ = self.sender.send(Arc::new(Event {
            topic,
            targets: None,
            channel: None,
            payload,
        }));
    }

    pub fn publish_for(&self, user_ids: Vec<i64>, topic: &'static str, payload: Value) {
        let _ = self.sender.send(Arc::new(Event {
            topic,
            targets: Some(user_ids),
            channel: None,
            payload,
        }));
    }

    /// `publishForChannel`: to the listeners of one voice room
    pub fn publish_for_channel(&self, channel_id: i64, topic: &'static str, payload: Value) {
        let _ = self.sender.send(Arc::new(Event {
            topic,
            targets: None,
            channel: Some(channel_id),
            payload,
        }));
    }

    pub fn receiver(&self) -> broadcast::Receiver<Arc<Event>> {
        self.sender.subscribe()
    }
}

/// `ServerEvents` in `packages/shared/src/events.ts`
#[allow(dead_code)]
pub mod events {
    pub const NEW_MESSAGE: &str = "newMessage";
    pub const MESSAGE_UPDATE: &str = "messageUpdate";
    pub const MESSAGE_DELETE: &str = "messageDelete";
    pub const MESSAGE_TYPING: &str = "messageTyping";
    pub const THREAD_REPLY_COUNT_UPDATE: &str = "threadReplyCountUpdate";
    pub const THREAD_FOLLOW_UPDATE: &str = "threadFollowUpdate";
    pub const USER_JOIN: &str = "userJoin";
    pub const USER_LEAVE: &str = "userLeave";
    pub const CHANNEL_CREATE: &str = "channelCreate";
    pub const CHANNEL_UPDATE: &str = "channelUpdate";
    pub const CHANNEL_DELETE: &str = "channelDelete";
    pub const CHANNEL_PERMISSIONS_UPDATE: &str = "channelPermissionsUpdate";
    pub const CHANNEL_READ_STATES_UPDATE: &str = "channelReadStatesUpdate";
    pub const CHANNEL_READ_STATES_DELTA: &str = "channelReadStatesDelta";
    pub const USER_JOIN_VOICE: &str = "userJoinVoice";
    pub const USER_LEAVE_VOICE: &str = "userLeaveVoice";
    pub const USER_VOICE_STATE_UPDATE: &str = "userVoiceStateUpdate";
    pub const USER_VOICE_MOVED: &str = "userVoiceMoved";
    pub const USER_VOICE_REACTION: &str = "userVoiceReaction";
    pub const VOICE_CHANNEL_STATE_UPDATE: &str = "voiceChannelStateUpdate";
    pub const VOICE_ADD_EXTERNAL_STREAM: &str = "voiceAddExternalStream";
    pub const VOICE_UPDATE_EXTERNAL_STREAM: &str = "voiceUpdateExternalStream";
    pub const VOICE_REMOVE_EXTERNAL_STREAM: &str = "voiceRemoveExternalStream";
    pub const VOICE_NEW_PRODUCER: &str = "voiceNewProducer";
    pub const VOICE_PRODUCER_CLOSED: &str = "voiceProducerClosed";
    pub const EMOJI_CREATE: &str = "emojiCreate";
    pub const EMOJI_UPDATE: &str = "emojiUpdate";
    pub const EMOJI_DELETE: &str = "emojiDelete";
    pub const ROLE_CREATE: &str = "roleCreate";
    pub const ROLE_UPDATE: &str = "roleUpdate";
    pub const ROLE_DELETE: &str = "roleDelete";
    pub const USER_CREATE: &str = "userCreate";
    pub const USER_UPDATE: &str = "userUpdate";
    pub const USER_DELETE: &str = "userDelete";
    pub const SERVER_SETTINGS_UPDATE: &str = "serverSettingsUpdate";
    pub const PLUGIN_LOG: &str = "pluginLog";
    pub const PLUGIN_COMMANDS_CHANGE: &str = "pluginCommandsChange";
    pub const PLUGIN_COMPONENTS_CHANGE: &str = "pluginComponentsChange";
    pub const PLUGIN_CAPABILITY_ACCESS_CHANGE: &str = "pluginCapabilityAccessChange";
    pub const PLUGIN_METADATA_CHANGE: &str = "pluginMetadataChange";
    pub const PLUGIN_PUSH: &str = "pluginPush";
    pub const PLUGIN_EPHEMERAL_RESPONSE: &str = "pluginEphemeralResponse";
    pub const CATEGORY_CREATE: &str = "categoryCreate";
    pub const CATEGORY_UPDATE: &str = "categoryUpdate";
    pub const CATEGORY_DELETE: &str = "categoryDelete";
    pub const DM_CONVERSATION_UPDATE: &str = "dmConversationUpdate";
}
