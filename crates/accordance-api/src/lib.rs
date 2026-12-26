//! Typed client for Accordance login, attachment uploads, chat, and voice signaling.
//!
//! mediasoup parameters (`rtpCapabilities`, `dtlsParameters`, ...) are passed through as
//! JSON values. `mediasoup-signaling` owns their meaning; this crate only carries them.

mod admin;
mod http;
pub mod types;

pub use admin::{
    AdminMember, DiskMetrics, EmojiCreator, EmojiDetails, GeneralSettings, Invite, InviteCreator,
    InviteRole, MemberSession, NewInvite, OverrideTarget, PermissionOverride, RoleDetails,
    RoleUpdate, StorageOverview,
};
pub use http::{LoginError, login, login_with_display_name, login_with_invite, server_info};
pub use trpc_client::{CloseInfo, Error, ErrorShape, Subscription};

use serde::Serialize;
use serde_json::{Value, json};
use std::sync::{Arc, RwLock};
use types::*;

/// a server address as the user types it (`http://host:port` or `https://host`)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerUrl {
    http: String,
}

impl ServerUrl {
    pub fn parse(address: &str) -> Result<Self, String> {
        let address = address.trim().trim_end_matches('/');

        let has_scheme = address.starts_with("http://") || address.starts_with("https://");

        if !has_scheme || address.split("://").nth(1).is_none_or(str::is_empty) {
            return Err("enter the server address with http:// or https://".into());
        }

        if address.contains('\\') {
            return Err("enter a valid server address".into());
        }

        let parsed = url::Url::parse(address).map_err(|_| "enter a valid server address")?;
        let host = parsed.host_str().ok_or("enter a valid server address")?;
        if parsed.scheme() == "http" && !is_local_host(host.trim_matches(['[', ']'])) {
            return Err("servers on the internet need https://".into());
        }
        if !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.query().is_some()
            || parsed.fragment().is_some()
        {
            return Err(
                "enter the server address without credentials, a query, or a fragment".into(),
            );
        }

        Ok(Self {
            http: parsed.as_str().trim_end_matches('/').to_owned(),
        })
    }

    /// `http://`: allowed on a local network, where the app shows a warning
    pub fn unencrypted(&self) -> bool {
        self.http.starts_with("http://")
    }

    /// the parsed server address without a trailing `/`, for saving and parsing again
    pub fn as_str(&self) -> &str {
        &self.http
    }

    pub fn http(&self, path: &str) -> String {
        format!("{}{path}", self.http)
    }

    /// the tRPC WebSocket lives at the server root, on the same host and port. the
    /// trailing `/` matters: without a path the query string the client appends would
    /// make an invalid request line, which the server answers with 400
    pub fn websocket(&self) -> String {
        if let Some(rest) = self.http.strip_prefix("https://") {
            format!("wss://{rest}/")
        } else {
            format!("ws://{}/", &self.http["http://".len()..])
        }
    }
}

/// loopback, private, shared (CGNAT, as Tailscale uses) and link-local addresses, and
/// local names: `localhost`, `.local`, `.lan`, `.home.arpa`, `.internal` and single-label
/// names such as `myserver`
fn is_local_host(host: &str) -> bool {
    use std::net::IpAddr;

    let host = host.trim_end_matches('.').to_ascii_lowercase();

    if let Ok(address) = host.parse::<IpAddr>() {
        return match address.to_canonical() {
            IpAddr::V4(v4) => {
                let [a, b, ..] = v4.octets();
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || (a == 100 && (64..128).contains(&b))
            }
            IpAddr::V6(v6) => {
                let first = v6.segments()[0];
                v6.is_loopback() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
            }
        };
    }

    !host.contains('.')
        || host == "localhost"
        || [".localhost", ".local", ".lan", ".home.arpa", ".internal"]
            .iter()
            .any(|suffix| host.ends_with(suffix))
}

/// one signed-in connection to a server
#[derive(Clone)]
pub struct Session {
    client: trpc_client::Client,
    server: ServerUrl,
    /// shared by every clone, so a renewed token also serves reconnects and uploads
    token: Arc<RwLock<Arc<str>>>,
}

pub(crate) const NO_INPUT: Option<()> = None;

