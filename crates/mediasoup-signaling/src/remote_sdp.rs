//! Port of mediasoup-client 3.26 `handlers/sdp/RemoteSdp.js` and `RemoteMediaSection.js`:
//! the SDP that stands in for the mediasoup server on our side of the PeerConnection.
//! It is an answer for a sending transport and an offer for a receiving one.
//!
//! Only WebRTC transports are ported (no plain RTP, no SCTP data channels). In the
//! JavaScript the SDP object and the media sections share the same objects; here the
//! media sections own them and [`RemoteSdp::get_sdp`] assembles the SDP from them.

use crate::{Error, Result, js, sdp};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::{collections::HashMap, sync::LazyLock};

type Object = Map<String, Value>;

const DEPENDENCY_DESCRIPTOR_CODECS: [&str; 2] = ["av1", "h264"];
const DEPENDENCY_DESCRIPTOR_URI: &str =
    "https://aomediacodec.github.io/av1-rtp-spec/#dependency-descriptor-rtp-header-extension";

/// mediasoup-client writes its own version into the SDP origin; kept so the output is
/// byte for byte what the version this was ported from produces
pub const MEDIASOUP_CLIENT_VERSION: &str = "3.26.0";

static MIME_TYPE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(audio|video)/(.+)").unwrap());

/// codec options a producer can set, as in mediasoup-client's `ProducerCodecOptions`
#[derive(Debug, Clone, Default)]
pub struct CodecOptions {
    pub opus_stereo: Option<bool>,
    pub opus_fec: Option<bool>,
    pub opus_dtx: Option<bool>,
    pub opus_max_playback_rate: Option<u32>,
    pub opus_max_average_bitrate: Option<u32>,
    pub opus_ptime: Option<u32>,
    pub opus_nack: Option<bool>,
    pub video_google_start_bitrate: Option<u32>,
    pub video_google_max_bitrate: Option<u32>,
    pub video_google_min_bitrate: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    /// our offer, the server's answer (sending)
    Answer,
    /// the server's offer, our answer (receiving)
    Offer,
}

#[derive(Debug, Clone)]
struct MediaSection {
    side: Side,
    object: Object,
}

fn codec_name(codec: &Value) -> Result<String> {
    let mime_type = codec["mimeType"].as_str().unwrap_or_default();

    MIME_TYPE
        .captures(mime_type)
        .map(|captures| captures[2].to_owned())
        .ok_or_else(|| Error::Invalid("invalid codec.mimeType".into()))
}

fn bool_flag(value: bool) -> Value {
    json!(if value { 1 } else { 0 })
}

impl MediaSection {
    fn base(ice: &Value, candidates: &Value, dtls_role: Option<&Value>, side: Side) -> Self {
        let mut object = Object::new();

        object.insert("type".into(), json!(""));
        object.insert("port".into(), json!(0));
        object.insert("protocol".into(), json!(""));
        object.insert("payloads".into(), json!(""));
        object.insert("rtp".into(), json!([]));
        object.insert("fmtp".into(), json!([]));

        let mut section = Self { side, object };

        section.set_ice_parameters(ice);

        let mut list = Vec::new();

        for candidate in candidates.as_array().map(Vec::as_slice).unwrap_or(&[]) {
            let mut entry = Object::new();

            js::set_defined(&mut entry, "foundation", candidate.get("foundation"));
            // mediasoup mandates rtcp-mux, so the component is always RTP (1)
            entry.insert("component".into(), json!(1));
            // newer mediasoup sends `address`, older `ip`
            let address = match candidate.get("address") {
                None | Some(Value::Null) => candidate.get("ip"),
                found => found,
            };
            js::set_defined(&mut entry, "ip", address);
            js::set_defined(&mut entry, "port", candidate.get("port"));
            js::set_defined(&mut entry, "priority", candidate.get("priority"));
            js::set_defined(&mut entry, "transport", candidate.get("protocol"));
            js::set_defined(&mut entry, "type", candidate.get("type"));

            if js::truthy(candidate.get("tcpType")) {
                js::set_defined(&mut entry, "tcptype", candidate.get("tcpType"));
            }

            list.push(Value::Object(entry));
        }

        section
            .object
            .insert("candidates".into(), Value::Array(list));
        section
            .object
            .insert("endOfCandidates".into(), json!("end-of-candidates"));
        section
            .object
            .insert("iceOptions".into(), json!("renomination"));

        if let Some(role) = dtls_role {
            section.set_dtls_role(role.as_str());
        }

        section
    }

