//! One voice channel's room (`VoiceRuntime` in `runtimes/voice.ts`): its router, who is
//! in it with what state, and each member's transports, producers and consumers. The
//! state lock is never held across an await: mediasoup handles are cloned out first.

use crate::{
    db::now_millis,
    state::{PubSub, events},
};
use mediasoup::{prelude::*, types::data_structures::DtlsState};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};

/// `StreamKind`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamKind {
    Audio,
    Video,
    Screen,
    ScreenAudio,
    ExternalVideo,
    ExternalAudio,
}

impl StreamKind {
    pub fn media_kind(self) -> MediaKind {
        match self {
            StreamKind::Audio | StreamKind::ScreenAudio | StreamKind::ExternalAudio => {
                MediaKind::Audio
            }
            _ => MediaKind::Video,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            StreamKind::Audio => "audio",
            StreamKind::Video => "video",
            StreamKind::Screen => "screen",
            StreamKind::ScreenAudio => "screen_audio",
            StreamKind::ExternalVideo => "external_video",
            StreamKind::ExternalAudio => "external_audio",
        }
    }
}

/// `TVoiceUserState`
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserState {
    pub mic_muted: bool,
    pub sound_muted: bool,
    pub webcam_enabled: bool,
    pub sharing_screen: bool,
    pub server_muted: bool,
}

/// `voice.updateState` input: only the fields sent change
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserStateUpdate {
    pub mic_muted: Option<bool>,
    pub sound_muted: Option<bool>,
    pub webcam_enabled: Option<bool>,
    pub sharing_screen: Option<bool>,
}

impl UserStateUpdate {
    fn apply(
        self,
        state: &mut UserState,
        expected: Option<ProducerId>,
        current: Option<ProducerId>,
    ) {
        if let Some(value) = self.mic_muted {
            state.mic_muted = value;
        }
        if let Some(value) = self.sound_muted {
            state.sound_muted = value;
        }
        if let Some(value) = self.webcam_enabled {
            state.webcam_enabled = value;
        }
        // A previous stop may still clear presence after its track disappeared,
        // but cannot clear the indicator of a new screen.
        if let Some(value) = self.sharing_screen
            && (value || current.is_none() || current == expected)
        {
            state.sharing_screen = value;
        }
    }
}

#[derive(Default)]
struct Room {
    /// in join order, as the reference keeps them
    users: Vec<(i64, UserState)>,
    active_since: Option<i64>,
    producer_transports: HashMap<i64, WebRtcTransport>,
    consumer_transports: HashMap<i64, WebRtcTransport>,
    producers: HashMap<(i64, StreamKind), Producer>,
    /// per consuming user, by (remote user, kind)
    consumers: HashMap<i64, HashMap<(i64, StreamKind), Consumer>>,
    quality_layers: HashMap<(i64, StreamKind), Value>,
    /// the member whose voice the others duck under; always one of `users`
    commander: Option<i64>,
    next_soundboard: Option<Instant>,
}

impl Room {
    fn allow_soundboard(&mut self, user_id: i64, now: Instant, duration: Duration) -> bool {
        if self.next_soundboard.is_some_and(|next| now < next)
            || !self
                .users
                .iter()
                .any(|(id, voice)| *id == user_id && !voice.server_muted)
        {
            return false;
        }
        self.next_soundboard = Some(now + duration.max(Duration::from_secs(2)));
        true
    }

    /// see [`VoiceRuntime::set_commander`]
    fn set_commander(&mut self, user_id: Option<i64>) -> Option<Option<i64>> {
        if let Some(id) = user_id
            && !self.users.iter().any(|(member, _)| *member == id)
        {
            return None;
        }

        self.commander = user_id;
        Some(user_id)
    }

    /// a leaving member stops being Commander. Answers whether they were
    fn forget_commander(&mut self, user_id: i64) -> bool {
        let was = self.commander == Some(user_id);

        if was {
            self.commander = None;
        }

        was
    }
}

pub struct VoiceRuntime {
    pub id: i64,
    router: Router,
    server: WebRtcServer,
    internal_address: Option<String>,
    max_bitrate: u64,
    pubsub: PubSub,
    room: Mutex<Room>,
}

