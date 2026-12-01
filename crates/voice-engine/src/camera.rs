//! Webcam capture on Linux through Video4Linux, for sending a `video` producer.
//! libwebrtc 0.4.2 has no camera capturer, so frames are read here and pushed into a
//! `NativeVideoSource` as I420. Motion JPEG is preferred, since USB cameras only reach
//! 720p30 that way (YUYV over USB 2 manages 10 fps at 1280x720 on the test camera);
//! YUYV is the fallback for cameras without it. Windows and macOS need their own module.

use crate::VideoDevice;
use libwebrtc::{
    video_frame::{I420Buffer, VideoFrame, VideoRotation},
    video_source::native::NativeVideoSource,
};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use v4l::{
    Device, Format, FourCC,
    buffer::Type,
    capability::Flags,
    io::{mmap::Stream, traits::CaptureStream},
    video::{Capture, capture::Parameters},
};
use zune_jpeg::{
    JpegDecoder,
    zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions},
};

const MJPG: FourCC = FourCC { repr: *b"MJPG" };
const YUYV: FourCC = FourCC { repr: *b"YUYV" };

/// the cameras that capture video in a format this module reads, by device node (such
/// as `/dev/video0`). A UVC camera has several nodes; the metadata ones have no capture
/// formats and are left out
pub fn devices() -> Vec<VideoDevice> {
    let mut found: Vec<VideoDevice> = v4l::context::enum_devices()
        .into_iter()
        .filter_map(|node| {
            let path = node.path().to_string_lossy().into_owned();
            let device = Device::with_path(&path).ok()?;
            let caps = device.query_caps().ok()?;

            if !caps.capabilities.contains(Flags::VIDEO_CAPTURE) {
                return None;
            }

            let readable = device
                .enum_formats()
                .ok()?
                .iter()
                .any(|format| format.fourcc == MJPG || format.fourcc == YUYV);

            readable.then(|| VideoDevice {
                name: node.name().unwrap_or_else(|| caps.card.clone()),
                id: path,
            })
        })
        .collect();

    found.sort_by(|a, b| a.id.cmp(&b.id));
    found
}

/// the first camera, as the browser picks when none is chosen
fn default_device() -> Option<String> {
    devices().into_iter().next().map(|device| device.id)
}

/// opens the camera and asks for `width`x`height` at `fps`, MJPEG first; the driver picks
/// its nearest size, which is what gets sent
fn open(path: &str, width: u32, height: u32, fps: u32) -> Result<(Device, Format), String> {
    let device = Device::with_path(path).map_err(|error| format!("{path}: {error}"))?;
    let formats: Vec<FourCC> = device
        .enum_formats()
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(|format| format.fourcc)
        .collect();
    let fourcc = [MJPG, YUYV]
        .into_iter()
        .find(|fourcc| formats.contains(fourcc))
        .ok_or("the camera offers neither MJPEG nor YUYV")?;
    let format = device
        .set_format(&Format::new(width, height, fourcc))
        .map_err(|error| error.to_string())?;

    // some drivers ignore the rate; the stream then runs at whatever the camera gives
    let _ = device.set_params(&Parameters::with_fps(fps));

    Ok((device, format))
}

/// captures from `device` (the first camera for `None`) until `stop` is set, pushing each
/// frame into `source`; blocking, so run it on its own thread
pub fn capture(
    device: Option<&str>,
    width: u32,
    height: u32,
    fps: u32,
    source: NativeVideoSource,
    stop: &AtomicBool,
) -> Result<(), String> {
    let path = match device {
        Some(path) => path.to_owned(),
        None => default_device().ok_or("no camera found")?,
    };
    let (device, format) = open(&path, width, height, fps)?;
    let mut stream = Stream::with_buffers(&device, Type::VideoCapture, 4)
        .map_err(|error| format!("could not start the camera: {error}"))?;

    // a timeout so a stalled camera still notices `stop`
    stream.set_timeout(Duration::from_millis(500));

    let (frame_width, frame_height) = (format.width, format.height);
    let started = Instant::now();
    let mut decoder_failures = 0u32;

    while !stop.load(Ordering::Relaxed) {
        let (data, meta) = match stream.next() {
            Ok(next) => next,
            Err(error) if error.kind() == std::io::ErrorKind::TimedOut => continue,
            Err(error) => return Err(format!("the camera stopped: {error}")),
        };
        let data = &data[..(meta.bytesused as usize).min(data.len())];
        let buffer = if format.fourcc == MJPG {
            match mjpeg_to_i420(data) {
                Ok(buffer) => buffer,
                // a damaged frame now and then is normal over USB; a camera that never
                // gives a good one is not
                Err(error) => {
                    decoder_failures += 1;

                    if decoder_failures > 30 {
                        return Err(format!("the camera's frames cannot be decoded: {error}"));
                    }

                    continue;
                }
            }
        } else {
            yuyv_to_i420(data, frame_width, frame_height, format.stride as usize)?
        };

        decoder_failures = 0;
        source.capture_frame(&VideoFrame {
            rotation: VideoRotation::VideoRotation0,
            timestamp_us: started.elapsed().as_micros() as i64,
            frame_metadata: None,
            buffer,
        });
    }

    Ok(())
}