    fn mid(&self) -> String {
        sdp::js_string(self.object.get("mid"))
    }

    fn closed(&self) -> bool {
        js::strict_equal(self.object.get("port"), Some(&json!(0)))
    }

    fn set_ice_parameters(&mut self, ice: &Value) {
        js::set_defined(&mut self.object, "iceUfrag", ice.get("usernameFragment"));
        js::set_defined(&mut self.object, "icePwd", ice.get("password"));
    }

    fn set_dtls_role(&mut self, role: Option<&str>) {
        let setup = match (self.side, role) {
            // the remote offer is always actpass
            (Side::Offer, _) => Some("actpass"),
            (Side::Answer, Some("client")) => Some("active"),
            (Side::Answer, Some("server")) => Some("passive"),
            (Side::Answer, Some("auto")) => Some("actpass"),
            (Side::Answer, _) => None,
        };

        if let Some(setup) = setup {
            self.object.insert("setup".into(), json!(setup));
        }
    }

    fn pause(&mut self) {
        self.object.insert("direction".into(), json!("inactive"));
    }

    fn resume(&mut self) {
        let direction = match self.side {
            Side::Answer => "recvonly",
            Side::Offer => "sendonly",
        };

        self.object.insert("direction".into(), json!(direction));
    }

    fn close(&mut self) {
        self.pause();
        self.object.insert("port".into(), json!(0));

        for key in [
            "candidates",
            "endOfCandidates",
            "iceUfrag",
            "icePwd",
            "iceOptions",
            "rtcp",
            "rtcpFb",
            "ssrcs",
            "ssrcGroups",
            "simulcast",
            "simulcast_03",
            "rids",
            "extmapAllowMixed",
        ] {
            self.object.remove(key);
        }

        self.object.insert("rtp".into(), json!([]));
        self.object.insert("fmtp".into(), json!([]));
    }

