//! What every request shares: the database, the configuration, the server's signing
//! secret, who is online, and the event bus behind tRPC subscriptions.

use crate::{
    config::{Config, Paths},
    files::TempFiles,
    sessions::SessionDetails,
    trpc::Outgoing,
    voice::Voice,
};
use serde_json::Value;
use sqlx::SqlitePool;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::broadcast;

#[derive(Clone)]
pub struct AppState(Arc<Inner>);

pub struct Inner {
    pub shutdown: tokio_util::sync::CancellationToken,
    pub tasks: tokio_util::task::TaskTracker,
    pub pool: SqlitePool,
    pub config: Config,
    pub paths: Paths,
    pub temp_files: TempFiles,
    pub thumbnails: crate::thumbnails::Thumbnails,
    pub account_file_cleanup: tokio::sync::Notify,
    reaction_updates: [tokio::sync::Mutex<()>; 32],
    /// `settings.secret_token`: signs sign-in tokens and file links; never changes
    pub secret: String,
    pub presence: Presence,
    pub pubsub: PubSub,
    pub voice: Voice,
    pub login_limits: crate::login_limits::LoginLimits,
    pub rate_limits: crate::rate_limits::RateLimits,
    pub activity: crate::activity_log::ActivityLog,
    /// `[settings]` and `[storage]` in `config.ini`
    pub settings_file: crate::settings_file::SettingsFile,
}

impl std::ops::Deref for AppState {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl AppState {
    /// Keep a message's reaction broadcasts in the same order as its writes.
    pub async fn lock_reactions(&self, message_id: i64) -> tokio::sync::MutexGuard<'_, ()> {
        self.reaction_updates[message_id.rem_euclid(self.reaction_updates.len() as i64) as usize]
            .lock()
            .await
    }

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

        let activity = crate::activity_log::ActivityLog::start(pool.clone());

        Ok(Self(Arc::new(Inner {
            shutdown: Default::default(),
            tasks: Default::default(),
            settings_file: Default::default(),
            activity,
            pool,
            login_limits,
            rate_limits,
            config,
            paths,
            temp_files: TempFiles::default(),
            thumbnails: crate::thumbnails::Thumbnails::default(),
            account_file_cleanup: tokio::sync::Notify::new(),
            reaction_updates: Default::default(),
            secret: secret.ok_or("secret token not found in the server settings")?,
            presence: Presence::default(),
            pubsub,
            voice,
        })))
    }
}

#[cfg(test)]
pub(crate) async fn test_state() -> AppState {
    use crate::config::{ServerConfig, WebRtcConfig};

    let pool = crate::db::memory().await;
    let dir = std::env::temp_dir().join(format!("accordance-test-{}", uuid::Uuid::now_v7()));
    let port = std::net::UdpSocket::bind("0.0.0.0:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let config = Config {
        server: ServerConfig {
            host: String::new(),
            port: 0,
            backup_database: false,
            trusted_proxies: Vec::new(),
            rate_limiters_enabled: false,
            allow_insecure_http: false,
        },
        web_rtc: WebRtcConfig {
            port,
            max_bitrate: 1_000_000,
            announced_address: "127.0.0.1".into(),
            internal_announced_address: None,
        },
    };
    let paths = Paths::with_storage(dir.clone(), dir);
    AppState::new(pool, config, paths).await.unwrap()
}

/// signed-in WebSocket connections per user (`userSockets` in `utils/wss.ts`); a user is
/// online while they have at least one. Each connection keeps the sender of its outgoing
/// queue, so the server can close a user's connections (`disconnectUser`)
#[derive(Default)]
pub struct Presence {
    voice_ring_limits: Mutex<HashMap<(i64, bool), Instant>>,
    sockets: Mutex<HashMap<i64, HashMap<u64, Connection>>>,
    voice_transitions: [tokio::sync::Mutex<()>; 32],
}

struct Connection {
    outgoing: Outgoing,
    details: SessionDetails,
    closing: bool,
    last_input: Instant,
    activity: Option<(Instant, Activity)>,
    voice_attempt: Option<u64>,
}

#[derive(Clone, Default, serde::Deserialize, serde::Serialize)]
pub struct Activity {
    pub game: Option<String>,
    #[serde(default, rename = "gameOnSteam")]
    pub game_on_steam: bool,
    pub music: Option<String>,
}

