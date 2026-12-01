//! Screen sharing for desktop platforms.
//!
//! ## Linux (Wayland and X11)
//! WebRTC's desktop capturer (xdg-desktop-portal and PipeWire, the one way that works on
//! Wayland) feeds a hardware or software H264 encoder via the [vaapi] module.
//! The access units go to libwebrtc's pass-through encoder.
//!
//! ## Windows
//! Desktop capturer (Windows Graphics Capture API) feeds a hardware or software H264 encoder.
//! Uses libwebrtc's desktop capturer with Windows Graphics Capture for screen/window capture.
//!
//! The platform-specific implementations are in the [linux] and [windows] submodules.

mod linux;
mod windows;

pub use linux::capture_and_encode_impl;
pub use windows::capture_and_encode_impl;
