//! Screen sharing on Windows: the app's own picker chooses a screen or window and WebRTC's
//! desktop capturer reads it. With the `nvenc` feature and an NVIDIA GPU, FFmpeg's NVENC
//! encodes each frame (scaled on the GPU with CUDA where FFmpeg can, else on the CPU) and
//! libwebrtc's pass-through encoder sends the access units, with the latency settings
//! the Linux path uses. Otherwise the frames are converted to I420 and libwebrtc encodes
//! them (software H264).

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
    sync::{Arc, Mutex, atomic::Ordering},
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
    /// encodes with NVENC instead of handing I420 frames to libwebrtc
    #[cfg(feature = "nvenc")]
    encoding: Option<nvenc::Encoding>,
    /// whether a picture has been sent yet
    sent_any: bool,
    sent_at: Instant,
    ended: bool,
    /// why the encoder stopped, when it did
    error: Option<String>,
    /// per second, for `ACCORDANCE_DEBUG_ENCODE`: frames captured, "no frame yet" replies,
    /// time spent converting (or converting and encoding), the last source size
    captured: u32,
    waiting: u32,
    converting: Duration,
    last_size: (u32, u32),
}

impl State {
    fn on_frame(&mut self, width: u32, height: u32, bgra: &[u8], stride: u32) {
        let started = Instant::now();
        let (width, height) = (width / 2 * 2, height / 2 * 2);

        #[cfg(feature = "nvenc")]
        if let Some(encoding) = &mut self.encoding {
            let size = fit((width, height), self.limit);

            if let Err(error) =
                encoding.on_frame(&self.source, (width, height), size, bgra, stride as usize)
            {
                self.error = Some(error);
            }
            self.converting += started.elapsed();
            self.sent_any = true;
            self.sent_at = Instant::now();
            return;
        }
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
        #[cfg(feature = "nvenc")]
        if let Some(encoding) = &mut self.encoding {
            if let Err(error) = encoding.again(&self.source) {
                self.error = Some(error);
            }
            self.sent_at = Instant::now();
            return;
        }

        if let Some(frame) = &self.last {
            self.source.capture_frame(frame);
            self.sent_at = Instant::now();
        }
    }

    fn sent_any(&self) -> bool {
        self.sent_any || self.last.is_some()
    }
}

/// how a share's frames are encoded
pub(crate) enum Encode {
    /// as I420 frames for libwebrtc's own encoder (a plain [`NativeVideoSource`])
    Libwebrtc,
    /// with NVENC up to this bitrate (a source from `NativeVideoSource::new_encoded`)
    #[cfg(feature = "nvenc")]
    Nvenc { ceiling_bps: u64 },
}

