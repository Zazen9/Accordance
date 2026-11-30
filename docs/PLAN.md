# Accordance in Rust: plan

Living document. Update it whenever a decision, scope item, status or risk changes
(see "Keeping this plan current" at the end).

Last updated: 2026-11-30

## Goal

Rebuild Accordance with Rust as the primary language, using the existing TypeScript
project (`../accordance`) as the reference for layout and functionality:

- **Server**: axum + tokio, SQLite (sqlx), mediasoup's official Rust crate.
- **Backend deployment (hard requirement)**: the Accordance server must be deployable and
  supported as a Docker container. The image is the primary server distribution; standalone
  binaries remain an additional option.
- **Client**: Dioxus, one codebase for web (WebAssembly) and desktop.
- **Voice**: native WebRTC on desktop, so Linux calls no longer depend on WebKitGTK's
  WebRTC (disabled in the WebKitGTK 2.54 series). The web build must use the browser's
  WebRTC, since browsers do not allow any code to open its own media connections.

## Immediate next steps

Always current: updated after every completed step, so work can resume from here if a
session ends without warning (usage limits, crashes). Each step names what "done" means.
Mark the step being worked on with **(in progress)**.

- Linux x64 packaging: the manual **Linux x64 AppImage** workflow builds the current
  Dioxus desktop client on Ubuntu 24.04 and uploads the AppImage and its SHA-256 checksum
  as a run artifact. The prototype VA-API screen sender is an opt-in voice-engine feature
  and is outside this client build. On CachyOS x64, `dx bundle --locked --release
  --platform desktop --package-types appimage` with the pinned runtime produced an image
  that passed the runtime and checksum checks. Extraction confirmed the desktop binary
  and stylesheet. Next: dispatch the workflow on GitHub and launch the downloaded
  AppImage on Linux.

- Prototype backend packaging: **Publish Backend Docker Image** manually builds the
  existing TypeScript server from a pinned `Zazen9/accordance` revision and pushes the
  amd64/arm64 image to Docker Hub as `zazen9/accordance-rs:dev`. Set Actions
  secrets `DOCKER_USERNAME` and `DOCKER_PASSWORD` (a Docker Hub token with write access).
  For private source access, set `ACCORDANCE_SOURCE_TOKEN` with read access to that
  repository. Next: dispatch, pull the published image, and verify AppImage sign-in and
  voice against a container started from it.

1. **(in progress)** Desktop-to-desktop 1080p60 (Prototype B done criterion 2). Reached
   with a synthetic native sender and software encoding (results under "Already done").
   Next, in order:
   - 0. Done: browser viewer page (`tools/video-sender/viewer.html`); Chrome shows the
     desktop's hardware H264 at 1080p60 (commit 6c0a472, results under "Already done").
   - a. **(deferred by the user, 2026-11-30)** Hardware H264 bitrate control: follows
     libwebrtc's target now (see "Already done"). Left: test under a limited link. Needs the user (sudo), for example
     `sudo tc qdisc add dev lo root tbf rate 4mbit burst 32kbit latency 50ms` before a
     sender/receiver run and `sudo tc qdisc del dev lo root` after; that limits all
     loopback traffic (both legs share it). Check that the encoder drops with the target,
     frames are not lost, and recovery after the limit is lifted. Also open: below the
     250 kb/s floor, a lower frame rate or size would be better than the encoder
     overshooting.
   - b. **(in progress)** Real screen sharing works end to end (see "Already done"). Left:
     - lowering the sender's 0.42 cores with real capture: each 2560x1533 frame comes
       through CPU memory (about 15.7 MB at 60 fps) before the GPU upload; PipeWire can
       hand over GPU buffers (DMA-BUF) for a zero-copy path, which WebRTC's capturer does
       not expose to us;
     - a latency clock (a page with a millisecond clock shared from one desktop, compared
       in the other) and a known 10-16 px text sample (the user judged real small text
       readable, below);
     - why the first live run captured nothing for 2 minutes after the user picked a
       source (the second, with diagnostics, worked at once); repeat a few times;
     - a CPU fallback (libyuv) for machines without VA-API, and other platforms.
2. **(accepted for the prototype)** Prototype B, step 3: choose the desktop video display
   path and verify the hard 1080p30 requirement. Checkpoint (2026-11-30):
   - Hardware decode: this Linux build on Ryzen 7 8840U / Radeon 780M has no usable
     libwebrtc hardware decoder. In `webrtc-sys` 0.3.55, Linux VA-API adds H264 encoding,
     not decoding; NVIDIA NVDEC is optional and only compiled when CUDA headers exist.
     This machine has no CUDA headers/NVIDIA path. Therefore hardware decode saves nothing
     on this target, and no hardware-vs-software decode comparison is possible here. The
     measured software decode baseline from step 2 is about 0.25 core at 1080p30.
   - Option d, Blitz, now builds in release mode. It uploads I420 planes to three R8 GPU
     textures, converts them with a WGSL shader, and registers the output texture with
     `dioxus-native`/Vello. The canvas needs a literal `src` attribute for Blitz's paint
     hook. Both viewers select the highest-resolution incoming stream to avoid picking a
     concurrent lower-resolution test sender.
   - Same-source comparison at 1920x1080 VP8, on this machine: the sender delivered only
     15-17 fps, and both viewers displayed 15-17 fps. Option b (WebGL canvas) used 0.70
     CPU cores and 563 MB peak resident memory for the app process tree; Blitz used 0.51
     cores and 177 MB. Blitz was about 27% lower in CPU and 69% lower in memory at this
     source-limited rate. Option b reported 10.1 ms average frame fetch and 0.4 ms draw;
     Blitz's upload-plus-submit CPU time was 0.03 ms per paint (GPU execution time was not
     measured). These numbers are from 15-second samples and include the app's process
     tree.
   - Current direction: keep Blitz as the leading option d and option b as the fallback;
     the equal-source comparison favors Blitz on CPU and memory. Do not mark this phase
     done yet: this run did not deliver 30 fps, and readable-text quality and end-to-end
     display latency have not been measured.
   - Added an opt-in `source=worker` sender path that draws on `OffscreenCanvas` and emits
     `VideoFrame`s through a generated media track, alongside the existing canvas-capture
     control. Live trial confirmed neither generated-track API is available in the current
     browser worker. The sender now falls back to canvas capture and does that capability
     selection before joining voice. This experimental API is not a product-path decision.
   - The canvas fallback delivered about 16-18 fps at 1280x720 in one live run. Added a
     deterministic `source=file` path with a moving testsrc2 pattern and frame counter;
     bundled VP8 sources are verified at 1920x1080@30 (30 seconds) and @60 (15 seconds).
     The first 30fps fixture had a stationary box and did not make motion obvious; it has
     been replaced with the visibly changing pattern. The 60fps fixture is ready but not
     yet run live.
   - Sender WebRTC stats reported 1920x1080@30 with no quality limitation while focused.
     A 10-second headless receiver run decoded 154 frames (roughly 15-16 fps) at 1080p,
     but several sender pages were open, so that run is not a valid comparison. The user's
     earlier impression that the 17fps reading looked faster was reasonable: that run's
     source identity was ambiguous.
   - 60fps trial: with `fps=60`, sender stats showed 59-61 encoded and sent fps, with the
     encoded and sent frame totals aligned and no quality limitation. The 10-second
     headless receiver decoded 599 frames at 1280x720 (58-61 fps). This confirms 60fps
     delivery at 720p. A follow-up on port 8772 logged 1920x1080 from the producer track's
     settings and 1280x720 at 59–61 fps from outbound RTP in the same samples. This places
     the downscale in the browser's WebRTC send path. The track did not report frameRate,
     and the outbound stats reported no quality limitation, so the exact cause is open.
   - At 60fps, option b displayed 49-61 fps (mostly 57-60) at 1280x720; frame fetch was
     4.8-10.1 ms and draw 0.2-0.4 ms. With `WGPU_BACKEND=vulkan`, Blitz displayed 59-61 fps
     at 1280x720 and reported 0.09-0.11 ms upload-plus-submit CPU time. Its process was
     using about 0.59 CPU cores and 152 MB RSS after 78 seconds. Vulkan avoided the GLES/
     Mesa Wayland path during this live run; clean window-close behavior is not yet checked.
   - The current 30fps pattern is visibly changing on the sender page, per the user. Motion
     and readable text on the desktop viewer still need a clean receiver-side check.
   - Two release Blitz runs exited with SIGSEGV (139). The latest coredump's main thread
     was dropping wgpu's GLES/EGL instance through Mesa's Wayland client (`wl_proxy`); this
     points to graphics teardown, but the exact trigger is unresolved. The WebGL viewer
     run saw no stream and is not a valid comparison. Do not accept Blitz until it can run
     and close repeatedly without this crash.
   - Isolated benchmark: use a temporary dev backend on 4997 and sender on 8775;
     `ACCORDANCE_TEST_URL=http://127.0.0.1:4997` selects it in both viewers and the
     headless receiver. Build the viewers separately to avoid Dioxus feature unification
     selecting the wrong renderer in the WebGL example. An untuned single VP8 sender
     settled at 960×540 with bandwidth limitation (450 frames decoded in 15 seconds).
     With `hint=detail&bitrateKbps=6000`, it initially sent 1920×1080 at 30 fps and the
     headless receiver matched it. One longer sender run later reported CPU limitation
     and about 20 fps, so sample outbound stats during each renderer run.
   - A true 3840×2160 VP8 file at 30 fps with `hint=detail&bitrateKbps=16000`
     retained 4K resolution. Headless receive counted 259 frames in 12.1 seconds
     (about 21 fps average; 18–30 fps per report). Sustained 4K30 remains open.
   - The isolated mediasoup worker exited once, leaving HTTP up but transport creation
     reporting a closed channel. Restarting the isolated backend restored media;
     the worker exit cause is unresolved.
   - Same-source 1080p comparison on XWayland, with one receiver at a time: WebGL displayed
     23–31 fps and used 1.78 CPU cores and 584 MiB peak sampled process-tree RSS. Vulkan
     Blitz displayed 29–31 fps after startup and used 0.89 cores and 173 MiB. The moving
     pattern and large counter were visible in both. A normal window close returned 0 for
     both, and two additional Vulkan Blitz windows also closed cleanly without a stream.
     This does not validate native Wayland shutdown, fine desktop text, or end-to-end latency.
   - Deferred React share validation setup: the built reference client on 5176 proxies
     HTTP and WebSocket traffic to the isolated backend on 4997. Vulkan Blitz receives
     there, and the synthetic sender is stopped. The Vite dev page on 5175 hardcodes
     port 4991 for login and signaling.
     Open `/tmp/accordance-screen-share-clock.html` for the UTC clock and 10/13/16 px
     text. Join General Voice with test account 2 and select only the sample in the
     browser's share picker at 1080p30.
   - The user accepted the local 1080p30 and 720p60 results and ended this test round.
     Keep Vulkan Blitz as the leading display path and WebGL as the fallback. Fine text
     and end-to-end latency on a real React screen share, native Wayland shutdown, and
     sustained 4K30 remain deferred validation.
   - User explicitly deferred the React screen share check. Continue with 4K30
     feasibility. On the Radeon 780M, VA-API reports H.264 and AV1 encoding support.
     FFmpeg `h264_vaapi` (High, level 5.1, 16 Mb/s target) produced all 150 frames of a
     synthetic 3840×2160 at 30 fps clip in 1.41 seconds, about 106 fps offline. The
     verified clip is at `/tmp/accordance-4k30-vaapi.mp4`. This establishes encoder
     throughput for the sample. Next, verify that the live WebRTC sender selects
     hardware encoding and negotiates compatible H.264 parameters, then measure
     sent, decoded, and displayed rates. Actual native screen capture is Prototype C.
   - Later: measure audio/video sync with a flash and beep in `tools/video-sender`; check
     that `screen` and `screen_audio` share a sync group, and adjust playout only if the
     measurement shows drift.
