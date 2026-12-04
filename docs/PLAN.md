# Accordance in Rust

Last updated 2026-12-04

The operating plan: goal, next steps, decisions. Acceptance checks are in
[CHECKLIST.md](../CHECKLIST.md), open defects in [CLEANUP.md](../CLEANUP.md),
measurements and session evidence in [PLAN-NOTES.md](PLAN-NOTES.md).

## Goal

Ship a self-hosted chat and voice system with one Rust-first Dioxus client for
web and desktop. Use browser-native WebRTC on the web and native libwebrtc on
desktop. The Rust server uses axum, Tokio, SQLite and mediasoup. Docker is the
primary server distribution. Standalone binaries are additional outputs.

Readable **1920×1080 at 30 fps** is the screen-share default and minimum.
Validate **2560×1440 at 60 fps** after that baseline and **4K at 30 fps** after
1440p60. Keep Windows and macOS viable while finishing the Linux and web paths.

The Rust client, wire fixtures, and existing Rust data volumes are the release
baseline. The TypeScript project is a historical behavioral reference where
needed. Normal build, release, and recovery should work from the Rust checkout.

## Platforms

| Target | Current state | Release evidence still needed |
| --- | --- | --- |
| Web | Dioxus WASM served by the Rust server or Docker image. Local browser chat, voice and sharing checks passed. | Deployed HTTPS/WSS and two-way media across browsers and networks. |
| Linux x64 and ARM64 | Blitz AppImage, released in `v0.1.2`. Each GPU uses its own H.264 encoder (NVENC on NVIDIA, VA-API on AMD and Intel), with libx264 as the fallback. | Packaged voice and sharing, native Wayland close/restore, an ARM64 desktop run. |
| Windows x64 | Unsigned NSIS installer released in `v0.1.2`. Opened on Windows 11 and joined voice. Tray passed scripted checks. | Real two-way audio and sharing, clean-machine installer, signing. |
| macOS Intel and Apple Silicon | Supported target. | First build, capture and permission checks, packaging, signing and notarization. |
| Docker amd64 and ARM64 | `v0.1.2` image serves the web client and runs on Unraid. Install, restart, upgrade and rollback were rehearsed. | Unraid proxy and media checks, real-client checks. |
| iOS, Android, Xbox | Deferred. | See [mobile roadmap](MOBILE_ROADMAP.md). |

## Immediate next steps

