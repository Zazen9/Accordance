//! Checks that received audio reaches the speakers: one client sends a tone, a second one
//! in the same process listens with `AudioOutput::Speakers` (its own input is a tone too,
//! so no microphone is opened). Prints the level heard and whether WebRTC's playout
//! started. Plays a 440 Hz tone through the speakers for a few seconds.
//!
//! `cargo run -p voice-engine --example playout_check`

use accordance_api::{ServerUrl, Session, types::JoinedServer};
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

async fn signed_in(account: u8) -> Result<(Session, JoinedServer), Box<dyn std::error::Error>> {
    let env = dev_env();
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

    Ok((session, joined))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (speaker_session, speaker_server) = signed_in(1).await?;
    let (listener_session, _) = signed_in(2).await?;
    // the second voice channel, to stay out of the way of anyone in the first
    let channel = speaker_server
        .voice_channels()
        .nth(1)
        .or_else(|| speaker_server.voice_channels().next())
        .ok_or("no voice channel")?
        .id;
    let speaker_id = speaker_server.own_user_id;
    let tone = |frequency_hz| AudioInput::Tone { frequency_hz };

    let listener = Voice::join(
        &listener_session,
        channel,
        VoiceOptions {
            input: tone(660.0),
            output: AudioOutput::Speakers,
            mic_muted: true,
            receive_video: false,
            ..VoiceOptions::default()
        },
    )
    .await?;
    let speaker = Voice::join(
        &speaker_session,
        channel,
        VoiceOptions {
            input: tone(440.0),
            output: AudioOutput::Silent,
            mic_muted: false,
            receive_video: false,
            ..VoiceOptions::default()
        },
    )
    .await?;

    for second in 1..=4 {
        tokio::time::sleep(Duration::from_secs(1)).await;

        let heard = listener.levels().get(&speaker_id).copied().unwrap_or(0.0);

        println!("{second} s: listener hears the speaker at RMS {heard:.3}");
    }

    println!("listener: {}", listener.diagnostics().await);

    speaker.leave().await?;
    listener.leave().await?;

    Ok(())
}
