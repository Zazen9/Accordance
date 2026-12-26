//! Voice for the Accordance prototype: joins a voice channel through mediasoup, sends the
//! microphone and plays everyone else.
//!
//! Desktop builds use LiveKit's `libwebrtc` (Google's WebRTC, the engine inside Chrome),
//! including its own audio device module for the microphone and speakers, so capture,
//! echo cancellation, noise suppression and playout behave as in the browser. The web
//! build uses the browser's WebRTC through `web-sys`, with the same signaling port.

#[cfg(not(target_arch = "wasm32"))]
mod capture_dynamics;
#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
mod playout;
pub mod preview;
mod recovery;
pub use recovery::{RecoveryNotice, RecoveryProblem};
mod share_shutdown;
mod soundboard;
pub use soundboard::{SECONDS as SOUNDBOARD_SECONDS, sample as soundboard_sample};

#[cfg(not(target_arch = "wasm32"))]
pub use native::{
    Voice, audio_devices, offline_capture_chain, offline_capture_with_detector, screen_sources,
    video_devices,
};

#[cfg(all(target_os = "linux", feature = "vaapi"))]
mod gpu;
#[cfg(target_os = "linux")]
mod share_audio;

/// Identifies desktop cue playback so Linux screen sharing can exclude it.
#[cfg(target_os = "linux")]
pub const LINUX_CALL_CUE_APP_ID: &str = "org.accordance.CallCue";

// FFmpeg loaded at run time on Windows, apart from libwebrtc's own copy
#[cfg(all(target_os = "windows", feature = "nvenc"))]
mod ffmpeg_dll;
// FFmpeg's H264 encoders: VA-API and NVENC on Linux, NVENC on Windows
#[cfg(any(
    all(target_os = "linux", feature = "vaapi"),
    all(target_os = "windows", feature = "nvenc")
))]
mod vaapi;

#[cfg(any(target_os = "windows", all(target_os = "linux", feature = "vaapi")))]
mod screen;

#[cfg(all(target_os = "linux", feature = "camera"))]
mod camera;

#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(target_arch = "wasm32")]
pub use web::{Voice, audio_devices, microphone_controls};

/// The maximum local gain for a member's voice (1.0 leaves it unchanged).
pub const MAX_MEMBER_VOLUME: f32 = 1.5;

/// the gain on every other voice while the channel's Commander speaks (about -10 dB):
/// low enough that orders carry, high enough that replies are still heard
pub const COMMANDER_DUCK: f32 = 0.3;

/// a saved member volume within what this platform plays: 0 to [`MAX_MEMBER_VOLUME`]
pub fn member_volume(volume: f32) -> f32 {
    if volume.is_finite() {
        volume.clamp(0.0, MAX_MEMBER_VOLUME)
    } else {
        1.0
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn microphone_controls() -> MicrophoneSettings {
    MicrophoneSettings {
        noise_gate: true,
        speech_gate: true,
        echo_cancellation: true,
        voice_isolation: true,
        enhanced_isolation: true,
        ..MicrophoneSettings::default()
    }
}

use mediasoup_signaling::CodecOptions;

/// how long a failed join waits for the server to take it out of the channel again
const ROLLBACK_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// how long a join's setup may take in all, so a request without a reply cannot hold it
const SETUP_WAIT: std::time::Duration = std::time::Duration::from_secs(25);

/// how long a join waits for the voice connection, which is usually up within a second
const CONNECT_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// whether this build can send a screen share: the browser's `getDisplayMedia` on the
/// web, on Linux desktop the portal capture with the `vaapi` feature's H264 encoder, and
/// on Windows libwebrtc's capture with NVENC (the `nvenc` feature) or libwebrtc's encoder
pub const SCREEN_SHARE_SUPPORTED: bool = cfg!(any(
    target_arch = "wasm32",
    target_os = "windows",
    all(target_os = "linux", feature = "vaapi")
));

/// whether this build can send a webcam: the browser's `getUserMedia` on the web, and on
/// Linux desktop Video4Linux capture with the `camera` feature
pub const CAMERA_SUPPORTED: bool = cfg!(any(
    target_arch = "wasm32",
    all(target_os = "linux", feature = "camera")
));

/// the app asks which screen or window to share, because the system does not
pub const SCREEN_PICKER_IN_APP: bool = cfg!(target_os = "windows");

/// a screen or window the user can share, where [`SCREEN_PICKER_IN_APP`]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenSource {
    /// what to pass as [`VideoSendOptions::device`]
    pub id: String,
    pub name: String,
    pub window: bool,
}

/// the web's and Linux's own pickers list the sources
#[cfg(target_arch = "wasm32")]
pub async fn screen_sources() -> Vec<ScreenSource> {
    Vec::new()
}

/// a camera the user can pick
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoDevice {
    /// what to pass as [`VideoSendOptions::device`]
    pub id: String,
    pub name: String,
}

/// the codec a screen share is sent with: H264, which the desktop's hardware path needs
/// and browsers decode in hardware
pub const SCREEN_SHARE_CODEC: &str = "video/H264";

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

pub const MIN_GATE_DBFS: i32 = -72;
pub const MAX_GATE_DBFS: i32 = 0;

/// Locally saved microphone processing settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MicrophoneSettings {
    pub noise_gate: bool,
    pub speech_gate: bool,
    pub gate_threshold_dbfs: i32,
    pub echo_cancellation: bool,
    pub automatic_gain: bool,
    /// "Noise cancellation" in Settings: RNNoise, with browser suppression as a fallback,
    /// or the engine below.
    pub voice_isolation: bool,
    /// "Enhanced voice isolation" in Settings: noise cancellation uses our larger speech
    /// model instead of RNNoise. Desktop only; the browser ignores it.
    pub enhanced_isolation: bool,
}