/// captures the chosen source at `fps` until `stop` is set or the share ends
pub(crate) fn capture(
    chosen: Option<&str>,
    source: NativeVideoSource,
    limit: VideoResolution,
    fps: u32,
    encode: Encode,
    status: super::CaptureStatus<'_>,
) -> Result<(), String> {
    let super::CaptureStatus { stop, live, report } = status;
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
        #[cfg(feature = "nvenc")]
        encoding: match encode {
            Encode::Libwebrtc => None,
            Encode::Nvenc { ceiling_bps } => Some(nvenc::Encoding::new(fps, ceiling_bps)),
        },
        sent_any: false,
        sent_at: started,
        ended: false,
        error: None,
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
    #[cfg(not(feature = "nvenc"))]
    let _ = encode;

    while !stop.load(Ordering::Relaxed) {
        let before = state.lock().unwrap().captured;

        capturer.capture_frame();

        {
            let mut state = state.lock().unwrap();

            if let Some(error) = state.error.take() {
                return Err(error);
            }

            if state.ended {
                return Err("the shared screen or window closed".into());
            }

            if !state.sent_any() && started.elapsed() >= FIRST_FRAME_WAIT {
                return Err("there is no picture to share. Is the window minimized?".into());
            }

            // nothing new: send the last picture again now and then, for anyone who starts
            // watching, and at once when a viewer asks for a keyframe (NVENC only:
            // libwebrtc's encoder answers those itself)
            #[cfg(feature = "nvenc")]
            let asked = state.captured == before
                && state.encoding.is_some()
                && state.sent_any()
                && state.source.take_keyframe_request();
            #[cfg(not(feature = "nvenc"))]
            let asked = {
                let _ = before;
                false
            };

            if asked {
                #[cfg(feature = "nvenc")]
                if let Some(encoding) = &mut state.encoding {
                    encoding.want_keyframe();
                }
                state.send_last();
            } else if state.sent_at.elapsed() >= REPEAT_AFTER {
                state.send_last();
            }

            if let Some(error) = state.error.take() {
                return Err(error);
            }

            let elapsed = second.elapsed();
            if elapsed >= Duration::from_secs(1) {
                let capture_fps = f64::from(state.captured) / elapsed.as_secs_f64();
                #[cfg(feature = "nvenc")]
                let encoder = state
                    .encoding
                    .as_mut()
                    .map(|encoding| encoding.take_report(elapsed))
                    .unwrap_or_default();
                #[cfg(not(feature = "nvenc"))]
                let encoder = String::new();

                let sample = format!(
                    "Capture source: Windows {kind:?}, {}×{}\nCapture: {:.1} / {} requested fps, {} empty capture replies, {:.1} ms processing per frame\nEncoder: {}",
                    state.last_size.0,
                    state.last_size.1,
                    capture_fps,
                    fps,
                    state.waiting,
                    state.converting.as_secs_f64() * 1000.0 / f64::from(state.captured.max(1)),
                    if encoder.is_empty() {
                        "libwebrtc (see sent stream below)"
                    } else {
                        &encoder
                    },
                );
                if debug {
                    eprintln!(
                        "capture: {} frames, {} without a frame, {:.1} ms each, source {}x{}; {encoder}",
                        state.captured,
                        state.waiting,
                        state.converting.as_secs_f64() * 1000.0 / f64::from(state.captured.max(1)),
                        state.last_size.0,
                        state.last_size.1,
                    );
                }
                state.captured = 0;
                state.waiting = 0;
                state.converting = Duration::ZERO;
                second = Instant::now();
                drop(state);
                *report.lock().unwrap() = Some(sample);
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

/// NVENC through FFmpeg, as on Linux: the same encoder settings, bitrate following and
/// frame budget (see `crate::vaapi`)
#[cfg(feature = "nvenc")]
mod nvenc {
    use crate::vaapi::{
        Codec, CpuScreenEncoder, FrameBudget, GpuApi, Packet, RateFollower, ScreenEncoder,
    };
    use libwebrtc::{
        video_frame::{EncodedFrameType, EncodedVideoCodec, EncodedVideoFrame},
        video_source::{VideoResolution, native::NativeVideoSource},
    };
    use std::{
        sync::OnceLock,
        time::{Duration, Instant},
    };

    /// whether NVENC opens on this computer: an NVIDIA GPU with a recent enough driver and
    /// FFmpeg's DLLs beside the app. Asked once, since opening takes a moment
    pub(crate) fn available() -> bool {
        static AVAILABLE: OnceLock<bool> = OnceLock::new();

        *AVAILABLE.get_or_init(|| {
            match CpuScreenEncoder::new(Codec::Nvenc, (320, 180), (320, 180), 30, 1_000_000) {
                Ok(_) => true,
                Err(error) => {
                    tracing::info!(%error, "no NVENC, screen shares use software H264");
                    false
                }
            }
        })
    }

    enum Encoder {
        /// uploaded, then scaled with CUDA
        Gpu(ScreenEncoder),
        /// converted and scaled on the CPU
        Cpu(CpuScreenEncoder),
    }

    impl Encoder {
        fn source_size(&self) -> (u32, u32) {
            match self {
                Self::Gpu(encoder) => encoder.source_size(),
                Self::Cpu(encoder) => encoder.source_size(),
            }
        }

        fn encode(
            &mut self,
            timestamp_us: i64,
            keyframe: bool,
            bgra: &[u8],
            stride: usize,
        ) -> Result<Vec<Packet>, String> {
            match self {
                Self::Gpu(encoder) => encoder.encode(timestamp_us, keyframe, bgra, stride),
                Self::Cpu(encoder) => encoder.encode(timestamp_us, keyframe, bgra, stride),
            }
        }

        /// NVENC changes rate in place either way
        fn set_bitrate(&mut self, bitrate_bps: u64) {
            match self {
                Self::Gpu(encoder) => {
                    encoder.set_bitrate(bitrate_bps);
                }
                Self::Cpu(encoder) => encoder.set_bitrate(bitrate_bps),
            }
        }
    }

    /// one share's encoder and its latest picture
    pub(super) struct Encoding {
        fps: u32,
        encoder: Option<Encoder>,
        name: &'static str,
        /// CUDA scaling failed once; the CPU scales from then on
        no_cuda: bool,
        rate: RateFollower,
        budget: FrameBudget,
        started: Instant,
        /// the latest capture, rows packed, encoded again while nothing changes
        last: Vec<u8>,
        last_source: (u32, u32),
        last_size: (u32, u32),
        keyframe: bool,
        /// per second, for `ACCORDANCE_DEBUG_ENCODE`
        encoded: u32,
        repeated: u32,
        skipped: u32,
    }

    impl Encoding {
        pub fn new(fps: u32, ceiling_bps: u64) -> Self {
            Self {
                fps,
                encoder: None,
                name: "",
                no_cuda: false,
                rate: RateFollower::new(ceiling_bps),
                budget: FrameBudget::default(),
                started: Instant::now(),
                last: Vec::new(),
                last_source: (0, 0),
                last_size: (0, 0),
                keyframe: false,
                encoded: 0,
                repeated: 0,
                skipped: 0,
            }
        }

        fn open(&mut self, source: (u32, u32), size: (u32, u32)) -> Result<Encoder, String> {
            let bitrate = self.rate.current();

            if !self.no_cuda {
                match ScreenEncoder::new(GpuApi::Cuda, source, size, self.fps, bitrate) {
                    Ok(encoder) => {
                        self.name = "h264_nvenc, CUDA scaling";
                        return Ok(Encoder::Gpu(encoder));
                    }
                    Err(error) => {
                        tracing::debug!(%error, "no CUDA scaling, scaling on the CPU");
                        self.no_cuda = true;
                    }
                }
            }

            self.name = "h264_nvenc, CPU scaling";
            CpuScreenEncoder::new(Codec::Nvenc, source, size, self.fps, bitrate).map(Encoder::Cpu)
        }

        /// a new capture of `source` (even) pixels, to send at `size`
        pub fn on_frame(
            &mut self,
            output: &NativeVideoSource,
            source: (u32, u32),
            size: (u32, u32),
            bgra: &[u8],
            stride: usize,
        ) -> Result<(), String> {
            let row = source.0 as usize * 4;
            let rows = source.1 as usize;

            if stride < row || bgra.len() < stride * (rows - 1) + row {
                return Err("a captured frame was smaller than its size".into());
            }

            self.last.resize(row * rows, 0);
            for (index, packed) in self.last.chunks_exact_mut(row).enumerate() {
                packed.copy_from_slice(&bgra[index * stride..index * stride + row]);
            }
            self.last_source = source;
            self.last_size = size;
            self.encode(output)
        }

        /// the latest capture again: nothing changed, or a viewer asked for a keyframe
        pub fn again(&mut self, output: &NativeVideoSource) -> Result<(), String> {
            if self.last.is_empty() {
                return Ok(());
            }

            self.repeated += 1;
            self.encode(output)
        }

        pub fn want_keyframe(&mut self) {
            self.keyframe = true;
        }

        fn encode(&mut self, output: &NativeVideoSource) -> Result<(), String> {
            let mut keyframe = std::mem::take(&mut self.keyframe) | output.take_keyframe_request();
            let (source, size) = (self.last_source, self.last_size);

            // follow libwebrtc's bitrate target (see `RateFollower`)
            let rebitrate = output.take_rate_control_request().and_then(|request| {
                self.rate
                    .consider(request.target_bitrate_bps, Instant::now())
            });

            if self
                .encoder
                .as_ref()
                .is_none_or(|encoder| encoder.source_size() != source)
            {
                let first = self.encoder.is_none();

                // the old one first: two encoders need not hold GPU memory at once
                self.encoder = None;
                self.encoder = Some(self.open(source, size)?);
                keyframe = true;
                tracing::info!(encoder = self.name, ?source, ?size, "screen encoder");
                if first && std::env::var_os("ACCORDANCE_DEBUG_ENCODE").is_some() {
                    eprintln!("capture: screen encoder {}", self.name);
                }
            } else if let Some(bitrate) = rebitrate {
                self.encoder
                    .as_mut()
                    .expect("checked above")
                    .set_bitrate(bitrate);
            }

            let timestamp_us = self.started.elapsed().as_micros() as i64;
            let bitrate = self.rate.current();

            // a keyframe is always sent: the receiver is waiting for it
            if !keyframe && !self.budget.allow(timestamp_us, bitrate) {
                self.skipped += 1;
                return Ok(());
            }

            let stride = source.0 as usize * 4;
            let packets = self.encoder.as_mut().expect("opened above").encode(
                timestamp_us,
                keyframe,
                &self.last,
                stride,
            )?;

            self.encoded += 1;
            self.budget.spent(
                timestamp_us,
                bitrate,
                packets.iter().map(|packet| packet.data.len()).sum(),
            );

            for packet in packets {
                output.capture_encoded_frame(&EncodedVideoFrame {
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

            Ok(())
        }

        /// Format the last capture interval and reset its counters.
        pub fn take_report(&mut self, elapsed: Duration) -> String {
            let report = format!(
                "{}, {:.1} fps, {} repeated, {} skipped over the bitrate, target {} kb/s",
                self.name,
                f64::from(self.encoded) / elapsed.as_secs_f64(),
                self.repeated,
                self.skipped,
                self.rate.current() / 1000
            );

            self.encoded = 0;
            self.repeated = 0;
            self.skipped = 0;
            report
        }
    }
}

#[cfg(feature = "nvenc")]
pub(crate) use nvenc::available as nvenc_available;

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
