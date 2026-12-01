//! The `voice-engine` live test, run in a browser page by the web engine: one client sends
//! a tone, the other must hear it, then mute and unmute. Uses the accounts in
//! `tools/dev-server.env.example` (test accounts on the local dev server only). Build with
//! `tools/web-voice-check/build.sh`; results go to the page and the console, ending in a
//! line starting `PASS` or `FAIL`. The Cross check button is the web half of the
//! desktop/web check in `voice-engine/examples/cross_check.rs`.

#![cfg(target_arch = "wasm32")]

use accordance_api::{ServerUrl, Session, types::JoinedServer};
use std::{collections::HashMap, time::Duration};
use voice_engine::{AudioInput, AudioOutput, Voice, VoiceOptions};
use wasm_bindgen::prelude::*;

const DEV_ENV: &str = include_str!("../../dev-server.env.example");

/// `?server=http://host:port` on the page, else the dev server from the env file
fn server_address(env: &HashMap<&'static str, &'static str>) -> String {
    web_sys::window()
        .and_then(|window| window.location().search().ok())
        .and_then(|search| {
            search
                .trim_start_matches('?')
                .split('&')
                .find_map(|pair| pair.strip_prefix("server=").map(str::to_owned))
        })
        .and_then(|value| {
            js_sys::decode_uri_component(&value)
                .ok()
                .and_then(|v| v.as_string())
        })
        .unwrap_or_else(|| env["ACCORDANCE_TEST_URL"].to_owned())
}

fn dev_env() -> HashMap<&'static str, &'static str> {
    DEV_ENV
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim()))
        .collect()
}

fn log(line: &str) {
    web_sys::console::log_1(&line.into());

    if let Some(element) = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.get_element_by_id("log"))
    {
        let text = element.text_content().unwrap_or_default();

        element.set_text_content(Some(&format!("{text}{line}\n")));
    }
}

async fn signed_in(account: u8) -> Result<(Session, JoinedServer), String> {
    let env = dev_env();
    let server = ServerUrl::parse(&server_address(&env)).map_err(|e| e.to_string())?;
    let token = accordance_api::login(
        &server,
        env[format!("ACCORDANCE_TEST_IDENTITY_{account}").as_str()],
        env[format!("ACCORDANCE_TEST_PASSWORD_{account}").as_str()],
    )
    .await
    .map_err(|e| format!("login: {e}"))?;
    let session = Session::connect(&server, &token)
        .await
        .map_err(|e| format!("connect: {e}"))?;
    let handshake = session
        .handshake()
        .await
        .map_err(|e| format!("handshake: {e}"))?;
    let joined = session
        .join_server(&handshake.handshake_hash, None)
        .await
        .map_err(|e| format!("joinServer: {e}"))?;

    Ok((session, joined))
}

async fn wait_for_level(
    voice: &Voice,
    user_id: i64,
    check: impl Fn(f32) -> bool,
    what: &str,
) -> Result<f32, String> {
    let deadline = js_sys::Date::now() + 15_000.0;

    loop {
        let level = voice.levels().get(&user_id).copied().unwrap_or(0.0);

        if check(level) {
            return Ok(level);
        }

        if js_sys::Date::now() > deadline {
            return Err(format!(
                "{what}: level from user {user_id} is {level} after 15 s; {}",
                voice.diagnostics().await
            ));
        }

        gloo_timers::future::sleep(Duration::from_millis(100)).await;
    }
}

