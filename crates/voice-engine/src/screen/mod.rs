//! Screen sharing platform-specific implementations.
//!
//! This module contains the platform-specific screen capture and encoding logic for each OS.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) use linux::capture_and_encode;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(all(target_os = "windows", feature = "nvenc"))]
pub(crate) use windows::nvenc_available;
#[cfg(target_os = "windows")]
pub(crate) use windows::{Encode, capture, sources};

use std::sync::{Arc, Mutex, atomic::AtomicBool};

pub(crate) struct CaptureStatus<'a> {
    pub stop: &'a AtomicBool,
    pub live: &'a Arc<AtomicBool>,
    pub report: &'a Mutex<Option<String>>,
}
