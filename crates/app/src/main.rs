//! Accordance in Dioxus, one codebase for the web and desktop. Prototype A: sign in to an
//! existing Accordance server, see its voice channels and who is in them, join and leave,
//! mute, and see who is speaking.
//!
//! `dx serve --platform web` or `dx serve --platform desktop` from `crates/app`.

mod appearance;
#[cfg(all(
    feature = "native",
    not(feature = "desktop"),
    not(target_arch = "wasm32")
))]
mod blitz_screen_stage;
mod brand;
mod chat;
mod icons;
mod login;
mod prefs;
mod server;
mod voice;

use accordance_api::{CloseInfo, Session, types::JoinedServer};
use dioxus::prelude::*;
use std::{rc::Rc, time::Duration};

/// embedded rather than an `asset!`, which only resolves when `dx` bundles the app; a
/// plain `cargo run` desktop build then showed no styles at all
const STYLE: &str = include_str!("../assets/main.css");

/// the flat emblem in the Archsage Sapphire colours, for the browser tab (a favicon
/// cannot follow the page's theme); see `icons::BrandMark`
const FAVICON: &str = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 64 64'%3E%3Cg fill='none' stroke='%23a5bbff' stroke-width='4'%3E%3Ccircle cx='32' cy='22' r='12'/%3E%3Ccircle cx='23' cy='38' r='12'/%3E%3Ccircle cx='41' cy='38' r='12'/%3E%3C/g%3E%3Ccircle cx='32' cy='32.7' r='5' fill='%23e3b75f'/%3E%3C/svg%3E";

/// a signed-in server: the session and what `joinServer` returned
#[derive(Clone)]
pub struct Connection {
    pub session: Session,
    pub server: Rc<JoinedServer>,
}

impl PartialEq for Connection {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.server, &other.server)
    }
}

/// waits before each reconnect attempt, as the React client does
const RECONNECT_DELAYS: [Duration; 5] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
    Duration::from_secs(8),
];

/// close codes after which the server does not want this client back (`DisconnectCode`)
const KICKED: u16 = 4000;
const BANNED: u16 = 4001;

fn close_message(info: &CloseInfo) -> String {
    match info.code {
        KICKED => "You were kicked from the server.".into(),
        BANNED => "You are banned from the server.".into(),
        _ if info.reason.is_empty() => format!("Disconnected (code {}).", info.code),
        _ => format!("Disconnected: {}", info.reason),
    }
}

/// where a dropped connection's recovery is
#[derive(Clone, Copy, PartialEq)]
struct Reconnect {
    attempt: usize,
    /// false while waiting for the attempt's delay
    connecting: bool,
}

/// waits on whichever timer the platform has
pub async fn sleep(duration: Duration) {
    #[cfg(not(target_arch = "wasm32"))]
    tokio::time::sleep(duration).await;

    #[cfg(target_arch = "wasm32")]
    gloo_timers::future::sleep(duration).await;
}

