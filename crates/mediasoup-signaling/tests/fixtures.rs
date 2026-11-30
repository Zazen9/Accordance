//! Compares the port with mediasoup-client 3.26 on every fixture in `tools/fixtures`
//! (made by `tools/fixtures/generate.ts` from SDP captured from a real WebRTC engine).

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

            (name, serde_json::from_str(&text).unwrap())
        })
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
    }
}

#[test]
fn send_matches() {
    for (name, fixture) in fixtures() {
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
    for (name, fixture) in fixtures() {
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
