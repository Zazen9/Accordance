//! One looping, muted MP4 clip: a thread demuxes with libavformat, decodes with
//! libavcodec, packs each picture as I420 and keeps only the newest frame for the
//! viewer (no queue, so memory does not grow with play time). Playback follows the
//! stream's timestamps and starts again at the end, as a GIF does.

use ffmpeg_sys_next as ff;
use std::{
    ffi::{CStr, CString, c_int},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use voice_engine::VideoFrame;

/// `EAGAIN` on Linux
const EAGAIN: c_int = 11;

/// what a clip has done so far, read by the status line once a second
#[derive(Default)]
pub struct Stats {
    pub frames: AtomicU64,
    /// time spent in demuxing, decoding and packing, in nanoseconds
    pub busy_ns: AtomicU64,
    pub loops: AtomicU64,
    pub error: Mutex<Option<String>>,
}

pub struct Clip {
    stop: Arc<AtomicBool>,
    latest: Arc<Mutex<Option<Arc<VideoFrame>>>>,
    pub stats: Arc<Stats>,
    thread: Option<JoinHandle<()>>,
}

impl Clip {
    /// starts playing `path`; `paced` follows the timestamps, otherwise it decodes as
    /// fast as it can (to measure decoding capacity)
    pub fn play(path: PathBuf, paced: bool) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let latest = Arc::new(Mutex::new(None));
        let stats = Arc::new(Stats::default());
        let thread = std::thread::Builder::new()
            .name("mp4-clip".into())
            .spawn({
                let (stop, latest, stats) = (stop.clone(), latest.clone(), stats.clone());
                move || {
                    if let Err(error) = run(&path, paced, &stop, &latest, &stats) {
                        *stats.error.lock().unwrap() = Some(error);
                    }
                }
            })
            .expect("spawning a clip thread");

        Self {
            stop,
            latest,
            stats,
            thread: Some(thread),
        }
    }

    pub fn latest(&self) -> Option<Arc<VideoFrame>> {
        self.latest.lock().unwrap().clone()
    }
}

