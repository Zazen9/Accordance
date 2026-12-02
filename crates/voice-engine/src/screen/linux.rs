//! Screen sharing on Linux: WebRTC's desktop capturer (xdg-desktop-portal and PipeWire,
//! the one way that works on Wayland) feeds a hardware or software H264 encoder.
//! The access units go to libwebrtc's pass-through encoder.
//!
//! Everything runs on one thread: the portal's D-Bus replies arrive on GLib's default
//! context, so the thread pumps it between captures, as `examples/screen_capture.rs` does.

use crate::{
    VideoEncoder,
    vaapi::{Packet, RateFollower, ScreenEncoder, SoftwareScreenEncoder},
};
use libwebrtc::{
    desktop_capturer::{
        CaptureError, DesktopCaptureSourceType, DesktopCapturer, DesktopCapturerOptions,
    },
    video_frame::{EncodedFrameType, EncodedVideoCodec, EncodedVideoFrame},
    video_source::{VideoResolution, native::NativeVideoSource},
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

// the prebuilt WebRTC portal capture uses GIO and GLib directly
#[link(name = "gio-2.0")]
#[link(name = "gobject-2.0")]
#[link(name = "glib-2.0")]
unsafe extern "C" {
    fn g_main_context_iteration(context: *mut std::ffi::c_void, may_block: i32) -> i32;
}

/// the largest size inside `limit` with the source's aspect ratio, never larger than the
/// source, with even sides (H264 encodes 4:2:0 in whole 2x2 blocks)
pub(crate) fn fit(source: (u32, u32), limit: (u32, u32)) -> (u32, u32) {
    let scale = (f64::from(limit.0) / f64::from(source.0))
        .min(f64::from(limit.1) / f64::from(source.1))
        .min(1.0);
    let even = |value: f64| ((value.round() as u32) / 2 * 2).max(2);

    (
        even(f64::from(source.0) * scale),
        even(f64::from(source.1) * scale),
    )
}

/// what the capture callback keeps between frames
struct State {
    source: NativeVideoSource,
    limit: (u32, u32),
    fps: u32,
    encoder: Option<CaptureEncoder>,
    encoder_mode: VideoEncoder,
    rate: RateFollower,
    started: Instant,
    error: Option<String>,
    ended: bool,
    /// per second, for `ACCORDANCE_DEBUG_ENCODE`: frames captured, "no frame yet" replies,
    /// frames encoded, the last source size
    captured: u32,
    waiting: u32,
    encoded: u32,
    last_size: (u32, u32),
}

enum CaptureEncoder {
    Hardware(ScreenEncoder),
    Software(SoftwareScreenEncoder),
}

impl CaptureEncoder {
    fn source_size(&self) -> (u32, u32) {
        match self {
            Self::Hardware(encoder) => encoder.source_size(),
            Self::Software(encoder) => encoder.source_size(),
        }
    }

    fn encode(
        &mut self,
        timestamp: i64,
        keyframe: bool,
        bgra: &[u8],
        stride: usize,
    ) -> Result<Vec<Packet>, String> {
        match self {
            Self::Hardware(encoder) => encoder.encode(timestamp, keyframe, bgra, stride),
            Self::Software(encoder) => encoder.encode(timestamp, keyframe, bgra, stride),
        }
    }
}

impl State {
    fn open_encoder(
        &mut self,
        source: (u32, u32),
        size: (u32, u32),
    ) -> Result<CaptureEncoder, String> {
        let bitrate = self.rate.current();
        if self.encoder_mode != VideoEncoder::Software {
            match ScreenEncoder::new(source.0, source.1, size.0, size.1, self.fps, bitrate) {
                Ok(encoder) => return Ok(CaptureEncoder::Hardware(encoder)),
                Err(error) if self.encoder_mode == VideoEncoder::Hardware => return Err(error),
                Err(error) => {
                    tracing::info!(%error, "VA-API unavailable, using software screen encoding");
                    self.encoder_mode = VideoEncoder::Software;
                }
            }
        }
        SoftwareScreenEncoder::new(source, size, self.fps, bitrate).map(CaptureEncoder::Software)
    }

    fn on_frame(&mut self, width: u32, height: u32, bgra: &[u8], stride: usize) {
        if self.error.is_some() {
            return;
        }

        let size = fit((width, height), self.limit);
        let mut keyframe = self.source.take_keyframe_request();

        // follow libwebrtc's bitrate target by reopening (see `RateFollower`)
        let rebitrate = self.source.take_rate_control_request().and_then(|request| {
            self.rate
                .consider(request.target_bitrate_bps, Instant::now())
        });

        // a new encoder for the first frame, a resized window or a new bitrate; it has to
        // start with a keyframe
        if self
            .encoder
            .as_ref()
            .is_none_or(|encoder| encoder.source_size() != (width, height))
            || rebitrate.is_some()
        {
            match self.open_encoder((width, height), size) {
                Ok(encoder) => {
                    if self.encoder.is_none()
                        && std::env::var_os("ACCORDANCE_DEBUG_ENCODE").is_some()
                    {
                        let name = match &encoder {
                            CaptureEncoder::Hardware(_) => "h264_vaapi",
                            CaptureEncoder::Software(_) => "libx264",
                        };
                        eprintln!("capture: screen encoder {name}");
                    }
                    self.encoder = Some(encoder);
                    keyframe = true;
                }
                Err(error) => {
                    self.error = Some(error);
                    return;
                }
            }
        }

        let timestamp_us = self.started.elapsed().as_micros() as i64;
        let encoder = self.encoder.as_mut().expect("made above");

        match encoder.encode(timestamp_us, keyframe, bgra, stride) {
            Ok(packets) => {
                self.encoded += 1;

                for packet in packets {
                    self.source.capture_encoded_frame(&EncodedVideoFrame {
                        codec: EncodedVideoCodec::H264,
                        payload: &packet.data,
                        timestamp_us,
                        frame_type: if packet.key {
                            EncodedFrameType::Key
                        } else {
                            EncodedFrameType::Delta
                        },
                        resolution: VideoResolution {
                            width: size.0,
                            height: size.1,
                        },
                        frame_metadata: None,
                    });
                }
            }
            Err(error) => self.error = Some(error),
        }
    }
}

/// opens the system's share picker, then captures at `fps` and encodes each frame until
/// `stop` is set or the share ends (the user stops it, or the portal fails)
pub(crate) fn capture_and_encode(
    source: NativeVideoSource,
    limit: VideoResolution,
    fps: u32,
    ceiling_bps: u64,
    encoder_mode: VideoEncoder,
    stop: &AtomicBool,
    live: &Arc<AtomicBool>,
) -> Result<(), String> {
    let mut options = DesktopCapturerOptions::new(DesktopCaptureSourceType::Generic);

    // a screen share shows the pointer, as the browser's does
    options.set_include_cursor(true);

    let mut capturer =
        DesktopCapturer::new(options).ok_or("desktop capture is unavailable here")?;
    let state = Arc::new(Mutex::new(State {
        source,
        limit: (limit.width, limit.height),
        fps,
        encoder: None,
        encoder_mode,
        rate: RateFollower::new(ceiling_bps),
        started: Instant::now(),
        error: None,
        ended: false,
        captured: 0,
        waiting: 0,
        encoded: 0,
        last_size: (0, 0),
    }));
    let callback_state = Arc::clone(&state);
    let live = Arc::clone(live);

    capturer.start_capture(None, move |result| {
        let mut state = callback_state.lock().unwrap();

        match result {
            Ok(frame) => {
                let (width, height) = (frame.width().max(0) as u32, frame.height().max(0) as u32);

                state.captured += 1;
                state.last_size = (width, height);

                if width >= 2 && height >= 2 {
                    live.store(true, Ordering::Relaxed);
                    state.on_frame(width, height, frame.data(), frame.stride() as usize);
                }
            }
            // no frame yet (the picker is open) or none changed
            Err(CaptureError::Temporary) => state.waiting += 1,
            Err(CaptureError::Permanent) => state.ended = true,
        }
    });

    let period = Duration::from_secs_f64(1.0 / f64::from(fps));
    let mut next = Instant::now();
    let debug = std::env::var_os("ACCORDANCE_DEBUG_ENCODE").is_some();
    let mut second = Instant::now();

    while !stop.load(Ordering::Relaxed) {
        for _ in 0..16 {
            // SAFETY: GLib accepts a null context for the default context and 0 for "do not
            // block"
            if unsafe { g_main_context_iteration(std::ptr::null_mut(), 0) } == 0 {
                break;
            }
        }

        capturer.capture_frame();

        {
            let mut state = state.lock().unwrap();

            if let Some(error) = state.error.take() {
                return Err(error);
            }

            if state.ended {
                return Err("the screen share ended or the portal refused it".into());
            }

            if debug && second.elapsed() >= Duration::from_secs(1) {
                eprintln!(
                    "capture: {} frames, {} without a frame, {} encoded, source {}x{}",
                    state.captured,
                    state.waiting,
                    state.encoded,
                    state.last_size.0,
                    state.last_size.1
                );
                state.captured = 0;
                state.waiting = 0;
                state.encoded = 0;
                second = Instant::now();
            }
        }

        next += period;

        let now = Instant::now();

        if next < now {
            next = now + period;
        }

        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn fits_inside_keeping_the_aspect_ratio() {
        assert_eq!(fit((2561, 1533), (1920, 1080)), (1804, 1080));
        assert_eq!(fit((2560, 1600), (1920, 1080)), (1728, 1080));
        assert_eq!(fit((3840, 2160), (1920, 1080)), (1920, 1080));
        // never upscaled, and always even
        assert_eq!(fit((1281, 721), (1920, 1080)), (1280, 720));
        assert_eq!(fit((800, 3000), (1920, 1080)), (288, 1080));
    }
}
