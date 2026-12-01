//! H264 encoding with FFmpeg's VA-API encoder (`h264_vaapi`), for the `vaapi`
//! feature on Linux. LiveKit's own VA-API H264 encoder crashes Mesa's radeonsi driver
//! (see the plan), so the engine encodes here and hands the access units to libwebrtc's
//! pass-through encoder.
//!
//! Two inputs: [`H264Encoder`] takes pictures written straight into an NV12 frame (the
//! generated test pattern); [`ScreenEncoder`] takes captured BGRA frames of any size,
//! uploads them to the GPU and converts and scales them there with VA-API video processing
//! (`scale_vaapi`), so the CPU never touches the pixels beyond the upload.
//! [`SoftwareScreenEncoder`] supplies the libx264 fallback for desktop capture.
//!
//! Settings for real-time sending: Constrained Baseline (what browsers and libwebrtc both
//! decode), no B-frames, one frame in flight, constant bitrate, the H264 level chosen by
//! the encoder from the size and frame rate (3.1 for 720p30, 4.2 for 1080p60), keyframes
//! only when asked for (or every ten seconds). Output is Annex B, with the parameter sets
//! in band before each keyframe.

use ffmpeg_sys_next as ff;
use std::{
    ffi::{CStr, CString, c_int},
    ptr,
};

/// `EAGAIN` on Linux
const EAGAIN: c_int = 11;
// libswscale's SWS_BILINEAR flag, a macro in older FFmpeg and an enum in newer versions.
const BILINEAR: c_int = 2;

