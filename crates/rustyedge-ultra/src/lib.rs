//! Streaming speech enhancement for 48 kHz mono audio.
//!
//! This is a from-scratch engine for the two 48 kHz [GigaEdge Enhance] models. It needs
//! no inference runtime and does not allocate while processing.
//!
//! [`Denoiser`] works in hops of [`HOP`] samples; [`Stream`] wraps it for callers with
//! another block size, such as WebRTC's 480 samples.
//!
//! [GigaEdge Enhance]: https://github.com/salute-developers/giga-edge-enhance

mod layers;
mod math;
mod network;
mod stage1;
mod stage2;
mod stream;
mod weights;

pub use network::Network;
pub use realfft::num_complex::Complex;
pub use stream::{Denoiser, Stream};
pub use weights::LoadError;

/// Sample rate the models work at.
pub const SAMPLE_RATE: u32 = 48_000;
/// Samples per hop, 16 ms.
pub const HOP: usize = 768;
/// Samples per analysis window, 32 ms.
pub const WINDOW: usize = 2 * HOP;
/// Frequency bins per frame.
pub const BINS: usize = WINDOW / 2 + 1;
