//! Hardware H264 encoding with FFmpeg's VA-API encoder (`h264_vaapi`), for the `vaapi`
//! feature on Linux. LiveKit's own VA-API H264 encoder crashes Mesa's radeonsi driver
//! (see the plan), so the engine encodes here and hands the access units to libwebrtc's
//! pass-through encoder.
//!
//! Settings for real-time sending: Constrained Baseline (what browsers and libwebrtc both
//! decode), no B-frames, one frame in flight, constant bitrate, level 4.2 (enough for
//! 1080p60), keyframes only when asked for (or every ten seconds). Output is Annex B, with
//! the parameter sets in band before each keyframe.

use ffmpeg_sys_next as ff;
use std::{
    ffi::{CStr, c_int},
    ptr,
};

/// `EAGAIN` on Linux
const EAGAIN: c_int = 11;

/// one encoded access unit
pub(crate) struct Packet {
    pub data: Vec<u8>,
    pub key: bool,
}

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
            check(
                ff::av_hwdevice_ctx_create(
                    &mut encoder.device,
                    ff::AVHWDeviceType::AV_HWDEVICE_TYPE_VAAPI,
                    ptr::null(),
                    ptr::null_mut(),
                    0,
                ),
                "opening the VA-API device",
            )?;

            let codec = ff::avcodec_find_encoder_by_name(c"h264_vaapi".as_ptr());

            if codec.is_null() {
                return Err("FFmpeg has no h264_vaapi encoder".into());
            }

            encoder.context = ff::avcodec_alloc_context3(codec);

            if encoder.context.is_null() {
                return Err("could not allocate the encoder".into());
            }

            let context = &mut *encoder.context;
            let bitrate = bitrate_bps.min(i64::MAX as u64) as i64;

            context.width = width as c_int;
            context.height = height as c_int;
            // timestamps are capture times in microseconds
            context.time_base = ff::AVRational {
                num: 1,
                den: 1_000_000,
            };
            context.framerate = ff::AVRational {
                num: fps as c_int,
                den: 1,
            };
            context.pix_fmt = ff::AVPixelFormat::AV_PIX_FMT_VAAPI;
            context.bit_rate = bitrate;
            context.rc_max_rate = bitrate;
            // about half a second of buffer: steady enough for CBR, short enough for calls
            context.rc_buffer_size = (bitrate / 2).min(c_int::MAX as i64) as c_int;
            context.gop_size = (fps * 10) as c_int;
            context.max_b_frames = 0;

            for (key, value) in [
                (c"profile", c"constrained_baseline"),
                (c"rc_mode", c"CBR"),
                (c"async_depth", c"1"),
                (c"level", c"4.2"),
            ] {
                check(
                    ff::av_opt_set(context.priv_data, key.as_ptr(), value.as_ptr(), 0),
                    &format!("setting {}", key.to_string_lossy()),
                )?;
            }

            encoder.frames = ff::av_hwframe_ctx_alloc(encoder.device);

            if encoder.frames.is_null() {
                return Err("could not allocate VA-API frames".into());
            }

            let frames = &mut *((*encoder.frames).data as *mut ff::AVHWFramesContext);

            frames.format = ff::AVPixelFormat::AV_PIX_FMT_VAAPI;
            frames.sw_format = ff::AVPixelFormat::AV_PIX_FMT_NV12;
            frames.width = width as c_int;
            frames.height = height as c_int;
            frames.initial_pool_size = 4;
            check(
                ff::av_hwframe_ctx_init(encoder.frames),
                "setting up VA-API frames",
            )?;
            context.hw_frames_ctx = ff::av_buffer_ref(encoder.frames);
            check(
                ff::avcodec_open2(encoder.context, codec, ptr::null_mut()),
                "opening h264_vaapi",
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

            let mut picture = ff::av_frame_alloc();

            if picture.is_null() {
                return Err("could not allocate a frame".into());
            }

            let uploaded = check(
                ff::av_hwframe_get_buffer(self.frames, picture, 0),
                "getting a VA-API surface",
            )
            .and_then(|_| {
                check(
                    ff::av_hwframe_transfer_data(picture, self.staging, 0),
                    "uploading the picture",
                )
            });

            if let Err(error) = uploaded {
                ff::av_frame_free(&mut picture);
                return Err(error);
            }

            (*picture).pts = timestamp_us;

            if keyframe {
                (*picture).pict_type = ff::AVPictureType::AV_PICTURE_TYPE_I;
                (*picture).flags |= ff::AV_FRAME_FLAG_KEY;
            }

            let sent = ff::avcodec_send_frame(self.context, picture);

            ff::av_frame_free(&mut picture);
            check(sent, "encoding")?;

            let mut packets = Vec::new();

            loop {
                let received = ff::avcodec_receive_packet(self.context, self.packet);

                if received == ff::AVERROR(EAGAIN) || received == ff::AVERROR_EOF {
                    break;
                }

                check(received, "reading an encoded frame")?;

                let packet = &*self.packet;

                packets.push(Packet {
                    data: std::slice::from_raw_parts(packet.data, packet.size as usize).to_vec(),
                    key: packet.flags & ff::AV_PKT_FLAG_KEY != 0,
                });
                ff::av_packet_unref(self.packet);
            }

            Ok(packets)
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
