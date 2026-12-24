//! Accordance in Dioxus, one codebase for the web and desktop. Prototype A: sign in to an
//! existing Accordance server, see its voice channels and who is in them, join and leave,
//! mute, and see who is speaking.
//!
//! `dx serve --platform web` or `dx serve --platform desktop` from `crates/app`.

// a release build on Windows opens no console window
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod appearance;
#[cfg(any(target_os = "linux", windows))]
mod autostart;
#[cfg(all(
    feature = "native",
    not(feature = "desktop"),
    not(target_arch = "wasm32")
))]
mod blitz_screen_stage;
mod brand;
mod call_cues;
mod chat;
mod clipboard_photo;
mod clipboard_text;
mod controls;
mod escape;
#[cfg(not(target_arch = "wasm32"))]
mod exit;
mod file_picker;
#[cfg(all(feature = "native", not(target_arch = "wasm32")))]
mod fullscreen;
mod icons;
mod local_time;
mod login;
mod member_activity;
mod member_idle;
mod mentions;
mod mic_test;
mod microphone;
mod notifications;
mod prefs;
mod push_to_talk;
mod saved_sign_in;
mod server;
mod server_picker;
mod settings;
mod sidebars;
#[cfg(all(
    not(target_arch = "wasm32"),
    any(feature = "desktop", feature = "native")
))]
mod single_instance;
mod soundboard_settings;
#[cfg(all(feature = "native", any(target_os = "linux", windows)))]
mod tray;
#[cfg(not(target_arch = "wasm32"))]
mod update;
mod version;
mod voice;
#[cfg(not(target_arch = "wasm32"))]
mod window_state;

use accordance_api::{CloseInfo, Session, types::JoinedServer};
use dioxus::prelude::*;
use std::{rc::Rc, time::Duration};

/// embedded rather than an `asset!`, which only resolves when `dx` bundles the app; a
/// plain `cargo run` desktop build then showed no styles at all
const STYLE: &str = include_str!("../assets/main.css");
const CHAT_FONTS: &str = include_str!(concat!(env!("OUT_DIR"), "/chat-fonts.css"));

/// the flat emblem in the Archsage Sapphire colours, for the browser tab (a favicon
/// cannot follow the page's theme); see `icons::BrandMark`
const FAVICON: &str = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 64 64'%3E%3Cg fill='none' stroke='%23a5bbff' stroke-width='4'%3E%3Ccircle cx='32' cy='22' r='12'/%3E%3Ccircle cx='23' cy='38' r='12'/%3E%3Ccircle cx='41' cy='38' r='12'/%3E%3C/g%3E%3Ccircle cx='32' cy='32.7' r='5' fill='%23e3b75f'/%3E%3C/svg%3E";

