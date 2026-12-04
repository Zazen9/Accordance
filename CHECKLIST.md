# Accordance client MVP checklist

Last updated 2026-12-03. This checklist covers the web and Linux desktop
milestone against the Rust server in Docker and tracks the Windows x64 follow-up.
See [the plan](docs/PLAN.md) for
prototype results, open risks, and the wider platform roadmap.

## 1. Screen sharing and release packaging

**Status:** Sharing starts and stops in the browser and in the Linux desktop build
with VA-API enabled. The desktop path was checked with readable text at 1804×1080
and 59–61 fps in the separate Blitz viewer. The AppImage workflow now enables
VA-API and includes the software H.264 fallback.
Browser playback is in the call stage and passed the share lifecycle check.
A synthetic H.264 stream reached 1920×1080 at about 59 fps decoded and 56 presentation
callbacks per second in Chromium. The experimental Blitz desktop build plays remote
shares in its call stage. Packaged desktop send/receive and repeat-cycle memory
verification remain open.

- [x] Finish the Blitz go/no-go for the desktop stage. Keep the existing renderer
  as the release default pending the remaining Blitz release blockers below.
- [x] Clear the Blitz release blockers before switching the default desktop build.
  - [x] Password masking (vendored blitz-paint), and copy/cut blocked in password fields.
  - [x] Native file picker for chat attachments and the server emblem (rfd portal);
    sending a file verified in Blitz.
  - [x] Sign in and chat send without form submit events; server field sizing.
  - [x] Layout fills the window after resizes; zero-width border hairlines removed;
    lone voice tile centred; emblem renders; window remembers maximized and size.
  - [x] Window icon metadata through the packaged `.desktop` entry. Verified
    the AppImage icon and matching Blitz Wayland application ID. The packaged
    artwork uses the default in-app Chord emblem.
  - [ ] Memory growth across share cycles (see below).
- [x] Surface active screen shares in the browser workspace. Verify late join,
  stop, restart and leave with the reference backend.
- [x] Surface an active remote screen share in the experimental Blitz desktop
  workspace. Verify live playback and repeat-cycle cleanup.
- [ ] Reproduce uneven desktop motion with a timestamped share and matching flash/beep.
  Timing investigation deferred while release packaging moves forward.
  Verify that video stays live and aligned with its audio while video bitrate changes,
  and that voice remains continuous. Check bounded frame dropping and quality fallback.
  The test sender publishes both tracks with the same RTP stream ID through the
  reference SFU. On desktop loopback, seven flashes followed their beeps by
  79–146 ms. With the sender capped at 220 kb/s, three flashes were absent
  and all beeps stayed on cadence. After restoring the cap, video lag was
  180–215 ms. An isolated 220 kb/s network bottleneck also froze video before
  decode and recovery outlasted the 7 s observation window. A longer recovery
  comparison and live microphone check remain open.
- [ ] Investigate desktop receiver memory growth across share cycles and verify
  sustained readable 1080p60 in the desktop workspace. After three matched VP8
  shares, idle RSS was 513 MiB with the screen tile enabled and 180 MiB with the
  tile suppressed, from a 135 MiB baseline in both runs. Next: confirm canvas
  paints and repeat with the tile mounted and frame-driven updates suppressed.
- [ ] Ship capture and viewing in the Linux AppImage, with a software fallback
  for systems without compatible hardware encoding. The local AppImage builds
  with portal capture and bundles libx264. Live portal playback with VA-API
  disabled remains open.
- [ ] Fix the Linux AppImage build, which failed for tag `v0.1.0` on x64 and ARM64. The
  cause is unknown.
- [ ] Smoke-test the Docker image with the web bundle and AppImage on a test server.
  Start, view, stop and restart shares across web and Linux desktop. Aim for readable
  1920×1080 at 60 fps with a true 1080p60 source, and verify the readable 1080p30
  fallback. Confirm the delivered resolution and displayed frame rate on each path.
  Check browser/portal stop and leave cleanup. Record drops, added latency, CPU and
  memory.

## 2. Voice calling

**Status:** Voice channels, mute, deafen, speaking indicators, device pickers and
reconnect/rejoin are implemented. Browser and engine checks passed for parts of the
flow. Desktop UI and real-speaker checks are open.

- [ ] With two accounts on web and Linux desktop, verify two-way mic and speaker audio,
  mute and deafen, device selection, repeated join/leave, and rejoin after a drop.
  Verify the shipped web and desktop clients against the Rust server.

## 3. Text chat

**Status:** Text and voice channel chat reuse the same timeline. Channel history,
sending, live replies and an attachment were exercised in Chromium against a local
reference backend before the latest subscription startup change.

