# Accordance in Rust

Last updated 2026-12-04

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
| Web | WASM served by the server/Docker. Local chat, voice, sharing passed. | Deployed HTTPS/WSS; two-way media across browsers and networks. |
| Linux x64/ARM64 | Blitz AppImage in `v0.1.2`. H.264 per GPU: NVENC (NVIDIA), VA-API (AMD/Intel), libx264 fallback. | Packaged voice and sharing, native Wayland close/restore, ARM64 run. |
| Windows x64 | Unsigned NSIS installer in `v0.1.2`; joins voice on Win 11; tray scripted checks pass. Screen shares: NVENC through FFmpeg (`nvenc` feature, on `windows`), libwebrtc software H.264 otherwise. | Two-way audio and sharing, NVENC on a real share, clean-machine install, signing. |
| macOS | Supported target, not built yet. | Build, capture/permissions, packaging, signing, notarization. |
| Docker amd64/ARM64 | `v0.1.2` runs on Unraid; install/restart/upgrade/rollback rehearsed. | Unraid proxy and media checks, real clients. |
| iOS, Android, Xbox | Deferred. | [Mobile roadmap](MOBILE_ROADMAP.md). |

## Immediate next steps

**Handover (2026-12-04, end of session).** Work is on `dev`, 8 commits ahead
of `origin/dev`, **not pushed**; nothing since `v0.1.6` is released.
`v0.1.6` (`c8e418d`) is the latest pre-release; `main` CI is green, `linux`
is merged and Windows NVENC ships in the installer. None of the items below
has been heard or seen in a running client: every one needs a live check.

