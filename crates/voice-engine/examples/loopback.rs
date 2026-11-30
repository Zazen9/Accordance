//! Diagnostic: a tone between two local PeerConnections, no mediasoup, to see when this
//! libwebrtc build decodes received audio. Each scenario runs sessions in order and prints
//! how many samples the receiver decoded in each.
//!
//! `cargo run -p voice-engine --example loopback`

use futures::StreamExt;
use libwebrtc::{
    MediaType,
    audio_frame::AudioFrame,
    audio_source::{AudioSourceOptions, native::NativeAudioSource},
    audio_stream::native::NativeAudioStream,
    media_stream_track::MediaStreamTrack,
    peer_connection::{AnswerOptions, OfferOptions, PeerConnection},
    peer_connection_factory::{
        PeerConnectionFactory, RtcConfiguration, native::PeerConnectionFactoryExt,
    },
    rtp_transceiver::{RtpTransceiverDirection, RtpTransceiverInit},
    stats::RtcStats,
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

fn init(direction: RtpTransceiverDirection) -> RtpTransceiverInit {
    RtpTransceiverInit {
        direction,
        stream_ids: vec!["s".into()],
        send_encodings: Vec::new(),
    }
}

/// a throwaway PeerConnection with an audio transceiver, as mediasoup-client probes
async fn probe(factory: &PeerConnectionFactory) -> PeerConnection {
    let pc = factory
        .create_peer_connection(RtcConfiguration::default())
        .unwrap();

    pc.add_transceiver_for_media(MediaType::Audio, init(RtpTransceiverDirection::RecvOnly))
        .unwrap();
    let _ = pc.create_offer(OfferOptions::default()).await.unwrap();

    pc
}

/// one tone from a sender to a receiver for two seconds; returns (decoded samples, sink frames)
async fn session(factory: &PeerConnectionFactory) -> (u64, u32) {
    let runtime = tokio::runtime::Handle::current();
    let sender = factory
        .create_peer_connection(RtcConfiguration::default())
        .unwrap();
    let receiver = factory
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

    let slot = Arc::new(Mutex::new(None));
    let track_slot = Arc::clone(&slot);

    receiver.on_track(Some(Box::new(move |event| {
        if let MediaStreamTrack::Audio(track) = event.track {
            *track_slot.lock().unwrap() = Some(track);
        }
    })));

    let source = NativeAudioSource::new(AudioSourceOptions::default(), 48_000, 1, 100);
    let track = factory.create_audio_track("tone", source.clone());

    sender
        .add_transceiver(
            MediaStreamTrack::Audio(track),
            init(RtpTransceiverDirection::SendOnly),
        )
        .unwrap();

    let tone = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(10));
        let mut phase = 0.0f32;

        loop {
            interval.tick().await;

            let mut frame = AudioFrame::new(48_000, 1, 480);

            for sample in frame.data.to_mut().iter_mut() {
                *sample = (phase.sin() * 9000.0) as i16;
                phase = (phase + std::f32::consts::TAU * 440.0 / 48_000.0) % std::f32::consts::TAU;
            }

            if source.capture_frame(&frame).await.is_err() {
                break;
            }
        }
    });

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

    tokio::time::sleep(Duration::from_millis(500)).await;

    let remote = slot.lock().unwrap().clone().expect("on_track fired");
    let frames = Arc::new(Mutex::new(0u32));
    let counter = Arc::clone(&frames);
    let sink = tokio::spawn(async move {
        let mut stream = NativeAudioStream::new(remote, 48_000, 1);

        while stream.next().await.is_some() {
            *counter.lock().unwrap() += 1;
        }
    });

    tokio::time::sleep(Duration::from_secs(2)).await;

    let mut decoded = 0;

    for stats in receiver.get_stats().await.unwrap() {
        if let RtcStats::InboundRtp(s) = stats {
            decoded = s.inbound.total_samples_received;
        }
    }

    tone.abort();
    sink.abort();
    sender.close();
    receiver.close();

    let frames = *frames.lock().unwrap();

    (decoded, frames)
}

async fn scenario(name: &str, run: impl AsyncFnOnce() -> Vec<(u64, u32)>) {
    let results = run().await;
    let text: Vec<String> = results
        .iter()
        .map(|(d, f)| format!("{d} decoded/{f} frames"))
        .collect();

    println!("{name}: {}", text.join(", then "));
}

#[tokio::main]
async fn main() {
    scenario("plain", async || {
        let factory = PeerConnectionFactory::default();
        vec![session(&factory).await]
    })
    .await;

    scenario("probe closed first", async || {
        let factory = PeerConnectionFactory::default();
        probe(&factory).await.close();
        vec![session(&factory).await]
    })
    .await;

    scenario("probe kept open", async || {
        let factory = PeerConnectionFactory::default();
        let _probe = probe(&factory).await;
        vec![session(&factory).await]
    })
    .await;

    scenario("two sessions, same factory", async || {
        let factory = PeerConnectionFactory::default();
        vec![session(&factory).await, session(&factory).await]
    })
    .await;

    scenario(
        "two sessions, a keeper PC open the whole time",
        async || {
            let factory = PeerConnectionFactory::default();
            let _keeper = probe(&factory).await;
            vec![session(&factory).await, session(&factory).await]
        },
    )
    .await;

    scenario(
        "probe in its own factory while the main one exists",
        async || {
            let factory = PeerConnectionFactory::default();
            {
                let prober = PeerConnectionFactory::default();
                probe(&prober).await.close();
            }
            vec![session(&factory).await, session(&factory).await]
        },
    )
    .await;

    scenario("fresh factory after a broken one", async || {
        let broken = PeerConnectionFactory::default();
        probe(&broken).await.close();
        drop(broken);
        let factory = PeerConnectionFactory::default();
        vec![session(&factory).await]
    })
    .await;
}