- [ ] Repeat the basic chat flow on the Docker-served web build and AppImage. Check
  history pagination, delivery between two clients, attachment upload/download, and
  continued use of text chat while connected to voice.

## 4. Server members, direct messages and automatic sign-in

**Status:** The member list and DMs work against the reference server. On
2026-12-01, two accounts in Chromium (release web bundle) checked sending, the
incoming conversation appearing live, replies both ways and history after a fresh
sign-in. Automatic sign-in works: sign in once, the app connects on launch until
Sign out. Live member list updates remain open.

- [x] Verify private message sending, live receipt, replies and history.
- [ ] Verify member list updates live when members join, leave or are renamed.
- [x] Sign in once and connect automatically on launch (no opt-in). Sign out,
  invalid-token and unreachable-server recovery verified on web. Tokens last 30 days
  and renew on each connect (reference server change, not yet committed there).
- [ ] Click through automatic sign-in and Sign out in the desktop build.

## 5. Core GUI, settings and customization

**Status:** Theme preview and persistence, microphone and speaker selection, and
screen-share resolution, frame rate and bitrate are implemented. Authorized users
have a server name/logo editor. Core GUI polish, link previews and live branding
verification remain open.

- [ ] Provide a clear route to Appearance, audio devices and share quality from the
  workspace. Reuse the existing controls and preference store.
- [ ] Verify theme switching, preview, reset and settings persistence on both
  clients. Using an account
  with Manage Settings permission, verify name/logo save and reset, live updates in
  a second client, and the server's permission boundary.
- [ ] Add link previews to channel chat and DMs. Verify safe link handling and
  readable messages when a preview is unavailable.

## 6. Windows x64 release follow-up

**Status:** The app runs on Windows 11. GitHub builds an unsigned installer, and Windows
checks pass on `main`. Sharing and the tray are built, but still need testing by people.
Work through the [Windows steps](docs/WINDOWS.md).

- [x] Build and launch the client on Windows x64, and add native CI.
- [x] Build the Screen or Window picker, capture and frame delivery.
- [ ] Confirm real shares with a browser viewer: readable 1080p30, a screen and a window,
  cancel, stop and restart.
- [ ] Verify sign-in, chat, two-way voice, repeated join/leave, and viewing a
  remote 1080p30 share against the Rust Docker server. With two people sharing,
  choose which share to watch.
- [x] Make the speaking light keep up with the microphone (confirmed by the user).
- [ ] Confirm that voice background images have no black bars.
- [x] Add the Windows tray icon: close to tray, Show and Quit (scripted test).
- [ ] Confirm that a call continues after closing the window, and the message alert.
- [x] Build an unsigned installer, locally and on GitHub.
- [x] Silent install, reinstall and uninstall on the development PC.
- [ ] Validate the installer on a clean Windows machine, including an upgrade.
- [ ] Configure release signing.
- [ ] Add the Windows download to the website and README.

## After the MVP

- Camera sharing and camera device selection. The native engine has a camera path.
- Spotify integration for music playback in servers. Check Spotify's supported playback
  model and requirements before choosing how server playback will work.
- Reactions, threads, pins, search, and broader account and moderation settings.
- System audio with shares, additional capture modes beyond the existing picker,
  quality switching, and advanced call controls.
- macOS implementation and release validation, the Rust backend rewrite
  with Docker distribution, and plugins.

## Mobile Platforms (After Desktop MVP)

### iOS/iPad
- [ ] Native iOS app using Swift/Objective-C
- [ ] WebRTC integration via AudioToolbox/VideoToolbox
- [ ] Screen capture via ReplayKit or system extension
- [ ] App Store submission and review
- [ ] iOS device testing and signing
- **Estimate**: High effort - requires native iOS development expertise
- **Approach**: WebView-based UI with native media bridge for MVP

### Android
- [ ] Native Android app using Kotlin/Java
- [ ] WebRTC integration with native media paths
- [ ] Screen capture via MediaProjection API
- [ ] Play Store submission and review
- [ ] Device fragmentation testing
- **Estimate**: Medium-High effort - can wrap web app for MVP
- **Approach**: WebView-based UI with native media bridge

### Xbox
- [ ] UWP or packaged desktop app for Windows on Xbox
- [ ] Controller navigation support
- [ ] Microsoft Store submission
- [ ] Xbox-specific UX testing
- **Estimate**: Medium - can leverage existing Windows work
- **Approach**: Windows app with controller support added

### Mobile Strategy Notes
- Current Dioxus architecture is desktop/web focused
- True native mobile apps would require significant new development
- Web client is already cross-platform compatible
- Mobile apps would need native wrappers around web UI for App Store approval
