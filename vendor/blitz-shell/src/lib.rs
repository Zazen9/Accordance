#![cfg_attr(docsrs, feature(doc_cfg))]

//! Event loop, windowing and system integration.
//!
//! ## Feature flags
//!  - `default`: Enables the features listed below.
//!  - `accessibility`: Enables [`accesskit`] accessibility support.
//!  - `hot-reload`: Enables hot-reloading of Dioxus RSX.
//!  - `tracing`: Enables tracing support.

mod application;
mod convert_events;
mod event;
mod net;
mod window;

#[cfg(feature = "accessibility")]
mod accessibility;

pub use crate::application::BlitzApplication;
pub use crate::event::BlitzShellEvent;
pub use crate::net::BlitzShellNetCallback;
pub use crate::window::{View, WindowConfig};

#[cfg(feature = "data-uri")]
pub use crate::net::DataUriNetProvider;

#[cfg(all(
    feature = "file_dialog",
    any(
        target_os = "windows",
        target_os = "macos",
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    )
))]
use blitz_traits::shell::FileDialogFilter;
use blitz_traits::shell::ShellProvider;
use std::sync::Arc;
pub use winit::event_loop::{ControlFlow, EventLoop, EventLoopProxy};
pub use winit::window::{CursorIcon, Fullscreen, Icon, Window};
pub use winit::dpi::{LogicalPosition, LogicalSize};
pub use winit::event::{ElementState, WindowEvent};
pub use winit::keyboard::{Key, NamedKey};
// accordance-rs patch: the window's light or dark theme, which Blitz matches to
// `prefers-color-scheme`, for app drawing that cannot use CSS.
pub use winit::window::Theme;
// accordance-rs patch: set the Linux application ID through Blitz's winit version.
#[cfg(target_os = "linux")]
pub use winit::platform::wayland::WindowAttributesExtWayland;

/// accordance-rs patch: a function the app registers to see each window event with its
/// window, before Blitz handles it (the app saves and restores the window's size and
/// maximized state with it). Returns true when the app handled the event.
pub type WindowEventHook = Box<dyn Fn(&std::sync::Arc<Window>, &WindowEvent) -> bool + Send + Sync>;

static WINDOW_EVENT_HOOK: std::sync::OnceLock<WindowEventHook> = std::sync::OnceLock::new();

/// accordance-rs patch: registers the window event hook; only the first call counts
pub fn set_window_event_hook(hook: WindowEventHook) {
    let _ = WINDOW_EVENT_HOOK.set(hook);
}

pub(crate) fn call_window_event_hook(window: &Arc<Window>, event: &WindowEvent) -> bool {
    WINDOW_EVENT_HOOK.get().is_some_and(|hook| hook(window, event))
}

// accordance-rs patch: times a change until the next redraw is submitted (`ACCORDANCE_DEBUG_LIGHT`).
static CHANGE_MARK: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

pub fn mark_change() {
    *CHANGE_MARK.lock().unwrap() = Some(std::time::Instant::now());
}

pub(crate) fn take_change_mark() -> Option<std::time::Instant> {
    CHANGE_MARK.lock().unwrap().take()
}

// accordance-rs patch: send tray commands to the UI event loop.
#[cfg(any(target_os = "linux", windows))]
#[derive(Clone, Copy, Debug)]
pub enum TrayCommand {
    Show,
    ShowIfHidden,
    Quit,
}

#[cfg(any(target_os = "linux", windows))]
static TRAY_PROXY: std::sync::OnceLock<EventLoopProxy<BlitzShellEvent>> =
    std::sync::OnceLock::new();

#[cfg(any(target_os = "linux", windows))]
pub fn send_tray_command(command: TrayCommand) {
    if let Some(proxy) = TRAY_PROXY.get() {
        let _ = proxy.send_event(BlitzShellEvent::Tray(command));
    }
}

#[derive(Default)]
pub struct Config {
    pub stylesheets: Vec<String>,
    pub base_url: Option<String>,
}

// accordance-rs patch: Dioxus keeps a renderer clone outside its event loop.
// Mesa EGL borrows winit's Wayland display and needs it until that clone drops.
#[cfg(target_os = "linux")]
thread_local! {
    static DISPLAY_HANDLE: std::cell::RefCell<Option<winit::event_loop::OwnedDisplayHandle>> =
        const { std::cell::RefCell::new(None) };
}

/// Run a desktop launch while retaining the display through renderer teardown.
pub fn with_display_lifetime(launch: impl FnOnce()) {
    #[cfg(target_os = "linux")]
    let _display_guard = {
        struct DisplayGuard;
        impl Drop for DisplayGuard {
            fn drop(&mut self) {
                DISPLAY_HANDLE.with(|handle| handle.take());
            }
        }
        DisplayGuard
    };
    launch();
}