3. **(deferred validation)** Manual check of the desktop engine with people on the React web
   client (done criterion 1): run
   `cargo run -p voice-engine --example join -- --account 1` while someone is in the same
   voice channel in the browser (dev client: `bun dev` in `accordance/apps/client`, pointed
   at the dev server on port 4995), and confirm both sides hear each other and the React
   client shows mute (`--muted`). Needs a person with a microphone; not automated. Repeat
   through the desktop and web apps when convenient. Prototype A is treated as complete
   for moving forward, with this real-client interop check explicitly outstanding.

Already done: real screen sharing from the desktop app. `VideoInput::Screen` (`src/screen.rs`)
runs WebRTC's portal capturer on its own thread (GLib's default context pumped, cursor
included) and hands each BGRA frame to `vaapi::ScreenEncoder`, which uploads it as a
VA-API surface straight from the capture buffer, converts and scales it with
`scale_vaapi` and encodes it with `h264_vaapi`, all on the GPU; the encoder is rebuilt when
the source is resized or the bitrate target moves. The send size keeps the source's aspect
ratio inside the requested size, never upscaled, always even (`screen::fit`). Errors reach
`Voice::video_errors`; `ACCORDANCE_DEBUG_ENCODE=1` prints capture counts each second.
Needs H264 and the `vaapi` feature for now. Measured:
- GPU test (`vaapi::tests::screen_frames_are_scaled_and_encoded`): 120 of 120 synthetic
  2561x1533 BGRA frames with padded rows encoded as 1920x1080 (level 4.2), 5.8 ms a frame
  including drawing them on the CPU.
- Live, the user sharing a 1707x1533 window: captured 59-61 fps, every frame encoded, sent
  1202x1080 at 60 fps; Vulkan Blitz on the other account showed 1202x1080 at 57-61 fps at
  0.70 cores. Headings and large text were clear in an 800x600 viewer window (the stream
  shrunk to fit); small text was soft there, which is not yet a fair fine-text test.
- Live, the user's full-sized 2560x1533 window: captured 60-61 fps, every frame encoded,
  sent 1804x1080 at 60 fps; Blitz showed 60-61 fps. 10 s samples: sender **0.42 cores**
  and 173 MB (capture's memory copies and the upload; the test pattern took 0.14), viewer
  0.69 cores and 167 MB. `tools/blitz-video` now fills its window with the video,
  letterboxed to the stream's aspect ratio (it was a fixed 960x540 area, which shrank the
  picture whatever the window size). With the viewer maximised, the user judged the
  shared window's small text readable (2026-11-30), with the stream at 1804x1080 scaled
  from the 2560-wide source.
- The first live run captured nothing for its whole 2 minutes although the user picked a
  source; the run after it, with diagnostics, worked at once. Cause unknown.

Native screen capture on Linux (Wayland, KDE Plasma). `cargo run --release
-p voice-engine --example screen_capture -- 60` opened the portal picker; after the user
chose a source (2561x1533, a window by its size) frames arrived at a steady 60 per
second with no errors after the first second (52 in the first, partial). Before the choice,
the capturer reports temporary errors and no frames. The probe keeps no pixels.

Chrome shows the desktop's hardware-encoded stream. `tools/video-sender/viewer.html`
(served by the same server, port 8768) receives the first screen share or webcam in the
channel through the real mediasoup-client into a `<video>` and reports each second what
the browser decodes and presents (`requestVideoFrameCallback`) to the page and the
server's console. The sender and viewer pages now share `client.ts` (the tRPC client and
the join steps). Desktop sender (`video_send --encoder hardware`, VA-API H264, 1080p60,
level 4.2 in a `42e01f` negotiation) to Chromium 156 in the browser pane: 1920x1080
decoded at 60 fps with none dropped, presented at 59-60 fps while the pane was visible
(a hidden pane presents almost nothing, though it keeps decoding). Chrome does not report
its decoder to a page without camera or microphone permission, so which decoder ran is
unknown. So the app-to-web direction works with the hardware encoder at 1080p60.

The hardware H264 encoder follows libwebrtc's bitrate target. FFmpeg's VA-API
encoder fixes its rate control when it opens (asking it for a new bitrate mid-stream
changed nothing), so `vaapi::RateFollower` reopens the encoder at the new target: drops
of over 15 % at once (at most twice a second), rises of over 25 % or up to the ceiling
after two seconds, never above the ceiling or below 250 kb/s. A reopen takes about 4 ms
and starts with a keyframe (about 20 KB at 1080p). Measured with the ignored test
`vaapi::tests::reopening_changes_bitrate` (`cargo test --release -p voice-engine
--features vaapi --lib -- --ignored`): 16.2 KB a frame at 8 Mb/s (target 16.7), 4.9 KB
after reopening at 2 Mb/s (target 4.2). Congestion control also needed a start: without
one it began near 100 kb/s and climbed slowly (it rises with the traffic it sees), so
`send_video` sets the send connection's start to 2 Mb/s (the server's
`x-google-start-bitrate`) and its floor to 300 kb/s (`PeerConnection::set_bitrate`).
Live, sender to headless receiver: the target went 3.0, 5.3, 7.6 and then 8 Mb/s in 11 s;
the encoder followed (3.2, 5.6, 7.0 Mb/s; reaching the ceiling is now allowed too), and
1920x1080 stayed at 59-61 fps both ends.