async fn check() -> Result<(), String> {
    let tone = VoiceOptions {
        input: AudioInput::Tone {
            frequency_hz: 440.0,
        },
        output: AudioOutput::Silent,
        mic_muted: false,
        receive_video: false,
        ..VoiceOptions::default()
    };
    let started = js_sys::Date::now();

    let (speaker_session, speaker_server) = signed_in(1).await?;
    let (listener_session, _) = signed_in(2).await?;
    let channel = speaker_server
        .voice_channels()
        .next()
        .ok_or("no voice channel")?
        .id;
    let speaker_id = speaker_server.own_user_id;

    log(&format!(
        "signed in; channel {channel}, speaker is user {speaker_id}"
    ));

    let listener = Voice::join(&listener_session, channel, tone.clone())
        .await
        .map_err(|e| format!("listener joins: {e}"))?;
    let speaker = Voice::join(&speaker_session, channel, tone)
        .await
        .map_err(|e| format!("speaker joins: {e}"))?;

    log("both joined");

    let heard = wait_for_level(&listener, speaker_id, |level| level > 0.05, "tone").await?;

    log(&format!("listener hears the speaker at RMS {heard:.3}"));
    log(&format!("listener: {}", listener.diagnostics().await));

    // the speaker measures its own tone, sampled every 50 ms
    let deadline = js_sys::Date::now() + 5_000.0;

    while speaker.mic_level() < 0.05 {
        if js_sys::Date::now() > deadline {
            return Err(format!(
                "the speaker's own level is {} after 5 s",
                speaker.mic_level()
            ));
        }

        gloo_timers::future::sleep(Duration::from_millis(50)).await;
    }

    log(&format!("speaker's own level {:.3}", speaker.mic_level()));

    speaker
        .set_mic_muted(true)
        .await
        .map_err(|e| e.to_string())?;
    let muted = wait_for_level(&listener, speaker_id, |level| level < 0.01, "muted").await?;

    // a disabled track gives the analyser silence, measured a moment later
    gloo_timers::future::sleep(Duration::from_millis(200)).await;

    if speaker.mic_level() > 0.01 {
        return Err(format!(
            "muted, the speaker's own level is still {}",
            speaker.mic_level()
        ));
    }

    log(&format!(
        "after muting, RMS {muted:.4}, own level {:.4}",
        speaker.mic_level()
    ));

    speaker
        .set_mic_muted(false)
        .await
        .map_err(|e| e.to_string())?;
    wait_for_level(&listener, speaker_id, |level| level > 0.05, "unmuted").await?;

    log("unmuted, heard again");

    speaker.leave().await.map_err(|e| e.to_string())?;

    // the server reports the speaker left, and the listener drops them
    let deadline = js_sys::Date::now() + 5_000.0;

    while listener.levels().contains_key(&speaker_id) {
        if js_sys::Date::now() > deadline {
            return Err(format!(
                "the listener still receives the speaker 5 s after they left; {}",
                listener.diagnostics().await
            ));
        }

        gloo_timers::future::sleep(Duration::from_millis(100)).await;
    }

    log("the listener dropped the speaker after they left");
    listener.leave().await.map_err(|e| e.to_string())?;

    log(&format!(
        "both left, {:.1} s in all",
        (js_sys::Date::now() - started) / 1000.0
    ));

    Ok(())
}

/// the web half of the desktop/web cross check (`examples/cross_check.rs` in
/// voice-engine is the desktop half, already in the channel): sends a tone, waits to hear
/// the desktop client, then stays a moment so it hears us too, and leaves
async fn cross_check(account: u8) -> Result<(), String> {
    let (session, server) = signed_in(account).await?;
    let channel = server.voice_channels().next().ok_or("no voice channel")?.id;
    let voice = Voice::join(
        &session,
        channel,
        VoiceOptions {
            input: AudioInput::Tone {
                frequency_hz: 660.0,
            },
            output: AudioOutput::Silent,
            mic_muted: false,
            receive_video: false,
            ..VoiceOptions::default()
        },
    )
    .await
    .map_err(|e| format!("join: {e}"))?;

    log(&format!("joined channel {channel} as account {account}"));

    let deadline = js_sys::Date::now() + 15_000.0;
    let (remote_id, level) = loop {
        let loudest = voice
            .levels()
            .into_iter()
            .filter(|(_, level)| *level > 0.05)
            .max_by(|a, b| a.1.total_cmp(&b.1));

        if let Some(found) = loudest {
            break found;
        }

        if js_sys::Date::now() > deadline {
            let diagnostics = voice.diagnostics().await;
            let _ = voice.leave().await;

            return Err(format!("heard nothing; {diagnostics}"));
        }

        gloo_timers::future::sleep(Duration::from_millis(100)).await;
    };

    log(&format!("hears user {remote_id} at RMS {level:.3}"));

    // long enough for the desktop client to hear us, which it checks on its side
    gloo_timers::future::sleep(Duration::from_secs(3)).await;
    log(&voice.diagnostics().await);

    voice.leave().await.map_err(|e| e.to_string())?;
    log("left");

    Ok(())
}

/// runs the cross check as `account` (the desktop half uses the other one)
#[wasm_bindgen]
pub fn run_cross(account: u8) {
    wasm_bindgen_futures::spawn_local(async move {
        match cross_check(account).await {
            Ok(()) => log("PASS"),
            Err(error) => log(&format!("FAIL {error}")),
        }
    });
}

#[wasm_bindgen]
pub fn run() {
    wasm_bindgen_futures::spawn_local(async {
        match check().await {
            Ok(()) => log("PASS"),
            Err(error) => log(&format!("FAIL {error}")),
        }
    });
}
