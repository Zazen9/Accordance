//! The desktop engine: libwebrtc PeerConnections driven by `mediasoup-signaling`.
//!
//! One PeerConnection sends (the microphone producer) and one receives (a consumer per
//! remote speaker), as mediasoup-client does with its send and receive transports.
//! One recovery task owns receive negotiation, independent of playback controls.

use crate::{
    AudioDevice, AudioDevices, AudioInput, AudioOutput, Error, RemoteVideo, Result, SentVideo,
    VideoEncoder, VideoFrame, VideoInput, VideoSendOptions, VoiceOptions, mic_codec_options,
    send_codec,
};
use crate::{
    recovery::{ReceiveSdp, Receiver, Recovery},
    server_reply,
    share_shutdown::{Removal, Shutdown},
};
use accordance_api::{
    Session,
    types::{
        Consumed, JoinVoiceState, JoinedVoice, StreamKind, TransportOptions, VoiceStateUpdate,
    },
};
use futures::StreamExt;
use libwebrtc::{
    MediaType,
    audio_frame::AudioFrame,
    audio_source::{AudioSourceOptions, native::NativeAudioSource},
    audio_stream::native::NativeAudioStream,
    audio_track::RtcAudioTrack,
    media_stream_track::MediaStreamTrack,
    native::yuv_helper,
    peer_connection::{
        AnswerOptions, BitrateSettings, OfferOptions, PeerConnection, PeerConnectionState,
    },
    peer_connection_factory::{
        PeerConnectionFactory, RtcConfiguration, native::PeerConnectionFactoryExt,
    },
    rtp_parameters::RtpEncodingParameters,
    rtp_sender::VideoEncoderBackend,
    rtp_transceiver::{RtpTransceiver, RtpTransceiverDirection, RtpTransceiverInit},
    session_description::{SdpType, SessionDescription},
    stats::RtcStats,
    video_frame::{I420Buffer, VideoBuffer, VideoFrame as LibVideoFrame, VideoRotation},
    video_source::{VideoResolution, native::NativeVideoSource},
    video_stream::native::NativeVideoStream,
    video_track::RtcVideoTrack,
};
use mediasoup_signaling::{Device, RecvHandler, SendHandler, TransportParameters};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    f32::consts::TAU,
    net::IpAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::task::JoinHandle;

const SAMPLE_RATE: u32 = 48_000;
const FRAME_MS: u32 = 10;
const SAMPLES_PER_FRAME: u32 = SAMPLE_RATE / 1000 * FRAME_MS;
/// where congestion control starts for a sent video stream, and its floor
const START_VIDEO_BITRATE_BPS: u64 = 2_000_000;
const MIN_VIDEO_BITRATE_BPS: u64 = 300_000;
/// how often the level of what is sent is read
const MIC_LEVEL_INTERVAL: Duration = Duration::from_millis(100);

/// The voice isolation model, about 3 % of a core while in use.
const ISOLATION_MODEL: &[u8] =
    include_bytes!("../../rustyedge-ultra/weights/quality48.safetensors");

/// Voice isolation for one channel. Its output is 30 ms late, against 20 ms for
/// RNNoise and the speech gate's lookahead.
struct Isolation {
    stream: rustyedge_ultra::Stream,
    /// blocks of input until the output no longer holds audio from before a pause in use
    settling: u8,
}

impl Isolation {
    const SETTLE_BLOCKS: u8 = 20;

    fn new() -> Option<Self> {
        match rustyedge_ultra::Denoiser::new(ISOLATION_MODEL) {
            Ok(denoiser) => Some(Self {
                stream: rustyedge_ultra::Stream::new(denoiser, SAMPLES_PER_FRAME as usize),
                settling: Self::SETTLE_BLOCKS,
            }),
            Err(error) => {
                tracing::error!("voice isolation is unavailable, using RNNoise: {error}");
                None
            }
        }
    }

    /// Isolates the voice in `samples` (16-bit PCM scale) in place. False while settling,
    /// when the output must not be used.
    fn process(&mut self, samples: &mut [f32]) -> bool {
        for sample in &mut *samples {
            *sample /= 32_768.0;
        }
        self.stream.process(samples);
        for sample in samples {
            *sample *= 32_768.0;
        }
        self.settling = self.settling.saturating_sub(1);
        self.settling == 0
    }
}

/// Process 10 ms capture blocks. Per-channel state and buffers are created
/// before handing the callback to WebRTC. `isolate` picks the noise cancellation
/// engine and may change at any time: our voice isolation model, or RNNoise. RNNoise
/// stays warm for fallback while Silero analyzes the same input.
pub(crate) fn capture_processor(
    settings: crate::MicrophoneDynamics,
    speech_gate: bool,
    isolate: Arc<AtomicBool>,
) -> impl FnMut(usize, u32, bool, bool, &mut [f32]) + Send + 'static {
    capture_with_detector(
        settings,
        speech_gate,
        isolate,
        None::<fn(&[f32]) -> Option<f32>>,
    )
}

// Offline comparisons can override the live detector with a recorded score stream.
fn capture_with_detector(
    settings: crate::MicrophoneDynamics,
    speech_gate: bool,
    isolate: Arc<AtomicBool>,
    mut external: Option<impl FnMut(&[f32]) -> Option<f32> + Send + 'static>,
) -> impl FnMut(usize, u32, bool, bool, &mut [f32]) + Send + 'static {
    use nnnoiseless::DenoiseState;

    let mut states = [DenoiseState::new(), DenoiseState::new()];
    let mut gates = std::array::from_fn::<_, 2, _>(|_| {
        if speech_gate && external.is_none() {
            speech_gate::SpeechGate::default()
        } else {
            speech_gate::SpeechGate::rnnoise()
        }
    });
    let mut isolation = [Isolation::new(), Isolation::new()];
    let mut input = [0.0f32; DenoiseState::FRAME_SIZE];
    let mut dynamics = [
        crate::capture_dynamics::Processor::new(settings),
        crate::capture_dynamics::Processor::new(settings),
    ];
    move |channel, rate, use_denoise, post_gate, samples| {
        let Some(dynamics) = dynamics.get_mut(channel) else {
            return;
        };
        if post_gate {
            dynamics.process(rate, samples);
            return;
        }
        if (use_denoise || speech_gate) && rate == 48_000 && samples.len() == input.len() {
            input.copy_from_slice(samples);
            let fallback = states[channel].process_frame(samples, &input);
            if speech_gate {
                let score = external
                    .as_mut()
                    .and_then(|detect| detect(&input))
                    .filter(|p| (0.0..=1.0).contains(p))
                    .unwrap_or(fallback);
                gates[channel].prepare(&input, samples, use_denoise, score);
            }
            if let Some(isolation) = &mut isolation[channel] {
                if use_denoise && isolate.load(Ordering::Relaxed) {
                    if isolation.process(&mut input) {
                        samples.copy_from_slice(&input);
                    }
                } else {
                    isolation.settling = Isolation::SETTLE_BLOCKS;
                }
            }
            if speech_gate {
                gates[channel].apply(samples);
            }
        }
    }
}

/// The Rust half of the desktop capture chain on 10 ms, 48 kHz mono blocks in the
/// 16-bit PCM scale: noise cancellation, the speech-aware gate, then dynamics. WebRTC's echo
/// canceller, gain control and level gate are not included. For offline listening
/// checks (`examples/mic_chain.rs`) only.
#[doc(hidden)]
pub fn offline_capture_chain(
    dynamics: crate::MicrophoneDynamics,
    speech_gate: bool,
    denoise: bool,
    isolate: bool,
) -> impl FnMut(&mut [f32]) {
    let process = capture_processor(dynamics, speech_gate, Arc::new(AtomicBool::new(isolate)));
    offline_mono(process, denoise)
}

/// Offline comparisons only. Supply one speech probability per 10 ms input
/// block. Missing and out-of-range scores use RNNoise for that block.
#[doc(hidden)]
pub fn offline_capture_with_detector(
    dynamics: crate::MicrophoneDynamics,
    speech_gate: bool,
    denoise: bool,
    isolate: bool,
    detect: impl FnMut(&[f32]) -> Option<f32> + Send + 'static,
) -> impl FnMut(&mut [f32]) {
    let isolate = Arc::new(AtomicBool::new(isolate));
    let process = capture_with_detector(dynamics, speech_gate, isolate, Some(detect));
    offline_mono(process, denoise)
}

fn offline_mono(
    mut process: impl FnMut(usize, u32, bool, bool, &mut [f32]),
    denoise: bool,
) -> impl FnMut(&mut [f32]) {
    move |samples| {
        process(0, 48_000, denoise, false, samples);
        process(0, 48_000, denoise, true, samples);
    }
}

/// the microphones and speakers WebRTC's audio device module sees, from a factory of its
/// own (as the capability probes are), on a blocking thread since opening the module talks
/// to the sound server. An id is the device's GUID, or its name where Linux has only
/// index placeholders, so a saved choice survives devices being added or removed
pub async fn audio_devices() -> Result<AudioDevices> {
    tokio::task::spawn_blocking(|| {
        let factory = PeerConnectionFactory::default();

        if !factory.acquire_platform_adm() {
            return Err(Error::WebRtc("no audio device module".into()));
        }

        let id = |guid: String, name: &str| {
            if guid.is_empty() || guid.starts_with("index:") {
                name.to_owned()
            } else {
                guid
            }
        };
        let inputs = (0..factory.recording_devices().max(0) as u16)
            .filter_map(|index| {
                let (name, guid) = factory.recording_device_info(index);
                (!name.is_empty()).then(|| AudioDevice {
                    id: id(guid, &name),
                    name,
                })
            })
            .collect();
        let outputs = (0..factory.playout_devices().max(0) as u16)
            .map(|index| {
                let name = factory.playout_device_name(index);

                AudioDevice {
                    id: id(factory.playout_device_guid(index), &name),
                    name,
                }
            })
            .collect();

        factory.release_platform_adm();

        Ok(AudioDevices { inputs, outputs })
    })
    .await
    .map_err(webrtc)?
}

fn webrtc(error: impl std::fmt::Display) -> Error {
    Error::WebRtc(error.to_string())
}

fn new_peer_connection(factory: &PeerConnectionFactory) -> Result<PeerConnection> {
    factory
        .create_peer_connection(RtcConfiguration::default())
        .map_err(webrtc)
}

