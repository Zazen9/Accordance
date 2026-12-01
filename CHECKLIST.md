# Accordance client MVP checklist

Last updated 2026-11-30. This is the order for the first web and Linux desktop
milestone against the existing TypeScript backend in Docker. See [the plan](docs/PLAN.md)
for prototype results, open risks, and the wider platform roadmap.

## 1. Screen sharing and release packaging

**Status:** Sharing starts and stops in the browser and in the Linux desktop build
with VA-API enabled. The desktop path was checked with readable text at 1804×1080
and 59–61 fps in the separate Blitz viewer. The current AppImage workflow omits VA-API.
Browser playback is in the call stage and passed the share lifecycle check.
A synthetic H.264 stream reached 1920×1080 at about 59 fps decoded and 56 presentation
callbacks per second in Chromium. The experimental Blitz desktop build plays remote
shares in its call stage. Packaged desktop send/receive and repeat-cycle memory
verification remain open.

- [x] Finish the Blitz go/no-go for the desktop stage. Keep the existing renderer
  as the release default while password masking and native file selection are open.
- [ ] Clear the Blitz release blockers. Verify password masking, chat editing
  and attachments, and the new device and share-quality pickers before switching.
- [x] Surface active screen shares in the browser workspace. Verify late join,
  stop, restart and leave with the reference backend.
- [x] Surface an active remote screen share in the experimental Blitz desktop
  workspace. Verify live playback and repeat-cycle cleanup.
- [ ] Reproduce uneven desktop motion with a timestamped share and matching flash/beep.
  Verify that video stays live and aligned with its audio while video bitrate changes,
  and that voice remains continuous. Check bounded frame dropping and quality fallback.
- [ ] Investigate desktop receiver memory growth across share cycles and verify
  sustained readable 1080p60 in the desktop workspace.
- [ ] Ship capture and viewing in the Linux AppImage, with a software fallback
  for systems without compatible hardware encoding.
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
  Include one call with the reference React client.

## 3. Text chat

**Status:** Text and voice channel chat reuse the same timeline. Channel history,
sending, live replies and an attachment were exercised in Chromium against a local
reference backend before the latest subscription startup change.

- [ ] Repeat the basic chat flow on the Docker-served web build and AppImage. Check
  history pagination, delivery between two clients, attachment upload/download, and
  continued use of text chat while connected to voice.

## 4. Customization and settings

**Status:** Theme preview and persistence, microphone and speaker selection, and
screen-share resolution, frame rate and bitrate are implemented. Authorized users
have a server name/logo editor. Live branding saves still need verification.

- [ ] Provide a clear route to Appearance, audio devices and share quality from the
  workspace. Reuse the existing controls and preference store.
- [ ] Verify settings survive reload or restart on both clients. Using an account
  with Manage Settings permission, verify name/logo save and reset, live updates in
  a second client, and the server's permission boundary.

## After the MVP

- Camera sharing and camera device selection. The native engine has a camera path.
- Spotify integration for music playback in servers. Check Spotify's supported playback
  model and requirements before choosing how server playback will work.
- DMs, reactions, threads, pins, search, and broader account and moderation settings.
- System audio with shares, additional capture modes beyond the existing picker,
  quality switching, and advanced call controls.
- Windows and macOS implementation and release validation, the Rust backend rewrite
  with Docker distribution, and plugins.