impl Default for MicrophoneSettings {
    fn default() -> Self {
        Self {
            noise_gate: false,
            speech_gate: true,
            gate_threshold_dbfs: -48,
            echo_cancellation: true,
            automatic_gain: true,
            voice_isolation: true,
            enhanced_isolation: true,
        }
    }
}

/// The only controls that can change on an existing capture stream.
/// Capture processes echo/gain first (platform-managed), then one suppression
/// model, speech gate, level gate, and finally combined expansion/compression
/// with peak limiting. RNNoise can supply speech detection alone. A live edit
/// must never rebuild the stream or change the order of these stages.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveMicrophone {
    gate_power: f32,
    voice_isolation: bool,
    #[cfg(not(target_arch = "wasm32"))]
    enhanced_isolation: bool,
}

impl MicrophoneSettings {
    /// Project the latest preferences onto a call, including after a join retry.
    pub fn live(self) -> LiveMicrophone {
        LiveMicrophone {
            gate_power: self.level_gate_power(),
            voice_isolation: self.voice_isolation,
            #[cfg(not(target_arch = "wasm32"))]
            enhanced_isolation: self.enhanced_isolation,
        }
    }

    /// the level gate's threshold power, 0 when it is off. With the speech-aware gate
    /// also on, both must open: speech that is too quiet (a TV, someone across the room)
    /// stays out.
    fn level_gate_power(self) -> f32 {
        if self.noise_gate {
            10.0_f32
                .powf(self.gate_threshold_dbfs.clamp(MIN_GATE_DBFS, MAX_GATE_DBFS) as f32 / 10.0)
        } else {
            0.0
        }
    }
}

/// Microphone processing applied to outgoing speech when joining voice.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MicrophoneDynamics {
    pub compressor: bool,
    pub expander: bool,
}

#[derive(Debug, Clone)]
pub struct VoiceOptions {
    pub join_attempt: Option<u64>,
    pub resume_only: bool,
    pub input: AudioInput,
    pub microphone: MicrophoneSettings,
    pub microphone_dynamics: MicrophoneDynamics,
    pub output: AudioOutput,
    pub mic_muted: bool,
    /// join deafened: received audio is not played, as after [`Voice::set_state`]
    pub sound_muted: bool,
    /// Receive remote screen shares and, on desktop, camera video.
    pub receive_video: bool,
    /// Receive screen shares without subscribing to cameras.
    pub receive_screens: bool,
    /// The signed-in user's ID, used to ignore their own producer notifications.
    pub own_user_id: Option<i64>,
    /// the [`AudioDevice::id`] to record from instead of the system default; an id that
    /// is no longer present falls back to the default
    pub input_device: Option<String>,
    /// the [`AudioDevice::id`] to play on instead of the system default
    pub output_device: Option<String>,
    /// members' voices played louder or quieter than sent, by user id (1 unchanged), as
    /// after [`Voice::set_member_volume`]
    pub member_volumes: std::collections::HashMap<i64, f32>,
}

