//! Writes the libwebrtc inputs for `tools/fixtures/generate.ts`, the native counterpart of
//! the browser capture page:
//!
//!   cargo run -p voice-engine --example capture_fixture -- send     # probes and a send offer
//!   bun tools/fixtures/generate.ts libwebrtc                         # writes the receive offer
//!   cargo run -p voice-engine --example capture_fixture -- answer   # answers it
//!   bun tools/fixtures/generate.ts libwebrtc                         # writes the fixture
//!
//! and for the video receive fixture (`tools/fixtures/generate-video.ts`):
//!
//!   cargo run -p voice-engine --example capture_fixture -- video-probes
//!   bun tools/fixtures/generate-video.ts libwebrtc                   # writes the offers
//!   cargo run -p voice-engine --example capture_fixture -- video-answers
//!   bun tools/fixtures/generate-video.ts libwebrtc                   # writes the fixture

use libwebrtc::{
    MediaType,
    audio_source::{AudioSourceOptions, native::NativeAudioSource},
    media_stream_track::MediaStreamTrack,
    peer_connection::{AnswerOptions, OfferOptions},
    peer_connection_factory::{
        PeerConnectionFactory, RtcConfiguration, native::PeerConnectionFactoryExt,
    },
    rtp_parameters::RtpEncodingParameters,
    rtp_transceiver::{RtpTransceiverDirection, RtpTransceiverInit},
    session_description::{SdpType, SessionDescription},
};
use serde_json::{Value, json};
use std::path::PathBuf;

/// mediasoup-client's probe (`Chrome111.getNativeRtpCapabilities`): an audio transceiver
/// and a video one with an L3T3 scalability mode, which brings in the Dependency
/// Descriptor extension
async fn video_probe(direction: RtpTransceiverDirection) -> String {
    let factory = PeerConnectionFactory::default();
    let pc = factory
        .create_peer_connection(RtcConfiguration::default())
        .unwrap();

    pc.add_transceiver_for_media(MediaType::Audio, init(direction, Vec::new()))
        .unwrap();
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
    .unwrap();

    let offer = pc
        .create_offer(OfferOptions::default())
        .await
        .unwrap()
        .to_string();

    pc.close();
    offer
}

fn write_input(name: &str, data: &Value) {
    std::fs::write(
        inputs(name),
        serde_json::to_string_pretty(data).unwrap() + "\n",
    )
    .unwrap();
    println!("wrote {}", inputs(name).display());
}

fn inputs(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../tools/fixtures/inputs/libwebrtc-{name}.json"))
}

fn init(direction: RtpTransceiverDirection, stream_ids: Vec<String>) -> RtpTransceiverInit {
    RtpTransceiverInit {
        direction,
        stream_ids,
        send_encodings: Vec::new(),
    }
}

async fn probe(direction: RtpTransceiverDirection) -> String {
    // its own factory, as the engine does (see `probes()` in src/native.rs)
    let factory = PeerConnectionFactory::default();
    let pc = factory
        .create_peer_connection(RtcConfiguration::default())
        .unwrap();

    pc.add_transceiver_for_media(MediaType::Audio, init(direction, Vec::new()))
        .unwrap();

    let offer = pc
        .create_offer(OfferOptions::default())
        .await
        .unwrap()
        .to_string();

    pc.close();
    offer
}

#[tokio::main]
async fn main() {
    let step = std::env::args().nth(1).unwrap_or_default();
    let engine = "libwebrtc 0.4.2 (webrtc-sys 0.3.55)";

    match step.as_str() {
        "send" => {
            let recv_probe = probe(RtpTransceiverDirection::RecvOnly).await;
            let send_probe = probe(RtpTransceiverDirection::SendOnly).await;
            let factory = PeerConnectionFactory::default();
            let pc = factory
                .create_peer_connection(RtcConfiguration::default())
                .unwrap();
            let source = NativeAudioSource::new(AudioSourceOptions::default(), 48_000, 1, 100);
            let track = factory.create_audio_track("fixture", source);
            let stream_id = "accordance-fixture".to_owned();
            let transceiver = pc
                .add_transceiver(
                    MediaStreamTrack::Audio(track.clone()),
                    init(RtpTransceiverDirection::SendOnly, vec![stream_id.clone()]),
                )
                .unwrap();
            let offer = pc.create_offer(OfferOptions::default()).await.unwrap();
            let offer_sdp = offer.to_string();

            pc.set_local_description(offer).await.unwrap();

            let data = json!({
                "engine": "libwebrtc",
                "userAgent": engine,
                "recvProbe": recv_probe,
                "sendProbe": send_probe,
                "sendOffer": offer_sdp,
                // libwebrtc exposes no pending local description; it applies the offer
                // unchanged, which is what the engine passes on as well
                "sendLocal": offer_sdp,
                "streamId": stream_id,
                "trackId": track.id(),
                "mid": transceiver.mid().unwrap(),
            });

            std::fs::write(
                inputs("send"),
                serde_json::to_string_pretty(&data).unwrap() + "\n",
            )
            .unwrap();
            println!("wrote {}", inputs("send").display());
        }
        "answer" => {
            let offer: Value =
                serde_json::from_str(&std::fs::read_to_string(inputs("recv-offer")).unwrap())
                    .unwrap();
            let factory = PeerConnectionFactory::default();
            let pc = factory
                .create_peer_connection(RtcConfiguration::default())
                .unwrap();
            let offer =
                SessionDescription::parse(offer["offerSdp"].as_str().unwrap(), SdpType::Offer)
                    .unwrap();

            pc.set_remote_description(offer).await.unwrap();

            let answer = pc
                .create_answer(AnswerOptions::default())
                .await
                .unwrap()
                .to_string();
            let data = json!({ "engine": "libwebrtc", "userAgent": engine, "answerSdp": answer });

            std::fs::write(
                inputs("recv-answer"),
                serde_json::to_string_pretty(&data).unwrap() + "\n",
            )
            .unwrap();
            println!("wrote {}", inputs("recv-answer").display());
        }
        "video-probes" => {
            let data = json!({
                "engine": "libwebrtc",
                "userAgent": engine,
                "recvProbe": video_probe(RtpTransceiverDirection::RecvOnly).await,
                "sendProbe": video_probe(RtpTransceiverDirection::SendOnly).await,
            });

            write_input("video-probes", &data);
        }
        "video-answers" => {
            let offers: Value =
                serde_json::from_str(&std::fs::read_to_string(inputs("video-offers")).unwrap())
                    .unwrap();
            let factory = PeerConnectionFactory::default();
            let pc = factory
                .create_peer_connection(RtcConfiguration::default())
                .unwrap();
            let mut answers = Vec::new();

            // one PeerConnection answering each offer in turn, as a receive transport does
            for offer in offers["offers"].as_array().unwrap() {
                let offer =
                    SessionDescription::parse(offer.as_str().unwrap(), SdpType::Offer).unwrap();

                pc.set_remote_description(offer).await.unwrap();

                let answer = pc.create_answer(AnswerOptions::default()).await.unwrap();

                answers.push(answer.to_string());
                pc.set_local_description(answer).await.unwrap();
            }

            pc.close();
            write_input("video-answers", &json!({ "answers": answers }));
        }
        _ => eprintln!("usage: capture_fixture send|answer|video-probes|video-answers"),
    }
}