async fn transport_parameters(options: &TransportOptions) -> TransportParameters {
    let mut candidates = Vec::new();
    let mut resolved = HashMap::new();
    for candidate in options.ice_candidates.as_array().into_iter().flatten() {
        let address = candidate["address"]
            .as_str()
            .or_else(|| candidate["ip"].as_str());
        let Some(host) = address.filter(|address| address.parse::<IpAddr>().is_err()) else {
            candidates.push(candidate.clone());
            continue;
        };

        // libwebrtc can fail ICE with a hostname embedded in the SDP. Resolve it
        // on the client so split DNS and changes to the public address still work.
        if !resolved.contains_key(host) {
            let addresses =
                tokio::time::timeout(Duration::from_secs(2), tokio::net::lookup_host((host, 0)))
                    .await;
            let mut ips = Vec::new();
            if let Ok(Ok(addresses)) = addresses {
                for address in addresses {
                    if !ips.contains(&address.ip()) {
                        ips.push(address.ip());
                    }
                }
            }
            resolved.insert(host, ips);
        }

        let ips = &resolved[host];
        if ips.is_empty() {
            // Allow libwebrtc to try names the OS resolver does not support.
            candidates.push(candidate.clone());
        }
        for ip in ips {
            let mut candidate = candidate.clone();
            let ip = serde_json::Value::String(ip.to_string());
            candidate["ip"] = ip.clone();
            candidate["address"] = ip;
            candidates.push(candidate);
        }
    }

    TransportParameters {
        ice_parameters: options.ice_parameters.clone(),
        ice_candidates: serde_json::Value::Array(candidates),
        dtls_parameters: options.dtls_parameters.clone(),
    }
}

/// an offer from a throwaway PeerConnection with an audio and a video transceiver, which is
/// how mediasoup-client learns what the engine supports (`Chrome111`)
async fn probe(
    factory: &PeerConnectionFactory,
    direction: RtpTransceiverDirection,
) -> Result<String> {
    let pc = factory
        .create_peer_connection(RtcConfiguration::default())
        .map_err(webrtc)?;

    pc.add_transceiver_for_media(
        MediaType::Audio,
        RtpTransceiverInit {
            direction,
            stream_ids: Vec::new(),
            send_encodings: Vec::new(),
        },
    )
    .map_err(webrtc)?;
    // a scalability mode, as mediasoup-client sets, brings in the Dependency Descriptor
    // header extension
    pc.add_transceiver_for_media(
        MediaType::Video,
        RtpTransceiverInit {
            direction,
            stream_ids: Vec::new(),
            send_encodings: vec![RtpEncodingParameters {
                scalability_mode: Some("L3T3".into()),
                ..RtpEncodingParameters::default()
            }],
        },
    )
    .map_err(webrtc)?;

    let offer = pc
        .create_offer(OfferOptions::default())
        .await
        .map_err(webrtc);

    pc.close();

    Ok(offer?.to_string())
}

/// the receive and send probe offers, made once per process.
///
/// They run in a factory of their own that is dropped afterwards: in libwebrtc 0.4.2,
/// closing a PeerConnection whose audio transceiver was never negotiated stops every later
/// receiver in the same factory from decoding (packets arrive, nothing is decoded). See
/// `examples/loopback.rs`, which reproduces it without mediasoup. A separate factory keeps
/// the main one clean, and the probes describe the same build either way.
async fn probes() -> Result<&'static (String, String)> {
    static PROBES: tokio::sync::OnceCell<(String, String)> = tokio::sync::OnceCell::const_new();

    PROBES
        .get_or_try_init(|| async {
            let prober = PeerConnectionFactory::default();
            let recv = probe(&prober, RtpTransceiverDirection::RecvOnly).await?;
            let send = probe(&prober, RtpTransceiverDirection::SendOnly).await?;

            Ok((recv, send))
        })
        .await
}

fn parse(sdp: &str, kind: SdpType) -> Result<SessionDescription> {
    SessionDescription::parse(sdp, kind).map_err(|error| Error::WebRtc(format!("{error:?}")))
}

fn rms(samples: &[i16]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }

    let sum: f64 = samples.iter().map(|&s| f64::from(s) * f64::from(s)).sum();

    ((sum / samples.len() as f64).sqrt() / f64::from(i16::MAX)) as f32
}

struct Consumer {
    local_id: String,
    meter: JoinHandle<()>,
    /// an audio stream's track, disabled while deafened (or its share is muted) so libwebrtc stops playing it
    audio: Option<RtcAudioTrack>,
}

impl Drop for Consumer {
    fn drop(&mut self) {
        self.meter.abort();
    }
}

/// a remote user's stream of one kind
type StreamKey = (i64, StreamKind);

struct Receiving {
    pc: PeerConnection,
    consumers: HashMap<StreamKey, Consumer>,
}

/// what is known about a remote video stream from its decoded frames
#[derive(Default)]
struct VideoMeter {
    // Identifies this consumer across a stop and restart by the same presenter.
    generation: Arc<()>,
    width: u32,
    height: u32,
    frames: u64,
    /// when the frames of the last second arrived
    recent: VecDeque<Instant>,
    /// the latest frame, replaced by each new one (a viewer only ever wants the newest)
    latest: Option<Arc<VideoFrame>>,
    /// frames in a format this build cannot copy out (neither I420 nor NV12)
    unsupported: u64,
}

/// the frame as packed I420, or `None` for buffer types other than I420 and NV12
fn pack_i420(buffer: &dyn VideoBuffer, sequence: u64, received_at: Instant) -> Option<VideoFrame> {
    let (width, height) = (buffer.width(), buffer.height());
    let (chroma_width, chroma_height) = (width.div_ceil(2), height.div_ceil(2));
    let mut data = vec![0u8; (width * height + 2 * chroma_width * chroma_height) as usize];
    let (y, uv) = data.split_at_mut((width * height) as usize);
    let (u, v) = uv.split_at_mut((chroma_width * chroma_height) as usize);

    if let Some(i420) = buffer.as_i420() {
        let (src_y, src_u, src_v) = i420.data();
        let (stride_y, stride_u, stride_v) = i420.strides();

        copy_plane(src_y, stride_y, y, width, height);
        copy_plane(src_u, stride_u, u, chroma_width, chroma_height);
        copy_plane(src_v, stride_v, v, chroma_width, chroma_height);
    } else {
        let nv12 = buffer.as_nv12()?;
        let (src_y, src_uv) = nv12.data();
        let (stride_y, stride_uv) = nv12.strides();

        yuv_helper::nv12_to_i420(
            src_y,
            stride_y,
            src_uv,
            stride_uv,
            y,
            width,
            u,
            chroma_width,
            v,
            chroma_width,
            width as i32,
            height as i32,
        );
    }

    Some(VideoFrame {
        width,
        height,
        sequence,
        received_at,
        data,
    })
}

/// copies `height` rows of `width` bytes from a plane with `stride` bytes per row
fn copy_plane(src: &[u8], stride: u32, dst: &mut [u8], width: u32, height: u32) {
    let (stride, width) = (stride as usize, width as usize);

    for (row, out) in dst
        .chunks_exact_mut(width)
        .take(height as usize)
        .enumerate()
    {
        out.copy_from_slice(&src[row * stride..row * stride + width]);
    }
}

/// the mediasoup kind of a stream kind
fn media_kind(kind: StreamKind) -> &'static str {
    match kind {
        StreamKind::Audio | StreamKind::ScreenAudio | StreamKind::ExternalAudio => "audio",
        _ => "video",
    }
}

/// the sending transport, kept for the session so more producers can join it
struct Sending {
    handler: SendHandler,
    transport_id: String,
    /// the video and share audio tracks being sent, kept alive with their source tasks
    video: Vec<SentTrack>,
}

/// a video track being sent and what feeds it
struct SentTrack {
    removal: Removal,
    kind: StreamKind,
    track: MediaStreamTrack,
    transceiver: RtpTransceiver,
    /// the transceiver's mid, the send handler's local id
    mid: String,
    task: JoinHandle<()>,
    /// tells a source thread (the hardware encoder's) to finish
    stop: Arc<AtomicBool>,
    /// frames are flowing: a screen was picked and its share has not ended
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    live: Arc<AtomicBool>,
    capture_report: Option<Arc<Mutex<Option<String>>>>,
}

impl SentTrack {
    fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.task.abort();
    }
}

struct Inner {
    session: Session,
    device: Device,
    send_pc: PeerConnection,
    send_track: RtcAudioTrack,
    sending: tokio::sync::Mutex<Sending>,
    receiving: tokio::sync::Mutex<Receiving>,
    /// the latest audio level (RMS, 0 to 1) heard from each remote user
    levels: Arc<Mutex<HashMap<i64, f32>>>,
    /// the remote video streams being decoded
    video: Arc<Mutex<HashMap<StreamKey, VideoMeter>>>,
    /// why sent video streams stopped, for [`Voice::video_errors`]
    video_errors: Arc<Mutex<Vec<String>>>,
    /// the latest level of what is sent, before muting
    mic_level: Mutex<f32>,
    /// the noise gate's threshold power; 0 when it is off
    gate_power: Mutex<f32>,
    /// noise cancellation uses the voice isolation model, read by the capture callback
    isolate: Arc<AtomicBool>,
    /// what a screen share's sound has to ask for, see [`screen_audio_options`]
    #[cfg(target_os = "linux")]
    microphone: crate::MicrophoneSettings,
    /// deafened: received audio is not played
    sound_muted: AtomicBool,
    soundboard: Arc<crate::playout::SoundboardOutput>,
    /// whose screen share audio is not played
    muted_shares: Mutex<HashSet<i64>>,
    /// members' voice gains, 1 unchanged; absent is 1
    member_volumes: Mutex<HashMap<i64, f32>>,
    /// the speaking Commander, whose voice every other one ducks under
    ducked_for: Mutex<Option<i64>>,
    /// the only screen share heard; `None` hears them all
    watched_share: Mutex<Option<i64>>,
    /// last, so the PeerConnections and tracks above are dropped before it
    factory: Arc<PeerConnectionFactory>,
}

impl Inner {
    /// the playout gain of a member's voice
    fn member_volume(&self, user_id: i64) -> f32 {
        let volume = self
            .member_volumes
            .lock()
            .unwrap()
            .get(&user_id)
            .copied()
            .map_or(1.0, crate::member_volume);

        match *self.ducked_for.lock().unwrap() {
            Some(commander) if commander != user_id => volume * crate::COMMANDER_DUCK,
            _ => volume,
        }
    }

    /// whether a received audio stream should be heard
    fn plays(&self, (user_id, kind): StreamKey) -> bool {
        if self.sound_muted.load(Ordering::Relaxed) {
            return false;
        }

        kind != StreamKind::ScreenAudio
            || (self
                .watched_share
                .lock()
                .unwrap()
                .is_none_or(|watched| watched == user_id)
                && !self.muted_shares.lock().unwrap().contains(&user_id))
    }
}

/// a task that ends with the setup that started it, unless it is taken out
struct AbortOnDrop(Option<JoinHandle<()>>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        if let Some(task) = &self.0 {
            task.abort();
        }
    }
}

/// a joined voice channel; dropping it without [`Voice::leave`] stops the media but does
/// not tell the server
pub struct Voice {
    pub(super) recovery: Recovery,
    pub(super) recovery_task: Option<JoinHandle<()>>,
    shutdown: Shutdown,
    inner: Arc<Inner>,
    tasks: Vec<JoinHandle<()>>,
    uses_device_module: bool,
}