/// one encoded access unit
pub(crate) struct Packet {
    pub data: Vec<u8>,
    pub key: bool,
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

/// the default VA-API device (the first render node)
///
/// # Safety
/// the returned reference must be released with `av_buffer_unref`
unsafe fn open_device() -> Result<*mut ff::AVBufferRef, String> {
    let mut device = ptr::null_mut();

    // SAFETY: av_hwdevice_ctx_create fills `device` on success
    unsafe {
        check(
            ff::av_hwdevice_ctx_create(
                &mut device,
                ff::AVHWDeviceType::AV_HWDEVICE_TYPE_VAAPI,
                ptr::null(),
                ptr::null_mut(),
                0,
            ),
            "opening the VA-API device",
        )?;
    }

    Ok(device)
}

/// a pool of VA-API surfaces of `format` (as uploaded from the CPU)
///
/// # Safety
/// `device` must be a VA-API device reference; the result must be released with
/// `av_buffer_unref`
unsafe fn surface_pool(
    device: *mut ff::AVBufferRef,
    format: ff::AVPixelFormat,
    width: u32,
    height: u32,
) -> Result<*mut ff::AVBufferRef, String> {
    // SAFETY: the frames context is allocated for `device` and set up before init
    unsafe {
        let mut pool = ff::av_hwframe_ctx_alloc(device);

        if pool.is_null() {
            return Err("could not allocate VA-API frames".into());
        }

        let frames = &mut *((*pool).data as *mut ff::AVHWFramesContext);

        frames.format = ff::AVPixelFormat::AV_PIX_FMT_VAAPI;
        frames.sw_format = format;
        frames.width = width as c_int;
        frames.height = height as c_int;
        frames.initial_pool_size = 4;

        if let Err(error) = check(ff::av_hwframe_ctx_init(pool), "setting up VA-API frames") {
            ff::av_buffer_unref(&mut pool);
            return Err(error);
        }

        Ok(pool)
    }
}

/// Opens hardware H264 for VA-API frames, or libx264 when `frames` is null.
///
/// # Safety
/// `frames` must be null or a valid VA-API frames context. The result must be freed
/// with `avcodec_free_context`.
unsafe fn open_h264(
    frames: *mut ff::AVBufferRef,
    width: u32,
    height: u32,
    fps: u32,
    bitrate_bps: u64,
) -> Result<*mut ff::AVCodecContext, String> {
    // SAFETY: plain FFmpeg setup on a context this function owns until it returns it
    unsafe {
        let software = frames.is_null();
        let name = if software { c"libx264" } else { c"h264_vaapi" };
        let codec = ff::avcodec_find_encoder_by_name(name.as_ptr());

        if codec.is_null() {
            return Err(format!("FFmpeg has no {} encoder", name.to_string_lossy()));
        }

        let mut context = ff::avcodec_alloc_context3(codec);

        if context.is_null() {
            return Err("could not allocate the encoder".into());
        }

        let setup = (|| {
            let c = &mut *context;
            let bitrate = bitrate_bps.min(i64::MAX as u64) as i64;

            c.width = width as c_int;
            c.height = height as c_int;
            // timestamps are capture times in microseconds
            c.time_base = ff::AVRational {
                num: 1,
                den: 1_000_000,
            };
            c.framerate = ff::AVRational {
                num: fps as c_int,
                den: 1,
            };
            c.pix_fmt = if software {
                ff::AVPixelFormat::AV_PIX_FMT_YUV420P
            } else {
                ff::AVPixelFormat::AV_PIX_FMT_VAAPI
            };
            c.bit_rate = bitrate;
            c.rc_max_rate = bitrate;
            // about half a second of buffer: steady enough for CBR, short enough for calls
            c.rc_buffer_size = (bitrate / 2).min(c_int::MAX as i64) as c_int;
            c.gop_size = (fps * 10) as c_int;
            c.max_b_frames = 0;

            let options = if software {
                &[
                    (c"profile", c"baseline"),
                    (c"preset", c"ultrafast"),
                    (c"tune", c"zerolatency"),
                    (c"x264-params", c"annexb=1:repeat-headers=1:scenecut=0"),
                ][..]
            } else {
                &[
                    (c"profile", c"constrained_baseline"),
                    (c"rc_mode", c"CBR"),
                    (c"async_depth", c"1"),
                ][..]
            };

            for &(key, value) in options {
                check(
                    ff::av_opt_set(c.priv_data, key.as_ptr(), value.as_ptr(), 0),
                    &format!("setting {}", key.to_string_lossy()),
                )?;
            }

            if !software {
                c.hw_frames_ctx = ff::av_buffer_ref(frames);
            }
            check(
                ff::avcodec_open2(context, codec, ptr::null_mut()),
                "opening the H264 encoder",
            )?;

            Ok::<(), String>(())
        })();

        match setup {
            Ok(()) => Ok(context),
            Err(error) => {
                ff::avcodec_free_context(&mut context);
                Err(error)
            }
        }
    }
}

/// Sends `picture` to the encoder and collects the access units.
///
/// # Safety
/// `context` must be an open encoder and `packet` an allocated packet
unsafe fn encode_surface(
    context: *mut ff::AVCodecContext,
    packet: *mut ff::AVPacket,
    picture: *mut ff::AVFrame,
    timestamp_us: i64,
    keyframe: bool,
) -> Result<Vec<Packet>, String> {
    // SAFETY: as documented above
    unsafe {
        (*picture).pts = timestamp_us;

        if keyframe {
            (*picture).pict_type = ff::AVPictureType::AV_PICTURE_TYPE_I;
            (*picture).flags |= ff::AV_FRAME_FLAG_KEY;
        } else {
            (*picture).pict_type = ff::AVPictureType::AV_PICTURE_TYPE_NONE;
            (*picture).flags &= !ff::AV_FRAME_FLAG_KEY;
        }

        check(ff::avcodec_send_frame(context, picture), "encoding")?;

        let mut packets = Vec::new();

        loop {
            let received = ff::avcodec_receive_packet(context, packet);

            if received == ff::AVERROR(EAGAIN) || received == ff::AVERROR_EOF {
                break;
            }

            check(received, "reading an encoded frame")?;

            let p = &*packet;

            packets.push(Packet {
                data: std::slice::from_raw_parts(p.data, p.size as usize).to_vec(),
                key: p.flags & ff::AV_PKT_FLAG_KEY != 0,
            });
            ff::av_packet_unref(packet);
        }

        Ok(packets)
    }
}

/// an `AVFrame` freed on drop
struct Frame(*mut ff::AVFrame);

impl Frame {
    fn new() -> Result<Self, String> {
        // SAFETY: av_frame_alloc returns an empty frame or null
        let frame = unsafe { ff::av_frame_alloc() };

        if frame.is_null() {
            Err("could not allocate a frame".into())
        } else {
            Ok(Self(frame))
        }
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        // SAFETY: the frame is owned here; av_frame_free accepts any allocated frame
        unsafe { ff::av_frame_free(&mut self.0) }
    }
}

/// encodes pictures written into an NV12 frame on the CPU (the test pattern)
pub(crate) struct H264Encoder {
    device: *mut ff::AVBufferRef,
    frames: *mut ff::AVBufferRef,
    context: *mut ff::AVCodecContext,
    /// the CPU-side NV12 frame each picture is written into before upload
    staging: *mut ff::AVFrame,
    packet: *mut ff::AVPacket,
    height: u32,
}

// the FFmpeg objects belong to this encoder alone and are only used from one thread at a
// time (the encoder thread)
unsafe impl Send for H264Encoder {}

impl H264Encoder {
    /// opens the VA-API device and the encoder for `width` x `height` at `fps`
    pub fn new(width: u32, height: u32, fps: u32, bitrate_bps: u64) -> Result<Self, String> {
        let mut encoder = Self {
            device: ptr::null_mut(),
            frames: ptr::null_mut(),
            context: ptr::null_mut(),
            staging: ptr::null_mut(),
            packet: ptr::null_mut(),
            height,
        };

        // SAFETY: plain FFmpeg setup; every pointer is checked before use, and `Drop`
        // frees whatever was made if a step fails
        unsafe {
            encoder.device = open_device()?;
            encoder.frames = surface_pool(
                encoder.device,
                ff::AVPixelFormat::AV_PIX_FMT_NV12,
                width,
                height,
            )?;
            encoder.context = open_h264(encoder.frames, width, height, fps, bitrate_bps)?;
            encoder.staging = ff::av_frame_alloc();
            encoder.packet = ff::av_packet_alloc();

            if encoder.staging.is_null() || encoder.packet.is_null() {
                return Err("could not allocate a frame or packet".into());
            }

            let staging = &mut *encoder.staging;

            staging.format = ff::AVPixelFormat::AV_PIX_FMT_NV12 as c_int;
            staging.width = width as c_int;
            staging.height = height as c_int;
            check(
                ff::av_frame_get_buffer(encoder.staging, 0),
                "allocating the staging frame",
            )?;
        }

        Ok(encoder)
    }