Hardware H264 encoding for native sending (`vaapi` feature of `voice-engine`,
Linux). `src/vaapi.rs` drives FFmpeg 9.1's `h264_vaapi` through `ffmpeg-sys-next` 9.1
(Constrained Baseline, no B-frames, one frame in flight, CBR, a keyframe on request; the
H264 level is the encoder's choice from size and frame rate: 3.1 for 720p30, 3.2 for
720p60, 4.0 for 1080p30, 4.2 for 1080p60, checked by the ignored test
`vaapi::tests::level_follows_size_and_rate`. The SDP says 3.1 (`42e01f`, what browsers
and libwebrtc negotiate, Chrome included when it sends 1080p); with
`level-asymmetry-allowed=1` decoders take the higher levels, as libwebrtc did at 1080p60); `Voice::send_video` with `VideoEncoder::Hardware` and H264 uses it on its own
thread, drawing straight into the NV12 upload frame, and hands each access unit to
libwebrtc's pass-through encoder (`NativeVideoSource::new_encoded`, backend `PreEncoded`).
Run with `cargo run --release -p voice-engine --features vaapi --example video_send --
--encoder hardware`; `ACCORDANCE_DEBUG_ENCODE=1` prints encode timing every 60 frames.
Measured (same machine, Vulkan Blitz receiving, 15 s samples):
- Encode on the GPU: about 4.7 ms per 1080p frame including the upload.
- 1920x1080 at 60-61 fps sent and 60 fps shown in Blitz. Sender **0.14 cores** and
  106 MB (software encoding took about 1.05 cores), viewer 0.62 cores and 161 MB.
- With nobody receiving, libwebrtc dropped to about 45 fps (no feedback raises its bitrate
  target while we overshoot it); with a receiver it reached 60.

Desktop-to-desktop 1080p60 with a synthetic native sender. The native engine
can send video: `Voice::send_video` adds a `video` or `screen` producer on the session's
sending transport (the send handler is kept for the session now), with a codec choice
(`SendHandler::prepare_send_with_codec`, as `produce({ codec })`), a bitrate ceiling, a
frame rate and an encoder choice (auto, software or hardware); `Voice::video_sent`
reports the encoder's size, rate, implementation and limitation. The input so far is a
generated moving pattern. `cargo run --release -p voice-engine --example video_send` (account 1)
to `tools/blitz-video` with `WGPU_BACKEND=vulkan` (account 2), 15 s CPU samples of each
process tree on this machine (Ryzen 7 8840U, Radeon 780M, Wayland, 165 Hz screen):
- VP8 (libvpx, software), 1920x1080@60, 8 Mb/s ceiling: sent 60-61 fps, nothing limiting,
  about 5.2-5.5 Mb/s; Blitz showed 1920x1080 at 60-61 fps. Sender 1.02 cores and 168 MB,
  viewer 0.68 cores and 166 MB.
- H264 (OpenH264, software; VA-API hidden with `LIBVA_DRIVER_NAME=none`): sent 59 fps;
  Blitz showed 58-61 fps. Sender 1.05 cores and 103 MB, viewer 0.67 cores and 161 MB.
- So native to native meets 1080p60 on frame rate and size. Not yet measured: latency,
  fine text, and real screen content (the pattern is synthetic and easy to encode).

Prototype B step 3, option b measured. `cargo run -p app --example
video_view` (run with `GDK_BACKEND=x11`) serves the latest decoded frame as packed I420
from the app's own origin through Dioxus's asset handler (`/frame/latest`, an empty 204 when
the page already has that frame) and draws it on a WebGL canvas, converting to RGB in a
shader (BT.601 limited range). `Voice::latest_frame` keeps only the newest frame
(`VideoFrame`, packed I420; NV12 converted with libyuv; other buffer types counted, not
copied). The page prints its numbers each second to the console of the example.
Measured on this machine (Ryzen 7 8840U, Radeon 780M, KDE Plasma on Wayland with the app
under XWayland, Chromium 156 sending from the browser pane, VP8):
- 1280x720@30 simulcast: 30 frames shown per second, fetch 5.3 ms and draw 0.3 ms per
  frame, about 0.36 of a core for the app process (decode included; WebKit's processes
  not counted in this one).
- 1920x1080@30 screen share, release build: 28 to 31 shown per second (the sender itself
  ran slightly under 30), fetch 11 to 13 ms and draw 0.2 to 0.5 ms per frame; about
  0.66 of a core in the app process and 0.68 in WebKitWebProcess, 1.3 cores in all, and
  about 560 MB resident across the processes. The debug build costs the same, so the
  cost is the frame path itself (decode about 0.25 of a core in step 2, the rest copies
  through WebKit), not unoptimised Rust.
- Verdict: option b reaches the required 1080p30 frame rate but costs about 1.3 CPU cores
  at that rate. A same-source comparison at 15-17 fps shows Blitz lowers CPU and memory
  use, so it is the leading path; repeat at 30 fps before accepting it. Latency and
  readable-text quality are not measured yet (the test picture carries a millisecond
  clock).
- `tools/video-sender` now draws from a Web Worker ticker: with the browser pane hidden,
  Chromium slows a page's own timers to once a second, which had cut the source to 1 fps.

Prototype B step 2, decoding remote video on the desktop. `voice-engine`
has `VoiceOptions::receive_video` (desktop only so far): it consumes webcam (`video`) and
`screen` producers next to audio, decodes each through a `NativeVideoStream` (libwebrtc's
default queue of one frame, so the latest frame wins) and reports size, total frames and
frames in the last second through `Voice::video()`. Consumers are now keyed by user and
stream kind; a producer closed event stops that kind, a leave stops all of the user's.
`tools/video-sender` (a browser page with the real mediasoup-client sending an animated
canvas, VP8 simulcast like the React client's webcam or one codec; run
`bun tools/video-sender/server.ts` or the `video-sender` preview entry, port 8768) and
`cargo run -p voice-engine --example video_receive` measured on this machine (Ryzen 7
8840U, Linux, debug build of the Rust side, Chromium 156 in the browser pane sending):
- VP8, VP9, H264 42e01f and AV1, single stream 640x360@30: all decoded at 640x360,
  30 fps, no gaps.
- VP8 simulcast from a 640x360 canvas: Chrome sends only the 160x90 and 320x180 layers
  (its top layer stays empty at that size), so 320x180@30 is the best there is.
- VP8 simulcast from 1280x720: the top layer, 1280x720@30, from the first second.
- A 1920x1080@30 VP8 screen share: 1920x1080 at 30 fps (299 frames in 10 s), about 25 %
  of one core and 106 MB resident for the whole process (`ps` sampled). Decode only, no
  display.
- Not testable here: H264 High, which Chromium in the browser pane cannot send (its send
  capabilities have no High profile); the desktop could not receive it anyway.
Latency and dropped frames are not measured yet (step 4).

