//! The desktop half of the desktop/web cross check: joins the first voice channel with a
//! tone, waits to hear the other client's tone, then stays until that client leaves.
//! The web half is the "Cross check" button on `tools/web-voice-check`, signed in as the
//! other test account.
//!
//! `cargo run -p voice-engine --example cross_check -- [--account 1|2] [--wait <seconds>]`
//!
//! Prints `PASS` or `FAIL ...` and exits non-zero on failure. Gives up after `--wait`
//! seconds (90 by default; longer when a person drives the other side).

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

/// the loudest remote user heard, if any is above `threshold`
fn heard(voice: &Voice, threshold: f32) -> Option<(i64, f32)> {
    voice
        .levels()
        .into_iter()
        .filter(|(_, level)| *level > threshold)
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

async fn check(voice: &Voice, wait: Duration) -> Result<(), String> {
    let deadline = tokio::time::Instant::now() + wait;

    println!("joined; waiting to hear the other client (the page's Cross check, or the app)");

    let (remote_id, level) = loop {
        if let Some(found) = heard(voice, 0.05) {
            break found;
        }

        if tokio::time::Instant::now() > deadline {
            return Err(format!("heard nothing; {}", voice.diagnostics().await));
        }

        tokio::time::sleep(Duration::from_millis(100)).await;
    };

    println!("hears user {remote_id} at RMS {level:.3}");

    // stay until the web client has heard us and left
    while voice.levels().contains_key(&remote_id) {
        if tokio::time::Instant::now() > deadline {
            return Err("the web client did not leave".into());
        }

        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    println!("user {remote_id} left");

    Ok(())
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

    let voice = Voice::join(
        &session,
        channel,
        VoiceOptions {
            input: AudioInput::Tone {
                frequency_hz: 440.0,
            },
            output: AudioOutput::Silent,
            mic_muted: false,
            receive_video: false,
            ..VoiceOptions::default()
        },
    )
    .await?;

    let wait = argument("--wait")
        .and_then(|seconds| seconds.parse().ok())
        .map_or(Duration::from_secs(90), Duration::from_secs);
    let result = check(&voice, wait).await;

    voice.leave().await?;

    match result {
        Ok(()) => {
            println!("PASS");
            Ok(())
        }
        Err(error) => {
            println!("FAIL {error}");
            std::process::exit(1);
        }
    }
}
