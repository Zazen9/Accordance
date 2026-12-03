//! Voice (`runtimes/voice.ts`, `utils/mediasoup.ts`): one mediasoup worker with a
//! `WebRtcServer` that every transport shares (one UDP and one TCP port,
//! `webRtc.port`), and a runtime per non-DM voice channel holding its router and who is
//! in the room with which transports, producers and consumers.
//!
//! mediasoup objects close when their last handle is dropped, so removing a user from
//! the room's maps is what closes their transports, producers and consumers.

mod address;
mod runtime;

pub use runtime::{StreamKind, UserState, UserStateUpdate, VoiceRuntime, rtp_parameters_json};

use crate::{config::Config, state::PubSub};
use mediasoup::prelude::*;
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr},
    sync::{Arc, Mutex},
};

/// the reference router's codecs (`defaultRouterOptions`), in its own JSON
fn media_codecs() -> Vec<RtpCodecCapability> {
    let start = serde_json::json!({ "x-google-start-bitrate": 2000 });
    let with_start = |mut parameters: serde_json::Value| {
        parameters["x-google-start-bitrate"] = start["x-google-start-bitrate"].clone();
        parameters
    };
    let h264 = |profile: &str| {
        serde_json::json!({
            "kind": "video", "mimeType": "video/H264", "clockRate": 90000,
            "parameters": with_start(serde_json::json!({
                "packetization-mode": 1, "profile-level-id": profile, "level-asymmetry-allowed": 1
            })),
            "rtcpFeedback": []
        })
    };

    let codecs = serde_json::json!([
        { "kind": "video", "mimeType": "video/VP9", "clockRate": 90000,
          "parameters": with_start(serde_json::json!({ "profile-id": 0 })), "rtcpFeedback": [] },
        { "kind": "video", "mimeType": "video/VP8", "clockRate": 90000,
          "parameters": start, "rtcpFeedback": [] },
        h264("42e01f"),
        h264("640032"),
        h264("4d0032"),
        { "kind": "video", "mimeType": "video/AV1", "clockRate": 90000,
          "parameters": start, "rtcpFeedback": [] },
        { "kind": "audio", "mimeType": "audio/opus", "clockRate": 48000, "channels": 2,
          "parameters": {
              "useinbandfec": 1, "usedtx": 1, "stereo": 1, "sprop-stereo": 1,
              "maxplaybackrate": 48000, "maxaveragebitrate": 128000
          },
          "rtcpFeedback": [] }
    ]);

    serde_json::from_value(codecs).expect("valid codec list")
}

pub struct Voice {
    /// kept alive for the worker
    _manager: WorkerManager,
    worker: Worker,
    server: WebRtcServer,
    /// a second address added to every transport's ICE candidates, for LAN clients that
    /// cannot reach the public one (`webRtc.internalAnnouncedAddress`)
    internal_address: Option<String>,
    max_bitrate: u64,
    pubsub: PubSub,
    runtimes: Mutex<HashMap<i64, Arc<VoiceRuntime>>>,
    /// `voice-move-grants.ts`: a moderator moved this user to this channel until then
    move_grants: Mutex<HashMap<i64, (i64, i64)>>,
}

const MOVE_GRANT_TTL_MS: i64 = 30_000;