impl Voice {
    /// joins `channel_id`, starts sending and starts receiving everyone already there
    pub async fn join(session: &Session, channel_id: i64, options: VoiceOptions) -> Result<Self> {
        let microphone = options.microphone;
        let isolate = Arc::new(AtomicBool::new(microphone.enhanced_isolation));
        let factory = Arc::new(match options.input {
            AudioInput::Microphone => PeerConnectionFactory::with_microphone(
                microphone.echo_cancellation,
                false, // capture_processor suppresses noise
                microphone.automatic_gain,
                microphone.speech_gate,
                microphone.level_gate_power(),
                capture_processor(
                    options.microphone_dynamics,
                    microphone.speech_gate,
                    Arc::clone(&isolate),
                ),
            ),
            AudioInput::Tone { .. } => PeerConnectionFactory::default(),
        });

        factory.set_microphone_denoise(microphone.voice_isolation);

        let soundboard = Arc::new(crate::playout::SoundboardOutput::default());
        soundboard
            .muted
            .store(options.sound_muted, Ordering::Relaxed);
        if options.output == AudioOutput::Speakers {
            factory.set_playout_processor(crate::playout::processor(Arc::clone(&soundboard)));
        }

        // the platform audio device module gives the microphone and speakers; with playout
        // off it falls back to a synthetic device that still decodes for the sinks, which
        // is what Silent relies on. the factory is dropped with the session, which ends it
        let uses_device_module = factory.acquire_platform_adm();
        if options.input == AudioInput::Microphone && !uses_device_module {
            return Err(Error::WebRtc(
                "Could not open the system audio backend for microphone capture".into(),
            ));
        }

        factory.set_adm_recording_enabled(options.input == AudioInput::Microphone);
        factory.set_adm_playout_enabled(options.output == AudioOutput::Speakers);

        // chosen before recording and playout start, so the module opens these directly
        if uses_device_module {
            if options.input == AudioInput::Microphone
                && let Some(id) = &options.input_device
                && !factory.set_recording_device_by_guid(id)
            {
                return Err(Error::WebRtc(
                    "Selected microphone not found or unavailable. Choose a device in Voice devices."
                        .into(),
                ));
            }

            if let Some(id) = &options.output_device
                && !factory.set_playout_device_by_guid(id)
            {
                tracing::warn!(device = %id, "speakers not found, using the default");
            }
        }

        let joined = session
            .join_voice_for_attempt(
                channel_id,
                JoinVoiceState {
                    mic_muted: options.mic_muted,
                    sound_muted: options.sound_muted,
                },
                options.join_attempt,
                options.resume_only,
            )
            .await?;

        let set_up = Self::set_up(
            session,
            channel_id,
            &options,
            &joined,
            &factory,
            uses_device_module,
            soundboard,
            isolate,
        );
        let result = tokio::time::timeout(crate::SETUP_WAIT, set_up)
            .await
            .unwrap_or(Err(Error::TimedOut));

        // the server already counts us in, so a failed setup has to leave again. The
        // media is stopped by then: `set_up` drops what it made
        if result.is_err() {
            match tokio::time::timeout(crate::ROLLBACK_WAIT, session.leave_voice()).await {
                Ok(Ok(_)) => {}
                Ok(Err(error)) => tracing::warn!(%error, "could not leave after a failed join"),
                Err(_) => tracing::warn!("leaving after a failed join took too long"),
            }
        }

        result
    }

    /// everything after `voice.join`; dropping it or failing stops all it started
    #[expect(clippy::too_many_arguments, reason = "one call, right after joining")]
    async fn set_up(
        session: &Session,
        channel_id: i64,
        options: &VoiceOptions,
        joined: &JoinedVoice,
        factory: &Arc<PeerConnectionFactory>,
        uses_device_module: bool,
        soundboard: Arc<crate::playout::SoundboardOutput>,
        isolate: Arc<AtomicBool>,
    ) -> Result<Self> {
        let (recv_probe, send_probe) = probes().await?;
        let device = Device::load(&joined.router_rtp_capabilities, recv_probe, send_probe)?;

        let mut tone = AbortOnDrop(None);
        let (send_pc, send_track, sending) =
            start_sending(factory, session, &device, options, &mut tone).await?;

        let consumer_transport = session.create_consumer_transport().await?;
        let handler = RecvHandler::new(transport_parameters(&consumer_transport).await);
        let receiving = Receiving {
            pc: new_peer_connection(factory)?,
            consumers: HashMap::new(),
        };

        let inner = Arc::new(Inner {
            session: session.clone(),
            device,
            send_pc,
            send_track,
            sending: tokio::sync::Mutex::new(sending),
            receiving: tokio::sync::Mutex::new(receiving),
            levels: Arc::new(Mutex::new(HashMap::new())),
            video: Arc::new(Mutex::new(HashMap::new())),
            video_errors: Arc::new(Mutex::new(Vec::new())),
            mic_level: Mutex::new(0.0),
            gate_power: Mutex::new(options.microphone.level_gate_power()),
            isolate,
            #[cfg(target_os = "linux")]
            microphone: options.microphone,
            sound_muted: AtomicBool::new(options.sound_muted),
            soundboard,
            muted_shares: Mutex::new(HashSet::new()),
            member_volumes: Mutex::new(options.member_volumes.clone()),
            ducked_for: Mutex::new(None),
            watched_share: Mutex::new(None),
            factory: Arc::clone(factory),
        });

        // from here on dropping `voice` stops everything
        let (recovery, manual) = Recovery::new();
        let mut voice = Self {
            recovery,
            recovery_task: None,
            shutdown: Shutdown::default(),
            inner: Arc::clone(&inner),
            tasks: tone.0.take().into_iter().collect(),
            uses_device_module,
        };

        voice
            .tasks
            .push(tokio::spawn(measure_mic(Arc::clone(&inner))));

        let worker = voice
            .recovery
            .subscribe(
                session,
                channel_id,
                options,
                inner.device.recv_rtp_capabilities(),
                manual,
            )
            .await?;
        connected(&inner.send_pc).await?;
        let pc = inner.receiving.lock().await.pc.clone();
        voice.recovery_task = Some(tokio::spawn(worker.run(RemoteMedia {
            inner,
            sdp: ReceiveSdp::new(handler),
            pc,
        })));

        Ok(voice)
    }

    /// the latest audio level (RMS, 0 to 1) heard from each remote user in the channel
    pub fn levels(&self) -> HashMap<i64, f32> {
        self.inner.levels.lock().unwrap().clone()
    }

