//! Compares the port with mediasoup-client 3.26 on every fixture in `tools/fixtures`, made
//! from SDP captured from a real WebRTC engine: `<engine>.json` by
//! `tools/fixtures/generate.ts` (audio send and receive), `<engine>-video.json` by
//! `tools/fixtures/generate-video.ts` (one consumer per server video codec).

use mediasoup_signaling::{CodecOptions, Device, RecvHandler, SendHandler, TransportParameters};
use serde_json::Value;
use std::path::PathBuf;

fn fixtures() -> Vec<(String, Value)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/fixtures");
    let mut found: Vec<(String, Value)> = std::fs::read_dir(&dir)
        .expect("tools/fixtures")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .map(|path| {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(&path).unwrap();

            (name, serde_json::from_str::<Value>(&text).unwrap())
        })
        // other fixtures share the folder, such as the reference chat capture
        .filter(|(_, fixture)| fixture["inputs"].get("routerRtpCapabilities").is_some())
        .collect();

    found.sort_by(|a, b| a.0.cmp(&b.0));
    assert!(!found.is_empty(), "no fixtures in {}", dir.display());

    found
}

#[track_caller]
fn same(fixture: &str, what: &str, actual: &Value, expected: &Value) {
    if actual != expected {
        panic!(
            "{fixture}: {what} differs\n--- rust\n{}\n--- mediasoup-client\n{}",
            serde_json::to_string_pretty(actual).unwrap(),
            serde_json::to_string_pretty(expected).unwrap()
        );
    }
}

#[track_caller]
fn same_text(fixture: &str, what: &str, actual: &str, expected: &str) {
    if actual != expected {
        let first = actual
            .lines()
            .zip(expected.lines())
            .position(|(a, b)| a != b)
            .unwrap_or_else(|| actual.lines().count().min(expected.lines().count()));

        panic!(
            "{fixture}: {what} differs from line {}\n--- rust\n{actual}\n--- mediasoup-client\n{expected}",
            first + 1
        );
    }
}

/// accordance/apps/client/src/components/voice-provider/index.tsx, the microphone producer
fn accordance_mic_options() -> CodecOptions {
    CodecOptions {
        opus_stereo: Some(false),
        opus_fec: Some(true),
        opus_dtx: Some(false),
        opus_max_playback_rate: Some(48000),
        opus_max_average_bitrate: Some(128000),
        ..CodecOptions::default()
    }
}

/// the audio send and receive fixtures
fn audio_fixtures() -> Vec<(String, Value)> {
    fixtures()
        .into_iter()
        .filter(|(_, fixture)| fixture["expected"].get("send").is_some())
        .collect()
}

/// the video receive fixtures
fn video_fixtures() -> Vec<(String, Value)> {
    fixtures()
        .into_iter()
        .filter(|(_, fixture)| fixture["expected"].get("receives").is_some())
        .collect()
}

fn load(fixture: &Value) -> Device {
    let inputs = &fixture["inputs"];

    Device::load(
        &inputs["routerRtpCapabilities"],
        inputs["recvProbe"].as_str().unwrap(),
        inputs["sendProbe"].as_str().unwrap(),
    )
    .expect("Device::load")
}

#[test]
fn device_load_matches() {
    for (name, fixture) in fixtures() {
        let device = load(&fixture);
        let expected = &fixture["expected"];

        same(
            &name,
            "normalized router capabilities",
            device.router_rtp_capabilities(),
            &expected["normalizedRouterRtpCapabilities"],
        );
        same(
            &name,
            "native recv capabilities",
            device.native_recv_rtp_capabilities(),
            &expected["nativeRecvRtpCapabilities"],
        );
        same(
            &name,
            "native send capabilities",
            device.native_send_rtp_capabilities(),
            &expected["nativeSendRtpCapabilities"],
        );
        same(
            &name,
            "recv capabilities",
            device.recv_rtp_capabilities(),
            &expected["recvRtpCapabilities"],
        );
        same(
            &name,
            "send capabilities",
            device.send_rtp_capabilities(),
            &expected["sendRtpCapabilities"],
        );
        assert_eq!(
            Value::Bool(device.can_produce("audio")),
            expected["canProduceAudio"],
            "{name}: can produce audio"
        );

        if let Some(can_produce_video) = expected.get("canProduceVideo") {
            assert_eq!(
                &Value::Bool(device.can_produce("video")),
                can_produce_video,
                "{name}: can produce video"
            );
        }
    }
}

#[test]
fn send_matches() {
    for (name, fixture) in audio_fixtures() {
        let device = load(&fixture);
        let inputs = &fixture["inputs"];
        let expected = &fixture["expected"]["send"];
        let mut handler =
            SendHandler::new(TransportParameters::from_json(&inputs["producerTransport"]));

        let prepared = handler
            .prepare_send(&device, "audio", inputs["sendOffer"].as_str().unwrap())
            .expect("prepare_send");

        same(
            &name,
            "send extended capabilities",
            &prepared.extended_rtp_capabilities,
            &expected["extendedRtpCapabilities"],
        );
        same(
            &name,
            "send dtls parameters",
            prepared
                .dtls_parameters
                .as_ref()
                .expect("first send connects"),
            &expected["dtlsParameters"],
        );

        let completed = handler
            .complete_send(
                prepared,
                inputs["sendLocal"].as_str().unwrap(),
                inputs["mid"].as_str().unwrap(),
                inputs["streamId"].as_str().unwrap(),
                inputs["trackId"].as_str().unwrap(),
                Some(&accordance_mic_options()),
            )
            .expect("complete_send");

        same(
            &name,
            "produce rtp parameters",
            &completed.rtp_parameters,
            &expected["rtpParameters"],
        );
        same_text(
            &name,
            "send answer sdp",
            &completed.answer_sdp,
            expected["answerSdp"].as_str().unwrap(),
        );
    }
}