Release `v0.1.2` (`cb9d296`) is published as a pre-release and runs on
Unraid. Steps 2–4 test it and can run at the same time. Keep higher
resolutions behind the packaged 1080p30 baseline.
[Release record](PLAN-NOTES.md#release-v012)

1. **Merge `linux` into `main` and confirm CI passes.** `linux` fixes the
   Clippy failures on `main` (`items after a test module` in
   `crates/accordance-api/src/http.rs`, and `Theme::accent` hidden from the
   default test build) and carries the new tag triggers (`5a5c4dc`). Local
   workspace, native and WASM Clippy pass.
2. **Check the Unraid proxy and media routes.** NGINX is the only route to
   port 4991, port 40000 forwards over TCP and UDP, and attachments refuse
   anonymous requests and legacy signed URLs. Record the image digest.
   [Checks](../CHECKLIST.md#server-and-docker)
3. **Validate the Linux and web clients against Unraid.** Disposable
   accounts. The x64 AppImage on native Wayland plus a browser first, then one
   client outside the LAN, then Firefox.
   [Checks](../CHECKLIST.md#web-and-linux-clients)
4. **Validate Windows from the `v0.1.2` installer.** Sign-in, chat, two-way
   voice, watching shares, and sending a screen and a window to a browser.
   [Checks](../CHECKLIST.md#windows-x64)

Before promoting a release out of pre-release, close the High items in
[CLEANUP.md](../CLEANUP.md).

## Screen-share performance follow-up

1. Establish the packaged 1080p30 baseline: source, OS, hardware, codec,
   resolution and fps at each stage, drops, added latency, CPU, memory, and
   repeated join/leave and share cycles. Rerun the mounted-tile memory
   comparison and check A/V sync with the flash/beep source.
2. Confirm the motion-latency change on a real share, once on Intel VA-API and
   once with `ACCORDANCE_SCREEN_GPU=nvidia`. Use `ACCORDANCE_DEBUG_ENCODE=1`
   to see the encoder in use. Check that the AppImage's FFmpeg has NVENC and
   `scale_cuda`, and that bundled `libva` works on CachyOS.
   [Record](PLAN-NOTES.md#screen-share-motion-latency)
3. Measure 1440p60 on the Radeon 780M, then 4K30. Pursue GPU-resident frames
   or hardware decode only if measurements justify them.

## Decisions

- **Signaling:** keep tRPC-compatible JSON and mediasoup SDP behavior,
  including absent fields versus empty values. Check the Chromium and
  libwebrtc fixtures before changing it. Use a separate short-lived
  capability-probe factory and one native factory per voice session. Reusing
  either can break decoding or microphone rejoin.
- **Media:** keep browser frames in browser APIs and desktop frames in native
  capture and display. Bound queues, prefer the current frame for display,
  respect stride, and release producers, consumers and tasks on stop. Where a
  share has audio, use it as the timing reference. Adjust bitrate first, then
  frame rate or resolution. Drop stale frames rather than changing playback
  speed.
- **Desktop renderer:** Blitz (`--no-default-features --features native`) on
  Linux and Windows. The WebView2 `desktop` build cannot play shares in the
  app. On Windows, build only the `app` package, start with software H.264
  (OpenH264), and measure before adding Media Foundation or NVENC.
- **Server deployment:** serve the web bundle at `/`. Docker is the primary
  distribution. Preserve non-root operation and PUID/PGID, the Unraid
  template, the optional uploads volume, `/healthz`, the 45 SQL migrations,
  `tools/fixtures/migration-ledger.json` and the
  `/home/bun/.config/accordance` volume path. Replacing a dead mediasoup
  worker inside the running server is planned; clients recover by rejoining.
  Container restart is the fallback.
- **Network and privacy:** HTTPS/WSS through the operator's reverse proxy.
  Trust forwarded headers only from configured proxies and refuse public
  plaintext. Media uses DTLS-SRTP per leg, so the SFU can read forwarded
  media. End-to-end encryption is out of scope. Announce an explicit public
  address and an optional LAN address. [Reverse proxy](REVERSE_PROXY.md)
- **Attachments:** every download needs a live account session and access to
  the originating channel or DM. Keep the upload directory behind the server
  so no static or cached response bypasses the check.
- **Outside services:** no OIDC, sign-in geolocation, or public-IP discovery.
  Ask before adding any other external runtime dependency. Link previews and
  the media proxy are opt-in fetches of member-provided links.
- **Builds:** release from GitHub Actions on locked dependencies and native
  runners. A `v*` tag runs Docker, Linux AppImage and Windows installer;
  website packaging is manual. Windows needs MSVC, Python 3.12 (for `stylo`)
  and the repo's `crt-static` setting, which a `RUSTFLAGS` variable would
  replace. Server builds need `PYTHON` pointing at a Python with pip for the
  mediasoup worker. Keep signing secrets in Actions. Match Docker image labels
  and the server-reported version to the intended tag.
- **Docs:** one home per fact. This file is read every session, so keep it
  near 2,000 words with six status-log entries. History goes to git or
  `docs/archive/`.

## Built client features

- **Workspace and chat:** channels, DMs, live history, attachments with
  preview and deletion, local timestamps, day separators, a member sidebar
  with presence. The composer is plain text.
- **Settings:** Profile, Appearance and Audio are personal. Nine themes
  including System. Server pages (Overview, Channels, Roles, Invites,
  Moderation, Emojis, Storage) are filtered by permission.
- **Saved servers:** desktop keeps one active connection, stores sign-ins in
  the OS credential store, and asks before switching during a call. Web needs
  a cross-origin policy first.
- **Voice and sharing:** mute, deafen, device choice, noise gate. The web
  client uses the browser picker. Blitz offers share selection, full screen
  and collapse, with audio from the selected share only. Linux can share
  computer sound excluding Accordance.

## Deferred product work

- **Client parity:** the server already supports edits, reactions, pins,
  threads, search, mentions, typing and unreads that the client does not
  show, link previews, and a direct route from the workspace to
  Appearance, audio devices and share quality. Also priority speaker (one moderator-assigned member per room, others
  ducked while they talk), webcam, Spotify server music, and profile links
  (Steam first).
- **Link safety:** a leaving prompt with disguised-link warnings and per-user
  trusted domains, a server domain allow/block list, optional local threat
  feeds.
- **Server extensions:** build needed features in the server first. A WASM
  plugin host only for a concrete use case. Metrics, in-app update checks and
  more restart-only settings UI are deferred.

## Open questions

From the 2026-12-02 review. An answer becomes a decision above.

1. Next product stretch: the chat surface catching up to the server, or
   1440p60 and other desktop platforms?
2. Keep password-protected servers? The server asks; the client refuses.
3. Link safety: prompt and admin list only, or also downloadable threat feeds?
4. TOTP in the first Rust release, or later?
5. Linux share audio: keep "everything except Accordance", or pick one app?

## Status log

- 2026-12-04: Released `v0.1.2` (`cb9d296`) as a pre-release with x64 and
  ARM64 AppImages, the Windows installer and the website ZIP; all checksums
  verify. The Docker image runs on Unraid, and recovery was rehearsed. CI on
  `main` fails Clippy. [Record](PLAN-NOTES.md#release-v012)
- 2026-12-04: Swept the directive docs. Retired the handover, Windows guide,
  review notes and suggestions. Acceptance checks now live only in
  `CHECKLIST.md`, defects only in `CLEANUP.md`. Added
  `tools/docs/check_links.py`.
- 2026-12-04: A `v*` tag or new release starts the Docker, Linux AppImage and
  Windows installer workflows. Website packaging is manual; run on a tag, it
  still attaches its ZIP to that release.
- 2026-12-04: Moved the member roster to a right sidebar with authenticated
  presence (five-minute idle threshold, per-session input). Build checks and
  the server presence test passed. Packaged two-account check is open.
- 2026-12-04: Linux screen encoding follows the GPU vendor: NVENC on NVIDIA,
  VA-API on AMD and Intel, display GPU first, libx264 last. Synthetic NVENC
  matched VA-API at 33 ms median. Real shares pending.
  [Record](PLAN-NOTES.md#screen-share-motion-latency)
- 2026-12-04: A 67 ms rate buffer cut synthetic median link delay from 181 ms
  to 34 ms. Shares get an accent frame. Real shares pending.

Older entries: [PLAN-NOTES.md](PLAN-NOTES.md#earlier-status).

## Keeping this plan current

Update the next steps, decisions and status log in the same change that
alters them. Put measurements and session evidence in PLAN-NOTES and link to
them. When the log passes six entries, move the oldest to PLAN-NOTES "Earlier
status". Run `python3 tools/docs/check_links.py` after moving or renaming a
section.
