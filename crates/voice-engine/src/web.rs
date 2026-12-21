//! The web engine: the browser's RTCPeerConnection driven by `mediasoup-signaling`.
//!
//! The same shape as the desktop engine: one PeerConnection sends the microphone producer
//! and one receives a consumer per remote speaker, with negotiation on the receiving one
//! serialised behind a lock. Received audio plays through an `<audio>` element per remote
//! user, and its level is measured with a Web Audio `AnalyserNode`. Remote screen
//! tracks stay in browser MediaStreams for display.

use crate::{
    AudioDevice, AudioDevices, AudioInput, AudioOutput, Error, MicrophoneSettings, Result,
    VideoInput, VideoSendOptions, VoiceOptions, mic_codec_options, send_codec,
};
use accordance_api::{
    Session,
    types::{
        JoinVoiceState, JoinedVoice, NewProducer, ProducerClosed, StreamKind, TransportOptions,
        UserLeftVoice, VoiceStateUpdate,
    },
};
use futures::{
    StreamExt,
    future::{AbortHandle, abortable},
    lock::Mutex as AsyncMutex,
};
use js_sys::{Array, Reflect};
use mediasoup_signaling::{CodecOptions, Device, RecvHandler, SendHandler, TransportParameters};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use wasm_bindgen::{JsCast, JsValue, closure::Closure, prelude::wasm_bindgen};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    AnalyserNode, AudioContext, HtmlAudioElement, MediaStream, MediaStreamAudioSourceNode,
    MediaStreamConstraints, MediaStreamTrack, OscillatorNode, RtcPeerConnection, RtcRtpTransceiver,
    RtcRtpTransceiverDirection, RtcRtpTransceiverInit, RtcSdpType, RtcSessionDescriptionInit,
};

/// how often received levels are sampled
const METER_INTERVAL: Duration = Duration::from_millis(50);
const METER_SAMPLES: usize = 1024;

fn webrtc(error: impl Into<JsValue>) -> Error {
    let error = error.into();
    let text = error
        .dyn_ref::<js_sys::Error>()
        .map(|e| String::from(e.message()))
        .or_else(|| error.as_string())
        .unwrap_or_else(|| format!("{error:?}"));

    Error::WebRtc(text)
}

fn json_error(error: impl std::fmt::Display) -> Error {
    Error::WebRtc(error.to_string())
}

/// runs a future on the page's event loop until it ends or the handle aborts it
fn spawn(future: impl Future<Output = ()> + 'static) -> AbortHandle {
    let (future, handle) = abortable(future);

    spawn_local(async move {
        let _ = future.await;
    });

    handle
}

/// the browser's microphones and speakers. Devices are hidden until the page has had
/// microphone permission (join once, then refresh); unnamed ones get a numbered name
pub async fn audio_devices() -> Result<AudioDevices> {
    let devices = web_sys::window()
        .ok_or_else(|| Error::WebRtc("no window".into()))?
        .navigator()
        .media_devices()
        .map_err(webrtc)?;
    let list: Array = wait(devices.enumerate_devices().map_err(webrtc)?).await?;
    let mut found = AudioDevices::default();

    for info in list.iter() {
        let field = |key: &str| {
            Reflect::get(&info, &key.into())
                .ok()
                .and_then(|value| value.as_string())
                .unwrap_or_default()
        };
        let (kind, id, label) = (field("kind"), field("deviceId"), field("label"));
        let list = match kind.as_str() {
            "audioinput" => &mut found.inputs,
            "audiooutput" => &mut found.outputs,
            _ => continue,
        };

        // before mic permission the browser lists a placeholder per kind with no id, which
        // cannot be selected; the default covers it
        if id.is_empty() {
            continue;
        }
        let name = if label.is_empty() {
            format!("Device {}", list.len() + 1)
        } else {
            label
        };

        list.push(AudioDevice { id, name });
    }

    Ok(found)
}

async fn wait<T: JsCast>(promise: js_sys::Promise) -> Result<T> {
    let value = JsFuture::from(promise).await.map_err(webrtc)?;

    value
        .dyn_into()
        .map_err(|value| Error::WebRtc(format!("unexpected value {value:?}")))
}

fn new_peer_connection() -> Result<RtcPeerConnection> {
    RtcPeerConnection::new().map_err(webrtc)
}

fn transport_parameters(options: &TransportOptions) -> Result<TransportParameters> {
    let value = serde_json::to_value(options).map_err(json_error)?;

    Ok(TransportParameters::from_json(&value))
}

fn description(kind: RtcSdpType, sdp: &str) -> RtcSessionDescriptionInit {
    let init = RtcSessionDescriptionInit::new(kind);

    init.set_sdp(sdp);
    init
}

/// the SDP text of what `createOffer`/`createAnswer` resolved to
async fn create(pc: &RtcPeerConnection, offer: bool) -> Result<RtcSessionDescriptionInit> {
    let promise = if offer {
        pc.create_offer()
    } else {
        pc.create_answer()
    };

    let value = JsFuture::from(promise).await.map_err(webrtc)?;

    Ok(value.unchecked_into())
}

fn sdp_of(init: &RtcSessionDescriptionInit) -> String {
    init.get_sdp().unwrap_or_default()
}

async fn set_local(pc: &RtcPeerConnection, init: &RtcSessionDescriptionInit) -> Result<()> {
    JsFuture::from(pc.set_local_description(init))
        .await
        .map_err(webrtc)?;

    Ok(())
}

async fn set_remote(pc: &RtcPeerConnection, init: &RtcSessionDescriptionInit) -> Result<()> {
    JsFuture::from(pc.set_remote_description(init))
        .await
        .map_err(webrtc)?;

    Ok(())
}

fn transceiver_init(
    direction: RtcRtpTransceiverDirection,
    streams: &[&MediaStream],
) -> RtcRtpTransceiverInit {
    let init = RtcRtpTransceiverInit::new();

    init.set_direction(direction);
    init.set_streams(&streams.iter().copied().collect::<Array>());
    init
}

/// an offer from a throwaway PeerConnection with an audio and a video transceiver, which is
/// how mediasoup-client learns what the browser supports (`Chrome111`)
async fn probe(direction: RtcRtpTransceiverDirection) -> Result<String> {
    let pc = new_peer_connection()?;

    pc.add_transceiver_with_str_and_init("audio", &transceiver_init(direction, &[]));

    // a scalability mode, as mediasoup-client sets, brings in the Dependency Descriptor
    // header extension
    let video = transceiver_init(direction, &[]);
    let encoding = js_sys::Object::new();

    // a plain object: web-sys only has `scalabilityMode` behind its unstable APIs flag
    Reflect::set(&encoding, &"scalabilityMode".into(), &"L3T3".into()).map_err(webrtc)?;
    video.set_send_encodings(&Array::of1(&encoding));
    pc.add_transceiver_with_str_and_init("video", &video);

    let offer = create(&pc, true).await;

    pc.close();

    Ok(sdp_of(&offer?))
}

/// the receive and send probe offers, made once per page
async fn probes() -> Result<(String, String)> {
    thread_local! {
        static PROBES: RefCell<Option<(String, String)>> = const { RefCell::new(None) };
    }

    if let Some(probes) = PROBES.with_borrow(Clone::clone) {
        return Ok(probes);
    }

    let probes = (
        probe(RtcRtpTransceiverDirection::Recvonly).await?,
        probe(RtcRtpTransceiverDirection::Sendonly).await?,
    );

    PROBES.set(Some(probes.clone()));

    Ok(probes)
}

fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }

    let sum: f32 = samples.iter().map(|s| s * s).sum();

    (sum / samples.len() as f32).sqrt()
}

struct Consumer {
    local_id: String,
    producer_id: String,
    audio: Option<ReceivedAudio>,
}

struct ReceivedAudio {
    element: HtmlAudioElement,
    playback: Option<ProcessedPlayback>,
    source: MediaStreamAudioSourceNode,
    meter: AbortHandle,
}

impl ReceivedAudio {
    fn set_volume(&self, volume: f64) {
        if let Some(playback) = &self.playback {
            playback.gain.gain().set_value(volume as f32);
        } else {
            self.element.set_volume(volume.min(1.0));
        }
    }
}

impl Drop for ReceivedAudio {
    fn drop(&mut self) {
        self.meter.abort();
        let _ = self.element.pause();
        self.element.set_src_object(None);
        let _ = self.source.disconnect();
        drop(self.playback.take());
    }
}

struct ProcessedPlayback {
    feed: HtmlAudioElement,
    stream: MediaStream,
    gain: web_sys::GainNode,
}

impl Drop for ProcessedPlayback {
    fn drop(&mut self) {
        let _ = self.feed.pause();
        self.feed.set_src_object(None);
        let _ = self.gain.disconnect();
        for track in self.stream.get_audio_tracks().iter() {
            if let Ok(track) = track.dyn_into::<MediaStreamTrack>() {
                track.stop();
            }
        }
    }
}

struct SoundboardPlayback {
    source: web_sys::AudioBufferSourceNode,
    stream: MediaStream,
    element: HtmlAudioElement,
    _ended: Closure<dyn FnMut()>,
}