    /// the remote webcams and screen shares being decoded (with `receive_video`), by user
    pub fn video(&self) -> Vec<RemoteVideo> {
        let mut list: Vec<RemoteVideo> = self
            .inner
            .video
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, meter)| meter.frames > 0)
            .map(|((user_id, kind), meter)| RemoteVideo {
                user_id: *user_id,
                kind: *kind,
                width: meter.width,
                height: meter.height,
                frames: meter.frames,
                fps: meter.recent.len() as u32,
            })
            .collect();

        list.sort_by_key(|video| (video.user_id, video.kind as u8));
        list
    }

    /// starts sending a video producer (a webcam or screen share) on this session's sending
    /// transport; it runs until the session ends
    pub async fn send_video(&self, options: VideoSendOptions) -> Result<()> {
        if options.kind == StreamKind::Screen && crate::preview::active() {
            return Err(Error::WebRtc(
                "Stop the microphone test before sharing.".into(),
            ));
        }
        let operation = self.shutdown.start()?;
        let (transport_id, parameters) = prepare_video(&self.inner, &options).await?;
        let publish = async {
            self.inner
                .session
                .produce(&transport_id, options.kind, parameters)
                .await?;
            Ok(())
        };
        if options.kind != StreamKind::Screen {
            return publish.await;
        }
        // Only unwind a screen installed by this start. A rejected duplicate
        // never reaches publication and must leave the existing share alone.
        if let Err(start) = server_reply(publish).await {
            return match operation.stop(self).await {
                Ok(()) => Err(start),
                Err(cleanup) => Err(Error::ShareCleanup {
                    start: Box::new(start),
                    cleanup: Box::new(cleanup),
                }),
            };
        }
        Ok(())
    }

    /// stops sending `kind` (a no-op when it is not being sent), as mediasoup-client's
    /// `producer.close()`: the source stops, the track leaves its transceiver, the send
    /// side renegotiates and the server closes the producer
    pub async fn stop_video(&self, kind: StreamKind) -> Result<()> {
        if kind == StreamKind::Screen {
            return self.shutdown.stop(self).await;
        }
        let _operation = self.shutdown.start()?;
        self.close_track(kind).await
    }

    pub(super) async fn stop_share_capture(&self) -> bool {
        let sending = self.inner.sending.lock().await;
        let mut found = false;
        for sent in &sending.video {
            if matches!(sent.kind, StreamKind::Screen | StreamKind::ScreenAudio) {
                sent.stop();
                found = true;
            }
        }
        found
    }

    pub(super) async fn close_track(&self, kind: StreamKind) -> Result<()> {
        stop_video(&self.inner, kind).await
    }

    /// starts sending the computer's sound with the screen share being sent; `false` when
    /// there is none to send
    pub async fn send_screen_audio(&self) -> Result<bool> {
        if crate::preview::active() {
            return Err(Error::WebRtc(
                "Stop the microphone test before sharing.".into(),
            ));
        }
        let _operation = self.shutdown.start()?;
        send_screen_audio(&self.inner).await
    }

    /// mutes or unmutes the sound of this client's own screen share
    pub async fn set_screen_audio_muted(&self, muted: bool) {
        let sending = self.inner.sending.lock().await;

        for sent in &sending.video {
            if sent.kind == StreamKind::ScreenAudio
                && let MediaStreamTrack::Audio(track) = &sent.track
            {
                track.set_enabled(!muted);
            }
        }
    }

    /// the remote users whose screen share has sound
    pub async fn shares_with_audio(&self) -> Vec<i64> {
        let receiving = self.inner.receiving.lock().await;

        receiving
            .consumers
            .keys()
            .filter(|(_, kind)| *kind == StreamKind::ScreenAudio)
            .map(|(user_id, _)| *user_id)
            .collect()
    }

    /// hears only this user's screen share, the one on show; `None` hears them all
    pub async fn watch_share(&self, user_id: Option<i64>) {
        if std::mem::replace(&mut *self.inner.watched_share.lock().unwrap(), user_id) == user_id {
            return;
        }

        let receiving = self.inner.receiving.lock().await;

        for (key, consumer) in &receiving.consumers {
            if key.1 == StreamKind::ScreenAudio
                && let Some(audio) = &consumer.audio
            {
                audio.set_enabled(self.inner.plays(*key));
            }
        }
    }

    /// whether [`Voice::set_share_muted`] silenced this user's share
    pub fn share_muted(&self, user_id: i64) -> bool {
        self.inner.muted_shares.lock().unwrap().contains(&user_id)
    }

    /// plays or silences a remote screen share's sound, for this client only and until
    /// it leaves the channel
    pub async fn set_share_muted(&self, user_id: i64, muted: bool) {
        {
            let mut shares = self.inner.muted_shares.lock().unwrap();
            if muted {
                shares.insert(user_id);
            } else {
                shares.remove(&user_id);
            }
        }

        let key = (user_id, StreamKind::ScreenAudio);
        let receiving = self.inner.receiving.lock().await;

        if let Some(audio) = receiving.consumers.get(&key).and_then(|c| c.audio.as_ref()) {
            audio.set_enabled(self.inner.plays(key));
        }
    }

    /// the video kinds being sent whose source is still running; a screen share drops out
    /// when the picker is dismissed or capture ends, with the reason in
    /// [`Voice::video_errors`]. Call [`Voice::stop_video`] for it to clean up
    pub async fn video_sending(&self) -> Vec<StreamKind> {
        let sending = self.inner.sending.lock().await;

        sending
            .video
            .iter()
            .filter(|sent| !sent.stop.load(Ordering::Relaxed) && !sent.task.is_finished())
            .map(|sent| sent.kind)
            .collect()
    }

    /// why sent video streams stopped (a failed capture or encoder), oldest first
    pub fn video_errors(&self) -> Vec<String> {
        self.inner.video_errors.lock().unwrap().clone()
    }

    /// what the encoders of the sent video streams are doing
    pub async fn video_sent(&self) -> Vec<SentVideo> {
        self.inner
            .send_pc
            .get_stats()
            .await
            .unwrap_or_default()
            .into_iter()
            .filter_map(|stats| match stats {
                RtcStats::OutboundRtp(out) if out.stream.kind == "video" => Some(SentVideo {
                    width: out.outbound.frame_width,
                    height: out.outbound.frame_height,
                    fps: out.outbound.frames_per_second,
                    frames_encoded: out.outbound.frames_encoded,
                    frames_sent: out.outbound.frames_sent,
                    encoder: out.outbound.encoder_implementation.clone(),
                    power_efficient: out.outbound.power_efficient_encoder,
                    quality_limitation: format!("{:?}", out.outbound.quality_limitation_reason)
                        .to_lowercase(),
                    target_bitrate: out.outbound.target_bitrate,
                }),
                _ => None,
            })
            .collect()
    }

    /// the latest decoded frame of `user_id`'s stream of `kind`; cheap to call per display
    /// frame (a shared pointer, no copy)
    pub fn latest_frame(&self, user_id: i64, kind: StreamKind) -> Option<Arc<VideoFrame>> {
        self.inner
            .video
            .lock()
            .unwrap()
            .get(&(user_id, kind))
            .and_then(|meter| meter.latest.clone())
    }

    /// Change the send track immediately. Push-to-talk reports the latest
    /// state separately so a pending server response cannot delay release.
    pub fn set_local_mic_muted(&self, muted: bool) -> Result<()> {
        if !muted && crate::preview::active() {
            return Err(Error::WebRtc(
                "Stop the microphone test before unmuting.".into(),
            ));
        }
        self.inner.send_track.set_enabled(!muted);
        Ok(())
    }

    pub fn microphone_muted(&self) -> bool {
        !self.inner.send_track.enabled()
    }

    /// RMS after microphone processing and before the noise gate.
    pub fn microphone_input_level(&self) -> f32 {
        if self.inner.send_track.enabled() {
            self.inner.factory.microphone_input_power().sqrt()
        } else {
            0.0
        }
    }

    /// Takes the local peak flag recorded before WebRTC processes the microphone.
    pub fn take_microphone_clip(&self) -> bool {
        let clipped = self.inner.factory.take_microphone_clip();
        self.inner.send_track.enabled() && clipped
    }

    /// applies the microphone settings that change live: the noise gate, noise
    /// cancellation and its engine.
    pub fn apply_live_microphone(&self, settings: crate::LiveMicrophone) {
        let power = settings.gate_power;
        *self.inner.gate_power.lock().unwrap() = power;
        self.inner.factory.set_microphone_gate(power);
        self.inner
            .isolate
            .store(settings.enhanced_isolation, Ordering::Relaxed);
        self.inner
            .factory
            .set_microphone_denoise(settings.voice_isolation);
    }

    /// the latest level (0 to 1) of what this client sends; 0 while muted. The microphone
    /// is read directly every 10 ms. Other inputs use WebRTC's slower audio level, which
    /// follows the peaks, so it reads a little above the RMS of [`Voice::levels`] (0.30
    /// against 0.21 for a 0.3 sine)
    pub fn mic_level(&self) -> f32 {
        if self.inner.send_track.enabled() {
            direct_level(
                self.inner.factory.microphone_input_power(),
                *self.inner.gate_power.lock().unwrap(),
            )
            .unwrap_or_else(|| *self.inner.mic_level.lock().unwrap())
        } else {
            0.0
        }
    }

    /// An allowlisted report without user names, source titles or network addresses.
    pub async fn screen_share_diagnostics(&self) -> String {
        let (send_mid, capture_report) = {
            let sending = self.inner.sending.lock().await;
            sending
                .video
                .iter()
                .find(|track| track.kind == StreamKind::Screen)
                .map_or((None, None), |track| {
                    (Some(track.mid.clone()), track.capture_report.clone())
                })
        };
        let capture = capture_report.and_then(|sample| sample.lock().unwrap().clone());
        let (receive_pc, receive_mids) = {
            let receiving = self.inner.receiving.lock().await;
            (
                receiving.pc.clone(),
                receiving
                    .consumers
                    .iter()
                    .filter(|((_, kind), _)| *kind == StreamKind::Screen)
                    .map(|(_, consumer)| consumer.local_id.clone())
                    .collect::<Vec<_>>(),
            )
        };
        let mut lines = Vec::new();
        if let Some(mid) = send_mid {
            lines.push(capture.unwrap_or_else(|| "Capture: waiting for a sample.".into()));
            let reports = self.inner.send_pc.get_stats().await.unwrap_or_default();
            for report in &reports {
                let RtcStats::OutboundRtp(sent) = report else {
                    continue;
                };
                if sent.outbound.mid != mid || sent.stream.kind != "video" {
                    continue;
                }
                let video = &sent.outbound;
                let codec = reports
                    .iter()
                    .find_map(|report| match report {
                        RtcStats::Codec(entry) if entry.rtc.id == sent.stream.codec_id => {
                            Some(entry.codec.mime_type.as_str())
                        }
                        _ => None,
                    })
                    .unwrap_or("codec unreported");
                lines.push(format!(
                    "Sent: {}×{}, {:.1} fps, {} encoded / {} sent (total), target {:.0} kb/s, {codec}, {}",
                    video.frame_width,
                    video.frame_height,
                    video.frames_per_second,
                    video.frames_encoded,
                    video.frames_sent,
                    video.target_bitrate / 1000.0,
                    video.encoder_implementation,
                ));
                if let Some(peer) = reports.iter().find_map(|report| match report {
                    RtcStats::RemoteInboundRtp(peer)
                        if peer.remote_inbound.local_id == sent.rtc.id =>
                    {
                        Some(peer)
                    }
                    _ => None,
                }) {
                    lines.push(format!(
                        "Uplink: {} packets lost (total), {:.0} ms RTP round trip",
                        peer.received.packets_lost,
                        peer.remote_inbound.round_trip_time * 1000.0
                    ));
                }
            }
        }
        if !receive_mids.is_empty() {
            for report in receive_pc.get_stats().await.unwrap_or_default() {
                let RtcStats::InboundRtp(received) = report else {
                    continue;
                };
                let video = &received.inbound;
                if !receive_mids.contains(&video.mid) || received.stream.kind != "video" {
                    continue;
                }
                lines.push(format!(
                    "Received: {}×{}, {:.1} fps, {} received / {} decoded / {} dropped frames, {} lost packets (totals), {:.0} ms jitter",
                    video.frame_width, video.frame_height, video.frames_per_second, video.frames_received, video.frames_decoded,
                    video.frames_dropped, received.received.packets_lost, received.received.jitter * 1000.0,
                ));
            }
        }
        if lines.is_empty() {
            lines.push("Start or watch a screen share to collect diagnostics.".into());
        }
        lines.join("\n")
    }

    /// connection states of the sending and receiving PeerConnections and the remote users
    /// being received, for debugging and status displays
    pub async fn diagnostics(&self) -> String {
        let receiving = self.inner.receiving.lock().await;
        let mut consumers: Vec<_> = receiving
            .consumers
            .iter()
            .map(|((id, kind), c)| format!("{id}{kind:?}@mid{}", c.local_id))
            .collect();

        let receive_pc = receiving.pc.clone();
        drop(receiving);
        consumers.sort();

        let mut rtp = Vec::new();

        for stats in self.inner.send_pc.get_stats().await.unwrap_or_default() {
            match stats {
                RtcStats::OutboundRtp(out) => {
                    rtp.push(format!("sent {} packets", out.sent.packets_sent))
                }
                RtcStats::MediaSource(source) if source.source.kind == "audio" => {
                    rtp.push(format!(
                        "source level {:.3}, energy {:.3}, {:.1} s",
                        source.audio.audio_level,
                        source.audio.total_audio_energy,
                        source.audio.total_samples_duration
                    ))
                }
                _ => {}
            }
        }

        for stats in receive_pc.get_stats().await.unwrap_or_default() {
            match stats {
                RtcStats::InboundRtp(inbound) => {
                    rtp.push(format!(
                        "received {} packets, {} samples decoded, audio level {:.3}, energy {:.3}, concealed {}",
                        inbound.received.packets_received,
                        inbound.inbound.total_samples_received,
                        inbound.inbound.audio_level,
                        inbound.inbound.total_audio_energy,
                        inbound.inbound.concealed_samples
                    ));
                    // averages since the stream started
                    rtp.push(format!(
                        "{} {} waited {:.0} ms on average before playing",
                        inbound.stream.kind,
                        inbound.stream.ssrc,
                        inbound.inbound.jitter_buffer_delay * 1000.0
                            / inbound.inbound.jitter_buffer_emitted_count.max(1) as f64
                    ));
                }
                RtcStats::MediaPlayout(playout) => rtp.push(format!(
                    "speaker delay {:.0} ms on average",
                    playout.audio_playout.total_playout_delay * 1000.0
                        / playout.audio_playout.total_samples_count.max(1) as f64
                )),
                RtcStats::CandidatePair(pair) if pair.candidate_pair.nominated => {
                    rtp.push(format!(
                        "network round trip {:.0} ms",
                        pair.candidate_pair.current_round_trip_time * 1000.0
                    ))
                }
                _ => {}
            }
        }

        let transceivers: Vec<String> = receive_pc
            .transceivers()
            .iter()
            .map(|t| {
                format!(
                    "{:?} {:?}/{:?}",
                    t.mid(),
                    t.direction(),
                    t.current_direction()
                )
            })
            .collect();

        rtp.push(format!(
            "receive transceivers [{}], signaling {:?}",
            transceivers.join(", "),
            receive_pc.signaling_state()
        ));

        let factory = &self.inner.factory;

        format!(
            "platform device module {} (active {}, references {}, {} recording devices), \
             recording {} (initialised {}), playout {} (initialised {}), send {:?}/{:?}, \
             receive {:?}/{:?}, consumers [{}], {}",
            self.uses_device_module,
            factory.is_platform_adm_active(),
            factory.platform_adm_ref_count(),
            factory.recording_devices(),
            factory.adm_recording_enabled(),
            factory.recording_is_initialized(),
            factory.adm_playout_enabled(),
            factory.playout_is_initialized(),
            self.inner.send_pc.connection_state(),
            self.inner.send_pc.ice_connection_state(),
            receive_pc.connection_state(),
            receive_pc.ice_connection_state(),
            consumers.join(", "),
            rtp.join("; ")
        )
    }

    /// mutes or unmutes the microphone; the track keeps running and sends silence, as
    /// mediasoup-client's `disableTrackOnPause` does, and the server is told the new state
    pub async fn set_mic_muted(&self, muted: bool) -> Result<()> {
        self.set_state(VoiceStateUpdate {
            mic_muted: Some(muted),
            sound_muted: None,
            ..VoiceStateUpdate::default()
        })
        .await
    }

    pub fn is_deafened(&self) -> bool {
        self.inner.sound_muted.load(Ordering::Relaxed)
    }

    pub fn play_recorded_soundboard(&self, samples: Arc<[i16]>) -> Result<()> {
        self.inner.soundboard.play_recording(samples);
        Ok(())
    }

    pub fn play_soundboard(&self, clip: accordance_api::types::SoundboardClip) -> Result<()> {
        self.inner.soundboard.play(clip);
        Ok(())
    }

    /// applies a mute and deafen change locally, then tells the server in one update.
    /// Deafening disables every received audio track, which libwebrtc plays at volume 0
    pub async fn set_state(&self, update: VoiceStateUpdate) -> Result<()> {
        if let Some(muted) = update.mic_muted {
            self.set_local_mic_muted(muted)?;
        }

        if let Some(muted) = update.sound_muted {
            self.inner.sound_muted.store(muted, Ordering::Relaxed);
            self.inner.soundboard.muted.store(muted, Ordering::Relaxed);

            let receiving = self.inner.receiving.lock().await;

            for (key, consumer) in &receiving.consumers {
                if let Some(audio) = &consumer.audio {
                    audio.set_enabled(self.inner.plays(*key));
                }
            }
        }

        self.inner.session.update_voice_state(update).await?;

        Ok(())
    }

    /// Effective voice gain retained for this member across replacement tracks.
    pub fn member_volume(&self, user_id: i64) -> f32 {
        self.inner.member_volume(user_id)
    }

    /// plays `user_id`'s voice at `volume` (1 unchanged, 0 silent, up to
    /// [`crate::MAX_MEMBER_VOLUME`]), for this client only, from now and in later streams
    pub async fn set_member_volume(&self, user_id: i64, volume: f32) {
        self.inner
            .member_volumes
            .lock()
            .unwrap()
            .insert(user_id, crate::member_volume(volume));

        let receiving = self.inner.receiving.lock().await;

        if let Some(audio) = receiving
            .consumers
            .get(&(user_id, StreamKind::Audio))
            .and_then(|consumer| consumer.audio.as_ref())
        {
            audio.set_volume(f64::from(self.inner.member_volume(user_id)));
        }
    }

    /// while `commander` speaks, every other voice plays at [`crate::COMMANDER_DUCK`] of
    /// its volume; `None` restores them. For this client only
    pub async fn set_ducked_for(&self, commander: Option<i64>) {
        {
            let mut ducked = self.inner.ducked_for.lock().unwrap();
            if *ducked == commander {
                return;
            }
            *ducked = commander;
        }

        let receiving = self.inner.receiving.lock().await;

        for (&(user_id, kind), consumer) in &receiving.consumers {
            if kind == StreamKind::Audio
                && let Some(audio) = consumer.audio.as_ref()
            {
                audio.set_volume(f64::from(self.inner.member_volume(user_id)));
            }
        }
    }

    /// leaves the channel: tells the server, then stops all media
    pub async fn leave(mut self) -> Result<()> {
        self.cancel_recovery();
        let result = self.inner.session.leave_voice().await;

        self.stop();

        Ok(result?)
    }

    fn stop(&mut self) {
        self.cancel_recovery();
        for task in self.tasks.drain(..) {
            task.abort();
        }

        if let Ok(mut sending) = self.inner.sending.try_lock() {
            for sent in sending.video.drain(..) {
                sent.stop();
            }
        }

        if let Ok(mut receiving) = self.inner.receiving.try_lock() {
            receiving.consumers.clear();

            receiving.pc.close();
        }

        self.inner.send_pc.close();
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        self.stop();
    }
}