#[test]
fn receive_matches() {
    for (name, fixture) in audio_fixtures() {
        let device = load(&fixture);
        let inputs = &fixture["inputs"];
        let expected = &fixture["expected"]["receive"];
        let consumer = &inputs["consumer"];
        let mut handler =
            RecvHandler::new(TransportParameters::from_json(&inputs["consumerTransport"]));

        let prepared = handler
            .prepare_receive(
                &device,
                "audio",
                consumer["id"].as_str().unwrap(),
                &consumer["rtpParameters"],
            )
            .expect("prepare_receive");

        same(
            &name,
            "normalized consumer rtp parameters",
            prepared.rtp_parameters(),
            &expected["normalizedRtpParameters"],
        );
        same_text(
            &name,
            "receive offer sdp",
            &prepared.offer_sdp,
            expected["offerSdp"].as_str().unwrap(),
        );

        let completed = handler
            .complete_receive(prepared, inputs["recvAnswer"].as_str().unwrap())
            .expect("complete_receive");

        same_text(
            &name,
            "receive answer sdp",
            &completed.answer_sdp,
            expected["answerSdp"].as_str().unwrap(),
        );
        same(
            &name,
            "receive dtls parameters",
            completed
                .dtls_parameters
                .as_ref()
                .expect("first receive connects"),
            &expected["dtlsParameters"],
        );
    }
}

/// every consumer in order on one receiving transport, as the React client receives
/// several webcams and screen shares
#[test]
fn video_receive_matches() {
    let fixtures = video_fixtures();

    assert!(!fixtures.is_empty(), "no video fixtures");

    for (name, fixture) in fixtures {
        let device = load(&fixture);
        let inputs = &fixture["inputs"];
        let consumers: Vec<&Value> = inputs["consumers"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| entry["canConsume"] == Value::Bool(true))
            .map(|entry| &entry["consumer"])
            .collect();
        let expected = fixture["expected"]["receives"].as_array().unwrap();
        let answers = inputs["answers"].as_array().unwrap();
        let mut handler =
            RecvHandler::new(TransportParameters::from_json(&inputs["consumerTransport"]));

        assert_eq!(consumers.len(), expected.len(), "{name}: consumers");

        for (index, consumer) in consumers.into_iter().enumerate() {
            let expected = &expected[index];
            let mime_type = consumer["rtpParameters"]["codecs"][0]["mimeType"]
                .as_str()
                .unwrap_or_default();
            let step = format!("{name} #{index} ({mime_type})");
            let prepared = handler
                .prepare_receive(
                    &device,
                    consumer["kind"].as_str().unwrap(),
                    consumer["id"].as_str().unwrap(),
                    &consumer["rtpParameters"],
                )
                .expect("prepare_receive");

            assert_eq!(
                Value::String(prepared.local_id.clone()),
                expected["localId"],
                "{step}: local id"
            );
            same(
                &step,
                "normalized consumer rtp parameters",
                prepared.rtp_parameters(),
                &expected["normalizedRtpParameters"],
            );
            same_text(
                &step,
                "receive offer sdp",
                &prepared.offer_sdp,
                expected["offerSdp"].as_str().unwrap(),
            );

            let completed = handler
                .complete_receive(prepared, answers[index].as_str().unwrap())
                .expect("complete_receive");

            same_text(
                &step,
                "receive answer sdp",
                &completed.answer_sdp,
                expected["answerSdp"].as_str().unwrap(),
            );

            // only the first receive connects the transport
            match (index, completed.dtls_parameters) {
                (0, Some(dtls)) => {
                    same(&step, "dtls parameters", &dtls, &expected["dtlsParameters"])
                }
                (0, None) => panic!("{step}: the first receive did not connect"),
                (_, Some(_)) => panic!("{step}: a later receive connected again"),
                (_, None) => {}
            }
        }
    }
}

#[test]
fn closing_an_already_closed_media_section_keeps_the_same_offer() {
    let (_, fixture) = video_fixtures().into_iter().next().unwrap();
    let device = load(&fixture);
    let inputs = &fixture["inputs"];
    let mut handler =
        RecvHandler::new(TransportParameters::from_json(&inputs["consumerTransport"]));
    let consumers = inputs["consumers"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["canConsume"] == Value::Bool(true))
        .map(|entry| &entry["consumer"]);
    let mut mids = Vec::new();
    for consumer in consumers.take(2) {
        let prepared = handler
            .prepare_receive(
                &device,
                consumer["kind"].as_str().unwrap(),
                consumer["id"].as_str().unwrap(),
                &consumer["rtpParameters"],
            )
            .unwrap();
        let mid = prepared.local_id.clone();
        handler
            .complete_receive(prepared, inputs["answers"][mids.len()].as_str().unwrap())
            .unwrap();
        mids.push(mid);
    }

    let first = handler.stop_receiving(&mids[1]).unwrap();
    let retry = handler.stop_receiving(&mids[1]).unwrap();
    let media = |offer: &str| {
        offer
            .lines()
            .filter(|line| !line.starts_with("o="))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(media(&first), media(&retry));
    assert!(retry.lines().any(|line| line.starts_with("m=video 0 ")));
}
