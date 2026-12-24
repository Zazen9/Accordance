//! Joins again and again in one process, as the app does, with a chosen microphone, and
//! checks from a second account that its sound arrives. Covers each microphone processing
//! choice, and joining muted then unmuting.
//!
//! `cargo run -p voice-engine --example mic_stress -- --input <id> [--rounds 3]`
//! (`mic_check -- --devices` lists ids; `ACCORDANCE_TEST_URL` overrides the dev server)

use accordance_api::{ServerUrl, Session, types::JoinedServer};
use std::{collections::HashMap, time::Duration};
use voice_engine::{AudioInput, AudioOutput, MicrophoneSettings, Voice, VoiceOptions};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn argument(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();

    args.iter()
        .position(|arg| arg == name)
        .and_then(|index| args.get(index + 1).cloned())
}

async fn sign_in(account: u8) -> Result<(Session, JoinedServer)> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/dev-server.env.example"
    );
    let file = std::fs::read_to_string(path)?;
    let env: HashMap<&str, &str> = file
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .collect();
    let url = std::env::var("ACCORDANCE_TEST_URL")
        .unwrap_or_else(|_| env["ACCORDANCE_TEST_URL"].to_owned());
    let server = ServerUrl::parse(&url)?;
    let token = accordance_api::login(
        &server,
        env[format!("ACCORDANCE_TEST_IDENTITY_{account}").as_str()],
        env[format!("ACCORDANCE_TEST_PASSWORD_{account}").as_str()],
    )
    .await?;
    let session = Session::connect(&server, &token).await?;
    let handshake = session.handshake().await?;
    let joined = session.join_server(&handshake.handshake_hash, None).await?;

    Ok((session, joined))
}

/// the loudest level the listener hears from anyone within a second and a half
async fn heard(listener: &Voice) -> f32 {
    let mut loudest = 0f32;

    for _ in 0..15 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        loudest = listener.levels().values().copied().fold(loudest, f32::max);
    }

    loudest
}

#[tokio::main]
async fn main() -> Result<()> {
    let rounds: u32 = argument("--rounds").map_or(Ok(3), |value| value.parse())?;
    let (speaker, joined) = sign_in(1).await?;
    let (listener, _) = sign_in(2).await?;
    let channel = joined.voice_channels().next().ok_or("no voice channel")?.id;
    let listening = Voice::join(
        &listener,
        channel,
        VoiceOptions {
            input: AudioInput::Tone {
                frequency_hz: 440.0,
            },
            output: AudioOutput::Silent,
            mic_muted: true,
            ..VoiceOptions::default()
        },
    )
    .await?;
    let mut failures = 0;

    for round in 1..=rounds {
        for bits in 0..8u8 {
            for join_muted in [false, true] {
                let microphone = MicrophoneSettings {
                    noise_gate: bits & 1 != 0,
                    echo_cancellation: bits & 2 == 0,
                    voice_isolation: bits & 4 == 0,
                    ..MicrophoneSettings::default()
                };
                let options = VoiceOptions {
                    microphone,
                    output: AudioOutput::Speakers,
                    mic_muted: join_muted,
                    input_device: argument("--input"),
                    ..VoiceOptions::default()
                };
                let voice = Voice::join(&speaker, channel, options).await?;

                let silent = if join_muted {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    let level = heard(&listening).await;

                    voice.set_mic_muted(false).await?;
                    Some(level)
                } else {
                    None
                };

                tokio::time::sleep(Duration::from_millis(1500)).await;
                let level = heard(&listening).await;
                let failed = level < 0.005 || silent.is_some_and(|level| level > 0.005);

                failures += u32::from(failed);
                println!(
                    "{} round {round} gate {} echo {} isolation {} join muted {join_muted}: heard {level:.4}, while muted {silent:?}",
                    if failed { "FAIL" } else { "ok" },
                    microphone.noise_gate,
                    microphone.echo_cancellation,
                    microphone.voice_isolation,
                );

                if failed {
                    println!("  {}", voice.diagnostics().await);
                }

                if round == 1 && bits == 0 && !join_muted {
                    // With a steady test input, moving the threshold during a call
                    // must suppress outgoing audio while the pre-gate meter still reads it.
                    voice.apply_live_microphone(
                        MicrophoneSettings {
                            noise_gate: true,
                            gate_threshold_dbfs: 0,
                            ..microphone
                        }
                        .live(),
                    );
                    tokio::time::sleep(Duration::from_millis(700)).await;
                    let gated = heard(&listening).await;
                    let input = voice.microphone_input_level();

                    voice.apply_live_microphone(
                        MicrophoneSettings {
                            noise_gate: true,
                            gate_threshold_dbfs: -72,
                            ..microphone
                        }
                        .live(),
                    );
                    tokio::time::sleep(Duration::from_millis(700)).await;
                    let reopened = heard(&listening).await;
                    let failed = gated > 0.005 || input < 0.005 || reopened < 0.005;
                    failures += u32::from(failed);
                    println!(
                        "{} live gate: input {input:.4}, gated {gated:.4}, reopened {reopened:.4}",
                        if failed { "FAIL" } else { "ok" },
                    );
                }

                voice.leave().await?;
            }
        }
    }

    listening.leave().await?;
    println!("{failures} failures");

    if failures > 0 {
        return Err("the microphone was not heard every time".into());
    }

    Ok(())
}