impl Drop for Clip {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(
    path: &Path,
    paced: bool,
    stop: &AtomicBool,
    latest: &Mutex<Option<Arc<VideoFrame>>>,
    stats: &Stats,
) -> Result<(), String> {
    let mut decoder = Decoder::open(path)?;
    let mut sequence = 0;
    let mut started = Instant::now();
    // where the current pass starts on the clip's timeline, and where it ends
    let (mut first_pts, mut pass_end) = (None::<f64>, 0.0_f64);

    while !stop.load(Ordering::Relaxed) {
        let busy = Instant::now();
        let Some(picture) = decoder.next()? else {
            // the end: start again where this pass finished
            stats.loops.fetch_add(1, Ordering::Relaxed);
            started += Duration::from_secs_f64(pass_end.max(1.0 / 30.0));
            first_pts = None;
            pass_end = 0.0;
            decoder.rewind()?;
            continue;
        };
        let first = *first_pts.get_or_insert(picture.pts);
        let at = picture.pts - first;
        pass_end = at + picture.duration;
        sequence += 1;
        let frame = Arc::new(decoder.pack(sequence)?);
        stats
            .busy_ns
            .fetch_add(busy.elapsed().as_nanos() as u64, Ordering::Relaxed);

        if paced {
            // sleep in short steps so dropping the clip stops it promptly
            let due = started + Duration::from_secs_f64(at.max(0.0));
            while let Some(wait) = due.checked_duration_since(Instant::now()) {
                if stop.load(Ordering::Relaxed) {
                    return Ok(());
                }
                std::thread::sleep(wait.min(Duration::from_millis(20)));
            }
        }
        *latest.lock().unwrap() = Some(frame);
        stats.frames.fetch_add(1, Ordering::Relaxed);
    }
    Ok(())
}

struct Picture {
    /// seconds on the stream's timeline
    pts: f64,
    duration: f64,
}

struct Decoder {
    format: *mut ff::AVFormatContext,
    codec: *mut ff::AVCodecContext,
    packet: *mut ff::AVPacket,
    frame: *mut ff::AVFrame,
    stream: c_int,
    time_base: f64,
    frame_duration: f64,
    draining: bool,
}

fn error_text(code: c_int) -> String {
    let mut buffer = [0 as std::ffi::c_char; 128];
    // SAFETY: av_strerror writes a NUL-terminated string into the buffer it is given
    unsafe {
        ff::av_strerror(code, buffer.as_mut_ptr(), buffer.len());
        CStr::from_ptr(buffer.as_ptr())
            .to_string_lossy()
            .into_owned()
    }
}

fn check(code: c_int, what: &str) -> Result<c_int, String> {
    if code < 0 {
        Err(format!("{what}: {}", error_text(code)))
    } else {
        Ok(code)
    }
}

impl Decoder {
    fn open(path: &Path) -> Result<Self, String> {
        let name = CString::new(path.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
        let mut decoder = Self {
            format: ptr::null_mut(),
            codec: ptr::null_mut(),
            packet: ptr::null_mut(),
            frame: ptr::null_mut(),
            stream: -1,
            time_base: 0.0,
            frame_duration: 1.0 / 30.0,
            draining: false,
        };
        // SAFETY: each pointer is checked before use, and `Drop` frees whatever was
        // allocated if a later step fails
        unsafe {
            check(
                ff::avformat_open_input(
                    &mut decoder.format,
                    name.as_ptr(),
                    ptr::null(),
                    ptr::null_mut(),
                ),
                "opening the clip",
            )?;
            check(
                ff::avformat_find_stream_info(decoder.format, ptr::null_mut()),
                "reading the clip's streams",
            )?;
            let mut codec: *const ff::AVCodec = ptr::null();
            decoder.stream = check(
                ff::av_find_best_stream(
                    decoder.format,
                    ff::AVMediaType::AVMEDIA_TYPE_VIDEO,
                    -1,
                    -1,
                    &mut codec,
                    0,
                ),
                "finding a video stream",
            )?;
            if codec.is_null() {
                return Err("no decoder for the clip's video".into());
            }
            let stream = *(*decoder.format).streams.add(decoder.stream as usize);
            let base = (*stream).time_base;
            decoder.time_base = f64::from(base.num) / f64::from(base.den);
            let rate = (*stream).avg_frame_rate;
            if rate.num > 0 && rate.den > 0 {
                decoder.frame_duration = f64::from(rate.den) / f64::from(rate.num);
            }

            decoder.codec = ff::avcodec_alloc_context3(codec);
            if decoder.codec.is_null() {
                return Err("could not allocate the decoder".into());
            }
            check(
                ff::avcodec_parameters_to_context(decoder.codec, (*stream).codecpar),
                "configuring the decoder",
            )?;
            // one core per clip: GIF-sized pictures decode quickly, and several clips
            // play at once
            (*decoder.codec).thread_count = 1;
            check(
                ff::avcodec_open2(decoder.codec, codec, ptr::null_mut()),
                "opening the decoder",
            )?;
            decoder.packet = ff::av_packet_alloc();
            decoder.frame = ff::av_frame_alloc();
            if decoder.packet.is_null() || decoder.frame.is_null() {
                return Err("could not allocate decoding buffers".into());
            }
        }
        Ok(decoder)
    }

    /// the next decoded picture, or `None` at the end of the clip
    fn next(&mut self) -> Result<Option<Picture>, String> {
        // SAFETY: the contexts were opened in `open` and are used from this thread only
        unsafe {
            loop {
                let received = ff::avcodec_receive_frame(self.codec, self.frame);
                if received == 0 {
                    let frame = &*self.frame;
                    let timestamp = if frame.best_effort_timestamp == ff::AV_NOPTS_VALUE {
                        frame.pts
                    } else {
                        frame.best_effort_timestamp
                    };
                    let duration = if frame.duration > 0 {
                        frame.duration as f64 * self.time_base
                    } else {
                        self.frame_duration
                    };
                    return Ok(Some(Picture {
                        pts: timestamp as f64 * self.time_base,
                        duration,
                    }));
                }
                if received == ff::AVERROR_EOF {
                    return Ok(None);
                }
                if received != ff::AVERROR(EAGAIN) {
                    check(received, "decoding")?;
                }

                // the decoder wants more input
                let read = ff::av_read_frame(self.format, self.packet);
                if read == ff::AVERROR_EOF {
                    if !self.draining {
                        self.draining = true;
                        check(
                            ff::avcodec_send_packet(self.codec, ptr::null()),
                            "draining the decoder",
                        )?;
                    }
                    continue;
                }
                check(read, "reading the clip")?;
                let sent = if (*self.packet).stream_index == self.stream {
                    ff::avcodec_send_packet(self.codec, self.packet)
                } else {
                    0
                };
                ff::av_packet_unref(self.packet);
                check(sent, "decoding")?;
            }
        }
    }

    fn rewind(&mut self) -> Result<(), String> {
        // SAFETY: as in `next`
        unsafe {
            check(
                ff::av_seek_frame(
                    self.format,
                    self.stream,
                    0,
                    ff::AVSEEK_FLAG_BACKWARD as c_int,
                ),
                "returning to the start",
            )?;
            ff::avcodec_flush_buffers(self.codec);
        }
        self.draining = false;
        Ok(())
    }

    /// the last decoded picture as packed I420, the layout `blitz-screen` draws
    fn pack(&self, sequence: u64) -> Result<VideoFrame, String> {
        // SAFETY: the frame holds a decoded picture; each row read stays within
        // `linesize` bytes of its plane and within the plane's height
        unsafe {
            let frame = &*self.frame;
            let format = frame.format;
            if format != ff::AVPixelFormat::AV_PIX_FMT_YUV420P as c_int
                && format != ff::AVPixelFormat::AV_PIX_FMT_YUVJ420P as c_int
            {
                // GIPHY's MP4s are 4:2:0; others would go through libswscale
                return Err(format!("unsupported pixel format {format}"));
            }
            let (width, height) = (frame.width as usize, frame.height as usize);
            let (chroma_width, chroma_height) = (width.div_ceil(2), height.div_ceil(2));
            let mut data = Vec::with_capacity(width * height + 2 * chroma_width * chroma_height);
            for (plane, plane_width, rows) in [
                (0, width, height),
                (1, chroma_width, chroma_height),
                (2, chroma_width, chroma_height),
            ] {
                let stride = frame.linesize[plane] as usize;
                for row in 0..rows {
                    data.extend_from_slice(std::slice::from_raw_parts(
                        frame.data[plane].add(row * stride),
                        plane_width,
                    ));
                }
            }
            Ok(VideoFrame {
                width: width as u32,
                height: height as u32,
                sequence,
                received_at: Instant::now(),
                data,
            })
        }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: each free function accepts a pointer to null and nulls it
        unsafe {
            ff::av_frame_free(&mut self.frame);
            ff::av_packet_free(&mut self.packet);
            ff::avcodec_free_context(&mut self.codec);
            ff::avformat_close_input(&mut self.format);
        }
    }
}
