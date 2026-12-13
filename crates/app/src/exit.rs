//! Quitting the desktop app, with a deadline. Quit drops the window and with it
//! any voice session (libwebrtc's threads), then waits for background tasks. If
//! any of that hangs, the process would stay alive with no window or tray icon,
//! keep the single-instance lock (so opening Accordance again does nothing) and
//! keep `accordance.exe` open, so an update cannot replace it. After
//! [`EXIT_GRACE`] the process ends regardless.

use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

/// how long an orderly exit may take before the process is ended
const EXIT_GRACE: Duration = Duration::from_secs(5);

/// Quits the way the tray's Quit does, and ends the process if that hangs.
pub fn quit() {
    arm_watchdog();
    #[cfg(all(feature = "native", any(target_os = "linux", windows)))]
    blitz_shell::send_tray_command(blitz_shell::TrayCommand::Quit);
    #[cfg(not(all(feature = "native", any(target_os = "linux", windows))))]
    std::process::exit(0);
}

/// Ends the process [`EXIT_GRACE`] from now unless it has exited by then. Call
/// once the app has decided to exit; later calls do nothing.
pub fn arm_watchdog() {
    static ARMED: AtomicBool = AtomicBool::new(false);
    if ARMED.swap(true, Ordering::AcqRel) {
        return;
    }
    let started = std::thread::Builder::new()
        .name("accordance-exit".to_owned())
        .spawn(|| {
            std::thread::sleep(EXIT_GRACE);
            eprintln!("Accordance did not exit within {EXIT_GRACE:?}; ending the process");
            end_process();
        });
    if let Err(error) = started {
        eprintln!("could not start the exit watchdog: {error}");
    }
}

fn end_process() -> ! {
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        // SAFETY: ends this process; unlike ExitProcess it runs no DLL detach code,
        // which is what may be stuck
        let _ = unsafe { TerminateProcess(GetCurrentProcess(), 0) };
    }
    std::process::exit(0)
}
