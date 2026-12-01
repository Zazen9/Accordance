//! Joins the first voice channel with the real microphone for a few seconds (nothing is
//! played or kept) and prints the level the engine measures and the device module state,
//! to find out why a microphone is silent.
//!
//! `cargo run -p voice-engine --example mic_check -- [--account 1|2] [--seconds 5] [--speakers]
//! [--devices] [--input <id>] [--output <id>]`
//!
//! `--speakers` also plays the channel, as the app does. `--devices` lists the devices
//! first from a separate factory, as the app's device picker does, which checks that the
//! listing leaves the session's microphone working. `--input` and `--output` pick devices
//! by the ids that listing prints. `ACCORDANCE_TEST_URL` overrides the dev server.

use accordance_api::{ServerUrl, Session};
use std::{collections::HashMap, time::Duration};
use voice_engine::{AudioInput, AudioOutput, Voice, VoiceOptions, audio_devices};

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
        .unwrap_or(5);
    let server = ServerUrl::parse(
        &std::env::var("ACCORDANCE_TEST_URL")
            .unwrap_or_else(|_| env["ACCORDANCE_TEST_URL"].clone()),
    )?;

    if std::env::args().any(|arg| arg == "--devices") {
        let found = audio_devices().await?;

        for (kind, list) in [("input", &found.inputs), ("output", &found.outputs)] {
            for device in list {
                println!("{kind}: {} (id {:?})", device.name, device.id);
            }
        }
    }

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
            input: AudioInput::Microphone,
            output: if std::env::args().any(|arg| arg == "--speakers") {
                AudioOutput::Speakers
            } else {
                AudioOutput::Silent
            },
            mic_muted: false,
            receive_video: false,
            input_device: argument("--input"),
            output_device: argument("--output"),
            ..VoiceOptions::default()
        },
    )
    .await?;

    for _ in 0..seconds {
        tokio::time::sleep(Duration::from_secs(1)).await;

        let level = voice.mic_level();
        let db = 20.0 * level.max(1e-6).log10();

        println!("mic {level:.4} ({db:.1} dBFS)");
    }

    println!("{}", voice.diagnostics().await);
    voice.leave().await?;

    Ok(())
}
