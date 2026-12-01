//! Walks the microphone through what the app does (join, mute, unmute, leave, join again)
//! and prints the engine's state after each step. Found that a second join in the same
//! factory recorded nothing; each join now has its own factory. Opens the real microphone
//! and speakers.
//!
//! `cargo run -p voice-engine --example mic_sequence -- [--account 1|2]`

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

async fn report(step: &str, voice: &Voice) {
    tokio::time::sleep(Duration::from_secs(2)).await;

    let diagnostics = voice.diagnostics().await;
    let state = diagnostics.split(", send").next().unwrap_or_default();
    let sent = diagnostics
        .split("; ")
        .find(|part| part.starts_with("sent ") || part.contains(", sent "))
        .unwrap_or_default();

    println!(
        "{step:<10} own level {:.4} | {state} | {}",
        voice.mic_level(),
        sent.rsplit(", ").next().unwrap_or_default()
    );
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let env = dev_env();
    let account = argument("--account").unwrap_or_else(|| "1".into());
    let server = ServerUrl::parse(&env["ACCORDANCE_TEST_URL"])?;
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
    let options = VoiceOptions {
        input: AudioInput::Microphone,
        output: AudioOutput::Speakers,
        mic_muted: false,
        receive_video: false,
        ..VoiceOptions::default()
    };

    let voice = Voice::join(&session, channel, options.clone()).await?;

    report("joined", &voice).await;
    voice.set_mic_muted(true).await?;
    report("muted", &voice).await;
    voice.set_mic_muted(false).await?;
    report("unmuted", &voice).await;
    voice.leave().await?;
    println!("left");

    let voice = Voice::join(&session, channel, options).await?;

    report("rejoined", &voice).await;
    voice.leave().await?;
    println!("left");

    Ok(())
}