/// a Motion JPEG frame decoded straight to Y'CbCr (no RGB round trip), then 4:2:0
fn mjpeg_to_i420(jpeg: &[u8]) -> Result<I420Buffer, String> {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::YCbCr);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(jpeg), options);
    let pixels = decoder.decode().map_err(|error| error.to_string())?;
    let (width, height) = decoder.dimensions().ok_or("the JPEG has no size")?;
    let (width, height) = (width as u32, height as u32);

    Ok(ycbcr_to_i420(&pixels, width, height))
}

/// interleaved full resolution Y'CbCr (3 bytes a pixel) to I420, averaging each 2x2
/// block's chroma
fn ycbcr_to_i420(pixels: &[u8], width: u32, height: u32) -> I420Buffer {
    let mut buffer = I420Buffer::new(width, height);
    let (stride_y, stride_u, stride_v) = buffer.strides();
    let (y_plane, u_plane, v_plane) = buffer.data_mut();
    let (w, h) = (width as usize, height as usize);

    for row in 0..h {
        let line = &pixels[row * w * 3..(row + 1) * w * 3];
        let out = &mut y_plane[row * stride_y as usize..][..w];

        for (x, pixel) in line.as_chunks::<3>().0.iter().enumerate() {
            out[x] = pixel[0];
        }
    }

    for row in 0..h.div_ceil(2) {
        let top = row * 2;
        let bottom = (top + 1).min(h - 1);

        for column in 0..w.div_ceil(2) {
            let left = column * 2;
            let right = (left + 1).min(w - 1);
            let at =
                |r: usize, c: usize, channel: usize| u32::from(pixels[(r * w + c) * 3 + channel]);
            let average = |channel| {
                ((at(top, left, channel)
                    + at(top, right, channel)
                    + at(bottom, left, channel)
                    + at(bottom, right, channel)
                    + 2)
                    / 4) as u8
            };

            u_plane[row * stride_u as usize + column] = average(1);
            v_plane[row * stride_v as usize + column] = average(2);
        }
    }

    buffer
}

/// packed YUYV (4:2:2, Y0 U Y1 V) to I420, averaging chroma over each pair of rows
fn yuyv_to_i420(data: &[u8], width: u32, height: u32, stride: usize) -> Result<I420Buffer, String> {
    let (w, h) = (width as usize, height as usize);
    let stride = if stride == 0 { w * 2 } else { stride };

    if w % 2 != 0 || data.len() < stride * (h - 1) + w * 2 {
        return Err("a YUYV frame is shorter than its size".into());
    }

    let mut buffer = I420Buffer::new(width, height);
    let (stride_y, stride_u, stride_v) = buffer.strides();
    let (y_plane, u_plane, v_plane) = buffer.data_mut();

    for row in 0..h {
        let line = &data[row * stride..][..w * 2];
        let out = &mut y_plane[row * stride_y as usize..][..w];

        for (x, pair) in line.as_chunks::<4>().0.iter().enumerate() {
            out[x * 2] = pair[0];
            out[x * 2 + 1] = pair[2];
        }
    }

    for row in 0..h.div_ceil(2) {
        let top = &data[row * 2 * stride..][..w * 2];
        let bottom = &data[(row * 2 + 1).min(h - 1) * stride..][..w * 2];

        for column in 0..w / 2 {
            let (a, b) = (&top[column * 4..][..4], &bottom[column * 4..][..4]);

            u_plane[row * stride_u as usize + column] =
                (u32::from(a[1]) + u32::from(b[1])).div_ceil(2) as u8;
            v_plane[row * stride_v as usize + column] =
                (u32::from(a[3]) + u32::from(b[3])).div_ceil(2) as u8;
        }
    }

    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yuyv_becomes_i420() {
        // 4x2: row 0 has U 100 V 200, row 1 U 110 V 210; luma counts up
        let data = [
            10, 100, 11, 200, 12, 100, 13, 200, //
            20, 110, 21, 210, 22, 110, 23, 210,
        ];
        let buffer = yuyv_to_i420(&data, 4, 2, 8).unwrap();
        let (y, u, v) = buffer.data();
        let (stride_y, _, _) = buffer.strides();

        assert_eq!(&y[..4], &[10, 11, 12, 13]);
        assert_eq!(&y[stride_y as usize..][..4], &[20, 21, 22, 23]);
        assert_eq!(&u[..2], &[105, 105]);
        assert_eq!(&v[..2], &[205, 205]);
    }

    #[test]
    fn a_short_yuyv_frame_is_refused() {
        assert!(yuyv_to_i420(&[0; 10], 4, 2, 8).is_err());
    }

    #[test]
    fn ycbcr_becomes_i420_with_averaged_chroma() {
        // 2x2, chroma 100/120/140/160 averages to 130
        let pixels = [
            1, 100, 200, 2, 120, 200, //
            3, 140, 200, 4, 160, 200,
        ];
        let buffer = ycbcr_to_i420(&pixels, 2, 2);
        let (y, u, v) = buffer.data();
        let (stride_y, _, _) = buffer.strides();

        assert_eq!(&y[..2], &[1, 2]);
        assert_eq!(&y[stride_y as usize..][..2], &[3, 4]);
        assert_eq!(u[0], 130);
        assert_eq!(v[0], 200);
    }
}
