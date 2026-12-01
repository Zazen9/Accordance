//! The steps of mediasoup-client 3.26 `Device.load()`, `Chrome111.send()` and
//! `Chrome111.receive()`, with the PeerConnection calls left to the caller. A voice engine
//! (native libwebrtc or the browser) runs the PeerConnection and feeds its SDP in here;
//! these functions say what to send to the server and which SDP to apply next.
//!
//! Sending one track:
//! 1. `pc.addTransceiver(track, sendonly)`, `offer = pc.createOffer()`
//! 2. [`SendHandler::prepare_send`] with the offer. If it returns DTLS parameters, call
//!    `connectProducerTransport` with them before going on (first send only)
//! 3. `pc.setLocalDescription(offer)`
//! 4. [`SendHandler::complete_send`] with `pc.localDescription` and the transceiver's mid,
//!    which gives the answer to apply with `pc.setRemoteDescription` and the RTP
//!    parameters for `produce`
//!
//! Receiving one consumer:
//! 1. [`RecvHandler::prepare_receive`] with what `consume` returned, giving an offer
//! 2. `pc.setRemoteDescription(offer)`, `answer = pc.createAnswer()`
//! 3. [`RecvHandler::complete_receive`] with the answer, giving the answer to apply with
//!    `pc.setLocalDescription` and, the first time, DTLS parameters for
//!    `connectConsumerTransport` (call it before applying the answer)

use crate::{
    Error, Result, js, ortc,
    remote_sdp::{CodecOptions, MediaSectionIndex, RemoteSdp, TransportParameters},
    sdp, sdp_utils,
};
use serde_json::Value;

/// `Chrome111.getLocalRtpCapabilities()`
pub fn get_local_rtp_capabilities(local_sdp_object: &Value) -> Result<Value> {
    let mut caps = sdp_utils::extract_rtp_capabilities(local_sdp_object);

    ortc::validate_and_normalize_rtp_capabilities(&mut caps)?;
    // libwebrtc supports NACK for Opus but does not announce it
    ortc::add_nack_support_for_opus(&mut caps);

    Ok(caps)
}

/// what `Device.load()` works out once per server
#[derive(Debug, Clone)]
pub struct Device {
    router_rtp_capabilities: Value,
    native_recv_rtp_capabilities: Value,
    native_send_rtp_capabilities: Value,
    recv_rtp_capabilities: Value,
    send_rtp_capabilities: Value,
}

impl Device {
    /// `recv_probe_sdp` and `send_probe_sdp` are offers from a throwaway PeerConnection with
    /// an audio and a video transceiver (the video one with an `L3T3` scalability mode),
    /// `recvonly` and `sendonly` respectively, as `Chrome111.getNativeRtpCapabilities` makes
    pub fn load(
        router_rtp_capabilities: &Value,
        recv_probe_sdp: &str,
        send_probe_sdp: &str,
    ) -> Result<Self> {
        let mut router = router_rtp_capabilities.clone();

        ortc::validate_and_normalize_rtp_capabilities(&mut router)?;

        let native_recv_raw = get_local_rtp_capabilities(&sdp::parse(recv_probe_sdp))?;
        let mut native_recv = native_recv_raw.clone();

        ortc::validate_and_normalize_rtp_capabilities(&mut native_recv)?;

        let native_send_raw = get_local_rtp_capabilities(&sdp::parse(send_probe_sdp))?;
        let mut native_send = native_send_raw.clone();

        ortc::validate_and_normalize_rtp_capabilities(&mut native_send)?;

        let recv_extended =
            ortc::get_extended_rtp_capabilities(&mut native_recv, &mut router, false);
        let mut recv_rtp_capabilities = ortc::get_recv_rtp_capabilities(&recv_extended);

        ortc::validate_and_normalize_rtp_capabilities(&mut recv_rtp_capabilities)?;

        let send_extended =
            ortc::get_extended_rtp_capabilities(&mut native_send, &mut router, false);
        let mut send_rtp_capabilities = ortc::get_send_rtp_capabilities(&send_extended);

        ortc::validate_and_normalize_rtp_capabilities(&mut send_rtp_capabilities)?;

        Ok(Self {
            router_rtp_capabilities: router,
            native_recv_rtp_capabilities: native_recv_raw,
            native_send_rtp_capabilities: native_send_raw,
            recv_rtp_capabilities,
            send_rtp_capabilities,
        })
    }