impl Presence {
    pub fn set_activity(&self, user_id: i64, connection: u64, activity: Option<Activity>) {
        if let Some(socket) = self
            .sockets
            .lock()
            .unwrap()
            .get_mut(&user_id)
            .and_then(|sockets| sockets.get_mut(&connection))
        {
            socket.activity = activity.map(|activity| (Instant::now(), activity));
        }
    }

    pub fn clear_activity(&self, user_id: i64) {
        if let Some(sockets) = self.sockets.lock().unwrap().get_mut(&user_id) {
            for socket in sockets.values_mut() {
                socket.activity = None;
            }
        }
    }

    pub fn activities(
        &self,
        dynamic_users: &std::collections::HashSet<i64>,
    ) -> HashMap<i64, Activity> {
        self.sockets
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(&id, sockets)| {
                if !dynamic_users.contains(&id) {
                    return None;
                }
                let (_, activity) = sockets
                    .values()
                    .filter(|socket| !socket.closing)
                    .filter_map(|socket| socket.activity.as_ref())
                    .filter(|(at, _)| at.elapsed() < Duration::from_secs(45))
                    .filter(|(_, activity)| activity.game.is_some() || activity.music.is_some())
                    .max_by_key(|(at, activity)| (activity.game.is_some(), *at))?;
                let mut activity = activity.clone();
                if activity.game.is_some() {
                    activity.music = None;
                }
                Some((id, activity))
            })
            .collect()
    }

    pub fn add(
        &self,
        user_id: i64,
        connection: u64,
        outgoing: Outgoing,
        mut details: SessionDetails,
    ) -> bool {
        let mut sockets = self.sockets.lock().unwrap();
        let connections = sockets.entry(user_id).or_default();
        if let Some(socket) = connections.get_mut(&connection) {
            if socket.closing {
                return false;
            }
            details.voice_channel_id = socket.details.voice_channel_id;
            socket.details = details;
            return true;
        }
        connections.insert(
            connection,
            Connection {
                outgoing,
                details,
                closing: false,
                last_input: Instant::now(),
                activity: None,
                voice_attempt: None,
            },
        );
        true
    }

    pub fn touch(&self, user_id: i64, connection: u64) {
        if let Some(socket) = self
            .sockets
            .lock()
            .unwrap()
            .get_mut(&user_id)
            .and_then(|connections| connections.get_mut(&connection))
        {
            socket.details.last_active_at = crate::db::now_millis();
        }
    }

    /// A user is online if any connected session has recent input.
    pub fn member_statuses(
        &self,
        user_id: i64,
        connection: u64,
        had_input: bool,
    ) -> HashMap<i64, &'static str> {
        const AWAY_AFTER: Duration = Duration::from_secs(5 * 60);

        let mut sockets = self.sockets.lock().unwrap();
        let now = Instant::now();
        if had_input
            && let Some(socket) = sockets
                .get_mut(&user_id)
                .and_then(|connections| connections.get_mut(&connection))
        {
            socket.last_input = now;
            socket.details.last_active_at = crate::db::now_millis();
        }

        sockets
            .iter()
            .filter_map(|(&id, connections)| {
                let last_input = connections
                    .values()
                    .filter(|socket| !socket.closing)
                    .map(|socket| socket.last_input)
                    .max()?;
                let status = if now.duration_since(last_input) >= AWAY_AFTER {
                    "away"
                } else {
                    "online"
                };
                Some((id, status))
            })
            .collect()
    }

    /// Serialize voice requests and disconnect cleanup for an account.
    pub async fn lock_voice(&self, user_id: i64) -> tokio::sync::MutexGuard<'_, ()> {
        self.voice_transitions[user_id.rem_euclid(self.voice_transitions.len() as i64) as usize]
            .lock()
            .await
    }

    pub fn mark_voice_session(
        &self,
        user_id: i64,
        connection: u64,
        channel: Option<i64>,
        attempt: Option<u64>,
    ) -> Option<(u64, Option<u64>)> {
        let mut sockets = self.sockets.lock().unwrap();
        let connections = sockets.get_mut(&user_id)?;
        let mut displaced = None;
        for (&id, socket) in connections {
            if id == connection {
                socket.details.voice_channel_id = channel;
                socket.voice_attempt = attempt;
            } else if channel.is_some() && socket.details.voice_channel_id.take().is_some() {
                displaced = Some((id, socket.voice_attempt.take()));
            }
        }
        displaced
    }

    pub fn voice_channel(&self, user_id: i64, connection: u64) -> Option<i64> {
        self.sockets
            .lock()
            .unwrap()
            .get(&user_id)?
            .get(&connection)?
            .details
            .voice_channel_id
    }

    pub fn sessions(
        &self,
        user_id: i64,
        include_shared_ip: bool,
    ) -> Vec<(u64, SessionDetails, Vec<i64>)> {
        let sockets = self.sockets.lock().unwrap();
        let Some(connections) = sockets.get(&user_id) else {
            return Vec::new();
        };

        let mut sessions = connections
            .iter()
            .filter(|(_, socket)| !socket.closing)
            .map(|(&id, socket)| (id, socket.details.clone(), Vec::new()))
            .collect::<Vec<_>>();
        sessions.sort_unstable_by(|a, b| a.1.id.cmp(&b.1.id));
        if include_shared_ip {
            let ips: HashSet<_> = sessions
                .iter()
                .filter_map(|(_, details, _)| details.ip)
                .collect();
            let mut users_by_ip = HashMap::<_, Vec<(u64, i64)>>::new();
            for (&other_id, connections) in sockets.iter().filter(|&(&id, _)| id != user_id) {
                let first = connections.keys().copied().min().unwrap_or_default();
                let matching_ips: HashSet<_> = connections
                    .values()
                    .filter(|socket| !socket.closing)
                    .filter_map(|socket| socket.details.ip)
                    .filter(|ip| ips.contains(ip))
                    .collect();
                for ip in matching_ips {
                    users_by_ip.entry(ip).or_default().push((first, other_id));
                }
            }
            for users in users_by_ip.values_mut() {
                users.sort_unstable();
            }
            for (_, details, shared) in &mut sessions {
                if let Some(users) = details.ip.and_then(|ip| users_by_ip.get(&ip)) {
                    shared.extend(users.iter().map(|&(_, id)| id));
                }
            }
        }
        sessions
    }

    /// true when that was the user's last connection
    pub fn remove(&self, user_id: i64, connection: u64) -> (bool, Option<i64>) {
        let mut sockets = self.sockets.lock().unwrap();

        let Some(connections) = sockets.get_mut(&user_id) else {
            return (false, None);
        };

        let voice_channel = connections
            .remove(&connection)
            .and_then(|socket| socket.details.voice_channel_id);

        if connections.is_empty() {
            sockets.remove(&user_id);
            return (true, voice_channel);
        }

        (false, voice_channel)
    }

    pub fn session_connection(&self, user_id: i64, session_id: &str) -> Option<u64> {
        self.sockets
            .lock()
            .unwrap()
            .get(&user_id)?
            .iter()
            .find_map(|(&id, socket)| {
                (!socket.closing && socket.details.id == session_id).then_some(id)
            })
    }

    pub fn disconnect_session(
        &self,
        user_id: i64,
        connection: u64,
        session_id: &str,
        reason: &str,
    ) -> bool {
        let frame = close_frame(4000, reason);
        let mut sockets = self.sockets.lock().unwrap();
        let Some(socket) = sockets
            .get_mut(&user_id)
            .and_then(|connections| connections.get_mut(&connection))
            .filter(|socket| !socket.closing && socket.details.id == session_id)
        else {
            return false;
        };
        socket.closing = true;
        // Retain voice ownership until on_close can tear down the call.
        socket.outgoing.send(frame).is_ok()
    }

    /// closes every connection of the user with `code` (4000 kicked, 4001 banned)
    pub fn disconnect_user(&self, user_id: i64, code: u16, reason: &str) {
        self.disconnect_user_before_version(user_id, code, reason, None);
    }

    pub fn disconnect_user_before_version(
        &self,
        user_id: i64,
        code: u16,
        reason: &str,
        version: Option<i64>,
    ) {
        let frame = close_frame(code, reason);
        let mut sockets = self.sockets.lock().unwrap();
        if let Some(connections) = sockets.get_mut(&user_id) {
            for socket in connections.values_mut().filter(|socket| {
                !socket.closing
                    && version.is_none_or(|version| socket.details.token_version < version)
            }) {
                socket.closing = true;
                let _ = socket.outgoing.send(frame.clone());
            }
        }
    }

    pub fn disconnect_user_after(
        &self,
        user_id: i64,
        code: u16,
        reason: &str,
        delay: std::time::Duration,
    ) {
        let frame = close_frame(code, reason);
        let senders = {
            let mut sockets = self.sockets.lock().unwrap();
            sockets
                .get_mut(&user_id)
                .into_iter()
                .flat_map(|connections| connections.values_mut())
                .filter(|socket| !socket.closing)
                .map(|socket| {
                    socket.closing = true;
                    socket.outgoing.clone()
                })
                .collect::<Vec<_>>()
        };
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            for sender in senders {
                let _ = sender.send(frame.clone());
            }
        });
    }

    pub fn is_active(&self, user_id: i64, connection: u64) -> bool {
        self.sockets
            .lock()
            .unwrap()
            .get(&user_id)
            .and_then(|connections| connections.get(&connection))
            .is_some_and(|socket| !socket.closing)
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

    pub fn allow_voice_ring(&self, caller: i64, recipient: i64, now: Instant) -> bool {
        let mut limits = self.voice_ring_limits.lock().unwrap();
        limits.retain(|_, until| *until > now);
        let send = (caller, false);
        let receive = (recipient, true);
        if limits.len() >= 8192 || limits.contains_key(&send) || limits.contains_key(&receive) {
            return false;
        }
        let until = now + Duration::from_secs(30);
        limits.insert(send, until);
        limits.insert(receive, until);
        true
    }

    pub fn is_online(&self, user_id: i64) -> bool {
        self.sockets.lock().unwrap().contains_key(&user_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_rings_limit_both_members_and_expire() {
        let presence = Presence::default();
        let now = Instant::now();
        assert!(presence.allow_voice_ring(1, 2, now));
        assert!(!presence.allow_voice_ring(1, 3, now));
        assert!(!presence.allow_voice_ring(3, 2, now));
        assert!(presence.allow_voice_ring(2, 1, now));
        assert!(presence.allow_voice_ring(3, 2, now + Duration::from_secs(30)));
    }

    #[tokio::test]
    async fn voice_handoff_serializes_device_joins_and_ignores_old_disconnect() {
        let presence = Presence::default();
        for id in [10, 11] {
            let (outgoing, _receiver) = Outgoing::channel();
            let details = SessionDetails::new("127.0.0.1".parse().unwrap(), None, None, 0);
            assert!(presence.add(1, id, outgoing, details));
        }

        let first = presence.lock_voice(1).await;
        assert_eq!(
            presence.mark_voice_session(1, 10, Some(42), Some(100)),
            None
        );
        let mut second = std::pin::pin!(presence.lock_voice(1));
        assert!(futures::poll!(&mut second).is_pending());
        drop(first);
        let _second = second.await;
        assert_eq!(
            presence.mark_voice_session(1, 11, Some(42), Some(101)),
            Some((10, Some(100))),
        );
        assert_eq!(presence.voice_channel(1, 10), None);
        assert_eq!(presence.remove(1, 10), (false, None));
        assert_eq!(presence.voice_channel(1, 11), Some(42));
    }

    #[test]
    fn activity_requires_dynamic_and_a_live_connection() {
        let presence = Presence::default();
        let (outgoing, _receiver) = Outgoing::channel();
        let details = SessionDetails::new("127.0.0.1".parse().unwrap(), None, None, 0);
        presence.add(1, 10, outgoing, details);
        presence.set_activity(
            1,
            10,
            Some(Activity {
                game_on_steam: false,
                game: Some("OpenMW".into()),
                music: None,
            }),
        );

        assert!(presence.activities(&[].into()).is_empty());
        assert_eq!(
            presence.activities(&[1].into())[&1].game.as_deref(),
            Some("OpenMW")
        );
        presence.clear_activity(1);
        assert!(presence.activities(&[1].into()).is_empty());
        presence.set_activity(
            1,
            10,
            Some(Activity {
                game_on_steam: false,
                game: None,
                music: Some("Track".into()),
            }),
        );
        presence.remove(1, 10);
        assert!(presence.activities(&[1].into()).is_empty());
    }

    #[test]
    fn game_overrides_music_across_connections_until_it_stops() {
        let presence = Presence::default();
        let (outgoing, _receiver) = Outgoing::channel();
        let details = SessionDetails::new("127.0.0.1".parse().unwrap(), None, None, 0);
        presence.add(1, 10, outgoing.clone(), details.clone());
        presence.add(1, 11, outgoing, details);
        let dynamic = [1].into();

        presence.set_activity(
            1,
            10,
            Some(Activity {
                game_on_steam: true,
                game: Some("OpenMW".into()),
                music: Some("Local music".into()),
            }),
        );
        presence.set_activity(
            1,
            11,
            Some(Activity {
                game_on_steam: false,
                game: None,
                music: Some("Remote music".into()),
            }),
        );
        let activities = presence.activities(&dynamic);
        assert_eq!(activities[&1].game.as_deref(), Some("OpenMW"));
        assert!(activities[&1].game_on_steam);
        assert_eq!(activities[&1].music, None);

        presence.set_activity(1, 10, None);
        let activities = presence.activities(&dynamic);
        assert_eq!(activities[&1].game, None);
        assert_eq!(activities[&1].music.as_deref(), Some("Remote music"));
    }

    #[test]
    fn member_presence_tracks_multiple_connections() {
        let presence = Presence::default();
        let (outgoing, _receiver) = Outgoing::channel();
        let details = SessionDetails::new("127.0.0.1".parse().unwrap(), None, None, 0);
        assert!(presence.add(1, 10, outgoing.clone(), details.clone()));
        assert!(presence.add(1, 11, outgoing, details));
        assert_eq!(
            presence.member_statuses(1, 10, false).get(&1),
            Some(&"online")
        );

        for socket in presence
            .sockets
            .lock()
            .unwrap()
            .get_mut(&1)
            .unwrap()
            .values_mut()
        {
            socket.last_input -= Duration::from_secs(301);
        }
        assert_eq!(
            presence.member_statuses(1, 10, false).get(&1),
            Some(&"away")
        );
        assert_eq!(
            presence.member_statuses(1, 11, true).get(&1),
            Some(&"online")
        );

        presence.remove(1, 11);
        assert_eq!(
            presence.member_statuses(1, 10, false).get(&1),
            Some(&"away")
        );
        presence.remove(1, 10);
        assert!(presence.member_statuses(1, 10, false).is_empty());
    }
}

fn close_frame(code: u16, reason: &str) -> axum::extract::ws::Message {
    use axum::extract::ws::{CloseFrame, Message};

    // A close frame has 125 payload bytes, of which two are the status code.
    let end = reason.floor_char_boundary(reason.len().min(123));
    Message::Close(Some(CloseFrame {
        code,
        reason: reason[..end].into(),
    }))
}

/// one published event: to every `subscribe` listener of the topic, or (with `targets`)
/// only to those users' `subscribe_for` listeners, as `utils/pubsub.ts`
#[derive(Debug)]
pub struct Event {
    pub topic: &'static str,
    pub targets: Option<Vec<i64>>,
    /// for `subscribeForChannel` listeners: the voice room it concerns
    pub channel: Option<i64>,
    pub connection: Option<u64>,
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
            connection: None,
            payload,
        }));
    }

    pub fn publish_for(&self, user_ids: Vec<i64>, topic: &'static str, payload: Value) {
        let _ = self.sender.send(Arc::new(Event {
            topic,
            targets: Some(user_ids),
            channel: None,
            connection: None,
            payload,
        }));
    }

    /// `publishForChannel`: to the listeners of one voice room
    pub fn publish_for_channel(&self, channel_id: i64, topic: &'static str, payload: Value) {
        let _ = self.sender.send(Arc::new(Event {
            topic,
            targets: None,
            channel: Some(channel_id),
            connection: None,
            payload,
        }));
    }

    pub fn publish_for_connection(&self, connection: u64, topic: &'static str, payload: Value) {
        let _ = self.sender.send(Arc::new(Event {
            topic,
            targets: None,
            channel: None,
            connection: Some(connection),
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
    pub const VOICE_TAKEN_OVER: &str = "voiceTakenOver";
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
    pub const VOICE_RING: &str = "voiceRing";
    pub const VOICE_SOUNDBOARD: &str = "voiceSoundboard";
    pub const VOICE_COMMANDER_UPDATE: &str = "voiceCommanderUpdate";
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
