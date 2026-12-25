# 6 · Microphones, playback and screen sharing

[Atlas](README.md) · [Call signaling](05-calls.md) · [Next — builds](07-delivery.md) · [Routing notes](../docs/AUDIO-ROUTING.md)

## Separate audio paths

```mermaid
flowchart LR
  Mic[Selected microphone] --> AEC[Platform echo and gain]
  AEC --> Noise[Suppression and speech gate]
  Noise --> Dynamics[Level gate and dynamics]
  Dynamics --> Mute[Local voice mute]
  Tone[Test input] --> Mute
  Mute --> Voice[Opus microphone]
  Programs[Eligible program or tab] --> Filter[Exclude call playback]
  Filter --> SM[Share mute]
  SM --> Share[Stereo Opus share audio]
  Voice --> SFU[mediasoup]
  Share --> SFU
  SFU -->|remote voice| Gain[Member gain and Commander]
  SFU -->|remote share| Watch[Watch selection and share mute]
  Gain --> Deaf[Deafen]
  Watch --> Deaf
  Event[Room clip event] --> Clip[Local remote-clip playback]
  Clip --> Deaf
  Deaf --> Speakers[Local output]
  Cues[Own clip and call cues] --> Speakers
  Test[Private mic test] --> Memory[In-memory clip]
  Memory --> Speakers
```

This is the logical routing with optional stages. Physical acoustic pickup and an OS loopback input can still feed speaker output into the microphone. Inspect both the software graph and the actual devices when investigating echo.

### Capture and processing