impl Session {
    pub async fn connect(server: &ServerUrl, token: &str) -> Result<Self, Error> {
        let client =
            trpc_client::Client::connect(&server.websocket(), json!({ "token": token })).await?;

        Ok(Self {
            client,
            server: server.clone(),
            token: Arc::new(RwLock::new(Arc::from(token))),
        })
    }

    pub fn server(&self) -> &ServerUrl {
        &self.server
    }

    /// the token this session signs in with, the latest renewal if there was one
    pub fn token(&self) -> Arc<str> {
        // a poisoned lock still holds a whole `Arc`
        self.token
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// asks the server for a fresh token (`users.renewToken`, full lifetime from now) and
    /// uses it from here on. Servers without the procedure answer NOT_FOUND
    pub async fn renew_token(&self) -> Result<Arc<str>, Error> {
        #[derive(serde::Deserialize)]
        struct Renewed {
            token: String,
        }

        let renewed: Renewed = self.client.mutation("users.renewToken", NO_INPUT).await?;
        let token: Arc<str> = Arc::from(renewed.token);

        *self
            .token
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = token.clone();

        Ok(token)
    }

    /// a new connection to the same server with the same token, for recovering a dropped
    /// one. It starts unauthenticated: run the handshake and `join_server` again
    pub async fn reconnect(&self) -> Result<Self, Error> {
        let session = Self::connect(&self.server, &self.token()).await?;

        // keep sharing the token, so a renewal on either side reaches both
        Ok(Self {
            token: self.token.clone(),
            ..session
        })
    }

    /// resolves when the server closes the connection (kicks and bans have their own codes)
    pub async fn closed(&self) -> CloseInfo {
        self.client.closed().await
    }

    pub async fn update_display_name(
        &self,
        member: &types::PublicUser,
        name: &str,
    ) -> Result<(), Error> {
        let mut profile = serde_json::json!({
            "name": name,
            "profileColor": member.profile_color.as_deref().unwrap_or("#262626"),
        });
        if let Some(bio) = &member.bio {
            profile["bio"] = serde_json::json!(bio);
        }
        let _: serde_json::Value = self.client.mutation("users.update", Some(profile)).await?;
        Ok(())
    }

    /// `users.changeAvatar` / `users.changeBanner` (SET_PROFILE_IMAGE): an uploaded file
    /// ([`Session::upload_file`]) as the profile photo or background, `None` to remove it
    pub async fn change_profile_image(
        &self,
        file_id: Option<&str>,
        banner: bool,
    ) -> Result<(), Error> {
        let path = if banner {
            "users.changeBanner"
        } else {
            "users.changeAvatar"
        };
        let input = match file_id {
            Some(id) => serde_json::json!({ "fileId": id }),
            None => serde_json::json!({}),
        };
        let _: serde_json::Value = self.client.mutation(path, Some(input)).await?;
        Ok(())
    }

    pub async fn claim_ownership(&self, token: &str) -> Result<(), Error> {
        let _: serde_json::Value = self
            .client
            .mutation(
                "others.useSecretToken",
                Some(serde_json::json!({ "token": token })),
            )
            .await?;
        Ok(())
    }

    pub async fn handshake(&self) -> Result<Handshake, Error> {
        self.client.query("others.handshake", NO_INPUT).await
    }

    /// the server only accepts `joinServer` on the connection that ran the handshake
    pub async fn join_server(
        &self,
        handshake_hash: &str,
        password: Option<&str>,
    ) -> Result<JoinedServer, Error> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Input<'a> {
            handshake_hash: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            password: Option<&'a str>,
            client_version: &'a str,
        }

