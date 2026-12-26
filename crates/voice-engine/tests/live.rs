//! End to end through a local Accordance dev server and its mediasoup worker: one client
//! sends a tone, the other must hear it. See `tools/dev-server.env.example`.
//! Run with `cargo test -p voice-engine --test live -- --ignored --nocapture --test-threads=1`
//! (the tests share the two accounts, which can each be in one channel at a time).

use accordance_api::{
    ServerUrl, Session,
    types::{JoinedServer, StreamKind, VoiceStateUpdate},
};
use futures::StreamExt;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio_tungstenite::tungstenite::Message;
use voice_engine::{
    AudioInput, AudioOutput, VideoEncoder, VideoInput, VideoSendOptions, Voice, VoiceOptions,
};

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
    signed_in_via(account, None).await
}

// Log in directly, then open only the one socket under test. An unused
// second join would consume another slot in the server's per-user limit.
async fn signed_in_via(account: u8, relay: Option<&ServerUrl>) -> (Session, JoinedServer) {
    let env = dev_env();
    let server = ServerUrl::parse(
        &std::env::var("ACCORDANCE_TEST_URL")
            .unwrap_or_else(|_| env["ACCORDANCE_TEST_URL"].clone()),
    )
    .unwrap();
    let token = accordance_api::login(
        &server,
        &env[&format!("ACCORDANCE_TEST_IDENTITY_{account}")],
        &env[&format!("ACCORDANCE_TEST_PASSWORD_{account}")],
    )
    .await
    .expect("login");
    let session = Session::connect(relay.unwrap_or(&server), &token)
        .await
        .expect("connect");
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
        ..VoiceOptions::default()
    };

    let (speaker_session, speaker_server) = signed_in(1).await;
    let (listener_session, listener_server) = signed_in(2).await;
    let channel = speaker_server
        .voice_channels()
        .next()
        .expect("a voice channel")
        .id;
    let speaker_id = speaker_server.own_user_id;

    // the listener joins first, so the speaker's producer arrives as a new producer event;
    // the speaker then joins and finds the listener's producer already there
    let listener = Voice::join(&listener_session, channel, tone.clone())
        .await
        .expect("listener joins");
    let speaker = Voice::join(&speaker_session, channel, tone.clone())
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

    // Optional local-only device test. Point both variables at virtual devices
    // in an isolated sound server. The test never selects a physical default.
    if let (Ok(input), Ok(output)) = (
        std::env::var("ACCORDANCE_PREVIEW_INPUT"),
        std::env::var("ACCORDANCE_PREVIEW_OUTPUT"),
    ) {
        use voice_engine::preview::{Operation, Processing};
        assert!(!input.is_empty() && !output.is_empty());
        let monitor = async {
            loop {
                assert!(speaker.microphone_muted());
                assert!(
                    listener
                        .levels()
                        .get(&speaker_id)
                        .copied()
                        .unwrap_or_default()
                        < 0.01
                );
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        };
        let preview = async {
            let record = Operation::begin(Some(&speaker)).expect("muted call");
            assert!(speaker.set_mic_muted(false).await.is_err());
            let clip = record.record(Some(input)).await.expect("private capture");
            for config in [
                None,
                Some(Processing {
                    microphone: Default::default(),
                    dynamics: Default::default(),
                }),
            ] {
                Operation::begin(Some(&speaker))
                    .unwrap()
                    .play(Some(output.clone()), &clip, config)
                    .await
                    .unwrap();
            }
        };
        tokio::select! {
            _ = monitor => unreachable!(),
            _ = preview => assert!(speaker.microphone_muted()),
        }
    }

    speaker.set_mic_muted(false).await.expect("unmute");
    assert!(voice_engine::preview::Operation::begin(Some(&speaker)).is_none());
    wait_for_level(&listener, speaker_id, |level| level > 0.05, "unmuted").await;

    // deafening stops playout only; the received track keeps running, so undeafening
    // plays again without renegotiating
    listener
        .set_state(VoiceStateUpdate {
            mic_muted: Some(true),
            sound_muted: Some(true),
            ..VoiceStateUpdate::default()
        })
        .await
        .expect("deafen");
    tokio::time::sleep(Duration::from_millis(500)).await;
    println!(
        "while deafened, the listener measures RMS {:.3}",
        listener.levels().get(&speaker_id).copied().unwrap_or(0.0)
    );
    listener
        .set_state(VoiceStateUpdate {
            mic_muted: Some(false),
            sound_muted: Some(false),
            ..VoiceStateUpdate::default()
        })
        .await
        .expect("undeafen");
    wait_for_level(&listener, speaker_id, |level| level > 0.05, "undeafened").await;

    let mut speaker = speaker;
    for _ in 0..3 {
        speaker.leave().await.expect("speaker leaves");
        speaker = Voice::join(&speaker_session, channel, tone.clone())
            .await
            .expect("speaker rejoins without waiting for the listener");
        wait_for_level(
            &listener,
            speaker_id,
            |level| level > 0.05,
            "rejoined speaker",
        )
        .await;
        wait_for_level(
            &speaker,
            listener_server.own_user_id,
            |level| level > 0.05,
            "speaker can still hear the listener",
        )
        .await;
    }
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

/// frames received from `user_id`'s screen so far, if it is being received
fn screen_frames(voice: &Voice, user_id: i64) -> Option<u64> {
    voice
        .video()
        .into_iter()
        .find(|video| video.user_id == user_id && video.kind == StreamKind::Screen)
        .map(|video| video.frames)
}

async fn screen_call(
    broken: Arc<Mutex<Option<&'static str>>>,
    viewer_url: Option<&ServerUrl>,
) -> (Voice, Voice, Session, i64) {
    let silent = VoiceOptions {
        input: AudioInput::Tone {
            frequency_hz: 440.0,
        },
        output: AudioOutput::Silent,
        ..VoiceOptions::default()
    };
    let url = relay(broken, Arc::new(Mutex::new(false))).await;
    let (sharer_session, sharer_server) = signed_in_via(1, Some(&url)).await;
    let (viewer_session, _) = signed_in_via(2, viewer_url).await;
    let channel = sharer_server
        .voice_channels()
        .next()
        .expect("a voice channel")
        .id;
    let sharer_id = sharer_server.own_user_id;
    let viewer = Voice::join(
        &viewer_session,
        channel,
        VoiceOptions {
            receive_video: true,
            ..silent.clone()
        },
    )
    .await
    .expect("viewer joins");
    let sharer = Voice::join(&sharer_session, channel, silent)
        .await
        .expect("sharer joins");
    wait_for_level(
        &viewer,
        sharer_id,
        |level| level > 0.05,
        "voice before sharing",
    )
    .await;
    (sharer, viewer, viewer_session, sharer_id)
}

fn test_screen() -> VideoSendOptions {
    VideoSendOptions {
        audio: false,
        kind: StreamKind::Screen,
        input: VideoInput::TestPattern,
        width: 1280,
        height: 720,
        fps: 30,
        codec: None,
        max_bitrate_bps: Some(2_500_000),
        encoder: VideoEncoder::Software,
        device: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local Accordance dev server"]
async fn a_rejected_screen_start_can_be_retried() {
    retry_screen_start(StartFault::Rejected).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local Accordance dev server"]
async fn a_lost_screen_start_reply_allows_retry() {
    retry_screen_start(StartFault::LostReply).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local Accordance dev server"]
async fn a_failed_screen_start_blocks_restart_until_cleanup_succeeds() {
    retry_screen_start(StartFault::LostReplyAndRefusedClose).await;
}

enum StartFault {
    Rejected,
    LostReply,
    LostReplyAndRefusedClose,
}

async fn retry_screen_start(fault: StartFault) {
    let broken = Arc::new(Mutex::new(None));
    let (sharer, viewer, session, sharer_id) = screen_call(Arc::clone(&broken), None).await;
    *broken.lock().unwrap() = Some(match fault {
        StartFault::Rejected => "voice.produce",
        _ => "?voice.produce",
    });
    let start = sharer.send_video(test_screen());
    let check = async {
        // A lost acknowledgement is only meaningful if the server published the screen.
        if !matches!(fault, StartFault::Rejected) {
            while !session
                .get_producers()
                .await
                .unwrap()
                .remote_screen_ids
                .contains(&sharer_id)
            {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            if matches!(fault, StartFault::LostReplyAndRefusedClose) {
                *broken.lock().unwrap() = Some("voice.closeProducer");
            }
        }
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(12), async {
        tokio::join!(start, check)
    })
    .await
    .expect("screen start must finish even with a lost reply");
    *broken.lock().unwrap() = None;
    let error = result.expect_err("the relay broke publication");
    assert!(
        sharer.video_sending().await.is_empty(),
        "capture still running after {error}"
    );
    match fault {
        StartFault::Rejected => assert!(
            matches!(
                error,
                voice_engine::Error::Server(accordance_api::Error::Server(_))
            ),
            "{error}"
        ),
        StartFault::LostReply => assert!(matches!(error, voice_engine::Error::TimedOut), "{error}"),
        StartFault::LostReplyAndRefusedClose => {
            assert!(
                matches!(error, voice_engine::Error::ShareCleanup { .. }),
                "{error}"
            );
            assert!(sharer.send_video(test_screen()).await.is_err());
            sharer
                .stop_video(StreamKind::Screen)
                .await
                .expect("retry cleanup");
        }
    }
    let producers = session.get_producers().await.unwrap();
    assert!(!producers.remote_screen_ids.contains(&sharer_id));
    assert!(producers.remote_audio_ids.contains(&sharer_id));
    wait_for_level(
        &viewer,
        sharer_id,
        |level| level > 0.05,
        "voice after failed start",
    )
    .await;

    // A different size distinguishes the replacement from frames sent before timeout.
    sharer
        .send_video(VideoSendOptions {
            width: 960,
            height: 540,
            ..test_screen()
        })
        .await
        .expect("share restarts");
    // A duplicate request must leave the working share intact.
    assert!(sharer.send_video(test_screen()).await.is_err());
    tokio::time::timeout(Duration::from_secs(15), async {
        while !viewer.video().iter().any(|v| {
            v.user_id == sharer_id
                && v.kind == StreamKind::Screen
                && (v.width, v.height) == (960, 540)
                && v.frames >= 30
        }) {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("replacement reaches viewer");
    sharer
        .stop_video(StreamKind::Screen)
        .await
        .expect("share stops");
    sharer.leave().await.expect("sharer leaves");
    viewer.leave().await.expect("viewer leaves");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local Accordance dev server"]
async fn a_screen_share_starts_stops_and_starts_again() {
    let broken = Arc::new(Mutex::new(None));
    let (sharer, viewer, _session, sharer_id) = screen_call(Arc::clone(&broken), None).await;
    let share = test_screen();

    // Round two starts without waiting for the viewer to process the first
    // close. A different size proves the viewer received the replacement.
    for (round, (width, height)) in [(1280, 720), (960, 540), (1280, 720), (960, 540)]
        .into_iter()
        .enumerate()
    {
        sharer
            .send_video(VideoSendOptions {
                width,
                height,
                ..share.clone()
            })
            .await
            .expect("share starts");
        assert_eq!(sharer.video_sending().await, [StreamKind::Screen]);

        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);

        while !viewer.video().iter().any(|stream| {
            stream.user_id == sharer_id
                && stream.kind == StreamKind::Screen
                && (stream.width, stream.height) == (width, height)
                && stream.frames >= 30
        }) {
            assert!(
                tokio::time::Instant::now() < deadline,
                "round {round}: the viewer got {:?} screen frames after 15 s",
                screen_frames(&viewer, sharer_id)
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }

        println!(
            "round {round}: the viewer decodes the share ({:?})",
            viewer.video()
        );

        if round == 1 {
            // Refuse the close. Voice must still flow while cleanup is pending.
            *broken.lock().unwrap() = Some("voice.closeProducer");
            assert!(sharer.stop_video(StreamKind::Screen).await.is_err());
            assert!(sharer.video_sending().await.is_empty());
            assert!(sharer.send_video(share.clone()).await.is_err());
            *broken.lock().unwrap() = None;
            tokio::time::sleep(Duration::from_millis(500)).await;
            wait_for_level(
                &viewer,
                sharer_id,
                |level| level > 0.05,
                "voice during cleanup",
            )
            .await;
        }
        if round == 2 {
            sharer.set_mic_muted(true).await.unwrap();
            wait_for_level(
                &viewer,
                sharer_id,
                |level| level < 0.01,
                "muted before stop",
            )
            .await;
        }
        if round == 3 {
            // Lose the acknowledgement after the server already closed the screen.
            *broken.lock().unwrap() = Some("?voice.closeProducer");
        }
        sharer
            .stop_video(StreamKind::Screen)
            .await
            .expect("share stops");
        assert!(sharer.video_sending().await.is_empty());

        if round == 3 {
            assert!(broken.lock().unwrap().is_none(), "lost reply was retried");
        }
        if round == 2 {
            assert_eq!(sharer.mic_level(), 0.0, "stopping a share must not unmute");
            sharer.set_mic_muted(false).await.unwrap();
        }
        if round == 0 {
            continue;
        }
        // the server closes the producer and the viewer drops its consumer
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);

        while screen_frames(&viewer, sharer_id).is_some() {
            assert!(
                tokio::time::Instant::now() < deadline,
                "round {round}: the viewer still receives the share 5 s after it stopped"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        wait_for_level(&viewer, sharer_id, |level| level > 0.05, "voice after stop").await;
    }

    sharer.leave().await.expect("sharer leaves");
    viewer.leave().await.expect("viewer leaves");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local Accordance dev server"]
async fn screen_waits_for_viewer_and_recovers_a_lost_resume_reply() {
    let broken = Arc::new(Mutex::new(Some("voice.setConsumerPaused")));
    let url = relay(Arc::clone(&broken), Arc::new(Mutex::new(false))).await;
    let (sharer, viewer, _session, id) = screen_call(Default::default(), Some(&url)).await;
    sharer.send_video(test_screen()).await.unwrap();
    let notice = wait_for_notice(&viewer).await;
    assert_eq!(notice.stream, Some((id, StreamKind::Screen)));
    assert_eq!(notice.problem, voice_engine::RecoveryProblem::Unavailable);
    assert!(screen_frames(&viewer, id).is_none());
    // Require fresh audio level changes so a stale reading cannot pass this test.
    sharer.set_mic_muted(true).await.unwrap();
    wait_for_level(&viewer, id, |v| v < 0.01, "mute during refused resume").await;
    sharer.set_mic_muted(false).await.unwrap();
    wait_for_level(&viewer, id, |v| v > 0.05, "voice during refused resume").await;

    *broken.lock().unwrap() = Some("?voice.setConsumerPaused");
    viewer.retry_recovery(notice);
    tokio::time::timeout(Duration::from_secs(15), async {
        while broken.lock().unwrap().is_some() || screen_frames(&viewer, id).unwrap_or(0) < 30 {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("resume retried and screen visible");
    assert!(viewer.recovery_notice().is_none());
    wait_for_level(&viewer, id, |v| v > 0.05, "voice after screen recovery").await;
    sharer.stop_video(StreamKind::Screen).await.unwrap();
    sharer.leave().await.unwrap();
    viewer.leave().await.unwrap();
}

// Forward the first resume normally, then replay its input for the replacement.
const REPLAY_FIRST_RESUME: &str = "replay first screen resume";

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local Accordance dev server"]
async fn stale_screen_resume_cannot_start_a_replacement() {
    let fault = Arc::new(Mutex::new(Some(REPLAY_FIRST_RESUME)));
    let url = relay(Arc::clone(&fault), Default::default()).await;
    let (sharer, viewer, _, id) = screen_call(Default::default(), Some(&url)).await;
    sharer.send_video(test_screen()).await.unwrap();
    tokio::time::timeout(Duration::from_secs(15), async {
        while screen_frames(&viewer, id).unwrap_or(0) < 5 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("first consumer received video");
    sharer.stop_video(StreamKind::Screen).await.unwrap();
    sharer
        .send_video(VideoSendOptions {
            width: 960,
            height: 540,
            ..test_screen()
        })
        .await
        .unwrap();
    let replacement_visible = || {
        viewer.video().iter().any(|v| {
            v.user_id == id && v.kind == StreamKind::Screen && (v.width, v.height) == (960, 540)
        })
    };
    let notice = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            assert!(
                !replacement_visible(),
                "stale resume started the replacement"
            );
            if let Some(notice) = viewer.recovery_notice() {
                break notice;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("stale resumes refused");
    assert_eq!(notice.stream, Some((id, StreamKind::Screen)));
    assert_eq!(notice.problem, voice_engine::RecoveryProblem::Unavailable);
    *fault.lock().unwrap() = None;
    viewer.retry_recovery(notice);
    tokio::time::timeout(Duration::from_secs(15), async {
        while !replacement_visible() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("replacement resumed with its own ID");
    sharer.stop_video(StreamKind::Screen).await.unwrap();
    sharer.leave().await.unwrap();
    viewer.leave().await.unwrap();
}

async fn wait_for_notice(voice: &Voice) -> voice_engine::RecoveryNotice {
    tokio::time::timeout(Duration::from_secs(12), async {
        loop {
            if let Some(notice) = voice.recovery_notice() {
                return notice;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("recovery notice")
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local Accordance dev server"]
async fn remote_recovery_keeps_voice_and_retries_missing_streams() {
    let (speaker_session, server) = signed_in(1).await;
    let (direct, viewer_server) = signed_in(2).await;
    let id = server.own_user_id;
    let channel = server.voice_channels().next().unwrap().id;
    let tone = VoiceOptions {
        input: AudioInput::Tone {
            frequency_hz: 440.0,
        },
        output: AudioOutput::Silent,
        receive_screens: true,
        ..VoiceOptions::default()
    };
    let speaker = Voice::join(&speaker_session, channel, tone.clone())
        .await
        .unwrap();
    // The relay refuses discovery, but the send connection must still join.
    let broken = Arc::new(Mutex::new(Some("voice.getProducers")));
    let url = relay(broken.clone(), Arc::new(Mutex::new(false))).await;
    let session = Session::connect(&url, &direct.token()).await.unwrap();
    let hello = session.handshake().await.unwrap();
    session
        .join_server(&hello.handshake_hash, None)
        .await
        .unwrap();
    let viewer = Voice::join(
        &session,
        channel,
        VoiceOptions {
            own_user_id: Some(viewer_server.own_user_id),
            join_attempt: Some(42),
            ..tone.clone()
        },
    )
    .await
    .expect("discovery does not block voice");
    wait_for_level(
        &speaker,
        viewer_server.own_user_id,
        |v| v > 0.05,
        "viewer sends during discovery failure",
    )
    .await;
    let notice = wait_for_notice(&viewer).await;
    assert_eq!(notice.stream, None);
    *broken.lock().unwrap() = None;
    viewer.set_share_muted(id, true).await;
    viewer.set_member_volume(id, 0.65).await;
    viewer.retry_recovery(notice);
    wait_for_level(&viewer, id, |v| v > 0.05, "initial voice recovered").await;
    assert!(viewer.recovery_notice().is_none());

    let screen = VideoSendOptions {
        audio: false,
        kind: StreamKind::Screen,
        input: VideoInput::TestPattern,
        width: 640,
        height: 360,
        fps: 15,
        codec: None,
        max_bitrate_bps: Some(1_000_000),
        encoder: VideoEncoder::Software,
        device: None,
    };
    *broken.lock().unwrap() = Some("voice.consume");
    speaker.send_video(screen.clone()).await.unwrap();
    let notice = wait_for_notice(&viewer).await;
    assert_eq!(notice.stream, Some((id, StreamKind::Screen)));
    assert_eq!(notice.problem, voice_engine::RecoveryProblem::Unavailable);
    wait_for_level(&viewer, id, |v| v > 0.05, "voice survives a missing screen").await;

    // Lose the first reply to manual recovery. The timed retry must succeed
    // without requiring another click or replaying the working voice consumer.
    *broken.lock().unwrap() = Some("?voice.consume");
    viewer.retry_recovery(notice);
    tokio::time::timeout(Duration::from_secs(15), async {
        while screen_frames(&viewer, id).is_none() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("automatic screen recovery");
    assert!(broken.lock().unwrap().is_none());
    assert!(viewer.recovery_notice().is_none());
    assert!(viewer.share_muted(id));
    assert_eq!(viewer.member_volume(id), 0.65);
    wait_for_level(&viewer, id, |v| v > 0.05, "voice after screen recovery").await;

    // An in-flight lookup belongs to the old call. Dropping that call after
    // takeover must leave the new one able to hear and receive the share.
    let mut taken = session.on_voice_taken_over().unwrap();
    assert!(taken.wait_started().await);
    *broken.lock().unwrap() = Some("!voice.getProducers");
    speaker.stop_video(StreamKind::Screen).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while screen_frames(&viewer, id).is_some() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("old screen removed");
    let replacement = Voice::join(&direct, channel, tone).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), taken.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    viewer.cancel_recovery();
    drop(viewer);
    speaker.send_video(screen).await.unwrap();
    wait_for_level(&replacement, id, |v| v > 0.05, "voice after takeover").await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while screen_frames(&replacement, id).is_none() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("replacement screen after takeover");
    replacement.leave().await.unwrap();
    speaker.leave().await.unwrap();
}

/// a WebSocket relay to the dev server that renames the procedure in `broken`, so the
/// server refuses it. A leading ! drops the request and ? drops just the first reply.
async fn relay(
    broken: Arc<Mutex<Option<&'static str>>>,
    unreachable: Arc<Mutex<bool>>,
) -> ServerUrl {
    let env = dev_env();
    let target = env["ACCORDANCE_TEST_URL"].replace("http://", "ws://");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());

    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let client = tokio_tungstenite::accept_async(stream).await.unwrap();
            let (server, _) =
                tokio_tungstenite::connect_async(format!("{target}/?connectionParams=1"))
                    .await
                    .unwrap();
            let (to_client, from_client) = client.split();
            let (to_server, from_server) = server.split();
            let unreachable = Arc::clone(&unreachable);
            let lost_reply = Arc::new(Mutex::new(None::<u64>));
            let response = Arc::clone(&lost_reply);
            let request_fault = Arc::clone(&broken);

            tokio::spawn(
                from_server
                    .filter(move |message| {
                        let lost = response.lock().unwrap();
                        let drop_reply = matches!((&*lost, message), (Some(id), Ok(Message::Text(text)))
                            if serde_json::from_str::<serde_json::Value>(text).ok()
                                .and_then(|v| v["id"].as_u64()) == Some(*id));
                        futures::future::ready(!drop_reply)
                    })
                    .map(move |message| {
                        message.map(|message| match &message {
                            // an address reserved for documentation, where nothing answers
                            Message::Text(text) if *unreachable.lock().unwrap() => {
                                Message::text(text.replace("127.0.0.1", "192.0.2.1"))
                            }
                            _ => message,
                        })
                    })
                    .forward(to_client),
            );
            let mut first_resume: Option<serde_json::Value> = None;
            tokio::spawn(
                from_client
                    .map(move |message| {
                        let mut fault = request_fault.lock().unwrap();
                        message.map(|message| match (&message, *fault) {
                            (Message::Text(text), Some(REPLAY_FIRST_RESUME))
                                if text.contains("voice.setConsumerPaused") =>
                            {
                                let mut request: serde_json::Value =
                                    serde_json::from_str(text).unwrap();
                                let input = &mut request["params"]["input"];
                                if let Some(previous) = &mut first_resume {
                                    *input = previous.clone();
                                    // Replay the stale ID once, then the ID-less legacy request.
                                    previous.as_object_mut().unwrap().remove("consumerId");
                                } else {
                                    first_resume = Some(input.clone());
                                }
                                Message::text(request.to_string())
                            }
                            (Message::Text(text), Some(path))
                                if path.starts_with('?') && text.contains(&path[1..]) =>
                            {
                                let mut lost = lost_reply.lock().unwrap();
                                if lost.is_none() {
                                    let request: serde_json::Value =
                                        serde_json::from_str(text).unwrap();
                                    *lost = Some(request["id"].as_u64().unwrap());
                                } else {
                                    // Only a second request counts as a retry.
                                    *fault = None;
                                }
                                message
                            }
                            // a request the server never sees, so never answers
                            (Message::Text(text), Some(path))
                                if path
                                    .strip_prefix('!')
                                    .is_some_and(|path| text.contains(path)) =>
                            {
                                Message::text("PONG")
                            }
                            (Message::Text(text), Some(path)) => {
                                Message::text(text.replace(path, "voice.broken"))
                            }
                            _ => message,
                        })
                    })
                    .forward(to_server),
            );
        }
    });

    ServerUrl::parse(&url).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the local Accordance dev server"]
async fn a_failed_join_leaves_the_channel_and_can_be_retried() {
    let broken = Arc::new(Mutex::new(None));
    let unreachable = Arc::new(Mutex::new(false));
    let url = relay(Arc::clone(&broken), Arc::clone(&unreachable)).await;
    let (session, server) = signed_in_via(1, Some(&url)).await;
    let (watcher, _) = signed_in(2).await;
    let mut leaves = watcher.on_user_leave_voice().expect("subscribe");
    assert!(leaves.wait_started().await);

    let channel = server.voice_channels().next().expect("a voice channel").id;
    let options = VoiceOptions {
        input: AudioInput::Tone {
            frequency_hz: 440.0,
        },
        output: AudioOutput::Silent,
        ..VoiceOptions::default()
    };

    for path in [
        "voice.createProducerTransport",
        "voice.produce",
        "voice.createConsumerTransport",
    ] {
        *broken.lock().unwrap() = Some(path);
        assert!(
            Voice::join(&session, channel, options.clone())
                .await
                .is_err(),
            "{path} was broken"
        );
        *broken.lock().unwrap() = None;

        let left = tokio::time::timeout(
            Duration::from_secs(5),
            leaves.next_as::<accordance_api::types::UserLeftVoice>(),
        )
        .await
        .unwrap_or_else(|_| panic!("no leave after {path} failed"))
        .unwrap()
        .unwrap();
        assert_eq!(left.user_id, server.own_user_id);

        // the connection still works, and the next join is a clean one
        let voice = Voice::join(&session, channel, options.clone())
            .await
            .expect("an immediate retry");
        voice.leave().await.expect("leave");
        leaves
            .next_as::<accordance_api::types::UserLeftVoice>()
            .await
            .unwrap()
            .unwrap();
    }

    // signaling works but the voice port does not answer (the test server has to announce
    // 127.0.0.1, which the relay swaps)
    *unreachable.lock().unwrap() = true;
    assert!(matches!(
        Voice::join(&session, channel, options.clone()).await,
        Err(voice_engine::Error::Unreachable)
    ));
    *unreachable.lock().unwrap() = false;

    let left = tokio::time::timeout(
        Duration::from_secs(5),
        leaves.next_as::<accordance_api::types::UserLeftVoice>(),
    )
    .await
    .expect("no leave after an unreachable voice port")
    .unwrap()
    .unwrap();
    assert_eq!(left.user_id, server.own_user_id);

    *broken.lock().unwrap() = Some("!voice.createConsumerTransport");
    assert!(matches!(
        Voice::join(&session, channel, options.clone()).await,
        Err(voice_engine::Error::TimedOut)
    ));
    *broken.lock().unwrap() = None;
    tokio::time::timeout(
        Duration::from_secs(5),
        leaves.next_as::<accordance_api::types::UserLeftVoice>(),
    )
    .await
    .expect("no leave after a request without an answer");

    Voice::join(&session, channel, options)
        .await
        .expect("a retry once reachable")
        .leave()
        .await
        .expect("leave");
}
