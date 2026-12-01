//! The web engine: the browser's RTCPeerConnection driven by `mediasoup-signaling`.
//!
//! The same shape as the desktop engine: one PeerConnection sends the microphone producer
//! and one receives a consumer per remote speaker, with negotiation on the receiving one
//! serialised behind a lock. Received audio plays through an `<audio>` element per remote
//! user, and its level is measured with a Web Audio `AnalyserNode`. Remote screen
//! tracks stay in browser MediaStreams for display.

use crate::{
    AudioDevice, AudioDevices, AudioInput, AudioOutput, Error, Result, VideoInput,
    VideoSendOptions, VoiceOptions, mic_codec_options, send_codec,
};
use accordance_api::{
    Session,
    types::{
        JoinVoiceState, NewProducer, ProducerClosed, StreamKind, TransportOptions, UserLeftVoice,
        VoiceStateUpdate,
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
    collections::HashMap,
    rc::Rc,
    time::Duration,
};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    AnalyserNode, AudioContext, HtmlAudioElement, MediaStream, MediaStreamAudioSourceNode,
    MediaStreamConstraints, MediaStreamTrack, OscillatorNode, RtcPeerConnection, RtcRtpTransceiver,
    RtcRtpTransceiverDirection, RtcRtpTransceiverInit, RtcSdpType, RtcSessionDescriptionInit,
};

/// how often received levels are sampled
const METER_INTERVAL: Duration = Duration::from_millis(50);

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
    audio: Option<ReceivedAudio>,
}

struct ReceivedAudio {
    element: HtmlAudioElement,
    source: MediaStreamAudioSourceNode,
    meter: AbortHandle,
}

impl Drop for ReceivedAudio {
    fn drop(&mut self) {
        self.meter.abort();
        let _ = self.element.pause();
        self.element.set_src_object(None);
        let _ = self.source.disconnect();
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
    transceiver: RtcRtpTransceiver,
    mid: String,
    /// set when the browser ends the capture (its own stop button, a closed window)
    ended: Rc<Cell<bool>>,
    _on_ended: Closure<dyn FnMut()>,
}

struct Inner {
    session: Session,
    device: Device,
    output: AudioOutput,
    context: AudioContext,
    send_pc: RtcPeerConnection,
    sending: AsyncMutex<Sending>,
    send_track: MediaStreamTrack,
    /// keeps a tone input running; `None` for the microphone
    tone: Option<OscillatorNode>,
    /// feeds the send track into the analyser behind `mic_level`
    mic_source: MediaStreamAudioSourceNode,
    /// the latest level of what is sent; a muted (disabled) track measures silence
    mic_level: Rc<Cell<f32>>,
    receiving: AsyncMutex<Receiving>,
    /// the latest audio level (RMS, 0 to 1) heard from each remote user
    levels: Rc<RefCell<HashMap<i64, f32>>>,
    screens: RefCell<HashMap<i64, MediaStream>>,
    /// deafened: received audio elements are muted
    sound_muted: Cell<bool>,
    /// the speakers' `deviceId`, for `setSinkId`
    output_device: Option<String>,
}

/// a joined voice channel; dropping it without [`Voice::leave`] stops the media but does
/// not tell the server
pub struct Voice {
    inner: Rc<Inner>,
    tasks: Vec<AbortHandle>,
}

impl Voice {
    /// joins `channel_id`, starts sending and starts receiving everyone already there.
    ///
    /// Call it from a user gesture (a click), or the browser may keep audio suspended and
    /// refuse the microphone prompt.
    pub async fn join(session: &Session, channel_id: i64, options: VoiceOptions) -> Result<Self> {
        let context = AudioContext::new().map_err(webrtc)?;

        // a suspended context measures nothing; resuming needs a user gesture, which the
        // join button gives
        let _ = JsFuture::from(context.resume().map_err(webrtc)?).await;

        let (send_track, tone) =
            input_track(&context, options.input, options.input_device.as_deref()).await?;

        send_track.set_enabled(!options.mic_muted);

        let joined = session
            .join_voice(
                channel_id,
                JoinVoiceState {
                    mic_muted: options.mic_muted,
                    sound_muted: options.sound_muted,
                },
            )
            .await;

        let joined = match joined {
            Ok(joined) => joined,
            Err(error) => {
                send_track.stop();
                return Err(error.into());
            }
        };

        let (recv_probe, send_probe) = probes().await?;
        let device = Device::load(&joined.router_rtp_capabilities, &recv_probe, &send_probe)?;
        let (send_pc, sending) = start_sending(session, &device, &send_track).await?;

        let (mic_source, mic_analyser) = analyse(&context, &send_track)?;
        let mic_level = Rc::new(Cell::new(0.0));
        let level = Rc::clone(&mic_level);
        let mic_meter = spawn(measure(mic_analyser, move |value| level.set(value)));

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
            send_track,
            tone,
            mic_source,
            mic_level,
            receiving: AsyncMutex::new(receiving),
            levels: Rc::new(RefCell::new(HashMap::new())),
            sound_muted: Cell::new(options.sound_muted),
            screens: RefCell::new(HashMap::new()),
            output_device: options.output_device.clone(),
        });

