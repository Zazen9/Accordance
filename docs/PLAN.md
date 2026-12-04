# Accordance in Rust

Last updated 2026-12-04

Measurements and session evidence: [PLAN-NOTES.md](PLAN-NOTES.md). Procedures
stay in the platform and deployment guides. Phase history before the
2026-12-03 consolidation:

```sh
git show 01886e4ada6c0caffbaddb49b29a810df523a666:docs/PLAN.md
```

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
| Web | Dioxus WASM served by the standalone Rust server or Docker image. Local browser chat, voice and sharing checks passed. | Deployed HTTPS/WSS and two-way media across browsers and networks. |
| Linux x64 and ARM64 | Blitz AppImage with each GPU's own H.264 encoder (NVENC on NVIDIA, VA-API on AMD and Intel) and a software fallback. An x64 AppImage opened on CachyOS/Plasma XWayland. Both architectures have native build jobs. | Tagged release assets, packaged voice and sharing, native Wayland close/restore, and an ARM64 desktop run. |
| Windows x64 | Windows 11 Blitz build opened and connected to voice. Screen/window picker and send path compile. Tray and unsigned installer passed local scripted checks. | GitHub jobs, real two-way audio and screen sharing, clean-machine installer and signing. |
| macOS Intel and Apple Silicon | Supported target. | First build, capture and permission checks, packaging, signing and notarization. |
| Docker amd64 and ARM64 | Rust image serves the web client, and an Unraid deployment was reported. | Deployed image identity, release workflow validation, real-client checks, and two-volume recovery. |
| iOS, Android, Xbox | Deferred. | See [mobile roadmap](MOBILE_ROADMAP.md). |

## Immediate next steps