/// waits until media can flow: a join is not done just because signaling worked
async fn connected(pc: &PeerConnection) -> Result<()> {
    let deadline = Instant::now() + crate::CONNECT_WAIT;

    loop {
        match pc.connection_state() {
            PeerConnectionState::Connected => return Ok(()),
            PeerConnectionState::Failed | PeerConnectionState::Closed => break,
            _ if Instant::now() >= deadline => break,
            _ => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }

    Err(Error::Unreachable)
}

/// the send side of `Chrome111.send()` for one audio track, then `produce`
async fn start_sending(
    factory: &PeerConnectionFactory,
    session: &Session,
    device: &Device,
    options: &VoiceOptions,
    tone: &mut AbortOnDrop,
) -> Result<(PeerConnection, RtcAudioTrack, Sending)> {
    let transport = session.create_producer_transport().await?;
    let mut handler = SendHandler::new(transport_parameters(&transport).await);
    let pc = new_peer_connection(factory)?;

    let track = match options.input {
        AudioInput::Microphone => factory.create_device_audio_track("microphone"),
        AudioInput::Tone { frequency_hz } => {
            let source = NativeAudioSource::new(AudioSourceOptions::default(), SAMPLE_RATE, 1, 100);
            let track = factory.create_audio_track("tone", source.clone());

            tone.0 = Some(tokio::spawn(play_tone(source, frequency_hz)));

            track
        }
    };

    track.set_enabled(!options.mic_muted);

    // the stream id only has to be stable; mediasoup-client uses a random MediaStream id
    let stream_id = format!("accordance-{}", transport.id);
    let transceiver = pc
        .add_transceiver(
            MediaStreamTrack::Audio(track.clone()),
            RtpTransceiverInit {
                direction: RtpTransceiverDirection::SendOnly,
                stream_ids: vec![stream_id.clone()],
                send_encodings: Vec::new(),
            },
        )
        .map_err(webrtc)?;

    let offer = pc
        .create_offer(OfferOptions::default())
        .await
        .map_err(webrtc)?;
    let offer_sdp = offer.to_string();
    let prepared = handler.prepare_send(device, "audio", &offer_sdp)?;

    if let Some(dtls) = &prepared.dtls_parameters {
        session.connect_producer_transport(dtls.clone()).await?;
    }

    pc.set_local_description(offer).await.map_err(webrtc)?;

    let mid = transceiver
        .mid()
        .ok_or_else(|| Error::WebRtc("the send transceiver has no mid".into()))?;

    // libwebrtc exposes no pending local description; it applies the offer unchanged, so
    // the offer text is what mediasoup-client would read back from pc.localDescription
    let completed = handler.complete_send(
        prepared,
        &offer_sdp,
        &mid,
        &stream_id,
        &track.id(),
        Some(&mic_codec_options()),
    )?;

    pc.set_remote_description(parse(&completed.answer_sdp, SdpType::Answer)?)
        .await
        .map_err(webrtc)?;

    session
        .produce(&transport.id, StreamKind::Audio, completed.rtp_parameters)
        .await?;

    let sending = Sending {
        handler,
        transport_id: transport.id,
        video: Vec::new(),
    };

    Ok((pc, track, sending))
}

async fn stop_video(inner: &Inner, kind: StreamKind) -> Result<()> {
    let (index, transceiver, removal) = {
        let mut sending = inner.sending.lock().await;
        let Sending { video, handler, .. } = &mut *sending;
        let Some((index, sent)) = video
            .iter_mut()
            .enumerate()
            .find(|(_, sent)| sent.kind == kind)
        else {
            return Ok(());
        };
        if !sent.stop.load(Ordering::Relaxed) {
            sent.stop();
        }
        (
            index,
            sent.transceiver.clone(),
            sent.removal.prepare(handler, &sent.mid)?,
        )
    };

    if let Some(step) = removal {
        if let Some(closed) = step.detach {
            // removeTrack detaches the sender. set_track(None) crashes libwebrtc 0.4.2.
            let _ = inner.send_pc.remove_track(transceiver.sender());
            if closed {
                let _ = transceiver.stop();
            }
        }
        if inner.send_pc.signaling_state()
            != libwebrtc::peer_connection::SignalingState::HaveLocalOffer
        {
            let offer = inner
                .send_pc
                .create_offer(OfferOptions::default())
                .await
                .map_err(webrtc)?;
            inner
                .send_pc
                .set_local_description(offer)
                .await
                .map_err(webrtc)?;
        }
        inner
            .send_pc
            .set_remote_description(parse(&step.answer, SdpType::Answer)?)
            .await
            .map_err(webrtc)?;
        inner.sending.lock().await.video[index].removal = Removal::Detached;
    }

    server_reply(async { Ok(inner.session.close_producer(kind).await?) }).await?;
    inner.sending.lock().await.video.remove(index);
    Ok(())
}

/// `produce()` of a video track on the existing sending transport: a new `sendonly`
/// transceiver, renegotiated as `Chrome111.send()` does for a second producer
async fn prepare_video(
    inner: &Inner,
    options: &VideoSendOptions,
) -> Result<(String, serde_json::Value)> {
    let transport_id = {
        let sending = inner.sending.lock().await;
        if sending.video.iter().any(|sent| sent.kind == options.kind) {
            return Err(Error::WebRtc(format!("already sending {:?}", options.kind)));
        }
        sending.transport_id.clone()
    };

    let codec = match &options.codec {
        Some(mime_type) => Some(send_codec(&inner.device, mime_type)?),
        None => None,
    };
    let resolution = VideoResolution {
        width: options.width,
        height: options.height,
    };
    let h264 = options
        .codec
        .as_deref()
        .is_some_and(|codec| codec.eq_ignore_ascii_case("video/h264"));

    if options.input == VideoInput::Camera && !crate::CAMERA_SUPPORTED {
        return Err(Error::WebRtc(
            "webcam sending needs the `camera` feature on Linux for now".into(),
        ));
    }

    // The Linux capture path encodes H264 before handing packets to libwebrtc. On Windows
    // libwebrtc encodes.
    if options.input == VideoInput::Screen
        && !cfg!(target_os = "windows")
        && !(cfg!(all(target_os = "linux", feature = "vaapi")) && h264)
    {
        return Err(Error::WebRtc(
            "screen sharing needs H264 and the `vaapi` feature on Linux for now".into(),
        ));
    }

    // H264 on the GPU through our own VA-API encoder; libwebrtc only packetises it. The
    // test pattern's encoder opens here; the screen's opens when the first frame arrives
    #[cfg(all(target_os = "linux", feature = "vaapi"))]
    let hardware = (options.encoder == VideoEncoder::Hardware
        && h264
        && options.input == VideoInput::TestPattern)
        .then(|| {
            crate::vaapi::H264Encoder::new(
                options.width,
                options.height,
                options.fps,
                options.max_bitrate_bps.unwrap_or(8_000_000),
            )
        })
        .transpose()
        .map_err(Error::WebRtc)?;

    // A Windows screen share in H264 encodes with NVENC through FFmpeg where this computer
    // has it, as Linux does; otherwise libwebrtc encodes (software H264)
    #[cfg(all(target_os = "windows", feature = "nvenc"))]
    let nvenc = options.input == VideoInput::Screen
        && h264
        && options.encoder != VideoEncoder::Software
        && tokio::task::spawn_blocking(crate::screen::nvenc_available)
            .await
            .unwrap_or(false);
    #[cfg(all(target_os = "linux", feature = "vaapi"))]
    let encoded = hardware.is_some() || options.input == VideoInput::Screen;
    #[cfg(all(target_os = "linux", feature = "vaapi"))]
    let source = if encoded {
        NativeVideoSource::new_encoded(resolution.clone())
    } else {
        NativeVideoSource::new(resolution.clone(), options.kind == StreamKind::Screen)
    };
    #[cfg(all(target_os = "windows", feature = "nvenc"))]
    let source = if nvenc {
        NativeVideoSource::new_encoded(resolution.clone())
    } else {
        NativeVideoSource::new(resolution.clone(), options.kind == StreamKind::Screen)
    };
    #[cfg(not(any(
        all(target_os = "linux", feature = "vaapi"),
        all(target_os = "windows", feature = "nvenc")
    )))]
    let source = NativeVideoSource::new(resolution.clone(), options.kind == StreamKind::Screen);
    let track = inner
        .factory
        .create_video_track(&format!("{:?}", options.kind), source.clone());
    let stream_id = format!("accordance-{:?}-{transport_id}", options.kind);
    let transceiver = inner
        .send_pc
        .add_transceiver(
            MediaStreamTrack::Video(track.clone()),
            RtpTransceiverInit {
                direction: RtpTransceiverDirection::SendOnly,
                stream_ids: vec![stream_id.clone()],
                send_encodings: vec![RtpEncodingParameters {
                    max_bitrate: options.max_bitrate_bps,
                    max_framerate: Some(f64::from(options.fps)),
                    ..RtpEncodingParameters::default()
                }],
            },
        )
        .map_err(webrtc)?;

    let backend = match options.encoder {
        VideoEncoder::Auto => VideoEncoderBackend::Auto,
        VideoEncoder::Software => VideoEncoderBackend::Software,
        VideoEncoder::Hardware => VideoEncoderBackend::Hardware,
    };
    #[cfg(all(target_os = "linux", feature = "vaapi"))]
    let backend = if encoded {
        VideoEncoderBackend::PreEncoded
    } else {
        backend
    };
    #[cfg(all(target_os = "windows", feature = "nvenc"))]
    let backend = if nvenc {
        VideoEncoderBackend::PreEncoded
    } else {
        backend
    };

    transceiver.sender().set_video_encoder_backend(backend);

    let offer = inner
        .send_pc
        .create_offer(OfferOptions::default())
        .await
        .map_err(webrtc)?;
    let offer_sdp = offer.to_string();
    let prepared = inner.sending.lock().await.handler.prepare_send_with_codec(
        &inner.device,
        "video",
        &offer_sdp,
        codec.as_ref(),
    )?;

    if let Some(dtls) = &prepared.dtls_parameters {
        inner
            .session
            .connect_producer_transport(dtls.clone())
            .await?;
    }

    inner
        .send_pc
        .set_local_description(offer)
        .await
        .map_err(webrtc)?;

    let mid = transceiver
        .mid()
        .ok_or_else(|| Error::WebRtc("the video transceiver has no mid".into()))?;
    let completed = inner.sending.lock().await.handler.complete_send(
        prepared,
        &offer_sdp,
        &mid,
        &stream_id,
        &track.id(),
        None,
    )?;

    inner
        .send_pc
        .set_remote_description(parse(&completed.answer_sdp, SdpType::Answer)?)
        .await
        .map_err(webrtc)?;

    // where congestion control starts and its floor: without a start it begins near
    // 100 kb/s and climbs slowly, since it only rises with the traffic it sees; 2 Mb/s is
    // what the server's codecs ask for (`x-google-start-bitrate`)
    let ceiling = options.max_bitrate_bps.unwrap_or(8_000_000);

    inner
        .send_pc
        .set_bitrate(BitrateSettings {
            min_bitrate_bps: Some(MIN_VIDEO_BITRATE_BPS.min(ceiling)),
            start_bitrate_bps: Some(START_VIDEO_BITRATE_BPS.min(ceiling)),
            max_bitrate_bps: None,
        })
        .map_err(webrtc)?;

    // Register the source without a cancellation point after spawning its task.
    let mut sending = inner.sending.lock().await;
    let stop = Arc::new(AtomicBool::new(false));
    // a chosen screen sets it with its first frame; other sources have nothing to pick
    let live = Arc::new(AtomicBool::new(options.input != VideoInput::Screen));
    let capture_report = (options.input == VideoInput::Screen).then(|| Arc::new(Mutex::new(None)));
    #[cfg(all(target_os = "linux", feature = "vaapi"))]
    let task = match (hardware, options.input) {
        (Some(encoder), VideoInput::TestPattern) => {
            let stop = Arc::clone(&stop);
            let fps = options.fps;
            tokio::task::spawn_blocking(move || {
                encode_test_pattern(encoder, ceiling, source, resolution, fps, &stop);
            })
        }
        (None, VideoInput::TestPattern) => tokio::spawn(play_test_pattern(
            source,
            options.width,
            options.height,
            options.fps,
        )),
        (_, VideoInput::Camera) => camera_task(options, source, &stop, &inner.video_errors),
        (_, VideoInput::Screen) => {
            let stop = Arc::clone(&stop);
            let fps = options.fps;
            let encoder = options.encoder;
            let errors = Arc::clone(&inner.video_errors);
            let live = Arc::clone(&live);
            let report = Arc::clone(capture_report.as_ref().expect("screen capture report"));

            tokio::task::spawn_blocking(move || {
                let result = crate::screen::capture_and_encode(
                    source,
                    resolution,
                    fps,
                    ceiling,
                    encoder,
                    crate::screen::CaptureStatus {
                        stop: &stop,
                        live: &live,
                        report: &report,
                    },
                );
                live.store(false, Ordering::Relaxed);
                if let Err(error) = result {
                    tracing::error!(%error, "screen sharing stopped");
                    errors
                        .lock()
                        .unwrap()
                        .push(format!("screen sharing stopped: {error}"));
                }
            })
        }
    };
    #[cfg(not(all(target_os = "linux", feature = "vaapi")))]
    let task = match options.input {
        VideoInput::TestPattern => tokio::spawn(play_test_pattern(
            source,
            options.width,
            options.height,
            options.fps,
        )),
        #[cfg(target_os = "windows")]
        VideoInput::Screen => {
            let stop = Arc::clone(&stop);
            let fps = options.fps;
            let chosen = options.device.clone();
            let errors = Arc::clone(&inner.video_errors);
            let live = Arc::clone(&live);
            let report = Arc::clone(capture_report.as_ref().expect("screen capture report"));
            #[cfg(feature = "nvenc")]
            let encode = if nvenc {
                crate::screen::Encode::Nvenc {
                    ceiling_bps: ceiling,
                }
            } else {
                crate::screen::Encode::Libwebrtc
            };
            #[cfg(not(feature = "nvenc"))]
            let encode = crate::screen::Encode::Libwebrtc;

            tokio::task::spawn_blocking(move || {
                let result = crate::screen::capture(
                    chosen.as_deref(),
                    source,
                    resolution,
                    fps,
                    encode,
                    crate::screen::CaptureStatus {
                        stop: &stop,
                        live: &live,
                        report: &report,
                    },
                );
                live.store(false, Ordering::Relaxed);
                if let Err(error) = result {
                    tracing::error!(%error, "screen sharing stopped");
                    errors
                        .lock()
                        .unwrap()
                        .push(format!("screen sharing stopped: {error}"));
                }
            })
        }
        #[cfg(not(target_os = "windows"))]
        VideoInput::Screen => unreachable!("refused above without the vaapi feature"),
        VideoInput::Camera => camera_task(options, source, &stop, &inner.video_errors),
    };
    sending.video.push(SentTrack {
        removal: Removal::Sending,
        kind: options.kind,
        track: MediaStreamTrack::Video(track),
        transceiver,
        mid,
        task,
        stop,
        live,
        capture_report,
    });
    // Release the sending lock before waiting for the server or stopping capture.
    Ok((transport_id, completed.rtp_parameters))
}