/// how long a transport waits for the announced name to resolve before it is sent
/// with the name alone
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(2);

/// Firefox ignores ICE candidates whose address is a DNS name, so a server announced by
/// name (`webRtc.announcedAddress`) could not be reached from it at all; Chrome and the
/// desktop client look the name up themselves. Each named candidate gains a copy per
/// address the name resolves to now, ranked just below it, so the name still decides
/// for the clients that resolve it and a changing home IP is followed on every join.
/// A name that does not resolve in time is sent alone, as before
async fn add_resolved_candidates(params: &mut Value) {
    let Some(candidates) = params["iceCandidates"].as_array() else {
        return;
    };
    let mut resolved: HashMap<String, Vec<std::net::IpAddr>> = HashMap::new();

    for candidate in candidates {
        let Some(name) = candidate["address"].as_str() else {
            continue;
        };

        if name.parse::<std::net::IpAddr>().is_ok() || resolved.contains_key(name) {
            continue;
        }

        let lookup = tokio::time::timeout(RESOLVE_TIMEOUT, tokio::net::lookup_host((name, 0)));
        let ips = match lookup.await {
            Ok(Ok(addresses)) => {
                let mut ips: Vec<_> = addresses.map(|address| address.ip()).collect();
                ips.dedup();
                ips
            }
            Ok(Err(error)) => {
                tracing::warn!("voice: could not resolve the announced address {name}: {error}");
                Vec::new()
            }
            Err(_) => {
                tracing::warn!("voice: resolving the announced address {name} timed out");
                Vec::new()
            }
        };

        resolved.insert(name.to_owned(), ips);
    }

    params["iceCandidates"] = Value::from(with_resolved_candidates(candidates, &resolved));
}

/// see [`add_resolved_candidates`]: each named candidate, then its numeric copies
fn with_resolved_candidates(
    candidates: &[Value],
    resolved: &HashMap<String, Vec<std::net::IpAddr>>,
) -> Vec<Value> {
    let mut out = Vec::with_capacity(candidates.len());

    for candidate in candidates {
        out.push(candidate.clone());

        let Some(ips) = candidate["address"]
            .as_str()
            .and_then(|name| resolved.get(name))
        else {
            continue;
        };

        for (index, ip) in ips.iter().enumerate() {
            let mut copy = candidate.clone();
            let ip = ip.to_string();

            copy["foundation"] = Value::from(format!(
                "{}resolved{index}",
                candidate["foundation"].as_str().unwrap_or("")
            ));
            copy["priority"] = Value::from(
                candidate["priority"]
                    .as_u64()
                    .unwrap_or(1)
                    .saturating_sub(1),
            );
            copy["ip"] = Value::from(ip.as_str());
            copy["address"] = Value::from(ip);
            out.push(copy);
        }
    }

    out
}

/// transport parameters as clients receive them (`TTransportParams`)
fn transport_params(transport: &WebRtcTransport, internal: Option<&str>) -> Value {
    let mut candidates: Vec<Value> = transport
        .ice_candidates()
        .iter()
        .map(|candidate| {
            let mut candidate = serde_json::to_value(candidate).unwrap_or(Value::Null);
            // mediasoup for Node still sends the deprecated `ip` beside `address`
            candidate["ip"] = candidate["address"].clone();
            candidate
        })
        .collect();

    // `addInternalIceCandidates`: each candidate again on the internal address, ranked
    // just above, for LAN clients that cannot reach the public one
    if let Some(internal) = internal {
        let internal_v6 = internal.contains(':');
        let extra: Vec<Value> = candidates
            .iter()
            .filter(|c| {
                let address = c["address"].as_str().unwrap_or("");
                address != internal && address.contains(':') == internal_v6
            })
            .map(|c| {
                let mut c = c.clone();
                c["foundation"] = Value::from(format!(
                    "{}internal",
                    c["foundation"].as_str().unwrap_or("")
                ));
                c["priority"] = Value::from(c["priority"].as_u64().unwrap_or(0) + 1);
                c["ip"] = Value::from(internal);
                c["address"] = Value::from(internal);
                c
            })
            .collect();
        candidates = extra.into_iter().chain(candidates).collect();
    }

    json!({
        "id": transport.id().to_string(),
        "iceParameters": transport.ice_parameters(),
        "iceCandidates": candidates,
        "dtlsParameters": transport.dtls_parameters(),
    })
}

