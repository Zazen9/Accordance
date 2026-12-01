//! The desktop window opens as it was closed: maximized, or at its last normal size. On
//! first run it takes a share of the screen, centred (Wayland compositors place windows
//! themselves). Kept in `<config dir>/accordance-rs/window.json`, apart from the other
//! preferences so the two never overwrite each other.
//!
//! The Blitz build sees window events through the patched blitz-shell's hook
//! (`vendor/blitz-shell`); the WebView build through Dioxus desktop's own events.

use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Mutex};

/// the share of the screen's width and height a first window takes
const FIRST_RUN_SHARE: f64 = 0.72;
/// the smallest useful window, in logical pixels (the sidebar and a usable main pane)
pub const MIN_SIZE: (f64, f64) = (720.0, 520.0);
/// the size before the screen is known, in logical pixels
pub const FALLBACK_SIZE: (f64, f64) = (1280.0, 800.0);

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    /// the normal (not maximized) size, in logical pixels
    pub width: f64,
    pub height: f64,
    pub maximized: bool,
}

fn path() -> Option<PathBuf> {
    Some(
        dirs::config_dir()?
            .join("accordance-rs")
            .join("window.json"),
    )
}

/// the state saved when the window last closed, if it is usable
pub fn load() -> Option<WindowState> {
    let text = std::fs::read_to_string(path()?).ok()?;
    let state: WindowState = serde_json::from_str(&text).ok()?;

    (state.width >= MIN_SIZE.0 && state.height >= MIN_SIZE.1).then_some(state)
}

fn save(state: WindowState) {
    let Some(path) = path() else {
        return;
    };
    let Ok(text) = serde_json::to_string_pretty(&state) else {
        return;
    };

    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let temporary = path.with_extension("json.tmp");

    if std::fs::write(&temporary, text).is_ok() {
        let _ = std::fs::rename(&temporary, &path);
    }
}

/// the first-run size for a screen of `screen` logical pixels, never below the minimum
pub fn first_run_size(screen: (f64, f64)) -> (f64, f64) {
    (
        (screen.0 * FIRST_RUN_SHARE).round().max(MIN_SIZE.0),
        (screen.1 * FIRST_RUN_SHARE).round().max(MIN_SIZE.1),
    )
}

/// what the window has done since it opened
struct Tracker {
    /// set once the first-run size was applied or found unnecessary
    settled: bool,
    /// the last size while not maximized
    normal: Option<(f64, f64)>,
}

static TRACKER: Mutex<Tracker> = Mutex::new(Tracker {
    settled: false,
    normal: None,
});

/// the window was resized to `size` logical pixels; `screen` is the monitor's logical
/// size when known. Returns a size to apply when this is the first run's opening resize
pub fn on_resized(
    size: (f64, f64),
    maximized: bool,
    screen: Option<(f64, f64)>,
    saved: Option<WindowState>,
) -> Option<(f64, f64)> {
    let mut tracker = TRACKER
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    if !tracker.settled {
        tracker.settled = true;

        if saved.is_none()
            && let Some(screen) = screen
        {
            let first = first_run_size(screen);

            tracker.normal = Some(first);
            return Some(first);
        }
    }

    if !maximized {
        tracker.normal = Some(size);
    }

    None
}

/// the window is closing at `size` logical pixels: remember it
pub fn on_close(size: (f64, f64), maximized: bool) {
    let tracker = TRACKER
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let (width, height) = tracker.normal.unwrap_or(size);

    save(WindowState {
        width: width.max(MIN_SIZE.0),
        height: height.max(MIN_SIZE.1),
        maximized,
    });
}

/// where to put a window of `size` to centre it on a monitor at `origin` of `screen`
/// (all in logical pixels)
pub fn centred(origin: (f64, f64), screen: (f64, f64), size: (f64, f64)) -> (f64, f64) {
    (
        origin.0 + ((screen.0 - size.0) / 2.0).max(0.0),
        origin.1 + ((screen.1 - size.1) / 2.0).max(0.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_run_takes_a_share_of_the_screen_but_not_less_than_the_minimum() {
        assert_eq!(first_run_size((2560.0, 1440.0)), (1843.0, 1037.0));
        assert_eq!(first_run_size((800.0, 600.0)), (720.0, 520.0));
    }

    #[test]
    fn centres_on_the_monitor() {
        assert_eq!(
            centred((1920.0, 0.0), (1920.0, 1080.0), (1280.0, 800.0)),
            (2240.0, 140.0)
        );
    }
}
