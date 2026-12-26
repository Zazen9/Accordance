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

#[derive(Debug, Clone, PartialEq, Deserialize)]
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
    /// a direct message's channel; the server names it `isDmChannel` in channel rows
    #[serde(default, alias = "isDmChannel")]
    pub is_dm: bool,
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default)]
    pub private: bool,
}

/// a channel category, which holds channels in order
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Category {
    pub id: i64,
    pub name: String,
    #[serde(default)]
    pub position: i64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicUser {
    pub id: i64,
    pub name: String,
    #[serde(default)]
    pub status: MemberStatus,
    pub profile_color: Option<String>,
    pub bio: Option<String>,
    #[serde(default)]
    pub role_ids: Vec<i64>,
    /// the profile photo; a link from [`crate::Session::message_file_url`]
    #[serde(default)]
    pub avatar: Option<MessageFile>,
    /// the profile background, shown behind the member's voice tile
    #[serde(default)]
    pub banner: Option<MessageFile>,
    /// built-in system account (e.g. the "Accordance" account that wrote the welcome message)
    #[serde(default)]
    pub is_system: bool,
}

impl PublicUser {
    /// True for the built-in "Accordance" system account (user 1). Newer servers send
    /// `isSystem: true`; against older servers fall back to user 1 named "Accordance"
    /// with no roles (see `server::db::system_user`).
    pub fn is_system_account(&self) -> bool {
        self.is_system || (self.id == 1 && self.name == "Accordance" && self.role_ids.is_empty())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemberStatus {
    Online,
    Away,
    #[default]
    #[serde(other)]
    Offline,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PresenceMode {
    #[default]
    Automatic,
    Away,
    Offline,
    Dynamic,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, serde::Serialize)]
pub struct MemberActivity {
    pub game: Option<String>,
    #[serde(default, rename = "gameOnSteam")]
    pub game_on_steam: bool,
    pub music: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MemberPresence {
    pub mode: PresenceMode,
    pub statuses: std::collections::BTreeMap<i64, MemberStatus>,
    pub activities: std::collections::BTreeMap<i64, MemberActivity>,
}

pub const DELETED_USER_NAME: &str = "__deleted_user__";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserDeleted {
    pub user_id: i64,
    pub is_wipe: bool,
}

/// a server role and its global permissions (`Permission` names such as
/// `MANAGE_SETTINGS`)
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Role {
    pub id: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default)]
    pub permissions: Vec<String>,
}

/// the owner role, which may do everything (`OWNER_ROLE_ID`)
pub const OWNER_ROLE_ID: i64 = 1;

/// a stored file served from `/public` (the server logo)
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicFile {
    pub name: String,
}

/// `GET /info`: what anyone may see before signing in, as the React connect screen shows
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerInfo {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub logo: Option<PublicFile>,
}

/// `others.onServerSettingsUpdate` (the public settings); only what the client uses
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicSettings {
    /// Older servers omit the troubleshooting control.
    #[serde(default)]
    pub show_share_diagnostics: bool,
    pub name: String,
    pub direct_messages_enabled: Option<bool>,
    pub storage_file_sharing_in_direct_messages: Option<bool>,
    pub storage_upload_max_file_size: Option<u64>,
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
    /// the member the others duck under; absent when there is none
    #[serde(default)]
    pub commander_id: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinedServer {
    pub server_name: String,
    #[serde(default)]
    pub server_id: Option<String>,
    #[serde(default)]
    pub read_states: BTreeMap<i64, u64>,
    pub own_user_id: i64,
    #[serde(default)]
    pub can_claim_ownership: bool,
    pub channels: Vec<Channel>,
    #[serde(default)]
    pub categories: Vec<Category>,
    pub users: Vec<PublicUser>,
    #[serde(default)]
    pub direct_messages: Vec<DirectMessage>,
    #[serde(default)]
    pub public_settings: PublicSettings,
    /// keyed by channel id
    #[serde(default)]
    pub voice_map: BTreeMap<String, VoiceChannelState>,
    #[serde(default)]
    pub roles: Vec<Role>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectMessage {
    pub channel_id: i64,
    pub user_id: i64,
    pub last_message_at: i64,
    pub closed_at: Option<i64>,
}

impl JoinedServer {
    /// whether this client's user holds a global permission, as the React client's
    /// `rolesCan`: the owner always does. Only for what the UI offers; the server checks
    /// every operation itself
    pub fn can(&self, permission: &str) -> bool {
        let Some(own) = self.users.iter().find(|user| user.id == self.own_user_id) else {
            return false;
        };

        own.role_ids.contains(&OWNER_ROLE_ID)
            || self
                .roles
                .iter()
                .filter(|role| own.role_ids.contains(&role.id))
                .any(|role| role.permissions.iter().any(|held| held == permission))
    }

    pub fn text_channels(&self) -> impl Iterator<Item = &Channel> {
        self.channels
            .iter()
            .filter(|channel| channel.kind == ChannelType::Text && !channel.is_dm)
    }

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

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageCursor {
    pub created_at: i64,
    pub id: i64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageSearch {
    pub messages: Vec<MessageMatch>,
    pub files: Vec<FileMatch>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageMatch {
    pub id: i64,
    pub channel_id: i64,
    pub channel_name: String,
    pub parent_message_id: Option<i64>,
    pub plain_content: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileMatch {
    pub message_id: i64,
    pub channel_id: i64,
    pub channel_name: String,
    pub file: MessageFile,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    #[serde(default)]
    pub pinned: bool,
    pub id: i64,
    pub channel_id: i64,
    pub user_id: i64,
    pub content: String,
    pub editable: Option<bool>,
    pub created_at: i64,
    pub parent_message_id: Option<i64>,
    pub files: Vec<MessageFile>,
    #[serde(default)]
    pub reactions: Vec<MessageReaction>,
    #[serde(default)]
    pub metadata: serde_json::Value,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageReaction {
    pub emoji: String,
    pub user_id: Option<i64>,
    pub file: Option<MessageFile>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageFile {
    pub id: Option<i64>,
    pub name: String,
    pub original_name: String,
    pub mime_type: Option<String>,
    #[serde(rename = "_accessToken")]
    pub access_token: Option<String>,
    #[serde(rename = "_accessTokenExpiresAt")]
    pub access_token_expires_at: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageDeleted {
    pub message_id: i64,
    pub channel_id: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessagePage {
    pub messages: Vec<Message>,
    pub next_cursor: Option<MessageCursor>,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundboardClip {
    Chime,
    Drumroll,
    Fanfare,
}

impl SoundboardClip {
    pub const ALL: [Self; 3] = [Self::Chime, Self::Drumroll, Self::Fanfare];

    pub fn id(self) -> &'static str {
        match self {
            Self::Chime => "chime",
            Self::Drumroll => "drumroll",
            Self::Fanfare => "fanfare",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Chime => "Chime",
            Self::Drumroll => "Drumroll",
            Self::Fanfare => "Fanfare",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceSoundboard {
    pub channel_id: i64,
    #[serde(default)]
    pub user_id: Option<i64>,
    #[serde(default)]
    pub clip: Option<SoundboardClip>,
    #[serde(default)]
    pub audio_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SoundboardItem {
    pub id: String,
    pub name: String,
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
    /// The server held this screen for a resume addressed to its consumer ID.
    #[serde(default)]
    pub resume_by_id: bool,
    pub producer_id: String,
    pub consumer_id: String,
    pub consumer_kind: StreamKind,
    pub consumer_rtp_parameters: Value,
    pub consumer_type: String,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceRing {
    pub channel_id: i64,
    pub caller_id: i64,
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceStateUpdate {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mic_muted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound_muted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub webcam_enabled: Option<bool>,
    /// the server drops this without the channel's share screen permission
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sharing_screen: Option<bool>,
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

/// `voice.onCommanderUpdate`: who the channel's Commander is now
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceCommander {
    pub channel_id: i64,
    #[serde(default)]
    pub commander_id: Option<i64>,
}

/// `voice.onLeave`
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserLeftVoice {
    pub channel_id: i64,
    pub user_id: i64,
}

#[cfg(test)]
mod chat_tests {
    use super::*;

    #[test]
    fn decodes_reference_chat_history_and_live_reply() {
        let fixture: Value =
            serde_json::from_str(include_str!("../../../tools/fixtures/reference-chat.json"))
                .unwrap();
        let latest: MessagePage = serde_json::from_value(fixture["latest"].clone()).unwrap();
        let older: MessagePage = serde_json::from_value(fixture["older"].clone()).unwrap();
        let oldest: MessagePage = serde_json::from_value(fixture["oldest"].clone()).unwrap();
        let live: Message = serde_json::from_value(fixture["onNew"].clone()).unwrap();

        assert_eq!(latest.next_cursor.unwrap().id, live.id);
        assert_eq!(latest.messages[0].id, live.id);
        assert!(live.created_at >= older.messages[0].created_at);
        assert!(oldest.next_cursor.is_none());
        assert_eq!(live.files[0].original_name, "fixture.txt");
        assert!(live.files[0].access_token.is_none());
        assert!(live.parent_message_id.is_none());
        assert_eq!(live.editable, Some(true));

        let mut updated = fixture["onNew"].clone();
        updated["editable"] = Value::Bool(false);
        updated["reactions"] = serde_json::json!([
            { "emoji": "👍", "userId": 5, "file": null },
            { "emoji": "party", "userId": null, "file": updated["files"][0] }
        ]);
        let updated: Message = serde_json::from_value(updated).unwrap();
        assert_eq!(updated.editable, Some(false));
        assert_eq!(updated.reactions[0].user_id, Some(5));
        assert_eq!(updated.reactions[1].emoji, "party");
        assert!(updated.reactions[1].file.is_some());
    }
}

#[cfg(test)]
mod permission_tests {
    use super::*;

    fn server(own_roles: Vec<i64>) -> JoinedServer {
        serde_json::from_value(serde_json::json!({
            "serverName": "S",
            "ownUserId": 5,
            "channels": [],
            "users": [{ "id": 5, "name": "me", "roleIds": own_roles }],
            "roles": [
                { "id": 1, "permissions": [] },
                { "id": 2, "permissions": ["MANAGE_SETTINGS"] },
                { "id": 3, "permissions": ["SEND_MESSAGES"] }
            ]
        }))
        .unwrap()
    }

    #[test]
    fn owners_and_roles_with_the_permission_can() {
        assert!(server(vec![1]).can("MANAGE_SETTINGS"));
        assert!(server(vec![3, 2]).can("MANAGE_SETTINGS"));
        assert!(!server(vec![3]).can("MANAGE_SETTINGS"));
        assert!(!server(vec![]).can("MANAGE_SETTINGS"));
    }

    #[test]
    fn reads_unread_counts_from_join() {
        let joined: JoinedServer = serde_json::from_value(serde_json::json!({
            "serverName": "S",
            "serverId": "server-id",
            "ownUserId": 5,
            "channels": [],
            "users": [],
            "readStates": {"12": 3, "19": 0}
        }))
        .unwrap();
        assert_eq!(joined.server_id.as_deref(), Some("server-id"));
        assert_eq!(joined.read_states, BTreeMap::from([(12, 3), (19, 0)]));
        assert!(server(vec![]).read_states.is_empty());
    }

    #[test]
    fn reads_server_info() {
        let info: ServerInfo = serde_json::from_str(
            r#"{"serverId":"x","name":"Harbor","description":null,"logo":{"name":"a b.png","id":4},"allowNewUsers":true}"#,
        )
        .unwrap();

        assert_eq!(info.name, "Harbor");
        assert_eq!(info.logo.unwrap().name, "a b.png");
    }
}
