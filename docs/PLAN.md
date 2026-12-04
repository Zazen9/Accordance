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

`v0.1.2` (`cb9d296`) is a published pre-release running on Unraid. Steps 2–4
can run in parallel. Higher resolutions wait for the packaged 1080p30
baseline. [Release record](PLAN-NOTES.md#release-v012)

**Urgent (requested 2026-12-04; released in `v0.1.5`): updates and
an About page.** Done when a released client shows its version, finds a newer
release, tells the user and installs it from inside the app. Built: version
stamping from the tag, About page, checker, in-app notice, download, checksum
and install. The AppImage replacement and relaunch worked on Omarchy, with
a Wayland shutdown crash from the outgoing build. Confirm a clean handoff
from a tagged build containing the Wayland fix and test the Windows update.
A notice that offered "Download" on Windows (release checked before its
installer was attached) is fixed, unreleased. Open: a tray notice and web
reload. See [Updates and About](#updates-and-about-urgent).

1. **Merge `linux` into `main`; confirm CI passes.** `linux` fixes `main`'s
   Clippy failures (`items after a test module` in
   `crates/accordance-api/src/http.rs`; `Theme::accent` hidden from test
   builds) and adds tag triggers (`5a5c4dc`). Local workspace, native and
   WASM Clippy pass.
2. **Unraid proxy and media routes:** NGINX is the only route to 4991, 40000
   forwards TCP+UDP, attachments refuse anonymous and legacy signed URLs.
   Record the image digest. [Checks](../CHECKLIST.md#server-and-docker)
3. **Linux and web clients vs Unraid** (disposable accounts): x64 AppImage on
   native Wayland + browser, then a client outside the LAN, then Firefox.
   [Checks](../CHECKLIST.md#web-and-linux-clients)
4. **Windows from the `v0.1.2` installer:** sign-in, chat, two-way voice,
   watching shares, sending screen and window to a browser.
   [Checks](../CHECKLIST.md#windows-x64)
5. **Windows NVENC (in progress, on `windows`, not pushed):**
   built and synthetic-tested on the RTX 3070 Ti laptop; CI and installer
   jobs now fetch FFmpeg. Next: a real share to a browser with
   `ACCORDANCE_DEBUG_ENCODE=1` (expect `h264_nvenc, CUDA scaling`), then CI on
   the branch, then the fallback on a PC without NVIDIA.
   [Record](PLAN-NOTES.md#windows-nvenc)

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
3. **Ring to join.** From a voice channel, ring a member: their clients ring
   with a sound and an Accept/Decline prompt; Accept joins that channel.
   Needs a server event, rate limits and a timeout; respect deafen and do
   not disturb.
4. **Activity under the name: game or music.** Show "Playing <game>" or
   "Listening to <title> · <artist>" under a member's name in Server members
   and on voice tiles. Desktop only detects (opt-in, separate switches):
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
6. **Commander (voice).** A moderator or owner marks one voice-channel member
   as "Commander" (replaces the earlier "priority speaker" idea). While the
   Commander talks, every other member's playback is ducked client-side so
   orders are heard over the group; volume returns when they stop. Needs a
   permission, a per-room server field and event (one Commander per room,
   cleared on leave or channel change), a badge on the tile and roster, and a
   duck in the receive path (bounded, no media-path change). Open: duck depth
   and release time, and whether the Commander can also be self-picked.
7. **Per-member volume (built, untested live).** Right-click a member in
   the voice roster or on a voice tile: a step slider, 0–200 % on desktop
   (libwebrtc playout gain through a `vendor/webrtc-sys` patch) and 0–100 %
   on the web (audio element volume; boosting would need a Web Audio path),
   saved per server on this device. Voices only, not share audio.
   [Record](PLAN-NOTES.md#per-member-volume)
8. **Compressor.** Evens out loud and quiet voices. Open: on the
   microphone before sending (WebRTC's AGC2 and limiter in the audio
   processing module, one switch in Audio) or on playback per member.
9. **GIF picker.** Let users search a GIF provider such as GIPHY from the chat
   composer and send a selected GIF inline in a text channel or DM.
10. **Noise cancellation (RNNoise), desktop and web together** (decided
    2026-12-04). The current switch drives WebRTC's noise suppression, which
    removes steady noise only. RNNoise (`nnnoiseless` 0.5, pure-Rust BSD port
    of Xiph's library) removes keyboards, fans, traffic and background chatter
    from the microphone before sending. Desktop: a closure behind the
    `webrtc-sys` capture post-processing beside the noise gate (480-sample
    frames at 48 kHz, WebRTC's own 10 ms block). Web: the same crate built to
    a small WASM module run in an AudioWorklet before the noise gate. Not
    speech isolation: other people near the mic still come through.
11. **Appear offline.** A status choice (Online / Appear offline) by the
    member's avatar: others see them as Offline and with no activity;
    they still see themselves, marked "Invisible". Server: a per-account flag
    (a new migration, so every device agrees) that `member_statuses`
    honours for everyone but the member. Joining voice, typing and sending
    messages still show they are there, as in other chat apps.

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
  timestamps, day separators, member sidebar with presence. The plain-text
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
  webcam, Spotify server music, profile links (Steam first). (The priority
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
- 2026-12-04: Planned, at the user's request: a voice "Commander" (item 6 in
  Requested features) that a moderator or owner selects and who ducks the
  rest of the room while talking. Nothing built.
- 2026-12-04: Released the updater and About page in `v0.1.5`: tag
  versions for client and server, GitHub check every 6 h, notice with Update
  now, Later and Skip, SHA-256-checked install for the Windows installer and
  AppImage. Replaced and relaunched the AppImage on Omarchy. Clean shutdown
  of the outgoing AppImage and the Windows update are pending.
  [Record](PLAN-NOTES.md#updates-and-about)
Older: [PLAN-NOTES](PLAN-NOTES.md#earlier-status).
