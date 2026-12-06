//! Read desktop idle state without collecting the underlying input events.
use std::time::Duration;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
use std::time::Instant;

#[cfg(target_os = "linux")]
mod linux;

pub const POLL_INTERVAL: Duration = Duration::from_secs(15);

pub struct Monitor {
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    last_sample: Instant,
    #[cfg(target_os = "linux")]
    linux: linux::Monitor,
}

impl Monitor {
    pub async fn new() -> Self {
        Self {
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            last_sample: Instant::now() - POLL_INTERVAL,
            #[cfg(target_os = "linux")]
            linux: linux::Monitor::new().await,
        }
    }

    /// None lets the caller fall back to activity inside Accordance.
    pub async fn recent_input(&mut self) -> Option<bool> {
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        let window = {
            let now = Instant::now();
            now.duration_since(std::mem::replace(&mut self.last_sample, now))
        };
        #[cfg(target_os = "linux")]
        return self.linux.recent_input(window).await;
        #[cfg(any(windows, target_os = "macos"))]
        return idle_time().map(|idle| idle <= window);
        #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
        None
    }
}

#[cfg(windows)]
fn idle_time() -> Option<Duration> {
    use windows::Win32::{
        System::SystemInformation::GetTickCount,
        UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
    };

    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        return None;
    }
    // Both counters are 32-bit milliseconds and wrap at the same point.
    Some(Duration::from_millis(u64::from(
        unsafe { GetTickCount() }.wrapping_sub(info.dwTime),
    )))
}

#[cfg(target_os = "macos")]
fn idle_time() -> Option<Duration> {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(state: i32, event: u32) -> f64;
    }

    const HID_SYSTEM_STATE: i32 = 1;
    const ANY_INPUT_EVENT: u32 = u32::MAX;
    let seconds =
        unsafe { CGEventSourceSecondsSinceLastEventType(HID_SYSTEM_STATE, ANY_INPUT_EVENT) };
    Duration::try_from_secs_f64(seconds).ok()
}