/// The processing a screen share's source asks for: what the microphone was given at the
/// join. libwebrtc applies a started sender's options to the one processor every track
/// shares, so asking for none here would turn the microphone's echo cancellation and gain
/// control off. The share itself is never processed: only the device module's capture is.
#[cfg(target_os = "linux")]
fn screen_audio_options(microphone: crate::MicrophoneSettings) -> AudioSourceOptions {
    AudioSourceOptions {
        echo_cancellation: microphone.echo_cancellation,
        noise_suppression: false, // capture_processor suppresses noise
        auto_gain_control: microphone.automatic_gain,
    }
}

/// the computer's sound as a second audio producer, live while the screen share is
#[cfg(target_os = "linux")]
async fn send_screen_audio(inner: &Inner) -> Result<bool> {
    tokio::task::spawn_blocking(crate::share_audio::check)
        .await
        .map_err(|error| Error::WebRtc(error.to_string()))?
        .map_err(Error::WebRtc)?;

    let mut sending = inner.sending.lock().await;

    let Some(live) = sending
        .video
        .iter()
        .find(|sent| sent.kind == StreamKind::Screen)
        .map(|sent| Arc::clone(&sent.live))
    else {
        return Ok(false);
    };
    if sending
        .video
        .iter()
        .any(|sent| sent.kind == StreamKind::ScreenAudio)
    {
        return Ok(true);
    }

    let source = NativeAudioSource::new(
        screen_audio_options(inner.microphone),
        crate::share_audio::RATE,
        crate::share_audio::CHANNELS,
        100,
    );
    let track = inner
        .factory
        .create_audio_track("screen-audio", source.clone());
    // the same stream as the picture, so receivers keep them in step
    let stream_id = format!(
        "accordance-{:?}-{}",
        StreamKind::Screen,
        sending.transport_id
    );
    let transceiver = inner
        .send_pc
        .add_transceiver(
            MediaStreamTrack::Audio(track.clone()),
            RtpTransceiverInit {
                direction: RtpTransceiverDirection::SendOnly,
                stream_ids: vec![stream_id.clone()],
                send_encodings: Vec::new(),
            },
        )
        .map_err(webrtc)?;
    let offer = inner
        .send_pc
        .create_offer(OfferOptions::default())
        .await
        .map_err(webrtc)?;
    let offer_sdp = offer.to_string();
    let prepared = sending
        .handler
        .prepare_send(&inner.device, "audio", &offer_sdp)?;

    inner
        .send_pc
        .set_local_description(offer)
        .await
        .map_err(webrtc)?;

    let mid = transceiver
        .mid()
        .ok_or_else(|| Error::WebRtc("the share audio transceiver has no mid".into()))?;
    let completed = sending.handler.complete_send(
        prepared,
        &offer_sdp,
        &mid,
        &stream_id,
        &track.id(),
        Some(&crate::screen_audio_codec_options()),
    )?;

    inner
        .send_pc
        .set_remote_description(parse(&completed.answer_sdp, SdpType::Answer)?)
        .await
        .map_err(webrtc)?;

    let stop = Arc::new(AtomicBool::new(false));
    let task = {
        let (stop, live) = (Arc::clone(&stop), Arc::clone(&live));
        let runtime = tokio::runtime::Handle::current();
        tokio::task::spawn_blocking(move || {
            crate::share_audio::capture(source, &live, &stop, &runtime);
        })
    };
    let transport_id = sending.transport_id.clone();

    sending.video.push(SentTrack {
        removal: Removal::Sending,
        kind: StreamKind::ScreenAudio,
        track: MediaStreamTrack::Audio(track),
        transceiver,
        mid,
        task,
        stop,
        live,
        capture_report: None,
    });
    inner
        .session
        .produce(
            &transport_id,
            StreamKind::ScreenAudio,
            completed.rtp_parameters,
        )
        .await?;

    Ok(true)
}