impl Drop for SoundboardPlayback {
    fn drop(&mut self) {
        let scheduled = self
            .source
            .unchecked_ref::<web_sys::AudioScheduledSourceNode>();
        scheduled.set_onended(None);
        let _ = scheduled.stop();
        let _ = self.source.disconnect();
        let _ = self.element.pause();
        self.element.set_src_object(None);
        if let Ok(track) = first_audio_track(&self.stream) {
            track.stop();
        }
    }
}

struct Receiving {
    pc: RtcPeerConnection,
    handler: RecvHandler,
    consumers: HashMap<(i64, StreamKind), Consumer>,
}

impl Drop for Receiving {
    fn drop(&mut self) {
        self.pc.close();
    }
}

/// the sending transport's negotiation state, kept to add and remove a screen share
struct Sending {
    handler: SendHandler,
    transport_id: String,
    screen: Option<SentScreen>,
}

/// a screen share from `getDisplayMedia`
struct SentScreen {
    track: MediaStreamTrack,
    video_sent: ScreenProducer,
    /// set when the browser ends the capture (its own stop button, a closed window)
    ended: Rc<Cell<bool>>,
    _on_ended: Closure<dyn FnMut()>,
    /// the sound captured with it, when the user shared some
    audio: Option<MediaStreamTrack>,
    _audio_guard: Option<TabAudioGuard>,
    stream_id: String,
    audio_sent: Option<ScreenProducer>,
}

// Stop sharing sound if the captured tab navigates to an Accordance call.
struct TabAudioGuard {
    video: MediaStreamTrack,
    callback: Closure<dyn FnMut()>,
}

impl TabAudioGuard {
    fn new(video: &MediaStreamTrack, audio: &MediaStreamTrack) -> Result<Self> {
        let guard = Self {
            video: Clone::clone(video),
            callback: {
                let video = Clone::clone(video);
                let audio = Clone::clone(audio);
                Closure::new(move || {
                    if !is_external_tab(&video) {
                        audio.stop();
                    }
                })
            },
        };
        video
            .add_event_listener_with_callback(
                "capturehandlechange",
                guard.callback.as_ref().unchecked_ref(),
            )
            .map_err(webrtc)?;
        Ok(guard)
    }
}

impl Drop for TabAudioGuard {
    fn drop(&mut self) {
        let _ = self.video.remove_event_listener_with_callback(
            "capturehandlechange",
            self.callback.as_ref().unchecked_ref(),
        );
    }
}

struct ScreenProducer {
    transceiver: RtcRtpTransceiver,
    mid: String,
    removal: ScreenRemoval,
}

enum ScreenRemoval {
    Sending,
    AnswerPending(String),
    Detached,
}

impl ScreenProducer {
    fn new(transceiver: RtcRtpTransceiver, mid: String) -> Self {
        Self {
            transceiver,
            mid,
            removal: ScreenRemoval::Sending,
        }
    }
}

struct Inner {
    session: Session,
    device: Device,
    output: AudioOutput,
    context: AudioContext,
    send_pc: RtcPeerConnection,
    sending: AsyncMutex<Sending>,
    capture: Rc<AudioCapture>,
    /// feeds the send track into the analyser behind `mic_level`
    mic_source: MediaStreamAudioSourceNode,
    /// the latest level of what is sent; a muted (disabled) track measures silence
    mic_level: Rc<Cell<f32>>,
    mic_input_level: Rc<Cell<f32>>,
    mic_clip: Rc<Cell<bool>>,
    receiving: AsyncMutex<Receiving>,
    /// the latest audio level (RMS, 0 to 1) heard from each remote user
    levels: Rc<RefCell<HashMap<i64, f32>>>,
    screens: RefCell<HashMap<i64, MediaStream>>,
    /// deafened: received audio elements are muted
    sound_muted: Cell<bool>,
    /// whose screen share audio is not played
    muted_shares: RefCell<HashSet<i64>>,
    /// members' voice volumes, 0 to 1 here; absent is 1
    member_volumes: RefCell<HashMap<i64, f32>>,
    /// the speaking Commander, whose voice every other one ducks under
    ducked_for: Cell<Option<i64>>,
    /// the speakers' `deviceId`, for `setSinkId`
    output_device: Option<String>,
    soundboard: RefCell<Option<SoundboardPlayback>>,
}

impl Inner {
    /// effective gain for a member, including the Commander duck
    fn member_volume(&self, user_id: i64) -> f64 {
        let volume = self.member_volumes.borrow().get(&user_id).copied();
        let volume = volume.map_or(1.0, crate::member_volume);

        f64::from(match self.ducked_for.get() {
            Some(commander) if commander != user_id => volume * crate::COMMANDER_DUCK,
            _ => volume,
        })
    }

    /// whether a received audio stream should be heard
    fn plays(&self, user_id: i64, kind: StreamKind) -> bool {
        self.output != AudioOutput::Silent
            && !self.sound_muted.get()
            && !(kind == StreamKind::ScreenAudio && self.muted_shares.borrow().contains(&user_id))
    }
}

/// a joined voice channel; dropping it without [`Voice::leave`] stops the media but does
/// not tell the server
pub struct Voice {
    inner: Rc<Inner>,
    tasks: Vec<AbortHandle>,
}

impl Voice {
    pub fn microphone_muted(&self) -> bool {
        !self.inner.capture.send_track.enabled()
    }

    /// joins `channel_id`, starts sending and starts receiving everyone already there.
    ///
    /// Call it from a user gesture (a click), or the browser may keep audio suspended and
    /// refuse the microphone prompt.
    pub async fn join(session: &Session, channel_id: i64, options: VoiceOptions) -> Result<Self> {
        if let Some(window) = web_sys::window()
            && let Ok(devices) = window.navigator().media_devices()
        {
            mark_call_tab(&window, &devices);
        }

        let context_options = web_sys::AudioContextOptions::new();
        context_options.set_sample_rate(48_000.0);
        let context = AudioContext::new_with_context_options(&context_options)
            .or_else(|_| AudioContext::new())
            .map_err(webrtc)?;

        // a suspended context measures nothing; resuming needs a user gesture, which the
        // join button gives
        let _ = JsFuture::from(context.resume().map_err(webrtc)?).await;

        let capture = match input_track(&context, &options).await {
            Ok(capture) => Rc::new(capture),
            Err(error) => {
                close_audio_context(&context);
                return Err(error);
            }
        };

        capture.send_track.set_enabled(!options.mic_muted);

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
            .await;

        let joined = match joined {
            Ok(joined) => joined,
            Err(error) => {
                capture.stop();
                close_audio_context(&context);
                return Err(error.into());
            }
        };

        let result = match new_peer_connection() {
            Ok(send_pc) => {
                let set_up = Self::set_up(
                    session,
                    channel_id,
                    &options,
                    &joined,
                    context.clone(),
                    Rc::clone(&capture),
                    send_pc.clone(),
                );
                let wait = std::pin::pin!(gloo_timers::future::sleep(crate::SETUP_WAIT));
                let result = match futures::future::select(std::pin::pin!(set_up), wait).await {
                    futures::future::Either::Left((result, _)) => result,
                    futures::future::Either::Right(_) => Err(Error::TimedOut),
                };

                if result.is_err() {
                    send_pc.close();
                }

                result
            }
            Err(error) => Err(error),
        };

        // the server already counts us in, so a failed setup has to leave again
        if result.is_err() {
            capture.stop();
            close_audio_context(&context);

            let leave = std::pin::pin!(session.leave_voice());
            let wait = std::pin::pin!(gloo_timers::future::sleep(crate::ROLLBACK_WAIT));

            match futures::future::select(leave, wait).await {
                futures::future::Either::Left((Ok(_), _)) => {}
                futures::future::Either::Left((Err(error), _)) => {
                    tracing::warn!(%error, "could not leave after a failed join");
                }
                futures::future::Either::Right(_) => {
                    tracing::warn!("leaving after a failed join took too long");
                }
            }
        }

        result
    }

