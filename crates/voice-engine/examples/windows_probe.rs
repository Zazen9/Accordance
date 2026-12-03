//! What this Windows build can send and capture. Saves no pixels and prints no window titles.
//!
//! `cargo run -p voice-engine --example windows_probe`

#[cfg(target_os = "windows")]
fn main() {
    use libwebrtc::{
        MediaType,
        desktop_capturer::{
            CaptureError, DesktopCaptureSourceType, DesktopCapturer, DesktopCapturerOptions,
        },
        peer_connection_factory::PeerConnectionFactory,
    };
    use std::{
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    };

    let factory = PeerConnectionFactory::default();
    for codec in factory.get_rtp_sender_capabilities(MediaType::Video).codecs {
        println!("send {} {:?}", codec.mime_type, codec.sdp_fmtp_line);
    }

    for (name, kind) in [
        ("screen", DesktopCaptureSourceType::Screen),
        ("window", DesktopCaptureSourceType::Window),
    ] {
        let mut options = DesktopCapturerOptions::new(kind);
        options.set_include_cursor(true);
        let Some(mut capturer) = DesktopCapturer::new(options) else {
            println!("{name}: unavailable");
            continue;
        };
        let sources = capturer.get_source_list();
        println!("{name}: {} sources", sources.len());
        if sources.is_empty() {
            continue;
        }

        // frames, temporary errors, permanent errors, last size
        let stats = Arc::new(Mutex::new((0u32, 0u32, 0u32, (0, 0))));
        let seen = Arc::clone(&stats);
        capturer.start_capture(sources.into_iter().next(), move |result| {
            let mut stats = seen.lock().unwrap();
            match result {
                Ok(frame) => {
                    stats.0 += 1;
                    stats.3 = (frame.width(), frame.height());
                }
                Err(CaptureError::Temporary) => stats.1 += 1,
                Err(CaptureError::Permanent) => stats.2 += 1,
            }
        });
        let started = Instant::now();
        let period = Duration::from_secs_f64(1.0 / 30.0);
        let mut next = started;
        let mut busy = Duration::ZERO;
        while started.elapsed() < Duration::from_secs(3) {
            let before = Instant::now();
            capturer.capture_frame();
            busy += before.elapsed();
            next = (next + period).max(Instant::now());
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        println!(
            "{name}: {:.0} ms inside capture calls",
            busy.as_secs_f64() * 1000.0
        );
        println!(
            "{name}: frames, temporary, permanent, size {:?}",
            stats.lock().unwrap()
        );
    }
}

#[cfg(not(target_os = "windows"))]
fn main() {
    eprintln!("this probe is for Windows");
}
