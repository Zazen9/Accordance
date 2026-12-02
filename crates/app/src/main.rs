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
mod file_picker;
#[cfg(all(feature = "native", not(target_arch = "wasm32")))]
mod fullscreen;
mod icons;
mod local_time;
mod login;
mod prefs;
mod saved_sign_in;
mod server;
mod settings;
mod voice;
#[cfg(not(target_arch = "wasm32"))]
mod window_state;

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

/// signing in with the saved sign-in at launch (`saved_sign_in`)
#[derive(Clone, PartialEq)]
enum Startup {
    /// reading the saved sign-in
    Loading,
    Connecting,
    /// the server could not be reached; the saved sign-in is kept for a retry
    Unreachable {
        saved: saved_sign_in::SavedSignIn,
        message: String,
    },
    /// signed in, or showing the sign-in card
    Done,
}

/// waits on whichever timer the platform has
pub async fn sleep(duration: Duration) {
    #[cfg(not(target_arch = "wasm32"))]
    tokio::time::sleep(duration).await;

    #[cfg(target_arch = "wasm32")]
    gloo_timers::future::sleep(duration).await;
}

/// milliseconds since 1970, as the server's timestamps
pub fn now_millis() -> i64 {
    #[cfg(target_arch = "wasm32")]
    return js_sys::Date::now() as i64;

    #[cfg(not(target_arch = "wasm32"))]
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

fn main() {
    #[cfg(all(
        feature = "desktop",
        not(feature = "native"),
        not(target_arch = "wasm32")
    ))]
    {
        use dioxus::desktop::{Config, LogicalSize, WindowBuilder, icon_from_memory, tao};

        // as it was closed: maximized or the last size (first run: see `App`)
        let saved = window_state::load();
        let (width, height) = saved
            .map(|state| (state.width, state.height))
            .unwrap_or(window_state::FALLBACK_SIZE);

        // the design has no menu bar; the canvas colour avoids a white flash on start
        let config = Config::new()
            .with_window(
                WindowBuilder::new()
                    .with_title("Accordance")
                    .with_inner_size(LogicalSize::new(width, height))
                    .with_min_inner_size(LogicalSize::new(
                        window_state::MIN_SIZE.0,
                        window_state::MIN_SIZE.1,
                    ))
                    .with_maximized(saved.is_some_and(|state| state.maximized)),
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

    // Blitz, the native renderer: the webview's window settings above do not apply, and
    // without these it opens at winit's 800x600 titled "Dioxus App". The taskbar icon on
    // Wayland comes from the packaged .desktop entry, not from the window
    #[cfg(all(feature = "native", not(target_arch = "wasm32")))]
    {
        use blitz_shell::{ElementState, Icon, Key, LogicalPosition, NamedKey, WindowEvent};
        use dioxus_native::{Config, LogicalSize, WindowAttributes};

        let icon = image::load_from_memory_with_format(
            include_bytes!("../assets/icons/128x128.png"),
            image::ImageFormat::Png,
        )
        .ok()
        .and_then(|icon| {
            let rgba = icon.into_rgba8();
            let (width, height) = rgba.dimensions();
            Icon::from_rgba(rgba.into_raw(), width, height).ok()
        });

        // as it was closed: maximized or the last size; on first run the hook below
        // resizes it to a share of the screen once the monitor is known
        let saved = window_state::load();
        let (width, height) = saved
            .map(|state| (state.width, state.height))
            .unwrap_or(window_state::FALLBACK_SIZE);
        let window = WindowAttributes::default()
            .with_title("Accordance")
            .with_window_icon(icon)
            .with_inner_size(LogicalSize::new(width, height))
            .with_min_inner_size(LogicalSize::new(
                window_state::MIN_SIZE.0,
                window_state::MIN_SIZE.1,
            ))
            .with_maximized(saved.is_some_and(|state| state.maximized));

        #[cfg(target_os = "linux")]
        let window = {
            use blitz_shell::WindowAttributesExtWayland;

            // Match the AppImage desktop entry on Wayland and the X11 window class.
            window.with_name(env!("CARGO_BIN_NAME"), env!("CARGO_BIN_NAME"))
        };

        blitz_shell::set_window_event_hook(Box::new(move |window, event| match event {
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed
                    && event.logical_key == Key::Named(NamedKey::Escape) =>
            {
                fullscreen::escape_pressed();
            }
            WindowEvent::Resized(size) => {
                fullscreen::remember(window);
                // a full-screen share is not the size to reopen at
                if window.fullscreen().is_some() {
                    return;
                }
                let logical = size.to_logical::<f64>(window.scale_factor());
                let monitor = window.current_monitor();
                let screen = monitor.as_ref().map(|monitor| {
                    let size = monitor.size().to_logical::<f64>(monitor.scale_factor());
                    (size.width, size.height)
                });

                if let Some(first) = window_state::on_resized(
                    (logical.width, logical.height),
                    window.is_maximized(),
                    screen,
                    saved,
                ) {
                    let _ = window.request_inner_size(LogicalSize::new(first.0, first.1));

                    if let (Some(monitor), Some(screen)) = (monitor, screen) {
                        let origin = monitor.position().to_logical::<f64>(monitor.scale_factor());
                        let (x, y) = window_state::centred((origin.x, origin.y), screen, first);

                        window.set_outer_position(LogicalPosition::new(x, y));
                    }
                }
            }
            WindowEvent::CloseRequested => {
                let logical = window.inner_size().to_logical::<f64>(window.scale_factor());

                window_state::on_close((logical.width, logical.height), window.is_maximized());
            }
            _ => {}
        }));

        dioxus_native::launch_cfg(
            App,
            Vec::new(),
            vec![Box::new(Config::new().with_window_attributes(window))],
        );
    }

    #[cfg(any(
        target_arch = "wasm32",
        not(any(feature = "desktop", feature = "native"))
    ))]
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    #[cfg(all(
        feature = "desktop",
        not(feature = "native"),
        not(target_arch = "wasm32")
    ))]
    use_remembered_window();

    #[cfg(all(
        feature = "native",
        not(feature = "desktop"),
        not(target_arch = "wasm32")
    ))]
    blitz_screen_stage::use_screen_surface();

    let share_fullscreen = use_context_provider(|| voice::ShareFullscreen(Signal::new(false))).0;

    // one copy of the saved preferences for every view, so a save never writes back
    // another view's stale copy
    let preferences = use_context_provider(|| Signal::new(prefs::Preferences::load()));

    // the app's outer element carries `data-theme`; the page's root gets it too, for the
    // page around it (not on Blitz, which runs no script)
    use_effect(move || {
        let theme = preferences.read().theme.attribute();

        document::eval(&format!(
            "document.documentElement.dataset.theme = '{theme}';"
        ));
    });

    let mut connection = use_signal(|| None::<Connection>);
    let mut notice = use_signal(|| None::<String>);
    let mut startup = use_signal(|| Startup::Loading);
    // the renew-and-save after a sign-in, cancelled on sign-out so it cannot save the
    // sign-in again after it was cleared
    let mut remembering = use_signal(|| None::<dioxus::core::Task>);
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
            spawn(saved_sign_in::clear());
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
                        remembering.set(Some(spawn(login::remember(restored.session.clone()))));
                        connection.set(Some(restored));
                        return;
                    }
                    Err(error) if error.fatal => {
                        reconnect.set(None);
                        notice.set(Some(format!("Could not reconnect: {}", error.message)));
                        saved_sign_in::clear().await;
                        return;
                    }
                    Err(_) => {}
                }
            }

            reconnect.set(None);
            notice.set(Some(close_message(&info)));
        });
    };

    // every way in (sign in, the saved sign-in, a reconnect) renews and saves the token
    let mut signed_in = move |current: Connection| {
        notice.set(None);
        resume.set(None);
        startup.set(Startup::Done);
        remembering.set(Some(spawn(login::remember(current.session.clone()))));
        connection.set(Some(current));
    };

    let mut sign_in_saved = move |saved: saved_sign_in::SavedSignIn| {
        startup.set(Startup::Connecting);

        spawn(async move {
            match login::resume(&saved).await {
                Ok(current) => signed_in(current),
                Err(error) if error.fatal => {
                    saved_sign_in::clear().await;
                    notice.set(Some(format!("Please sign in again: {}", error.message)));
                    startup.set(Startup::Done);
                }
                Err(error) => startup.set(Startup::Unreachable {
                    saved,
                    message: error.message,
                }),
            }
        });
    };

    use_hook(move || {
        spawn(async move {
            match saved_sign_in::load().await {
                Some(saved) => sign_in_saved(saved),
                None => startup.set(Startup::Done),
            }
        });
    });

    let on_sign_out = move |()| {
        // stops a reconnect loop, then unmounts the server view, which drops the voice
        // session and the connection
        generation += 1;
        if let Some(task) = remembering.take() {
            task.cancel();
        }
        reconnect.set(None);
        resume.set(None);
        notice.set(None);
        connection.set(None);
        startup.set(Startup::Done);
        spawn(saved_sign_in::clear());
    };

    let view = match (connection(), reconnect()) {
        (Some(current), _) => rsx! {
            server::ServerView { connection: current, resume: resume(), on_disconnected, on_sign_out }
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
        (None, None) => match startup() {
            // a blank page for the moment it takes to read the saved sign-in, rather
            // than flashing the sign-in card
            Startup::Loading => rsx! { main { class: "login" } },
            Startup::Connecting => rsx! {
                main { class: "login",
                    div { class: "card reconnecting", role: "status", aria_live: "polite",
                        icons::BrandMark { size: 56 }
                        h1 { "Signing in…" }
                        p { class: "muted", "Connecting to your server." }
                    }
                }
            },
            Startup::Unreachable { saved, message } => rsx! {
                main { class: "login",
                    div { class: "card reconnecting", role: "alertdialog", aria_live: "polite",
                        icons::BrandMark { size: 56 }
                        h1 { "Could not connect" }
                        p { "{saved.address} is not reachable right now." }
                        p { class: "muted", "{message}" }
                        button {
                            class: "primary",
                            onclick: move |_| sign_in_saved(saved.clone()),
                            "Retry"
                        }
                        button {
                            onclick: move |_| startup.set(Startup::Done),
                            "Sign in manually"
                        }
                    }
                }
            },
            Startup::Done => rsx! {
                login::Login {
                    notice: notice(),
                    on_connected: move |current: Connection| signed_in(current),
                }
            },
        },
    };

    rsx! {
        document::Title { "Accordance" }
        document::Style { {STYLE} }
        document::Link { rel: "icon", r#type: "image/svg+xml", href: FAVICON }
        div {
            class: if share_fullscreen() { "themed share-fullscreen" } else { "themed" },
            "data-theme": preferences.read().theme.attribute(),
            {view}
        }
    }
}

/// the WebView desktop build's side of `window_state`: size a first window to the screen
/// and remember the size and maximized state on close
#[cfg(all(
    feature = "desktop",
    not(feature = "native"),
    not(target_arch = "wasm32")
))]
fn use_remembered_window() {
    use dioxus::desktop::{
        LogicalPosition, LogicalSize,
        tao::event::{Event, WindowEvent},
        use_wry_event_handler, window,
    };

    // the opening resize can come before any handler exists, so settle the first-run
    // size here, once
    use_hook(|| {
        let desktop = window();
        let window = &desktop.window;
        let saved = window_state::load();
        let logical = window.inner_size().to_logical::<f64>(window.scale_factor());
        let monitor = window.current_monitor();
        let screen = monitor.as_ref().map(|monitor| {
            let size = monitor.size().to_logical::<f64>(monitor.scale_factor());
            (size.width, size.height)
        });

        if let Some(first) = window_state::on_resized(
            (logical.width, logical.height),
            window.is_maximized(),
            screen,
            saved,
        ) {
            window.set_inner_size(LogicalSize::new(first.0, first.1));

            if let (Some(monitor), Some(screen)) = (monitor, screen) {
                let origin = monitor.position().to_logical::<f64>(monitor.scale_factor());
                let (x, y) = window_state::centred((origin.x, origin.y), screen, first);

                window.set_outer_position(LogicalPosition::new(x, y));
            }
        }
    });

    use_wry_event_handler(move |event, _| {
        let Event::WindowEvent { event, .. } = event else {
            return;
        };
        let desktop = window();
        let window = &desktop.window;
        let logical = window.inner_size().to_logical::<f64>(window.scale_factor());

        match event {
            WindowEvent::Resized(_) => {
                window_state::on_resized(
                    (logical.width, logical.height),
                    window.is_maximized(),
                    None,
                    None,
                );
            }
            WindowEvent::CloseRequested => {
                window_state::on_close((logical.width, logical.height), window.is_maximized());
            }
            _ => {}
        }
    });
}