    /// everything after `voice.join`; the caller releases what it passed in on failure
    async fn set_up(
        session: &Session,
        channel_id: i64,
        options: &VoiceOptions,
        joined: &JoinedVoice,
        context: AudioContext,
        capture: Rc<AudioCapture>,
        send_pc: RtcPeerConnection,
    ) -> Result<Self> {
        let (recv_probe, send_probe) = probes().await?;
        let device = Device::load(&joined.router_rtp_capabilities, &recv_probe, &send_probe)?;
        let sending = start_sending(session, &device, &capture.send_track, &send_pc).await?;

        let (mic_source, mic_analyser) = analyse(&context, &capture.send_track)?;
        let mic_level = Rc::new(Cell::new(0.0));
        let mic_clip = Rc::new(Cell::new(false));
        let fallback_clip_meter =
            capture.clip_state.is_none() && options.input == AudioInput::Microphone;
        if fallback_clip_meter {
            // Cover the interval between analyser reads on browsers without the worklet.
            mic_analyser.set_fft_size(4096);
        }

        let raw_meter = capture
            .microphone
            .as_ref()
            .map(|track| analyse(&context, track))
            .transpose()?;
        let mic_input_level = if raw_meter.is_some() {
            Rc::new(Cell::new(0.0))
        } else {
            Rc::clone(&mic_level)
        };

        let consumer_transport = session.create_consumer_transport().await?;
        let receiving = Receiving {
            pc: new_peer_connection()?,
            handler: RecvHandler::new(transport_parameters(&consumer_transport)?),
            consumers: HashMap::new(),
        };

        let inner = Rc::new(Inner {
            session: session.clone(),
            device,
            output: options.output,
            context,
            send_pc,
            sending: AsyncMutex::new(sending),
            capture,
            mic_source,
            mic_level: Rc::clone(&mic_level),
            mic_input_level: Rc::clone(&mic_input_level),
            mic_clip: Rc::clone(&mic_clip),
            receiving: AsyncMutex::new(receiving),
            levels: Rc::new(RefCell::new(HashMap::new())),
            sound_muted: Cell::new(options.sound_muted),
            muted_shares: RefCell::new(HashSet::new()),
            member_volumes: RefCell::new(options.member_volumes.clone()),
            ducked_for: Cell::new(None),
            screens: RefCell::new(HashMap::new()),
            output_device: options.output_device.clone(),
            soundboard: RefCell::new(None),
        });

        // from here on dropping `voice` stops everything
        let mic_meter = spawn(measure(mic_analyser, move |samples| {
            mic_level.set(rms(&samples[samples.len().saturating_sub(METER_SAMPLES)..]));
            if fallback_clip_meter && samples.iter().any(|sample| sample.abs() >= 0.9999) {
                mic_clip.set(true);
            }
        }));
        let mut voice = Self {
            inner: Rc::clone(&inner),
            tasks: vec![mic_meter],
        };

        if let Some((source, analyser)) = raw_meter {
            voice.tasks.push(spawn(async move {
                let _source = source;
                measure(analyser, move |samples| mic_input_level.set(rms(samples))).await;
            }));
        }

        // channel scoped, so opened after voice.join, and before reading who already
        // produces so nothing slips between the two
        let new_producers = session.on_new_producer()?;
        let closed_producers = session.on_producer_closed()?;
        // leaving closes the leaver's consumers on the server without a producer closed
        // event, so the React client also drops everyone a leave event names; not channel
        // scoped, hence the channel check
        let leaves = session.on_user_leave_voice()?;
        crate::wait_for_voice_events(&new_producers, &closed_producers, &leaves).await?;

        let existing = session.get_producers().await?;

        for remote_id in existing.remote_audio_ids {
            consume(&inner, remote_id, StreamKind::Audio).await?;
        }

        let receive_screens = options.receive_video || options.receive_screens;
        if receive_screens {
            for remote_id in existing.remote_screen_ids {
                if let Err(error) = consume(&inner, remote_id, StreamKind::Screen).await {
                    tracing::warn!(%error, remote_id, "could not consume screen share");
                }
            }

            for remote_id in existing.remote_screen_audio_ids {
                if let Err(error) = consume(&inner, remote_id, StreamKind::ScreenAudio).await {
                    tracing::warn!(%error, remote_id, "could not consume screen share audio");
                }
            }
        }

        let wanted = move |kind| {
            kind == StreamKind::Audio
                || (receive_screens && matches!(kind, StreamKind::Screen | StreamKind::ScreenAudio))
        };

        enum Event {
            New(Option<NewProducer>),
            Closed(Option<ProducerClosed>),
            Left(Option<UserLeftVoice>),
        }

        let new = new_producers
            .map(|reply| Event::New(reply.ok().and_then(|v| serde_json::from_value(v).ok())));
        let closed = closed_producers
            .map(|reply| Event::Closed(reply.ok().and_then(|v| serde_json::from_value(v).ok())));
        let left = leaves
            .map(|reply| Event::Left(reply.ok().and_then(|v| serde_json::from_value(v).ok())));
        let mut events = futures::stream::select(futures::stream::select(new, closed), left);
        let weak = Rc::downgrade(&inner);
        let own_user_id = options.own_user_id;

        let task = spawn(async move {
            while let Some(event) = events.next().await {
                let Some(inner) = weak.upgrade() else { break };

                match event {
                    Event::New(Some(event))
                        if event.channel_id == channel_id
                            && wanted(event.kind)
                            && Some(event.remote_id) != own_user_id =>
                    {
                        if let Err(error) = consume(&inner, event.remote_id, event.kind).await {
                            tracing::warn!(%error, remote_id = event.remote_id, "could not consume");
                        }
                    }
                    Event::Closed(Some(event))
                        if event.channel_id == channel_id && wanted(event.kind) =>
                    {
                        if let Err(error) = refresh_remote_streams(
                            &inner,
                            event.remote_id,
                            Some(event.kind),
                            Some(&event.producer_id),
                            &wanted,
                        )
                        .await
                        {
                            tracing::warn!(%error, remote_id = event.remote_id, "could not refresh streams after producer close");
                        }
                    }
                    Event::Left(Some(event))
                        if event.channel_id == channel_id && Some(event.user_id) != own_user_id =>
                    {
                        if let Err(error) =
                            refresh_remote_streams(&inner, event.user_id, None, None, &wanted).await
                        {
                            tracing::warn!(%error, remote_id = event.user_id, "could not refresh streams after leave");
                        }
                    }
                    _ => {}
                }
            }
        });

        voice.tasks.push(task);

        connected(&inner.send_pc).await?;

        Ok(voice)
    }

    /// the latest audio level (RMS, 0 to 1) heard from each remote user in the channel
    pub fn levels(&self) -> HashMap<i64, f32> {
        self.inner.levels.borrow().clone()
    }

    /// The native frame statistics API is empty on web. Use `screen_streams` for playback.
    pub fn video(&self) -> Vec<crate::RemoteVideo> {
        Vec::new()
    }

    /// Browser-native remote screen shares. The UI attaches these to video elements.
    pub fn screen_streams(&self) -> Vec<(i64, MediaStream)> {
        let mut screens: Vec<_> = self
            .inner
            .screens
            .borrow()
            .iter()
            // MediaStream::clone() creates a new browser stream and new tracks.
            .map(|(&user, stream)| (user, Clone::clone(stream)))
            .collect();
        screens.sort_unstable_by_key(|(user, _)| *user);
        screens
    }

    /// the latest level (RMS, 0 to 1) of what this client sends; 0 while muted
    pub fn microphone_input_level(&self) -> f32 {
        if self.inner.capture.send_track.enabled() {
            self.inner.mic_input_level.get()
        } else {
            0.0
        }
    }

    /// Takes the local peak flag recorded before Accordance's microphone effects.
    pub fn take_microphone_clip(&self) -> bool {
        let clipped = self
            .inner
            .capture
            .clip_state
            .as_ref()
            .map_or_else(|| self.inner.mic_clip.replace(false), take_microphone_clip);
        self.inner.capture.send_track.enabled() && clipped
    }