        self.client
            .query(
                "others.joinServer",
                Some(Input {
                    handshake_hash,
                    password,
                    client_version: concat!("rs-", env!("CARGO_PKG_VERSION")),
                }),
            )
            .await
    }

    pub async fn join_voice(
        &self,
        channel_id: i64,
        state: JoinVoiceState,
    ) -> Result<JoinedVoice, Error> {
        self.join_voice_for_attempt(channel_id, state, None, false)
            .await
    }

    pub async fn join_voice_for_attempt(
        &self,
        channel_id: i64,
        state: JoinVoiceState,
        attempt: Option<u64>,
        resume_only: bool,
    ) -> Result<JoinedVoice, Error> {
        let mut input = json!({ "channelId": channel_id, "state": state });
        if let Some(attempt) = attempt {
            input["attempt"] = json!(attempt);
        }
        if resume_only {
            input["resumeOnly"] = json!(true);
        }
        self.client.mutation("voice.join", Some(input)).await
    }

    pub async fn open_direct_message(&self, user_id: i64) -> Result<i64, Error> {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Opened {
            channel_id: i64,
        }
        let opened: Opened = self
            .client
            .mutation("dms.open", Some(json!({ "userId": user_id })))
            .await?;
        Ok(opened.channel_id)
    }

    pub fn on_direct_message(&self) -> Result<Subscription, Error> {
        self.client.subscribe("dms.onConversationUpdate", NO_INPUT)
    }

    pub fn on_read_state_updated(&self) -> Result<Subscription, Error> {
        self.client
            .subscribe("channels.onReadStateUpdate", NO_INPUT)
    }

    pub async fn mark_channel_read(&self, channel_id: i64) -> Result<(), Error> {
        self.mutation_without_output(
            "channels.markAsRead",
            Some(json!({ "channelId": channel_id })),
        )
        .await
    }

    pub async fn member_presence(
        &self,
        had_input: bool,
    ) -> Result<std::collections::BTreeMap<i64, MemberStatus>, Error> {
        self.client
            .mutation(
                "users.memberPresence",
                Some(json!({ "hadInput": had_input })),
            )
            .await
    }

    pub async fn member_activity(
        &self,
        had_input: bool,
        activity: MemberActivity,
        mode: Option<PresenceMode>,
    ) -> Result<MemberPresence, Error> {
        self.client
            .mutation(
                "users.memberActivity",
                Some(json!({ "hadInput": had_input, "activity": activity, "mode": mode })),
            )
            .await
    }

    pub fn on_member_created(&self) -> Result<Subscription, Error> {
        self.client.subscribe("users.onCreate", NO_INPUT)
    }

    pub fn on_member_updated(&self) -> Result<Subscription, Error> {
        self.client.subscribe("users.onUpdate", NO_INPUT)
    }

    pub fn on_member_deleted(&self) -> Result<Subscription, Error> {
        self.client.subscribe("users.onDelete", NO_INPUT)
    }

    /// `channels.onCreate` / `onUpdate` (a channel row) and `onDelete` (its id), for the
    /// channels this member can see
    pub fn on_channel_change(&self, what: &str) -> Result<Subscription, Error> {
        self.client
            .subscribe(&format!("channels.on{what}"), NO_INPUT)
    }

    /// `categories.onCreate` / `onUpdate` (a category row) and `onDelete` (its id)
    pub fn on_category_change(&self, what: &str) -> Result<Subscription, Error> {
        self.client
            .subscribe(&format!("categories.on{what}"), NO_INPUT)
    }

    pub async fn messages(
        &self,
        channel_id: i64,
        cursor: Option<MessageCursor>,
    ) -> Result<MessagePage, Error> {
        self.client
            .query(
                "messages.get",
                Some(json!({ "channelId": channel_id, "cursor": cursor })),
            )
            .await
    }

    pub async fn search_messages(&self, query: &str) -> Result<MessageSearch, Error> {
        self.client
            .query("messages.search", Some(json!({ "query": query })))
            .await
    }

    pub async fn message(&self, message_id: i64) -> Result<Message, Error> {
        self.client
            .query("messages.getOne", Some(json!({ "messageId": message_id })))
            .await
    }

    /// The server accepts only root messages as targets. Use the parent for a reply.
    pub async fn messages_around(
        &self,
        channel_id: i64,
        root_id: i64,
    ) -> Result<MessagePage, Error> {
        self.client
            .query(
                "messages.get",
                Some(json!({ "channelId": channel_id, "targetMessageId": root_id })),
            )
            .await
    }

    pub async fn pinned_messages(&self, channel_id: i64) -> Result<Vec<Message>, Error> {
        self.client
            .query(
                "messages.getPinned",
                Some(json!({ "channelId": channel_id })),
            )
            .await
    }

    pub async fn toggle_pin(&self, message_id: i64) -> Result<(), Error> {
        self.client
            .mutation::<Value>(
                "messages.togglePin",
                Some(json!({ "messageId": message_id })),
            )
            .await?;
        Ok(())
    }

    pub async fn send_message(
        &self,
        channel_id: i64,
        content: &str,
        files: &[String],
    ) -> Result<Option<i64>, Error> {
        self.client
            .mutation(
                "messages.send",
                Some(json!({ "channelId": channel_id, "content": content, "files": files })),
            )
            .await
    }

    /// the server's public name, description and logo (`GET /info`)
    pub async fn server_info(&self) -> Result<types::ServerInfo, LoginError> {
        http::server_info(&self.server).await
    }

    /// `others.updateSettings({ name })`: 2 to 24 characters, needs MANAGE_SETTINGS
    pub async fn update_server_name(&self, name: &str) -> Result<(), Error> {
        self.client
            .mutation::<Value>("others.updateSettings", Some(json!({ "name": name })))
            .await?;

        Ok(())
    }

    /// `others.changeLogo`: an uploaded file's id ([`Session::upload_file`]) for a new
    /// logo, `None` to remove it; needs MANAGE_SETTINGS
    pub async fn change_logo(&self, file_id: Option<&str>) -> Result<(), Error> {
        let input = match file_id {
            Some(id) => json!({ "fileId": id }),
            None => json!({}),
        };

        self.client
            .mutation::<Value>("others.changeLogo", Some(input))
            .await?;

        Ok(())
    }

    /// `others.onServerSettingsUpdate`: the public settings, after an owner changes them
    pub fn on_server_settings_update(&self) -> Result<Subscription, Error> {
        self.client
            .subscribe("others.onServerSettingsUpdate", NO_INPUT)
    }

    pub fn on_new_message(&self) -> Result<Subscription, Error> {
        self.client.subscribe("messages.onNew", NO_INPUT)
    }

    pub fn on_message_updated(&self) -> Result<Subscription, Error> {
        self.client.subscribe("messages.onUpdate", NO_INPUT)
    }

    pub fn on_message_deleted(&self) -> Result<Subscription, Error> {
        self.client.subscribe("messages.onDelete", NO_INPUT)
    }

    pub async fn toggle_reaction(&self, message_id: i64, emoji: &str) -> Result<(), Error> {
        self.mutation_without_output(
            "messages.toggleReaction",
            Some(json!({ "messageId": message_id, "emoji": emoji })),
        )
        .await
    }

    pub async fn reaction_emojis(&self) -> Result<Vec<EmojiDetails>, Error> {
        self.client.query("emojis.getForReactions", NO_INPUT).await
    }

    pub async fn edit_message(&self, message_id: i64, content: &str) -> Result<(), Error> {
        self.mutation_without_output(
            "messages.edit",
            Some(json!({ "messageId": message_id, "content": content })),
        )
        .await
    }

    pub async fn delete_message(&self, id: i64) -> Result<(), Error> {
        self.mutation_without_output("messages.delete", Some(json!({ "messageId": id })))
            .await
    }

    pub async fn delete_attachment(&self, id: i64) -> Result<(), Error> {
        self.mutation_without_output("files.delete", Some(json!({ "fileId": id })))
            .await
    }

    /// Stable attachment address. Credentials travel in a separate HTTP header or cookie.
    pub fn attachment_url(&self, file: &MessageFile) -> String {
        self.server
            .http(&format!("/public/{}", encode_component(&file.name)))
    }

    /// The server generates this preview on demand, including for previously saved files.
    pub fn attachment_thumbnail_url(&self, file: &MessageFile) -> String {
        format!("{}?thumbnail=1", self.attachment_url(file))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn download_attachment(
        &self,
        file: &MessageFile,
        path: std::path::PathBuf,
        progress: impl FnMut(u64, Option<u64>),
    ) -> Result<(), LoginError> {
        http::download_attachment(&self.attachment_url(file), &self.token(), path, progress).await
    }

    #[cfg(target_arch = "wasm32")]
    pub async fn download_attachment(
        &self,
        file: &MessageFile,
    ) -> Result<web_sys::Blob, LoginError> {
        http::download_attachment(&self.attachment_url(file), &self.token()).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn attachment_preview(&self, file: &MessageFile) -> Result<String, LoginError> {
        http::attachment_preview(&self.attachment_url(file), &self.token(), 10 * 1024 * 1024).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn attachment_thumbnail(&self, file: &MessageFile) -> Result<String, LoginError> {
        // Bound automatic requests and the data URL retained for each thumbnail.
        static THUMBNAILS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
        let _permit = THUMBNAILS
            .acquire()
            .await
            .expect("thumbnail semaphore stays open");
        http::attachment_preview(
            &self.attachment_thumbnail_url(file),
            &self.token(),
            512 * 1024,
        )
        .await
    }

    #[cfg(target_arch = "wasm32")]
    pub async fn attachment_browser_session(&self, token: bool) -> Result<(), LoginError> {
        let url = self.server.http("/attachment-session");
        let token = token.then(|| self.token());
        http::attachment_browser_session(&url, token.as_deref()).await
    }

    /// uploads a file for later use (a message attachment, a logo); returns its
    /// temporary id
    pub async fn upload_file(&self, name: &str, bytes: Vec<u8>) -> Result<String, LoginError> {
        self.upload_message_file(name, bytes).await
    }

    pub async fn upload_message_file(
        &self,
        name: &str,
        bytes: Vec<u8>,
    ) -> Result<String, LoginError> {
        http::upload(&self.server, &self.token(), &encode_component(name), bytes).await
    }

    /// where a `/public` file such as the logo is served; the logo is never behind
    /// signed links
    pub fn public_file_url(&self, file: &types::PublicFile) -> String {
        public_file_url(&self.server, file)
    }

    pub fn message_file_url(&self, file: &MessageFile) -> String {
        let mut url = self
            .server
            .http(&format!("/public/{}", encode_component(&file.name)));
        if let Some(token) = &file.access_token {
            url.push_str(&format!("?accessToken={}", encode_component(token)));
            if let Some(expires) = file.access_token_expires_at {
                url.push_str(&format!("&expires={expires}"));
            }
        }
        url
    }

    pub async fn leave_voice(&self) -> Result<(), Error> {
        self.mutation_without_output("voice.leave", NO_INPUT).await
    }

    pub async fn create_producer_transport(&self) -> Result<TransportOptions, Error> {
        self.client
            .mutation("voice.createProducerTransport", NO_INPUT)
            .await
    }

    pub async fn connect_producer_transport(&self, dtls_parameters: Value) -> Result<(), Error> {
        self.mutation_without_output(
            "voice.connectProducerTransport",
            Some(json!({ "dtlsParameters": dtls_parameters })),
        )
        .await
    }

    /// returns the new producer's id
    pub async fn produce(
        &self,
        transport_id: &str,
        kind: StreamKind,
        rtp_parameters: Value,
    ) -> Result<String, Error> {
        self.client
            .mutation(
                "voice.produce",
                Some(json!({
                    "transportId": transport_id,
                    "kind": kind,
                    "rtpParameters": rtp_parameters,
                })),
            )
            .await
    }

    pub async fn close_producer(&self, kind: StreamKind) -> Result<(), Error> {
        self.mutation_without_output("voice.closeProducer", Some(json!({ "kind": kind })))
            .await
    }

    pub async fn create_consumer_transport(&self) -> Result<TransportOptions, Error> {
        self.client
            .mutation("voice.createConsumerTransport", NO_INPUT)
            .await
    }

    pub async fn connect_consumer_transport(&self, dtls_parameters: Value) -> Result<(), Error> {
        self.mutation_without_output(
            "voice.connectConsumerTransport",
            Some(json!({ "dtlsParameters": dtls_parameters })),
        )
        .await
    }

    pub async fn get_producers(&self) -> Result<RemoteProducerIds, Error> {
        self.client.query("voice.getProducers", NO_INPUT).await
    }

    pub async fn consume(
        &self,
        kind: StreamKind,
        remote_id: i64,
        rtp_capabilities: Value,
    ) -> Result<Consumed, Error> {
        self.client
            .mutation(
                "voice.consume",
                Some(json!({
                    "kind": kind,
                    "remoteId": remote_id,
                    "rtpCapabilities": rtp_capabilities,
                })),
            )
            .await
    }

    /// Ask to start a screen paused on servers that support consumer-specific resume.
    /// Older servers ignore the opt-in and forward immediately.
    pub async fn consume_paused_screen(
        &self,
        remote_id: i64,
        rtp_capabilities: Value,
    ) -> Result<Consumed, Error> {
        self.client
            .mutation(
                "voice.consume",
                Some(json!({
                    "kind": StreamKind::Screen,
                    "remoteId": remote_id,
                    "rtpCapabilities": rtp_capabilities,
                    "resumeById": true,
                })),
            )
            .await
    }

    /// Start forwarding a screen to this viewer. Safe to repeat after a lost reply.
    pub async fn resume_screen(&self, remote_id: i64, consumer_id: &str) -> Result<(), Error> {
        self.mutation_without_output(
            "voice.setConsumerPaused",
            Some(json!({
                "remoteId": remote_id, "kind": StreamKind::Screen,
                "consumerId": consumer_id, "paused": false,
            })),
        )
        .await
    }

    pub async fn update_voice_state(&self, update: VoiceStateUpdate) -> Result<(), Error> {
        self.mutation_without_output("voice.updateState", Some(update))
            .await
    }

    /// channel scoped: the server binds it to the voice channel the user is in when it is
    /// opened, so open it after [`Self::join_voice`]
    pub fn on_new_producer(&self) -> Result<Subscription, Error> {
        self.client.subscribe("voice.onNewProducer", NO_INPUT)
    }

    /// channel scoped, like [`Self::on_new_producer`]
    pub fn on_producer_closed(&self) -> Result<Subscription, Error> {
        self.client.subscribe("voice.onProducerClosed", NO_INPUT)
    }

    pub fn on_user_join_voice(&self) -> Result<Subscription, Error> {
        self.client.subscribe("voice.onJoin", NO_INPUT)
    }

    pub fn on_voice_taken_over(&self) -> Result<Subscription, Error> {
        self.client.subscribe("voice.onTakenOver", NO_INPUT)
    }

    pub fn on_user_leave_voice(&self) -> Result<Subscription, Error> {
        self.client.subscribe("voice.onLeave", NO_INPUT)
    }

    pub fn on_user_voice_state(&self) -> Result<Subscription, Error> {
        self.client.subscribe("voice.onUpdateState", NO_INPUT)
    }

    pub async fn play_soundboard(&self, id: &str) -> Result<(), Error> {
        self.mutation_without_output("voice.playSoundboard", Some(json!({ "clip": id })))
            .await
    }

    pub async fn soundboard_items(&self) -> Result<Vec<SoundboardItem>, Error> {
        self.client.query("soundboard.list", NO_INPUT).await
    }

    pub async fn save_soundboard_item(
        &self,
        id: Option<&str>,
        name: &str,
        wav: &[u8],
    ) -> Result<(), Error> {
        use base64::{Engine, engine::general_purpose::STANDARD};

        self.mutation_without_output(
            "soundboard.save",
            Some(json!({ "id": id, "name": name, "wav": STANDARD.encode(wav) })),
        )
        .await
    }

    pub async fn delete_soundboard_item(&self, id: &str) -> Result<(), Error> {
        self.mutation_without_output("soundboard.delete", Some(json!({ "id": id })))
            .await
    }

    pub async fn soundboard_audio(&self, id: &str) -> Result<Vec<i16>, Error> {
        use base64::{Engine, engine::general_purpose::STANDARD};
        use serde::de::Error as _;

        let body: String = self
            .client
            .query("soundboard.audio", Some(json!({ "id": id })))
            .await?;
        let invalid = || Error::Decode(serde_json::Error::custom("invalid soundboard audio"));
        const MAX_BYTES: usize = 48_000 * 5 * 2;
        if body.len() > MAX_BYTES.div_ceil(3) * 4 {
            return Err(invalid());
        }
        let bytes = STANDARD.decode(body).map_err(|_| invalid())?;
        if bytes.is_empty() || bytes.len() > MAX_BYTES || bytes.len() % 2 != 0 {
            return Err(invalid());
        }
        Ok(bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|sample| i16::from_le_bytes(*sample))
            .collect())
    }

    pub fn on_voice_soundboard(&self) -> Result<Subscription, Error> {
        self.client.subscribe("voice.onSoundboard", NO_INPUT)
    }

    pub async fn ring_voice_member(&self, user_id: i64) -> Result<(), Error> {
        self.mutation_without_output("voice.ring", Some(json!({ "userId": user_id })))
            .await
    }

    pub fn on_voice_ring(&self) -> Result<Subscription, Error> {
        self.client.subscribe("voice.onRing", NO_INPUT)
    }

    /// makes `user_id` the Commander of the call in `channel_id`, replacing any other, or
    /// clears the role with `None` (`SET_COMMANDER`)
    pub async fn set_voice_commander(
        &self,
        channel_id: i64,
        user_id: Option<i64>,
    ) -> Result<(), Error> {
        self.mutation_without_output(
            "voice.setCommander",
            Some(json!({ "channelId": channel_id, "userId": user_id })),
        )
        .await
    }

    /// [`types::VoiceCommander`] for every voice channel the user can see
    pub fn on_voice_commander(&self) -> Result<Subscription, Error> {
        self.client.subscribe("voice.onCommanderUpdate", NO_INPUT)
    }

    async fn mutation_without_output(
        &self,
        path: &str,
        input: Option<impl Serialize>,
    ) -> Result<(), Error> {
        // procedures that return nothing answer with `null` or no data at all
        let _: Option<Value> = self.client.mutation(path, input).await?;

        Ok(())
    }
}

/// [`Session::public_file_url`] before signing in
pub fn public_file_url(server: &ServerUrl, file: &types::PublicFile) -> String {
    server.http(&format!("/public/{}", encode_component(&file.name)))
}

fn encode_component(value: &str) -> String {
    use std::fmt::Write;
    let mut encoded = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            write!(encoded, "%{byte:02X}").expect("writing to a String");
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_keeps_reply_and_attachment_destinations() {
        let results: MessageSearch = serde_json::from_value(json!({
            "messages": [{"id": 8, "parentMessageId": 5, "channelId": 1,
                "channelName": "general", "plainContent": "sample"}],
            "files": [{"messageId": 12, "channelId": 2, "channelName": "files",
                "messageContent": null, "file": {"name": "a", "originalName": "sample.txt"}}],
            "truncated": true
        }))
        .unwrap();
        assert_eq!(results.messages[0].parent_message_id, Some(5));
        assert_eq!(results.files[0].message_id, 12);
        assert_eq!(results.files[0].file.original_name, "sample.txt");
        assert!(results.truncated);
    }

    #[test]
    fn derives_the_websocket_address_from_the_server_address() {
        let local = ServerUrl::parse("http://127.0.0.1:4995/").unwrap();
        let hosted = ServerUrl::parse(" https://chat.example.com ").unwrap();

        assert_eq!(local.websocket(), "ws://127.0.0.1:4995/");
        assert_eq!(local.http("/login"), "http://127.0.0.1:4995/login");
        assert_eq!(hosted.websocket(), "wss://chat.example.com/");
    }

    #[test]
    fn refuses_unencrypted_servers_on_the_internet() {
        for local in [
            "http://127.0.0.1:4991",
            "http://localhost:4991",
            "http://192.168.1.20:4991",
            "http://10.0.0.5",
            "http://100.101.102.103:4991",
            "http://[::1]:4991",
            "http://[fd00::5]:4991",
            "http://myserver:4991",
            "http://box.local",
            "http://nas.home.arpa:4991/",
        ] {
            let url = ServerUrl::parse(local).unwrap_or_else(|e| panic!("{local}: {e}"));
            assert!(url.unencrypted(), "{local}");
        }
        for public in [
            "http://chat.example.com",
            "http://8.8.8.8:4991",
            "http://[2001:db8::1]:4991",
            "http://user@chat.example.com:4991",
            "http://100.128.0.1",
        ] {
            assert_eq!(
                ServerUrl::parse(public),
                Err("servers on the internet need https://".into()),
                "{public}"
            );
        }
        let hosted = ServerUrl::parse("https://chat.example.com").unwrap();
        assert!(!hosted.unencrypted());
    }

    #[test]
    fn rejects_ambiguous_or_credential_bearing_server_addresses() {
        for address in [
            r"http://example.com\@localhost",
            "https://user:password@localhost",
            "https://localhost?x=1",
            "https://localhost#part",
            "https://localhost:bad",
        ] {
            assert!(ServerUrl::parse(address).is_err(), "{address}");
        }
        let address = ServerUrl::parse(" https://Chat.Example.com:443/prefix/ ").unwrap();
        assert_eq!(
            address.http("/login"),
            "https://chat.example.com/prefix/login"
        );
    }

    #[test]
    fn rejects_an_address_without_a_scheme() {
        assert!(ServerUrl::parse("chat.example.com").is_err());
        assert!(ServerUrl::parse("https://").is_err());
    }
}