        // channel scoped, so opened after voice.join, and before reading who already
        // produces so nothing slips between the two
        let new_producers = session.on_new_producer()?;
        let closed_producers = session.on_producer_closed()?;
        // leaving closes the leaver's consumers on the server without a producer closed
        // event, so the React client also drops everyone a leave event names; not channel
        // scoped, hence the channel check
        let leaves = session.on_user_leave_voice()?;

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
        }

        let wanted = move |kind| {
            kind == StreamKind::Audio || (receive_screens && kind == StreamKind::Screen)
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

        let task = spawn(async move {
            while let Some(event) = events.next().await {
                let Some(inner) = weak.upgrade() else { break };

                match event {
                    Event::New(Some(event))
                        if event.channel_id == channel_id
                            && wanted(event.kind)
                            && Some(event.remote_id) != options.own_user_id =>
                    {
                        if let Err(error) = consume(&inner, event.remote_id, event.kind).await {
                            tracing::warn!(%error, remote_id = event.remote_id, "could not consume");
                        }
                    }
                    Event::Closed(Some(event))
                        if event.channel_id == channel_id && wanted(event.kind) =>
                    {
                        if let Err(error) =
                            stop_consuming(&inner, event.remote_id, event.kind).await
                        {
                            tracing::warn!(%error, remote_id = event.remote_id, "could not stop consuming");
                        }
                    }
                    Event::Left(Some(event)) if event.channel_id == channel_id => {
                        for kind in [StreamKind::Audio, StreamKind::Screen] {
                            if let Err(error) = stop_consuming(&inner, event.user_id, kind).await {
                                tracing::warn!(%error, remote_id = event.user_id, "could not stop consuming");
                            }
                        }
                    }
                    _ => {}
                }
            }
        });

        Ok(Self {
            inner,
            tasks: vec![task, mic_meter],
        })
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
    pub fn mic_level(&self) -> f32 {
        self.inner.mic_level.get()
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

    /// applies a mute and deafen change locally, then tells the server in one update.
    /// Deafening mutes every received audio element, as the React client does
    pub async fn set_state(&self, update: VoiceStateUpdate) -> Result<()> {
        if let Some(muted) = update.mic_muted {
            self.inner.send_track.set_enabled(!muted);
        }

        if let Some(muted) = update.sound_muted {
            self.inner.sound_muted.set(muted);

            let silent = self.inner.output == AudioOutput::Silent;
            let receiving = self.inner.receiving.lock().await;

            for consumer in receiving.consumers.values() {
                if let Some(audio) = &consumer.audio {
                    audio.element.set_muted(silent || muted);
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
        }

        if let Some(mut receiving) = self.inner.receiving.try_lock() {
            receiving.consumers.clear();
            receiving.pc.close();
        }

        self.inner.screens.borrow_mut().clear();
        self.inner.levels.borrow_mut().clear();

        let _ = self.inner.mic_source.disconnect();

        if let Some(tone) = &self.inner.tone {
            let _ = tone.stop();
        }

        // stopping the track releases the microphone (the browser's recording indicator)
        self.inner.send_track.stop();
        self.inner.send_pc.close();

        let _ = self.inner.context.close();
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        self.stop();
    }
}

/// the track to send: the microphone through `getUserMedia`, or a Web Audio oscillator
async fn input_track(
    context: &AudioContext,
    input: AudioInput,
    device: Option<&str>,
) -> Result<(MediaStreamTrack, Option<OscillatorNode>)> {
    let stream: MediaStream = match input {
        AudioInput::Microphone => {
            let audio = js_sys::Object::new();

            for key in ["echoCancellation", "noiseSuppression", "autoGainControl"] {
                Reflect::set(&audio, &key.into(), &JsValue::TRUE).map_err(webrtc)?;
            }

            Reflect::set(&audio, &"channelCount".into(), &1.into()).map_err(webrtc)?;

            // a plain deviceId is a preference, so a missing device falls back to the default
            if let Some(device) = device {
                Reflect::set(&audio, &"deviceId".into(), &device.into()).map_err(webrtc)?;
            }

            let constraints = MediaStreamConstraints::new();

            constraints.set_audio(&audio);

            let devices = web_sys::window()
                .ok_or_else(|| Error::WebRtc("no window".into()))?
                .navigator()
                .media_devices()
                .map_err(webrtc)?;

            wait(
                devices
                    .get_user_media_with_constraints(&constraints)
                    .map_err(webrtc)?,
            )
            .await?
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

            let track = first_audio_track(&destination.stream())?;

            return Ok((track, Some(oscillator)));
        }
    };

    Ok((first_audio_track(&stream)?, None))
}

fn first_audio_track(stream: &MediaStream) -> Result<MediaStreamTrack> {
    stream
        .get_audio_tracks()
        .get(0)
        .dyn_into()
        .map_err(|_| Error::WebRtc("the stream has no audio track".into()))
}

/// the send side of `Chrome111.send()` for one audio track, then `produce`
async fn start_sending(
    session: &Session,
    device: &Device,
    track: &MediaStreamTrack,
) -> Result<(RtcPeerConnection, Sending)> {
    let transport = session.create_producer_transport().await?;
    let mut handler = SendHandler::new(transport_parameters(&transport)?);
    let pc = new_peer_connection()?;

    let stream = MediaStream::new_with_tracks(&Array::of1(track)).map_err(webrtc)?;
    let transceiver = pc.add_transceiver_with_media_stream_track_and_init(
        track,
        &transceiver_init(RtcRtpTransceiverDirection::Sendonly, &[&stream]),
    );

    let offer = create(&pc, true).await?;
    let prepared = handler.prepare_send(device, "audio", &sdp_of(&offer))?;

    if let Some(dtls) = &prepared.dtls_parameters {
        session.connect_producer_transport(dtls.clone()).await?;
    }

    set_local(&pc, &offer).await?;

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

    set_remote(&pc, &description(RtcSdpType::Answer, &completed.answer_sdp)).await?;

    session
        .produce(&transport.id, StreamKind::Audio, completed.rtp_parameters)
        .await?;

    Ok((
        pc,
        Sending {
            handler,
            transport_id: transport.id.clone(),
            screen: None,
        },
    ))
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
    Reflect::set(&constraints, &"audio".into(), &JsValue::FALSE).map_err(webrtc)?;

    let devices = web_sys::window()
        .ok_or_else(|| Error::WebRtc("no window".into()))?
        .navigator()
        .media_devices()
        .map_err(webrtc)?;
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
                transceiver,
                mid,
                ended,
                _on_ended: on_ended,
            });
            Ok(())
        }
        Err(error) => {
            track.stop();
            Err(error)
        }
    }
}