#[cfg(not(target_os = "linux"))]
async fn send_screen_audio(_inner: &Inner) -> Result<bool> {
    Ok(false)
}

/// a webcam on its own thread, reading and converting frames until `stop`; a failure is
/// kept for [`Voice::video_errors`] and ends the task, which [`Voice::video_sending`]
/// reports
#[cfg_attr(
    not(all(target_os = "linux", feature = "camera")),
    allow(unused_variables)
)]
fn camera_task(
    options: &VideoSendOptions,
    source: NativeVideoSource,
    stop: &Arc<AtomicBool>,
    errors: &Arc<Mutex<Vec<String>>>,
) -> JoinHandle<()> {
    #[cfg(all(target_os = "linux", feature = "camera"))]
    {
        let stop = Arc::clone(stop);
        let errors = Arc::clone(errors);
        let device = options.device.clone();
        let (width, height, fps) = (options.width, options.height, options.fps);

        tokio::task::spawn_blocking(move || {
            if let Err(error) =
                crate::camera::capture(device.as_deref(), width, height, fps, source, &stop)
            {
                tracing::error!(%error, "the camera stopped");
                errors
                    .lock()
                    .unwrap()
                    .push(format!("the camera stopped: {error}"));
            }
        })
    }

    #[cfg(not(all(target_os = "linux", feature = "camera")))]
    unreachable!("refused in send_video without the camera feature")
}

/// the screens and windows to offer where the app has the picker, else empty
pub async fn screen_sources() -> Vec<crate::ScreenSource> {
    #[cfg(target_os = "windows")]
    {
        tokio::task::spawn_blocking(crate::screen::sources)
            .await
            .unwrap_or_default()
    }

    #[cfg(not(target_os = "windows"))]
    Vec::new()
}

/// the cameras this build can send from; empty without the `camera` feature
pub async fn video_devices() -> Vec<crate::VideoDevice> {
    #[cfg(all(target_os = "linux", feature = "camera"))]
    {
        tokio::task::spawn_blocking(crate::camera::devices)
            .await
            .unwrap_or_default()
    }

    #[cfg(not(all(target_os = "linux", feature = "camera")))]
    Vec::new()
}

/// the test pattern's luma: vertical bars sliding sideways and a bright block crossing the
/// frame; rows are copied from `row` (two widths of bars), so it costs little
fn pattern_luma(
    frame_number: u32,
    width: u32,
    height: u32,
    row: &[u8],
    y: &mut [u8],
    stride: usize,
) {
    let shift = (frame_number * 4 % width) as usize;
    let block = (height / 6) as usize;
    let block_x = (frame_number * 12 % width) as usize;
    let block_y = (height / 3) as usize;

    for (index, line) in y.chunks_mut(stride).take(height as usize).enumerate() {
        line[..width as usize].copy_from_slice(&row[shift..shift + width as usize]);

        if (block_y..block_y + block).contains(&index) {
            let end = (block_x + block).min(width as usize);

            line[block_x..end].fill(235);
        }
    }
}

fn pattern_row(width: u32) -> Vec<u8> {
    (0..width * 2)
        .map(|x| ((x / 8) % 2 * 160 + 40) as u8)
        .collect()
}

/// the test pattern through the VA-API encoder, on its own thread: paces frames by the
/// clock, encodes each one on the GPU and hands the access units to libwebrtc, with a
/// keyframe whenever the receiving side asks for one
#[cfg(all(target_os = "linux", feature = "vaapi"))]
fn encode_test_pattern(
    mut encoder: crate::vaapi::H264Encoder,
    ceiling_bps: u64,
    source: NativeVideoSource,
    resolution: VideoResolution,
    fps: u32,
    stop: &AtomicBool,
) {
    use libwebrtc::video_frame::{EncodedFrameType, EncodedVideoCodec, EncodedVideoFrame};

    let (width, height) = (resolution.width, resolution.height);
    let row = pattern_row(width);
    let frame_time = Duration::from_secs_f64(1.0 / f64::from(fps));
    let started = Instant::now();
    let mut next = started;
    let mut frame_number = 0u32;
    let mut rate = crate::vaapi::RateFollower::new(ceiling_bps);
    let mut reopened = false;

    while !stop.load(Ordering::Relaxed) {
        next += frame_time;

        let now = Instant::now();

        if next > now {
            std::thread::sleep(next - now);
        } else if now - next > frame_time {
            // fell behind: drop the missed frames rather than bursting to catch up
            next = now;
        }

        frame_number += 1;

        // follow libwebrtc's bitrate target by opening a new encoder when it moves enough;
        // the new encoder has to start with a keyframe
        if let Some(request) = source.take_rate_control_request()
            && let Some(bitrate) = rate.consider(request.target_bitrate_bps, Instant::now())
        {
            match crate::vaapi::H264Encoder::new(width, height, fps, bitrate) {
                Ok(new) => {
                    encoder = new;
                    reopened = true;
                }
                Err(error) => tracing::warn!(%error, bitrate, "could not change the bitrate"),
            }
        }

        let keyframe =
            frame_number == 1 || std::mem::take(&mut reopened) || source.take_keyframe_request();
        let timestamp_us = started.elapsed().as_micros() as i64;
        let hue = (frame_number % 256) as u8;
        let encode_started = Instant::now();
        let encoded = encoder.encode(timestamp_us, keyframe, |y, y_stride, uv, uv_stride| {
            pattern_luma(frame_number, width, height, &row, y, y_stride);

            for line in uv.chunks_mut(uv_stride) {
                for pair in line.as_chunks_mut::<2>().0 {
                    pair[0] = hue;
                    pair[1] = 255 - hue;
                }
            }
        });

        if std::env::var_os("ACCORDANCE_DEBUG_ENCODE").is_some() && frame_number.is_multiple_of(60)
        {
            eprintln!(
                "encode: frame {frame_number}, {:.1} ms, {} bytes, at {} kb/s",
                encode_started.elapsed().as_secs_f64() * 1000.0,
                encoded
                    .as_ref()
                    .map_or(0, |p| p.iter().map(|p| p.data.len()).sum::<usize>()),
                rate.current() / 1000
            );
        }

        match encoded {
            Ok(packets) => {
                for packet in packets {
                    source.capture_encoded_frame(&EncodedVideoFrame {
                        codec: EncodedVideoCodec::H264,
                        payload: &packet.data,
                        timestamp_us,
                        frame_type: if packet.key {
                            EncodedFrameType::Key
                        } else {
                            EncodedFrameType::Delta
                        },
                        resolution: resolution.clone(),
                        frame_metadata: None,
                    });
                }
            }
            Err(error) => {
                tracing::error!(%error, "hardware encoding stopped");
                break;
            }
        }
    }
}

/// the test pattern into a raw source, encoded by libwebrtc; paced by the clock
async fn play_test_pattern(source: NativeVideoSource, width: u32, height: u32, fps: u32) {
    let mut interval = tokio::time::interval(Duration::from_secs_f64(1.0 / f64::from(fps)));
    let row = pattern_row(width);
    let started = Instant::now();
    let mut frame_number = 0u32;

    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        interval.tick().await;
        frame_number += 1;

        let mut buffer = I420Buffer::new(width, height);
        let (stride_y, stride_u, stride_v) = buffer.strides();
        let hue = (frame_number % 256) as u8;
        let (y, u, v) = buffer.data_mut();

        pattern_luma(frame_number, width, height, &row, y, stride_y as usize);

        for line in u.chunks_mut(stride_u as usize) {
            line.fill(hue);
        }

        for line in v.chunks_mut(stride_v as usize) {
            line.fill(255 - hue);
        }

        let frame = LibVideoFrame {
            rotation: VideoRotation::VideoRotation0,
            timestamp_us: started.elapsed().as_micros() as i64,
            frame_metadata: None,
            buffer,
        };

        source.capture_frame(&frame);
    }
}

/// a sine tone pushed in 10 ms frames, paced by the clock
async fn play_tone(source: NativeAudioSource, frequency_hz: f32) {
    let mut interval = tokio::time::interval(Duration::from_millis(u64::from(FRAME_MS)));
    let mut phase = 0.0f32;
    let step = TAU * frequency_hz / SAMPLE_RATE as f32;

    loop {
        interval.tick().await;

        let mut frame = AudioFrame::new(SAMPLE_RATE, 1, SAMPLES_PER_FRAME);

        for sample in frame.data.to_mut().iter_mut() {
            *sample = (phase.sin() * f32::from(i16::MAX) * 0.3) as i16;
            phase = (phase + step) % TAU;
        }

        if source.capture_frame(&frame).await.is_err() {
            break;
        }
    }
}

struct RemoteMedia {
    inner: Arc<Inner>,
    sdp: ReceiveSdp,
    pc: PeerConnection,
}

