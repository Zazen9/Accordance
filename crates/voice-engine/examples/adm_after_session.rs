//! Diagnostic, without mediasoup or a server: the platform audio device module stops
//! working after a session ends. Runs two sessions in the same factory, each a sender
//! PeerConnection with the device (microphone) track and a local receiver, and prints the
//! device module's state and what was captured. In libwebrtc 0.4.2 the second session
//! lists -1 recording devices and captures nothing. Opens the real microphone.
//!
//! `cargo run -p voice-engine --example adm_after_session -- [--mute] [--playout] [--idle] [--probe] [--habits]`
//!
//! `--mute` disables and re-enables the track in the first session; `--playout` turns on
//! the device module's playout (nothing is received in that factory, so nothing plays);
//! `--idle` adds a PeerConnection to the sender's factory that is never negotiated;
//! `--probe` first makes and drops a capability probe in a factory of its own; `--habits`
//! sets recording and playout again each session, polls stats every 100 ms and closes
//! twice.

use libwebrtc::{
    MediaType,
    media_stream_track::MediaStreamTrack,
    peer_connection::{AnswerOptions, OfferOptions},
    peer_connection_factory::{
        PeerConnectionFactory, RtcConfiguration, native::PeerConnectionFactoryExt,
    },
    rtp_transceiver::{RtpTransceiverDirection, RtpTransceiverInit},
    stats::RtcStats,
};
use std::time::Duration;

async fn session(
    factory: &PeerConnectionFactory,
    remote: &PeerConnectionFactory,
    number: u32,
    mute: bool,
    idle: bool,
    habits: bool,
) {
    if habits {
        factory.set_adm_recording_enabled(true);
        factory.set_adm_playout_enabled(true);
    }

    let runtime = tokio::runtime::Handle::current();
    let sender = factory
        .create_peer_connection(RtcConfiguration::default())
        .unwrap();
    // the receiving end lives in another factory, as a server would be elsewhere, so
    // nothing the sender's factory plays out is the microphone itself
    let receiver = remote
        .create_peer_connection(RtcConfiguration::default())
        .unwrap();

    for (from, to) in [
        (sender.clone(), receiver.clone()),
        (receiver.clone(), sender.clone()),
    ] {
        let rt = runtime.clone();

        from.on_ice_candidate(Some(Box::new(move |candidate| {
            let pc = to.clone();
            // webrtc calls back on its own threads, outside the runtime
            rt.spawn(async move {
                let _ = pc.add_ice_candidate(candidate).await;
            });
        })));
    }

    // an extra PeerConnection in the sender's factory that is never negotiated, like a
    // receiving connection with nobody to receive yet
    let unused = idle.then(|| {
        factory
            .create_peer_connection(RtcConfiguration::default())
            .unwrap()
    });
    let track = factory.create_device_audio_track("microphone");

    sender
        .add_transceiver(
            MediaStreamTrack::Audio(track.clone()),
            RtpTransceiverInit {
                direction: RtpTransceiverDirection::SendOnly,
                stream_ids: vec!["s".into()],
                send_encodings: Vec::new(),
            },
        )
        .unwrap();

    let offer = sender.create_offer(OfferOptions::default()).await.unwrap();
    sender.set_local_description(offer.clone()).await.unwrap();
    receiver.set_remote_description(offer).await.unwrap();
    let answer = receiver
        .create_answer(AnswerOptions::default())
        .await
        .unwrap();
    receiver
        .set_local_description(answer.clone())
        .await
        .unwrap();
    sender.set_remote_description(answer).await.unwrap();

    // stats every 100 ms on the sending connection, as a level meter would
    let poller = habits.then(|| {
        let pc = sender.clone();

        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(100)).await;
                let _ = pc.get_stats().await;
            }
        })
    });

    tokio::time::sleep(Duration::from_secs(2)).await;

    if mute {
        track.set_enabled(false);
        tokio::time::sleep(Duration::from_secs(1)).await;
        println!(
            "session {number} muted: recording initialised {}",
            factory.recording_is_initialized()
        );
        track.set_enabled(true);
        tokio::time::sleep(Duration::from_secs(1)).await;
    }

    let mut captured = 0.0;
    let mut sent = 0;

    for stats in sender.get_stats().await.unwrap() {
        match stats {
            RtcStats::MediaSource(source) if source.source.kind == "audio" => {
                captured = source.audio.total_samples_duration;
            }
            RtcStats::OutboundRtp(out) => sent = out.sent.packets_sent,
            _ => {}
        }
    }

    println!(
        "session {number}: {} recording devices, recording initialised {}, \
         {captured:.1} s captured, {sent} packets sent",
        factory.recording_devices(),
        factory.recording_is_initialized(),
    );

    sender.close();
    receiver.close();

    if let Some(poller) = poller {
        poller.abort();
        // closed again, as a leave followed by a drop does
        sender.close();
        receiver.close();
    }

    if let Some(unused) = unused {
        unused.close();
    }
}

#[tokio::main]
async fn main() {
    let factory = PeerConnectionFactory::default();
    let remote = PeerConnectionFactory::default();
    let playout = std::env::args().any(|arg| arg == "--playout");

    assert!(
        factory.acquire_platform_adm(),
        "no platform audio device module"
    );
    factory.set_adm_recording_enabled(true);
    factory.set_adm_playout_enabled(playout);

    if std::env::args().any(|arg| arg == "--probe") {
        // what mediasoup-client does to learn the capabilities, in a factory of its own
        // that is dropped afterwards
        let prober = PeerConnectionFactory::default();
        let pc = prober
            .create_peer_connection(RtcConfiguration::default())
            .unwrap();

        pc.add_transceiver_for_media(
            MediaType::Audio,
            RtpTransceiverInit {
                direction: RtpTransceiverDirection::RecvOnly,
                stream_ids: Vec::new(),
                send_encodings: Vec::new(),
            },
        )
        .unwrap();
        let _ = pc.create_offer(OfferOptions::default()).await.unwrap();
        pc.close();
    }

    println!("before: {} recording devices", factory.recording_devices());

    let mute = std::env::args().any(|arg| arg == "--mute");

    let idle = std::env::args().any(|arg| arg == "--idle");

    let habits = std::env::args().any(|arg| arg == "--habits");

    session(&factory, &remote, 1, mute, idle, habits).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    println!(
        "between sessions: {} recording devices",
        factory.recording_devices()
    );
    session(&factory, &remote, 2, false, idle, habits).await;

    factory.release_platform_adm();
}
