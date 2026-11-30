//! Request and response shapes, matching `accordance/apps/server/src/routers` and
//! `accordance/packages/shared`. Only the fields the prototype reads are declared; serde
//! ignores the rest, so new server fields do not break the client.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Handshake {
    pub handshake_hash: String,
    pub has_password: bool,
    pub server_version: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ChannelType {
    Text,
    Voice,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Channel {
    pub id: i64,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: ChannelType,
    #[serde(default)]
    pub position: i64,
    #[serde(default)]
    pub category_id: Option<i64>,
    #[serde(default)]
    pub is_dm: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicUser {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceUserState {
    #[serde(default)]
    pub mic_muted: bool,
    #[serde(default)]
    pub sound_muted: bool,
    #[serde(default)]
    pub webcam_enabled: bool,
    #[serde(default)]
    pub sharing_screen: bool,
    #[serde(default)]
    pub server_muted: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceChannelState {
    /// keyed by user id; JSON object keys are always strings
    #[serde(default)]
    pub users: BTreeMap<String, VoiceUserState>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinedServer {
    pub server_name: String,
    pub own_user_id: i64,
    pub channels: Vec<Channel>,
    pub users: Vec<PublicUser>,
    /// keyed by channel id
    #[serde(default)]
    pub voice_map: BTreeMap<String, VoiceChannelState>,
}

impl JoinedServer {
    pub fn voice_channels(&self) -> impl Iterator<Item = &Channel> {
        self.channels
            .iter()
            .filter(|channel| channel.kind == ChannelType::Voice && !channel.is_dm)
    }

    pub fn user_name(&self, user_id: i64) -> Option<&str> {
        self.users
            .iter()
            .find(|user| user.id == user_id)
            .map(|user| user.name.as_str())
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinVoiceState {
    pub mic_muted: bool,
    pub sound_muted: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinedVoice {
    pub router_rtp_capabilities: Value,
}

/// what `createProducerTransport` / `createConsumerTransport` return, handed as is to the
/// mediasoup transport on our side
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransportOptions {
    pub id: String,
    pub ice_parameters: Value,
    pub ice_candidates: Value,
    pub dtls_parameters: Value,
}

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

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteProducerIds {
    #[serde(default)]
    pub remote_audio_ids: Vec<i64>,
    #[serde(default)]
    pub remote_video_ids: Vec<i64>,
    #[serde(default)]
    pub remote_screen_ids: Vec<i64>,
    #[serde(default)]
    pub remote_screen_audio_ids: Vec<i64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Consumed {
    pub producer_id: String,
    pub consumer_id: String,
    pub consumer_kind: StreamKind,
    pub consumer_rtp_parameters: Value,
    pub consumer_type: String,
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceStateUpdate {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mic_muted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound_muted: Option<bool>,
}

/// `voice.onNewProducer`
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewProducer {
    pub channel_id: i64,
    pub remote_id: i64,
    pub kind: StreamKind,
}

/// `voice.onProducerClosed`
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProducerClosed {
    pub channel_id: i64,
    pub remote_id: i64,
    pub kind: StreamKind,
    pub producer_id: String,
}

/// `voice.onJoin` and `voice.onUpdateState`
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserVoiceState {
    pub channel_id: i64,
    pub user_id: i64,
    pub state: VoiceUserState,
}

/// `voice.onLeave`
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserLeftVoice {
    pub channel_id: i64,
    pub user_id: i64,
}