/// a signed-in server: the session and what `joinServer` returned
#[derive(Clone)]
pub struct Connection {
    pub session: Session,
    pub server: Rc<JoinedServer>,
    /// what the server reported in the handshake, for the About page
    pub server_version: Rc<str>,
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
    /// not signed in, but the saved sign-in is kept for a retry
    Unreachable {
        /// the server answered and said no, rather than being out of reach
        denied: bool,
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
        not(target_arch = "wasm32"),
        any(feature = "desktop", feature = "native")
    ))]
    let _instance = match single_instance::acquire() {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            // already running, perhaps hidden in the tray: show that window instead
            #[cfg(all(feature = "native", windows))]
            tray::show_running_instance();
            return;
        }
        Err(error) => {
            eprintln!("could not lock the Accordance desktop instance: {error}");
            return;
        }
    };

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
        sidebars::resized(width);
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

        blitz_shell::set_window_event_hook(Box::new(move |window, event| {
            match event {
                WindowEvent::KeyboardInput {
                    event,
                    is_synthetic,
                    ..
                } if matches!(event.logical_key, Key::Named(NamedKey::F8 | NamedKey::F9)) => {
                    use push_to_talk::Binding;
                    let key = if event.logical_key == Key::Named(NamedKey::F8) {
                        Binding::F8
                    } else {
                        Binding::F9
                    };
                    push_to_talk::input(
                        key,
                        event.state == ElementState::Pressed,
                        event.repeat || *is_synthetic,
                    );
                }
                WindowEvent::KeyboardInput { event, .. }
                    if event.state == ElementState::Pressed
                        && !event.repeat
                        && event.logical_key == Key::Named(NamedKey::Escape) =>
                {
                    fullscreen::escape_pressed();
                    escape::pressed();
                }
                WindowEvent::Resized(size) => {
                    sidebars::resized(size.to_logical::<f64>(window.scale_factor()).width);
                    fullscreen::remember(window);
                    // a full-screen share is not the size to reopen at
                    if window.fullscreen().is_some() {
                        return false;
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
                            let origin =
                                monitor.position().to_logical::<f64>(monitor.scale_factor());
                            let (x, y) = window_state::centred((origin.x, origin.y), screen, first);

                            window.set_outer_position(LogicalPosition::new(x, y));
                        }
                    }
                }
                WindowEvent::CloseRequested => {
                    push_to_talk::release();
                    let logical = window.inner_size().to_logical::<f64>(window.scale_factor());

                    window_state::on_close((logical.width, logical.height), window.is_maximized());
                    #[cfg(any(target_os = "linux", windows))]
                    if tray::minimize_on_close(window) {
                        return true;
                    }
                    // no tray: closing the window quits
                    #[cfg(any(target_os = "linux", windows))]
                    exit::arm_watchdog();
                }
                WindowEvent::Focused(focused) => {
                    if !focused {
                        push_to_talk::release();
                    }
                    notifications::set_focused(*focused)
                }
                _ => {}
            }
            false
        }));

        #[cfg(any(target_os = "linux", windows))]
        tray::start();

        blitz_shell::with_display_lifetime(|| {
            dioxus_native::launch_cfg(
                App,
                Vec::new(),
                vec![Box::new(Config::new().with_window_attributes(window))],
            );
        });
        // the event loop has ended; what remains is teardown
        exit::arm_watchdog();
    }

    #[cfg(any(
        target_arch = "wasm32",
        not(any(feature = "desktop", feature = "native"))
    ))]
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    sidebars::use_window_width();
    escape::use_dispatch();
    push_to_talk::use_listeners();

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
    let preferences = use_context_provider(|| {
        #[allow(unused_mut)]
        let mut preferences = prefs::Preferences::load();
        #[cfg(any(target_os = "linux", windows))]
        autostart::initialize(&mut preferences);
        Signal::new(preferences)
    });

    // release builds look for a newer release now and then (Settings → About)
    #[cfg(not(target_arch = "wasm32"))]
    {
        let updates = use_context_provider(|| update::Updates(Signal::new(update::Status::Idle)));
        use_context_provider(|| update::Later(Signal::new(None)));

        use_hook(|| spawn(update::run_checks(preferences, updates.0)));
    }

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
    // the saved servers, for the picker
    let mut servers = use_context_provider(|| Signal::new(saved_sign_in::SavedServers::default()));
    // what the sign-in card starts with; `None` is the default server
    let mut login_address = use_signal(|| None::<String>);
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
            let address = lost.session.server().as_str().to_owned();
            login_address.set(Some(address.clone()));
            startup.set(Startup::Done);
            spawn(async move { saved_sign_in::clear(&address).await });
            return;
        }

        generation += 1;
        let mine = *generation.peek();
        login_address.set(Some(lost.session.server().as_str().to_owned()));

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

                let token = lost.session.token();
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
                    Err(error) if error.failure != login::Failure::Temporary => {
                        reconnect.set(None);
                        notice.set(Some(format!("Could not reconnect: {}", error.message)));
                        if error.failure == login::Failure::Rejected {
                            let address = lost.session.server().as_str();
                            saved_sign_in::clear_rejected(address, &token).await;
                        }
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
        let session = current.session.clone();
        remembering.set(Some(spawn(async move {
            #[cfg(target_arch = "wasm32")]
            let _ = session.attachment_browser_session(true).await;
            login::remember(session).await;
        })));
        let address = current.session.server().as_str().to_owned();
        let known = servers
            .peek()
            .servers
            .iter()
            .find(|server| server.address == address)
            .map(|server| server.name.clone());
        // without a picker (web) only the latest sign-in is kept
        if !server_picker::SUPPORTED {
            let old: Vec<_> = servers
                .peek()
                .servers
                .iter()
                .map(|server| server.address.clone())
                .filter(|old| *old != address)
                .collect();

            for old in old {
                servers.write().remove(&old);
                spawn(async move { saved_sign_in::clear(&old).await });
            }
        }
        // the server view reports the real name once it is open
        servers
            .write()
            .open(&address, known.as_deref().unwrap_or(&address));
        spawn(save_servers(servers));
        connection.set(Some(current));
    };

    let mut sign_in_saved = move |saved: saved_sign_in::SavedSignIn| {
        startup.set(Startup::Connecting);
        generation += 1;
        let mine = *generation.peek();
        login_address.set(Some(saved.address.clone()));

        spawn(async move {
            let result = login::resume(&saved).await;

            // cancelled, or another server was chosen meanwhile
            if *generation.peek() != mine {
                return;
            }

            match result {
                Ok(current) => signed_in(current),
                Err(error) if error.failure == login::Failure::Rejected => {
                    saved_sign_in::clear_rejected(&saved.address, &saved.token).await;
                    notice.set(Some(format!("Please sign in again: {}", error.message)));
                    startup.set(Startup::Done);
                }
                Err(error) => startup.set(Startup::Unreachable {
                    saved,
                    denied: error.failure == login::Failure::Denied,
                    message: error.message,
                }),
            }
        });
    };

    use_hook(move || {
        spawn(async move {
            let list = saved_sign_in::load_servers().await;
            let active = list.active.clone();
            servers.set(list);

            let saved = match &active {
                Some(address) => saved_sign_in::load(address).await,
                None => None,
            };
            match saved {
                Some(saved) => sign_in_saved(saved),
                None => {
                    login_address.set(active);
                    startup.set(Startup::Done);
                }
            }
        });
    });

    // leaves the current server (if any), keeping its saved sign-in
    let mut leave = move || {
        generation += 1;
        if let Some(task) = remembering.take() {
            task.cancel();
        }
        reconnect.set(None);
        resume.set(None);
        notice.set(None);
        connection.set(None);
    };

    let mut open_server = move |address: String| {
        leave();
        let mine = *generation.peek();

        startup.set(Startup::Connecting);
        login_address.set(Some(address.clone()));
        servers.write().active = Some(address.clone());
        spawn(save_servers(servers));
        spawn(async move {
            let saved = saved_sign_in::load(&address).await;

            if *generation.peek() != mine {
                return;
            }

            match saved {
                Some(saved) => sign_in_saved(saved),
                None => startup.set(Startup::Done),
            }
        });
    };

    let on_server = move |action: server_picker::ServerAction| match action {
        server_picker::ServerAction::Open(address) => open_server(address),
        server_picker::ServerAction::Add => {
            leave();
            login_address.set(Some(String::new()));
            startup.set(Startup::Done);
        }
        server_picker::ServerAction::Remove(address) => {
            let current = connection
                .peek()
                .as_ref()
                .is_some_and(|current| current.session.server().as_str() == address);

            servers.write().remove(&address);
            if current {
                leave();
                login_address.set(Some(String::new()));
                startup.set(Startup::Done);
            }
            spawn(save_servers(servers));
            spawn(async move { saved_sign_in::clear(&address).await });
        }
    };

    let on_name = move |name: String| {
        let Some(address) = connection
            .peek()
            .as_ref()
            .map(|current| current.session.server().as_str().to_owned())
        else {
            return;
        };
        let changed = servers
            .peek()
            .servers
            .iter()
            .any(|server| server.address == address && server.name != name);

        if changed {
            servers.write().open(&address, &name);
            spawn(save_servers(servers));
        }
    };

    let on_sign_out = move |()| {
        #[cfg(target_arch = "wasm32")]
        if let Some(current) = connection.peek().clone() {
            spawn(async move {
                let _ = current.session.attachment_browser_session(false).await;
            });
        }
        let address = connection
            .peek()
            .as_ref()
            .map(|current| current.session.server().as_str().to_owned());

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
        if let Some(address) = address {
            login_address.set(Some(address.clone()));
            spawn(async move { saved_sign_in::clear(&address).await });
        }
    };

    // the other servers to offer on the sign-in cards
    let others = move || {
        let here = login_address();
        servers
            .read()
            .servers
            .iter()
            .filter(|server| Some(&server.address) != here.as_ref())
            .cloned()
            .collect::<Vec<_>>()
    };

    let view = match (connection(), reconnect()) {
        (Some(current), _) => rsx! {
            server::ServerView {
                connection: current,
                resume: resume(),
                on_disconnected,
                on_sign_out,
                on_server,
                on_name,
            }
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
                        button {
                            onclick: move |_| {
                                generation += 1;
                                startup.set(Startup::Done);
                            },
                            "Cancel"
                        }
                    }
                }
            },
            Startup::Unreachable {
                denied,
                saved,
                message,
            } => rsx! {
                main { class: "login",
                    div { class: "card reconnecting", role: "alertdialog", aria_live: "polite",
                        icons::BrandMark { size: 56 }
                        h1 { "Could not connect" }
                        p {
                            if denied {
                                "{saved.address} did not let you in."
                            } else {
                                "{saved.address} is not available right now."
                            }
                        }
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
                        server_picker::ServerChoices {
                            servers: others(),
                            on_open: move |address: String| open_server(address),
                        }
                    }
                }
            },
            Startup::Done => rsx! {
                login::Login {
                    notice: notice(),
                    initial_address: login_address(),
                    saved: others(),
                    on_open: move |address: String| open_server(address),
                    on_connected: move |current: Connection| signed_in(current),
                }
            },
        },
    };

    rsx! {
        document::Title { "Accordance" }
        document::Style { {STYLE} }
        document::Style { {CHAT_FONTS} }
        document::Link { rel: "icon", r#type: "image/svg+xml", href: FAVICON }
        div {
            class: if share_fullscreen() { "themed share-fullscreen" } else { "themed" },
            "data-theme": preferences.read().theme.attribute(),
            {view}
        }
    }
}

/// saves the server list as it is when its turn comes, so an older copy never lands last
async fn save_servers(servers: Signal<saved_sign_in::SavedServers>) {
    static TURN: futures::lock::Mutex<()> = futures::lock::Mutex::new(());
    let _turn = TURN.lock().await;
    let list = servers.peek().clone();

    saved_sign_in::save_servers(&list).await;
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
            WindowEvent::Focused(focused) => {
                if !focused {
                    push_to_talk::release();
                }
                notifications::set_focused(*focused)
            }
            WindowEvent::CloseRequested => {
                push_to_talk::release();
                window_state::on_close((logical.width, logical.height), window.is_maximized());
            }
            _ => {}
        }
    });
}
