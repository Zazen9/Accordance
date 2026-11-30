//! End to end through a local Accordance dev server and its mediasoup worker: one client
//! sends a tone, the other must hear it. See `tools/dev-server.env.example`.
//! Run with `cargo test -p voice-engine -- --ignored --nocapture`.

use accordance_api::{ServerUrl, Session, types::JoinedServer};
use std::{collections::HashMap, time::Duration};
use voice_engine::{AudioInput, AudioOutput, Voice, VoiceOptions};

fn dev_env() -> HashMap<String, String> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/dev-server.env.example"
    );
    let mut values: HashMap<String, String> = std::fs::read_to_string(path)
        .expect("tools/dev-server.env.example")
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

async fn signed_in(account: u8) -> (Session, JoinedServer) {
    let env = dev_env();
    let server = ServerUrl::parse(&env["ACCORDANCE_TEST_URL"]).unwrap();
    let token = accordance_api::login(
        &server,
        &env[&format!("ACCORDANCE_TEST_IDENTITY_{account}")],
        &env[&format!("ACCORDANCE_TEST_PASSWORD_{account}")],
    )
    .await
    .expect("login");
    let session = Session::connect(&server, &token).await.expect("connect");
    let handshake = session.handshake().await.expect("handshake");
    let joined = session
        .join_server(&handshake.handshake_hash, None)
        .await
        .expect("joinServer");

    (session, joined)
}

/// waits until `check` holds for the level heard from `user_id`, or gives up
async fn wait_for_level(
    voice: &Voice,
    user_id: i64,
    check: impl Fn(f32) -> bool,
    what: &str,
) -> f32 {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);

    loop {
        let level = voice.levels().get(&user_id).copied().unwrap_or(0.0);

        if check(level) {
            return level;
        }

        if tokio::time::Instant::now() > deadline {
            panic!("{what}: level from user {user_id} is {level} after 15 s");
        }

        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local Accordance dev server"]
async fn a_listener_hears_a_speaker_through_mediasoup() {
    let tone = VoiceOptions {
        input: AudioInput::Tone {
            frequency_hz: 440.0,
        },
        output: AudioOutput::Silent,
        mic_muted: false,
        receive_video: false,
    };

    let (speaker_session, speaker_server) = signed_in(1).await;
    let (listener_session, _) = signed_in(2).await;
    let channel = speaker_server
        .voice_channels()
        .next()
        .expect("a voice channel")
        .id;
    let speaker_id = speaker_server.own_user_id;

    // the listener joins first, so the speaker's producer arrives as a new producer event;
    // the speaker then joins and finds the listener's producer already there
    let listener = Voice::join(&listener_session, channel, tone)
        .await
        .expect("listener joins");
    let speaker = Voice::join(&speaker_session, channel, tone)
        .await
        .expect("speaker joins");

    let heard = wait_for_level(&listener, speaker_id, |level| level > 0.05, "tone").await;

    println!("listener hears the speaker at RMS {heard:.3}");
    println!("listener: {}", listener.diagnostics().await);

    // the speaker measures its own tone; the level is read every 100 ms, so it may lag
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);

    while speaker.mic_level() < 0.05 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the speaker's own level is {} after 5 s",
            speaker.mic_level()
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    println!("speaker's own level {:.3}", speaker.mic_level());

    speaker.set_mic_muted(true).await.expect("mute");

    let muted = wait_for_level(&listener, speaker_id, |level| level < 0.01, "muted").await;

    assert_eq!(speaker.mic_level(), 0.0, "muted speakers report no level");

    println!("after muting, RMS {muted:.4}");

    speaker.set_mic_muted(false).await.expect("unmute");
    wait_for_level(&listener, speaker_id, |level| level > 0.05, "unmuted").await;

    speaker.leave().await.expect("speaker leaves");

    // the server reports the speaker's producer closed, and the listener drops it
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);

    while listener.levels().contains_key(&speaker_id) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the listener still receives the speaker 5 s after they left; {}",
            listener.diagnostics().await
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    listener.leave().await.expect("listener leaves");
}