/// Chrome111.stopSending for the screen share, then `closeProducer`
async fn stop_screen(inner: &Inner) -> Result<()> {
    let mut sending = inner.sending.lock().await;
    let Some(screen) = sending.screen.take() else {
        return Ok(());
    };

    screen.track.set_onended(None);
    screen.track.stop();

    let sender = screen.transceiver.sender();
    let _ = sender.replace_track(None);

    inner.send_pc.remove_track(&sender);

    let (closed, answer) = sending.handler.stop_send(&screen.mid)?;

    if closed {
        screen.transceiver.stop();
    }

    let offer = create(&inner.send_pc, true).await?;

    set_local(&inner.send_pc, &offer).await?;
    set_remote(&inner.send_pc, &description(RtcSdpType::Answer, &answer)).await?;
    drop(sending);

    inner.session.close_producer(StreamKind::Screen).await?;

    Ok(())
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
        if kind == StreamKind::Audio {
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

    let audio = if kind == StreamKind::Audio {
        Some(play_audio(inner, remote_id, &track, &stream)?)
    } else {
        inner.screens.borrow_mut().insert(remote_id, stream);
        None
    };
    receiving
        .consumers
        .insert((remote_id, kind), Consumer { local_id, audio });

    Ok(())
}

fn play_audio(
    inner: &Inner,
    remote_id: i64,
    track: &MediaStreamTrack,
    stream: &MediaStream,
) -> Result<ReceivedAudio> {
    // Chrome only feeds a remote WebRTC track into Web Audio while a media element plays
    // it, so there is always an element; Silent mutes it
    let element = HtmlAudioElement::new().map_err(webrtc)?;

    element.set_autoplay(true);
    element.set_muted(inner.output == AudioOutput::Silent || inner.sound_muted.get());
    element.set_src_object(Some(stream));

    // `setSinkId` is missing in some browsers (Firefox before 116, Safari), which keep
    // the default output
    if let Some(device) = &inner.output_device
        && let Ok(set_sink) = Reflect::get(&element, &"setSinkId".into())
        && let Some(set_sink) = set_sink.dyn_ref::<js_sys::Function>()
        && let Ok(promise) = set_sink.call1(&element, &device.into())
        && let Ok(promise) = promise.dyn_into::<js_sys::Promise>()
    {
        spawn_local(async move {
            if let Err(error) = JsFuture::from(promise).await {
                tracing::warn!(error = ?error, "speakers not found, using the default");
            }
        });
    }

    if let Ok(playing) = element.play() {
        spawn_local(async move {
            if let Err(error) = JsFuture::from(playing).await {
                tracing::warn!(error = ?error, "remote audio did not start playing");
            }
        });
    }

    let (source, analyser) = analyse(&inner.context, track)?;
    let levels = Rc::clone(&inner.levels);
    let meter = spawn(measure(analyser, move |level| {
        levels.borrow_mut().insert(remote_id, level);
    }));

    Ok(ReceivedAudio {
        element,
        source,
        meter,
    })
}

async fn stop_consuming(inner: &Rc<Inner>, remote_id: i64, kind: StreamKind) -> Result<()> {
    let mut receiving = inner.receiving.lock().await;
    let Some(consumer) = receiving.consumers.remove(&(remote_id, kind)) else {
        return Ok(());
    };
    let Consumer { local_id, audio } = consumer;
    drop(audio);
    if kind == StreamKind::Audio {
        inner.levels.borrow_mut().remove(&remote_id);
    } else {
        inner.screens.borrow_mut().remove(&remote_id);
    }

    let offer = receiving.handler.stop_receiving(&local_id)?;

    set_remote(&receiving.pc, &description(RtcSdpType::Offer, &offer)).await?;

    let answer = create(&receiving.pc, false).await?;

    set_local(&receiving.pc, &answer).await?;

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

    analyser.set_fft_size(1024);
    source.connect_with_audio_node(&analyser).map_err(webrtc)?;

    Ok((source, analyser))
}

/// samples the analyser and hands each level (RMS) to `store`
async fn measure(analyser: AnalyserNode, store: impl Fn(f32)) {
    let mut samples = vec![0.0f32; analyser.fft_size() as usize];

    loop {
        gloo_timers::future::sleep(METER_INTERVAL).await;
        analyser.get_float_time_domain_data(&mut samples);
        store(rms(&samples));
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

fn field_f64(object: &JsValue, key: &str) -> f64 {
    Reflect::get(object, &key.into())
        .ok()
        .and_then(|value| value.as_f64())
        .unwrap_or(0.0)
}