    /// `RemoteAnswerMediaSection` for audio or video. `offer_rtp_parameters` is edited in
    /// place when codec options apply, exactly as the JavaScript edits the parameters it
    /// is given (they become the producer's parameters)
    fn answer(
        transport: &TransportParameters,
        offer_media_object: &Value,
        offer_rtp_parameters: &mut Value,
        answer_rtp_parameters: &Value,
        codec_options: Option<&CodecOptions>,
    ) -> Result<Self> {
        let mut section = Self::base(
            &transport.ice_parameters,
            &transport.ice_candidates,
            transport.dtls_parameters.get("role"),
            Side::Answer,
        );
        let object = &mut section.object;

        object.insert(
            "mid".into(),
            json!(sdp::js_string(offer_media_object.get("mid"))),
        );
        js::set_defined(object, "type", offer_media_object.get("type"));
        js::set_defined(object, "protocol", offer_media_object.get("protocol"));
        object.insert(
            "connection".into(),
            json!({ "ip": "127.0.0.1", "version": 4 }),
        );
        object.insert("port".into(), json!(7));

        let kind = offer_media_object.get("type").and_then(Value::as_str);

        if !matches!(kind, Some("audio" | "video")) {
            return Err(Error::Invalid(
                "only audio and video media sections are supported".into(),
            ));
        }

        object.insert("direction".into(), json!("recvonly"));

        let mut rtp = Vec::new();
        let mut rtcp_fb = Vec::new();
        let mut fmtp = Vec::new();
        let codecs = answer_rtp_parameters["codecs"]
            .as_array()
            .cloned()
            .unwrap_or_default();

        for codec in &codecs {
            let mut rtp_entry = Object::new();

            js::set_defined(&mut rtp_entry, "payload", codec.get("payloadType"));
            rtp_entry.insert("codec".into(), json!(codec_name(codec)?));
            js::set_defined(&mut rtp_entry, "rate", codec.get("clockRate"));

            if codec
                .get("channels")
                .and_then(Value::as_f64)
                .is_some_and(|c| c > 1.0)
            {
                js::set_defined(&mut rtp_entry, "encoding", codec.get("channels"));
            }

            rtp.push(Value::Object(rtp_entry));

            let mut parameters = codec
                .get("parameters")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let mut feedback = codec
                .get("rtcpFeedback")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();

            if let Some(options) = codec_options {
                let offer_codec = offer_rtp_parameters["codecs"]
                    .as_array_mut()
                    .and_then(|list| {
                        list.iter_mut().find(|c| {
                            js::strict_equal(c.get("payloadType"), codec.get("payloadType"))
                        })
                    });

                match codec["mimeType"]
                    .as_str()
                    .unwrap_or_default()
                    .to_lowercase()
                    .as_str()
                {
                    "audio/opus" | "audio/multiopus" => {
                        let mut offer_codec = offer_codec;
                        let mut set_offer = |key: &str, value: Value| {
                            if let Some(offer) = offer_codec.as_deref_mut() {
                                if !offer["parameters"].is_object() {
                                    offer["parameters"] = json!({});
                                }
                                offer["parameters"][key] = value;
                            }
                        };

                        if let Some(stereo) = options.opus_stereo {
                            set_offer("sprop-stereo", bool_flag(stereo));
                            parameters.insert("stereo".into(), bool_flag(stereo));
                        }
                        if let Some(fec) = options.opus_fec {
                            set_offer("useinbandfec", bool_flag(fec));
                            parameters.insert("useinbandfec".into(), bool_flag(fec));
                        }
                        if let Some(dtx) = options.opus_dtx {
                            set_offer("usedtx", bool_flag(dtx));
                            parameters.insert("usedtx".into(), bool_flag(dtx));
                        }
                        if let Some(rate) = options.opus_max_playback_rate {
                            parameters.insert("maxplaybackrate".into(), json!(rate));
                        }
                        if let Some(bitrate) = options.opus_max_average_bitrate {
                            parameters.insert("maxaveragebitrate".into(), json!(bitrate));
                        }
                        if let Some(ptime) = options.opus_ptime {
                            set_offer("ptime", json!(ptime));
                            parameters.insert("ptime".into(), json!(ptime));
                        }

                        // without opusNack, NACK for Opus is removed, since some handlers
                        // announce it artificially
                        if !options.opus_nack.unwrap_or(false) {
                            let keep = |fb: &Value| {
                                fb.get("type").and_then(Value::as_str) != Some("nack")
                                    || js::truthy(fb.get("parameter"))
                            };

                            if let Some(offer) = offer_codec
                                && let Some(list) =
                                    offer.get_mut("rtcpFeedback").and_then(Value::as_array_mut)
                            {
                                list.retain(keep);
                            }

                            feedback.retain(keep);
                        }
                    }
                    "video/vp8" | "video/vp9" | "video/h264" | "video/h265" | "video/av1" => {
                        if let Some(value) = options.video_google_start_bitrate {
                            parameters.insert("x-google-start-bitrate".into(), json!(value));
                        }
                        if let Some(value) = options.video_google_max_bitrate {
                            parameters.insert("x-google-max-bitrate".into(), json!(value));
                        }
                        if let Some(value) = options.video_google_min_bitrate {
                            parameters.insert("x-google-min-bitrate".into(), json!(value));
                        }
                    }
                    _ => {}
                }
            }

            let config = fmtp_config(&parameters);

            if !config.is_empty() {
                fmtp.push(json!({ "payload": codec.get("payloadType"), "config": config }));
            }

            for fb in feedback {
                let mut entry = Object::new();

                js::set_defined(&mut entry, "payload", codec.get("payloadType"));
                js::set_defined(&mut entry, "type", fb.get("type"));
                js::set_defined(&mut entry, "subtype", fb.get("parameter"));
                rtcp_fb.push(Value::Object(entry));
            }
        }

        object.insert("rtp".into(), Value::Array(rtp));
        object.insert("rtcpFb".into(), Value::Array(rtcp_fb));
        object.insert("fmtp".into(), Value::Array(fmtp));
        object.insert("payloads".into(), json!(payload_list(&codecs)));

        let offered: Vec<&Value> = offer_media_object
            .get("ext")
            .and_then(Value::as_array)
            .map(|list| list.iter().filter_map(|ext| ext.get("uri")).collect())
            .unwrap_or_default();
        let mut extensions = Vec::new();

        for ext in answer_rtp_parameters["headerExtensions"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            // an extension the offer does not have is left out
            if !offered.iter().any(|uri| Some(*uri) == ext.get("uri")) {
                continue;
            }

            let mut entry = Object::new();

            js::set_defined(&mut entry, "uri", ext.get("uri"));
            js::set_defined(&mut entry, "value", ext.get("id"));
            extensions.push(Value::Object(entry));
        }

        object.insert("ext".into(), Value::Array(extensions));

        if offer_media_object
            .get("extmapAllowMixed")
            .and_then(Value::as_str)
            == Some("extmap-allow-mixed")
        {
            object.insert("extmapAllowMixed".into(), json!("extmap-allow-mixed"));
        }

        let recv_rids = || -> Value {
            let rids: Vec<Value> = offer_media_object
                .get("rids")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[])
                .iter()
                .filter(|rid| rid.get("direction").and_then(Value::as_str) == Some("send"))
                .map(|rid| json!({ "id": rid.get("id"), "direction": "recv" }))
                .collect();

            Value::Array(rids)
        };

