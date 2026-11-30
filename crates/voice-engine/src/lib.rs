//! Voice for the Accordance prototype: joins a voice channel through mediasoup, sends the
//! microphone and plays everyone else.
//!
//! Desktop builds use LiveKit's `libwebrtc` (Google's WebRTC, the engine inside Chrome),
//! including its own audio device module for the microphone and speakers, so capture,
//! echo cancellation, noise suppression and playout behave as in the browser. The web
//! build uses the browser's WebRTC through `web-sys`, with the same signaling port.

#[cfg(not(target_arch = "wasm32"))]
mod native;

#[cfg(not(target_arch = "wasm32"))]
pub use native::Voice;

#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(target_arch = "wasm32")]
pub use web::Voice;

use mediasoup_signaling::CodecOptions;

/// what is sent
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AudioInput {
    /// the selected recording device, through WebRTC's audio device module
    Microphone,
    /// a generated sine tone, for tests and checks without a microphone
    Tone { frequency_hz: f32 },
}

/// where received audio goes
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioOutput {
    /// the selected playout device, through WebRTC's audio device module
    Speakers,
    /// nowhere: audio is only decoded and measured (tests, headless checks)
    Silent,
}

#[derive(Debug, Clone, Copy)]
pub struct VoiceOptions {
    pub input: AudioInput,
    pub output: AudioOutput,
    pub mic_muted: bool,
    /// also receive webcams and screen shares (desktop only for now; Prototype B), see
    /// `Voice::video`
    pub receive_video: bool,
}

impl Default for VoiceOptions {
    fn default() -> Self {
        Self {
            input: AudioInput::Microphone,
            output: AudioOutput::Speakers,
            mic_muted: false,
            receive_video: false,
        }
    }
}

/// one decoded video frame as packed I420: the Y plane (`width` x `height`), then U and V
/// (each `(width + 1) / 2` x `(height + 1) / 2`), rows without padding
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    /// counts the stream's frames, so a viewer can tell a new frame from one it has drawn
    pub sequence: u64,
    pub data: Vec<u8>,
}

/// a remote webcam or screen share being received and decoded
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteVideo {
    pub user_id: i64,
    /// `Video` (webcam) or `Screen`
    pub kind: accordance_api::types::StreamKind,
    /// of the latest decoded frame
    pub width: u32,
    pub height: u32,
    /// decoded since the stream started
    pub frames: u64,
    /// decoded in the last second
    pub fps: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("server: {0}")]
    Server(#[from] accordance_api::Error),
    #[error("signaling: {0}")]
    Signaling(#[from] mediasoup_signaling::Error),
    #[error("webrtc: {0}")]
    WebRtc(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// accordance/apps/client/src/components/voice-provider/index.tsx, the microphone producer
pub(crate) fn mic_codec_options() -> CodecOptions {
    CodecOptions {
        opus_stereo: Some(false),
        opus_fec: Some(true),
        opus_dtx: Some(false),
        opus_max_playback_rate: Some(48_000),
        opus_max_average_bitrate: Some(128_000),
        ..CodecOptions::default()
    }
}
