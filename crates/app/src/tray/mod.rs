//! The tray icon for the Blitz window: closing the window keeps the app and any call
//! running, and a direct message shows an alert while the window is unfocused.

use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(windows)]
use windows as platform;

#[cfg(windows)]
pub use platform::show_running_instance;
pub use platform::{minimize_on_close, start};

/// whether the tray shows the icon; without it a hidden window could not come back
static REGISTERED: AtomicBool = AtomicBool::new(false);
use crate::notifications::{AlertKind, is_focused, set_focused};

pub fn notify_chat(kind: AlertKind) {
    if !is_focused() {
        platform::notify(kind);
    }
}

fn is_registered() -> bool {
    REGISTERED.load(Ordering::Acquire)
}

fn set_registered(registered: bool) {
    if REGISTERED.swap(registered, Ordering::AcqRel) && !registered {
        // Restore a hidden window if the tray disappears.
        #[cfg(target_os = "linux")]
        linux::restore_if_hidden();
        #[cfg(windows)]
        blitz_shell::send_tray_command(blitz_shell::TrayCommand::ShowIfHidden);
    }
}