    pub fn microphone_processing_notice(&self) -> Option<&'static str> {
        self.inner.capture.processing_notice
    }

    pub fn set_microphone_gate(&self, settings: MicrophoneSettings) {
        if let Some(denoise) = &self.inner.capture.denoise {
            denoise.set_value(f32::from(settings.voice_isolation));
        }
        if let Some(threshold) = &self.inner.capture.gate_threshold {
            threshold.set_value(settings.level_gate_power());
        }
    }

    pub fn mic_level(&self) -> f32 {
        self.inner.mic_level.get()
    }

    /// An allowlisted report without user names, source titles or network addresses.
    pub async fn screen_share_diagnostics(&self) -> String {
        let send_mid = self
            .inner
            .sending
            .lock()
            .await
            .screen
            .as_ref()
            .map(|screen| screen.video_sent.mid.clone());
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
            lines.push("Capture and encoder: browser WebRTC".into());
            let reports = stats(&self.inner.send_pc).await;
            for report in &reports {
                if field_str(report, "type").as_deref() != Some("outbound-rtp")
                    || field_str(report, "mid").as_deref() != Some(mid.as_str())
                    || field_str(report, "kind").as_deref() != Some("video")
                {
                    continue;
                }
                let field = |key| report_number(report, key);
                let codec = field_str(report, "codecId")
                    .and_then(|id| {
                        reports
                            .iter()
                            .find(|entry| field_str(entry, "id").as_ref() == Some(&id))
                            .and_then(|entry| field_str(entry, "mimeType"))
                    })
                    .unwrap_or_else(|| "codec unreported".into());
                let encoder = field_str(report, "encoderImplementation")
                    .unwrap_or_else(|| "unreported".into());
                lines.push(format!(
                    "Sent: {}×{}, {} fps, {} encoded / {} sent (total), {codec}, {}",
                    field("frameWidth"),
                    field("frameHeight"),
                    field("framesPerSecond"),
                    field("framesEncoded"),
                    field("framesSent"),
                    encoder
                ));
                if let Some(source_id) = field_str(report, "mediaSourceId")
                    && let Some(source) = reports
                        .iter()
                        .find(|entry| field_str(entry, "id").as_ref() == Some(&source_id))
                {
                    lines.push(format!(
                        "Capture: {}×{}, {} fps",
                        report_number(source, "width"),
                        report_number(source, "height"),
                        report_number(source, "framesPerSecond")
                    ));
                }
                if let Some(remote_id) = field_str(report, "remoteId")
                    && let Some(remote) = reports
                        .iter()
                        .find(|entry| field_str(entry, "id").as_ref() == Some(&remote_id))
                {
                    lines.push(format!(
                        "Uplink: {} packets lost (total), {} ms RTP round trip",
                        report_number(remote, "packetsLost"),
                        report_millis(remote, "roundTripTime")
                    ));
                }
            }
        }
        if !receive_mids.is_empty() {
            for report in stats(&receive_pc).await {
                if field_str(&report, "type").as_deref() != Some("inbound-rtp")
                    || field_str(&report, "kind").as_deref() != Some("video")
                    || !field_str(&report, "mid").is_some_and(|mid| receive_mids.contains(&mid))
                {
                    continue;
                }
                let field = |key| report_number(&report, key);
                lines.push(format!(
                    "Received: {}×{}, {} fps, {} received / {} decoded / {} dropped frames, {} lost packets (totals), {} ms jitter",
                    field("frameWidth"), field("frameHeight"), field("framesPerSecond"),
                    field("framesReceived"), field("framesDecoded"), field("framesDropped"), field("packetsLost"),
                    report_millis(&report, "jitter"),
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
            .map(|((id, kind), c)| format!("{id}/{kind:?}@mid{}", c.local_id))
            .collect();

        consumers.sort();

        let mut rtp = Vec::new();

        for report in stats(&self.inner.send_pc).await {
            if field_str(&report, "type").as_deref() == Some("outbound-rtp") {
                rtp.push(format!(
                    "sent {} packets",
                    field_f64(&report, "packetsSent")
                ));
            }
        }

        for report in stats(&receiving.pc).await {
            if field_str(&report, "type").as_deref() == Some("inbound-rtp") {
                rtp.push(format!(
                    "received {} packets, {} samples decoded, audio level {:.3}",
                    field_f64(&report, "packetsReceived"),
                    field_f64(&report, "totalSamplesReceived"),
                    field_f64(&report, "audioLevel"),
                ));
            }
        }

        format!(
            "audio context {:?}, send {:?}/{:?}, receive {:?}/{:?}, consumers [{}], {}",
            self.inner.context.state(),
            self.inner.send_pc.connection_state(),
            self.inner.send_pc.ice_connection_state(),
            receiving.pc.connection_state(),
            receiving.pc.ice_connection_state(),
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
        self.inner.sound_muted.get()
    }

    pub fn play_soundboard(&self, clip: accordance_api::types::SoundboardClip) -> Result<()> {
        let inner = &self.inner;
        if inner.sound_muted.get() || inner.output == AudioOutput::Silent {
            return Ok(());
        }

        const RATE: u32 = 48_000;
        let samples: Vec<_> = (0..(RATE as f32 * crate::soundboard::SECONDS) as u32)
            .map(|sample| crate::soundboard::sample(clip, sample as f32 / RATE as f32))
            .collect();
        self.play_soundboard_samples(&samples)
    }

    pub fn play_recorded_soundboard(&self, samples: Arc<[i16]>) -> Result<()> {
        if self.is_deafened() || self.inner.output == AudioOutput::Silent {
            return Ok(());
        }
        let samples: Vec<_> = samples
            .iter()
            .copied()
            .map(|sample| f32::from(sample) / 32768.0)
            .collect();
        self.play_soundboard_samples(&samples)
    }

    fn play_soundboard_samples(&self, samples: &[f32]) -> Result<()> {
        const RATE: u32 = 48_000;
        let inner = &self.inner;
        let buffer = inner
            .context
            .create_buffer(1, samples.len() as u32, RATE as f32)
            .map_err(webrtc)?;
        buffer.copy_to_channel(samples, 0).map_err(webrtc)?;
        let source = inner.context.create_buffer_source().map_err(webrtc)?;
        source.set_buffer(Some(&buffer));

        let destination = inner
            .context
            .create_media_stream_destination()
            .map_err(webrtc)?;
        source
            .connect_with_audio_node(&destination)
            .map_err(webrtc)?;
        let element = HtmlAudioElement::new().map_err(webrtc)?;
        let stream = destination.stream();
        let track = first_audio_track(&stream)?;
        let ended = {
            let element = element.clone();
            Closure::<dyn FnMut()>::new(move || {
                track.stop();
                let _ = element.pause();
                element.set_src_object(None);
            })
        };
        source
            .unchecked_ref::<web_sys::AudioScheduledSourceNode>()
            .set_onended(Some(ended.as_ref().unchecked_ref()));
        let playback = SoundboardPlayback {
            source,
            stream,
            element,
            _ended: ended,
        };
        playback.element.set_src_object(Some(&playback.stream));
        set_output_device(&playback.element, inner.output_device.as_deref());
        start_audio(&playback.element);
        playback.source.start().map_err(webrtc)?;
        *inner.soundboard.borrow_mut() = Some(playback);
        Ok(())
    }

    /// applies a mute and deafen change locally, then tells the server in one update.
    /// Deafening mutes every received audio element, as the React client does
    pub async fn set_state(&self, update: VoiceStateUpdate) -> Result<()> {
        if let Some(muted) = update.mic_muted {
            self.inner.capture.send_track.set_enabled(!muted);
        }

        if let Some(muted) = update.sound_muted {
            self.inner.sound_muted.set(muted);
            if muted {
                self.inner.soundboard.borrow_mut().take();
            }

            let receiving = self.inner.receiving.lock().await;

            for ((user_id, kind), consumer) in &receiving.consumers {
                if let Some(audio) = &consumer.audio {
                    audio.element.set_muted(!self.inner.plays(*user_id, *kind));
                }
            }
        }

        self.inner.session.update_voice_state(update).await?;

        Ok(())
    }

    /// starts a screen share through the browser's picker. Only `Screen` from the screen
    /// is supported on the web for now; the size and frame rate are what the browser is
    /// asked for, which it may lower
    pub async fn send_video(&self, options: VideoSendOptions) -> Result<()> {
        if options.kind != StreamKind::Screen || options.input != VideoInput::Screen {
            return Err(Error::WebRtc(
                "only screen sharing is supported in the browser so far".into(),
            ));
        }

        send_screen(&self.inner, &options).await
    }

    /// stops sending `kind`; a no-op when it is not being sent
    pub async fn stop_video(&self, kind: StreamKind) -> Result<()> {
        if kind != StreamKind::Screen {
            return Ok(());
        }

        stop_screen(&self.inner).await
    }

    /// starts sending the sound the browser captured with the screen share; `false` when
    /// the user shared none
    pub async fn send_screen_audio(&self) -> Result<bool> {
        send_screen_audio(&self.inner).await
    }

    /// mutes or unmutes the sound of this client's own screen share
    pub async fn set_screen_audio_muted(&self, muted: bool) {
        let sending = self.inner.sending.lock().await;

        if let Some(audio) = sending.screen.as_ref().and_then(|s| s.audio.as_ref()) {
            audio.set_enabled(!muted);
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

    /// whether [`Voice::set_share_muted`] silenced this user's share
    pub fn share_muted(&self, user_id: i64) -> bool {
        self.inner.muted_shares.borrow().contains(&user_id)
    }

    /// Changes the local gain for a member (1 unchanged, 0 silent).
    pub async fn set_member_volume(&self, user_id: i64, volume: f32) {
        self.inner
            .member_volumes
            .borrow_mut()
            .insert(user_id, crate::member_volume(volume));

        let receiving = self.inner.receiving.lock().await;

        if let Some(audio) = receiving
            .consumers
            .get(&(user_id, StreamKind::Audio))
            .and_then(|consumer| consumer.audio.as_ref())
        {
            audio.set_volume(self.inner.member_volume(user_id));
        }
    }

    /// while `commander` speaks, every other voice plays at [`crate::COMMANDER_DUCK`] of
    /// its volume; `None` restores them. For this client only
    pub async fn set_ducked_for(&self, commander: Option<i64>) {
        if self.inner.ducked_for.replace(commander) == commander {
            return;
        }

        let receiving = self.inner.receiving.lock().await;

        for (&(user_id, kind), consumer) in &receiving.consumers {
            if kind == StreamKind::Audio
                && let Some(audio) = consumer.audio.as_ref()
            {
                audio.set_volume(self.inner.member_volume(user_id));
            }
        }
    }

    /// plays or silences a remote screen share's sound, for this client only and until
    /// it leaves the channel
    pub async fn set_share_muted(&self, user_id: i64, muted: bool) {
        if muted {
            self.inner.muted_shares.borrow_mut().insert(user_id);
        } else {
            self.inner.muted_shares.borrow_mut().remove(&user_id);
        }

        let kind = StreamKind::ScreenAudio;
        let receiving = self.inner.receiving.lock().await;

        if let Some(audio) = receiving
            .consumers
            .get(&(user_id, kind))
            .and_then(|consumer| consumer.audio.as_ref())
        {
            audio.element.set_muted(!self.inner.plays(user_id, kind));
        }
    }

    /// the video kinds being sent whose capture is still running; a share the browser
    /// ended (its own stop button) drops out. Call [`Voice::stop_video`] to clean up
    pub async fn video_sending(&self) -> Vec<StreamKind> {
        let sending = self.inner.sending.lock().await;

        sending
            .screen
            .as_ref()
            .filter(|screen| !screen.ended.get())
            .map(|_| StreamKind::Screen)
            .into_iter()
            .collect()
    }

    /// why sent video stopped; the browser does not say, so this is always empty
    pub fn video_errors(&self) -> Vec<String> {
        Vec::new()
    }

    /// leaves the channel: tells the server, then stops all media
    pub async fn leave(mut self) -> Result<()> {
        let result = self.inner.session.leave_voice().await;

        self.stop();

        Ok(result?)
    }

    fn stop(&mut self) {
        for task in self.tasks.drain(..) {
            task.abort();
        }

        // the browser's sharing indicator goes away with the capture
        if let Some(mut sending) = self.inner.sending.try_lock()
            && let Some(screen) = sending.screen.take()
        {
            screen.track.set_onended(None);
            screen.track.stop();
            if let Some(audio) = &screen.audio {
                audio.stop();
            }
        }

        if let Some(mut receiving) = self.inner.receiving.try_lock() {
            receiving.consumers.clear();
            receiving.pc.close();
        }

        self.inner.soundboard.borrow_mut().take();
        self.inner.screens.borrow_mut().clear();
        self.inner.levels.borrow_mut().clear();

        let _ = self.inner.mic_source.disconnect();

        self.inner.capture.stop();
        self.inner.send_pc.close();

        close_audio_context(&self.inner.context);
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        self.stop();
    }
}

fn close_audio_context(context: &AudioContext) {
    if context.state() != web_sys::AudioContextState::Closed
        && let Ok(closing) = context.close()
    {
        spawn_local(async move {
            let _ = JsFuture::from(closing).await;
        });
    }
}

struct AudioCapture {
    send_track: MediaStreamTrack,
    /// The original microphone track when the noise gate supplies the send track.
    microphone: Option<MediaStreamTrack>,
    gate_threshold: Option<web_sys::AudioParam>,
    denoise: Option<web_sys::AudioParam>,
    processing_notice: Option<&'static str>,
    clip_state: Option<JsValue>,
    tone: Option<OscillatorNode>,
}

impl AudioCapture {
    fn stop(&self) {
        if let Some(tone) = &self.tone {
            let _ = tone.stop();
        }
        if let Some(microphone) = &self.microphone {
            microphone.stop();
        }
        self.send_track.stop();
    }
}

impl Drop for AudioCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

#[wasm_bindgen(module = "/src/noise_gate.js")]
extern "C" {
    #[wasm_bindgen(js_name = supportsNoiseGate)]
    fn supports_noise_gate() -> bool;

    #[wasm_bindgen(js_name = takeMicrophoneClip)]
    fn take_microphone_clip(clip: &JsValue) -> bool;

    #[wasm_bindgen(js_name = connectPlayback, catch)]
    fn connect_playback(
        context: &AudioContext,
        source: &MediaStreamAudioSourceNode,
    ) -> std::result::Result<Array, JsValue>;

    #[wasm_bindgen(js_name = prepareMicrophone, catch)]
    async fn prepare_microphone(
        context: &AudioContext,
        threshold: f32,
        denoise: bool,
        speech_gate: bool,
        compressor: bool,
        expander: bool,
        wasm: &[u8],
    ) -> std::result::Result<Array, JsValue>;

    #[wasm_bindgen(js_name = connectMicrophone, catch)]
    fn connect_microphone(
        context: &AudioContext,
        stream: &MediaStream,
        gate: &JsValue,
    ) -> std::result::Result<Array, JsValue>;
}

fn media_devices() -> Result<web_sys::MediaDevices> {
    web_sys::window()
        .ok_or_else(|| Error::WebRtc("no window".into()))?
        .navigator()
        .media_devices()
        .map_err(webrtc)
}

fn supports_constraint(devices: &web_sys::MediaDevices, name: &str) -> bool {
    Reflect::get(devices.get_supported_constraints().as_ref(), &name.into())
        .ok()
        .and_then(|value| value.as_bool())
        .unwrap_or(false)
}

pub fn microphone_controls() -> MicrophoneSettings {
    let devices = media_devices().ok();
    let supports = |name| {
        devices
            .as_ref()
            .is_some_and(|d| supports_constraint(d, name))
    };
    MicrophoneSettings {
        noise_gate: devices.is_some() && supports_noise_gate(),
        speech_gate: devices.is_some() && supports_noise_gate(),
        automatic_gain: supports("autoGainControl"),
        echo_cancellation: supports("echoCancellation"),
        voice_isolation: supports_noise_gate()
            || supports("voiceIsolation")
            || supports("noiseSuppression"),
        enhanced_isolation: false,
        ..MicrophoneSettings::default()
    }
}

/// Capture and process the microphone, or generate a tone for checks without a microphone.
async fn input_track(context: &AudioContext, options: &VoiceOptions) -> Result<AudioCapture> {
    match options.input {
        AudioInput::Microphone => {
            let settings = options.microphone;
            let devices = media_devices()?;
            const RNNOISE: &[u8] = include_bytes!(concat!(
                env!("OUT_DIR"),
                "/wasm32-unknown-unknown/release/rnnoise_worklet.wasm"
            ));
            let gate = if supports_noise_gate() {
                match prepare_microphone(
                    context,
                    settings.level_gate_power(),
                    settings.voice_isolation,
                    settings.speech_gate,
                    options.microphone_dynamics.compressor,
                    options.microphone_dynamics.expander,
                    RNNOISE,
                )
                .await
                {
                    Ok(gate) => Some(gate),
                    Err(error) if settings.noise_gate => return Err(webrtc(error)),
                    Err(_) => None,
                }
            } else {
                None
            };
            let rnnoise = gate.as_ref().is_some_and(|gate| gate.get(1).is_truthy());
            let browser_noise = supports_constraint(&devices, "noiseSuppression");
            let browser_isolation = supports_constraint(&devices, "voiceIsolation");
            let fallback = !rnnoise && settings.voice_isolation;
            let processing_notice = if !rnnoise && settings.speech_gate {
                Some("The speech-aware gate is unavailable in this call.")
            } else if fallback && (browser_noise || browser_isolation) {
                Some("Using browser noise suppression. Changes apply on the next join.")
            } else if fallback {
                Some("Noise cancellation is unavailable in this call.")
            } else {
                None
            };
            let audio = js_sys::Object::new();

            for (key, value) in [
                ("echoCancellation", settings.echo_cancellation),
                ("noiseSuppression", fallback && browser_noise),
                ("autoGainControl", settings.automatic_gain),
            ] {
                Reflect::set(&audio, &key.into(), &value.into()).map_err(webrtc)?;
            }
            if browser_isolation {
                Reflect::set(
                    &audio,
                    &"voiceIsolation".into(),
                    &(fallback && !browser_noise).into(),
                )
                .map_err(webrtc)?;
            }
            Reflect::set(&audio, &"channelCount".into(), &1.into()).map_err(webrtc)?;

            // An explicit microphone must not resolve to a different input.
            if let Some(device) = &options.input_device {
                let selected = js_sys::Object::new();
                Reflect::set(&selected, &"exact".into(), &device.as_str().into())
                    .map_err(webrtc)?;
                Reflect::set(&audio, &"deviceId".into(), &selected).map_err(webrtc)?;
            }

            let constraints = MediaStreamConstraints::new();
            constraints.set_audio(&audio);
            let request = devices
                .get_user_media_with_constraints(&constraints)
                .map_err(webrtc)?;
            let stream: MediaStream = JsFuture::from(request)
                .await
                .map_err(|error| {
                    let name = Reflect::get(&error, &"name".into())
                        .ok()
                        .and_then(|value| value.as_string());
                    if options.input_device.is_some()
                        && matches!(name.as_deref(), Some("OverconstrainedError" | "NotFoundError"))
                    {
                        Error::WebRtc(
                            "Selected microphone not found or unavailable. Choose a device in Voice devices."
                                .into(),
                        )
                    } else {
                        webrtc(error)
                    }
                })?
                .dyn_into()
                .map_err(webrtc)?;
            let mut capture = AudioCapture {
                send_track: first_audio_track(&stream)?,
                microphone: None,
                gate_threshold: None,
                denoise: None,
                clip_state: None,
                processing_notice,
                tone: None,
            };
            if let Some(gate) = gate {
                let connected =
                    connect_microphone(context, &stream, &gate.get(0)).map_err(webrtc)?;
                let track = connected
                    .get(0)
                    .dyn_into::<MediaStreamTrack>()
                    .map_err(webrtc)?;
                capture.gate_threshold = Some(connected.get(1).dyn_into().map_err(webrtc)?);
                if rnnoise {
                    capture.denoise = Some(connected.get(2).dyn_into().map_err(webrtc)?);
                }
                capture.clip_state = Some(connected.get(3));
                capture.microphone = Some(std::mem::replace(&mut capture.send_track, track));
            }
            Ok(capture)
        }
        AudioInput::Tone { frequency_hz } => {
            let oscillator = context.create_oscillator().map_err(webrtc)?;
            let gain = context.create_gain().map_err(webrtc)?;
            let destination = context.create_media_stream_destination().map_err(webrtc)?;

            oscillator.frequency().set_value(frequency_hz);
            // the same amplitude as the desktop tone
            gain.gain().set_value(0.3);
            oscillator.connect_with_audio_node(&gain).map_err(webrtc)?;
            gain.connect_with_audio_node(&destination).map_err(webrtc)?;
            oscillator.start().map_err(webrtc)?;

            Ok(AudioCapture {
                send_track: first_audio_track(&destination.stream())?,
                microphone: None,
                gate_threshold: None,
                denoise: None,
                clip_state: None,
                processing_notice: None,
                tone: Some(oscillator),
            })
        }
    }
}

fn first_audio_track(stream: &MediaStream) -> Result<MediaStreamTrack> {
    stream
        .get_audio_tracks()
        .get(0)
        .dyn_into()
        .map_err(|_| Error::WebRtc("the stream has no audio track".into()))
}

/// waits until media can flow: a join is not done just because signaling worked
async fn connected(pc: &RtcPeerConnection) -> Result<()> {
    const POLL: Duration = Duration::from_millis(50);
    let mut left = crate::CONNECT_WAIT;

    loop {
        match pc.connection_state() {
            web_sys::RtcPeerConnectionState::Connected => return Ok(()),
            web_sys::RtcPeerConnectionState::Failed | web_sys::RtcPeerConnectionState::Closed => {
                break;
            }
            _ if left.is_zero() => break,
            _ => {
                gloo_timers::future::sleep(POLL).await;
                left = left.saturating_sub(POLL);
            }
        }
    }

    Err(Error::Unreachable)
}

/// the send side of `Chrome111.send()` for one audio track, then `produce`
async fn start_sending(
    session: &Session,
    device: &Device,
    track: &MediaStreamTrack,
    pc: &RtcPeerConnection,
) -> Result<Sending> {
    let transport = session.create_producer_transport().await?;
    let mut handler = SendHandler::new(transport_parameters(&transport)?);

    let stream = MediaStream::new_with_tracks(&Array::of1(track)).map_err(webrtc)?;
    let transceiver = pc.add_transceiver_with_media_stream_track_and_init(
        track,
        &transceiver_init(RtcRtpTransceiverDirection::Sendonly, &[&stream]),
    );

    let offer = create(pc, true).await?;
    let prepared = handler.prepare_send(device, "audio", &sdp_of(&offer))?;

    if let Some(dtls) = &prepared.dtls_parameters {
        session.connect_producer_transport(dtls.clone()).await?;
    }

    set_local(pc, &offer).await?;

    let mid = transceiver
        .mid()
        .ok_or_else(|| Error::WebRtc("the send transceiver has no mid".into()))?;
    let local_sdp = pc
        .local_description()
        .map(|description| description.sdp())
        .unwrap_or_else(|| sdp_of(&offer));

    let completed = handler.complete_send(
        prepared,
        &local_sdp,
        &mid,
        &stream.id(),
        &track.id(),
        Some(&mic_codec_options()),
    )?;

    set_remote(pc, &description(RtcSdpType::Answer, &completed.answer_sdp)).await?;

    session
        .produce(&transport.id, StreamKind::Audio, completed.rtp_parameters)
        .await?;

    Ok(Sending {
        handler,
        transport_id: transport.id.clone(),
        screen: None,
    })
}

/// `{ ideal: value }`, a constraint the browser may adjust
fn ideal(value: u32) -> Result<JsValue> {
    let object = js_sys::Object::new();

    Reflect::set(&object, &"ideal".into(), &value.into()).map_err(webrtc)?;
    Ok(object.into())
}

/// the React client's screen share: `getDisplayMedia` for the size and frame rate asked
/// for, a `detail` content hint so text stays sharp, and the bitrate as codec options
async fn send_screen(inner: &Inner, options: &VideoSendOptions) -> Result<()> {
    let mut sending = inner.sending.lock().await;

    if sending.screen.is_some() {
        return Err(Error::WebRtc("already sending Screen".into()));
    }

    let codec = match &options.codec {
        Some(mime_type) => Some(send_codec(&inner.device, mime_type)?),
        None => None,
    };
    let video = js_sys::Object::new();

    Reflect::set(&video, &"width".into(), &ideal(options.width)?).map_err(webrtc)?;
    Reflect::set(&video, &"height".into(), &ideal(options.height)?).map_err(webrtc)?;
    Reflect::set(&video, &"frameRate".into(), &ideal(options.fps)?).map_err(webrtc)?;

    let constraints = js_sys::Object::new();

    Reflect::set(&constraints, &"video".into(), &video).map_err(webrtc)?;
    Reflect::set(
        &constraints,
        &"audio".into(),
        &share_audio_constraints(options.audio)?,
    )
    .map_err(webrtc)?;

    for hint in [
        "systemAudio",
        "windowAudio",
        "selfBrowserSurface",
        "surfaceSwitching",
    ] {
        Reflect::set(&constraints, &hint.into(), &"exclude".into()).map_err(webrtc)?;
    }

    let window = web_sys::window().ok_or_else(|| Error::WebRtc("no window".into()))?;
    let devices = window.navigator().media_devices().map_err(webrtc)?;
    let can_identify_own_tab = mark_call_tab(&window, &devices);
    let get_display_media = Reflect::get(&devices, &"getDisplayMedia".into())
        .ok()
        .and_then(|value| value.dyn_into::<js_sys::Function>().ok())
        .ok_or_else(|| Error::WebRtc("this browser cannot share the screen".into()))?;
    let promise = get_display_media
        .call1(&devices, &constraints)
        .map_err(webrtc)?;
    let stream: MediaStream = wait(promise.unchecked_into()).await?;
    let track: MediaStreamTrack = stream
        .get_video_tracks()
        .get(0)
        .dyn_into()
        .map_err(|_| Error::WebRtc("the screen share has no video".into()))?;
    // Whole-desktop and window tracks may include call playback. The picker
    // hints are advisory, so verify the returned source before sending sound.
    let audio: Option<MediaStreamTrack> = stream.get_audio_tracks().get(0).dyn_into().ok();
    let (audio, audio_guard) = if let Some(audio) = audio {
        if options.audio
            && can_identify_own_tab
            && is_external_tab(&track)
            && let Ok(guard) = TabAudioGuard::new(&track, &audio)
        {
            (Some(audio), Some(guard))
        } else {
            audio.stop();
            (None, None)
        }
    } else {
        (None, None)
    };

    // Chrome scales and drops frames for "motion" and keeps detail for text otherwise
    let _ = Reflect::set(&track, &"contentHint".into(), &"detail".into());

    let ended = Rc::new(Cell::new(false));
    let on_ended = {
        let ended = Rc::clone(&ended);

        Closure::<dyn FnMut()>::new(move || ended.set(true))
    };

    track.set_onended(Some(on_ended.as_ref().unchecked_ref()));

    let result = async {
        let init = transceiver_init(RtcRtpTransceiverDirection::Sendonly, &[&stream]);
        let encoding = js_sys::Object::new();

        if let Some(bitrate) = options.max_bitrate_bps {
            Reflect::set(&encoding, &"maxBitrate".into(), &(bitrate as f64).into())
                .map_err(webrtc)?;
        }

        Reflect::set(&encoding, &"maxFramerate".into(), &options.fps.into()).map_err(webrtc)?;
        Reflect::set(&init, &"sendEncodings".into(), &Array::of1(&encoding)).map_err(webrtc)?;

        let transceiver = inner
            .send_pc
            .add_transceiver_with_media_stream_track_and_init(&track, &init);
        let offer = create(&inner.send_pc, true).await?;
        let prepared = sending.handler.prepare_send_with_codec(
            &inner.device,
            "video",
            &sdp_of(&offer),
            codec.as_ref(),
        )?;

        if let Some(dtls) = &prepared.dtls_parameters {
            inner
                .session
                .connect_producer_transport(dtls.clone())
                .await?;
        }

        set_local(&inner.send_pc, &offer).await?;

        let mid = transceiver
            .mid()
            .ok_or_else(|| Error::WebRtc("the screen transceiver has no mid".into()))?;
        let local_sdp = inner
            .send_pc
            .local_description()
            .map(|description| description.sdp())
            .unwrap_or_else(|| sdp_of(&offer));
        let kbps = options
            .max_bitrate_bps
            .map_or(6000, |bps| (bps / 1000) as u32);
        let codec_options = CodecOptions {
            video_google_start_bitrate: Some(kbps.min(2000)),
            video_google_max_bitrate: Some(kbps),
            video_google_min_bitrate: Some(kbps.min(200)),
            ..CodecOptions::default()
        };
        let completed = sending.handler.complete_send(
            prepared,
            &local_sdp,
            &mid,
            &stream.id(),
            &track.id(),
            Some(&codec_options),
        )?;

        set_remote(
            &inner.send_pc,
            &description(RtcSdpType::Answer, &completed.answer_sdp),
        )
        .await?;
        inner
            .session
            .produce(
                &sending.transport_id,
                StreamKind::Screen,
                completed.rtp_parameters,
            )
            .await?;

        Ok::<_, Error>((transceiver, mid))
    }
    .await;

    match result {
        Ok((transceiver, mid)) => {
            sending.screen = Some(SentScreen {
                track,
                video_sent: ScreenProducer::new(transceiver, mid),
                ended,
                _on_ended: on_ended,
                audio,
                _audio_guard: audio_guard,
                stream_id: stream.id(),
                audio_sent: None,
            });
            Ok(())
        }
        Err(error) => {
            track.stop();
            if let Some(audio) = audio {
                audio.stop();
            }
            Err(error)
        }
    }
}

/// stops the screen share and its sound, then `closeProducer`
async fn stop_screen(inner: &Inner) -> Result<()> {
    let mut sending = inner.sending.lock().await;
    let Sending {
        handler, screen, ..
    } = &mut *sending;
    let Some(active) = screen.as_mut() else {
        return Ok(());
    };

    active.track.set_onended(None);
    active.track.stop();
    active.ended.set(true);
    if let Some(audio) = &active.audio {
        audio.stop();
    }

    if let Some(audio) = &mut active.audio_sent {
        stop_sending(inner, handler, audio).await?;
        inner
            .session
            .close_producer(StreamKind::ScreenAudio)
            .await?;
        active.audio_sent = None;
    }

    stop_sending(inner, handler, &mut active.video_sent).await?;
    inner.session.close_producer(StreamKind::Screen).await?;
    *screen = None;
    Ok(())
}

/// Chrome111.stopSending for one transceiver. Record progress before waits so a retry
/// can finish an outstanding answer or just close the server producer.
async fn stop_sending(
    inner: &Inner,
    handler: &mut SendHandler,
    producer: &mut ScreenProducer,
) -> Result<()> {
    if matches!(producer.removal, ScreenRemoval::Sending) {
        let (closed, answer) = handler.stop_send(&producer.mid)?;
        let sender = producer.transceiver.sender();
        inner.send_pc.remove_track(&sender);
        if closed {
            producer.transceiver.stop();
        }
        producer.removal = ScreenRemoval::AnswerPending(answer);
    }

    if let ScreenRemoval::AnswerPending(answer) = &producer.removal {
        if inner.send_pc.pending_local_description().is_none() {
            let offer = create(&inner.send_pc, true).await?;
            set_local(&inner.send_pc, &offer).await?;
        }
        set_remote(&inner.send_pc, &description(RtcSdpType::Answer, answer)).await?;
        producer.removal = ScreenRemoval::Detached;
    }
    Ok(())
}

const CALL_TAB_HANDLE: &str = "accordance-call";

fn mark_call_tab(window: &web_sys::Window, devices: &web_sys::MediaDevices) -> bool {
    let configure = || -> std::result::Result<(), JsValue> {
        let method: js_sys::Function =
            Reflect::get(devices, &"setCaptureHandleConfig".into())?.dyn_into()?;
        let config = js_sys::Object::new();
        Reflect::set(&config, &"handle".into(), &CALL_TAB_HANDLE.into())?;
        let origin = window.location().origin()?;
        Reflect::set(
            &config,
            &"permittedOrigins".into(),
            &Array::of1(&origin.into()),
        )?;
        method.call1(devices, &config)?;
        Ok(())
    };
    configure().is_ok()
}

fn is_external_tab(track: &MediaStreamTrack) -> bool {
    let surface = Reflect::get(&track.get_settings(), &"displaySurface".into())
        .ok()
        .and_then(|value| value.as_string());
    if surface.as_deref() != Some("browser") {
        return false;
    }
    let handle = || -> std::result::Result<JsValue, JsValue> {
        let method: js_sys::Function =
            Reflect::get(track, &"getCaptureHandle".into())?.dyn_into()?;
        let capture = method.call0(track)?;
        if capture.is_null() {
            return Ok(JsValue::NULL);
        }
        Reflect::get(&capture, &"handle".into())
    };
    handle().is_ok_and(|handle| {
        handle.is_null()
            || handle
                .as_string()
                .is_some_and(|value| value != CALL_TAB_HANDLE)
    })
}

/// what `getDisplayMedia` is asked for: the sound as it is, without the processing meant
/// for microphones, and without this page's own where the browser can leave it out
fn share_audio_constraints(wanted: bool) -> Result<JsValue> {
    if !wanted {
        return Ok(JsValue::FALSE);
    }
    let audio = js_sys::Object::new();

    for key in ["echoCancellation", "noiseSuppression", "autoGainControl"] {
        Reflect::set(&audio, &key.into(), &JsValue::FALSE).map_err(webrtc)?;
    }
    Reflect::set(&audio, &"restrictOwnAudio".into(), &JsValue::TRUE).map_err(webrtc)?;

    Ok(audio.into())
}

/// sends the sound captured with the screen share as a second audio producer
async fn send_screen_audio(inner: &Inner) -> Result<bool> {
    let mut sending = inner.sending.lock().await;
    let Some((track, stream_id)) = sending.screen.as_ref().and_then(|screen| {
        // MediaStreamTrack::clone() would make a second track
        Some((
            Clone::clone(screen.audio.as_ref()?),
            screen.stream_id.clone(),
        ))
    }) else {
        return Ok(false);
    };
    let stream = MediaStream::new_with_tracks(&Array::of1(&track)).map_err(webrtc)?;
    let init = transceiver_init(RtcRtpTransceiverDirection::Sendonly, &[&stream]);
    let transceiver = inner
        .send_pc
        .add_transceiver_with_media_stream_track_and_init(&track, &init);
    let offer = create(&inner.send_pc, true).await?;
    let prepared = sending
        .handler
        .prepare_send(&inner.device, "audio", &sdp_of(&offer))?;

    set_local(&inner.send_pc, &offer).await?;

    let mid = transceiver
        .mid()
        .ok_or_else(|| Error::WebRtc("the share audio transceiver has no mid".into()))?;
    let local_sdp = inner
        .send_pc
        .local_description()
        .map(|description| description.sdp())
        .unwrap_or_else(|| sdp_of(&offer));
    let completed = sending.handler.complete_send(
        prepared,
        &local_sdp,
        &mid,
        &stream_id,
        &track.id(),
        Some(&crate::screen_audio_codec_options()),
    )?;

    set_remote(
        &inner.send_pc,
        &description(RtcSdpType::Answer, &completed.answer_sdp),
    )
    .await?;

    if let Some(screen) = &mut sending.screen {
        screen.audio_sent = Some(ScreenProducer::new(transceiver, mid));
    }
    inner
        .session
        .produce(
            &sending.transport_id,
            StreamKind::ScreenAudio,
            completed.rtp_parameters,
        )
        .await?;

    Ok(true)
}

/// `consume`, then the receive side of `Chrome111.receive()`
async fn consume(inner: &Rc<Inner>, remote_id: i64, kind: StreamKind) -> Result<()> {
    let mut receiving = inner.receiving.lock().await;

    if receiving.consumers.contains_key(&(remote_id, kind)) {
        return Ok(());
    }

    let consumed = inner
        .session
        .consume(
            kind,
            remote_id,
            inner.device.recv_rtp_capabilities().clone(),
        )
        .await?;

    let prepared = receiving.handler.prepare_receive(
        &inner.device,
        if matches!(kind, StreamKind::Audio | StreamKind::ScreenAudio) {
            "audio"
        } else {
            "video"
        },
        &consumed.consumer_id,
        &consumed.consumer_rtp_parameters,
    )?;
    let local_id = prepared.local_id.clone();

    set_remote(
        &receiving.pc,
        &description(RtcSdpType::Offer, &prepared.offer_sdp),
    )
    .await?;

    let answer = create(&receiving.pc, false).await?;
    let completed = receiving
        .handler
        .complete_receive(prepared, &sdp_of(&answer))?;

    if let Some(dtls) = completed.dtls_parameters {
        inner.session.connect_consumer_transport(dtls).await?;
    }

    set_local(
        &receiving.pc,
        &description(RtcSdpType::Answer, &completed.answer_sdp),
    )
    .await?;

    let track = receiving
        .pc
        .get_transceivers()
        .iter()
        .map(RtcRtpTransceiver::unchecked_from_js)
        .find(|transceiver| transceiver.mid().as_deref() == Some(local_id.as_str()))
        .map(|transceiver| transceiver.receiver().track())
        .ok_or_else(|| Error::WebRtc(format!("no track for mid {local_id}")))?;

    let stream = MediaStream::new_with_tracks(&Array::of1(&track)).map_err(webrtc)?;

    let audio = if matches!(kind, StreamKind::Audio | StreamKind::ScreenAudio) {
        Some(play_audio(inner, remote_id, kind, &track, &stream)?)
    } else {
        inner.screens.borrow_mut().insert(remote_id, stream);
        None
    };
    receiving.consumers.insert(
        (remote_id, kind),
        Consumer {
            local_id,
            producer_id: consumed.producer_id,
            audio,
        },
    );

    Ok(())
}

fn play_audio(
    inner: &Inner,
    remote_id: i64,
    kind: StreamKind,
    track: &MediaStreamTrack,
    stream: &MediaStream,
) -> Result<ReceivedAudio> {
    // Chrome only feeds a remote WebRTC track into Web Audio while a media element plays
    // it, so there is always an element; Silent mutes it
    let element = HtmlAudioElement::new().map_err(webrtc)?;
    let (source, analyser) = analyse(&inner.context, track)?;
    let playback = if kind == StreamKind::Audio && inner.output == AudioOutput::Speakers {
        match HtmlAudioElement::new().and_then(|feed| {
            let result = connect_playback(&inner.context, &source)?;
            let playback = ProcessedPlayback {
                stream: result.get(0).dyn_into()?,
                gain: result.get(1).dyn_into()?,
                feed,
            };
            playback.feed.set_muted(true);
            playback.feed.set_autoplay(true);
            playback.feed.set_src_object(Some(stream));
            start_audio(&playback.feed);
            Ok(playback)
        }) {
            Ok(playback) => Some(playback),
            Err(error) => {
                tracing::warn!(?error, "could not process received voice");
                None
            }
        }
    } else {
        None
    };

    element.set_autoplay(true);
    element.set_muted(!inner.plays(remote_id, kind));
    element.set_src_object(Some(
        playback.as_ref().map_or(stream, |audio| &audio.stream),
    ));

    let levels = Rc::clone(&inner.levels);
    let meter = spawn(measure(analyser, move |samples| {
        let level = rms(samples);
        // only voices light up the speaking indicators
        if kind == StreamKind::Audio {
            levels.borrow_mut().insert(remote_id, level);
        }
    }));

    let audio = ReceivedAudio {
        element,
        playback,
        source,
        meter,
    };
    if kind == StreamKind::Audio {
        audio.set_volume(inner.member_volume(remote_id));
    }
    set_output_device(&audio.element, inner.output_device.as_deref());
    start_audio(&audio.element);
    Ok(audio)
}

fn set_output_device(element: &HtmlAudioElement, device: Option<&str>) {
    // `setSinkId` is missing in some browsers (Firefox before 116, Safari), which keep
    // the default output
    if let Some(device) = device
        && let Ok(set_sink) = Reflect::get(element, &"setSinkId".into())
        && let Some(set_sink) = set_sink.dyn_ref::<js_sys::Function>()
        && let Ok(promise) = set_sink.call1(element, &device.into())
        && let Ok(promise) = promise.dyn_into::<js_sys::Promise>()
    {
        spawn_local(async move {
            if let Err(error) = JsFuture::from(promise).await {
                tracing::warn!(error = ?error, "speakers not found, using the default");
            }
        });
    }
}

fn start_audio(element: &HtmlAudioElement) {
    if let Ok(playing) = element.play() {
        spawn_local(async move {
            if let Err(error) = JsFuture::from(playing).await {
                tracing::warn!(error = ?error, "remote audio did not start playing");
            }
        });
    }
}

async fn stop_consuming(
    inner: &Rc<Inner>,
    remote_id: i64,
    kind: StreamKind,
    producer_id: Option<&str>,
) -> Result<bool> {
    let mut receiving = inner.receiving.lock().await;
    if let Some(id) = producer_id
        && receiving
            .consumers
            .get(&(remote_id, kind))
            .is_some_and(|consumer| consumer.producer_id != id)
    {
        return Ok(false);
    }
    let Some(consumer) = receiving.consumers.remove(&(remote_id, kind)) else {
        return Ok(false);
    };
    let Consumer {
        local_id, audio, ..
    } = consumer;
    drop(audio);
    if kind == StreamKind::Audio {
        inner.levels.borrow_mut().remove(&remote_id);
    } else if kind == StreamKind::Screen {
        inner.screens.borrow_mut().remove(&remote_id);
    }

    let offer = receiving.handler.stop_receiving(&local_id)?;

    set_remote(&receiving.pc, &description(RtcSdpType::Offer, &offer)).await?;

    let answer = create(&receiving.pc, false).await?;

    set_local(&receiving.pc, &answer).await?;

    Ok(true)
}

async fn refresh_remote_streams(
    inner: &Rc<Inner>,
    remote_id: i64,
    kind: Option<StreamKind>,
    producer_id: Option<&str>,
    wanted: &impl Fn(StreamKind) -> bool,
) -> Result<()> {
    let mut stopped = false;
    for stream in [
        StreamKind::Audio,
        StreamKind::Screen,
        StreamKind::ScreenAudio,
    ] {
        if kind.is_none_or(|kind| stream == kind) {
            stopped |= stop_consuming(inner, remote_id, stream, producer_id).await?;
        }
    }
    if !stopped && producer_id.is_some() {
        return Ok(());
    }
    // A replacement producer event may have arrived before the close or leave.
    let producers = inner.session.get_producers().await?;
    for stream in crate::streams_for(&producers, remote_id) {
        if kind.is_none_or(|kind| stream == kind) && wanted(stream) {
            consume(inner, remote_id, stream).await?;
        }
    }
    Ok(())
}

/// a Web Audio analyser fed by `track`
fn analyse(
    context: &AudioContext,
    track: &MediaStreamTrack,
) -> Result<(MediaStreamAudioSourceNode, AnalyserNode)> {
    let stream = MediaStream::new_with_tracks(&Array::of1(track)).map_err(webrtc)?;
    let source = context
        .create_media_stream_source(&stream)
        .map_err(webrtc)?;
    let analyser = context.create_analyser().map_err(webrtc)?;

    analyser.set_fft_size(METER_SAMPLES as u32);
    source.connect_with_audio_node(&analyser).map_err(webrtc)?;

    Ok((source, analyser))
}

/// Samples the analyser into a reusable buffer.
async fn measure(analyser: AnalyserNode, store: impl Fn(&[f32])) {
    let mut samples = vec![0.0f32; analyser.fft_size() as usize];

    loop {
        gloo_timers::future::sleep(METER_INTERVAL).await;
        analyser.get_float_time_domain_data(&mut samples);
        store(&samples);
    }
}

/// the entries of `getStats()`; empty when it fails
async fn stats(pc: &RtcPeerConnection) -> Vec<JsValue> {
    let Ok(report) = JsFuture::from(pc.get_stats()).await else {
        return Vec::new();
    };

    let Ok(values) = Reflect::get(&report, &"values".into())
        .and_then(|values| values.dyn_into::<js_sys::Function>())
        .and_then(|values| values.call0(&report))
    else {
        return Vec::new();
    };

    match js_sys::try_iter(&values) {
        Ok(Some(iter)) => iter.filter_map(|value| value.ok()).collect(),
        _ => Vec::new(),
    }
}

fn field_str(object: &JsValue, key: &str) -> Option<String> {
    Reflect::get(object, &key.into()).ok()?.as_string()
}

fn report_number(report: &JsValue, key: &str) -> String {
    Reflect::get(report, &key.into())
        .ok()
        .and_then(|value| value.as_f64())
        .map_or_else(|| "—".into(), |value| value.to_string())
}

fn report_millis(report: &JsValue, key: &str) -> String {
    Reflect::get(report, &key.into())
        .ok()
        .and_then(|value| value.as_f64())
        .map_or_else(|| "—".into(), |value| format!("{:.0}", value * 1000.0))
}

fn field_f64(object: &JsValue, key: &str) -> f64 {
    Reflect::get(object, &key.into())
        .ok()
        .and_then(|value| value.as_f64())
        .unwrap_or(0.0)
}

pub struct MicTest(JsValue);

#[wasm_bindgen(module = "/src/noise_gate.js")]
extern "C" {
    #[wasm_bindgen(js_name = recordPreview, catch)]
    async fn record_preview(
        test: &JsValue,
        device: Option<String>,
        threshold: f32,
        denoise: bool,
        speech: bool,
        compressor: bool,
        expander: bool,
        wasm: &[u8],
    ) -> std::result::Result<(), JsValue>;
    #[wasm_bindgen(js_name = playPreview, catch)]
    async fn play_preview(
        test: &JsValue,
        processed: bool,
        device: Option<String>,
    ) -> std::result::Result<(), JsValue>;
    #[wasm_bindgen(js_name = closePreview)]
    fn close_preview(test: &JsValue);
}

impl Drop for MicTest {
    fn drop(&mut self) {
        close_preview(&self.0);
    }
}

impl MicTest {
    pub async fn record(
        device: Option<String>,
        settings: MicrophoneSettings,
        dynamics: crate::MicrophoneDynamics,
    ) -> Option<Self> {
        let test = Self(js_sys::Object::new().into());
        record_preview(
            &test.0,
            device,
            settings.level_gate_power(),
            settings.voice_isolation,
            settings.speech_gate,
            dynamics.compressor,
            dynamics.expander,
            include_bytes!(concat!(
                env!("OUT_DIR"),
                "/wasm32-unknown-unknown/release/rnnoise_worklet.wasm"
            )),
        )
        .await
        .ok()?;
        Some(test)
    }
    pub async fn play(&self, processed: bool, device: Option<String>) -> bool {
        play_preview(&self.0, processed, device).await.is_ok()
    }
}
