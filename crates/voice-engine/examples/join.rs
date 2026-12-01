//! Joins a voice channel with the real microphone and speakers, as a manual check that
//! the desktop engine can talk to people on the React web client.
//!
//! `cargo run -p voice-engine --example join -- [--account 1|2] [--channel <id>] [--muted]
//! [--tone]`
//!
//! `--tone` sends a 440 Hz tone and plays nothing, for a second participant in UI checks
//! without touching the microphone or speakers.
//!
//! Accounts and the server address come from `tools/dev-server.env.example` (or
//! `ACCORDANCE_TEST_*` environment variables). Stops on Ctrl-C and leaves cleanly.

use accordance_api::{ServerUrl, Session};
use std::{collections::HashMap, time::Duration};
use voice_engine::{AudioInput, AudioOutput, Voice, VoiceOptions};

fn dev_env() -> HashMap<String, String> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/dev-server.env.example"
    );
    let mut values: HashMap<String, String> = std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned()))
        .collect();

    for (key, value) in std::env::vars() {
        if key.starts_with("ACCORDANCE_TEST_") {
            values.insert(key, value);
        }
    }

    values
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
    let muted = std::env::args().any(|arg| arg == "--muted");
    let tone = std::env::args().any(|arg| arg == "--tone");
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

    let channel = match argument("--channel") {
        Some(id) => joined.channels.iter().find(|c| c.id.to_string() == id),
        None => joined.voice_channels().next(),
    }
    .ok_or("no such voice channel")?;

    println!(
        "joining \"{}\" on {} as {}",
        channel.name,
        joined.server_name,
        joined.user_name(joined.own_user_id).unwrap_or("?")
    );

    let voice = Voice::join(
        &session,
        channel.id,
        VoiceOptions {
            input: if tone {
                AudioInput::Tone {
                    frequency_hz: 440.0,
                }
            } else {
                AudioInput::Microphone
            },
            output: if tone {
                AudioOutput::Silent
            } else {
                AudioOutput::Speakers
            },
            mic_muted: muted,
            receive_video: false,
            ..VoiceOptions::default()
        },
    )
    .await?;

    println!(
        "in the channel{}; Ctrl-C to leave",
        if muted { " (muted)" } else { "" }
    );

    let mut ticker = tokio::time::interval(Duration::from_secs(1));

    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            _ = ticker.tick() => {
                let mut heard: Vec<String> = voice
                    .levels()
                    .into_iter()
                    .map(|(id, level)| {
                        let name = joined.user_name(id).unwrap_or("someone");
                        let bar = "#".repeat((level * 60.0).min(30.0) as usize);

                        format!("{name} {bar}")
                    })
                    .collect();

                heard.sort();

                let own = voice.mic_level();
                let own_db = if own > 0.0 { 20.0 * own.log10() } else { f32::NEG_INFINITY };
                let others = if heard.is_empty() {
                    "nobody else is talking".to_owned()
                } else {
                    heard.join("   ")
                };

                println!("you {own:.4} ({own_db:.1} dBFS)   {others}");
            }
        }
    }

    println!("leaving");
    voice.leave().await?;

    Ok(())
}