**RNNoise and microphone dynamics:** browser RNNoise runs in a 48 kHz
AudioWorklet before the compressor, expander and noise gate. The compressor
and expander process outgoing microphone audio on desktop and web. Live
call checks are pending. [Record](PLAN-NOTES.md#microphone-dynamics-and-soundboard-management)

**Merged into `dev`, unchecked live:** the voice Commander (Requested
features 6), migration 0046. Needs the CHECKLIST call check on desktop and
web. [Record](PLAN-NOTES.md#commander)

**Current operator report:** v0.2.0 is running successfully in Docker and
the Windows microphone dropout is resolved. Windows microphone quality,
the deployment's restore rehearsal and packaged video streaming still
need confirmation. [Record](PLAN-NOTES.md#v020-operator-status)

**Built this session, unchecked live:** the update notice waits for the
platform's files ([Updates](PLAN-NOTES.md#updates-and-about)); Escape closes
Settings and dialogs; device pickers in Settings → Audio; per-member volume
by right-click ([Record](PLAN-NOTES.md#per-member-volume)); screen shares
sized to the frame (no side bars); left sidebar 250 px.

## Next distribution task

Try listing Accordance in both NAS app catalogs. First verify a fresh install
and a backup and upgrade on each platform with disposable data.

- [ ] **Unraid Community Apps.** Use the existing Docker XML. Add a root
  MIT license file and `ca_profile.xml` with project and support metadata,
  make the template available from the public submission branch, then use
  Validate and Scan in the submission portal. [Submission requirements](https://ca.unraid.net/submit/help)
- [ ] **TrueNAS Apps.** Open a forum feature request. If invited to contribute,
  adapt the Custom App YAML into a community-train app, with install
  questions, metadata, and render tests. Follow the catalog maintainers'
  instructions for the pull request. [Request process](https://apps.truenas.com/getting-started/contributing-to-apps/) · [Catalog contribution guide](https://github.com/truenas/apps/blob/master/CONTRIBUTIONS.md)

**Other release work, in order:**

1. Push `dev`, let CI build Windows (first Windows build of both
   `vendor/webrtc-sys` patches), and tag a pre-release for live checks:
   AppImage-to-AppImage update with the Wayland fix, the Windows update.
2. Live checks for browser RNNoise, desktop and browser microphone dynamics, and the voice soundboard.
3. Address the remaining high-priority items in [CLEANUP](../CLEANUP.md). The pre-upgrade snapshot fix passed [migration and recovery tests](PLAN-NOTES.md#pre-upgrade-snapshots-and-recovery).
4. Appear offline (item 11), then music, then game activity (item 4).
5. Live checks: Unraid routes, Linux/web/Windows clients, the packaged
   1080p30 baseline. [Server](../CHECKLIST.md#server-and-docker),
   [clients](../CHECKLIST.md#web-and-linux-clients),
   [Windows](../CHECKLIST.md#windows-x64)
6. Windows NVENC on a real share (`ACCORDANCE_DEBUG_ENCODE=1`, expect
   `h264_nvenc, CUDA scaling`) and the fallback without NVIDIA.
   [Record](PLAN-NOTES.md#windows-nvenc)

**Urgent updater status:** released in `v0.1.5`. Open: a clean
AppImage handoff from a build with the Wayland fix, the Windows update, a
tray notice and web reload. See [Updates and About](#updates-and-about-urgent).

Close CLEANUP's High items before promoting out of pre-release.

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

## Updates and About (urgent)

Requested 2026-12-04; replaces "in-app update checks deferred". The checker
contacts GitHub Releases, an outside service the user asked for; give it a
setting to turn it off.

- **About page** (Settings): client version and commit (from the build),
  connected server's version, platform and build (AppImage, installer, web),
  licences (FFmpeg LGPL on Windows), links to Releases.
- **Checker and notifier:** at launch and every few hours, read the latest
  release from GitHub's API (pre-releases only if opted in); compare
  versions; show a notice in the app and in the tray, once per version, with
  "Update now", "Later" and "Skip this version".
- **Updater:** download the release asset and its `SHA256SUMS`, verify, then
  Windows: run the installer silently and restart (the installer already
  waits for the app to quit); Linux AppImage: replace `$APPIMAGE` next to
  itself and relaunch; web: reload when the server reports a newer bundle.
  Never update during a call without asking. Unsigned installers mean the
  checksum comes from the same release; signing (open) closes that gap.
- **Server version:** the About page also tells the admin when the server is
  older than the client expects; the server is updated by its Docker image.

Built so far: `crates/app/src/update.rs` and `version.rs`; the About page and
update settings in Settings → About; installer `/RELAUNCH`. Release workflows
pass the tag as `ACCORDANCE_VERSION`; other builds say "Development build" and
never check. [Record](PLAN-NOTES.md#updates-and-about)

## Requested features (2026-12-04)

The order of remaining work after the urgent updater is open.

1. **Screen-share bitrate from size and frame rate.** Auto scales the
   ceiling from the existing 6 Mb/s at 1080p30. Manual overrides retain the
   existing presets. Calibrate for readable text and fast motion with
   `motion_latency` and real shares. [Record](PLAN-NOTES.md#automatic-screen-share-bitrate)
2. **Notifications and sound.** Text channels and DMs have unread badges and
   per-chat mutes. Native Linux and Windows DM alerts have a notification
   cooldown setting. Confirm live alerts, add mention and browser alerts, and
   add a sound toggle and picker. [Record](PLAN-NOTES.md#chat-unread-counts-and-notification-cooldown)
3. **Ring to join (built, untested live).** From a voice channel, ring a
   signed-in member. Their clients ring and show Accept or Decline. Accept
   uses the normal channel join. The prompt expires after 24 seconds. The
   server checks channel access and limits rings. Deafen and Appear Offline
   suppress incoming rings. [Record](PLAN-NOTES.md#voice-call-invites)
4. **Activity under the name: game or music.** Show "Playing <game>" or
   "Listening to <title> · <artist>" under a member's name in Server members
   and on voice tiles. A game takes priority when both are playing. Desktop
   only detects when Dynamic is selected:
   games from process names against a game list or Steam's running app id;
   music from the OS media session (Linux MPRIS over D-Bus, Windows
   GlobalSystemMediaTransportControls), so Spotify, browsers and players
   work with no outside service. Sent to the server, held in memory, cleared
   on exit or disconnect. Wire: `users.memberPresence` answers a map of
   status strings that the TypeScript client reads, so activities need a new
   route or an optional field, not a changed answer.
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
9. **GIF picker.** Let users search a GIF provider such as GIPHY from the chat
   composer and send a selected GIF inline in a text channel or DM. Tenor's
   API is gone. GIPHY's terms require calls and media to go from the client
   (no server proxy or caching) and "Powered By GIPHY", so it must be an
   admin opt-in. Desktop MP4 playback in Blitz passed a spike
   (`tools/blitz-mp4`). [Record](PLAN-NOTES.md#gif-picker-research-and-blitz-mp4-spike)
10. **Noise cancellation (RNNoise), desktop and web together** (decided
    2026-12-04). **Desktop built, untested live:** `nnnoiseless` runs in
    WebRTC's capture processor before the noise gate, switched live by the
    renamed "Noise cancellation" switch (which also keeps WebRTC's
    suppression, from the next join). **Browser built, untested live:** the same crate runs
    as a WASM module in an AudioWorklet before the gate. Not speech isolation:
    voices near the mic still come through.
    [Record](PLAN-NOTES.md#rnnoise-noise-cancellation)
11. **Appear offline.** A status choice (Online / Appear offline) by the
    member's avatar: others see them as Offline and with no activity;
    they still see themselves, marked "Invisible". Server: a per-account flag
    (a new migration, so every device agrees) that `member_statuses`
    honours for everyone but the member. Joining voice, typing and sending
    messages still show they are there, as in other chat apps.
12. **Voice soundboard (built, untested live).** The call controls list the
    server's soundboard. Roles with Manage soundboard can add, replace and
    remove short WAV clips in Settings. A room can play one clip at a time.
    Playback requires permission to speak. Deafen silences clips from other
    members. Your own clip is previewed locally once, including while deafened.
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
  Unraid template, optional uploads volume, `/healthz`, the 45 SQL
  migrations, `tools/fixtures/migration-ledger.json` and the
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
- **Settings:** personal Profile, Appearance (nine themes incl. System),
  Audio. Server pages (Overview, Channels, Roles, Invites, Moderation, Emojis,
  Storage) filtered by permission. Escape closes Settings, or first any dialog
  opened over it (`crates/app/src/escape.rs`). Audio also picks the
  microphone and speakers, from the list the voice controls load.
- **Saved servers:** desktop keeps one active connection, stores sign-ins in
  the OS credential store, asks before switching mid-call. Web needs a
  cross-origin policy first.
- **Voice and sharing:** mute, deafen, device choice, noise gate. Web uses the
  browser picker. Blitz: share selection, full screen, collapse, audio from
  the selected share only. Linux can share system sound excluding Accordance.

## Deferred product work

- **Client parity:** server already supports edits, pins, threads,
  search, mentions, typing; client lacks them, plus link previews and
  workspace shortcuts to Appearance, audio devices and share quality. Also:
  Spotify server music and profile links (Steam first). (The priority
  speaker is now the Commander in Requested features.)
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

- 2026-12-04: GIF picker research: Tenor's API is gone, and GIPHY's terms
  forbid proxying or caching, so the client calls GIPHY directly. Spike
  `tools/blitz-mp4` played looping H.264 MP4s in Blitz with FFmpeg: 4
  clips at 30 fps for 27 % of one core, with flat memory. Linux only so far.
  [Record](PLAN-NOTES.md#gif-picker-research-and-blitz-mp4-spike)
- 2026-12-04: Built RNNoise noise cancellation on the desktop (renamed
  switch, applies live): removes low rumble almost entirely in a synthetic
  test, keeps about 60 % of plain white noise. Not heard on a real
  microphone yet; web half next. Compressor decided: on playback.
  [Record](PLAN-NOTES.md#rnnoise-noise-cancellation)
- 2026-12-04: Screen shares no longer sit in a wider black box: the Blitz
  canvas takes the frame's shape, and the web `<video>` sizes itself (the
  sender never padded). Unchecked live. Voice isolation is wired through on
  both clients but is WebRTC's stationary noise suppression (fans, hiss),
  not speech isolation; it also applies only from the next join. An ML
  denoiser is Requested features item 10, waiting for a decision.
- 2026-12-04: Built per-member volume: right-click a member in voice for a
  0–200 % slider (0–100 % on the web), saved per server. Needs a live check
  that the gain is heard, especially above 100 %.
  [Record](PLAN-NOTES.md#per-member-volume)
- 2026-12-04: Settings → Audio picks the microphone and speakers. Planned,
  at the user's request: per-member volume and a compressor (Requested
  features 7–8). A Windows mic that went fuzzy and cut out is in CLEANUP,
  waiting for a log.
- 2026-12-04: Fixed the Windows update notice offering "Download" instead of
  "Update now": it checked in the 17 minutes before the installer reached
  `v0.1.6`. Automatic checks now wait for this platform's files, retrying
  every 5 min for an hour. Escape now closes Settings and the newest open
  dialog (window-wide, since Blitz only focuses text fields). Neither run in a
  release yet. [Record](PLAN-NOTES.md#updates-and-about)
Older: [PLAN-NOTES](PLAN-NOTES.md#earlier-status).
