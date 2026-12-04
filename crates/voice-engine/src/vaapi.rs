//! H264 encoding with FFmpeg's VA-API encoder (`h264_vaapi`), for the `vaapi`
//! feature on Linux, and with NVENC for the `nvenc` feature on Windows (the VA-API parts are
//! Linux only). LiveKit's own VA-API H264 encoder crashes Mesa's radeonsi driver
//! (see the plan), so the engine encodes here and hands the access units to libwebrtc's
//! pass-through encoder.
//!
//! Two inputs: [`H264Encoder`] takes pictures written straight into an NV12 frame (the
//! generated test pattern); [`ScreenEncoder`] takes captured BGRA frames of any size,
//! uploads them to the GPU and converts and scales them there with VA-API video processing
//! (`scale_vaapi`), so the CPU never touches the pixels beyond the upload.
//! [`CpuScreenEncoder`] converts on the CPU for NVENC (NVIDIA's encoder, which takes
//! frames from system memory) and for the libx264 fallback.
//!
//! Settings for real-time sending: Constrained Baseline (what browsers and libwebrtc both
//! decode), no B-frames, one frame in flight, constant bitrate, the H264 level chosen by
//! the encoder from the size and frame rate (3.1 for 720p30, 4.2 for 1080p60), a rate
//! buffer of about two frames, keyframes only when asked for (or every ten seconds).
//! Output is Annex B, with the parameter sets in band before each keyframe.

#[cfg(target_os = "windows")]
use crate::ffmpeg_dll as ff;
#[cfg(target_os = "linux")]
use ffmpeg_sys_next as ff;
use std::{
    ffi::{CStr, CString, c_int},
    ptr,
};

/// `EAGAIN`, 11 on Linux and in the Windows C runtime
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

/// the GPU interface a [`ScreenEncoder`] runs on
#[derive(Clone, Copy, Debug)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) enum GpuApi<'a> {
    /// VA-API on this render node, with `scale_vaapi` and `h264_vaapi`
    Vaapi(&'a CStr),
    /// CUDA on the default NVIDIA GPU, with `scale_cuda` and `h264_nvenc`
    Cuda,
}

impl GpuApi<'_> {
    fn device_type(self) -> ff::AVHWDeviceType {
        match self {
            Self::Vaapi(_) => ff::AVHWDeviceType::AV_HWDEVICE_TYPE_VAAPI,
            Self::Cuda => ff::AVHWDeviceType::AV_HWDEVICE_TYPE_CUDA,
        }
    }

    /// the pixel format of this API's GPU frames
    fn frame_format(self) -> ff::AVPixelFormat {
        match self {
            Self::Vaapi(_) => ff::AVPixelFormat::AV_PIX_FMT_VAAPI,
            Self::Cuda => ff::AVPixelFormat::AV_PIX_FMT_CUDA,
        }
    }
}

/// opens the device for `api`
///
/// # Safety
/// the returned reference must be released with `av_buffer_unref`
unsafe fn open_device(api: GpuApi) -> Result<*mut ff::AVBufferRef, String> {
    let mut device = ptr::null_mut();
    let node = match api {
        GpuApi::Vaapi(node) => node.as_ptr(),
        GpuApi::Cuda => ptr::null(),
    };

    // SAFETY: av_hwdevice_ctx_create fills `device` on success
    unsafe {
        check(
            ff::av_hwdevice_ctx_create(&mut device, api.device_type(), node, ptr::null_mut(), 0),
            "opening the GPU device",
        )?;
    }

    Ok(device)
}

/// Makes an encoder with `make` on the first VA-API render node that can encode H264, in
/// the order [`crate::gpu::backends`] gives (the GPU showing the desktop first).
#[cfg(target_os = "linux")]
fn on_vaapi_device<T>(mut make: impl FnMut(&CStr) -> Result<T, String>) -> Result<T, String> {
    let mut first_error = None;

    for backend in crate::gpu::backends() {
        let crate::gpu::Backend::Vaapi(node) = &backend else {
            continue;
        };

        match make(node) {
            Ok(made) => {
                crate::gpu::worked(&backend);
                return Ok(made);
            }
            Err(error) => {
                tracing::debug!(device = %node.to_string_lossy(), %error, "VA-API cannot encode here");
                first_error.get_or_insert(error);
            }
        }
    }

    Err(first_error.unwrap_or_else(|| "no VA-API device".into()))
}