impl VoiceRuntime {
    pub fn new(
        id: i64,
        router: Router,
        server: WebRtcServer,
        internal_address: Option<String>,
        max_bitrate: u64,
        pubsub: PubSub,
    ) -> Self {
        Self {
            id,
            router,
            server,
            internal_address,
            max_bitrate,
            pubsub,
            room: Mutex::new(Room::default()),
        }
    }

    pub fn rtp_capabilities(&self) -> Value {
        serde_json::to_value(self.router.rtp_capabilities()).unwrap_or(Value::Null)
    }

    pub fn has_user(&self, user_id: i64) -> bool {
        self.room
            .lock()
            .unwrap()
            .users
            .iter()
            .any(|(id, _)| *id == user_id)
    }

    pub fn user_ids(&self) -> Vec<i64> {
        self.room
            .lock()
            .unwrap()
            .users
            .iter()
            .map(|(id, _)| *id)
            .collect()
    }

    pub fn user_state(&self, user_id: i64) -> UserState {
        self.room
            .lock()
            .unwrap()
            .users
            .iter()
            .find(|(id, _)| *id == user_id)
            .map(|(_, state)| *state)
            .unwrap_or_default()
    }

    /// `getVoiceMap` entry: `{ users: { id: state }, activeSince }`
    pub fn voice_map_entry(&self) -> Value {
        let room = self.room.lock().unwrap();
        let users: serde_json::Map<String, Value> = room
            .users
            .iter()
            .map(|(id, state)| {
                (
                    id.to_string(),
                    serde_json::to_value(state).unwrap_or(Value::Null),
                )
            })
            .collect();

        let mut entry = json!({ "users": users, "activeSince": room.active_since });

        // only when set, so the answer is unchanged for the TypeScript client otherwise
        if let Some(commander) = room.commander {
            entry["commanderId"] = Value::from(commander);
        }

        entry
    }

    pub fn allow_soundboard(&self, user_id: i64, duration: Duration) -> bool {
        self.room
            .lock()
            .unwrap()
            .allow_soundboard(user_id, Instant::now(), duration)
    }

    /// the room's Commander, if any
    pub fn commander(&self) -> Option<i64> {
        self.room.lock().unwrap().commander
    }

    /// makes `user_id` the Commander, replacing any other, or clears the role with
    /// `None`. One lock covers the check and the change, so two moderators clicking at
    /// once leave exactly one Commander. `None` answers that the user is not in the room
    pub fn set_commander(&self, user_id: Option<i64>) -> Option<Option<i64>> {
        self.room.lock().unwrap().set_commander(user_id)
    }

    /// `addUser`; the first user starts the call. Answers whether it started
    pub fn add_user(&self, user_id: i64, state: UserState) -> bool {
        let mut room = self.room.lock().unwrap();

        if room.users.iter().any(|(id, _)| *id == user_id) {
            return false;
        }

        room.users.push((user_id, state));

        if room.users.len() == 1 {
            room.active_since = Some(now_millis());
            return true;
        }

        false
    }

    /// `removeUser`: out of the room with everything they sent or received, and no
    /// longer Commander. Answers whether the call ended and whether they were Commander
    pub fn remove_user(&self, user_id: i64) -> (bool, bool) {
        let dropped;
        let ended;
        let was_commander;
        {
            let mut room = self.room.lock().unwrap();
            let was_member = room.users.iter().any(|(id, _)| *id == user_id);
            ended = was_member && room.users.len() == 1;

            if ended {
                room.active_since = None;
            }

            was_commander = room.forget_commander(user_id);

            room.users.retain(|(id, _)| *id != user_id);
            dropped = Self::take_user_resources(&mut room, user_id);
        }

        // closed outside the lock
        drop(dropped);
        (ended, was_commander)
    }

