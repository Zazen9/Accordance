//! Full screen for the Blitz window, which Dioxus has no API for. The window event hook
//! (`main.rs`) hands the window over; everything runs on the UI thread.

use blitz_shell::{Fullscreen, Theme, Window};
use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicBool, Ordering},
};

static WINDOW: Mutex<Option<Weak<Window>>> = Mutex::new(None);
static ESCAPE: AtomicBool = AtomicBool::new(false);

fn window() -> Option<Arc<Window>> {
    WINDOW
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()?
        .upgrade()
}

/// remembers the app's one window
pub fn remember(window: &Arc<Window>) {
    let mut slot = WINDOW
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if slot.is_none() {
        *slot = Some(Arc::downgrade(window));
    }
}

pub fn enter() {
    ESCAPE.store(false, Ordering::Relaxed);
    if let Some(window) = window() {
        window.set_fullscreen(Some(Fullscreen::Borderless(None)));
    }
}

pub fn leave() {
    if let Some(window) = window() {
        window.set_fullscreen(None);
    }
}

pub fn escape_pressed() {
    ESCAPE.store(true, Ordering::Relaxed);
}

/// whether Escape was pressed since `enter` or the last call
pub fn take_escape() -> bool {
    ESCAPE.swap(false, Ordering::Relaxed)
}

/// whether the window has a dark theme, as Blitz decides `prefers-color-scheme` (light
/// when the desktop does not say)
pub fn system_dark() -> bool {
    window().is_some_and(|window| window.theme() == Some(Theme::Dark))
}

/// what the window is now; the desktop can refuse or end full screen by itself
pub fn active() -> bool {
    window().is_some_and(|window| window.fullscreen().is_some())
}