[VoiceOptions](../crates/voice-engine/src/lib.rs#L242) freezes device selection, microphone settings, dynamics, sends, receive policy and initial gains for a join. A tone input bypasses real capture. Default settings request echo cancellation, automatic gain, noise cancellation, enhanced isolation and speech gating. The separate level gate starts off. Availability differs by platform.

**Desktop.** [native.rs](../crates/voice-engine/src/native.rs#L643) configures a patched PeerConnectionFactory and its audio device module (ADM). Missing selected input fails explicitly. Missing selected output can fall back to default. The [patch contract](../vendor/webrtc-sys/PATCHED.md) covers both the C++ bridge and Rust bindings. Preserve device processing and the playout reference for echo cancellation. A second share-audio source requests the microphone's WebRTC processing options to avoid changing the shared processor, even though that source bypasses microphone processing.

1. [capture_with_detector](../crates/voice-engine/src/native.rs#L131) prepares per-channel state before callbacks. The 48 kHz processing path receives 480 samples per 10 ms, using floating point samples on the 16-bit PCM scale. RNNoise supplies denoised audio and a fallback speech score. It can run for detection alone.
2. [SpeechGate](../crates/speech-gate/src/lib.rs) has opening and closing thresholds, a 20-frame hold, one frame of lookahead and gain ramps. The [detector](../crates/speech-gate/src/detector.rs) decimates only its analysis input to 16 kHz. It advances a 512-sample Silero window and retains the latest usable result. Capture remains at 48 kHz. Preserve [model data and license](../crates/speech-gate).
3. [rustyedge-ultra](../crates/rustyedge-ultra/README.md) provides the desktop GigaEdge quality48 alternative when denoising and enhanced isolation are active. The stream adapter scales to unit samples and bridges 10 ms blocks to 16 ms model hops. The crate documents a 30 ms output lag at that block size. Its [reference tests](../crates/rustyedge-ultra/tests/reference.rs) check numerical fidelity. This lag is not total call latency.
4. Apply speech gating to the selected signal, then the level gate and optional [dynamics](../crates/voice-engine/src/capture_dynamics.rs). The post-gate callback handles expansion, compression and limiting. Compare offline processing with live devices carefully. The offline chain omits platform echo, gain and level gating.

**Web.** [input_track](../crates/voice-engine/src/web.rs#L1339) coordinates getUserMedia constraints, AudioContext, raw and processed tracks. [noise_gate.js](../crates/voice-engine/src/noise_gate.js) bridges Web Audio callback blocks to the [freestanding worklet Wasm](../crates/rnnoise-worklet/src/lib.rs). The latter shares RNNoise and speech-gate code with native. [build.rs](../crates/voice-engine/build.rs) invokes a separate locked release build under OUT_DIR for wasm32. The JS module also implements preview and playback helpers. Availability depends on worklet support and sample rate. The browser can fall back to native browser suppression and report reduced processing. An explicitly requested gate can cause setup to fail if preparation fails.

### Controls and privacy

| Action | Timing and ownership |
|---|---|
| Noise gate or threshold, RNNoise, desktop enhanced isolation | [Live projection](../crates/app/src/microphone.rs) reapplies the latest values after join, including during retries. The enhanced model is desktop-specific. |
| Speech gate, echo cancellation, automatic gain, dynamics, devices, PTT key | Next join. Browser fallback suppression also follows capture constraints on the next join. A retry belongs to the same original join. |
| Mute, deafen and push-to-talk | [PTT](../crates/app/src/push_to_talk.rs) handles the selected F8 or F9 in the focused app. Gate the local track immediately and serialize signaling separately. Check key repeat, blur, device takeover, test mode, moderator mute and restoration after undeafen. |
| Private mic test | [Operation::begin](../crates/voice-engine/src/preview.rs#L51) reserves a single operation and requires an existing call mic to be muted. [Native](../crates/voice-engine/src/preview_native.rs) uses a separate device bridge. [Web](../crates/voice-engine/src/preview_web.rs) uses browser capture and local playback. The in-memory clip is separate from call tracks. Cancellation must stop the device before releasing the reservation. |
| Remote audio | [Member controls](../crates/app/src/voice.rs) use per-server voice gain. Commander speaking causes other voices to duck. Share audio uses its own mute and watched-share selection. Deafen suppresses received audio. |

[Mic and share codec options](../crates/voice-engine/src/lib.rs#L508) differ in stereo use. Mic requests mono, FEC, no DTX, 48 kHz max playback and 128 kb/s max average. This is a requested configuration, not measured bandwidth.

[ServerView's meter loop](../crates/app/src/server.rs#L960) sleeps 30 ms between iterations, holds speaking indications for several ticks, samples clip peaks every third tick and checks ended shares every 17 ticks. Visible changes drive signal writes. This is soft UI timing. Audio capture must continue independently of UI load.

### Soundboard

[Management and audio retrieval](../crates/server/src/trpc/soundboard.rs) are separate from [voice.playSoundboard](../crates/server/src/trpc/voice.rs#L187). A room event identifies a preset or recorded revision. [ServerView](../crates/app/src/server.rs#L730) fetches recorded samples as needed and retains four recent revisions. The sender uses [local cues](../crates/app/src/call_cues.rs). Other listeners play through the call's playout path. [Desktop mixing](../crates/voice-engine/src/playout.rs) uses a pending slot and skips a block if a recording is being replaced. Keep samples out of ordinary room events. Test duplicate playback, deafen and echo separately.

## Picture pipeline

[ScreenShareSettings](../crates/app/src/prefs.rs#L253) defaults to 1080p30, automatic bitrate and audio off. Width is derived at 16:9. The picker offers heights 720, 1080, 1440 and rates 30 or 60. Auto computes `6000 × (height / 1080)² × (fps / 30)` kb/s, rounded to 500 and clamped to 2,500–16,000. Thus 1080p30 requests 6 Mb/s and 1440p60 hits 16 Mb/s. Manual choices preserve the last manual value. The [plan](../docs/PLAN.md) sets readable 1080p30 as a baseline and 4K30 as a future target. These settings alone prove neither delivered resolution nor legibility.

```mermaid
flowchart TB
  L[Linux portal and PipeWire] --> GPU[GPU selection]
  GPU --> VA[VA-API]
  GPU --> NV[NVENC]
  GPU --> X[libx264]
  Win[Windows picker and capturer] --> NV
  Win --> Raw[I420 and libwebrtc software]
  VA --> AU[Encoded H.264 access units]
  NV --> AU
  X --> AU
  AU --> Pass[Pass-through encoder]
  Browser[Browser display capture] --> BrowserPC[Browser encoder]
  BrowserPC --> RTP[WebRTC to SFU]
  Raw --> RTP
  Pass --> RTP
  RTP --> Web[Remote browser MediaStream and video]
  RTP --> Decode[Remote libwebrtc decoder]
  Decode --> Slot[Latest packed I420 frame]
  Slot --> Draw[wgpu planes and Vello texture]
```

| Path | Implementation and fallback |
|---|---|
| Linux `vaapi` | [Capture](../crates/voice-engine/src/screen/linux.rs) pumps GLib for portal callbacks. [GPU selection](../crates/voice-engine/src/gpu.rs) prefers the display GPU with an optional `ACCORDANCE_SCREEN_GPU` override. Try NVENC on NVIDIA, VA-API on appropriate render nodes and libx264 as fallback. The feature name covers more than VA-API. |
| Windows | [Capture](../crates/voice-engine/src/screen/windows.rs) uses explicit source selection. With `nvenc`, [runtime FFmpeg loading](../crates/voice-engine/src/ffmpeg_dll.rs) and a usable encoder permit NVENC. Otherwise libwebrtc can encode converted I420. Verify both on packaged machines. |
| Web | [send_screen](../crates/voice-engine/src/web.rs) requests display media through the browser picker, negotiates a screen track and monitors its ended callback. The browser may lower ideal constraints. Browser playback uses [video elements](../crates/app/src/voice.rs#L629) with MediaStream objects. |
| macOS | No native macOS screen module in this checkout. The [native send guard](../crates/voice-engine/src/native.rs#L1589) rejects unsupported screen configurations. Porting needs its own capture, permission and packaging validation. |

The [FFmpeg implementation](../crates/voice-engine/src/vaapi.rs) includes GPU upload, scale, conversion, hardware and software encoders. Preserve input stride, coded dimensions, timestamps, keyframe requests and in-band parameter sets. [RateFollower](../crates/voice-engine/src/vaapi.rs#L979) responds faster to drops than increases. [FrameBudget](../crates/voice-engine/src/vaapi.rs#L1032) accounts for encoded bits and skips a capture when estimated backlog exceeds 100 ms of bitrate. Skipping before encoding avoids breaking reference dependencies. This is a pacing policy, not a guarantee of total latency.

On native receive, [pack_i420](../crates/voice-engine/src/native.rs#L452) copies strided I420 planes or converts NV12 to a packed VideoFrame. A latest-frame slot lets the view skip obsolete pictures. [Blitz stage](../crates/app/src/blitz_screen_stage.rs) manages two picture surfaces, selection, collapse, border and redraw. [blitz-screen](../crates/blitz-screen/src/lib.rs) uploads planes and applies limited-range BT.601 conversion in a shader. Its wgpu version has to match the renderer. Test color, odd widths, padded stride, resizing, a collapsed share and texture release.

## Share audio and cleanup

Linux [share_audio.rs](../crates/voice-engine/src/share_audio.rs) discovers eligible playback streams with pactl and reads each via parec. It excludes own, marked cue and unknown-owner streams. It mixes 10 ms stereo frames at 48 kHz, prebuffers four frames and limits each queue to twelve, discarding old samples. Windows currently shares picture only. Web requires an identifiable external tab and monitors capture-handle changes to stop unsafe audio. Lack of audio can leave a successful picture running.

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Starting: deliberate start
    Starting --> Sharing: picture published
    Starting --> Idle: cancelled or failed
    Sharing --> Stopping: stop or source ended
    Stopping --> Idle: cleanup complete
    Stopping --> Retry: unfinished work
    Retry --> Stopping: retry stop
```

The diagram describes the [UI control](../crates/app/src/server.rs#L53), which can differ from resource state. [Start](../crates/app/src/server.rs#L1400) publishes picture, updates presence, then attempts optional audio. [Shutdown](../crates/voice-engine/src/share_shutdown.rs) admits one operation at a time. Stop local capture first. Close share audio then picture, independently clear the presence flag and retain only unfinished work. Transient failures get 200 and 600 ms delays before manual retry. Removal remembers an outstanding answer so it does not detach twice. A new share waits for cleanup because the public close request is keyed by kind. [Server close](../crates/server/src/trpc/voice.rs#L567) also compares the producer ID observed at handler entry.

On leave, cancel pending work and prevent late results from modifying a new Voice. Test **failed publication after local capture starts** separately from stopping a successful share. See [priorities](09-priorities.md) for the native rollback concern.