Prototype B step 1, video receive in `mediasoup-signaling`. Both engines
probe as mediasoup-client does (an audio and a video transceiver, the video one with an
`L3T3` scalability mode). `h264-profile-level-id` is ported (`src/h264.rs`, with its own
unit tests), and strict H264 matching rewrites the matched codecs' `profile-level-id` in
place as `matchCodecs({ modify: true })` does, including the router copy the send pass
sees (the fixtures show the server's 640032/4d0032 become 64001f/4d001f). New fixtures
`tools/fixtures/chromium-video.json` and `libwebrtc-video.json` (from
`tools/fixtures/generate-video.ts`: one consumer per server video codec, all received in
order on one transport) match exactly: `cargo test -p mediasoup-signaling` compares the
device capabilities, each consumer's parameters, offer, answer and the DTLS parameters.
Findings: libwebrtc 0.4.2 has no H264 High (it offers 42001f, 42e01f, 4d001f), so it
cannot consume the server's H264 High codec; Chromium can. Sending video still keeps the
router unchanged per send (only matters once video is sent).

Playout to the speakers. `cargo run -p voice-engine --example playout_check`
(two clients in one process, tones only, no microphone; plays a 440 Hz tone for about
4 s) has the listener hear the speaker at RMS 0.214 with no concealed samples, WebRTC's
playout initialised, and PipeWire showing the process playing on the speakers. Hearing a
real person through them is part of the React client check.

The desktop microphone after a rejoin. `examples/mic_sequence.rs` (join,
mute, unmute, leave, join again, with the real mic) showed that a second join in the same
`PeerConnectionFactory` records nothing: after the first session ends, that factory's
platform audio device module reads -1 recording devices and recording can never be
initialised again (keeping the module acquired, or calling init/start recording by hand,
did not help). Each join now creates its own factory, dropped with the session, and the
whole sequence records and sends (own level 0.3 to 0.9, packets flowing after the
rejoin). The app's first-join failure was this too: the earlier run had joined and left
before. Confirmed in the desktop app with the real mic: a session, then a rejoin, both
recording and sending (695 packets in the second one; recording pauses while muted and
resumes on unmute), and your own speaking dot lit while talking. Mic input set to 65%
(it clipped at 100%).

Your own speaking indicator. `Voice::mic_level()` gives the level of what
this client sends (0 while muted): on desktop WebRTC's `media-source` audio level read
from stats every 100 ms (peak based, 0.30 for a 0.3 sine), on the web an analyser on the
send track (RMS, 0.21). Both tone tests check it while sending and muted, and the app's
green dot now covers your own name. The app's speaking threshold is -50 dBFS (0.003) with
a 300 ms hold: 0.02 (-34 dBFS) missed normal speech from the laptop's internal mic, whose
input volume was at 27%. `examples/devices.rs` lists the devices WebRTC sees, and the
join example prints your own level in dBFS. Checked in the web app (dot on while sending, off
when muted); the desktop app shares the code, restart it to pick it up.

The desktop `app` works too. It runs with `GDK_BACKEND=x11 cargo run -p app`
(`dx run`/`dx serve` refuse to start: dx 0.7.11 will not run against Dioxus 0.7.10 and
there is no Dioxus 0.7.11 crate; plain cargo loads the stylesheet fine). Clicked through
by hand against `cargo run -p voice-engine --example cross_check -- --account 1 --wait 600`:
signed in as `rs-test-2`, test tone, joined, muted, unmuted, left; the example heard the
app at RMS 0.214, saw it leave and printed `PASS`. WebKitGTK ignores xdotool's
window-targeted keystrokes, so this check needs a person.
The Dioxus `app` (`crates/app`: `login.rs`, `server.rs`) works on the web
against the dev server: sign in, voice channels with who is in each (live from
`voice.onJoin`/`onUpdateState`/`onLeave`), join, mute with the muted badge, unmute, leave,
and a green speaking dot from `Voice::levels`, with an option to send a test tone instead
of the microphone. Checked in the browser pane against the desktop engine
(`examples/cross_check.rs`): it heard the app at RMS 0.21 and saw it leave. Build with
`dx build --platform web` in `crates/app` and serve
`target/dx/app/debug/web/public` (the `app-web` entry in
`/home/bruce/Projects/.claude/launch.json`, port 8767).

Desktop and web engines hear each other (done criterion 3), automated:
start `cargo run -p voice-engine --example cross_check` (desktop, account 1, 440 Hz tone),
then press Cross check on the `tools/web-voice-check` page (browser, account 2, 660 Hz);
each side waits to hear the other, the browser leaves and the desktop must see it go.
Both print `PASS` (heard at RMS 0.14 to 0.20). This found a real bug in both engines: the
server closes a leaver's consumers without a producer closed event, so the engines kept
receiving people who had left. They now also drop anyone `voice.onLeave` names in their
channel, as the React client does, and both tone tests check that a leaver is dropped.
The web `voice-engine` (`src/web.rs`: the browser's RTCPeerConnection,
`getUserMedia` or a Web Audio oscillator, an `<audio>` element per remote user and an
`AnalyserNode` for levels) passes the same tone test in a browser:
`tools/web-voice-check/build.sh`, serve that folder (the `web-voice-check` entry in
`/home/bruce/Projects/.claude/launch.json`, port 8766), open it and press Run; it prints `PASS` (RMS 0.211,
mute to 0, unmute, leave, 1.1 s). Same public API as the native engine. The native `voice-engine` joins voice through the real dev server and its
mediasoup worker. `cargo test -p voice-engine -- --ignored` has one client send a tone and
another hear it (RMS 0.21 for a 0.3 sine), then checks mute and unmute, both directions,
in under a second. `tools/fixtures/libwebrtc.json` is captured from the engine
(`examples/capture_fixture.rs`) and the port matches mediasoup-client on it too.
`mediasoup-signaling` ports sdp-transform, `ortc`, `commonUtils`,
`unifiedPlanUtils`, `RemoteSdp`/`RemoteMediaSection` and the Device/send/receive steps
(audio, WebRTC transports), and matches mediasoup-client exactly on the Chromium fixture:
capabilities, DTLS parameters, produce parameters and the SDP text both ways
(`cargo test -p mediasoup-signaling`). `accordance-api` (login over HTTP, typed server and voice procedures, native
and wasm32) with live tests that pass against the local dev server: login, handshake,
`joinServer`, `voice.join`, the `onJoin` event reaching a second account, transport creation
and leave (`cargo test -p accordance-api -- --ignored`). This also proves `trpc-client`
against the real server. First commit (workspace skeleton, `trpc-client` with protocol tests, the
sdp-transform port in `mediasoup-signaling/src/sdp.rs`, `NOTICE`). CI workflow `.github/workflows/ci.yml` (fmt, clippy, test on an
OS matrix starting with Ubuntu 24.04, plus a wasm32 build check), passing locally; it runs on
GitHub since the repository was pushed to `Zazen9/accordance-rs` (private) on 2026-11-30. Rust 1.100.1 stable with the wasm32 target, `dioxus-cli` 0.7.11 (Dioxus 0.7.10
is the latest stable; 0.8 is still alpha), Cargo workspace with the five crates.

## Why this approach (decisions so far)

| Decision | Reason |
|---|---|
| Rewrite in a new repository, not inside `accordance` | Comparable scope to the whole current project; keeps the working app untouched. Upstream Sharkord merges stop applying. |
| Dioxus over Tauri for the new client | Shared Rust UI for web and desktop, and Rust code runs in-process on desktop. Note Dioxus desktop still renders through the system webview (wry), so the UI is HTML; only media moves native. |
| Native WebRTC through LiveKit's `libwebrtc` crate (desktop) | Wraps Google's WebRTC (Chrome's engine): echo cancellation, noise suppression and every codec Accordance uses. webrtc-rs was the alternative but lacks audio processing and codecs. Confirm in Prototype A. |
| Browser WebRTC through `web-sys` (web) | The only option in a browser. |
| Screen sharing is a must have, both viewing and sending | User requirement. Any video display approach that cannot handle 1080p screen shares is rejected. |
| Camera and screen share quality targets | Target 1920×1080 at 30 fps for cameras. Let users select screen share resolution and frame rate, with 1920×1080 at 30 fps as the default and fallback. Target selectable 1920×1080 at 60 fps and 3840×2160 at 30 fps on supported systems. |
| Outgoing video has a hardware-encoding preference setting | Default to automatic hardware preference when a compatible encoder is available; the setting can force software encoding. Surface the selected backend accurately, because hardware support varies by device, OS, build and codec. |
| Releases are built only by GitHub Actions, from this one repository | One shared codebase packaged per platform on each platform's runner; reproducible, with signing secrets kept out of the repository. |
| Windows and macOS are supported targets | Platform code stays in small modules behind shared interfaces; see "Platforms". |
| Audio-only probing in the mediasoup port for Prototype A | The native capability probe adds only an audio transceiver, so H264 profile matching (`h264-profile-level-id`) is not needed yet. It is ported with video in Prototype B. |
| Port sdp-transform onto `serde_json::Value` (key order preserved) | Same object model as mediasoup-client, so its logic ports line for line and results can be compared with JavaScript fixtures directly. |
| The mediasoup port works on `serde_json::Value`, not typed structs | mediasoup-client mutates loosely typed objects (parameters are numbers or strings, a missing key differs from an empty one); mirroring that keeps the port faithful and directly comparable with the JSON fixtures. Typed wrappers can sit at the API edge. |
| Desktop audio through WebRTC's own platform audio device module, not `cpal` | libwebrtc 0.4.2 includes it (`acquire_platform_adm`, `create_device_audio_track`, ADM playout), so microphone, speakers, echo cancellation and noise suppression work as in Chrome. `cpal` was dropped. Tests use a pushed tone source and the synthetic device (playout off), which still decodes for measuring. |
| Probe engine capabilities in a separate, short-lived PeerConnectionFactory | libwebrtc 0.4.2 bug: closing a PeerConnection whose audio transceiver was never negotiated stops every later receiver in that factory from decoding. Reproduced without mediasoup in `voice-engine/examples/loopback.rs`; negotiated PeerConnections are fine to close, so leave and rejoin work. |
| Prove the risky parts first with prototypes | The mediasoup client port and desktop video display are the two things most likely to fail. |

## Roadmap

| Phase | What | Status |
|---|---|---|
| Prototype A | Voice (audio only) on web and Linux desktop against the **existing** Accordance server | Complete; manual React-client interop deferred |
| Prototype B | Display remote screen shares (1080p@30fps minimum) and webcams in Dioxus desktop | In progress |
| Prototype C | Send screen shares from Linux desktop (PipeWire portal, optional system audio) | Not started |
| Server rewrite | axum server reusing the existing SQLite schema and the 45 migrations, route by route | Not started |
| Client rewrite | Chat UI, settings, etc. in Dioxus | Not started |
| Video and screen share | Webcam sending, simulcast, quality switching, hardware-encoding preference, screen capture on Windows and macOS | Not started |
| Windows and macOS | Desktop builds, screen capture, permissions, signing and notarisation | Not started |
| Plugins | New plugin system (likely WebAssembly); existing JavaScript plugins will not carry over | Not started |

## Prototype A: scope

### Protocol it speaks (traced from the current web client)

1. `POST /login` with `{ identity, password }` returns `{ token }` (JWT, HS256).
2. Open the tRPC v11 WebSocket at `ws(s)://<host>`. The token goes in
   `connectionParams` as `{ token }`. No data transformer, so messages are plain JSON.
3. `others.handshake` (query) returns `{ hasPassword, handshakeHash, serverVersion }`,
   then `others.joinServer` (query) with `{ handshakeHash, password?, locale, clientVersion }`.
4. Voice:
   - `voice.join({ channelId, state: { micMuted, soundMuted } })` returns `{ routerRtpCapabilities }`.
   - Send: `createProducerTransport`, `connectProducerTransport({ dtlsParameters })`,
     `produce({ transportId, kind: 'audio', rtpParameters })`.
   - Receive: `createConsumerTransport`, `connectConsumerTransport`, `getProducers`
     (returns `remoteAudioIds` and others), subscription `onNewProducer`, then
     `consume({ kind, remoteId, rtpCapabilities })` returning
     `{ producerId, consumerId, consumerKind, consumerRtpParameters, consumerType, qualityLayers }`.
   - `updateState` for mute, `leave` to end.
5. The media server listens on UDP and TCP; in dev it binds `127.0.0.1`.

Server codecs: Opus for audio; VP9, VP8, H264 and AV1 for video (only Opus matters here).
Reference code: `accordance/apps/client/src/components/voice-provider/`,
`accordance/apps/client/src/features/server/voice/actions.ts`,
`accordance/apps/server/src/routers/voice/`.

### Workspace layout

| Crate | Job |
|---|---|
| `trpc-client` | Minimal tRPC v11 WebSocket client: connection params, query, mutation, subscription, keep-alive. `tokio-tungstenite` on desktop, browser WebSocket on web. |
| `accordance-api` | Typed request/response structs for the routes above, plus `POST /login`. |
| `mediasoup-signaling` | Rust port of the audio part of mediasoup-client 3.26 (ISC licence, attribution kept): server parameters to SDP and back. Pure logic, tested against fixtures captured from the real mediasoup-client. |
| `voice-engine` | One interface, two implementations: native (LiveKit `libwebrtc` with its own audio device module) and web (`web-sys`). |
| `tools/web-voice-check` | Browser page (wasm) that runs the live tone test with the web engine against the dev server. |
| `app` | Dioxus app for web and desktop: server URL, login, voice channel list, join/leave, mute, participants with speaking indicator. |

### Done means

1. Desktop build logs in and joins voice; the current React web client hears it and it hears them.
2. Web build does the same from a browser.
3. Desktop and web builds hear each other.
4. Mute works and the React client shows the muted state.
5. Leaving is clean and the server shows the user left.
6. Unit tests pass for the mediasoup port, compared with real mediasoup-client output.

### Out of scope for Prototype A

Video, screen share, simulcast, reconnecting after drops, OIDC login, password-protected
servers (easy to add), chat and other features, Windows and macOS, packaging and CI,
custom noise suppression.

### Setup

- System packages (CachyOS): `rustup clang alsa-lib pkgconf webkit2gtk-4.1 xdotool`
  (`xdotool` gives `libxdo`, which Dioxus desktop links on Linux; CI installs
  `libxdo-dev`). `cpal` is not
  used after all (WebRTC's own audio device module handles devices).
- `rustup default stable`, `rustup target add wasm32-unknown-unknown`, `dioxus-cli`.
- The first native build downloads Google's prebuilt WebRTC library (a few hundred MB)
  from LiveKit's GitHub releases.
- Test against the local Accordance server (`bun dev` in `accordance/apps/server`) with two
  test accounts in the dev database only.

### Fixtures

- `tools/fixtures/generate.ts <engine>` (run with `bun`) replays mediasoup-client 3.26's own
  `Device.load()`, `Chrome111.send()` and `Chrome111.receive()` steps on captured SDP, with
  a real mediasoup worker for the server side, and writes `tools/fixtures/<engine>.json`.
- Inputs live in `tools/fixtures/inputs/`: `<engine>-send.json` (capability probes and a
  send offer), `<engine>-server.json` (router capabilities, transports and a consumer, made
  once and reused so output is stable), `<engine>-recv-offer.json` and
  `<engine>-recv-answer.json` (the engine's answer to the generated receive offer).
- Browser inputs are captured on `tools/sdp-capture` (`bun` server on 127.0.0.1:8765,
  `sdp-capture` launch entry), whose page POSTs to `/save/<name>` and reads `/inputs/<name>`.
- `chromium` is captured from Chromium 156 (the desktop app's browser pane). A `libwebrtc`
  fixture follows once the native engine can produce SDP.

### Local dev server

- Started from the desktop app's browser pane with the `accordance-server` entry in
  `/home/bruce/Projects/.claude/launch.json`: `bun src/index.ts` in
  `accordance/apps/server` with `ACCORDANCE_PORT=4995` and `ACCORDANCE_WEBRTC_PORT=40200`.
  Dev data is in `accordance/apps/server/data` (created on first start).
- Port 4991 was already held by leftover test servers from earlier Tauri test runs
  (`bun src/index.ts` with `/tmp/accordance-tauri-test-*/e2e-data`), hence 4995.
- Test accounts `rs-test-1` and `rs-test-2` with generated passwords live in
  `tools/dev-server.env.example`; they are registered on first login and exist only in
  that dev database.
- The WebSocket URL needs a trailing `/` (`ws://host:port/?connectionParams=1`); without
  it the server answers the upgrade with 400.

### Risks

- Porting the SDP logic correctly. Retired for audio on Chromium: the port matches
  mediasoup-client exactly; a `libwebrtc` fixture follows with the native engine.
- LiveKit's `libwebrtc` crate working outside LiveKit's own system. Retired: it works
  with mediasoup, apart from two bugs with workarounds (see "Prototype A: results").

## Prototype A: results

Written 2026-11-30, with everything but the check with people on the React client done.

**Done criteria:**

| # | Criterion | State |
|---|---|---|
| 1 | Desktop build joins voice, hears and is heard by the React client | Desktop app works with the real mic and speakers; not yet tried with a person on the React client |
| 2 | Web build does the same | Web app works against the desktop engine; not yet tried with the React client |
| 3 | Desktop and web hear each other | Done, automated (`cross_check` plus the check page) and by hand in both apps |
| 4 | Mute works and the React client shows it | Mute works and the server state shows it in our app; React client display not yet seen |
| 5 | Leaving is clean and the server shows the user left | Done: leave events reach the others, who stop receiving (a bug found and fixed) |
| 6 | Unit tests for the mediasoup port against real mediasoup-client output | Done: exact match on the Chromium and libwebrtc fixtures |

**What exists:** `trpc-client` (tRPC v11 over WebSocket, native and wasm), `accordance-api`
(login and the voice procedures), `mediasoup-signaling` (the audio part of
mediasoup-client 3.26 and sdp-transform, ported), `voice-engine` (desktop: LiveKit's
`libwebrtc` with WebRTC's own audio device module; web: the browser's WebRTC through
`web-sys`; one API: join, levels, own mic level, mute, leave, diagnostics) and `app`
(Dioxus 0.7, one codebase: sign in, voice channels with live presence, join, mute,
leave, speaking dots).

**How it is checked** (all against the local dev server, see "Local dev server"):
`cargo test --workspace` (protocol, SDP port and fixtures);
`cargo test -p voice-engine -- --ignored` (two clients, tone, mute, own level, leave, in
under a second); `tools/web-voice-check` (the same in a browser, plus the desktop/web
cross check with `examples/cross_check.rs`); `examples/playout_check.rs` (speakers);
`examples/mic_sequence.rs` (real mic through join, mute, unmute, leave, rejoin).

Manual mutual-audio and mute-state confirmation with the React client has not been done;
it is deferred rather than counted as passed. Tone checks, real microphone capture, speaker
playout, mute/rejoin, and desktop/web interoperability are checked by other means above.

**Findings:**

- The approach holds: Rust all round works for voice, with Google's WebRTC on the desktop
  and the browser's on the web, driven by one port of mediasoup-client's signaling. The
  port matching mediasoup-client byte for byte on captured fixtures made the engines
  work against the real server first time.
- libwebrtc 0.4.2 has two bugs we work around:
  1. Closing a PeerConnection that was never negotiated stops later receivers in the
     same factory from decoding. Workaround: capability probes in a factory of their
     own. Reproduced standalone (`examples/loopback.rs`); draft issue in
     `docs/upstream/libwebrtc-closed-probe-breaks-decoding.md`, not posted.
  2. After a voice session through mediasoup ends, the factory's platform audio device
     module is dead (-1 recording devices, recording never initialised again), so a
     rejoin sends no microphone audio. Workaround: a factory per join. Not reproduced
     without mediasoup: `examples/adm_after_session.rs` tries local sessions with mute,
     playout, an unused PeerConnection, the probe, stats polling and double close, and
     all of them keep working. So no upstream report yet, and the cause may be in our
     old engine rather than libwebrtc. Untested lead: during the failing runs someone else
     was in the channel, so the old engine also received their audio in the microphone's
     factory (a consumer with a `NativeAudioStream` sink, and speaker playout), which the
     standalone example never does. To settle it, add a receiving stream with a sink to
     `adm_after_session` in the sender's factory. Either way the factory-per-join fix
     holds, so this only matters for an upstream report.
- The server closes a leaver's consumers without a producer closed event; clients must
  also handle `voice.onLeave` (the React client does).
- Dioxus desktop on Linux needs `libxdo` (xdotool). dx 0.7.11 refuses to run with Dioxus
  0.7.10 (there is no Dioxus 0.7.11), so the desktop app runs with plain cargo; `dx build`
  for the web only warns.
- WebKitGTK ignores synthetic (xdotool) input, so desktop UI checks need a person or a
  WebDriver setup; the web app can be driven in the browser pane.
- Speaking thresholds need to be in dB terms: -34 dBFS missed a real laptop microphone;
  -50 dBFS with a 300 ms hold works.

**For Prototype B:** keep a factory per session and probes in their own factory; expect
more libwebrtc surprises around video and test each in a small example first; plan a
way to drive the desktop UI in tests (WebDriver for WebKitGTK, or a test hook).

## Prototype B: next steps

Started 2026-11-30 after the automated and local real-device Prototype A checks. One
manual React-client interop check remains deferred (see "Immediate next steps" and
"Prototype A: results"). Prototype B reuses its crates (`trpc-client`, `accordance-api`,
`mediasoup-signaling`, the native `voice-engine`).

**Question it answers:** can Dioxus desktop show remote video smoothly? The UI is drawn in
the system webview, so frames decoded by native WebRTC must get into that page somehow.

**Steps:**

1. Extend `mediasoup-signaling` to receive video: consume `video` (webcam) producers, VP8
   first (the simplest of the server's codecs), then VP9/H264/AV1. Add fixture tests the
   same way as for audio.
2. Receive and decode one remote webcam stream with LiveKit's `libwebrtc` (receive only, no
   sending yet).
3. Try ways of getting frames into the Dioxus desktop UI, measuring each one:
   - **a.** Encode frames as JPEG/WebP and serve them through a custom protocol or
     WebSocket to an `<img>`/`<canvas>`. Simplest; likely CPU heavy.
   - **b.** Send raw RGBA frames over IPC and draw them on a `<canvas>`. No encode step, but
     a lot of data per frame.
   - **c.** A native child window or overlay (wgpu or GTK) placed over the video area.
     Fastest, but needs layout syncing with the page.
   - **d.** Dioxus's native renderer (Blitz). Possibly the best long-term option, but
     still experimental.
4. Measure each at 640x360@30fps (webcam) and 1920x1080@30fps (screen-share size):
   frames per second actually displayed, added latency, CPU use.
5. Write up the result in this plan: which approach wins, and whether it is good enough
   for screen sharing or only for webcams.

**Done means (screen sharing is a hard requirement):**

1. A remote **screen share** (the `screen` stream kind) from the current React client shows
   in the Dioxus desktop app at **1920x1080@30fps**, readable text, less than about 100 ms
   added latency, at reasonable CPU use. Also measure 1080p@60fps and 1440p@30fps, since
   the React client lets users pick higher quality. The 1080p30 bar is for shares between
   the web and the desktop app, in either direction (accepted locally on 2026-11-30).
2. **Desktop app to desktop app: at least 1920x1080@60fps** (user requirement,
   2026-11-30). A screen share sent by the native app (Prototype C) and shown in another
   native app must reach 1080p60 with readable text and the same latency and CPU limits.
   This needs native sending (Prototype C) and a receive path that holds 60 fps at 1080p;
   so far Vulkan Blitz has shown 720p60 and 1080p30, not 1080p60.
3. A remote webcam shows at 640x360@30fps under the same conditions.

Because screen sharing must work, an approach that only manages webcam sizes **fails**.
Options a and b (frames copied into the page) are unlikely to reach 1080p; expect c (a
native video surface) or d to be the winner.

**Out of scope:** sending video or capturing the screen (moved to Prototype C below),
simulcast/quality switching, the web build (browsers already render WebRTC video
natively in `<video>`).

**If it fails:** do not drop screen sharing. Instead use native windows for all video, or
reconsider the desktop UI toolkit (for example a fully native renderer) before the client
rewrite starts.

## Prototype C: sending a screen share (must have)

Native capture work has started. Prototype B's real React fine-text and latency
check remains deferred. Screen sharing must work in both directions on desktop.

Capture checkpoint: the pinned Linux WebRTC archive contains PipeWire and portal
capture support. `cargo build --release --locked -p voice-engine --example screen_capture`
builds the local probe with explicit GIO/GLib linkage. Run
`target/release/examples/screen_capture 30` in the Wayland session and select a test
source in the system picker. The probe reports dimensions and callback cadence for
six active seconds and keeps no pixels. After capture is verified, feed frames into
a native WebRTC video source and extend the send negotiation for a `screen` producer.

1. Capture the screen on Linux through the **xdg-desktop-portal ScreenCast API with
   PipeWire** (the only way that works on Wayland; also covers X11 sessions). Candidate
   crates: `ashpd` for the portal, `pipewire` for the stream.
2. Optional system audio with the share (the current client has a `screen_audio` stream
   kind), captured from PipeWire.
3. Encode and send through native WebRTC as a `screen` producer (plus `screen_audio`),
   honouring the bitrate the user picks, as the React client does. Default to the
   automatic encoder backend (which prefers hardware where available); expose a setting to
   force software encoding. Show the backend actually selected or fallback state, and
   verify this on supported platforms and codecs. Receiving decode remains automatic for
   now; do not expose a hardware-decode toggle until platform support and frame paths are
   validated.
   Target for native-to-native shares: **1920x1080@60fps minimum** (Prototype B done
   criterion 2); shares to and from the web client keep the 1080p30 minimum.
4. Check that the current React client and the Prototype B viewer both show it at
   1080p@30fps with readable text.
5. The web build uses the browser's `getDisplayMedia`; confirm it works there too.

**Done means:** a Linux desktop user on Wayland (and X11) can share a screen or window, with
or without system audio, and other users on the React client, the web build and the
desktop build see it at 1080p@30fps.

Windows and macOS capture come later, but the design must not rule them out.

## Platforms

Targets: Linux (x64, arm64), Windows (x64), macOS (Apple Silicon and Intel), and the web
build in any modern browser. The server builds for Linux (x64, arm64), Windows and macOS.

| Piece | Linux | Windows | macOS |
|---|---|---|---|
| UI (Dioxus desktop) | WebKitGTK | WebView2 | WKWebView |
| Voice and video (LiveKit `libwebrtc`) | Prebuilt, shared code | Prebuilt, shared code | Prebuilt, shared code |
| Microphone and speakers (`cpal`) | ALSA / PipeWire | WASAPI | CoreAudio |
| Screen capture | PipeWire portal (Wayland and X11) | Windows Graphics Capture | ScreenCaptureKit (macOS 12.3+) |
| System audio with a share | PipeWire | WASAPI loopback | ScreenCaptureKit (macOS 13+) |
| Native video surface (if Prototype B picks one) | wgpu (Vulkan) | wgpu (Direct3D 12) | wgpu (Metal) |
| Permissions | Portal prompts | Microphone privacy settings | Microphone, camera and screen-recording entitlements and prompts |
| Packaging | AppImage, .deb, .tar.gz | MSI or NSIS installer | .dmg |
| Signing | Not required | Code-signing certificate (avoids SmartScreen warnings) | Developer ID signing and notarisation (Apple developer account) |

Rules:

- Platform-specific code lives in small, clearly named modules or crates behind one
  shared interface (for example `screen-capture` with `linux`, `windows` and `macos`
  modules), selected with `cfg(target_os)`. Everything else is shared.
- Prefer cross-platform crates (wgpu, cpal) where they are good enough, so the
  per-platform code stays small.
- Windows and macOS webviews do have working WebRTC, but the app still uses the native
  engine everywhere so behaviour is the same on all platforms.
- Linux is the first platform for every prototype; Windows and macOS must not be ruled out
  by any design choice.

## Builds and releases

All release builds are produced by **GitHub Actions** from this one repository. Nobody
builds a release by hand on their own machine.

- **One codebase, assembled per platform.** The shared workspace is built on each
  platform's runner, and only the thin platform-specific layer differs. Packaging config
  (icons, installer metadata, entitlements) lives in the repository next to the code.
- **CI on every push and pull request:** `cargo fmt --check`, `cargo clippy`, `cargo test`
  for the whole workspace, on Linux, Windows and macOS runners, plus a wasm build check.
- **Release workflow** (manual trigger or version tag), a build matrix:

  | Runner | Output |
  |---|---|
  | Linux x64 (and arm64) | Desktop: AppImage, .deb, .tar.gz. Server binary. Docker image. |
  | Windows x64 | Desktop: signed installer. Server binary. |
  | macOS (Apple Silicon and Intel, or a universal build) | Desktop: signed, notarised .dmg. Server binary. |
  | Linux (any) | Web build bundle (WebAssembly and assets), served by the server. |

  Every artifact is attached to one GitHub release, with checksums.
- **Secrets** for signing (Windows certificate, Apple Developer ID and notarisation
  credentials) are GitHub Actions secrets, never in the repository. Until they exist, the
  workflow produces unsigned builds and says so in the release notes.
- **Caching:** the Cargo registry, build outputs and the prebuilt WebRTC library are cached
  per runner, keyed on `Cargo.lock`, so builds stay fast.
- Dependency versions are pinned (`Cargo.lock` committed, `--locked` everywhere, actions
  pinned to versions), as in the current Accordance workflows.
- The first workflow lands with Prototype A (Linux build plus tests). Windows and macOS
  jobs are added when those platforms are first built, but the workflow is laid out as a
  matrix from the start.

## Server deployment (Docker)

The server's primary distribution is a **Docker image**, as with the current Accordance
server. Standalone server binaries are also published for people who don't use Docker.

- **Multi-arch image:** `linux/amd64` and `linux/arm64`, built and pushed by the release
  workflow (Buildx), tagged with the version and `latest`. A development tag is built from
  the main development branch, as `develop-image.yml` does today.
- **Small image:** the Rust server is one static-ish binary, so use a slim base (for
  example Debian slim or distroless). The web client bundle is embedded in, or shipped
  alongside, the binary so the one container serves everything. mediasoup's Rust crate
  builds its worker at compile time, so the image needs no separate worker binary.
- **Same behaviour as today**, so existing deployments can move over:
  - one data volume for the database, uploaded files and config;
  - `PUID`/`PGID` to remap the user, dropping root before the server starts, plus support
    for running as non-root directly (Kubernetes, rootless Podman);
  - configuration through environment variables (the `ACCORDANCE_*` names) and a config
    file in the data volume;
  - ports: HTTP (4991 by default) and the WebRTC port, UDP and TCP (40000 by default);
  - a `/healthz` endpoint for the container health check.
- **Unraid:** keep a Community Applications template, as `templates/accordance.xml` does
  in the current repository.
- **Data compatibility:** the server rewrite reuses the existing SQLite schema and
  migrations, so a current Accordance data volume should start under the Rust server
  unchanged. This gets a migration test before the first release.

## Open questions

- Support password-protected servers in Prototype A?
- Is transport encryption with a trusted SFU sufficient, or is end-to-end encryption for
  voice/video required? mediasoup's DTLS-SRTP protects each client-to-server media leg,
  while the SFU can access media to forward it. Decide before production voice/video; E2EE
  would also require a key distribution and device lifecycle design.
- Server rewrite: keep tRPC-compatible endpoints during the transition, or switch to
  Dioxus server functions with generated types from the start?
- Plugin system design (WebAssembly? embedded JS engine?).

### Quality target validation

- Live 1080p60 H.264 probe on isolated backend 4997 and sender 8776: the
  60 fps file verified with ffprobe, but headless Chromium exposed a 30 fps
  capture track. H.264 Baseline sent 1080p30 and native receive reached about
  30 fps after waiting for the first decodable frame. A separate H.264 High
  trial logged VA-API hardware encoder initialization for 1920×1080 at 60 fps,
  but still sent about 30 fps from file capture. Outbound stats did not expose
  the encoder implementation. The desktop browser could not negotiate H.264
  High. Its VP8 fallback ran at 720p60 in Vulkan Blitz. Next isolate the source
  rate with a true 60 fps capture track before comparing hardware encode throughput.

Validate 1080p60 screen sharing with a true 1920×1080 at 60 fps source. Confirm
the sender retains full resolution and measure the decoded and displayed cadence.
The earlier browser VP8 run sent 720p60 from a 1080p60 track. Include 1080p60 in
the live hardware encoding comparison alongside 4K30.

After the 1080p30 screen share baseline is verified, use Prototype B's receive harness
to test a single 3840×2160 source at 30 fps with fine text and motion. Record capture,
outbound RTP, decoded, and displayed resolution and frame rate, along with text
legibility, latency, and resource use. Prototype C validates native screen capture
and encode at the same target. Verify that the screen share controls default to 1080p30,
let users select supported resolution and frame rate combinations, and show the active
quality if the stream falls back to 1080p30.

## Status log

Newest first. One line per meaningful change: date, what changed, why.

- 2026-11-30: Added a manual Docker Hub workflow for the existing Accordance backend
  under `zazen9/accordance-rs` so the prototype AppImage can connect to a containerized server.

- 2026-11-30: Added manual GitHub Actions packaging for the Linux x64 desktop AppImage
  and checksum so the prototype client can be downloaded from a workflow run.

- 2026-11-30: The user judged small text readable in a desktop-to-desktop screen share at
  60 fps (1804x1080 from a 2560x1533 window, viewer maximised). Latency still to measure.

- 2026-11-30: Real screen sharing desktop to desktop: portal capture, GPU scaling and H264
  encoding, 60 fps captured, sent and shown. Fine text, latency and sender CPU still to
  measure.

- 2026-11-30: Checkpoint: `ScreenEncoder` (GPU BGRA convert, scale, encode) written in
  `vaapi.rs`, not wired in yet. Next steps listed under "Immediate next steps".

- 2026-11-30: Native screen capture works through the portal (60 fps from a 2561x1533
  source). Next: scale and convert captured frames on the GPU into the hardware encoder.

- 2026-11-30: Added a browser viewer page; Chrome decodes and shows the desktop's
  hardware-encoded 1080p60 H264 at 60 fps with nothing dropped.

- 2026-11-30: Started a browser viewer page to check Chrome shows the desktop's
  hardware-encoded H264 (checkpoint written before a possible cut-off).

- 2026-11-30: The VA-API encoder picks the H264 level from size and frame rate instead of a
  fixed 4.2, so streams up to 720p30 match the negotiated 3.1 exactly.

- 2026-11-30: Hardware H264 now follows libwebrtc's bitrate target by reopening the encoder
  (FFmpeg's VA-API encoder cannot change bitrate mid-stream); sent video starts congestion
  control at 2 Mb/s. Next: a test under a limited link (needs sudo).

- 2026-11-30: Pushed to GitHub as `Zazen9/accordance-rs` (private); CI's first run there
  is to be checked. Pushes go from the user's terminal (the agent's shell has no SSH key).

- 2026-11-30: Hardware H264 encoding works through our own FFmpeg VA-API encoder: 1080p60
  desktop to desktop with the sender at 0.14 cores instead of about 1. Next: make it follow
  libwebrtc's bitrate target.

- 2026-11-30: Decided to encode hardware H264 ourselves (FFmpeg VA-API, fed to libwebrtc's
  pass-through encoder) instead of waiting on LiveKit's crashing VA-API encoder.

- 2026-11-30: Desktop-to-desktop 1080p60 reached with a synthetic native sender (VP8 and
  OpenH264, about 1 core to send and 0.7 to show in Vulkan Blitz). LiveKit's VA-API H264
  encoder crashes Mesa radeonsi here, so hardware encoding is the next step.

- 2026-11-30: Started desktop-to-desktop 1080p60 with a synthetic native sender (codec
  choice in the send path, video producers from the native engine), before real capture.

- 2026-11-30: Committed the video test tooling and plan notes from the Prototype B runs.
  The sender's test videos are no longer kept in git: run
  `tools/video-sender/make-test-patterns.sh` (FFmpeg testsrc2, VP8, 1080p30 and 1080p60).

- 2026-11-30: Requirement from the user: the accepted 1080p30 covers web to app and app to
  web; desktop app to desktop app must reach at least 1080p60. Added as Prototype B done
  criterion 2 and as Prototype C's native-to-native target.

- 2026-11-30: User accepted the local 1080p30 and 720p60 prototype results and ended
  this test round. Kept Vulkan Blitz as the leading path and recorded remaining validation.

- 2026-11-30: Added an experimental worker-generated sender source to investigate the
  backgrounded 1080p30 rate. The live browser does not expose either generated-track API in
  its worker; added a clean fallback to canvas capture and moved source selection before
  voice join. Canvas fallback delivered 16-18 fps at 1280x720. Added deterministic VP8
  video-file sources at 1920x1080@30 and @60 with moving test patterns. At 60fps, sender
  and headless receiver agree on about 60fps, but at 1280x720. A 30fps headless run decoded
  about 16fps while the sender reported 30fps; duplicate sender pages made that inconclusive.
  Option b displayed mostly 57-60fps at 720p; Blitz with `WGPU_BACKEND=vulkan` displayed
  59-61fps there. Vulkan Blitz used about 0.59 CPU cores / 152 MB RSS. The default GLES
  backend has repeated exit-139 crashes with the same Mesa Wayland EGL teardown stack;
  Vulkan close behavior and the 1080p30 comparison remain open.

- 2026-11-30: Agreed to add an outgoing video encoding preference: automatic hardware
  preference by default, with a settings toggle to force software encoding. Surface actual
  backend/fallback status; keep decode selection automatic for now because hardware decode
  support and zero-copy paths vary by platform.

- 2026-11-30: Checkpoint before a usage limit: no hardware video decode on Linux except
  NVIDIA in this libwebrtc build; Blitz viewer (`tools/blitz-video`) written, not yet
  built; audio/video sync approach noted for step 4.
- 2026-11-30: Built and benchmarked Blitz against option b on the same 1080p VP8 source.
  Both displayed the source-limited 15-17 fps; Blitz used 0.51 CPU cores / 177 MB peak
  RSS versus option b's 0.70 cores / 563 MB process tree. Linux VA-API decode is not
  available in this libwebrtc build and CUDA/NVIDIA decode is absent on the test machine.
  Blitz is the leading display path, pending a stable 1080p30 sender run, readable-text
  check, and latency measurement.
- 2026-11-30: Prototype B step 3, option b (I420 frames into a WebGL canvas) measured: 1080p
  at 30 fps but about 1.3 cores. Kept as fallback; next are hardware decoding (keeps load
  off the 3D cores games use) and a GPU texture path (Blitz, or a native surface).
- 2026-11-30: Added security and privacy guidance: protect transport, credentials and media;
  minimize collection and retention; authorize at the server boundary; and explicitly
  decide whether production voice/video needs E2EE, since the planned SFU can access media.

- 2026-11-30: Prototype B step 2 done: the desktop engine receives and decodes webcams and
  screen shares from the real mediasoup-client (all four codecs, simulcast, 1080p@30 at
  about a quarter of a core). Added `tools/video-sender` and `examples/video_receive.rs`.
  Next: frames into the Dioxus UI.
- 2026-11-30: Prototype B step 1 done: video receive in `mediasoup-signaling` matches
  mediasoup-client on Chromium and libwebrtc fixtures for every server video codec;
  `h264-profile-level-id` ported; probes now include video. Found libwebrtc lacks H264
  High. Next: decode a remote webcam stream.
- 2026-11-30: Noted that the dead audio module may come from our old engine (receiving in
  the microphone's factory), not libwebrtc; untested.
- 2026-11-30: Made Docker deployment an explicit hard requirement for the backend, matching
  the existing Docker distribution and compatibility section below.
- 2026-11-30: Started Prototype B after reconciling the latest real-microphone and speaker
  checks. Prototype A is marked complete for forward progress, with React-client manual
  interop explicitly deferred. Prototype B step 1 is in progress; inspection found the
  signaling device probes and fixtures are still audio-only, so video negotiation is the
  first implementation task.

- 2026-11-30: Wrote "Prototype A: results". Drafted the upstream issue for the probe bug;
  the audio module bug could not be reduced to a standalone reproduction
  (`examples/adm_after_session.rs`), so it is documented, not reported.
- 2026-11-30: Speaker playout checked (`examples/playout_check.rs`): received audio reaches
  the speakers through the platform audio module.
- 2026-11-30: Desktop app confirmed with the real microphone across a leave and rejoin.
- 2026-11-30: Fixed the desktop microphone going silent after a leave and rejoin: libwebrtc
  0.4.2's platform audio module dies after a session in its factory ends, so each join
  now has its own `PeerConnectionFactory`. Found with `examples/mic_sequence.rs`.
- 2026-11-30: Found the desktop app sends no microphone audio (recording never initialised
  inside the app, while the engine records fine from `mic_check`). Diagnostics now show
  the device module state; the app prints them every 5 s. Fix is the next step.
- 2026-11-30: Speaking threshold lowered to -50 dBFS with a 300 ms hold: a real microphone
  at low input volume never lit the dot at -34 dBFS (the test tone did).
- 2026-11-30: Own speaking indicator: `Voice::mic_level()` on both engines, tested, shown
  in the app. Only the manual check with people on the React client is left for
  Prototype A.
- 2026-11-30: Desktop `app` checked by hand against the desktop engine: heard, mute,
  leave all work (`PASS`). Prototype A's automated checks are done; what remains is the
  manual check with people on the React client and the own speaking indicator.
- 2026-11-30: Desktop `app` links and runs with xdotool installed (`cargo run -p app`;
  dx 0.7.11 refuses Dioxus 0.7.10). `cross_check` takes `--wait` for checks a person
  drives. The desktop click-through is still to do.
- 2026-11-30: Dioxus `app` written; the web build works end to end against the dev server
  and the desktop engine. The desktop build needs `libxdo` (xdotool), added to setup and
  CI. CI's wasm job lints the web app. Next: desktop app once xdotool is installed.
- 2026-11-30: Desktop/web cross check passes (criterion 3): `examples/cross_check.rs` plus
  the page's Cross check button. Fixed both engines keeping people who left (the server
  sends no producer closed on leave; now handled from `voice.onLeave`, like the React
  client). Next: the Dioxus app.
- 2026-11-30: Web `voice-engine` done and checked in a browser against the dev server
  (`tools/web-voice-check`, same tone test as native, passes first time). Shared the mic
  codec options between engines. CI's wasm job now runs clippy and covers the check
  crate. Next: desktop and web engines hearing each other, then the Dioxus app.
- 2026-11-29: Added "Server deployment (Docker)": multi-arch image as the primary server
  distribution, same volume, PUID/PGID, env vars, ports and Unraid template as today.
- 2026-11-29: Native `voice-engine` works end to end through the dev server's mediasoup
  (automated tone test). Found and worked around a libwebrtc 0.4.2 bug (closing an
  unnegotiated probe PeerConnection breaks later decoding). Switched from `cpal` to
  WebRTC's own audio device module. Added the `libwebrtc` fixture; the port matches it.
- 2026-11-29: `mediasoup-signaling` done; matches mediasoup-client 3.26 exactly on the
  Chromium fixture. The generator now snapshots the send extended capabilities before the
  codec options are applied, since in JavaScript they share objects with the produce
  parameters and change afterwards.
- 2026-11-29: Fixture harness added (`tools/fixtures`, `tools/sdp-capture`); first fixture
  `chromium.json` from Chromium 156 and a real mediasoup 3.32.2 worker.
- 2026-11-29: `accordance-api` done; live tests pass against the local dev server (login,
  handshake, joinServer, voice join, subscription events, transports). Dev server moved to
  port 4995 because leftover Tauri test servers hold 4991.
- 2026-11-29: Toolchain done. `trpc-client` written (native and wasm32) with protocol
  tests; sdp-transform ported for `mediasoup-signaling`. Decided on audio-only probing for
  Prototype A (H264 matching moves to Prototype B).
- 2026-11-29: Added "Platforms" (Linux, Windows, macOS, web) and "Builds and releases"
  (all releases built by GitHub Actions from this repository, one matrix per platform).
- 2026-11-29: Screen sharing made a hard requirement. Prototype B now targets 1080p
  screen shares, and new Prototype C covers sending screen shares on Linux.
- 2026-11-29: Added Prototype B next steps (video display approaches and measurements).
- 2026-11-29: Plan written. Prototype A scope agreed. Rust toolchain installation started.

## Keeping this plan current

Update this file in the same change whenever any of these happen:

- a decision is made or reversed (add or edit a row in "Why this approach");
- scope changes (in or out of scope, "Done means");
- a phase starts, finishes or is blocked (Roadmap status);
- a risk materialises or is retired, or an open question is answered;
- the protocol or crate layout changes.

Always add a line to the status log and bump "Last updated".

**"Immediate next steps" is updated after every completed step, not only at the end of a
session.** Sessions can end without warning, so this list must always say exactly where
to pick up: what is in progress, what partly happened, and what comes next.
