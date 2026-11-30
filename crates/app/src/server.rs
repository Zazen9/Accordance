//! A signed-in server: its voice channels with who is in each, and the voice controls.

use crate::{Connection, sleep};
use accordance_api::types::{UserLeftVoice, UserVoiceState, VoiceUserState};
use dioxus::prelude::*;
use futures::{StreamExt, future::ready};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    rc::Rc,
    time::Duration,
};
use voice_engine::{AudioInput, AudioOutput, Voice, VoiceOptions};

/// level above which a user shows as speaking: -50 dBFS. 0.02 (-34 dBFS) missed normal
/// speech from a laptop microphone at a low input volume; the React client is more
/// sensitive still. WebRTC's noise suppression keeps the floor of a quiet room below this
const SPEAKING_LEVEL: f32 = 0.003;
/// readings a user stays lit after dropping below the level, so the dot does not flicker
/// between syllables
const SPEAKING_HOLD: u8 = 3;
/// level readings between diagnostics lines on the console (5 s)
const DIAGNOSTICS_EVERY: u32 = 50;
const LEVEL_POLL: Duration = Duration::from_millis(100);

/// who is in each voice channel, keyed by channel id then user id
type Presence = BTreeMap<i64, BTreeMap<i64, VoiceUserState>>;

fn initial_presence(connection: &Connection) -> Presence {
    connection
        .server
        .voice_map
        .iter()
        .filter_map(|(channel, state)| {
            let users = state
                .users
                .iter()
                .filter_map(|(user, state)| Some((user.parse().ok()?, *state)))
                .collect();

            Some((channel.parse().ok()?, users))
        })
        .collect()
}

enum PresenceEvent {
    State(UserVoiceState),
    Left(UserLeftVoice),
}