    /// `cleanupUserResources`, handing back what to drop
    fn take_user_resources(room: &mut Room, user_id: i64) -> Vec<Box<dyn std::any::Any + Send>> {
        let mut dropped: Vec<Box<dyn std::any::Any + Send>> = Vec::new();

        if let Some(t) = room.producer_transports.remove(&user_id) {
            dropped.push(Box::new(t));
        }
        if let Some(t) = room.consumer_transports.remove(&user_id) {
            dropped.push(Box::new(t));
        }

        let keys: Vec<_> = room
            .producers
            .keys()
            .filter(|(id, _)| *id == user_id)
            .copied()
            .collect();
        for key in keys {
            room.quality_layers.remove(&key);
            if let Some(p) = room.producers.remove(&key) {
                dropped.push(Box::new(p));
            }
        }

        if let Some(own) = room.consumers.remove(&user_id) {
            dropped.push(Box::new(own));
        }

        for consumers in room.consumers.values_mut() {
            let keys: Vec<_> = consumers
                .keys()
                .filter(|(remote, _)| *remote == user_id)
                .copied()
                .collect();
            for key in keys {
                if let Some(c) = consumers.remove(&key) {
                    dropped.push(Box::new(c));
                }
            }
        }

        dropped
    }

    /// `updateUserState`: merges the given fields
    pub fn update_user_state(
        &self,
        user_id: i64,
        update: UserStateUpdate,
        expected_screen: Option<ProducerId>,
    ) {
        let mut room = self.room.lock().unwrap();

        let current = room
            .producers
            .get(&(user_id, StreamKind::Screen))
            .map(Producer::id);
        if let Some((_, state)) = room.users.iter_mut().find(|(id, _)| *id == user_id) {
            update.apply(state, expected_screen, current);
        }
    }

    async fn create_transport(&self) -> Result<WebRtcTransport, String> {
        let mut options = WebRtcTransportOptions::new_with_server(self.server.clone());
        options.enable_udp = true;
        options.enable_tcp = true;
        options.prefer_udp = true;
        options.prefer_tcp = false;
        options.initial_available_outgoing_bitrate = self.max_bitrate.min(10_000_000);

        let transport = self
            .router
            .create_webrtc_transport(options)
            .await
            .map_err(|error| error.to_string())?;

        transport
            .set_max_incoming_bitrate(self.max_bitrate)
            .await
            .map_err(|error| error.to_string())?;
        transport
            .set_max_outgoing_bitrate(self.max_bitrate)
            .await
            .map_err(|error| error.to_string())?;

        Ok(transport)
    }

    /// `createProducerTransport` / `createConsumerTransport`: replaces the user's
    /// previous one; a failed or closed DTLS connection removes it again
    pub async fn create_user_transport(
        self: &Arc<Self>,
        user_id: i64,
        producing: bool,
    ) -> Result<Value, String> {
        let transport = self.create_transport().await?;
        let mut params = transport_params(&transport, self.internal_address.as_deref());
        add_resolved_candidates(&mut params).await;
        let weak: Weak<Self> = Arc::downgrade(self);
        let transport_id = transport.id();

        // mediasoup calls this on its worker thread while it holds the transport's handlers,
        // so dropping the transport here would deadlock the worker and every call with it
        let tasks = tokio::runtime::Handle::current();

        transport
            .on_dtls_state_change(move |state| {
                if matches!(state, DtlsState::Failed | DtlsState::Closed) {
                    let weak = weak.clone();

                    tasks.spawn(async move {
                        if let Some(runtime) = weak.upgrade()
                            && runtime.remove_transport(user_id, producing, transport_id)
                        {
                            tracing::warn!(
                                channel_id = runtime.id,
                                user_id,
                                producing,
                                ?state,
                                "voice transport disconnected"
                            );
                        }
                    });
                }
            })
            .detach();

        let (previous, dropped) = {
            let mut room = self.room.lock().unwrap();
            let map = if producing {
                &mut room.producer_transports
            } else {
                &mut room.consumer_transports
            };
            let previous = map.insert(user_id, transport);
            let dropped = if previous.is_some() {
                Self::take_transport_streams(&mut room, user_id, producing)
            } else {
                Vec::new()
            };
            (previous, dropped)
        };
        drop(dropped);
        drop(previous);

        Ok(params)
    }