impl Default for VoiceOptions {
    fn default() -> Self {
        Self {
            join_attempt: None,
            resume_only: false,
            input: AudioInput::Microphone,
            microphone: MicrophoneSettings::default(),
            microphone_dynamics: MicrophoneDynamics::default(),
            output: AudioOutput::Speakers,
            mic_muted: false,
            sound_muted: false,
            receive_video: false,
            receive_screens: false,
            own_user_id: None,
            input_device: None,
            output_device: None,
            member_volumes: std::collections::HashMap::new(),
        }
    }
}

/// a microphone or speaker the user can pick
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDevice {
    /// what to pass back in [`VoiceOptions`]; stable across runs where the platform allows
    pub id: String,
    pub name: String,
}

/// the devices [`audio_devices`] found, in the platform's order
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AudioDevices {
    pub inputs: Vec<AudioDevice>,
    pub outputs: Vec<AudioDevice>,
}

/// where sent video comes from
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoInput {
    /// a generated moving pattern (bars and a block), for measurements without capture
    TestPattern,
    /// the desktop or a window, chosen in the system's share picker (on Linux the
    /// xdg-desktop-portal dialog, which opens when sending starts), scaled to fit inside
    /// the requested size; needs H264 and the `vaapi` feature on Linux. On Windows
    /// [`VideoSendOptions::device`] names the source
    Screen,
    /// a webcam, [`VideoSendOptions::device`] or the first one; the camera picks its
    /// nearest size to the one asked for. Needs the `camera` feature on Linux desktop
    Camera,
}

/// which encoder sends video
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VideoEncoder {
    /// hardware where libwebrtc has one for the codec, else software
    #[default]
    Auto,
    Software,
    Hardware,
}

/// a video producer to send from this client (desktop only so far)
#[derive(Debug, Clone, PartialEq)]
pub struct VideoSendOptions {
    /// `Video` (webcam) or `Screen`
    pub kind: accordance_api::types::StreamKind,
    pub input: VideoInput,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// the codec to send, by MIME type (`video/H264`, `video/VP8`, ...), as the React
    /// client's codec setting picks one; `None` takes the server's first
    pub codec: Option<String>,
    /// the encoder's bitrate ceiling
    pub max_bitrate_bps: Option<u64>,
    /// the camera for [`VideoInput::Camera`], a [`VideoDevice::id`]; `None` for the
    /// default. On Windows, the [`ScreenSource::id`] for [`VideoInput::Screen`]
    pub device: Option<String>,
    /// libwebrtc falls back to another encoder when the requested one is unavailable;
    /// [`SentVideo::encoder`] says which one runs. With the `vaapi` feature on Linux,
    /// `Hardware` with H264 encodes with FFmpeg's VA-API encoder in this crate instead
    /// (LiveKit's VA-API encoder crashes Mesa's radeonsi driver)
    pub encoder: VideoEncoder,
    /// ask for the computer's sound with a screen share; [`Voice::send_screen_audio`]
    /// then sends it
    pub audio: bool,
}

/// what the encoder of a sent video stream is doing, from WebRTC's outbound statistics
#[derive(Debug, Clone, PartialEq)]
pub struct SentVideo {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub frames_encoded: u32,
    pub frames_sent: u32,
    /// for example `libvpx` or a hardware encoder's name
    pub encoder: String,
    pub power_efficient: bool,
    /// why WebRTC holds the stream back, if it does (`none`, `cpu`, `bandwidth`)
    pub quality_limitation: String,
    pub target_bitrate: f64,
}

/// one decoded video frame as packed I420: the Y plane (`width` x `height`), then U and V
/// (each `(width + 1) / 2` x `(height + 1) / 2`), rows without padding
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    /// counts the stream's frames, so a viewer can tell a new frame from one it has drawn
    pub sequence: u64,
    /// When the native receiver took the decoded frame, before packing its planes.
    pub received_at: std::time::Instant,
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
    /// signaling worked, but no voice connection came up
    #[error(
        "could not connect to the server's voice port. A firewall, or the server's \
         announced address or port, may be blocking it"
    )]
    Unreachable,
    #[error("the server did not answer in time")]
    TimedOut,
    #[error("{start}. Capture stopped. Retry stopping the share: {cleanup}")]
    ShareCleanup {
        start: Box<Error>,
        cleanup: Box<Error>,
    },
}