        if js::truthy(offer_media_object.get("simulcast")) {
            object.insert(
                "simulcast".into(),
                json!({ "dir1": "recv", "list1": offer_media_object["simulcast"].get("list1") }),
            );
            object.insert("rids".into(), recv_rids());
        } else if js::truthy(offer_media_object.get("simulcast_03")) {
            let value = sdp::js_string(offer_media_object["simulcast_03"].get("value"))
                .replace("send", "recv");

            object.insert("simulcast_03".into(), json!({ "value": value }));
            object.insert("rids".into(), recv_rids());
        }

        object.insert("rtcpMux".into(), json!("rtcp-mux"));
        object.insert("rtcpRsize".into(), json!("rtcp-rsize"));

        Ok(section)
    }

    /// `RemoteOfferMediaSection` for audio or video
    fn offer(
        transport: &TransportParameters,
        mid: &str,
        kind: &str,
        offer_rtp_parameters: &Value,
        stream_id: &str,
        track_id: &str,
    ) -> Result<Self> {
        let mut section = Self::base(
            &transport.ice_parameters,
            &transport.ice_candidates,
            transport.dtls_parameters.get("role"),
            Side::Offer,
        );
        let object = &mut section.object;

        object.insert("mid".into(), json!(mid));
        object.insert("type".into(), json!(kind));
        object.insert(
            "connection".into(),
            json!({ "ip": "127.0.0.1", "version": 4 }),
        );
        object.insert("protocol".into(), json!("UDP/TLS/RTP/SAVPF"));
        object.insert("port".into(), json!(7));
        // mediasoup can send both one and two byte header extensions at any time
        object.insert("extmapAllowMixed".into(), json!("extmap-allow-mixed"));

        if kind != "audio" && kind != "video" {
            return Err(Error::Invalid(
                "only audio and video media sections are supported".into(),
            ));
        }

        object.insert("direction".into(), json!("sendonly"));
        object.insert(
            "msid".into(),
            json!([{ "id": stream_id, "appdata": track_id }]),
        );

        let codecs = offer_rtp_parameters["codecs"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let mut rtp = Vec::new();
        let mut rtcp_fb = Vec::new();
        let mut fmtp = Vec::new();

        for codec in &codecs {
            let mut rtp_entry = Object::new();

            js::set_defined(&mut rtp_entry, "payload", codec.get("payloadType"));
            rtp_entry.insert("codec".into(), json!(codec_name(codec)?));
            js::set_defined(&mut rtp_entry, "rate", codec.get("clockRate"));

            if codec
                .get("channels")
                .and_then(Value::as_f64)
                .is_some_and(|c| c > 1.0)
            {
                js::set_defined(&mut rtp_entry, "encoding", codec.get("channels"));
            }

            rtp.push(Value::Object(rtp_entry));

            let parameters = codec
                .get("parameters")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let config = fmtp_config(&parameters);

            if !config.is_empty() {
                fmtp.push(json!({ "payload": codec.get("payloadType"), "config": config }));
            }

            for fb in codec
                .get("rtcpFeedback")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[])
            {
                let mut entry = Object::new();

                js::set_defined(&mut entry, "payload", codec.get("payloadType"));
                js::set_defined(&mut entry, "type", fb.get("type"));
                js::set_defined(&mut entry, "subtype", fb.get("parameter"));
                rtcp_fb.push(Value::Object(entry));
            }
        }

        object.insert("rtp".into(), Value::Array(rtp));
        object.insert("rtcpFb".into(), Value::Array(rtcp_fb));
        object.insert("fmtp".into(), Value::Array(fmtp));
        object.insert("payloads".into(), json!(payload_list(&codecs)));

        let extensions: Vec<Value> = offer_rtp_parameters["headerExtensions"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .map(|ext| json!({ "uri": ext.get("uri"), "value": ext.get("id") }))
            .collect();

        object.insert("ext".into(), Value::Array(extensions));
        object.insert("rtcpMux".into(), json!("rtcp-mux"));
        object.insert("rtcpRsize".into(), json!("rtcp-rsize"));

        let encoding = &offer_rtp_parameters["encodings"][0];
        let ssrc = encoding.get("ssrc");
        let rtx_ssrc = encoding.get("rtx").and_then(|rtx| rtx.get("ssrc"));
        let cname = offer_rtp_parameters["rtcp"].get("cname");
        let mut ssrcs = Vec::new();
        let mut groups = Vec::new();

        if js::truthy(ssrc) && js::truthy(cname) {
            ssrcs.push(json!({ "id": ssrc, "attribute": "cname", "value": cname }));
        }

        if js::truthy(rtx_ssrc) {
            if js::truthy(cname) {
                ssrcs.push(json!({ "id": rtx_ssrc, "attribute": "cname", "value": cname }));
            }

            if js::truthy(ssrc) {
                groups.push(json!({
                    "semantics": "FID",
                    "ssrcs": format!("{} {}", sdp::js_string(ssrc), sdp::js_string(rtx_ssrc)),
                }));
            }
        }

        object.insert("ssrcs".into(), Value::Array(ssrcs));
        object.insert("ssrcGroups".into(), Value::Array(groups));

        Ok(section)
    }
}