    /// writes the next picture into the NV12 staging frame with `fill(y, y_stride, uv,
    /// uv_stride)`, uploads it to the GPU and encodes it; returns the access units that
    /// came out (usually one, since one frame is in flight)
    pub fn encode(
        &mut self,
        timestamp_us: i64,
        keyframe: bool,
        fill: impl FnOnce(&mut [u8], usize, &mut [u8], usize),
    ) -> Result<Vec<Packet>, String> {
        // SAFETY: the staging frame was allocated for this size and format in `new`; the
        // slices cover exactly its planes; FFmpeg objects are used as documented
        unsafe {
            check(
                ff::av_frame_make_writable(self.staging),
                "reusing the staging frame",
            )?;

            let staging = &mut *self.staging;
            let (y_stride, uv_stride) =
                (staging.linesize[0] as usize, staging.linesize[1] as usize);
            let y =
                std::slice::from_raw_parts_mut(staging.data[0], y_stride * self.height as usize);
            let uv = std::slice::from_raw_parts_mut(
                staging.data[1],
                uv_stride * self.height.div_ceil(2) as usize,
            );

            fill(y, y_stride, uv, uv_stride);

            let picture = Frame::new()?;

            check(
                ff::av_hwframe_get_buffer(self.frames, picture.0, 0),
                "getting a VA-API surface",
            )?;
            check(
                ff::av_hwframe_transfer_data(picture.0, self.staging, 0),
                "uploading the picture",
            )?;

            encode_surface(self.context, self.packet, picture.0, timestamp_us, keyframe)
        }
    }
}

impl Drop for H264Encoder {
    fn drop(&mut self) {
        // SAFETY: each free function accepts a null pointer, and each pointer is owned here
        unsafe {
            ff::av_packet_free(&mut self.packet);
            ff::av_frame_free(&mut self.staging);
            ff::avcodec_free_context(&mut self.context);
            ff::av_buffer_unref(&mut self.frames);
            ff::av_buffer_unref(&mut self.device);
        }
    }
}

/// encodes captured BGRA frames: each is uploaded as a VA-API surface of the source's size,
/// converted to NV12 and scaled to the send size by VA-API video processing (`scale_vaapi`)
/// and encoded, all on the GPU
pub(crate) struct ScreenEncoder {
    device: *mut ff::AVBufferRef,
    /// BGRA surfaces of the source's size, the upload target
    sources: *mut ff::AVBufferRef,
    graph: *mut ff::AVFilterGraph,
    input: *mut ff::AVFilterContext,
    output: *mut ff::AVFilterContext,
    context: *mut ff::AVCodecContext,
    packet: *mut ff::AVPacket,
    source_width: u32,
    source_height: u32,
}

// as for H264Encoder: owned FFmpeg objects, used from one thread at a time
unsafe impl Send for ScreenEncoder {}

impl ScreenEncoder {
    /// for `source_width` x `source_height` BGRA frames, sent as `width` x `height` at `fps`
    pub fn new(
        source_width: u32,
        source_height: u32,
        width: u32,
        height: u32,
        fps: u32,
        bitrate_bps: u64,
    ) -> Result<Self, String> {
        let mut encoder = Self {
            device: ptr::null_mut(),
            sources: ptr::null_mut(),
            graph: ptr::null_mut(),
            input: ptr::null_mut(),
            output: ptr::null_mut(),
            context: ptr::null_mut(),
            packet: ptr::null_mut(),
            source_width,
            source_height,
        };

        // SAFETY: FFmpeg setup as documented; `Drop` frees whatever was made if a step fails
        unsafe {
            encoder.device = open_device()?;
            encoder.sources = surface_pool(
                encoder.device,
                ff::AVPixelFormat::AV_PIX_FMT_BGRA,
                source_width,
                source_height,
            )?;
            encoder.graph = ff::avfilter_graph_alloc();

            if encoder.graph.is_null() {
                return Err("could not allocate a filter graph".into());
            }

            // the source: VA-API frames from the BGRA pool
            encoder.input = ff::avfilter_graph_alloc_filter(
                encoder.graph,
                ff::avfilter_get_by_name(c"buffer".as_ptr()),
                c"in".as_ptr(),
            );

            if encoder.input.is_null() {
                return Err("could not create the filter input".into());
            }

            let parameters = ff::av_buffersrc_parameters_alloc();

            if parameters.is_null() {
                return Err("could not allocate the filter input parameters".into());
            }

            (*parameters).format = ff::AVPixelFormat::AV_PIX_FMT_VAAPI as c_int;
            (*parameters).width = source_width as c_int;
            (*parameters).height = source_height as c_int;
            (*parameters).time_base = ff::AVRational {
                num: 1,
                den: 1_000_000,
            };
            (*parameters).hw_frames_ctx = encoder.sources;

            let set = ff::av_buffersrc_parameters_set(encoder.input, parameters);

            ff::av_free(parameters.cast());
            check(set, "describing the filter input")?;
            check(
                ff::avfilter_init_str(encoder.input, ptr::null()),
                "setting up the filter input",
            )?;

            // VA-API video processing: convert to NV12 and scale to the send size
            let mut scale = ptr::null_mut();
            let options = CString::new(format!("w={width}:h={height}:format=nv12"))
                .expect("no NUL in numbers");

            check(
                ff::avfilter_graph_create_filter(
                    &mut scale,
                    ff::avfilter_get_by_name(c"scale_vaapi".as_ptr()),
                    c"scale".as_ptr(),
                    options.as_ptr(),
                    ptr::null_mut(),
                    encoder.graph,
                ),
                "creating scale_vaapi",
            )?;
            check(
                ff::avfilter_graph_create_filter(
                    &mut encoder.output,
                    ff::avfilter_get_by_name(c"buffersink".as_ptr()),
                    c"out".as_ptr(),
                    ptr::null(),
                    ptr::null_mut(),
                    encoder.graph,
                ),
                "creating the filter output",
            )?;
            check(
                ff::avfilter_link(encoder.input, 0, scale, 0),
                "linking the filters",
            )?;
            check(
                ff::avfilter_link(scale, 0, encoder.output, 0),
                "linking the filters",
            )?;
            check(
                ff::avfilter_graph_config(encoder.graph, ptr::null_mut()),
                "configuring the filters",
            )?;

            // the encoder takes the scaler's output frames
            let scaled = ff::av_buffersink_get_hw_frames_ctx(encoder.output);

            if scaled.is_null() {
                return Err("scale_vaapi gave no VA-API frames".into());
            }

            encoder.context = open_h264(scaled, width, height, fps, bitrate_bps)?;
            encoder.packet = ff::av_packet_alloc();

            if encoder.packet.is_null() {
                return Err("could not allocate a packet".into());
            }
        }

        Ok(encoder)
    }