Start at step 1. Tagged Linux publishing (1), recovery (2), and Windows CI (4)
can run at the same time. Step 3 uses the image identified in step 2. Keep
higher resolutions behind the packaged 1080p30 baseline. Fold the unit-tested
motion-latency change and accent frame into step 3.
[Latency record](PLAN-NOTES.md#screen-share-motion-latency)

Publishing needs working GitHub credentials. Local progress that is not yet on
a tagged release: native Wayland window creation, startup purge on copied
synthetic data, shared-chat removal on packaged XWayland and Chromium, and
headless natural-size attachment previews. Still open on that work: the
Wayland one-message spacing capture, open-DM removal, copied Unraid volumes,
authenticated download through the disposable HTTPS proxy, and in-window Blitz
video playback. [Attachment record](PLAN-NOTES.md#attachment-sessions)

1. **Get a tagged Linux candidate.** Push a new `v*` tag (or create a
   release with one); **Linux AppImage** now runs on it by itself. The
   tag's commit must contain the release-upload job, the tray-icon path fix,
   the chat spacing fix, and the session-based attachment changes. `v0.1.0`
   (`52d78fc6`, run `47242428408`) predates the upload job and the icon fix.
   Local tag `v0.1.2` predates the attachment work. Both architecture jobs
   must pass the startup smoke test. Download the x64 and ARM64 AppImages
   plus `accordance-linux-SHA256SUMS` and run
   `sha256sum -c accordance-linux-SHA256SUMS`. Record the tag and hashes. If
   a bundle fails, start with its **Direct Cargo build diagnostics**. Compare
   the installed build's tag or hash, then verify the new release on native
   Wayland. The earlier x64 candidate opened on XWayland with normal spacing
   above the first message. [Handover](HANDOVER.md#linux-chat-spacing) ·
   [Publish record](PLAN-NOTES.md#linux-release-publish)

2. **Check server recovery before changing the deployment.** On disposable
   Docker volumes, rehearse fresh install, restart, upgrade, and rollback.
   Restore database, configuration, and uploads together, then verify sign-in,
   history, and attachment downloads. Resolve the empty/stale snapshot and
   `SIGTERM` findings before relying on automatic upgrade recovery. Record
   the deployed image tag and digest and the candidate under test.
   [Docker recovery guide](../website/docs/clients/docker.md) ·
   [Release findings](../CLEANUP.md#release-and-recovery)

   Attachments, including DMs and existing uploads, require a valid account
   session and access to the originating conversation on every request. On
   disposable Unraid, verify that NGINX denies anonymous requests and legacy
   signed URLs, lets an authorized browser sign in, and preserves
   authenticated video range requests. Purge cached attachment responses
   before deploying and forward protected downloads to the Rust server.

   The WebSocket sign-in deadline is 60 seconds. Next, bound connections,
   queued responses, in-flight calls, and subscriptions. On Unraid, verify
   that the NGINX HTTPS proxy is the only route to HTTP port 4991 and scope
   trusted proxies to the actual proxy. Verify NGINX Stream forwarding on
   port 40000 over TCP and UDP separately, then scan the deployed image by
   digest.

3. **Validate the packaged clients against that Rust image.** Use disposable
   accounts. Start with Linux x64 on native Wayland and a browser: sign in,
   chat, send an attachment and DM, join and rejoin, then share a real
   text-heavy screen at readable 1080p30. Verify two-way audio, share audio,
   and stop/start cleanup. Repeat with one client outside the LAN and compare
   Chromium and Firefox. Use the same smoke test on ARM64 when hardware is
   available. [Checks](#deployed-server-and-client-validation)

   Open a channel with one message and confirm it starts below the header
   with the normal timeline padding. Delete a disposable account while
   another client is connected and confirm the account, its messages and
   uploads, and its DM conversations disappear. Check upgrade cleanup of the
   old deleted-user placeholder separately on a copied database and storage
   volume.

   With a matching client and server, use two accounts to check the right
   member sidebar, opening a DM, and the narrow-window members drawer.
   Leave one client idle for five minutes, resume input, then disconnect
   its last session. Verify yellow, green, and gray after each transition
   within the next presence refresh (15 seconds).

4. **Run Windows CI and the installer workflow alongside the Linux build.**
   Use the installer to check sign-in, chat, and two-way voice, then watch
   and switch shares and send a real screen and window to a browser. The
   build itself is already proven on the development PC.
   [Windows release checks](#windows-x64-release-checks)

## Deployed server and client validation

### Docker and administration

- HTTPS returned 200 at `/` and `/healthz` on Unraid. That verifies
  reachability. Exercise sign-in and live WebSockets with the deployed
  clients. Check first owner claim and restart on a disposable instance if
  the live server is already claimed.
- Validate a link-only invite in a second browser profile, display-name and
  profile image changes, chat history, DMs, and attachment upload/download.
  Exercise edits, reactions, pins, threads, and search through the API where
  the client lacks controls.
- On disposable users and channels, check invite expiry, private-channel
  overrides, moderation, role defaults and quotas, owner restrictions, and
  emoji upload. Check a reversible server-name change in both Settings and
  `config.ini`.
- Upgrade 44→45 passed on copied data and again after restoring an automatic
  snapshot. The full Docker rehearsal is still open. Preserve all 45 SQL
  migrations, `tools/fixtures/migration-ledger.json`, and the existing
  `/home/bun/.config/accordance` volume path. Use a separate Compose project
  and copied data for upgrade tests.
- Confirm build, release, and recovery without Bun. `tools/fixtures/replay.ts`
  and `tools/video-sender` may still need the retired TypeScript checkout.
  Decide their fate before discarding it and keep the checked-in protocol
  fixtures. Local server builds use `PYTHON=<venv>/bin/python`. Disable rate
  limits only on disposable live-test instances if the suite needs it.

Review the credential redirect, WebSocket bounds, attachment quota
consistency, and retryable share-stop findings in [CLEANUP.md](../CLEANUP.md)
before calling the release ready.

### Voice and connectivity

| Issue | Evidence and next check |
| --- | --- |
| Joins hang while chat remains live | Transport-drop deadlock fix passed three local runs (`dc9a26a`). Confirm the deployed image includes it and retry two clients. The historical Unraid cause is unconfirmed. [Record](PLAN-NOTES.md#voice-connectivity-evidence) |
| Firefox fails while Chromium joins | Hostname-only and loopback announcements timed out locally. A numeric LAN candidate restored audio, mute, and leave. On Unraid, keep the public media hostname and add the LAN IPv4 as the internal announcement. Retest Firefox inside and outside the LAN. |
| Desktop join or mic fails | Resolving named ICE candidates before libwebrtc fixed the local hostname case. Failed joins clean up. Check the packaged app with a real selected mic, and compare recording state on successful and silent joins. |
| Reconnect and startup refusal | Ping after 30 s idle, close after another 10 s without an incoming frame. Test proxy drops, graceful close, two sessions, and reconnect racing cleanup before changing policy. Startup errors already separate credential rejection from outages. Preserve other sessions and saved sign-in when a connection fails. |

Confirm the server log’s announced media address and test both LAN and WAN
routes with a signed-in call. HTTPS and TCP port 40000 answered during the
earlier Unraid investigation. UDP reachability is still unverified.

### Linux AppImage acceptance

- Real microphone, device selection, mute/deafen, Noise gate, and persistence
  after relaunch. The pre-gate meter and live threshold worked on a virtual
  mic. Echo cancellation and voice isolation apply on the next join.
- Real portal sharing, share mute, A/V sync, fullscreen, collapse, multiple
  shares, and repeated start/stop. Accent frame in each theme, including
  System in light and dark, in the call and full screen. Software fallback
  with VA-API unavailable. Linux share audio uses host `pactl` and `parec`.
- Native Wayland tray restore, a generic DM notification, panel restart,
  launcher icon, and exit without a tray host. XWayland close/restore and
  no-host exit passed locally. An EGL teardown SIGSEGV was seen on Wayland
  and in an older AppImage. Recheck with the tagged build.
- Signed-in window: narrow multi-line chat, message day separators, theme
  switching including System, share tile backgrounds, profile image picking,
  and the voice dock in and out of a call. Retry saved-server switching in a
  short window and with a locked wallet or expired sign-in.

### Windows x64 release checks

Commands, build evidence, and acceptance are in [WINDOWS.md](WINDOWS.md) from
step 3. Windows uses Blitz (`--no-default-features --features native`) with
the MSVC C++ toolchain, Python 3.12, and the repo's `crt-static` setting.

- Run Windows CI and **Windows installer**. The local Windows 11 build opened
  and connected to a call. Scripted tray and NSIS silent install, reinstall,
  and uninstall passed on the development PC.
- Saved credentials, file picking, and chat, then microphone permission,
  device choice, two-way voice, and repeat join/leave. Confirm the speaking
  light follows the mic in the packaged version.
- Watch and switch shares. Send a screen and a window to a browser at
  readable 1080p30, including cancel, source closure, stop, and restart. The
  picker and send path compile. Real H.264 delivery is unverified. Start with
  software H.264 and measure before adding hardware encoding.
- Keep a call alive while closing to the tray, then restore and quit. Check
  the DM alert. Validate installer upgrade and uninstall on a clean Windows
  11 PC before signing and release. Windows share audio and webcam are later
  work.

## Built client features

- **Workspace and chat:** channel navigation, DMs, live history and
  attachments, local timestamps, and day separators. The composer is
  plain text. The server offers additional message features.
- **Settings:** Profile, Appearance, and Audio are personal. Profile photo
  and banner feed chat and voice tiles. Nine themes include System. Server
  pages (Overview, Channels, Roles, Invites, Moderation, Emojis, Storage)
  are filtered by permission. The server enforces private-channel overrides.
- **Saved servers:** the desktop picker keeps one active connection, stores
  individual sign-ins in the OS credential store where available, and asks
  before switching during a call. Web support needs a cross-origin policy.
  Nicknames and last-channel recall are follow-ups.
- **Voice and sharing:** the web client uses the browser picker and shows
  multiple shares. Blitz offers share selection, full screen, and collapse.
  Only the selected share plays audio in Blitz, with per-sharer mute. Linux
  can share computer sound excluding Accordance. Keep the active call and
  capture lifecycles explicit when moving between views and servers.

Detailed client checks: [MVP checklist](../CHECKLIST.md). Workspace reference:
[design/accordance-workspace.html](design/accordance-workspace.html).

## Architecture and release decisions

- **Signaling:** keep tRPC-compatible JSON and mediasoup SDP behavior,
  including absent fields versus empty values. Check the Chromium and
  libwebrtc fixtures before changing it. Use a separate short-lived
  capability-probe factory and one native factory per voice session.
  Reusing either can break decoding or microphone rejoin.
- **Media:** keep browser frames in browser APIs and desktop frames in native
  capture and display. Bound queues, prefer the current frame for display,
  respect stride, and release producers, consumers, and tasks on stop. Where
  a share has audio, use audio as the timing reference. Adjust bitrate first,
  then frame rate or resolution. Drop stale video frames instead of changing
  playback speed.
- **Server deployment:** serve the web bundle at `/`. Docker is the primary
  distribution. Preserve non-root operation and PUID/PGID, the Unraid
  template, the optional uploads volume, and `/healthz`. Use the Rust data
  migration ledger. Replacing the worker inside the running server is still
  planned. Container restart is the fallback when the process exits.
- **Network and privacy:** HTTPS/WSS through the operator's reverse proxy.
  Trust forwarded headers only from configured proxies and refuse public
  plaintext. The published media port uses DTLS-SRTP per leg. The SFU can
  read forwarded media. End-to-end encryption is out of scope. Announce an
  explicit public address and an optional LAN address, plus loopback when
  the public announcement is unset.
  [Reverse proxy setup](REVERSE_PROXY.md).
- **Outside services:** no OIDC, sign-in geolocation, or public-IP discovery.
  Ask before adding any other external runtime dependency. Link previews and
  the media proxy are opt-in fetches of member-provided links. Local TOTP is
  a possible later addition.
- **Builds:** release from GitHub Actions on locked dependencies and native
  runners. Linux AppImage and Windows NSIS use Blitz. Keep Linux and WASM CI
  and add other platforms as they are implemented. Keep signing secrets in
  Actions. When validating a release, match Docker image labels and the
  server-reported version to the intended tag.

## Screen-share performance follow-up

1. Establish the packaged 1080p30 baseline. Record source, OS, hardware,
   codec, capture/send/decode/display resolution and fps, drops, added
   latency, CPU, and memory. Repeat join/leave and share cycles. Rerun the
   mounted-tile memory comparison. Check bandwidth recovery and A/V sync
   with the flash/beep source.
2. Verify the CachyOS AppImage encoder with `ACCORDANCE_DEBUG_ENCODE=1`
   before changing library selection. Bundled Ubuntu `libva` failed there
   while the host library worked. Keep the software fallback.
3. Confirm the motion-latency change on a real 1080p30 share. Synthetic
   median link delay fell from 181 ms to 34 ms with a 67 ms rate buffer.
   Share once on Intel VA-API and once with `ACCORDANCE_SCREEN_GPU=nvidia`,
   and check that the AppImage's FFmpeg has NVENC and `scale_cuda`.
   [Record](PLAN-NOTES.md#screen-share-motion-latency)
4. Measure 1440p60 on the Radeon 780M and a true 1080p60 source where
   relevant. Compare NVIDIA paths on real hardware when available. Report
   the active encoder and quality. Pursue GPU-resident paths or hardware
   decode only if the measurements justify them. Test 4K30 after 1440p60.

## Deferred product work

- **Client parity:** richer chat controls, priority speaker, webcam sending,
  Spotify server music, and broader profile features. Priority speaker is one
  moderator-assigned member per room, visibly badged, with other voices
  lowered only while that member talks. Preserve mute, deafen, and individual
  volumes, and clear the assignment when the member leaves. The Steam profile
  link is the first profile follow-up. A most-played games card needs a
  separate decision on its API dependency, admin enablement, and member opt-in.
- **Link safety:** a client leaving prompt with real-domain and disguised-link
  warnings and per-user trusted domains. Server domain allow/block on
  sanitized send and edit. Optional local threat feeds with bounded
  downloads, persisted last-good data, offline behavior, and admin status.
  Message content stays on the server for those checks.
- **Server extensions:** build needed features in the server first. Revisit a
  capability-scoped WASM plugin host only for a concrete use case. Metrics,
  in-app update checks, and more restart-only settings UI are deferred. Keep
  explicit release tags and documented backups for operator upgrades.

## Status log

- 2026-12-04: A `v*` tag or new release now starts the Docker, Linux
  AppImage and Windows installer workflows. Website packaging is manual only;
  run by hand on a tag, it still attaches its ZIP to that release.

- 2026-12-04: Moved the server member roster to a right sidebar. Added
  authenticated presence snapshots with a five-minute inactivity threshold
  and per-session input tracking. Blitz and WASM build checks and the focused
  server presence test passed. Packaged two-account validation is in step 3.

- 2026-12-04: Linux screen encoding now follows the GPU vendor: NVENC on
  NVIDIA's driver (CUDA scaling, CPU fallback), VA-API on AMD and Intel, the
  display GPU first, libx264 last. Synthetic NVENC latency matched VA-API
  (33 ms median) at 11.6 ms a frame. Real shares are still pending.
  [Record](PLAN-NOTES.md#screen-share-motion-latency)
- 2026-12-04: Condensed this plan. Measurements and completed-session evidence
  moved to [PLAN-NOTES.md](PLAN-NOTES.md). Next action is unchanged: a tagged
  Linux AppImage and checksum check.
- 2026-12-04: Screen-share motion latency and the accent frame are built and
  unit-tested. A 67 ms rate buffer cut synthetic median link delay from 181 ms
  to 34 ms. Real shares are still pending.
  [Record](PLAN-NOTES.md#screen-share-motion-latency)
- 2026-12-04: Attachment downloads now require a session and conversation
  access, with in-app preview and live deletion. Headless natural-size layout
  agreed with Chromium within 2 px. Live shared-chat removal passed on XWayland and Chromium.
  In-window Blitz video and the Unraid proxy check are still open.
  [Record](PLAN-NOTES.md#attachment-sessions)
- 2026-12-03: Account deletion is permanent on both removal routes, including
  legacy `wipe: false`. Startup purge passed on copied synthetic data. Chat
  spacing fix measured 24 px top padding. WebSocket sign-in deadline is 60 s.
  Tagged Linux publish and Unraid volume checks remain open.
  [Record](PLAN-NOTES.md#account-deletion-and-startup-refusal)
- 2026-12-03: Release-upload job added for Linux x64, ARM64, and checksums.
  `v0.1.0` failed on the tray-icon path (`52d78fc6`). Windows Blitz opened on
  Windows 11. Tray and unsigned NSIS checks passed locally. Windows CI, real
  share delivery, and two-way audio remain open.
  [Record](PLAN-NOTES.md#linux-release-publish)
- 2026-12-03: Mediasoup transport-drop deadlock, named ICE resolution, and
  Firefox audio cleanup fixed locally (`dc9a26a`). Deployment unverified.
- 2026-12-02: Startup refusal reasons preserved. Partial voice-join cleanup
  fixed. Copied SQLite data validated through migration 45.

## Keeping this plan current

Update the next action, completion criteria, and status log when scope,
decisions, risks, or validation results change. Put measurements, commands,
and session evidence in [PLAN-NOTES.md](PLAN-NOTES.md) and link the status
line to that record. Keep procedures in the platform and deployment guides.
