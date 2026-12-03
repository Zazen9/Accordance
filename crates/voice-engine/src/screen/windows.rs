//! Screen sharing on Windows: the app's own picker chooses a screen or window, WebRTC's
//! desktop capturer reads it, and libwebrtc encodes the I420 frames.

use crate::ScreenSource;
use libwebrtc::{
    desktop_capturer::{
        CaptureError, CaptureSource, DesktopCaptureSourceType, DesktopCapturer,
        DesktopCapturerOptions,
    },
    native::yuv_helper,
    video_frame::{I420Buffer, VideoFrame, VideoRotation},
    video_source::{VideoResolution, native::NativeVideoSource},
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// minimized windows capture as a pixel or so
const SMALLEST: u32 = 16;

/// how long a chosen source may take to show a first picture
const FIRST_FRAME_WAIT: Duration = Duration::from_secs(5);

/// an unchanged picture is sent again this often, so someone who starts watching gets one
const REPEAT_AFTER: Duration = Duration::from_millis(500);

/// the largest size inside `limit` with the source's aspect ratio, never larger than the
/// source, with even sides (H264 encodes 4:2:0 in whole 2x2 blocks)
fn fit(source: (u32, u32), limit: (u32, u32)) -> (u32, u32) {
    let scale = (f64::from(limit.0) / f64::from(source.0))
        .min(f64::from(limit.1) / f64::from(source.1))
        .min(1.0);
    let even = |value: f64| ((value.round() as u32) / 2 * 2).max(2);

    (
        even(f64::from(source.0) * scale),
        even(f64::from(source.1) * scale),
    )
}

fn capturer(kind: DesktopCaptureSourceType) -> Option<DesktopCapturer> {
    let mut options = DesktopCapturerOptions::new(kind);

    // a screen share shows the pointer, as the browser's does
    options.set_include_cursor(true);
    DesktopCapturer::new(options)
}

/// the screens, then the windows, that can be shared now
pub(crate) fn sources() -> Vec<ScreenSource> {
    let mut found = Vec::new();

    if let Some(capturer) = capturer(DesktopCaptureSourceType::Screen) {
        for (index, source) in capturer.get_source_list().into_iter().enumerate() {
            found.push(ScreenSource {
                id: format!("screen:{}", source.id()),
                name: format!("Screen {}", index + 1),
                window: false,
            });
        }
    }

    if let Some(capturer) = capturer(DesktopCaptureSourceType::Window) {
        for source in capturer.get_source_list() {
            let title = source.title();

            if !title.trim().is_empty() {
                found.push(ScreenSource {
                    id: format!("window:{}", source.id()),
                    name: title,
                    window: true,
                });
            }
        }
    }

    found
}

/// the kind and number in a [`ScreenSource::id`]
fn parse(id: &str) -> Option<(DesktopCaptureSourceType, u64)> {
    let (kind, number) = id.split_once(':')?;
    let kind = match kind {
        "screen" => DesktopCaptureSourceType::Screen,
        "window" => DesktopCaptureSourceType::Window,
        _ => return None,
    };

    Some((kind, number.parse().ok()?))
}

fn find(capturer: &DesktopCapturer, number: u64) -> Option<CaptureSource> {
    capturer
        .get_source_list()
        .into_iter()
        .find(|source| source.id() == number)
}

/// what the capture callback keeps between frames
struct State {
    source: NativeVideoSource,
    limit: (u32, u32),
    /// the latest picture, sent again while nothing changes
    last: Option<VideoFrame<I420Buffer>>,
    sent_at: Instant,
    ended: bool,
    /// per second, for `ACCORDANCE_DEBUG_ENCODE`: frames captured, "no frame yet" replies,
    /// time spent converting, the last source size
    captured: u32,
    waiting: u32,
    converting: Duration,
    last_size: (u32, u32),
}

impl State {
    fn on_frame(&mut self, width: u32, height: u32, bgra: &[u8], stride: u32) {
        let started = Instant::now();
        let (width, height) = (width / 2 * 2, height / 2 * 2);
        let mut buffer = I420Buffer::new(width, height);
        let (stride_y, stride_u, stride_v) = buffer.strides();
        let (y, u, v) = buffer.data_mut();

        // libyuv names formats by word order: its ARGB is BGRA in memory
        yuv_helper::argb_to_i420(
            bgra,
            stride,
            y,
            stride_y,
            u,
            stride_u,
            v,
            stride_v,
            width as i32,
            height as i32,
        );

        let size = fit((width, height), self.limit);
        let buffer = if size == (width, height) {
            buffer
        } else {
            buffer.scale(size.0 as i32, size.1 as i32)
        };

        self.last = Some(VideoFrame::new(VideoRotation::VideoRotation0, buffer));
        self.converting += started.elapsed();
        self.send_last();
    }

    fn send_last(&mut self) {
        if let Some(frame) = &self.last {
            self.source.capture_frame(frame);
            self.sent_at = Instant::now();
        }
    }
}

/// captures the chosen source at `fps` until `stop` is set or the share ends
pub(crate) fn capture(
    chosen: Option<&str>,
    source: NativeVideoSource,
    limit: VideoResolution,
    fps: u32,
    stop: &AtomicBool,
    live: &Arc<AtomicBool>,
) -> Result<(), String> {
    let (kind, number) = chosen
        .and_then(parse)
        .ok_or("choose a screen or window to share")?;
    let mut capturer = capturer(kind).ok_or("desktop capture is unavailable here")?;
    let selected = find(&capturer, number).ok_or("that screen or window is no longer there")?;
    let started = Instant::now();
    let state = Arc::new(Mutex::new(State {
        source,
        limit: (limit.width, limit.height),
        last: None,
        sent_at: started,
        ended: false,
        captured: 0,
        waiting: 0,
        converting: Duration::ZERO,
        last_size: (0, 0),
    }));
    let callback_state = Arc::clone(&state);
    let callback_live = Arc::clone(live);

    capturer.start_capture(Some(selected), move |result| {
        let mut state = callback_state.lock().unwrap();

        match result {
            Ok(frame) => {
                let (width, height) = (frame.width().max(0) as u32, frame.height().max(0) as u32);

                state.captured += 1;
                state.last_size = (width, height);

                if width >= SMALLEST && height >= SMALLEST {
                    state.on_frame(width, height, frame.data(), frame.stride());
                    callback_live.store(true, Ordering::Relaxed);
                }
            }
            Err(CaptureError::Temporary) => state.waiting += 1,
            Err(CaptureError::Permanent) => state.ended = true,
        }
    });

    let period = Duration::from_secs_f64(1.0 / f64::from(fps));
    let mut next = Instant::now();
    let debug = std::env::var_os("ACCORDANCE_DEBUG_ENCODE").is_some();
    let mut second = Instant::now();

    while !stop.load(Ordering::Relaxed) {
        capturer.capture_frame();

        {
            let mut state = state.lock().unwrap();

            if state.ended {
                return Err("the shared screen or window closed".into());
            }

            if state.last.is_none() && started.elapsed() >= FIRST_FRAME_WAIT {
                return Err("there is no picture to share. Is the window minimized?".into());
            }

            if state.sent_at.elapsed() >= REPEAT_AFTER {
                state.send_last();
            }

            if debug && second.elapsed() >= Duration::from_secs(1) {
                eprintln!(
                    "capture: {} frames, {} without a frame, converting {:.1} ms each, source {}x{}",
                    state.captured,
                    state.waiting,
                    state.converting.as_secs_f64() * 1000.0 / f64::from(state.captured.max(1)),
                    state.last_size.0,
                    state.last_size.1
                );
                state.captured = 0;
                state.waiting = 0;
                state.converting = Duration::ZERO;
                second = Instant::now();
            }
        }

        next += period;

        let now = Instant::now();

        if next < now {
            // fell behind: drop the missed frames rather than bursting to catch up
            next = now;
        }

        std::thread::sleep(next.saturating_duration_since(now));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_inside_keeping_the_aspect_ratio() {
        assert_eq!(fit((2561, 1533), (1920, 1080)), (1804, 1080));
        assert_eq!(fit((2560, 1600), (1920, 1080)), (1728, 1080));
        assert_eq!(fit((3840, 2160), (1920, 1080)), (1920, 1080));
        // never upscaled, and always even
        assert_eq!(fit((1281, 721), (1920, 1080)), (1280, 720));
        assert_eq!(fit((800, 3000), (1920, 1080)), (288, 1080));
    }

    #[test]
    fn reads_source_ids() {
        assert_eq!(
            parse("screen:0"),
            Some((DesktopCaptureSourceType::Screen, 0))
        );
        assert_eq!(
            parse("window:131588"),
            Some((DesktopCaptureSourceType::Window, 131588))
        );
        assert_eq!(parse("window:"), None);
        assert_eq!(parse("camera:1"), None);
    }
}