/// a pool of VA-API surfaces of `format` (as uploaded from the CPU)
///
/// # Safety
/// `device` must be a VA-API device reference; the result must be released with
/// `av_buffer_unref`
unsafe fn surface_pool(
    device: *mut ff::AVBufferRef,
    api: GpuApi,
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

        frames.format = api.frame_format();
        frames.sw_format = format;
        frames.width = width as c_int;
        frames.height = height as c_int;
        frames.initial_pool_size = 4;

        if let Err(error) = check(ff::av_hwframe_ctx_init(pool), "setting up GPU frames") {
            ff::av_buffer_unref(&mut pool);
            return Err(error);
        }

        Ok(pool)
    }
}

/// an H264 encoder in FFmpeg
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) enum Codec {
    /// `h264_vaapi`, taking VA-API surfaces
    Vaapi,
    /// `libx264`, on the CPU
    X264,
    /// `h264_nvenc`, NVIDIA's encoder, taking frames in system memory
    Nvenc,
}

impl Codec {
    fn name(self) -> &'static CStr {
        match self {
            Self::Vaapi => c"h264_vaapi",
            Self::X264 => c"libx264",
            Self::Nvenc => c"h264_nvenc",
        }
    }
}

/// Opens the H264 encoder `kind`, taking GPU frames from `frames` (VA-API surfaces for
/// `h264_vaapi`, CUDA frames for NVENC) or, when `frames` is null, YUV 4:2:0 frames in
/// system memory (libx264, NVENC).
///
/// # Safety
/// `frames` must be null or a valid frames context of the API `kind` takes. The result
/// must be freed with `avcodec_free_context`.
unsafe fn open_h264(
    frames: *mut ff::AVBufferRef,
    kind: Codec,
    width: u32,
    height: u32,
    fps: u32,
    bitrate_bps: u64,
) -> Result<*mut ff::AVCodecContext, String> {
    // SAFETY: plain FFmpeg setup on a context this function owns until it returns it
    unsafe {
        let name = kind.name();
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
            c.pix_fmt = match (kind, frames.is_null()) {
                (Codec::Vaapi, _) => ff::AVPixelFormat::AV_PIX_FMT_VAAPI,
                (Codec::Nvenc, false) => ff::AVPixelFormat::AV_PIX_FMT_CUDA,
                _ => ff::AVPixelFormat::AV_PIX_FMT_YUV420P,
            };
            c.bit_rate = bitrate;
            c.rc_max_rate = bitrate;
            // A 67 ms rate buffer, two frames at 30 fps, keeps frames near the per-frame
            // budget, so fast motion does not queue behind one large frame. With 500 ms, VA-API
            // front-loaded bits and kept a standing backlog: `motion_latency` measured a
            // 181 ms median link delay for 1080p30 at 4 Mb/s. With 67 ms it measured 34 ms.
            c.rc_buffer_size = rate_buffer(bitrate);
            c.gop_size = (fps * 10) as c_int;
            c.max_b_frames = 0;

            let options = match kind {
                Codec::X264 => &[
                    (c"profile", c"baseline"),
                    (c"preset", c"ultrafast"),
                    (c"tune", c"zerolatency"),
                    (c"x264-params", c"annexb=1:repeat-headers=1:scenecut=0"),
                ][..],
                Codec::Vaapi => &[
                    (c"profile", c"constrained_baseline"),
                    (c"rc_mode", c"CBR"),
                    (c"async_depth", c"1"),
                ][..],
                // ultra-low-latency tuning, no frames held back (`delay` defaults to the
                // whole surface queue), requested keyframes as IDR with the parameter
                // sets in band, no keyframes of its own at scene cuts. A quarter-size first
                // pass keeps frames near their budget: in `motion_latency` it took the
                // median link delay from 53 to 33 ms (VA-API: 34) for 0.8 ms more a frame
                Codec::Nvenc => &[
                    (c"profile", c"baseline"),
                    (c"preset", c"p4"),
                    (c"tune", c"ull"),
                    (c"rc", c"cbr"),
                    (c"multipass", c"qres"),
                    (c"zerolatency", c"1"),
                    (c"delay", c"0"),
                    (c"forced-idr", c"1"),
                    (c"no-scenecut", c"1"),
                ][..],
            };

            for &(key, value) in options {
                check(
                    ff::av_opt_set(c.priv_data, key.as_ptr(), value.as_ptr(), 0),
                    &format!("setting {}", key.to_string_lossy()),
                )?;
            }

            if !frames.is_null() {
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

/// sets the rate the encoder follows from its next frame (libx264 and NVENC reconfigure)
///
/// # Safety
/// `context` must be an open encoder used only by this thread
unsafe fn set_rate(context: *mut ff::AVCodecContext, bitrate_bps: u64) {
    let bitrate = bitrate_bps.min(i64::MAX as u64) as i64;
    // SAFETY: as documented above
    let c = unsafe { &mut *context };

    c.bit_rate = bitrate;
    c.rc_max_rate = bitrate;
    c.rc_buffer_size = rate_buffer(bitrate);
}

/// the rate buffer for `bitrate`: 67 ms, two frames at 30 fps (see `open_h264`)
fn rate_buffer(bitrate: i64) -> c_int {
    (bitrate / 15).min(c_int::MAX as i64) as c_int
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
#[cfg(target_os = "linux")]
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
#[cfg(target_os = "linux")]
unsafe impl Send for H264Encoder {}

#[cfg(target_os = "linux")]
impl H264Encoder {
    /// opens a VA-API device and the encoder for `width` x `height` at `fps`
    pub fn new(width: u32, height: u32, fps: u32, bitrate_bps: u64) -> Result<Self, String> {
        on_vaapi_device(|node| Self::on_device(node, width, height, fps, bitrate_bps))
    }

    fn on_device(
        node: &CStr,
        width: u32,
        height: u32,
        fps: u32,
        bitrate_bps: u64,
    ) -> Result<Self, String> {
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
            encoder.device = open_device(GpuApi::Vaapi(node))?;
            encoder.frames = surface_pool(
                encoder.device,
                GpuApi::Vaapi(node),
                ff::AVPixelFormat::AV_PIX_FMT_NV12,
                width,
                height,
            )?;
            encoder.context = open_h264(
                encoder.frames,
                Codec::Vaapi,
                width,
                height,
                fps,
                bitrate_bps,
            )?;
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

#[cfg(target_os = "linux")]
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

/// Encodes captured BGRA frames on the GPU. Each is uploaded at the source's size, scaled
/// to the send size and encoded: with VA-API, `scale_vaapi` also converts to NV12 for
/// `h264_vaapi`; with CUDA, `scale_cuda` keeps BGRA (it cannot convert RGB to YUV) and
/// NVENC converts as it encodes.
pub(crate) struct ScreenEncoder {
    codec: Codec,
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
    /// on `api`, for `source_width` x `source_height` BGRA frames, sent as `width` x
    /// `height` at `fps`
    pub fn new(
        api: GpuApi,
        (source_width, source_height): (u32, u32),
        (width, height): (u32, u32),
        fps: u32,
        bitrate_bps: u64,
    ) -> Result<Self, String> {
        #[cfg(target_os = "windows")]
        ff::load()?;

        let (codec, scaler, scale_options) = match api {
            GpuApi::Vaapi(_) => (
                Codec::Vaapi,
                c"scale_vaapi",
                format!("w={width}:h={height}:format=nv12"),
            ),
            GpuApi::Cuda => (Codec::Nvenc, c"scale_cuda", format!("w={width}:h={height}")),
        };
        let mut encoder = Self {
            codec,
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
            encoder.device = open_device(api)?;
            encoder.sources = surface_pool(
                encoder.device,
                api,
                ff::AVPixelFormat::AV_PIX_FMT_BGRA,
                source_width,
                source_height,
            )?;
            encoder.graph = ff::avfilter_graph_alloc();

            if encoder.graph.is_null() {
                return Err("could not allocate a filter graph".into());
            }

            // the source: GPU frames from the BGRA pool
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

            (*parameters).format = api.frame_format() as c_int;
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

            // the GPU scaler, to the send size
            let mut scale = ptr::null_mut();
            let options = CString::new(scale_options).expect("no NUL in numbers");
            let filter = ff::avfilter_get_by_name(scaler.as_ptr());

            if filter.is_null() {
                return Err(format!("FFmpeg has no {}", scaler.to_string_lossy()));
            }
            check(
                ff::avfilter_graph_create_filter(
                    &mut scale,
                    filter,
                    c"scale".as_ptr(),
                    options.as_ptr(),
                    ptr::null_mut(),
                    encoder.graph,
                ),
                "creating the GPU scaler",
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
                return Err("the GPU scaler gave no GPU frames".into());
            }

            encoder.context = open_h264(scaled, codec, width, height, fps, bitrate_bps)?;
            encoder.packet = ff::av_packet_alloc();

            if encoder.packet.is_null() {
                return Err("could not allocate a packet".into());
            }
        }

        Ok(encoder)
    }

    /// Changes the bitrate in place where the encoder can: NVENC (with the keyframe
    /// FFmpeg forces), not VA-API. False when it must be opened again.
    pub fn set_bitrate(&mut self, bitrate_bps: u64) -> bool {
        if self.codec != Codec::Nvenc {
            return false;
        }

        // SAFETY: the context is open and only used from this thread
        unsafe { set_rate(self.context, bitrate_bps) };
        true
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

/// Converts and scales captured BGRA frames on the CPU and encodes them with libx264 (the
/// software fallback) or NVENC, which takes frames from system memory. Reuses padded
/// conversion buffers.
pub(crate) struct CpuScreenEncoder {
    context: *mut ff::AVCodecContext,
    packet: *mut ff::AVPacket,
    scaler: *mut ff::SwsContext,
    input: Frame,
    output: Frame,
    source_size: (u32, u32),
}

// As for ScreenEncoder, the capture thread exclusively owns the FFmpeg objects.
unsafe impl Send for CpuScreenEncoder {}

impl CpuScreenEncoder {
    /// `codec` is [`Codec::X264`] or [`Codec::Nvenc`]
    pub fn new(
        codec: Codec,
        source_size: (u32, u32),
        size: (u32, u32),
        fps: u32,
        bitrate: u64,
    ) -> Result<Self, String> {
        #[cfg(target_os = "windows")]
        ff::load()?;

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
            encoder.context = open_h264(ptr::null_mut(), codec, size.0, size.1, fps, bitrate)?;
        }
        Ok(encoder)
    }

    pub fn source_size(&self) -> (u32, u32) {
        self.source_size
    }

    /// Changes the bitrate from the next frame without opening a new encoder: libx264 and
    /// NVENC both reconfigure when they see the context's rate change. libx264 carries on
    /// with no keyframe; FFmpeg's NVENC wrapper forces one on every rate change. VA-API
    /// cannot change at all, so [`ScreenEncoder`] is opened again instead.
    pub fn set_bitrate(&mut self, bitrate_bps: u64) {
        // SAFETY: the context is open and only used from this thread
        unsafe { set_rate(self.context, bitrate_bps) }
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

impl Drop for CpuScreenEncoder {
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

/// Skips captures while the encoded stream is ahead of its bitrate, as libwebrtc's own
/// encoders do. libwebrtc cannot drop pre-encoded frames, so without this a burst of
/// large frames (fast motion, a scene change) waits in the pacer and the network, and every
/// later frame waits behind it. A skipped capture costs one frame of smoothness and is
/// never a reference, so the stream stays decodable.
#[derive(Default)]
pub(crate) struct FrameBudget {
    /// bits sent beyond what the bitrate has drained, as of `at_us`
    debt_bits: f64,
    at_us: i64,
}

impl FrameBudget {
    /// encode while the backlog would drain within this long
    const MAX_BACKLOG_MS: f64 = 100.0;

    fn drain(&mut self, now_us: i64, bitrate_bps: u64) {
        let elapsed = (now_us - self.at_us).max(0) as f64 / 1_000_000.0;
        self.debt_bits = (self.debt_bits - elapsed * bitrate_bps as f64).max(0.0);
        self.at_us = now_us;
    }

    /// whether to encode the capture at `now_us`
    pub fn allow(&mut self, now_us: i64, bitrate_bps: u64) -> bool {
        self.drain(now_us, bitrate_bps);
        self.debt_bits <= bitrate_bps as f64 * Self::MAX_BACKLOG_MS / 1000.0
    }

    /// counts an encoded frame of `bytes`
    pub fn spent(&mut self, now_us: i64, bitrate_bps: u64, bytes: usize) {
        self.drain(now_us, bitrate_bps);
        self.debt_bits += bytes as f64 * 8.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_budget_skips_only_while_behind() {
        let mut budget = FrameBudget::default();
        // 3 Mb/s: 100 kbit a frame at 30 fps, a 300 kbit backlog allowed
        let rate = 3_000_000;

        assert!(budget.allow(0, rate));
        // a 1 Mbit keyframe: ten frames' worth
        budget.spent(0, rate, 125_000);
        assert!(!budget.allow(33_333, rate));
        assert!(!budget.allow(200_000, rate));
        // drained to 300 kbit after 233 ms
        assert!(budget.allow(240_000, rate));
        budget.spent(240_000, rate, 12_500);
        assert!(budget.allow(273_333, rate));
    }
    use std::time::{Duration, Instant};

    #[cfg(target_os = "linux")]
    #[test]
    fn software_screen_encoder_scales_padded_capture_and_emits_key_then_delta() {
        let stride = 257 * 4 + 12;
        let pixels = vec![128; stride * 145];
        let mut encoder =
            CpuScreenEncoder::new(Codec::X264, (257, 145), (192, 108), 30, 500_000).unwrap();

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

    #[cfg(target_os = "linux")]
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

    #[cfg(target_os = "linux")]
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

    #[cfg(target_os = "linux")]
    /// `profile_idc`, the constraint flags and `level_idc` of the first SPS (Annex B)
    fn sps_profile(packet: &[u8]) -> Option<(u8, u8, u8)> {
        packet.windows(4).enumerate().find_map(|(at, w)| {
            (w[..3] == [0, 0, 1] && w[3] & 0x1f == 7).then(|| {
                Some((
                    *packet.get(at + 4)?,
                    *packet.get(at + 5)?,
                    *packet.get(at + 6)?,
                ))
            })?
        })
    }

    #[cfg(target_os = "linux")]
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
    #[cfg(target_os = "linux")]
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
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "needs a VA-API GPU; also runs NVENC where there is one"]
    fn screen_frames_are_scaled_and_encoded() {
        let (source_width, source_height) = (2561u32, 1533u32);
        let stride = source_width as usize * 4 + 60;
        let node = test_node();

        for api in [GpuApi::Vaapi(&node), GpuApi::Cuda] {
            let mut encoder = match ScreenEncoder::new(
                api,
                (source_width, source_height),
                (1920, 1080),
                60,
                8_000_000,
            ) {
                Ok(encoder) => encoder,
                Err(error) if matches!(api, GpuApi::Cuda) => {
                    println!("no CUDA encoder here: {error}");
                    continue;
                }
                Err(error) => panic!("{error}"),
            };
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
                    let sps = packets.iter().find_map(|packet| sps_profile(&packet.data));

                    // Constrained Baseline (profile 66 with constraint_set1), level 4.2
                    println!("{api:?}: profile, constraints, level {sps:?}");
                    let (profile, constraints, level) = sps.expect("an SPS");
                    assert_eq!(profile, 66, "baseline");
                    assert_ne!(constraints & 0x40, 0, "constrained");
                    assert_eq!(level, 42, "a 1080p60 stream");
                }
            }

            let elapsed = started.elapsed();

            println!(
                "{api:?}: {frames} frames out of 120, {} bytes a frame, {:.1} ms a frame \
                 including the CPU drawing",
                bytes / frames.max(1),
                elapsed.as_secs_f64() * 1000.0 / 120.0
            );
            assert!(frames >= 118);
        }
    }

    /// FFmpeg's VA-API encoder fixes its rate control when it opens (asking it for a new
    /// bitrate mid-stream changed nothing), so following libwebrtc's target means opening
    /// a new encoder: this measures what that costs
    #[cfg(target_os = "linux")]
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

    #[cfg(target_os = "linux")]
    /// the first VA-API render node this machine offers
    fn test_node() -> CString {
        crate::gpu::backends()
            .into_iter()
            .find_map(|backend| match backend {
                crate::gpu::Backend::Vaapi(node) => Some(node),
                crate::gpu::Backend::Nvenc => None,
            })
            .expect("a VA-API render node")
    }

    /// NVENC from padded captures, scaled on the GPU with CUDA and on the CPU: a keyframe
    /// with its parameter sets in band, then a delta frame
    #[test]
    #[ignore = "needs an NVIDIA GPU"]
    fn nvenc_scales_padded_capture_and_emits_key_then_delta() {
        let stride = 1366 * 4 + 64;
        let pixels: Vec<u8> = (0..stride * 768).map(|index| (index % 251) as u8).collect();
        let source = (1366, 768);
        let size = (1280, 720);
        type Encode = Box<dyn FnMut(i64, bool) -> Vec<Packet>>;
        let mut encoders: Vec<(&str, Encode)> = Vec::new();
        let mut gpu = ScreenEncoder::new(GpuApi::Cuda, source, size, 30, 2_000_000).unwrap();
        let mut cpu = CpuScreenEncoder::new(Codec::Nvenc, source, size, 30, 2_000_000).unwrap();
        let pixels_gpu = pixels.clone();

        encoders.push((
            "CUDA scaling",
            Box::new(move |t, key| gpu.encode(t, key, &pixels_gpu, stride).unwrap()),
        ));
        encoders.push((
            "CPU scaling",
            Box::new(move |t, key| cpu.encode(t, key, &pixels, stride).unwrap()),
        ));

        for (label, mut encode) in encoders {
            let key = encode(0, true);
            let delta = encode(33_333, false);

            assert_eq!(key.len(), 1, "{label}");
            assert!(key[0].key, "{label}");
            // Annex B, starting with the sequence parameter set
            assert!(key[0].data.starts_with(&[0, 0, 0, 1]), "{label}");
            assert_eq!(key[0].data[4] & 0x1f, 7, "{label}");
            assert_eq!(delta.len(), 1, "{label}");
            assert!(!delta[0].key, "{label}");
        }
    }

    /// libx264 and NVENC follow a new bitrate on the next frames without a new encoder;
    /// libx264 without a keyframe, NVENC with the one FFmpeg forces
    #[test]
    #[ignore = "the NVENC half needs an NVIDIA GPU"]
    fn cpu_encoders_change_bitrate_in_place() {
        let (width, height) = (1280u32, 720u32);
        let stride = width as usize * 4;
        let frames: Vec<Vec<u8>> = (0..120)
            .map(|frame| {
                let mut bgra = vec![0u8; stride * height as usize];
                motion(width, height, stride, frame, &mut bgra);
                bgra
            })
            .collect();

        for codec in [Codec::X264, Codec::Nvenc] {
            let Ok(mut encoder) =
                CpuScreenEncoder::new(codec, (width, height), (width, height), 30, 4_000_000)
            else {
                println!("{}: unavailable here", codec.name().to_string_lossy());
                continue;
            };
            // average bytes a frame and keyframes over `range`
            let run = |encoder: &mut CpuScreenEncoder, range: std::ops::Range<usize>| {
                let mut bytes = 0;
                let mut keys = 0;
                for index in range.clone() {
                    let packets = encoder
                        .encode(index as i64 * 33_333, index == 0, &frames[index], stride)
                        .unwrap();
                    bytes += packets.iter().map(|p| p.data.len()).sum::<usize>();
                    keys += packets.iter().filter(|p| p.key).count();
                }
                (bytes / range.len(), keys)
            };

            run(&mut encoder, 0..30);
            let (high, _) = run(&mut encoder, 30..60);
            encoder.set_bitrate(1_000_000);
            let (_, keys) = run(&mut encoder, 60..90);
            let (low, _) = run(&mut encoder, 90..120);

            println!(
                "{}: {high} B a frame at 4 Mb/s, {low} at 1 Mb/s, {keys} keyframes after the \
                 change",
                codec.name().to_string_lossy()
            );
            let expected = if codec == Codec::Nvenc { 1 } else { 0 };
            assert_eq!(keys, expected, "keyframes for a new rate");
            assert!((low as f64) < high as f64 * 0.5, "the rate followed");
        }
    }

    /// a BGRA desktop with a lot of motion: textured content panning fast in two
    /// directions, a block sweeping across it and a full scene change every two seconds,
    /// roughly a game or a video played full screen
    fn motion(width: u32, height: u32, stride: usize, frame: u32, bgra: &mut [u8]) {
        let scene = frame / 60;
        let (dx, dy) = (frame * 23, frame * 11);
        let block = (frame * 37) % width;

        for (row, line) in bgra.chunks_mut(stride).take(height as usize).enumerate() {
            let y = row as u32 + dy;

            for (column, pixel) in line[..width as usize * 4]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .enumerate()
            {
                let x = column as u32 + dx;
                // smooth shapes, edges and fine grain, like real pictures
                let mut h = (x / 3).wrapping_mul(0x9e37_79b1) ^ (y / 3).wrapping_mul(0x85eb_ca77);
                h ^= scene.wrapping_mul(0xc2b2_ae3d);
                h ^= h >> 15;
                let grain = (h & 31) as u8;
                let wave = ((x / 40 + y / 25 + scene * 3) % 8) as u8 * 26;
                let inside = (column as u32).wrapping_sub(block) < 300 && row % 400 < 260;

                *pixel = if inside {
                    [30, 220, 240, 255]
                } else {
                    [
                        wave.wrapping_add(grain),
                        wave / 2 + grain,
                        200 - wave / 2,
                        255,
                    ]
                };
            }
        }
    }

    /// what high motion does to the delay a link at the target bitrate adds: each frame
    /// waits for the bytes ahead of it to drain. Prints the frame sizes and that delay
    /// for the hardware and software encoders, with and without [`FrameBudget`].
    /// `cargo test --release -p voice-engine --features vaapi -- --ignored --nocapture
    /// motion_latency`
    #[test]
    #[ignore = "a measurement; the hardware half needs a VA-API GPU (Linux) or NVIDIA"]
    fn motion_latency() {
        const FPS: u32 = 30;
        const BITRATE: u64 = 4_000_000;
        let (source_width, source_height) = (2560u32, 1440u32);
        let stride = source_width as usize * 4;
        let frames: Vec<Vec<u8>> = (0..240)
            .map(|frame| {
                let mut bgra = vec![0u8; stride * source_height as usize];
                motion(source_width, source_height, stride, frame, &mut bgra);
                bgra
            })
            .collect();
        let budget = BITRATE as f64 / 8.0 / f64::from(FPS);
        type Encode = Box<dyn FnMut(i64, bool, &[u8]) -> Vec<Packet>>;

        // what the capture path can pick: each GPU path, NVENC fed from the CPU (FFmpeg
        // without CUDA filters) and the software fallback
        let variants = [
            #[cfg(target_os = "linux")]
            ("h264_vaapi", Some(Codec::Vaapi), None),
            ("h264_nvenc, CUDA scaling", Some(Codec::Nvenc), None),
            ("h264_nvenc, CPU scaling", None, Some(Codec::Nvenc)),
            #[cfg(target_os = "linux")]
            ("libx264", None, Some(Codec::X264)),
        ];

        for (label, gpu, cpu) in variants {
            for dropping in [false, true] {
                let source = (source_width, source_height);
                let made: Result<Encode, String> = if let Some(codec) = gpu {
                    #[cfg(target_os = "linux")]
                    let node = test_node();
                    let api = match codec {
                        #[cfg(target_os = "linux")]
                        Codec::Vaapi => GpuApi::Vaapi(&node),
                        _ => GpuApi::Cuda,
                    };
                    ScreenEncoder::new(api, source, (1920, 1080), FPS, BITRATE).map(
                        |mut encoder| -> Encode {
                            Box::new(move |t, key, bgra| {
                                encoder.encode(t, key, bgra, stride).unwrap()
                            })
                        },
                    )
                } else {
                    let codec = cpu.expect("one of the two");
                    CpuScreenEncoder::new(codec, source, (1920, 1080), FPS, BITRATE).map(
                        |mut encoder| -> Encode {
                            Box::new(move |t, key, bgra| {
                                encoder.encode(t, key, bgra, stride).unwrap()
                            })
                        },
                    )
                };
                let mut encode = match made {
                    Ok(encode) => encode,
                    Err(error) => {
                        println!("{label}: unavailable here: {error}");
                        break;
                    }
                };
                let mut gate = FrameBudget::default();
                let mut sizes = Vec::new();
                let mut delays = Vec::new();
                let mut queued_bits = 0f64;
                let mut skipped = 0;
                let mut encode_time = Duration::ZERO;

                for (index, bgra) in frames.iter().enumerate() {
                    let at = index as i64 * 1_000_000 / i64::from(FPS);

                    // the link drains a frame period's worth between captures
                    queued_bits = (queued_bits - BITRATE as f64 / f64::from(FPS)).max(0.0);

                    if dropping
                        && index != 0
                        && index != frames.len() / 2
                        && !gate.allow(at, BITRATE)
                    {
                        skipped += 1;
                        continue;
                    }

                    let started = Instant::now();
                    // a keyframe at the start and one asked for halfway, as a viewer would
                    let key = index == 0 || index == frames.len() / 2;
                    let bytes: usize = encode(at, key, bgra)
                        .iter()
                        .map(|packet| packet.data.len())
                        .sum();
                    encode_time += started.elapsed();
                    gate.spent(at, BITRATE, bytes);

                    // the first second settles the rate control; measure after it
                    queued_bits += bytes as f64 * 8.0;
                    if index >= FPS as usize {
                        sizes.push(bytes);
                        delays.push(queued_bits / BITRATE as f64 * 1000.0);
                    }
                }

                sizes.sort_unstable();
                delays.sort_by(f64::total_cmp);
                let percentile = |p: f64| delays[((delays.len() - 1) as f64 * p) as usize];
                let encoded = sizes.len().max(1);

                println!(
                    "{} {}: {} frames encoded, {skipped} skipped, budget {budget:.0} B, \
                     average {} B, largest {} B ({:.1}x budget), link delay median {:.0} ms, \
                     p95 {:.0} ms, max {:.0} ms, encode {:.1} ms a frame",
                    label,
                    if dropping {
                        "with budget"
                    } else {
                        "every frame"
                    },
                    sizes.len(),
                    sizes.iter().sum::<usize>() / encoded,
                    sizes.last().unwrap_or(&0),
                    *sizes.last().unwrap_or(&0) as f64 / budget,
                    percentile(0.5),
                    percentile(0.95),
                    percentile(1.0),
                    encode_time.as_secs_f64() * 1000.0 / encoded as f64,
                );
            }
        }
    }
}
