//! Prototype B step 3, option d: a remote webcam or screen share drawn by Dioxus's native
//! renderer (Blitz) as a GPU texture. Each new decoded frame's three I420 planes are
//! uploaded to the GPU once and converted to RGB by a shader straight into a texture the
//! size of the `<canvas>`, which Vello composites into the page. No webview, no copies
//! through a browser. Prints what it displayed once a second.
//!
//! `cargo run --release -p blitz-video -- [--account 1|2]`
//!
//! Something has to be sending: `tools/video-sender` or the React client.

use accordance_api::{ServerUrl, Session};
use blitz_screen::VideoSource;
use dioxus::prelude::*;
use dioxus_native::use_wgpu;
use std::{collections::HashMap, sync::OnceLock, time::Duration};
use voice_engine::{AudioInput, AudioOutput, Voice, VoiceOptions};

/// the joined voice channel, for the paint source
static VOICE: OnceLock<Voice> = OnceLock::new();

fn dev_env() -> HashMap<String, String> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../dev-server.env.example");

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

async fn join() -> Result<String, String> {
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
    .await
    .map_err(|e| e.to_string())?;
    let session = Session::connect(&server, &token)
        .await
        .map_err(|e| e.to_string())?;
    let handshake = session.handshake().await.map_err(|e| e.to_string())?;
    let joined = session
        .join_server(&handshake.handshake_hash, None)
        .await
        .map_err(|e| e.to_string())?;
    let channel = joined.voice_channels().next().ok_or("no voice channel")?;
    let voice = Voice::join(
        &session,
        channel.id,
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
    .await
    .map_err(|e| e.to_string())?;

    let _ = VOICE.set(voice);

    Ok(format!("in \"{}\"", channel.name))
}

/// the newest frame of the first remote video
fn latest_frame() -> Option<std::sync::Arc<voice_engine::VideoFrame>> {
    let voice = VOICE.get()?;
    let video = voice
        .video()
        .into_iter()
        .max_by_key(|video| u64::from(video.width) * u64::from(video.height))?;

    voice.latest_frame(video.user_id, video.kind)
}

fn main() {
    dioxus_native::launch(App);
}

#[component]
fn App() -> Element {
    let mut status = use_signal(|| "joining…".to_owned());
    // bumped when a new frame arrives, so Blitz paints again
    let mut sequence = use_signal(|| 0u64);
    let source = use_wgpu(|| VideoSource::new(latest_frame, Default::default(), true));

    use_future(move || async move {
        match join().await {
            Ok(text) => status.set(text),
            Err(error) => status.set(format!("could not join: {error}")),
        }
    });

    // asks for a repaint whenever the engine has a newer frame; a 4 ms check is well
    // under a frame at 60 fps and costs next to nothing
    use_future(move || async move {
        loop {
            tokio::time::sleep(Duration::from_millis(4)).await;

            if let Some(frame) = latest_frame()
                && frame.sequence != *sequence.peek()
            {
                sequence.set(frame.sequence);
            }
        }
    });

    rsx! {
        div { style: "background: #111; color: #ddd; font-family: sans-serif; padding: 8px;",
            p { "{status}, frame {sequence}" }
            canvas {
                "src": "{source}",
                "data-frame": "{sequence}",
                style: "width: calc(100vw - 16px); height: calc(100vh - 70px); display: block;",
            }
        }
    }
}
