# Accordance in Rust

Last updated 2026-12-24

Goal, next steps, decisions. Checks: [CHECKLIST.md](../CHECKLIST.md).
Defects: [CLEANUP.md](../CLEANUP.md). Evidence: [PLAN-NOTES.md](PLAN-NOTES.md).

## Goal

Self-hosted chat and voice with one Rust Dioxus client for web and desktop:
browser WebRTC on web, native libwebrtc on desktop. Server: axum, Tokio,
SQLite, mediasoup. Docker is the primary server distribution; standalone
binaries are extra.

Screen share: readable **1080p30** is the default and minimum, then
**1440p60**, then **4K30**. Keep Windows and macOS viable while finishing
Linux and web. The Rust checkout, wire fixtures and existing Rust data
volumes are the release baseline; build, release and recovery must work
without the TypeScript project.

## Platforms

| Target | State | Still needed |
| --- | --- | --- |
| Web | WASM served by the server/Docker. Local chat, voice, sharing passed. | Packaged cross-browser calls and shares, including Firefox. |
| Linux x64/ARM64 | Blitz AppImage. H.264 per GPU: NVENC (NVIDIA), VA-API (AMD/Intel), libx264 fallback. | Packaged voice and sharing, native Wayland close/restore, ARM64 run. |
| Windows x64 | Unsigned NSIS installer; Windows 11 calls are in use. Screen shares: NVENC through FFmpeg (`nvenc` feature, on `windows`), libwebrtc software H.264 otherwise. | Mic quality, intermittent crash diagnosis, real NVENC and fallback shares, live updater, signing. |
| macOS | Supported target, not built yet. | Build, capture/permissions, packaging, signing, notarization. |
| Docker amd64/ARM64 | Operator reports v0.2.0 in use, including calls across networks. An earlier Unraid upgrade and rollback was rehearsed. | Isolated Appdata and Storage restore on the current deployment, plus remaining proxy and deployment checks. |
| iOS, Android, Xbox | Deferred. | [Mobile roadmap](MOBILE_ROADMAP.md). |

## Immediate next steps