    /// the size of the frames this encoder was set up for
    pub fn source_size(&self) -> (u32, u32) {
        (self.source_width, self.source_height)
    }

    /// uploads one BGRA frame (`stride` bytes per row, the source's size), converts,
    /// scales and encodes it
    pub fn encode(
        &mut self,
        timestamp_us: i64,
        keyframe: bool,
        bgra: &[u8],
        stride: usize,
    ) -> Result<Vec<Packet>, String> {
        let needed = stride * (self.source_height as usize - 1) + self.source_width as usize * 4;

        if bgra.len() < needed || stride < self.source_width as usize * 4 {
            return Err(format!(
                "a {}x{} frame needs {needed} bytes, got {} with stride {stride}",
                self.source_width,
                self.source_height,
                bgra.len()
            ));
        }

        // SAFETY: the CPU frame only borrows `bgra` (checked above to cover the image) for
        // the upload; FFmpeg objects are used as documented
        unsafe {
            let cpu = Frame::new()?;

            (*cpu.0).format = ff::AVPixelFormat::AV_PIX_FMT_BGRA as c_int;
            (*cpu.0).width = self.source_width as c_int;
            (*cpu.0).height = self.source_height as c_int;
            (*cpu.0).data[0] = bgra.as_ptr().cast_mut();
            (*cpu.0).linesize[0] = stride as c_int;

            let surface = Frame::new()?;

            check(
                ff::av_hwframe_get_buffer(self.sources, surface.0, 0),
                "getting a VA-API surface",
            )?;
            check(
                ff::av_hwframe_transfer_data(surface.0, cpu.0, 0),
                "uploading the frame",
            )?;
            // the CPU frame borrowed `bgra`; detach it before it is freed
            (*cpu.0).data[0] = ptr::null_mut();
            (*surface.0).pts = timestamp_us;
            check(
                ff::av_buffersrc_add_frame_flags(self.input, surface.0, 0),
                "scaling",
            )?;

            let scaled = Frame::new()?;
            let mut packets = Vec::new();

            loop {
                let got = ff::av_buffersink_get_frame(self.output, scaled.0);

                if got == ff::AVERROR(EAGAIN) || got == ff::AVERROR_EOF {
                    break;
                }

                check(got, "reading a scaled frame")?;

                let timestamp = (*scaled.0).pts;

                packets.extend(encode_surface(
                    self.context,
                    self.packet,
                    scaled.0,
                    timestamp,
                    keyframe,
                )?);
                ff::av_frame_unref(scaled.0);
            }

            Ok(packets)
        }
    }
}

impl Drop for ScreenEncoder {
    fn drop(&mut self) {
        // SAFETY: each free function accepts a null pointer, and each pointer is owned here;
        // the filter contexts belong to the graph
        unsafe {
            ff::av_packet_free(&mut self.packet);
            ff::avcodec_free_context(&mut self.context);
            ff::avfilter_graph_free(&mut self.graph);
            ff::av_buffer_unref(&mut self.sources);
            ff::av_buffer_unref(&mut self.device);
        }
    }
}

/// Software fallback for the same H264 stream. Reuses padded conversion buffers.
pub(crate) struct SoftwareScreenEncoder {
    context: *mut ff::AVCodecContext,
    packet: *mut ff::AVPacket,
    scaler: *mut ff::SwsContext,
    input: Frame,
    output: Frame,
    source_size: (u32, u32),
}

// As for ScreenEncoder, the capture thread exclusively owns the FFmpeg objects.
unsafe impl Send for SoftwareScreenEncoder {}

impl SoftwareScreenEncoder {
    pub fn new(
        source_size: (u32, u32),
        size: (u32, u32),
        fps: u32,
        bitrate: u64,
    ) -> Result<Self, String> {
        let mut encoder = Self {
            context: ptr::null_mut(),
            packet: ptr::null_mut(),
            scaler: ptr::null_mut(),
            input: Frame::new()?,
            output: Frame::new()?,
            source_size,
        };
        let bgra = ff::AVPixelFormat::AV_PIX_FMT_BGRA;
        let yuv = ff::AVPixelFormat::AV_PIX_FMT_YUV420P;
        // SAFETY: all pointers are owned by encoder. Drop handles partial initialization.
        unsafe {
            for (frame, (width, height), format) in [
                (encoder.input.0, source_size, bgra),
                (encoder.output.0, size, yuv),
            ] {
                (*frame).format = format as c_int;
                (*frame).width = width as c_int;
                (*frame).height = height as c_int;
                check(
                    ff::av_frame_get_buffer(frame, 32),
                    "allocating conversion buffers",
                )?;
            }
            encoder.scaler = ff::sws_getContext(
                source_size.0 as c_int,
                source_size.1 as c_int,
                bgra,
                size.0 as c_int,
                size.1 as c_int,
                yuv,
                BILINEAR,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            );
            encoder.packet = ff::av_packet_alloc();
            if encoder.scaler.is_null() || encoder.packet.is_null() {
                return Err("could not allocate software encoder resources".into());
            }
            encoder.context = open_h264(ptr::null_mut(), size.0, size.1, fps, bitrate)?;
        }
        Ok(encoder)
    }

