//! The web engine: the browser's RTCPeerConnection driven by `mediasoup-signaling`.
//!
//! The same shape as the desktop engine: one PeerConnection sends the microphone producer
//! and one receives a consumer per remote speaker, with negotiation on the receiving one
//! serialised behind a lock. Received audio plays through an `<audio>` element per remote
//! user, and its level is measured with a Web Audio `AnalyserNode`.

use crate::{AudioInput, AudioOutput, Error, Result, VoiceOptions, mic_codec_options};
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
use mediasoup_signaling::{Device, RecvHandler, SendHandler, TransportParameters};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::Duration,
};
use wasm_bindgen::{JsCast, JsValue};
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
    element: HtmlAudioElement,
    source: MediaStreamAudioSourceNode,
    meter: AbortHandle,
}

impl Consumer {
    fn stop(&self) {
        self.meter.abort();
        let _ = self.element.pause();
        self.element.set_src_object(None);
        let _ = self.source.disconnect();
    }
}

struct Receiving {
    pc: RtcPeerConnection,
    handler: RecvHandler,
    /// keyed by the remote user id
    consumers: HashMap<i64, Consumer>,
}

struct Inner {
    session: Session,
    device: Device,
    output: AudioOutput,
    context: AudioContext,
    send_pc: RtcPeerConnection,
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

        let (send_track, tone) = input_track(&context, options.input).await?;

        send_track.set_enabled(!options.mic_muted);

        let joined = session
            .join_voice(
                channel_id,
                JoinVoiceState {
                    mic_muted: options.mic_muted,
                    sound_muted: false,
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
        let send_pc = start_sending(session, &device, &send_track).await?;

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
            send_track,
            tone,
            mic_source,
            mic_level,
            receiving: AsyncMutex::new(receiving),
            levels: Rc::new(RefCell::new(HashMap::new())),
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
            consume_audio(&inner, remote_id).await?;
        }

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
                    Event::New(Some(event)) if event.kind == StreamKind::Audio => {
                        if let Err(error) = consume_audio(&inner, event.remote_id).await {
                            tracing::warn!(%error, remote_id = event.remote_id, "could not consume");
                        }
                    }
                    Event::Closed(Some(event)) if event.kind == StreamKind::Audio => {
                        if let Err(error) = stop_consuming(&inner, event.remote_id).await {
                            tracing::warn!(%error, remote_id = event.remote_id, "could not stop consuming");
                        }
                    }
                    Event::Left(Some(event)) if event.channel_id == channel_id => {
                        if let Err(error) = stop_consuming(&inner, event.user_id).await {
                            tracing::warn!(%error, remote_id = event.user_id, "could not stop consuming");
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

    /// remote video is received on the desktop only so far (Prototype B); always empty
    pub fn video(&self) -> Vec<crate::RemoteVideo> {
        Vec::new()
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
            .map(|(id, c)| format!("{id}@mid{}", c.local_id))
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
        self.inner.send_track.set_enabled(!muted);
        self.inner
            .session
            .update_voice_state(VoiceStateUpdate {
                mic_muted: Some(muted),
                sound_muted: None,
            })
            .await?;

        Ok(())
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

        if let Some(mut receiving) = self.inner.receiving.try_lock() {
            for (_, consumer) in receiving.consumers.drain() {
                consumer.stop();
            }

            receiving.pc.close();
        }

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
) -> Result<(MediaStreamTrack, Option<OscillatorNode>)> {
    let stream: MediaStream = match input {
        AudioInput::Microphone => {
            let audio = js_sys::Object::new();

            for key in ["echoCancellation", "noiseSuppression", "autoGainControl"] {
                Reflect::set(&audio, &key.into(), &JsValue::TRUE).map_err(webrtc)?;
            }

            Reflect::set(&audio, &"channelCount".into(), &1.into()).map_err(webrtc)?;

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
) -> Result<RtcPeerConnection> {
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

    Ok(pc)
}

/// `consume`, then the receive side of `Chrome111.receive()`
async fn consume_audio(inner: &Rc<Inner>, remote_id: i64) -> Result<()> {
    let mut receiving = inner.receiving.lock().await;

    if receiving.consumers.contains_key(&remote_id) {
        return Ok(());
    }

    let consumed = inner
        .session
        .consume(
            StreamKind::Audio,
            remote_id,
            inner.device.recv_rtp_capabilities().clone(),
        )
        .await?;

    let prepared = receiving.handler.prepare_receive(
        &inner.device,
        "audio",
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
        .ok_or_else(|| Error::WebRtc(format!("no audio track for mid {local_id}")))?;

    let stream = MediaStream::new_with_tracks(&Array::of1(&track)).map_err(webrtc)?;

    // Chrome only feeds a remote WebRTC track into Web Audio while a media element plays
    // it, so there is always an element; Silent mutes it
    let element = HtmlAudioElement::new().map_err(webrtc)?;

    element.set_autoplay(true);
    element.set_muted(inner.output == AudioOutput::Silent);
    element.set_src_object(Some(&stream));

    if let Ok(playing) = element.play() {
        spawn_local(async move {
            if let Err(error) = JsFuture::from(playing).await {
                tracing::warn!(error = ?error, "remote audio did not start playing");
            }
        });
    }

    let (source, analyser) = analyse(&inner.context, &track)?;
    let levels = Rc::clone(&inner.levels);
    let meter = spawn(measure(analyser, move |level| {
        levels.borrow_mut().insert(remote_id, level);
    }));

    receiving.consumers.insert(
        remote_id,
        Consumer {
            local_id,
            element,
            source,
            meter,
        },
    );

    Ok(())
}

async fn stop_consuming(inner: &Rc<Inner>, remote_id: i64) -> Result<()> {
    let mut receiving = inner.receiving.lock().await;
    let Some(consumer) = receiving.consumers.remove(&remote_id) else {
        return Ok(());
    };

    consumer.stop();
    inner.levels.borrow_mut().remove(&remote_id);

    let offer = receiving.handler.stop_receiving(&consumer.local_id)?;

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