/// `${key}=${value}` joined with `;`, in insertion order
fn fmtp_config(parameters: &Object) -> String {
    parameters
        .iter()
        .map(|(key, value)| {
            let value = match value {
                // JavaScript would print `undefined` here; JSON cannot hold it
                Value::Null => "undefined".to_owned(),
                other => sdp::js_string(Some(other)),
            };

            format!("{key}={value}")
        })
        .collect::<Vec<_>>()
        .join(";")
}

fn payload_list(codecs: &[Value]) -> String {
    codecs
        .iter()
        .map(|codec| sdp::js_string(codec.get("payloadType")))
        .collect::<Vec<_>>()
        .join(" ")
}

/// what the server sends for a WebRTC transport
#[derive(Debug, Clone)]
pub struct TransportParameters {
    pub ice_parameters: Value,
    pub ice_candidates: Value,
    pub dtls_parameters: Value,
}

impl TransportParameters {
    /// from `createProducerTransport` / `createConsumerTransport`
    pub fn from_json(value: &Value) -> Self {
        Self {
            ice_parameters: value.get("iceParameters").cloned().unwrap_or(Value::Null),
            ice_candidates: value.get("iceCandidates").cloned().unwrap_or(json!([])),
            dtls_parameters: value.get("dtlsParameters").cloned().unwrap_or(json!({})),
        }
    }
}