    /// Remove the failed transport and its streams together, before a replacement
    /// transport for the same account can register its own streams.
    fn remove_transport(&self, user_id: i64, producing: bool, transport_id: TransportId) -> bool {
        let (removed, dropped) = {
            let mut room = self.room.lock().unwrap();
            let map = if producing {
                &mut room.producer_transports
            } else {
                &mut room.consumer_transports
            };
            if map.get(&user_id).is_none_or(|t| t.id() != transport_id) {
                return false;
            }
            let removed = map.remove(&user_id);
            let dropped = Self::take_transport_streams(&mut room, user_id, producing);
            (removed, dropped)
        };
        drop(dropped);
        drop(removed);
        true
    }

    fn take_transport_streams(
        room: &mut Room,
        user_id: i64,
        producing: bool,
    ) -> Vec<Box<dyn std::any::Any + Send>> {
        if producing {
            let keys: Vec<_> = room
                .producers
                .keys()
                .filter(|(id, _)| *id == user_id)
                .copied()
                .collect();
            keys.into_iter()
                .filter_map(|key| {
                    room.quality_layers.remove(&key);
                    room.producers
                        .remove(&key)
                        .map(|p| Box::new(p) as Box<dyn std::any::Any + Send>)
                })
                .collect()
        } else {
            room.consumers
                .remove(&user_id)
                .map(|c| vec![Box::new(c) as Box<dyn std::any::Any + Send>])
                .unwrap_or_default()
        }
    }

    pub fn transport(&self, user_id: i64, producing: bool) -> Option<WebRtcTransport> {
        let room = self.room.lock().unwrap();
        let map = if producing {
            &room.producer_transports
        } else {
            &room.consumer_transports
        };
        map.get(&user_id).cloned()
    }

    /// `validateProducerQualityLayers`: simulcast video needs a labelled layer per
    /// encoding; anything else takes none. Answers the layers sorted by spatial layer
    pub fn validate_quality_layers(
        producer: &Producer,
        layers: Option<&Value>,
    ) -> Result<Value, String> {
        if producer.kind() != MediaKind::Video {
            return match layers {
                Some(_) => Err("Quality layers can only be set for video producers".into()),
                None => Ok(json!([])),
            };
        }

        if producer.r#type() != mediasoup::producer::ProducerType::Simulcast {
            return match layers {
                Some(_) => Err("Quality layers can only be set for simulcast producers".into()),
                None => Ok(json!([])),
            };
        }

        let expected = producer.rtp_parameters().encodings.len();
        let Some(Value::Array(layers)) =
            layers.filter(|l| l.as_array().is_some_and(|a| !a.is_empty()))
        else {
            return Err("Simulcast video producers require quality layer labels".into());
        };

        if layers.len() != expected {
            return Err("Quality layer count must match simulcast encoding count".into());
        }

        let mut seen = std::collections::HashSet::new();
        let mut normalized = Vec::new();

        for layer in layers {
            let label = layer["label"].as_str().unwrap_or("").trim().to_owned();

            if label.is_empty() {
                return Err("Quality layer labels cannot be empty".into());
            }

            let Some(spatial) = layer["spatialLayer"].as_u64() else {
                return Err("Quality layer spatialLayer must be a non-negative integer".into());
            };

            if !seen.insert(spatial) {
                return Err("Quality layer spatialLayer values must be unique".into());
            }

            normalized.push((spatial, label));
        }

        if (0..expected as u64).any(|layer| !seen.contains(&layer)) {
            return Err("Quality layer spatialLayer values must match encoding indexes".into());
        }

