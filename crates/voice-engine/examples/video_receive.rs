//! Receives and decodes the remote webcams and screen shares in the first voice channel
//! (Prototype B step 2) and prints each one's size and decoded frames per second. No
//! microphone or speakers: the input is a muted tone, the output silent.
//!
//! Something has to be sending: `tools/video-sender` (a browser page sending a canvas
//! through mediasoup-client) or the React client with a webcam.
//!
//! `cargo run -p voice-engine --example video_receive -- [--account 1|2] [--seconds 10]`

use accordance_api::{ServerUrl, Session};
use std::{collections::HashMap, time::Duration};
use voice_engine::{AudioInput, AudioOutput, Voice, VoiceOptions};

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

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let env = dev_env();
    let account = argument("--account").unwrap_or_else(|| "1".into());
    let seconds: u32 = argument("--seconds")
        .and_then(|value| value.parse().ok())
        .unwrap_or(10);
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
            receive_video: true,
            ..VoiceOptions::default()
        },
    )
    .await?;

    for second in 1..=seconds {
        tokio::time::sleep(Duration::from_secs(1)).await;

        let video: Vec<String> = voice
            .video()
            .iter()
            .map(|video| {
                format!(
                    "user {} {:?} {}x{} {} fps ({} frames)",
                    video.user_id, video.kind, video.width, video.height, video.fps, video.frames
                )
            })
            .collect();

        if video.is_empty() {
            println!("{second:>2} s: no video decoded yet");
        } else {
            println!("{second:>2} s: {}", video.join("; "));
        }
    }

    println!("{}", voice.diagnostics().await);
    voice.leave().await?;

    Ok(())
}
