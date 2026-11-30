//! Probe the native desktop capturer without encoding, transmitting, or saving pixels.

// The prebuilt WebRTC portal capture objects use GIO and GLib directly.
#[cfg(target_os = "linux")]
#[link(name = "gio-2.0")]
#[link(name = "gobject-2.0")]
#[link(name = "glib-2.0")]
unsafe extern "C" {
    fn g_main_context_iteration(context: *mut std::ffi::c_void, may_block: i32) -> i32;
}

#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use libwebrtc::desktop_capturer::{
        CaptureError, DesktopCaptureSourceType, DesktopCapturer, DesktopCapturerOptions,
    };
    use std::{
        sync::{Arc, Mutex},
        thread,
        time::{Duration, Instant},
    };

    let fps = std::env::args()
        .nth(1)
        .map_or(Ok(30), |value| value.parse::<u32>())?;
    if !matches!(fps, 30 | 60) {
        return Err("usage: screen_capture [30|60]".into());
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return Err("this probe requires a Wayland desktop session".into());
    }

    #[derive(Default)]
    struct Stats {
        size: (i32, i32),
        frames: u32,
        temporary_errors: u32,
        failed: bool,
    }

    let options = DesktopCapturerOptions::new(DesktopCaptureSourceType::Generic);
    let mut capturer = DesktopCapturer::new(options).ok_or("desktop capture unavailable")?;
    let stats = Arc::new(Mutex::new(Stats::default()));
    let callback_stats = stats.clone();
    capturer.start_capture(None, move |result| {
        let mut stats = callback_stats.lock().unwrap();
        match result {
            Ok(frame) => {
                stats.size = (frame.width(), frame.height());
                stats.frames += 1;
            }
            Err(CaptureError::Temporary) => stats.temporary_errors += 1,
            Err(CaptureError::Permanent) => stats.failed = true,
        }
    });

    let period = Duration::from_secs_f64(1.0 / f64::from(fps));
    let started = Instant::now();
    let mut next = started;
    let mut interval = started;
    let mut active_seconds = 0;
    while started.elapsed() < Duration::from_secs(60) {
        // The portal uses asynchronous GDBus callbacks on GLib's default context.
        for _ in 0..16 {
            // SAFETY: GLib accepts a null context for the default context and 0 for false.
            if unsafe { g_main_context_iteration(std::ptr::null_mut(), 0) } == 0 {
                break;
            }
        }
        capturer.capture_frame();
        let now = Instant::now();
        let elapsed = now.duration_since(interval);
        {
            let mut stats = stats.lock().unwrap();
            if stats.failed {
                return Err("screen capture ended or the portal denied the request".into());
            }
            if elapsed >= Duration::from_secs(1) {
                let (width, height) = stats.size;
                println!(
                    "{width}x{height}: {:.1} callback fps, {} temporary errors",
                    f64::from(stats.frames) / elapsed.as_secs_f64(),
                    stats.temporary_errors
                );
                active_seconds += u32::from(stats.frames > 0);
                if active_seconds >= 6 {
                    return Ok(());
                }
                stats.frames = 0;
                stats.temporary_errors = 0;
                interval = now;
            }
        }
        next += period;
        if next < now {
            next = now + period;
        }
        thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    Err("timed out waiting for six seconds of screen frames".into())
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("This probe requires Linux with Wayland.");
}