    /// what `consume` needs as `rtpCapabilities`
    pub fn recv_rtp_capabilities(&self) -> &Value {
        &self.recv_rtp_capabilities
    }

    pub fn send_rtp_capabilities(&self) -> &Value {
        &self.send_rtp_capabilities
    }

    /// the router's capabilities after normalisation
    pub fn router_rtp_capabilities(&self) -> &Value {
        &self.router_rtp_capabilities
    }

    /// the engine's capabilities as probed, before the second normalisation
    pub fn native_recv_rtp_capabilities(&self) -> &Value {
        &self.native_recv_rtp_capabilities
    }

    pub fn native_send_rtp_capabilities(&self) -> &Value {
        &self.native_send_rtp_capabilities
    }

    pub fn can_produce(&self, kind: &str) -> bool {
        ortc::can_send(kind, &self.send_rtp_capabilities)
    }

    /// mediasoup-client changes its router capabilities here too (H264 levels); kept
    /// unchanged here, which only matters once video is sent
    fn send_extended_rtp_capabilities(&self, native: &Value) -> Value {
        let mut native = native.clone();
        let mut router = self.router_rtp_capabilities.clone();

        ortc::get_extended_rtp_capabilities(&mut native, &mut router, false)
    }
}

/// a server side DTLS role other than `auto` forces the opposite one on our side
fn forced_local_dtls_role(transport: &TransportParameters) -> Option<&'static str> {
    match transport
        .dtls_parameters
        .get("role")
        .and_then(Value::as_str)
    {
        Some("server") => Some("client"),
        Some("client") => Some("server"),
        _ => None,
    }
}

fn local_dtls_parameters(local_sdp_object: &Value, role: &str) -> Result<Value> {
    let mut dtls = sdp_utils::extract_dtls_parameters(local_sdp_object)?;

    dtls["role"] = role.into();

    Ok(dtls)
}

fn opposite(role: &str) -> &'static str {
    if role == "client" { "server" } else { "client" }
}

/// a send in progress, between [`SendHandler::prepare_send`] and
/// [`SendHandler::complete_send`]
#[derive(Debug, Clone)]
pub struct PreparedSend {
    /// `Some` the first time: call `connectProducerTransport` with it before continuing
    pub dtls_parameters: Option<Value>,
    pub extended_rtp_capabilities: Value,
    sending_rtp_parameters: Value,
    sending_remote_rtp_parameters: Value,
    media_section: MediaSectionIndex,
}

#[derive(Debug, Clone)]
pub struct CompletedSend {
    /// apply with `pc.setRemoteDescription({ type: 'answer' })`
    pub answer_sdp: String,
    /// send with `produce`
    pub rtp_parameters: Value,
    pub local_id: String,
}

/// one sending transport (`Chrome111` with direction `send`)
#[derive(Debug, Clone)]
pub struct SendHandler {
    remote_sdp: RemoteSdp,
    forced_local_dtls_role: Option<&'static str>,
    transport_ready: bool,
}

impl SendHandler {
    pub fn new(transport: TransportParameters) -> Self {
        Self {
            forced_local_dtls_role: forced_local_dtls_role(&transport),
            remote_sdp: RemoteSdp::new(transport),
            transport_ready: false,
        }
    }

    /// steps of `send()` up to `pc.setLocalDescription(offer)`; `offer_sdp` is
    /// `pc.createOffer()` after adding a `sendonly` transceiver for the track
    pub fn prepare_send(
        &mut self,
        device: &Device,
        kind: &str,
        offer_sdp: &str,
    ) -> Result<PreparedSend> {
        self.prepare_send_with_codec(device, kind, offer_sdp, None)
    }