        normalized.sort_by_key(|(spatial, _)| *spatial);
        Ok(Value::Array(
            normalized
                .into_iter()
                .map(|(spatial, label)| json!({ "spatialLayer": spatial, "label": label }))
                .collect(),
        ))
    }

    /// `addProducer`: replaces the user's previous producer of that kind, with its
    /// validated quality layers (an empty list keeps none)
    pub fn add_producer(&self, user_id: i64, kind: StreamKind, producer: Producer, layers: Value) {
        let previous = {
            let mut room = self.room.lock().unwrap();

            if layers.as_array().is_some_and(|l| !l.is_empty()) {
                room.quality_layers.insert((user_id, kind), layers);
            } else {
                room.quality_layers.remove(&(user_id, kind));
            }

            room.producers.insert((user_id, kind), producer)
        };

        drop(previous);
    }

    pub fn producer(&self, user_id: i64, kind: StreamKind) -> Option<Producer> {
        self.room
            .lock()
            .unwrap()
            .producers
            .get(&(user_id, kind))
            .cloned()
    }

    /// A client close targets the observed producer. Permission revocation
    /// removes whatever is current, including a replacement.
    pub fn remove_producer(
        &self,
        user_id: i64,
        kind: StreamKind,
        expected: Option<ProducerId>,
    ) -> Option<Producer> {
        let mut room = self.room.lock().unwrap();
        if let Some(id) = expected
            && room.producers.get(&(user_id, kind))?.id() != id
        {
            return None;
        }
        room.quality_layers.remove(&(user_id, kind));
        room.producers.remove(&(user_id, kind))
    }

    pub fn quality_layers(&self, user_id: i64, kind: StreamKind) -> Value {
        self.room
            .lock()
            .unwrap()
            .quality_layers
            .get(&(user_id, kind))
            .cloned()
            .unwrap_or_else(|| json!([]))
    }

    /// `addConsumer`; when the producer closes, everyone in the room hears of it (once
    /// per consumer, as the reference's `producerclose` handler does)
    pub fn add_consumer(
        &self,
        user_id: i64,
        remote_id: i64,
        kind: StreamKind,
        consumer: Consumer,
        producer_id: ProducerId,
    ) {
        let pubsub = self.pubsub.clone();
        let channel_id = self.id;

        consumer
            .on_producer_close(move || {
                pubsub.publish_for_channel(
                    channel_id,
                    events::VOICE_PRODUCER_CLOSED,
                    json!({
                        "channelId": channel_id,
                        "remoteId": remote_id,
                        "kind": kind.as_str(),
                        "producerId": producer_id.to_string(),
                    }),
                );
            })
            .detach();

        let previous = self
            .room
            .lock()
            .unwrap()
            .consumers
            .entry(user_id)
            .or_default()
            .insert((remote_id, kind), consumer);

        drop(previous);
    }

    pub fn consumer(&self, user_id: i64, remote_id: i64, kind: StreamKind) -> Option<Consumer> {
        self.room
            .lock()
            .unwrap()
            .consumers
            .get(&user_id)
            .and_then(|consumers| consumers.get(&(remote_id, kind)))
            .cloned()
    }

    /// `getRemoteIds`: whose streams of each kind the user can consume
    pub fn remote_ids(&self, user_id: i64) -> Value {
        let room = self.room.lock().unwrap();
        let ids = |kind: StreamKind| -> Vec<i64> {
            let mut ids: Vec<i64> = room
                .producers
                .keys()
                .filter(|(id, k)| *k == kind && *id != user_id)
                .map(|(id, _)| *id)
                .collect();
            ids.sort_unstable();
            ids
        };

        json!({
            "remoteVideoIds": ids(StreamKind::Video),
            "remoteAudioIds": ids(StreamKind::Audio),
            "remoteScreenIds": ids(StreamKind::Screen),
            "remoteScreenAudioIds": ids(StreamKind::ScreenAudio),
            "remoteExternalStreamIds": [],
        })
    }

    pub fn can_consume(&self, producer_id: &ProducerId, capabilities: &RtpCapabilities) -> bool {
        self.router.can_consume(producer_id, capabilities)
    }
}