1. **Restore the current Docker deployment into fresh volumes.** Recover
   Appdata and Storage together, then verify sign-in, chat history and an
   attachment after a restart. The SQLite snapshot and recovery test passed.
   [Server checklist](../CHECKLIST.md#server-and-docker)
2. **Run packaged release candidates on Windows and the affected device.**
   Check mic quality, repeated voice rejoins, screen-share restarts, NVENC
   and its fallback, and update from both UI entry points. Capture fault
   details on the device if it crashes again. Repeat the shared media checks
   on Linux and web. [Windows checklist](../CHECKLIST.md#windows-x64)
3. **Verify mentions on desktop and web.** Check suggestions, recipient
   highlighting, mutes, cooldown and opt-in browser alerts.
   [Mention checklist](../CHECKLIST.md#web-and-linux-clients)

**Private mic test:** built for desktop and web in Settings → Audio.
Real-device and in-call privacy checks remain open. Message search and pins
are built for desktop and web. Live checks remain open in the
[client checklist](../CHECKLIST.md#web-and-linux-clients).

Settings → Audio also offers push-to-talk with F8 or F9 while the app
has focus. The selection applies on the next voice join.

**In progress (2026-12-13):** Windows update shutdown hardening is built,
compiled and committed; next, a release candidate exercising the
[update checks](../CHECKLIST.md#updates) on Windows, including an update
from the previous release.

**In progress (2026-12-15):** "Enhanced voice isolation" (GigaEdge Enhance,
our own Rust engine) is built into the desktop microphone chain, on by
default and committed on `dev`. Next: compare it with RNNoise in a live call by
switching it in Settings → Audio ([checks](../CHECKLIST.md)), and check CPU
on an x86 machine. If it wins, plan the browser half; otherwise default it off.
Proposed, not decided: a [gentler gate](PLAN-NOTES.md#enhanced-voice-isolation)
when isolation is on.

**In progress (2026-12-15):** echo cancellation reported not working in
ordinary calls on Linux. Fixed and committed on `dev`: about two seconds of echo
[after every unmute](PLAN-NOTES.md#echo-in-every-call), echo after
[sharing sound](PLAN-NOTES.md#echo-cancellation-and-shared-sound), echo of
soundboard clips, echo when someone rejoins, and speakers up to 1 s late. The report
was "all the time", so this may not be all of it. Next: run a new build on the
Linux machine that echoes, on speakers ([check](../CHECKLIST.md)). If it still
echoes, look at its output delay first. The remaining gap is in
[CLEANUP](../CLEANUP.md#voice-and-sharing). The Windows half is unbuilt.

The operator reports that the v0.2.0 Windows microphone dropout is resolved.
Close any High items in [CLEANUP](../CLEANUP.md) before promotion.
[Operator report](PLAN-NOTES.md#v020-operator-status)

## Next distribution task

Try listing Accordance in both NAS app catalogs. First verify a fresh install
and a backup and upgrade on each platform with disposable data.

- [ ] **Unraid Community Apps.** Use the existing Docker XML. Keep the root
  GPLv3 license file and add `ca_profile.xml` with project and support metadata,
  make the template available from the public submission branch, then use
  Validate and Scan in the submission portal. [Submission requirements](https://ca.unraid.net/submit/help)
- [ ] **TrueNAS Apps.** Open a forum feature request. If invited to contribute,
  adapt the Custom App YAML into a community-train app, with install
  questions, metadata, and render tests. Follow the catalog maintainers'
  instructions for the pull request. [Request process](https://apps.truenas.com/getting-started/contributing-to-apps/) · [Catalog contribution guide](https://github.com/truenas/apps/blob/master/CONTRIBUTIONS.md)

## Screen-share performance follow-up

1. Packaged 1080p30 baseline: per-stage source/OS/hardware/codec/resolution/
   fps, drops, latency, CPU, memory, repeated join/leave and share cycles.
   Rerun the mounted-tile memory comparison; check A/V sync with flash/beep.
2. Confirm the motion-latency change on real shares, on Intel VA-API and with
   `ACCORDANCE_SCREEN_GPU=nvidia` (`ACCORDANCE_DEBUG_ENCODE=1` shows the
   encoder). Check the AppImage FFmpeg has NVENC and `scale_cuda`, and bundled
   `libva` works on CachyOS. [Record](PLAN-NOTES.md#screen-share-motion-latency)
3. Measure 1440p60 on the Radeon 780M, then 4K30. GPU-resident frames or
   hardware decode only if measurements justify them.

## Updates and About

Settings → About shows the app version, commit, build and connected server
version. Desktop checks GitHub Releases unless disabled. It offers an
in-app notice after the platform files arrive, verifies the asset checksum
and relaunches through the Windows installer or Linux AppImage. Desktop
uses a per-user single-instance lock, and all update entry points confirm
before ending a call.

Live checks remain for Windows and AppImage handoff, tray notices and web
bundle reload. Windows installer signing and independent update
verification remain open.
[Update checklist](../CHECKLIST.md#updates)
[Implementation notes](PLAN-NOTES.md#single-desktop-instance-and-windows-updates)

## Requested features (2026-12-04)

The immediate steps above set the current order. Items here include
implemented work that still needs acceptance checks.

1. **Screen-share bitrate from size and frame rate.** Auto scales the
   ceiling from the existing 6 Mb/s at 1080p30. Manual overrides retain the
   existing presets. Calibrate for readable text and fast motion with
   `motion_latency` and real shares. [Record](PLAN-NOTES.md#automatic-screen-share-bitrate)
2. **Notifications and sound.** Built: unread badges, per-chat mutes,
   desktop DM and user-mention alerts, and opt-in browser DM and mention
   alerts. In the composer, type `@` to pick a uniquely named member.
   Verify on packaged desktop and deployed web. Sound toggle and picker
   remain open. [Record](PLAN-NOTES.md#user-mentions-and-browser-notifications)
3. **Ring to join (built, untested live).** From a voice channel, ring a
   signed-in member. Their clients ring and show Accept or Decline. Accept
   uses the normal channel join. The prompt expires after 24 seconds. The
   server checks channel access and limits rings. Deafen and Appear Offline
   suppress incoming rings. [Record](PLAN-NOTES.md#voice-call-invites)
4. **Activity under the name: game or music.** Desktop detection is
   implemented for Dynamic presence, including Steam and OS media sessions.
   Verify launch, exit and remote member-list display on Windows and Linux.
   [Record](PLAN-NOTES.md#windows-steam-activity-fallback)
5. **Full profiles with top 5 games.** Profile page with avatar, banner, bio
   and links, plus the five most-played games. Source to decide: playtime
   recorded from game status (no outside service) or the Steam Web API
   (outside service, API key, member opt-in; see Open questions).
6. **Commander (voice). Built, untested live.** A
   member with the new `SET_COMMANDER` permission (owners; migration 0046
   grants it to roles that can Move members) clicks the crown at the top
   left of a voice tile. One Commander per room, set and cleared under the
   room lock; clicking the Commander's crown clears it, another's switches
   it; leaving clears it. Everyone sees the Commander's crown in gold; only
   those who may pick see the outlined ones. While the Commander speaks,
   each other client plays every other voice at 30 % (about -10 dB), back to
   normal after the speaking hold (about 240 ms). Decided: picked by
   moderators only, not self-picked. [Record](PLAN-NOTES.md#commander)
7. **Per-member volume (built, untested live).** Each other member's voice
   card has a 0–150% listening slider and mute button. The right-click menu
   shares the same setting. Gains are saved per server on this device and
   apply to voice audio. [Record](PLAN-NOTES.md#per-member-volume)
8. **Microphone compressor and expander (built, untested live).** Changes
   apply on the next join. The compressor reduces loud microphone peaks and
   the expander attenuates quiet background sound before transmission.
9. **GIF playback and picker.** Start with pasted or uploaded GIF files.
   Play three times when the animation first comes into view for each
   viewer, then freeze on the last frame and offer **Replay**. Scrolling
   back to the message does not reset playback. Extend the player to
   direct GIF links through the existing opt-in media proxy. Later, let
   users search a GIF provider such as GIPHY from the composer. Tenor's
   API is gone. GIPHY's terms require calls and media to go from the client
   (no server proxy or caching) and "Powered By GIPHY", so it must be an
   admin opt-in. Desktop MP4 playback in Blitz passed a spike
   (`tools/blitz-mp4`). [Record](PLAN-NOTES.md#gif-picker-research-and-blitz-mp4-spike)
10. **Noise cancellation (RNNoise), desktop and web together** (decided
    2026-12-04). **Desktop built, untested live:** `nnnoiseless` runs in
    WebRTC's capture processor before the gate and follows the "Noise
    cancellation" switch live. **Browser built, untested live:** the same
    crate runs in an AudioWorklet, with browser suppression as a fallback
    when RNNoise is unavailable. The speech-aware gate is on by default
    (2026-12-13); with the level gate also on, both must open. Voices near
    the mic still come through. [Gate tuning](PLAN-NOTES.md#speech-aware-gate-tuning)
    [Record](PLAN-NOTES.md#rnnoise-noise-cancellation)
    Native capture now adapts WebRTC's 16 and 32 kHz blocks for RNNoise
    and the speech-aware gate. [Capture-rate probe](PLAN-NOTES.md#native-microphone-capture-rates)
    **Enhanced voice isolation, desktop, built, untested live** (decided
    2026-12-15, instead of DeepFilterNet3): `crates/rustyedge-ultra` cleans
    the voice and the speech-aware gate handles the pauses. RNNoise
    suppresses noise on the web and on desktop when enhanced isolation is
    off. Silero detects speech on both platforms, with RNNoise covering
    startup and invalid scores (2026-12-20). Live microphone checks remain
    open. [Silero integration](PLAN-NOTES.md#shared-silero-speech-gate) [Record](PLAN-NOTES.md#enhanced-voice-isolation)
    [DeepFilterNet trial](PLAN-NOTES.md#deepfilternet-desktop-trial)
11. **Appear offline.** Implemented as an account presence mode. Verify
    cross-device visibility and ring suppression on the packaged clients.
12. **Voice soundboard (built, untested live).** The call controls list the
    server's soundboard. Roles with Manage soundboard can add, replace and
    remove short WAV clips in Settings. A room can play one clip at a time.
    Playback requires permission to speak. Deafen silences clips from other
    members. **Members should hear their own soundboard clips** locally
    exactly once, even while deafened. Verify in a live call on desktop
    and web that both the member who plays the clip and a second listener
    hear it.
13. **Collapsible sidebar sections.** Let members collapse and expand the
    Direct Messages, Text Channels, and Voice Channels lists from their
    headers.
14. **Vertical call layout.** Add a layout with chat below the stream or
    voice tiles.
15. **Chat autoscroll (built, pending live verification).** Follow the
    latest message in text channels and DMs while at the bottom. Hold the
    reader's place while scrolled up and resume following when they return
    to the bottom. [Record](PLAN-NOTES.md#chat-follows-new-messages-at-the-bottom)
16. **Portrait menu layouts.** Detect when the app viewport is taller than
    it is wide and adapt menu layout and placement so controls remain
    accessible.
17. **Webcam calls with a private preview.** The camera button opens a
    confirmation dialog with a camera picker and a live preview that only
    the local user can see. Let the user switch cameras and verify the frame
    before clicking **Turn on camera**. Create the outgoing camera stream
    only after explicit confirmation. Without permission or a working
    preview, show an error and keep sending disabled. Cancel, Escape, or
    leaving the call releases the preview camera. Once sending, show the
    feed in the participant card and provide a **Turn off camera** action
    that releases capture. Prove the local preview and send boundary on
    desktop and web before wiring up the full call flow.
18. **Private mic test.** In Settings → Audio, record up to five seconds
    and play back raw mic audio and the same clip with the selected
    processing. Keep the recording local and release it when the test
    closes. Verify that it uses the selected input and that playback
    stays private during a call.
19. **Push-to-talk.** Add an optional hold-to-speak binding. Keep the mic
    closed until the key is held, and close it on release, focus loss
    where key-up cannot be captured, or leaving the call.
20. **Message search and pins.** Expose the existing server routes in the
    desktop and web clients. Let users search chat history, jump to a
    result, and open pinned messages. Keep pinning and unpinning subject
    to channel permissions.

## Decisions

- **Signaling:** keep tRPC-compatible JSON and mediasoup SDP behavior,
  including absent vs empty fields; check the Chromium and libwebrtc fixtures
  before changing it. Use a separate short-lived capability-probe factory and
  one native factory per voice session; reusing either breaks decoding or mic
  rejoin.
- **Media:** browser frames stay in browser APIs, desktop frames in native
  capture/display. Bounded queues, current frame for display, respect stride,
  release producers/consumers/tasks on stop. Share audio is the timing
  reference. Adapt bitrate first, then fps or resolution. Drop stale frames;
  never change playback speed.
- **Desktop renderer:** Blitz (`--no-default-features --features native`) on
  Linux and Windows; the WebView2 `desktop` build can't play shares. Windows:
  build only the `app` package. Screen shares use NVENC through FFmpeg's
  DLLs, loaded at run time (libwebrtc links its own partial FFmpeg under the
  same names), with libwebrtc's software H.264 when NVENC won't open. AMD/Intel
  (`h264_amf`, `h264_qsv`) later.
- **Server deployment:** web bundle at `/`. Preserve non-root PUID/PGID, the
  Unraid template, optional uploads volume, `/healthz`, the SQL migrations,
  `tools/fixtures/migration-ledger.json` and the
  `/home/bun/.config/accordance` volume path. In-process replacement of a dead
  mediasoup worker is planned (clients rejoin); container restart is the
  fallback.
- **Network and privacy:** HTTPS/WSS via the operator's reverse proxy. Trust
  forwarded headers only from configured proxies; refuse public plaintext.
  Media is DTLS-SRTP per leg, so the SFU can read it; no E2EE. Announce an
  explicit public address plus optional LAN address.
  [Reverse proxy](REVERSE_PROXY.md)
- **Attachments:** every download needs a live session and access to the
  originating channel or DM. Uploads stay behind the server so no static or
  cached response bypasses the check.
- **Outside services:** no OIDC, sign-in geolocation or public-IP discovery.
  Ask before adding any external runtime dependency. Link previews and the
  media proxy are opt-in fetches of member links.
- **Builds:** GitHub Actions, locked dependencies, native runners. A `v*` tag
  runs Docker, Linux AppImage and Windows installer; website packaging is
  manual. Windows needs MSVC, Python 3.12 (`stylo`) and the repo's
  `crt-static` setting (a `RUSTFLAGS` env var would override it); the
  `nvenc` feature also needs `FFMPEG_DIR` from
  `packaging/windows/get-ffmpeg.ps1` and libclang. Server
  builds need `PYTHON` pointing at a Python with pip (mediasoup worker).
  Signing secrets stay in Actions. Docker labels and server-reported version
  must match the tag.

## Built client features

- **Chat:** channels, DMs, live history, attachments (preview, delete), local
  timestamps, day separators, member sidebar with presence. Automatic
  presence uses desktop session input where supported, with Accordance input
  as the fallback and on web. The plain-text
  composer wraps and grows to three lines. Authors can edit their own
  messages in place with pencil and save icons. The trash icon opens the
  existing delete confirmation. [Handover](PLAN-NOTES.md#inline-message-editing)
- **Settings:** personal Profile, Appearance (twelve themes incl. System),
  Audio. Server pages (Overview, Channels, Roles, Invites, Moderation, Emojis,
  Storage) filtered by permission. Escape closes Settings, or first any dialog
  opened over it (`crates/app/src/escape.rs`). Audio also picks the
  microphone and speakers, from the list the voice controls load.
- **Saved servers:** desktop keeps one active connection, stores sign-ins in
  the OS credential store, asks before switching mid-call. Web needs a
  cross-origin policy first.
- **Launch at sign-in:** packaged Linux and Windows clients register
  startup on first launch. The setting in Settings → About can disable it.
- **Voice and sharing:** mute, deafen, device choice, noise gate. Web uses the
  browser picker. Blitz: share selection, full screen, collapse, audio from
  the selected share only. Linux can share system sound excluding Accordance.

## Deferred product work

- **Client parity:** add threads, typing indicators and link previews.
  Other open items include workspace shortcuts to
  Appearance, audio devices and share quality, Spotify server music and
  profile links (Steam first).
- **Link safety:** leaving prompt with disguised-link warnings and per-user
  trusted domains, server allow/block list, optional local threat feeds.
- **Server extensions:** build features in the server first; WASM plugin host
  only for a concrete use case. Metrics and more restart-only settings UI
  deferred.

## Open questions

From the 2026-12-02 review; an answer becomes a decision.

1. Next stretch: chat catching up to the server, or 1440p60 and more desktop
   platforms?
2. Keep password-protected servers? (Server asks; client refuses.)
3. Link safety: prompt and admin list only, or also threat feeds?
4. TOTP in the first Rust release or later?
5. Linux share audio: keep "everything except Accordance", or one app?
6. Top 5 games: from playtime Accordance records, or from Steam's API?

## Status log

- 2026-12-24. Added Linux audio probe deadlines, serialized atomic
  `config.ini` replacement and graceful Unix shutdown. PID 1 passed
  active connection tests. The packaged Docker stop and restart check
  is still open. [Record](PLAN-NOTES.md#linux-audio-probes-settings-writes-and-server-shutdown)
- 2026-12-24. Native screen sharing now stops capture if publication
  fails or times out. A failed close can be retried before restarting.
  Added Linux recorder checks and a web audio CI step. The AppImage
  size experiment left release settings unchanged.
  [Record](PLAN-NOTES.md#screen-share-failures-and-client-checks)
- 2026-12-15: Fixed echo after every unmute: the microphone now stays open and
  processed while muted. Measured on Linux through a simulated speaker; no
  real call yet. Also: sharing sound on Linux no longer turns echo
  cancellation off, and Windows keeps WebRTC's canceller (not built there).
  Later that day: soundboard clips are cancelled, the speakers stay open when
  the last person leaves, and the canceller reaches 1 s of delay, up from 0.5.
  [Record](PLAN-NOTES.md#echo-in-every-call)
- 2026-12-15: Built "Enhanced voice isolation" on the desktop: our Rust
  engine for GigaEdge Enhance replaces RNNoise's audio, with a live switch.
  Offline with the speech-aware gate at 5 dB SNR: SI-SDR 13.6 vs 9.5 dB and
  first 50 ms of phrases 83 vs 55 % against RNNoise plus the gate, with
  similar noise in pauses. 10 ms more delay. Not heard on a real mic, and
  x86 speed is unmeasured.
  [Record](PLAN-NOTES.md#enhanced-voice-isolation)
- 2026-12-13: Windows updates now make sure no Accordance runs before
  copying: the app ends itself 5 s after quitting starts, and the installer
  ends a stuck updater after 15 s, asks other copies to quit, then ends
  any still running from the install folder. A second launch shows the
  running window. Built and compiled; not run on Windows.
  [Record](PLAN-NOTES.md#single-desktop-instance-and-windows-updates)
- 2026-12-13: DeepFilterNet trial, offline: DFN3 low latency beat RNNoise
  plus the gate at both noise levels (SI-SDR 17.4 vs 14.2 dB at 15 dB SNR,
  15.6 vs 11.0 at 5 dB; 7–17 dB less noise) with the same 10 ms delay, at
  about 16 % of a core and a 36 MB model. Not heard on a real mic yet.
  [Record](PLAN-NOTES.md#deepfilternet-desktop-trial)
- 2026-12-13: Speech-aware gate on by default (and once for older saved
  settings); with the level gate on too, both must open. Retuned the gate
  (0.6 to open, 0.3 to stay, 200 ms hold, 10 ms lookahead); first 50 ms of
  phrases kept 81 → 83 % at 15 dB SNR, 62 → 64 % at 5 dB. RNNoise itself now
  limits quality; next is a DeepFilterNet option on desktop, waiting for a
  decision. Offline only; not heard on a real mic.
  [Record](PLAN-NOTES.md#speech-aware-gate-tuning)
- 2026-12-04: GIF picker research: Tenor's API is gone, and GIPHY's terms
  forbid proxying or caching, so the client calls GIPHY directly. Spike
  `tools/blitz-mp4` played looping H.264 MP4s in Blitz with FFmpeg: 4
  clips at 30 fps for 27 % of one core, with flat memory. Linux only so far.
  [Record](PLAN-NOTES.md#gif-picker-research-and-blitz-mp4-spike)
Older: [PLAN-NOTES](PLAN-NOTES.md#earlier-status).
