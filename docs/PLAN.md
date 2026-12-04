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
| Windows x64 | Unsigned NSIS installer in `v0.1.2`; joins voice on Win 11; tray scripted checks pass. | Two-way audio and sharing, clean-machine install, signing. |
| macOS | Supported target, not built yet. | Build, capture/permissions, packaging, signing, notarization. |
| Docker amd64/ARM64 | `v0.1.2` runs on Unraid; install/restart/upgrade/rollback rehearsed. | Unraid proxy and media checks, real clients. |
| iOS, Android, Xbox | Deferred. | [Mobile roadmap](MOBILE_ROADMAP.md). |

## Immediate next steps

`v0.1.2` (`cb9d296`) is a published pre-release running on Unraid. Steps 2–4
can run in parallel. Higher resolutions wait for the packaged 1080p30
baseline. [Release record](PLAN-NOTES.md#release-v012)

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
  build only the `app` package, software H.264 (OpenH264) first, measure
  before adding Media Foundation or NVENC.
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
  `crt-static` setting (a `RUSTFLAGS` env var would override it). Server
  builds need `PYTHON` pointing at a Python with pip (mediasoup worker).
  Signing secrets stay in Actions. Docker labels and server-reported version
  must match the tag.

## Built client features

- **Chat:** channels, DMs, live history, attachments (preview, delete), local
  timestamps, day separators, member sidebar with presence. Plain-text
  composer.
- **Settings:** personal Profile, Appearance (nine themes incl. System),
  Audio. Server pages (Overview, Channels, Roles, Invites, Moderation, Emojis,
  Storage) filtered by permission.
- **Saved servers:** desktop keeps one active connection, stores sign-ins in
  the OS credential store, asks before switching mid-call. Web needs a
  cross-origin policy first.
- **Voice and sharing:** mute, deafen, device choice, noise gate. Web uses the
  browser picker. Blitz: share selection, full screen, collapse, audio from
  the selected share only. Linux can share system sound excluding Accordance.

## Deferred product work

- **Client parity:** server already supports edits, reactions, pins, threads,
  search, mentions, typing, unreads; client lacks them, plus link previews and
  workspace shortcuts to Appearance, audio devices and share quality. Also:
  priority speaker (one moderator-assigned member per room, others ducked),
  webcam, Spotify server music, profile links (Steam first).
- **Link safety:** leaving prompt with disguised-link warnings and per-user
  trusted domains, server allow/block list, optional local threat feeds.
- **Server extensions:** build features in the server first; WASM plugin host
  only for a concrete use case. Metrics, in-app update checks and more
  restart-only settings UI deferred.

## Open questions

From the 2026-12-02 review; an answer becomes a decision.

1. Next stretch: chat catching up to the server, or 1440p60 and more desktop
   platforms?
2. Keep password-protected servers? (Server asks; client refuses.)
3. Link safety: prompt and admin list only, or also threat feeds?
4. TOTP in the first Rust release or later?
5. Linux share audio: keep "everything except Accordance", or one app?

## Status log

- 2026-12-04: Released `v0.1.2` (`cb9d296`) as pre-release: x64/ARM64
  AppImages, Windows installer, website ZIP; checksums verify. Docker runs on
  Unraid; recovery rehearsed. `main` CI fails Clippy (fixed on `linux`).
  [Record](PLAN-NOTES.md#release-v012)
- 2026-12-04: Doc sweep: checks only in `CHECKLIST.md`, defects only in
  `CLEANUP.md`; added `tools/docs/check_links.py`. Later condensed all
  directive docs for context size.
- 2026-12-04: `v*` tags start Docker, AppImage and Windows workflows. Website
  packaging is manual but attaches its ZIP when run on a tag.
- 2026-12-04: Member roster moved to a right sidebar with authenticated
  presence (5-min idle, per-session input). Builds and server presence test
  pass; packaged two-account check open.
- 2026-12-04: Linux encoder follows GPU vendor (display GPU first, libx264
  last). Synthetic NVENC matched VA-API at 33 ms median; real shares pending.
  [Record](PLAN-NOTES.md#screen-share-motion-latency)
- 2026-12-04: 67 ms rate buffer cut synthetic median link delay 181 → 34 ms.
  Shares get an accent frame. Real shares pending.

Older: [PLAN-NOTES](PLAN-NOTES.md#earlier-status).