fn main() {
    #[cfg(all(feature = "desktop", not(target_arch = "wasm32")))]
    {
        use dioxus::desktop::{Config, LogicalSize, WindowBuilder, icon_from_memory, tao};

        // the design has no menu bar; the canvas colour avoids a white flash on start
        let config = Config::new()
            .with_window(
                WindowBuilder::new()
                    .with_title("Accordance")
                    .with_inner_size(LogicalSize::new(1280.0, 800.0)),
            )
            .with_menu(None)
            .with_background_color((0x0e, 0x17, 0x30, 0xff));
        let config = match icon_from_memory::<tao::window::Icon>(include_bytes!(
            "../assets/icons/256x256.png"
        )) {
            Ok(icon) => config.with_icon(icon),
            Err(_) => config,
        };

        dioxus::LaunchBuilder::new().with_cfg(config).launch(App);
    }

    #[cfg(not(all(feature = "desktop", not(target_arch = "wasm32"))))]
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    #[cfg(all(
        feature = "native",
        not(feature = "desktop"),
        not(target_arch = "wasm32")
    ))]
    blitz_screen_stage::use_screen_surface();

    // one copy of the saved preferences for every view, so a save never writes back
    // another view's stale copy
    let preferences = use_context_provider(|| Signal::new(prefs::Preferences::load()));

    // the stylesheet's tokens follow `data-theme` on the root element
    use_effect(move || {
        let theme = preferences.read().theme.attribute();

        document::eval(&format!(
            "document.documentElement.dataset.theme = '{theme}';"
        ));
    });

    let mut connection = use_signal(|| None::<Connection>);
    let mut notice = use_signal(|| None::<String>);
    let mut reconnect = use_signal(|| None::<Reconnect>);
    // the voice session to rejoin once reconnected
    let mut resume = use_signal(|| None::<server::VoiceResume>);
    // bumped to stop a reconnect loop (cancel, or a new one starting)
    let mut generation = use_signal(|| 0_u64);

    let on_disconnected = move |(info, voice): (CloseInfo, Option<server::VoiceResume>)| {
        let Some(lost) = connection.peek().clone() else {
            return;
        };

        resume.set(voice);

        // the server view unmounts here, which drops any voice session with it
        connection.set(None);

        if matches!(info.code, KICKED | BANNED) {
            resume.set(None);
            notice.set(Some(close_message(&info)));
            return;
        }

        generation += 1;
        let mine = *generation.peek();

        spawn(async move {
            for (attempt, delay) in RECONNECT_DELAYS.iter().enumerate() {
                reconnect.set(Some(Reconnect {
                    attempt: attempt + 1,
                    connecting: false,
                }));
                sleep(*delay).await;

                if *generation.peek() != mine {
                    return;
                }

                reconnect.set(Some(Reconnect {
                    attempt: attempt + 1,
                    connecting: true,
                }));

                let result = match lost.session.reconnect().await {
                    Ok(session) => login::join(session).await,
                    Err(error) => Err(error.into()),
                };

                if *generation.peek() != mine {
                    return;
                }

                match result {
                    Ok(restored) => {
                        reconnect.set(None);
                        connection.set(Some(restored));
                        return;
                    }
                    Err(error) if error.fatal => {
                        reconnect.set(None);
                        notice.set(Some(format!("Could not reconnect: {}", error.message)));
                        return;
                    }
                    Err(_) => {}
                }
            }

            reconnect.set(None);
            notice.set(Some(close_message(&info)));
        });
    };

    let view = match (connection(), reconnect()) {
        (Some(current), _) => rsx! {
            server::ServerView { connection: current, resume: resume(), on_disconnected }
        },
        (None, Some(state)) => rsx! {
            main { class: "login",
                div { class: "card reconnecting", role: "alertdialog", aria_live: "polite",
                    icons::BrandMark { size: 56 }
                    h1 { "Reconnecting" }
                    p {
                        if state.connecting {
                            "Connecting now…"
                        } else {
                            "Connection lost. Trying again shortly."
                        }
                    }
                    p { class: "muted", "Attempt {state.attempt} of {RECONNECT_DELAYS.len()}" }
                    progress { max: RECONNECT_DELAYS.len(), value: state.attempt }
                    button {
                        onclick: move |_| {
                            generation += 1;
                            reconnect.set(None);
                            notice.set(Some("Disconnected.".into()));
                        },
                        "Cancel"
                    }
                }
            }
        },
        (None, None) => rsx! {
            login::Login {
                notice: notice(),
                on_connected: move |signed_in: Connection| {
                    notice.set(None);
                    resume.set(None);
                    connection.set(Some(signed_in));
                },
            }
        },
    };

    rsx! {
        document::Title { "Accordance" }
        document::Style { {STYLE} }
        document::Link { rel: "icon", r#type: "image/svg+xml", href: FAVICON }
        {view}
    }
}