impl Voice {
    /// the worker and the shared `WebRtcServer`, announcing the configured or public
    /// address (the reference's `SERVER_PUBLIC_IP`); without one, loopback only
    pub async fn start(config: &Config, pubsub: PubSub) -> Result<Self, String> {
        let announced = address::resolve(&config.web_rtc.announced_address);
        let manager = WorkerManager::new();
        let worker = manager
            .create_worker(WorkerSettings::default())
            .await
            .map_err(|error| format!("mediasoup worker: {error}"))?;

        worker
            .on_dead(|reason| {
                tracing::error!("mediasoup worker died: {reason:?}");
                // The process exits today, which restarts the container. The intended
                // recovery is a new worker in this process and clients rejoining the
                // call (docs/PLAN.md, server deployment).
                std::process::exit(1);
            })
            .detach();

        let ip = if announced.is_some() {
            IpAddr::V4(Ipv4Addr::UNSPECIFIED)
        } else {
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        };
        let listen = |protocol| ListenInfo {
            protocol,
            ip,
            announced_address: announced.clone(),
            expose_internal_ip: false,
            port: Some(config.web_rtc.port),
            port_range: None,
            flags: None,
            send_buffer_size: None,
            recv_buffer_size: None,
        };
        let infos =
            WebRtcServerListenInfos::new(listen(Protocol::Udp)).insert(listen(Protocol::Tcp));
        let server = worker
            .create_webrtc_server(WebRtcServerOptions::new(infos))
            .await
            .map_err(|error| format!("WebRTC server on port {}: {error}", config.web_rtc.port))?;

        tracing::info!(
            "voice: WebRTC on {ip}:{} announcing {}",
            config.web_rtc.port,
            announced.as_deref().unwrap_or("nothing (loopback only)")
        );

        Ok(Self {
            _manager: manager,
            worker,
            server,
            internal_address: config.web_rtc.internal_announced_address.clone(),
            max_bitrate: config.web_rtc.max_bitrate,
            pubsub,
            runtimes: Mutex::new(HashMap::new()),
            move_grants: Mutex::new(HashMap::new()),
        })
    }

    /// `initVoiceRuntimes`: a runtime for every non-DM voice channel
    pub async fn create_runtime(&self, channel_id: i64) -> Result<Arc<VoiceRuntime>, String> {
        let router = self
            .worker
            .create_router(RouterOptions::new(media_codecs()))
            .await
            .map_err(|error| format!("router for channel {channel_id}: {error}"))?;
        let runtime = Arc::new(VoiceRuntime::new(
            channel_id,
            router,
            self.server.clone(),
            self.internal_address.clone(),
            self.max_bitrate,
            self.pubsub.clone(),
        ));

        self.runtimes
            .lock()
            .unwrap()
            .insert(channel_id, runtime.clone());
        Ok(runtime)
    }

    pub fn runtime(&self, channel_id: i64) -> Option<Arc<VoiceRuntime>> {
        self.runtimes.lock().unwrap().get(&channel_id).cloned()
    }

    /// a deleted voice channel's room; dropping it closes its router and everything in it
    pub fn remove_runtime(&self, channel_id: i64) -> Option<Arc<VoiceRuntime>> {
        self.runtimes.lock().unwrap().remove(&channel_id)
    }

    pub fn runtimes(&self) -> Vec<Arc<VoiceRuntime>> {
        self.runtimes.lock().unwrap().values().cloned().collect()
    }

    /// `grantVoiceMove`: the user may join that channel without `JOIN` for 30 s
    pub fn grant_move(&self, user_id: i64, channel_id: i64) {
        let now = crate::db::now_millis();
        let mut grants = self.move_grants.lock().unwrap();

        grants.retain(|_, (_, expires)| *expires > now);
        grants.insert(user_id, (channel_id, now + MOVE_GRANT_TTL_MS));
    }

    /// `hasVoiceMoveGrant`
    pub fn has_move_grant(&self, user_id: i64, channel_id: i64) -> bool {
        let mut grants = self.move_grants.lock().unwrap();
        let Some((channel, expires)) = grants.get(&user_id).copied() else {
            return false;
        };

        if channel != channel_id {
            return false;
        }

        if expires <= crate::db::now_millis() {
            grants.remove(&user_id);
            return false;
        }

        true
    }

    /// `consumeVoiceMoveGrant`
    pub fn consume_move_grant(&self, user_id: i64) {
        self.move_grants.lock().unwrap().remove(&user_id);
    }

    /// `findRuntimeByUserId`
    pub fn runtime_of_user(&self, user_id: i64) -> Option<Arc<VoiceRuntime>> {
        self.runtimes
            .lock()
            .unwrap()
            .values()
            .find(|runtime| runtime.has_user(user_id))
            .cloned()
    }
}