#[component]
pub fn ServerView(connection: Connection, on_disconnected: EventHandler<String>) -> Element {
    let mut presence = use_signal(|| initial_presence(&connection));
    let mut voice = use_signal(|| None::<Rc<Voice>>);
    let mut current_channel = use_signal(|| None::<i64>);
    let mut speaking = use_signal(HashSet::<i64>::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut test_tone = use_signal(|| false);

    let session = connection.session.clone();

    // presence for every voice channel, from the server wide voice events
    use_future(move || {
        let session = session.clone();

        async move {
            let (Ok(joins), Ok(updates), Ok(leaves)) = (
                session.on_user_join_voice(),
                session.on_user_voice_state(),
                session.on_user_leave_voice(),
            ) else {
                error.set(Some("could not subscribe to voice events".into()));
                return;
            };

            let state = |reply: Result<serde_json::Value, accordance_api::Error>| {
                ready(
                    reply
                        .ok()
                        .and_then(|value| serde_json::from_value(value).ok())
                        .map(PresenceEvent::State),
                )
            };
            let left = leaves.filter_map(|reply| {
                ready(
                    reply
                        .ok()
                        .and_then(|value| serde_json::from_value(value).ok())
                        .map(PresenceEvent::Left),
                )
            });
            let mut events = futures::stream::select(
                futures::stream::select(joins.filter_map(state), updates.filter_map(state)),
                left,
            );

            while let Some(event) = events.next().await {
                let mut presence = presence.write();

                match event {
                    PresenceEvent::State(event) => {
                        // a user is in one voice channel at a time, so a state elsewhere
                        // means they moved
                        for (channel, users) in presence.iter_mut() {
                            if *channel != event.channel_id {
                                users.remove(&event.user_id);
                            }
                        }

                        presence
                            .entry(event.channel_id)
                            .or_default()
                            .insert(event.user_id, event.state);
                    }
                    PresenceEvent::Left(event) => {
                        if let Some(users) = presence.get_mut(&event.channel_id) {
                            users.remove(&event.user_id);
                        }
                    }
                }
            }
        }
    });

    let session = connection.session.clone();

    // back to sign in when the server drops the connection
    use_future(move || {
        let session = session.clone();

        async move {
            let info = session.closed().await;
            let reason = if info.reason.is_empty() {
                format!("disconnected (code {})", info.code)
            } else {
                format!("disconnected: {}", info.reason)
            };

            on_disconnected.call(reason);
        }
    });

    let own_id = connection.server.own_user_id;

    // the speaking indicator: who is above the threshold, yourself included. only a change
    // in that set re-renders, not every level reading
    use_future(move || async move {
        // readings left before each user's dot goes out
        let mut hold: HashMap<i64, u8> = HashMap::new();
        let mut ticks: u32 = 0;

        loop {
            sleep(LEVEL_POLL).await;
            ticks = ticks.wrapping_add(1);

            // the engine's state on the console every 5 s while in voice, for debugging
            // devices and connections
            if ticks.is_multiple_of(DIAGNOSTICS_EVERY) {
                let joined = voice.peek().clone();

                if let Some(joined) = joined {
                    eprintln!(
                        "voice: own level {:.4}; {}",
                        joined.mic_level(),
                        joined.diagnostics().await
                    );
                }
            }

            let heard = match voice.peek().as_ref() {
                Some(voice) => {
                    let mut heard = voice.levels();

                    heard.insert(own_id, voice.mic_level());
                    heard
                }
                None => HashMap::new(),
            };

            for (user_id, level) in heard {
                if level > SPEAKING_LEVEL {
                    hold.insert(user_id, SPEAKING_HOLD);
                }
            }

            hold.retain(|_, left| {
                *left = left.saturating_sub(1);
                *left > 0
            });

            let current: HashSet<i64> = hold.keys().copied().collect();

            if *speaking.peek() != current {
                speaking.set(current);
            }
        }
    });

    let session = connection.session.clone();

    let leave = move || {
        let session = session.clone();

        async move {
            let Some(left) = voice.write().take() else {
                return;
            };

            current_channel.set(None);

            if let Err(message) = session.leave_voice().await {
                error.set(Some(message.to_string()));
            }

            // dropping the engine stops its media
            drop(left);
        }
    };

    let session = connection.session.clone();
    let leave_for_join = leave.clone();

    let join = move |channel_id: i64| {
        let session = session.clone();
        let leave = leave_for_join.clone();

        async move {
            if busy() || current_channel() == Some(channel_id) {
                return;
            }

            busy.set(true);
            error.set(None);
            leave().await;

            let input = if test_tone() {
                AudioInput::Tone {
                    frequency_hz: 440.0,
                }
            } else {
                AudioInput::Microphone
            };
            let options = VoiceOptions {
                input,
                output: AudioOutput::Speakers,
                mic_muted: false,
                receive_video: false,
            };

            match Voice::join(&session, channel_id, options).await {
                Ok(joined) => {
                    voice.set(Some(Rc::new(joined)));
                    current_channel.set(Some(channel_id));
                }
                Err(message) => error.set(Some(format!("could not join: {message}"))),
            }

            busy.set(false);
        }
    };

    let own_state = current_channel().and_then(|channel| {
        presence
            .read()
            .get(&channel)
            .and_then(|users| users.get(&own_id))
            .copied()
    });
    let mic_muted = own_state.is_some_and(|state| state.mic_muted);

    let toggle_mute = move |_| {
        let Some(joined) = voice() else {
            return;
        };

        spawn(async move {
            if let Err(message) = joined.set_mic_muted(!mic_muted).await {
                error.set(Some(message.to_string()));
            }
        });
    };

    let mut channels: Vec<_> = connection.server.voice_channels().cloned().collect();

    channels.sort_by_key(|channel| channel.position);

    let server = connection.server.clone();
    let name_of = move |user_id: i64| {
        server
            .user_name(user_id)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("User {user_id}"))
    };

    rsx! {
        main { class: "server",
            header {
                h1 { "{connection.server.server_name}" }
                span { class: "who", "Signed in as {name_of(own_id)}" }
            }
            section { class: "channels",
                h2 { "Voice channels" }
                if channels.is_empty() {
                    p { class: "muted", "This server has no voice channels." }
                }
                ul {
                    for channel in channels {
                        li { key: "{channel.id}",
                            class: if current_channel() == Some(channel.id) { "channel current" } else { "channel" },
                            button {
                                class: "join",
                                disabled: busy(),
                                onclick: {
                                    let join = join.clone();
                                    move |_| {
                                        spawn(join(channel.id));
                                    }
                                },
                                "{channel.name}"
                            }
                            ul { class: "participants",
                                for (user_id, state) in presence.read().get(&channel.id).cloned().unwrap_or_default() {
                                    li {
                                        key: "{user_id}",
                                        class: if speaking.read().contains(&user_id) { "participant speaking" } else { "participant" },
                                        span { class: "dot" }
                                        "{name_of(user_id)}"
                                        if state.mic_muted {
                                            span { class: "badge", "muted" }
                                        }
                                        if state.sound_muted {
                                            span { class: "badge", "deafened" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if let Some(message) = error() {
                p { class: "error", "{message}" }
            }
            footer {
                if current_channel().is_some() {
                    span { class: "status", "Connected to voice" }
                    button { onclick: toggle_mute,
                        if mic_muted {
                            "Unmute"
                        } else {
                            "Mute"
                        }
                    }
                    button {
                        onclick: {
                            let leave = leave.clone();
                            move |_| {
                                spawn(leave());
                            }
                        },
                        "Leave"
                    }
                } else {
                    label { class: "tone",
                        input {
                            r#type: "checkbox",
                            checked: test_tone(),
                            onchange: move |event| test_tone.set(event.checked()),
                        }
                        "Send a test tone instead of the microphone"
                    }
                }
            }
        }
    }
}