    /// [`Self::prepare_send`] with the codec to send, one of
    /// [`Device::send_rtp_capabilities`]' codecs, as `produce({ codec })` chooses it
    /// (`reduceCodecs` keeps that codec and its RTX); `None` takes the first, as without
    pub fn prepare_send_with_codec(
        &mut self,
        device: &Device,
        kind: &str,
        offer_sdp: &str,
        codec: Option<&Value>,
    ) -> Result<PreparedSend> {
        let media_section = self.remote_sdp.get_next_media_section_idx();
        let local_sdp_object = sdp::parse(offer_sdp);

        if js::truthy(local_sdp_object.get("extmapAllowMixed")) {
            self.remote_sdp.set_session_extmap_allow_mixed();
        }

        let native = get_local_rtp_capabilities(&local_sdp_object)?;
        let extended = device.send_extended_rtp_capabilities(&native);
        let mut sending = ortc::get_sending_rtp_parameters(kind, &extended);
        let codecs = ortc::reduce_codecs(
            sending["codecs"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or(&[]),
            codec,
        )?;

        sending["codecs"] = Value::Array(codecs);

        let mut sending_remote = ortc::get_sending_remote_rtp_parameters(kind, &extended);
        let codecs = ortc::reduce_codecs(
            sending_remote["codecs"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or(&[]),
            codec,
        )?;

        sending_remote["codecs"] = Value::Array(codecs);

        let mut dtls_parameters = None;

        if !self.transport_ready {
            let role = self.forced_local_dtls_role.unwrap_or("client");

            dtls_parameters = Some(local_dtls_parameters(&local_sdp_object, role)?);
            self.remote_sdp.update_dtls_role(opposite(role));
            // the caller connects the transport before going on, as `setupTransport()` waits
            self.transport_ready = true;
        }

        Ok(PreparedSend {
            dtls_parameters,
            extended_rtp_capabilities: extended,
            sending_rtp_parameters: sending,
            sending_remote_rtp_parameters: sending_remote,
            media_section,
        })
    }

    /// steps of `send()` after `pc.setLocalDescription(offer)`, plus the normalisation
    /// `Transport.produce()` applies; `local_sdp` is `pc.localDescription.sdp` and `mid` the
    /// transceiver's mid. `stream_id` and `track_id` make the `msid`
    pub fn complete_send(
        &mut self,
        prepared: PreparedSend,
        local_sdp: &str,
        mid: &str,
        stream_id: &str,
        track_id: &str,
        codec_options: Option<&CodecOptions>,
    ) -> Result<CompletedSend> {
        let PreparedSend {
            mut sending_rtp_parameters,
            sending_remote_rtp_parameters,
            media_section,
            ..
        } = prepared;

        sending_rtp_parameters["mid"] = mid.into();

        let local_sdp_object = sdp::parse(local_sdp);
        let offer_media_object = local_sdp_object["media"]
            .get(media_section.idx)
            .cloned()
            .ok_or_else(|| {
                Error::Sdp(format!(
                    "no m= section {} in the local SDP",
                    media_section.idx
                ))
            })?;

        sending_rtp_parameters["rtcp"]["cname"] = sdp_utils::get_cname(&offer_media_object).into();
        sending_rtp_parameters["msid"] = format!("{stream_id} {track_id}").into();

        let codecs = sending_rtp_parameters["codecs"]
            .as_array()
            .cloned()
            .unwrap_or_default();

        sending_rtp_parameters["encodings"] =
            Value::Array(sdp_utils::get_rtp_encodings(&offer_media_object, &codecs)?);

        self.remote_sdp.send(
            &offer_media_object,
            media_section.reuse_mid.as_deref(),
            &mut sending_rtp_parameters,
            &sending_remote_rtp_parameters,
            codec_options,
        )?;

        let answer_sdp = self.remote_sdp.get_sdp();

        ortc::validate_and_normalize_rtp_parameters(&mut sending_rtp_parameters)?;

        Ok(CompletedSend {
            answer_sdp,
            rtp_parameters: sending_rtp_parameters,
            local_id: mid.to_owned(),
        })
    }

    /// `stopSending(localId)` after the track is removed from its sender: closes the
    /// media section and returns whether it closed (stop the transceiver then) and the
    /// answer to apply after `pc.createOffer()` and `pc.setLocalDescription(offer)`
    pub fn stop_send(&mut self, local_id: &str) -> Result<(bool, String)> {
        let closed = self.remote_sdp.close_media_section(local_id)?;

        Ok((closed, self.remote_sdp.get_sdp()))
    }
}

/// a receive in progress, between [`RecvHandler::prepare_receive`] and
/// [`RecvHandler::complete_receive`]
#[derive(Debug, Clone)]
pub struct PreparedReceive {
    /// apply with `pc.setRemoteDescription({ type: 'offer' })`
    pub offer_sdp: String,
    /// the transceiver mid to look up after applying the answer
    pub local_id: String,
    rtp_parameters: Value,
}

impl PreparedReceive {
    /// the consumer's RTP parameters after normalisation
    pub fn rtp_parameters(&self) -> &Value {
        &self.rtp_parameters
    }
}

#[derive(Debug, Clone)]
pub struct CompletedReceive {
    /// apply with `pc.setLocalDescription({ type: 'answer' })`
    pub answer_sdp: String,
    /// `Some` the first time: call `connectConsumerTransport` with it before applying the
    /// answer
    pub dtls_parameters: Option<Value>,
}

/// one receiving transport (`Chrome111` with direction `recv`)
#[derive(Debug, Clone)]
pub struct RecvHandler {
    remote_sdp: RemoteSdp,
    forced_local_dtls_role: Option<&'static str>,
    transport_ready: bool,
    receivers: usize,
}

impl RecvHandler {
    pub fn new(transport: TransportParameters) -> Self {
        Self {
            forced_local_dtls_role: forced_local_dtls_role(&transport),
            remote_sdp: RemoteSdp::new(transport),
            transport_ready: false,
            receivers: 0,
        }
    }

    /// `consumer_id` and `rtp_parameters` come from `consume` (`consumerId`,
    /// `consumerRtpParameters`); fails if this device cannot receive them
    pub fn prepare_receive(
        &mut self,
        device: &Device,
        kind: &str,
        consumer_id: &str,
        rtp_parameters: &Value,
    ) -> Result<PreparedReceive> {
        // Transport.consume(): normalises a copy through canReceive()
        let mut rtp_parameters = rtp_parameters.clone();

        if !ortc::can_receive(&mut rtp_parameters, device.recv_rtp_capabilities())? {
            return Err(Error::Unsupported("cannot consume this Producer".into()));
        }

        let local_id = match rtp_parameters.get("mid") {
            None | Some(Value::Null) => self.receivers.to_string(),
            Some(mid) => sdp::js_string(Some(mid)),
        };

        let (msid_stream_id, _) = ortc::get_msid_stream_id_and_track_id(rtp_parameters.get("msid"));
        let stream_id = msid_stream_id
            .or_else(|| {
                rtp_parameters["rtcp"]
                    .get("cname")
                    .filter(|cname| !cname.is_null())
                    .map(|cname| sdp::js_string(Some(cname)))
            })
            .unwrap_or_else(|| "-".into());

        self.remote_sdp
            .receive(&local_id, kind, &rtp_parameters, &stream_id, consumer_id)?;

        Ok(PreparedReceive {
            offer_sdp: self.remote_sdp.get_sdp(),
            local_id,
            rtp_parameters,
        })
    }

    /// `answer_sdp` is `pc.createAnswer()` after applying the prepared offer
    pub fn complete_receive(
        &mut self,
        prepared: PreparedReceive,
        answer_sdp: &str,
    ) -> Result<CompletedReceive> {
        let mut local_sdp_object = sdp::parse(answer_sdp);

        let media = local_sdp_object["media"]
            .as_array_mut()
            .and_then(|list| {
                list.iter_mut()
                    .find(|m| sdp::js_string(m.get("mid")) == prepared.local_id)
            })
            .ok_or_else(|| {
                Error::Sdp(format!(
                    "no m= section with mid {} in the answer",
                    prepared.local_id
                ))
            })?;

        sdp_utils::apply_codec_parameters(&prepared.rtp_parameters, media);

        let answer_sdp = sdp::write(&local_sdp_object);
        let mut dtls_parameters = None;

        if !self.transport_ready {
            let role = self.forced_local_dtls_role.unwrap_or("client");

            dtls_parameters = Some(local_dtls_parameters(&local_sdp_object, role)?);
            self.remote_sdp.update_dtls_role(opposite(role));
            self.transport_ready = true;
        }

        self.receivers += 1;

        Ok(CompletedReceive {
            answer_sdp,
            dtls_parameters,
        })
    }

    /// stops one consumer: returns the offer to apply, then answer it with the engine
    pub fn stop_receiving(&mut self, local_id: &str) -> Result<String> {
        self.remote_sdp.close_media_section(local_id)?;

        Ok(self.remote_sdp.get_sdp())
    }
}