impl Error {
    /// whether trying the same join again soon may work: a dropped connection or a media
    /// transport failure, not a server refusal, a signaling mismatch or a denied device
    pub fn is_transient(&self) -> bool {
        match self {
            Error::Server(
                accordance_api::Error::Connect(_) | accordance_api::Error::Closed { .. },
            ) => true,
            // the wait was already long
            Error::Server(_)
            | Error::Signaling(_)
            | Error::Unreachable
            | Error::TimedOut
            | Error::ShareCleanup { .. } => false,
            Error::WebRtc(message) => {
                let message = message.to_lowercase();

                ![
                    "permission",
                    "denied",
                    "notallowed",
                    "notfound",
                    "not found",
                ]
                .iter()
                .any(|word| message.contains(word))
            }
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(target_arch = "wasm32")]
use gloo_timers::future::sleep;
#[cfg(not(target_arch = "wasm32"))]
use tokio::time::sleep;

// A lost reply must not hold the control forever. Only time out signaling,
// never abandon a pending WebRTC offer to start a second negotiation.
async fn server_reply<T>(f: impl Future<Output = Result<T>>) -> Result<T> {
    let request = std::pin::pin!(f);
    let wait = std::pin::pin!(sleep(std::time::Duration::from_secs(5)));
    match futures::future::select(request, wait).await {
        futures::future::Either::Left((reply, _)) => reply,
        futures::future::Either::Right(_) => Err(Error::TimedOut),
    }
}

fn transient(error: &Error) -> bool {
    match error {
        Error::TimedOut => true,
        Error::Server(accordance_api::Error::Server(shape)) => matches!(
            shape.code_name(),
            Some("TIMEOUT" | "TOO_MANY_REQUESTS" | "INTERNAL_SERVER_ERROR")
        ),
        _ => error.is_transient(),
    }
}

fn streams_for(
    producers: &accordance_api::types::RemoteProducerIds,
    user_id: i64,
) -> impl Iterator<Item = accordance_api::types::StreamKind> {
    use accordance_api::types::StreamKind;
    [
        (StreamKind::Audio, &producers.remote_audio_ids),
        (StreamKind::Video, &producers.remote_video_ids),
        (StreamKind::Screen, &producers.remote_screen_ids),
        (StreamKind::ScreenAudio, &producers.remote_screen_audio_ids),
    ]
    .into_iter()
    .filter_map(move |(kind, ids)| ids.contains(&user_id).then_some(kind))
}

/// the server's send codec with this MIME type, as `produce({ codec })` takes it
pub(crate) fn send_codec(
    device: &mediasoup_signaling::Device,
    mime_type: &str,
) -> Result<serde_json::Value> {
    device.send_rtp_capabilities()["codecs"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|codec| {
            codec["mimeType"]
                .as_str()
                .is_some_and(|m| m.eq_ignore_ascii_case(mime_type))
        })
        .cloned()
        .ok_or_else(|| Error::WebRtc(format!("the server takes no {mime_type}")))
}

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

/// music and game sound: stereo, as the server's Opus codec offers
#[cfg(any(target_arch = "wasm32", target_os = "linux"))]
pub(crate) fn screen_audio_codec_options() -> CodecOptions {
    CodecOptions {
        opus_stereo: Some(true),
        ..mic_codec_options()
    }
}

/// this build can send the computer's sound with a screen share (the browser may still
/// not offer it)
pub const SCREEN_AUDIO_SUPPORTED: bool = cfg!(any(target_arch = "wasm32", target_os = "linux"));

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transient_errors_are_connection_and_transport_failures() {
        let closed = accordance_api::Error::Closed {
            code: 1006,
            reason: String::new(),
        };

        assert!(Error::Server(closed).is_transient());
        assert!(Error::WebRtc("ICE failed".into()).is_transient());
        assert!(!Error::WebRtc("Permission denied".into()).is_transient());
        assert!(!Error::WebRtc("NotFoundError: Requested device not found".into()).is_transient());
    }
}