impl Receiver for RemoteMedia {
    async fn attach(
        &mut self,
        (remote_id, kind): (i64, StreamKind),
        consumed: Consumed,
    ) -> Result<()> {
        let inner = &self.inner;
        let mut handler = self.sdp.stage()?;
        let prepared = handler.prepare_receive(
            &inner.device,
            media_kind(kind),
            &consumed.consumer_id,
            &consumed.consumer_rtp_parameters,
        )?;
        let local_id = prepared.local_id.clone();

        self.pc
            .set_remote_description(parse(&prepared.offer_sdp, SdpType::Offer)?)
            .await
            .map_err(webrtc)?;

        self.sdp.accepted();
        let answer = self
            .pc
            .create_answer(AnswerOptions::default())
            .await
            .map_err(webrtc)?;
        let answer_sdp = answer.to_string();
        let offer_sdp = prepared.offer_sdp.clone();
        let completed = handler.complete_receive(prepared, &answer_sdp)?;

        if std::env::var_os("ACCORDANCE_DEBUG_SDP").is_some() {
            eprintln!(
                "--- receive offer\n{offer_sdp}--- engine answer\n{answer_sdp}--- applied answer\n{}",
                completed.answer_sdp
            );
        }

        if let Some(dtls) = completed.dtls_parameters {
            server_reply(async { Ok(inner.session.connect_consumer_transport(dtls).await?) })
                .await?;
        }

        self.pc
            .set_local_description(parse(&completed.answer_sdp, SdpType::Answer)?)
            .await
            .map_err(webrtc)?;

        self.sdp.answered(handler);
        let track = self
            .pc
            .transceivers()
            .into_iter()
            .find(|transceiver| transceiver.mid().as_deref() == Some(local_id.as_str()))
            .and_then(|transceiver| transceiver.receiver().track())
            .ok_or_else(|| Error::WebRtc(format!("no track for mid {local_id}")))?;

        let (meter, audio) = match track {
            MediaStreamTrack::Audio(track) => {
                track.set_enabled(inner.plays((remote_id, kind)));
                if kind == StreamKind::Audio {
                    track.set_volume(f64::from(inner.member_volume(remote_id)));
                }
                // only voices light up the speaking indicators
                let meter = if kind == StreamKind::Audio {
                    tokio::spawn(measure(track.clone(), remote_id, Arc::clone(&inner.levels)))
                } else {
                    tokio::spawn(async {})
                };

                (meter, Some(track))
            }
            MediaStreamTrack::Video(track) => {
                let key = (remote_id, kind);
                let meter = VideoMeter::default();
                let generation = Arc::clone(&meter.generation);
                inner.video.lock().unwrap().insert(key, meter);
                (
                    tokio::spawn(measure_video(
                        track,
                        key,
                        generation,
                        Arc::clone(&inner.video),
                    )),
                    None,
                )
            }
        };

        inner.receiving.lock().await.consumers.insert(
            (remote_id, kind),
            Consumer {
                local_id,
                meter,
                audio,
            },
        );

        Ok(())
    }

    async fn detach(&mut self, key: StreamKey) -> Result<()> {
        let inner = &self.inner;
        let Some(consumer) = inner.receiving.lock().await.consumers.remove(&key) else {
            return Ok(());
        };
        let local_id = consumer.local_id.clone();
        drop(consumer);
        if key.1 == StreamKind::Audio {
            inner.levels.lock().unwrap().remove(&key.0);
        }
        inner.video.lock().unwrap().remove(&key);
        let mut handler = self.sdp.stage()?;
        let offer = handler.stop_receiving(&local_id)?;

        self.pc
            .set_remote_description(parse(&offer, SdpType::Offer)?)
            .await
            .map_err(webrtc)?;

        self.sdp.accepted();
        let answer = self
            .pc
            .create_answer(AnswerOptions::default())
            .await
            .map_err(webrtc)?;

        self.pc
            .set_local_description(answer)
            .await
            .map_err(webrtc)?;

        self.sdp.answered(handler);
        Ok(())
    }
}

/// counts the decoded frames of a remote video track and keeps their size
async fn measure_video(
    track: RtcVideoTrack,
    key: StreamKey,
    generation: Arc<()>,
    video: Arc<Mutex<HashMap<StreamKey, VideoMeter>>>,
) {
    let mut stream = NativeVideoStream::new(track);

    let mut sequence = 0;

    while let Some(frame) = stream.next().await {
        let now = Instant::now();

        sequence += 1;

        // copied before taking the lock, so the lock is only held to swap it in
        let packed = pack_i420(frame.buffer.as_ref(), sequence, now).map(Arc::new);
        let mut video = video.lock().unwrap();
        let Some(meter) = video
            .get_mut(&key)
            .filter(|meter| Arc::ptr_eq(&meter.generation, &generation))
        else {
            break;
        };

        meter.width = frame.buffer.width();
        meter.height = frame.buffer.height();
        meter.frames += 1;
        meter.recent.push_back(now);

        match packed {
            Some(packed) => meter.latest = Some(packed),
            None => meter.unsupported += 1,
        }

        while meter
            .recent
            .front()
            .is_some_and(|at| now.duration_since(*at) > Duration::from_secs(1))
        {
            meter.recent.pop_front();
        }
    }
}

/// decodes the remote track and keeps its latest level; playout to the speakers, when on,
/// happens inside WebRTC's audio device module independently of this
async fn measure(track: RtcAudioTrack, remote_id: i64, levels: Arc<Mutex<HashMap<i64, f32>>>) {
    let mut stream = NativeAudioStream::new(track, SAMPLE_RATE as i32, 1);

    while let Some(frame) = stream.next().await {
        levels.lock().unwrap().insert(remote_id, rms(&frame.data));
    }
}

/// the microphone's level from its power, 0 where the noise gate stops it; `None` without
/// a reading
fn direct_level(power: f32, gate_power: f32) -> Option<f32> {
    if power <= 0.0 {
        None
    } else if power < gate_power {
        Some(0.0)
    } else {
        Some(power.sqrt())
    }
}

/// keeps the level of the send track: WebRTC's own `media-source` audio level, which it
/// measures on what the microphone (or tone) captures, so it works for the device module
/// track as well, which has no sink of its own
async fn measure_mic(inner: Arc<Inner>) {
    let mut interval = tokio::time::interval(MIC_LEVEL_INTERVAL);

    loop {
        interval.tick().await;

        for stats in inner.send_pc.get_stats().await.unwrap_or_default() {
            if let RtcStats::MediaSource(source) = stats
                && source.source.kind == "audio"
                // not a screen share's sound
                && source.source.track_identifier == inner.send_track.id()
            {
                *inner.mic_level.lock().unwrap() = source.audio.audio_level as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Isolation, capture_processor, direct_level};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    #[test]
    fn detector_scores_gate_raw_speech_and_invalid_scores_use_rnnoise() {
        for score in [None, Some(-1.0), Some(f32::NAN), Some(1.1), Some(1.0)] {
            let mut process = super::offline_capture_with_detector(
                Default::default(),
                true,
                false,
                false,
                move |raw| {
                    assert_eq!(raw[0], 256.0);
                    score
                },
            );
            for i in 0..4 {
                let mut block = [256.0; 480];
                process(&mut block);
                assert_eq!(
                    block[479],
                    if score == Some(1.0) && i >= 2 {
                        256.0
                    } else {
                        0.0
                    }
                );
            }
        }
    }

    #[test]
    fn dynamics_leave_the_level_gate_input_unchanged_and_limit_peaks_afterward() {
        let mut process = capture_processor(
            crate::MicrophoneDynamics {
                compressor: true,
                expander: true,
            },
            false,
            Arc::new(AtomicBool::new(false)),
        );
        let mut samples = [32768.0; 480];
        process(0, 48_000, false, false, &mut samples);
        assert_eq!(samples, [32768.0; 480]);
        process(0, 48_000, false, true, &mut samples);
        assert!(samples.iter().all(|s| *s > 0.0 && *s <= 0.98 * 32768.0));
    }

    #[test]
    fn speech_gate_still_rejects_an_impulse_without_suppression() {
        let mut process = capture_processor(
            crate::MicrophoneDynamics::default(),
            true,
            Arc::new(AtomicBool::new(true)),
        );
        let mut samples = [0.0; 480];
        samples[0] = 30000.0;
        for _ in 0..6 {
            process(0, 48_000, false, false, &mut samples);
            assert_eq!(samples, [0.0; 480]);
        }
    }

    #[test]
    fn rnnoise_removes_steady_noise_and_ignores_odd_blocks() {
        removes_steady_noise_and_ignores_odd_blocks(false);
    }

    #[test]
    fn voice_isolation_removes_steady_noise_and_ignores_odd_blocks() {
        removes_steady_noise_and_ignores_odd_blocks(true);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn sharing_sound_keeps_the_microphone_processing() {
        for (echo_cancellation, automatic_gain) in [(true, false), (false, true)] {
            let options = super::screen_audio_options(crate::MicrophoneSettings {
                echo_cancellation,
                automatic_gain,
                ..Default::default()
            });
            assert_eq!(options.echo_cancellation, echo_cancellation);
            assert_eq!(options.auto_gain_control, automatic_gain);
            assert!(!options.noise_suppression);
        }
    }

    #[test]
    fn switching_the_engine_in_a_call_takes_over_after_settling() {
        let run = |start: bool, switch_at: usize| {
            let isolate = Arc::new(AtomicBool::new(start));
            let mut process = capture_processor(
                crate::MicrophoneDynamics::default(),
                false,
                Arc::clone(&isolate),
            );
            (0..60)
                .map(|block| {
                    if block == switch_at {
                        isolate.store(!start, Ordering::Relaxed);
                    }
                    let mut samples: Vec<f32> = (0..480)
                        .map(|sample| {
                            let time = (block * 480 + sample) as f32 / 48_000.0;
                            3_000.0 * (time * 220.0 * std::f32::consts::TAU).sin()
                        })
                        .collect();
                    process(0, 48_000, true, false, &mut samples);
                    samples
                })
                .collect::<Vec<_>>()
        };
        let rnnoise = run(false, usize::MAX);
        let on = run(false, 30);
        let takes_over = 30 + usize::from(Isolation::SETTLE_BLOCKS) - 1;
        assert_eq!(on[..takes_over], rnnoise[..takes_over]);
        assert_ne!(on[takes_over], rnnoise[takes_over]);
        // RNNoise kept running, so it carries on at once
        assert_eq!(run(true, 30)[30..], rnnoise[30..]);
    }

    fn removes_steady_noise_and_ignores_odd_blocks(isolate: bool) {
        let mut denoise = capture_processor(
            crate::MicrophoneDynamics::default(),
            false,
            Arc::new(AtomicBool::new(isolate)),
        );
        // rumble like a fan or traffic, about -22 dBFS: white noise from a fixed linear
        // congruential generator, low-passed. RNNoise keeps over half of plain white
        // noise, whose energy reaches past its 20 kHz top band (PLAN-NOTES)
        let mut seed: u32 = 1;
        let mut last = 0.0f32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let white = (f32::from((seed >> 16) as u16) / 65_535.0 - 0.5) * 6_000.0;
            last = 0.98 * last + 0.16 * white;
            last
        };
        let energy = |samples: &[f32]| samples.iter().map(|sample| sample * sample).sum::<f32>();

        let (mut before, mut after) = (0.0, 0.0);
        for block in 0..200 {
            let mut samples: Vec<f32> = (0..480).map(|_| noise()).collect();
            let sent = energy(&samples);
            denoise(0, 48_000, true, false, &mut samples);
            // after a second, once RNNoise has learned the noise
            if block >= 100 {
                before += sent;
                after += energy(&samples);
            }
        }
        assert!(
            after < before / 10.0,
            "kept {:.1} % of the noise",
            after / before * 100.0
        );

        // a block of the wrong size, or a third channel, passes through untouched
        let mut short = vec![1_000.0; 160];
        denoise(0, 48_000, true, false, &mut short);
        assert!(short.iter().all(|&sample| sample == 1_000.0));
        let mut third = vec![1_000.0; 480];
        denoise(2, 48_000, true, false, &mut third);
        assert!(third.iter().all(|&sample| sample == 1_000.0));
    }

    #[test]
    fn the_direct_level_follows_the_noise_gate() {
        assert_eq!(direct_level(0.0, 0.0), None);
        assert_eq!(direct_level(0.25, 0.0), Some(0.5));
        assert_eq!(direct_level(0.25, 0.5), Some(0.0));
        assert_eq!(direct_level(0.25, 0.1), Some(0.5));
    }
}