/// RTP parameters as mediasoup for Node sends them: header extensions always carry a
/// `parameters` object, which the Rust types leave out when it is empty
pub fn rtp_parameters_json(parameters: &RtpParameters) -> Value {
    let mut value = serde_json::to_value(parameters).unwrap_or(Value::Null);

    if let Some(extensions) = value
        .get_mut("headerExtensions")
        .and_then(Value::as_array_mut)
    {
        for extension in extensions {
            if extension.get("parameters").is_none() {
                extension["parameters"] = json!({});
            }
        }
    }

    value
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room_of(users: &[i64]) -> Room {
        Room {
            users: users.iter().map(|&id| (id, UserState::default())).collect(),
            ..Room::default()
        }
    }

    #[test]
    fn delayed_share_cleanup_preserves_the_replacement_and_microphone() {
        let old: ProducerId = "00000000-0000-4000-8000-000000000001".parse().unwrap();
        let new: ProducerId = "00000000-0000-4000-8000-000000000002".parse().unwrap();
        let mut state = UserState {
            sharing_screen: true,
            mic_muted: true,
            ..Default::default()
        };
        let stop = UserStateUpdate {
            sharing_screen: Some(false),
            ..Default::default()
        };
        stop.apply(&mut state, Some(old), Some(new));
        assert!(state.sharing_screen);
        stop.apply(&mut state, None, Some(new));
        assert!(state.sharing_screen);
        stop.apply(&mut state, Some(new), None);
        assert!(!state.sharing_screen);
        assert!(state.mic_muted);
    }

    #[test]
    fn soundboard_requires_a_member_who_can_speak_and_limits_the_room() {
        let mut room = room_of(&[1, 2, 3]);
        let now = Instant::now();
        room.users[2].1.server_muted = true;
        assert!(!room.allow_soundboard(99, now, Duration::ZERO));
        assert!(!room.allow_soundboard(3, now, Duration::ZERO));
        assert!(room.allow_soundboard(1, now, Duration::ZERO));
        assert!(!room.allow_soundboard(2, now + Duration::from_secs(1), Duration::ZERO));
        assert!(room.allow_soundboard(2, now + Duration::from_secs(2), Duration::ZERO));
    }

    #[test]
    fn named_candidates_gain_numeric_copies_below_them() {
        let named = json!({
            "foundation": "udpcandidate",
            "priority": 1076302079u64,
            "ip": "chat.example.com",
            "address": "chat.example.com",
            "protocol": "udp",
            "port": 40000,
            "type": "host",
        });
        let numeric =
            json!({ "foundation": "x", "priority": 5, "address": "10.0.0.2", "ip": "10.0.0.2" });
        let resolved = HashMap::from([(
            "chat.example.com".to_owned(),
            vec!["203.0.113.7".parse().unwrap()],
        )]);

        let out = with_resolved_candidates(&[named.clone(), numeric.clone()], &resolved);

        assert_eq!(out.len(), 3);
        assert_eq!(out[0], named);
        assert_eq!(out[1]["address"], "203.0.113.7");
        assert_eq!(out[1]["ip"], "203.0.113.7");
        assert_eq!(out[1]["port"], 40000);
        assert_eq!(out[1]["protocol"], "udp");
        assert_eq!(out[1]["priority"], 1076302078u64);
        assert_eq!(out[1]["foundation"], "udpcandidateresolved0");
        assert_eq!(out[2], numeric);
    }

    #[test]
    fn one_commander_switched_and_cleared() {
        let mut room = room_of(&[1, 2, 3]);

        assert_eq!(room.set_commander(Some(2)), Some(Some(2)));
        assert_eq!(room.commander, Some(2));

        // picking another switches, it never adds a second
        assert_eq!(room.set_commander(Some(3)), Some(Some(3)));
        assert_eq!(room.commander, Some(3));

        assert_eq!(room.set_commander(None), Some(None));
        assert_eq!(room.commander, None);
    }

    #[test]
    fn only_a_member_of_the_call_can_be_commander() {
        let mut room = room_of(&[1, 2]);
        room.set_commander(Some(1));

        assert_eq!(room.set_commander(Some(9)), None);
        assert_eq!(room.commander, Some(1));
    }

    #[test]
    fn the_commander_leaving_clears_it() {
        let mut room = room_of(&[1, 2]);
        room.set_commander(Some(2));

        assert!(!room.forget_commander(1));
        assert_eq!(room.commander, Some(2));
        assert!(room.forget_commander(2));
        assert_eq!(room.commander, None);
    }
}