/// Build an event loop for the application
pub fn create_default_event_loop<Event>() -> EventLoop<Event> {
    let mut ev_builder = EventLoop::<Event>::with_user_event();
    #[cfg(target_os = "android")]
    {
        use winit::platform::android::EventLoopBuilderExtAndroid;
        ev_builder.with_android_app(current_android_app());
    }

    let event_loop = ev_builder.build().unwrap();
    event_loop.set_control_flow(ControlFlow::Wait);

    #[cfg(target_os = "linux")]
    {
        use winit::platform::wayland::EventLoopExtWayland;
        if event_loop.is_wayland() {
            DISPLAY_HANDLE.with(|handle| handle.replace(Some(event_loop.owned_display_handle())));
        }
    }

    event_loop
}

#[cfg(target_os = "android")]
static ANDROID_APP: std::sync::OnceLock<android_activity::AndroidApp> = std::sync::OnceLock::new();

#[cfg(target_os = "android")]
#[cfg_attr(docsrs, doc(cfg(target_os = "android")))]
/// Set the current [`AndroidApp`](android_activity::AndroidApp).
pub fn set_android_app(app: android_activity::AndroidApp) {
    ANDROID_APP.set(app).unwrap()
}

#[cfg(target_os = "android")]
#[cfg_attr(docsrs, doc(cfg(target_os = "android")))]
/// Get the current [`AndroidApp`](android_activity::AndroidApp).
/// This will panic if the android activity has not been setup with [`set_android_app`].
pub fn current_android_app() -> android_activity::AndroidApp {
    ANDROID_APP.get().unwrap().clone()
}

// accordance-rs patch: on Linux the clipboard owner must stay alive to serve
// later paste requests. Share a lazy clipboard between shortcuts and app actions.
#[cfg(all(
    feature = "clipboard",
    any(
        target_os = "windows",
        target_os = "macos",
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    )
))]
pub mod clipboard {
    use blitz_traits::shell::ClipboardError;
    use std::cell::RefCell;

    thread_local! {
        static CLIPBOARD: RefCell<Option<arboard::Clipboard>> = const { RefCell::new(None) };
    }

    fn with_clipboard<T>(
        operation: impl FnOnce(&mut arboard::Clipboard) -> Result<T, arboard::Error>,
    ) -> Result<T, ClipboardError> {
        CLIPBOARD.with(|clipboard| {
            let mut clipboard = clipboard.borrow_mut();
            if clipboard.is_none() {
                *clipboard = Some(arboard::Clipboard::new().map_err(|_| ClipboardError)?);
            }
            let clipboard = clipboard.as_mut().ok_or(ClipboardError)?;
            operation(clipboard).map_err(|_| ClipboardError)
        })
    }

    pub(crate) fn get_text() -> Result<String, ClipboardError> {
        with_clipboard(arboard::Clipboard::get_text)
    }

    pub fn set_text(text: String) -> Result<(), ClipboardError> {
        with_clipboard(|clipboard| clipboard.set_text(text))
    }
}

pub struct BlitzShellProvider {
    window: Arc<Window>,
}
impl BlitzShellProvider {
    pub fn new(window: Arc<Window>) -> Self {
        Self { window }
    }
}

impl ShellProvider for BlitzShellProvider {
    fn request_redraw(&self) {
        self.window.request_redraw();
    }
    fn set_cursor(&self, icon: CursorIcon) {
        self.window.set_cursor(icon);
    }
    fn set_window_title(&self, title: String) {
        self.window.set_title(&title);
    }

    #[cfg(all(
        feature = "clipboard",
        any(
            target_os = "windows",
            target_os = "macos",
            target_os = "linux",
            target_os = "dragonfly",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd"
        )
    ))]
    fn get_clipboard_text(&self) -> Result<String, blitz_traits::shell::ClipboardError> {
        clipboard::get_text()
    }

    #[cfg(all(
        feature = "clipboard",
        any(
            target_os = "windows",
            target_os = "macos",
            target_os = "linux",
            target_os = "dragonfly",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd"
        )
    ))]
    fn set_clipboard_text(&self, text: String) -> Result<(), blitz_traits::shell::ClipboardError> {
        clipboard::set_text(text)
    }

    #[cfg(all(
        feature = "file_dialog",
        any(
            target_os = "windows",
            target_os = "macos",
            target_os = "linux",
            target_os = "dragonfly",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd"
        )
    ))]
    fn open_file_dialog(
        &self,
        multiple: bool,
        filter: Option<FileDialogFilter>,
    ) -> Vec<std::path::PathBuf> {
        let mut dialog = rfd::FileDialog::new();
        if let Some(FileDialogFilter { name, extensions }) = filter {
            dialog = dialog.add_filter(&name, &extensions);
        }
        let files = if multiple {
            dialog.pick_files()
        } else {
            dialog.pick_file().map(|file| vec![file])
        };
        files.unwrap_or_default()
    }
}
