//! Sends a generated moving pattern from the native engine as a screen share (or webcam)
//! and prints what the encoder does each second: size, frame rate, the encoder in use and
//! any quality limitation. The desktop-to-desktop counterpart of `tools/video-sender`;
//! receive it with `examples/video_receive.rs` or `tools/blitz-video` on another account.
//!
//! `cargo run --release -p voice-engine --example video_send -- [--account 1|2]
//!     [--width 1920] [--height 1080] [--fps 60] [--codec video/H264] [--kbps 8000]
//!     [--kind screen|video] [--encoder auto|software|hardware] [--input pattern|screen|camera]
//!     [--seconds 30] [--device /dev/video0]`
//!
//! `--input camera --kind video` sends a webcam (needs `--features camera`; `--device`
//! picks one, the first by default).
//!
//! `--input screen` shares the desktop or a window chosen in the system's share picker,
//! scaled to fit inside the size (needs `--features vaapi` and H264).
//!
//! `--audio yes` sends the computer's sound with it (Linux).
//!
//! `LIVEKIT_PREFERRED_HW_ENCODER=vaapi` asks for VA-API encoding (H264 only).

use accordance_api::{
    ServerUrl, Session,
    types::{StreamKind, VoiceStateUpdate},
};
use std::{collections::HashMap, time::Duration};
use voice_engine::{
    AudioInput, AudioOutput, VideoEncoder, VideoInput, VideoSendOptions, Voice, VoiceOptions,
};

fn dev_env() -> HashMap<String, String> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/dev-server.env.example"
    );

    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned()))
        .collect()
}

fn argument(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();

    args.iter()
        .position(|arg| arg == name)
        .and_then(|index| args.get(index + 1).cloned())
}

fn number(name: &str, fallback: u32) -> u32 {
    argument(name)
        .and_then(|value| value.parse().ok())
        .unwrap_or(fallback)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let env = dev_env();
    let account = argument("--account").unwrap_or_else(|| "1".into());
    let server_url =
        std::env::var("ACCORDANCE_TEST_URL").unwrap_or_else(|_| env["ACCORDANCE_TEST_URL"].clone());
    let server = ServerUrl::parse(&server_url)?;
    let token = accordance_api::login(
        &server,
        &env[&format!("ACCORDANCE_TEST_IDENTITY_{account}")],
        &env[&format!("ACCORDANCE_TEST_PASSWORD_{account}")],
    )
    .await?;
    let session = Session::connect(&server, &token).await?;
    let handshake = session.handshake().await?;
    let joined = session.join_server(&handshake.handshake_hash, None).await?;
    let channel = joined.voice_channels().next().ok_or("no voice channel")?.id;
    let voice = Voice::join(
        &session,
        channel,
        VoiceOptions {
            input: AudioInput::Tone {
                frequency_hz: 440.0,
            },
            output: AudioOutput::Silent,
            mic_muted: true,
            receive_video: false,
            ..VoiceOptions::default()
        },
    )
    .await?;
    let options = VideoSendOptions {
        audio: false,
        kind: match argument("--kind").as_deref() {
            Some("video") => StreamKind::Video,
            _ => StreamKind::Screen,
        },
        input: match argument("--input").as_deref() {
            Some("screen") => VideoInput::Screen,
            Some("camera") => VideoInput::Camera,
            _ => VideoInput::TestPattern,
        },
        width: number("--width", 1920),
        height: number("--height", 1080),
        fps: number("--fps", 60),
        codec: Some(argument("--codec").unwrap_or_else(|| "video/H264".into())),
        max_bitrate_bps: Some(u64::from(number("--kbps", 8000)) * 1000),
        encoder: match argument("--encoder").as_deref() {
            Some("software") => VideoEncoder::Software,
            Some("hardware") => VideoEncoder::Hardware,
            _ => VideoEncoder::Auto,
        },
        device: argument("--device"),
    };

    println!(
        "encoder backends available: {:?}",
        libwebrtc::rtp_sender::VideoEncoderBackend::list_available()
            .into_iter()
            .collect::<Vec<_>>()
    );
    println!(
        "sending {:?} {}x{}@{} as {} up to {} kb/s",
        options.kind,
        options.width,
        options.height,
        options.fps,
        options.codec.as_deref().unwrap_or("the first codec"),
        options.max_bitrate_bps.unwrap_or(0) / 1000
    );
    let kind = options.kind;

    voice.send_video(options).await?;

    // `--audio yes`: the computer's sound with it
    if argument("--audio").as_deref() == Some("yes") {
        println!("share audio: {:?}", voice.send_screen_audio().await);
    }

    // as the clients do, so others show the share
    let flag = |on: bool| match kind {
        StreamKind::Screen => VoiceStateUpdate {
            sharing_screen: Some(on),
            ..VoiceStateUpdate::default()
        },
        _ => VoiceStateUpdate {
            webcam_enabled: Some(on),
            ..VoiceStateUpdate::default()
        },
    };

    voice.set_state(flag(true)).await?;

    for second in 1..=number("--seconds", 30) {
        tokio::time::sleep(Duration::from_secs(1)).await;

        for error in voice.video_errors() {
            println!("{second:>2} s: error: {error}");
        }

        for sent in voice.video_sent().await {
            println!(
                "{second:>2} s: sent {}x{} {:.0} fps ({} encoded, {} sent), encoder {} \
                 (power efficient {}), limited by {}, target {:.0} kb/s",
                sent.width,
                sent.height,
                sent.fps,
                sent.frames_encoded,
                sent.frames_sent,
                sent.encoder,
                sent.power_efficient,
                sent.quality_limitation,
                sent.target_bitrate / 1000.0
            );
        }
    }

    voice.leave().await?;

    Ok(())
}