/// where the next media section goes: a closed one is reused when there is one
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaSectionIndex {
    pub idx: usize,
    pub reuse_mid: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RemoteSdp {
    transport: TransportParameters,
    session: Object,
    sections: Vec<MediaSection>,
    mid_to_index: HashMap<String, usize>,
    first_mid: Option<String>,
}

impl RemoteSdp {
    pub fn new(transport: TransportParameters) -> Self {
        let mut session = Object::new();

        session.insert("version".into(), json!(0));
        session.insert(
            "origin".into(),
            json!({
                "address": "0.0.0.0",
                "ipVer": 4,
                "netType": "IN",
                "sessionId": "10000",
                "sessionVersion": 0,
                "username": format!("mediasoup-client-v{MEDIASOUP_CLIENT_VERSION}"),
            }),
        );
        session.insert("name".into(), json!("-"));
        session.insert("timing".into(), json!({ "start": 0, "stop": 0 }));
        session.insert("media".into(), json!([]));
        // RFC 8445 (ICE bis)
        session.insert("iceOptions".into(), json!("ice2"));

        if transport
            .ice_parameters
            .get("iceLite")
            .is_some_and(|lite| js::truthy(Some(lite)))
        {
            session.insert("icelite".into(), json!("ice-lite"));
        }

        // dtls parameters mean WebRTC with BUNDLE
        if let Some(fingerprint) = transport.dtls_parameters["fingerprints"]
            .as_array()
            .and_then(|list| list.last())
        {
            // no longer standard (removed in RFC 8830) but some clients still rely on it
            session.insert(
                "msidSemantic".into(),
                json!({ "semantic": "WMS", "token": "*" }),
            );
            session.insert(
                "fingerprint".into(),
                json!({ "type": fingerprint.get("algorithm"), "hash": fingerprint.get("value") }),
            );
            session.insert("groups".into(), json!([{ "type": "BUNDLE", "mids": "" }]));
        }

        Self {
            transport,
            session,
            sections: Vec::new(),
            mid_to_index: HashMap::new(),
            first_mid: None,
        }
    }

    pub fn update_dtls_role(&mut self, role: &str) {
        self.transport.dtls_parameters["role"] = json!(role);

        for section in &mut self.sections {
            section.set_dtls_role(Some(role));
        }
    }

    pub fn set_session_extmap_allow_mixed(&mut self) {
        self.session
            .insert("extmapAllowMixed".into(), json!("extmap-allow-mixed"));
    }

    pub fn get_next_media_section_idx(&self) -> MediaSectionIndex {
        match self.sections.iter().position(MediaSection::closed) {
            Some(idx) => MediaSectionIndex {
                idx,
                reuse_mid: Some(self.sections[idx].mid()),
            },
            None => MediaSectionIndex {
                idx: self.sections.len(),
                reuse_mid: None,
            },
        }
    }

    /// adds the answer section for something we send; `offer_rtp_parameters` gets the
    /// codec option edits, as in the JavaScript
    pub fn send(
        &mut self,
        offer_media_object: &Value,
        reuse_mid: Option<&str>,
        offer_rtp_parameters: &mut Value,
        answer_rtp_parameters: &Value,
        codec_options: Option<&CodecOptions>,
    ) -> Result<()> {
        let mut section = MediaSection::answer(
            &self.transport,
            offer_media_object,
            offer_rtp_parameters,
            answer_rtp_parameters,
            codec_options,
        )?;

        // the dependency descriptor extension only stays for codecs mediasoup supports it for
        let has_dd_codec = section.object["rtp"].as_array().is_some_and(|rtp| {
            rtp.iter().any(|entry| {
                let codec = sdp::js_string(entry.get("codec")).to_lowercase();

                DEPENDENCY_DESCRIPTOR_CODECS.contains(&codec.as_str())
            })
        });

        if !has_dd_codec
            && let Some(list) = section.object.get_mut("ext").and_then(Value::as_array_mut)
        {
            list.retain(|ext| {
                ext.get("uri").and_then(Value::as_str) != Some(DEPENDENCY_DESCRIPTOR_URI)
            });
        }

        if let Some(reuse_mid) = reuse_mid {
            self.replace_media_section(section, Some(reuse_mid))
        } else if !self.mid_to_index.contains_key(&section.mid()) {
            self.add_media_section(section);
            Ok(())
        } else {
            self.replace_media_section(section, None)
        }
    }

    /// adds the offer section for something we receive
    pub fn receive(
        &mut self,
        mid: &str,
        kind: &str,
        offer_rtp_parameters: &Value,
        stream_id: &str,
        track_id: &str,
    ) -> Result<()> {
        self.set_session_extmap_allow_mixed();

        let section = MediaSection::offer(
            &self.transport,
            mid,
            kind,
            offer_rtp_parameters,
            stream_id,
            track_id,
        )?;

        // a closed section is recycled only for the same media type; Firefox rejects an
        // m-line whose type changes
        let reusable = self
            .sections
            .iter()
            .find(|old| {
                old.closed() && old.object.get("type").and_then(Value::as_str) == Some(kind)
            })
            .map(MediaSection::mid);

        match reusable {
            Some(old_mid) => self.replace_media_section(section, Some(&old_mid)),
            None => {
                self.add_media_section(section);
                Ok(())
            }
        }
    }

    pub fn pause_media_section(&mut self, mid: &str) -> Result<()> {
        self.find_media_section(mid)?.pause();
        Ok(())
    }

    pub fn resume_media_section(&mut self, mid: &str) -> Result<()> {
        self.find_media_section(mid)?.resume();
        Ok(())
    }

    /// closing the first section would break the bundled transport, so that one is only
    /// disabled; returns whether the section was really closed
    pub fn close_media_section(&mut self, mid: &str) -> Result<bool> {
        if self.first_mid.as_deref() == Some(mid) {
            self.find_media_section(mid)?.pause();
            return Ok(false);
        }

        let section = self.find_media_section(mid)?;
        if !section.closed() {
            section.close();
            self.regenerate_bundle_mids();
        }

        Ok(true)
    }

    /// the SDP text; each call bumps the session version, as in the JavaScript
    pub fn get_sdp(&mut self) -> String {
        let origin = self.session.get_mut("origin").expect("origin");
        let version = origin["sessionVersion"].as_f64().unwrap_or(0.0) + 1.0;

        origin["sessionVersion"] = sdp::number_value(version);

        let mut session = self.session.clone();

        session.insert(
            "media".into(),
            Value::Array(
                self.sections
                    .iter()
                    .map(|s| Value::Object(s.object.clone()))
                    .collect(),
            ),
        );

        sdp::write(&Value::Object(session))
    }

    fn add_media_section(&mut self, section: MediaSection) {
        if self.first_mid.is_none() {
            self.first_mid = Some(section.mid());
        }

        self.mid_to_index.insert(section.mid(), self.sections.len());
        self.sections.push(section);
        self.regenerate_bundle_mids();
    }

    fn replace_media_section(
        &mut self,
        section: MediaSection,
        reuse_mid: Option<&str>,
    ) -> Result<()> {
        match reuse_mid {
            Some(reuse_mid) => {
                let idx = *self.mid_to_index.get(reuse_mid).ok_or_else(|| {
                    Error::Invalid(format!("no media section found for reuseMid '{reuse_mid}'"))
                })?;

                let old_mid = self.sections[idx].mid();

                self.mid_to_index.remove(&old_mid);
                self.mid_to_index.insert(section.mid(), idx);
                self.sections[idx] = section;
                self.regenerate_bundle_mids();
            }
            None => {
                let idx = *self.mid_to_index.get(&section.mid()).ok_or_else(|| {
                    Error::Invalid(format!(
                        "no media section found with mid '{}'",
                        section.mid()
                    ))
                })?;

                self.sections[idx] = section;
            }
        }

        Ok(())
    }

    fn find_media_section(&mut self, mid: &str) -> Result<&mut MediaSection> {
        let idx = *self
            .mid_to_index
            .get(mid)
            .ok_or_else(|| Error::Invalid(format!("no media section found with mid '{mid}'")))?;

        Ok(&mut self.sections[idx])
    }

    fn regenerate_bundle_mids(&mut self) {
        let mids = self
            .sections
            .iter()
            .filter(|section| !section.closed())
            .map(MediaSection::mid)
            .collect::<Vec<_>>()
            .join(" ");

        if let Some(group) = self.session.get_mut("groups").and_then(|g| g.get_mut(0)) {
            group["mids"] = json!(mids);
        }
    }
}