    pub fn source_size(&self) -> (u32, u32) {
        self.source_size
    }

    pub fn encode(
        &mut self,
        timestamp_us: i64,
        keyframe: bool,
        bgra: &[u8],
        stride: usize,
    ) -> Result<Vec<Packet>, String> {
        let (width, height) = self.source_size;
        let row_bytes = width as usize * 4;
        if stride < row_bytes || bgra.len() < stride * (height as usize - 1) + row_bytes {
            return Err("invalid captured BGRA frame or stride".into());
        }
        // SAFETY: the allocated frames match the scaler. Each input row is in bounds
        // and gets copied into FFmpeg-owned storage with the padding swscale requires.
        unsafe {
            check(
                ff::av_frame_make_writable(self.output.0),
                "writing a software frame",
            )?;
            let input = &*self.input.0;
            let output = &*self.output.0;
            for row in 0..height as usize {
                ptr::copy_nonoverlapping(
                    bgra.as_ptr().add(row * stride),
                    input.data[0].add(row * input.linesize[0] as usize),
                    row_bytes,
                );
            }
            let input_data = input.data.map(|plane| plane.cast_const());
            let rows = check(
                ff::sws_scale(
                    self.scaler,
                    input_data.as_ptr(),
                    input.linesize.as_ptr(),
                    0,
                    height as c_int,
                    output.data.as_ptr(),
                    output.linesize.as_ptr(),
                ),
                "converting the captured frame",
            )?;
            if rows != output.height {
                return Err("software scaler returned a partial frame".into());
            }
            encode_surface(
                self.context,
                self.packet,
                self.output.0,
                timestamp_us,
                keyframe,
            )
        }
    }
}

impl Drop for SoftwareScreenEncoder {
    fn drop(&mut self) {
        // SAFETY: each resource belongs to this encoder and may be null.
        unsafe {
            ff::sws_freeContext(self.scaler);
            ff::av_packet_free(&mut self.packet);
            ff::avcodec_free_context(&mut self.context);
        }
    }
}

/// decides when to follow libwebrtc's bitrate target by opening a new encoder (FFmpeg's
/// VA-API encoder cannot change its bitrate mid-stream; a reopen costs about 4 ms and a
/// keyframe). Drops are followed quickly, since they mean congestion; rises slowly, so a
/// climbing estimate does not cost a keyframe every few frames
pub(crate) struct RateFollower {
    ceiling: u64,
    current: u64,
    last_change: Option<std::time::Instant>,
}

impl RateFollower {
    /// never below this, whatever the target: below it 1080p turns to mush and a lower
    /// frame rate or size is the better answer (not done yet)
    pub const FLOOR_BPS: u64 = 250_000;
    const DROP: f64 = 0.85;
    const RISE: f64 = 1.25;
    const DROP_INTERVAL: std::time::Duration = std::time::Duration::from_millis(500);
    const RISE_INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);

