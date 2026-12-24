//! Exercises the Dioxus key handler and both local and remote tracks.
//! Use the same disposable server and ACCORDANCE_TEST_* accounts as voice-engine.
use super::*;
use accordance_api::ServerUrl;
use std::{env, time::Duration};
use voice_engine::{AudioInput, AudioOutput, VoiceOptions};

async fn join(account: u8) -> (Session, Rc<Voice>, i64) {
    let url = ServerUrl::parse(&env::var("ACCORDANCE_TEST_URL").unwrap()).unwrap();
    let token = accordance_api::login(
        &url,
        &env::var(format!("ACCORDANCE_TEST_IDENTITY_{account}")).unwrap(),
        &env::var(format!("ACCORDANCE_TEST_PASSWORD_{account}")).unwrap(),
    )
    .await
    .unwrap();
    let session = Session::connect(&url, &token).await.unwrap();
    let handshake = session.handshake().await.unwrap();
    let server = session
        .join_server(&handshake.handshake_hash, None)
        .await
        .unwrap();
    let channel = server.voice_channels().next().unwrap().id;
    let call = Voice::join(
        &session,
        channel,
        VoiceOptions {
            input: AudioInput::Tone { frequency_hz: 440. },
            output: AudioOutput::Silent,
            mic_muted: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    (session, Rc::new(call), server.own_user_id)
}

fn harness() -> Element {
    let (session, call) = use_context::<(Session, Rc<Voice>)>();
    let voice = use_signal(|| Some(call));
    let error = use_signal(|| None);
    use_talk(session, voice, Binding::F8, true, error);
    assert!(error().is_none());
    rsx! {}
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires two test accounts on a local server"]
async fn hold_release_and_focus_loss() {
    let (_listener_session, listener, _) = join(2).await;
    let (session, speaker, id) = join(1).await;
    let mut dom = VirtualDom::new(harness);
    dom.provide_root_context((session, speaker.clone()));
    dom.rebuild_in_place();
    let mut pump = || {
        for _ in 0..3 {
            dom.render_immediate_to_vec();
        }
    };
    pump();
    assert!(speaker.microphone_muted());
    for blur in [false, true] {
        input(Binding::F8, true, false);
        pump();
        assert!(!speaker.microphone_muted());
        wait_for_audio(&listener, id, true).await;
        if blur {
            release();
        } else {
            input(Binding::F8, false, false);
        }
        pump();
        assert!(speaker.microphone_muted());
        input(Binding::F8, true, true);
        pump();
        assert!(speaker.microphone_muted());
        wait_for_audio(&listener, id, false).await;
    }
    input(Binding::F8, true, false);
    pump();
    assert!(!speaker.microphone_muted());
    drop(dom);
    assert!(speaker.microphone_muted());
}

async fn wait_for_audio(listener: &Voice, id: i64, audible: bool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let level = listener.levels().get(&id).copied().unwrap_or_default();
            if if audible { level > 0.05 } else { level < 0.01 } {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("listener should follow the held key");
}