    /// starts at the ceiling, as the encoder opens
    pub fn new(ceiling_bps: u64) -> Self {
        Self {
            ceiling: ceiling_bps.max(Self::FLOOR_BPS),
            current: ceiling_bps.max(Self::FLOOR_BPS),
            last_change: None,
        }
    }

    pub fn current(&self) -> u64 {
        self.current
    }

    /// the bitrate to reopen the encoder at for this target, if it is worth a reopen now
    pub fn consider(&mut self, target_bps: u64, now: std::time::Instant) -> Option<u64> {
        let wanted = target_bps.clamp(Self::FLOOR_BPS, self.ceiling);
        let since = self.last_change.map(|at| now.duration_since(at));
        let ratio = wanted as f64 / self.current as f64;
        let change = if ratio < Self::DROP {
            since.is_none_or(|since| since >= Self::DROP_INTERVAL)
        } else if ratio > Self::RISE || (wanted == self.ceiling && self.current < self.ceiling) {
            // a rise to the ceiling counts even when small, or the encoder would stay just
            // under it
            since.is_none_or(|since| since >= Self::RISE_INTERVAL)
        } else {
            false
        };

        if !change {
            return None;
        }

        self.current = wanted;
        self.last_change = Some(now);

        Some(wanted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn software_screen_encoder_scales_padded_capture_and_emits_key_then_delta() {
        let stride = 257 * 4 + 12;
        let pixels = vec![128; stride * 145];
        let mut encoder = SoftwareScreenEncoder::new((257, 145), (192, 108), 30, 500_000).unwrap();

        let key = encoder.encode(0, true, &pixels, stride).unwrap();
        let delta = encoder.encode(33_333, false, &pixels, stride).unwrap();

        assert_eq!(key.len(), 1);
        assert!(key[0].key);
        assert!(key[0].data.starts_with(&[0, 0, 0, 1]));
        assert_eq!(delta.len(), 1);
        assert!(!delta[0].key);
        assert!(
            encoder
                .encode(66_666, false, &pixels[..10], stride)
                .is_err()
        );
    }

    #[test]
    fn follows_drops_quickly_and_rises_slowly() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut rate = RateFollower::new(8_000_000);

        // small moves are ignored
        assert_eq!(rate.consider(7_500_000, at(0)), None);
        // a drop is followed at once
        assert_eq!(rate.consider(4_000_000, at(100)), Some(4_000_000));
        // but not again within half a second
        assert_eq!(rate.consider(2_000_000, at(300)), None);
        assert_eq!(rate.consider(2_000_000, at(700)), Some(2_000_000));
        // a rise waits two seconds after the last change
        assert_eq!(rate.consider(6_000_000, at(1_000)), None);
        assert_eq!(rate.consider(6_000_000, at(2_800)), Some(6_000_000));
        // a small rise that reaches the ceiling still counts
        assert_eq!(rate.consider(7_000_000, at(3_000)), None);
        assert_eq!(rate.consider(8_000_000, at(4_900)), Some(8_000_000));
        // never above the ceiling or below the floor
        assert_eq!(rate.consider(20_000_000, at(5_000)), None);
        assert_eq!(
            rate.consider(10_000, at(6_000)),
            Some(RateFollower::FLOOR_BPS)
        );
        assert_eq!(rate.current(), RateFollower::FLOOR_BPS);
    }

    /// moving bars, a gradient and a little texture: ordinary, compressible content
    fn picture(frame: u32) -> impl FnOnce(&mut [u8], usize, &mut [u8], usize) {
        move |y, y_stride, uv, _| {
            for (row, line) in y.chunks_mut(y_stride).enumerate() {
                for (column, pixel) in line.iter_mut().enumerate() {
                    let bars = ((column as u32 + frame * 6) / 24 % 2) * 120;
                    let grain = (column as u32 ^ row as u32 ^ frame) & 15;

                    *pixel = (bars + row as u32 / 8 + grain).min(255) as u8;
                }
            }

            uv.fill(128);
        }
    }

    /// average bytes a frame over `frames`, and the first frame's size
    fn encode(
        encoder: &mut H264Encoder,
        frames: std::ops::Range<u32>,
        key_first: bool,
    ) -> (usize, usize) {
        let count = frames.len();
        let mut total = 0;
        let mut first = None;

        for frame in frames {
            let key = key_first && first.is_none();
            let bytes: usize = encoder
                .encode(i64::from(frame) * 16_667, key, picture(frame))
                .unwrap()
                .iter()
                .map(|packet| packet.data.len())
                .sum();

            first.get_or_insert(bytes);
            total += bytes;
        }

        (total / count, first.unwrap_or(0))
    }

    /// the `level_idc` in the first SPS of the stream (Annex B), as a level number (31 is
    /// 3.1)
    fn sps_level(packet: &[u8]) -> Option<u8> {
        packet.windows(4).enumerate().find_map(|(at, w)| {
            // a start code, then an SPS NAL unit (type 7): profile_idc, constraint flags,
            // level_idc follow the one byte header
            (w[..3] == [0, 0, 1] && w[3] & 0x1f == 7).then(|| packet.get(at + 6).copied())?
        })
    }

    /// the encoder picks the level from the size and frame rate: the stream's level matches
    /// its content, so streams up to 720p30 match the `42e01f` (level 3.1) that browsers and
    /// libwebrtc negotiate exactly, and larger ones carry the level they need
    #[test]
    #[ignore = "needs a VA-API GPU"]
    fn level_follows_size_and_rate() {
        for (width, height, fps, expected) in [
            (1280, 720, 30, 31),
            (1280, 720, 60, 32),
            (1920, 1080, 30, 40),
            (1920, 1080, 60, 42),
        ] {
            let mut encoder = H264Encoder::new(width, height, fps, 4_000_000).unwrap();
            let packets = encoder.encode(0, true, picture(0)).unwrap();
            let level = packets.iter().find_map(|packet| sps_level(&packet.data));

            println!("{width}x{height}@{fps}: level {level:?}");
            assert_eq!(level, Some(expected), "{width}x{height}@{fps}");
        }
    }

    /// captured frames of an odd size with padded rows, as the portal delivers them, are
    /// converted and scaled on the GPU and encoded at the send size
    #[test]
    #[ignore = "needs a VA-API GPU"]
    fn screen_frames_are_scaled_and_encoded() {
        let (source_width, source_height) = (2561u32, 1533u32);
        let stride = source_width as usize * 4 + 60;
        let mut encoder =
            ScreenEncoder::new(source_width, source_height, 1920, 1080, 60, 8_000_000).unwrap();
        let mut bgra = vec![0u8; stride * source_height as usize];
        let mut bytes = 0;
        let mut frames = 0;
        let started = Instant::now();

        for frame in 0..120u32 {
            for (row, line) in bgra.chunks_mut(stride).enumerate() {
                for (column, pixel) in line[..source_width as usize * 4]
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .enumerate()
                {
                    let bar = ((column as u32 + frame * 8) / 32 % 2) as u8 * 200;

                    *pixel = [bar, (row / 6) as u8, 255 - bar, 255];
                }
            }

            let packets = encoder
                .encode(i64::from(frame) * 16_667, frame == 0, &bgra, stride)
                .unwrap();

            frames += packets.len();
            bytes += packets.iter().map(|p| p.data.len()).sum::<usize>();

            if frame == 0 {
                let level = packets.iter().find_map(|packet| sps_level(&packet.data));

                assert_eq!(level, Some(42), "a 1080p60 stream");
            }
        }

        let elapsed = started.elapsed();

        println!(
            "{frames} frames out of 120, {} bytes a frame, {:.1} ms a frame including the \
             CPU drawing",
            bytes / frames.max(1),
            elapsed.as_secs_f64() * 1000.0 / 120.0
        );
        assert!(frames >= 118);
    }

    /// FFmpeg's VA-API encoder fixes its rate control when it opens (asking it for a new
    /// bitrate mid-stream changed nothing), so following libwebrtc's target means opening
    /// a new encoder: this measures what that costs
    #[test]
    #[ignore = "needs a VA-API GPU"]
    fn reopening_changes_bitrate() {
        let mut encoder = H264Encoder::new(1920, 1080, 60, 8_000_000).unwrap();

        encode(&mut encoder, 0..60, true);
        let (high, _) = encode(&mut encoder, 60..180, false);

        let started = Instant::now();
        let mut encoder = H264Encoder::new(1920, 1080, 60, 2_000_000).unwrap();
        let reopen = started.elapsed();
        let (low, keyframe) = encode(&mut encoder, 180..300, true);

        println!(
            "8 Mb/s: {high} bytes a frame (target 16667); reopened at 2 Mb/s in {:.1} ms: \
             {low} bytes a frame (target 4167), first keyframe {keyframe} bytes",
            reopen.as_secs_f64() * 1000.0
        );
        assert!((low as f64) < high as f64 * 0.5);
    }
}
