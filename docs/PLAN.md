# Accordance in Rust

Last updated 2026-12-04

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
| Linux x64 and ARM64 | Blitz AppImage with VA-API and software H.264 fallback. An x64 AppImage opened on CachyOS/Plasma XWayland. Both architectures have native build jobs. | Tagged release assets, packaged voice and sharing, native Wayland close/restore, and an ARM64 desktop run. |
| Windows x64 | Windows 11 Blitz build opened and connected to voice. Screen/window picker and send path compile. Tray and unsigned installer passed local scripted checks. | GitHub jobs, real two-way audio and screen sharing, clean-machine installer and signing. |
| macOS Intel and Apple Silicon | Supported target. | First build, capture and permission checks, packaging, signing and notarization. |
| Docker amd64 and ARM64 | Rust image serves the web client, and an Unraid deployment was reported. | Deployed image identity, release workflow validation, real-client checks, and two-volume recovery. |
| iOS, Android, Xbox | Deferred. | See [mobile roadmap](MOBILE_ROADMAP.md). |

## Immediate next steps

1. **Get a tagged Linux candidate.** Run **Linux AppImage** from a `v*` tag
   whose commit contains the release-upload job. Both architecture jobs must
   pass the startup smoke test. Download the x64 and ARM64 AppImages plus
   `accordance-linux-SHA256SUMS` from the matching release and run
   `sha256sum -c accordance-linux-SHA256SUMS`. If a bundle fails, start with
   its **Direct Cargo build diagnostics**. Record the tag and artifact hashes.
   The failed `v0.1.0` run used `52d78fc6`, which predates the upload job and
   the Linux tray icon path fix. Dispatch from a new tag containing both
   changes, the chat spacing fix, and the session-based attachment changes.
   Local tag `v0.1.2` predates the attachment work. The earlier x64 candidate opened on
   XWayland and showed normal spacing above the first message. Compare
   the installed build's tag or hash, then verify the new release on
   native Wayland. [Handover](HANDOVER.md#linux-chat-spacing)

2. **Check server recovery before changing the deployment.** Rehearse fresh
   install, restart, upgrade and rollback on disposable Docker volumes. Restore
   database, configuration and uploads together, then verify sign-in, history
   and attachment downloads. Investigate the empty/stale snapshot and
   `SIGTERM` findings before relying on automatic upgrade recovery. Record the
   currently deployed image tag and digest and the candidate being tested.
   [Docker recovery guide](../website/docs/clients/docker.md) · [Release findings](../CLEANUP.md#release-and-recovery)

   Message attachments, including DMs and existing uploads, require a valid
   account session and access to the originating conversation on every
   request. On disposable Unraid, verify that NGINX denies anonymous requests
   and legacy signed URLs, lets an authorized browser sign in, and preserves
   authenticated video range requests. Purge cached attachment responses
   before deploying and forward protected downloads to the Rust server.

   The WebSocket sign-in deadline is 60 seconds. Next, bound connections,
   queued responses, in-flight calls and subscriptions. On Unraid, verify that the
   NGINX HTTPS proxy is the only route to HTTP port 4991 and scope trusted
   proxies to the actual proxy. Verify the NGINX Stream forwarding on port
   40000 over TCP and UDP separately, then scan the deployed image by digest.

3. **Validate the packaged clients against the identified Rust image.** Use
   disposable accounts. Start with Linux x64 on native Wayland and a browser:
   sign in, chat, send an attachment and DM, join and rejoin, then share a real
   text-heavy screen at readable 1080p30. Verify two-way audio, share audio and
   stop/start cleanup. Repeat with one client outside the LAN and compare
   Chromium and Firefox. Use the same smoke test on ARM64 when hardware is
   available. [Deployment checks](#deployed-server-and-client-validation)
   Open a channel with one message and confirm it starts below the header
   with the normal timeline padding.
   Delete a disposable account while another client is connected. Verify
   that the account, its messages and uploads, and its DM conversations
   disappear. Check upgrade cleanup of the old deleted-user placeholder
   separately on a copied database and storage volume.

4. **Run Windows CI and the installer workflow alongside the Linux build.**
   Use the resulting installer to check sign-in, chat and two-way voice. Then
   watch and switch shares, and send a real screen and window to a browser.
   The build itself is already proven on the development PC.
   [Windows release checks](#windows-x64-release-checks)

For the next session, start with step 1. Tagged Linux publishing and Windows
CI can run independently. The recovery rehearsal can use a disposable instance
while the client jobs run. Keep higher-resolution work behind the 1080p30
baseline.

The local x64 candidate reached native Wayland window creation. Capture the
disposable one-message window to finish the spacing check. Publishing needs
working GitHub credentials. Startup cleanup passed on copied synthetic data.
Live shared-chat removal passed on packaged XWayland and in Chromium.
Verify the open DM and repeat against copied Unraid volumes.
For the attachment change, run the authenticated download and preview
smoke test through the disposable HTTPS proxy. The Blitz renderer can
preview images and opens shared videos in the authenticated browser.
A headless Blitz render of the authenticated native fetch showed images at
natural size and scaled down within 36 by 24 rem, matching Chromium. A
uinput pointer click on the 00:22 debug XWayland build opened Preview and
rendered the protected image (0 to 235307 solid-blue pixels). That binary
predates the frame that keeps natural size, so the live image still stretched
across the row. Natural size remains the headless measurement. In-window
video playback on Blitz still needs a desktop playback path.

## Deployed server and client validation

### Docker and administration

- HTTPS returned 200 at `/` and `/healthz` on Unraid. That verifies reachability.
  Exercise sign-in and live WebSockets with the deployed clients. Check first
  owner claim and restart on a disposable instance if the live server is
  already claimed.
- Validate a link-only invite in a second browser profile, display-name and
  profile image changes, chat history, DMs and attachment upload/download.
  Exercise edits, reactions, pins, threads and search through the API where
  the client lacks controls.
- Use disposable users and channels to check invite expiry, private-channel
  overrides, moderation, role defaults and quotas, owner restrictions, and
  emoji upload. Check a reversible server-name change in both Settings and
  `config.ini`.
- Upgrade 44→45 passed on copied data and again after restoring an automatic
  snapshot. The full Docker rehearsal is still open. Preserve all 45 SQL
  migrations, `tools/fixtures/migration-ledger.json`, and the existing
  `/home/bun/.config/accordance` volume path. Use a separate Compose project
  and copied data for upgrade tests.
- Confirm the build, release and recovery path without Bun. The retired
  TypeScript checkout may still be needed by `tools/fixtures/replay.ts` and
  `tools/video-sender`. Decide their fate before discarding that checkout and
  keep the checked-in protocol fixtures. Local server builds use
  `PYTHON=<venv>/bin/python`. Disable rate limits only on disposable live-test
  instances if the suite needs it.

Use [CLEANUP.md](../CLEANUP.md) for the open review findings. Review the
credential redirect, WebSocket bounds, attachment quota consistency and
retryable share-stop findings before declaring release readiness.

### Voice and connectivity

| Issue | Evidence and next check |
| --- | --- |
| Joins hang while chat remains live | The mediasoup transport-drop deadlock reproduced locally. The fix moves cleanup to Tokio and passed three live runs (`dc9a26a`). Verify the deployed image includes it and retry two clients. The historical Unraid cause remains unconfirmed. |
| Firefox fails while Chromium joins | Local Firefox timed out with hostname-only announcement and with loopback added. A numeric LAN candidate restored audio, mute and leave. On Unraid, keep the public media hostname and add the LAN IPv4 as the internal announcement. Retest Firefox inside and outside the LAN. |
| Desktop join or mic fails | Resolving named ICE candidates before passing SDP to libwebrtc fixed the local hostname reproduction. Failed joins now clean up, and native tests covered failures at four requests followed by retry. Check the packaged app with a real selected mic, and compare recording state on successful and silent joins. |
| Reconnect and startup refusal | The server sends a WebSocket ping after 30 s idle and closes after another 10 s without an incoming frame. Test proxy drops, graceful close, two sessions and reconnect racing cleanup before changing policy. Startup errors distinguish credential rejection from outages. Verify packaged behavior and preserve other sessions and saved sign-in when a connection fails. Track media-only failures separately. |

Confirm the server log’s announced media address and test both LAN and WAN
routes with a signed-in call. HTTPS and TCP port 40000 answered during the
earlier Unraid investigation. UDP reachability remained unverified.

### Linux AppImage acceptance

- Test real microphone, device selection, mute/deafen, Noise gate and
  persistence after relaunch. The pre-gate meter and live threshold worked in
  a virtual-mic check. Echo cancellation and voice isolation apply on next join.
- Check real portal sharing, share mute, A/V sync, fullscreen, collapse,
  multiple shares, and repeated start/stop. Exercise the software fallback
  with VA-API unavailable. Linux share audio uses host `pactl` and `parec`.
- Check native Wayland tray restore, a generic DM notification, panel restart,
  launcher icon, and exit without a tray host. XWayland close/restore and
  no-host exit passed locally. An EGL teardown SIGSEGV was seen on Wayland and
  also appears in an older AppImage. Recheck with the tagged build.
- In a signed-in window, check narrow multi-line chat, message day separators,
  theme switching including System, share tile backgrounds, profile image
  picking, and the voice dock in and out of a call. Retry saved-server
  switching in a short window and with a locked wallet or expired sign-in.

### Windows x64 release checks

Use [WINDOWS.md](WINDOWS.md) steps 3 onward for commands, build evidence and
acceptance. Windows uses Blitz (`--no-default-features --features native`)
with the MSVC C++ toolchain, Python 3.12 and the repo's `crt-static` setting.

- Run Windows CI and **Windows installer**. The local Windows 11 build opened
  and connected to a call. A scripted tray test and NSIS silent install,
  reinstall and uninstall passed on the development PC.
- Check saved credentials, file picking and chat, then microphone permission,
  device choice, two-way voice and repeat join/leave. Confirm the speaking
  light follows the mic in the packaged version.
- Watch and switch between shares. Send both a screen and a window to a
  browser at readable 1080p30, including cancel, source closure, stop and
  restart. The picker and send path compile. Real H.264 delivery is unverified.
  Start with software H.264 and measure before adding hardware encoding.
- Keep a call alive while closing to the tray, then restore and quit. Check
  the DM alert. Validate installer upgrade and uninstall on a clean Windows
  11 PC before signing and release. Windows share audio and webcam are later work.

## Built client features

- **Workspace and chat:** channel navigation, DMs, live history and
  attachments, local timestamps and day separators. Chat currently uses a
  plain-text composer. The server offers additional message features.
- **Settings:** Profile, Appearance and Audio are personal pages. Profile photo
  and banner feed chat and voice tiles. Nine theme choices include System.
  Server pages cover Overview, Channels, Roles, Invites, Moderation, Emojis and
  Storage and are filtered by permission. Private-channel overrides are
  enforced by the server.
- **Saved servers:** the desktop picker keeps one active connection, stores
  individual sign-ins in the OS credential store where available, and asks
  before switching during a call. Web support needs a cross-origin policy.
  Nicknames and last-channel recall remain follow-ups.
- **Voice and sharing:** web uses its browser picker and shows multiple shares.
  Blitz offers share selection, full screen and collapse. Only the selected
  share plays audio in Blitz, with per-sharer mute. Linux can share computer
  sound excluding Accordance. Keep the active call and capture lifecycles
  explicit when moving between views and servers.

See the [MVP checklist](../CHECKLIST.md) for detailed client checks and
[design references](design/accordance-workspace.html) for the workspace.

## Architecture and release decisions

- **Signaling:** retain tRPC-compatible JSON and mediasoup SDP behavior,
  including differences between absent fields and empty values. Check the
  Chromium and libwebrtc fixtures before changing behavior. Use a separate
  short-lived capability probe factory and one native factory per voice
  session. Reusing either can break decoding or microphone rejoin.
- **Media:** keep browser frames in browser-native APIs and desktop frames in
  native capture and display paths. Bound queues, prefer current frames for
  display, respect stride, and release producers, consumers and tasks on stop.
  Use audio as the timing reference where a share has audio. Adjust bitrate
  first, then frame rate or resolution as needed. Drop stale video frames
  instead of changing playback speed.
- **Server deployment:** keep the web bundle at `/` and Docker as the primary
  supported distribution. Preserve non-root operation and PUID/PGID, Unraid
  template, separate optional uploads volume and `/healthz`. Use the Rust
  data migration ledger. Worker replacement inside the running server remains
  planned. Container restart is the current fallback when the process exits.
- **Network and privacy:** use HTTPS/WSS through the operator's reverse proxy.
  Trust forwarded headers only from configured proxies and refuse public
  plaintext connections. The published media port uses DTLS-SRTP per leg.
  The SFU can read forwarded media. End-to-end encryption is outside scope.
  Use explicit public and optional LAN ICE announcements, with loopback
  when the public announcement is unset. See [reverse proxy setup](REVERSE_PROXY.md).
- **Outside services:** omit OIDC, sign-in geolocation and public-IP discovery.
  Ask before adding other external runtime dependencies. Link previews and
  media proxy are opt-in or configurable fetches of member-provided links.
  Local TOTP is a possible later addition.
- **Builds:** release from GitHub Actions using locked dependencies and native
  runners. Linux AppImage and Windows NSIS use Blitz. Keep Linux and WASM CI
  and add platform coverage incrementally. Keep signing secrets in Actions.
  Verify Docker image labels and server-reported version against the intended
  release tag when validating the release workflow.

## Screen-share performance follow-up

Historical synthetic and real portal runs proved parts of the path. A
2560×1533 source encoded at 1804×1080 and about 60 fps with readable small text
in a maximized Blitz viewer. That measurement did not cover the current
packaged app. A repeated-share test also found higher idle RSS with the video
tile mounted. Use comparable runs before accepting performance claims.

1. Establish the packaged 1080p30 baseline. Record source, OS, hardware, codec,
   capture/send/decode/display resolution and fps, drops, added latency, CPU,
   and memory. Repeat join/leave and share cycles. Rerun the mounted-tile memory
   comparison. Check bandwidth recovery and A/V sync with the flash/beep source.
2. Verify the CachyOS AppImage encoder. Bundled Ubuntu `libva` failed
   initialization there while the host library worked. Confirm the encoder in
   a real share with `ACCORDANCE_DEBUG_ENCODE=1` before changing library
   selection. Retain software fallback on unsupported machines.
3. Measure 1440p60 on the Radeon 780M and a true 1080p60 source where relevant.
   Compare NVIDIA paths on real hardware when available. Report the active
   encoder and quality. Pursue GPU-resident paths or hardware decode if the
   measurements justify them. Test 4K30 after 1440p60.

## Deferred product work

- **Client parity:** richer chat controls, priority speaker, webcam sending,
  Spotify server music, and broader profile features. Priority speaker is
  one moderator-assigned member per room, visibly badged, with other voices
  lowered only while that member talks. Preserve mute, deafen and individual
  volumes, and clear the assignment when the member leaves. The Steam profile
  link is the first profile follow-up. Any most-played games card needs
  separate approval for its API dependency, admin enablement and member opt-in.
- **Link safety:** proposed client leaving prompt with real-domain and
  disguised-link warnings and per-user trusted domains. Add server domain
  allow/block policy on sanitized send and edit, and optional local threat
  feeds with bounded downloads, persisted last-good data, offline behavior and
  admin status. Message content stays on the server for checks.
- **Server extensions:** build needed features in first. Revisit a
  capability-scoped WASM plugin host only for a concrete use case. Metrics,
  in-app update checks, and additional restart-only settings UI are deferred.
  Keep explicit release tags and documented backups for operator upgrades.

## Status log

- 2026-12-04: A virtual pointer click on the debug XWayland window opened
  Preview and rendered the protected blue image (0 to 235307 solid-blue
  pixels). `xdotool` still cannot move the pointer under KWin. The binary
  predates the preview-frame stylesheet, so the live image stretched across
  the row; natural size remains the headless measurement.

- 2026-12-04: Attachment previews no longer stretch small images to the
  row. Blitz stretches block-level and flex-item images to their container,
  so the preview now sits inline in a full-width frame. A headless Blitz
  check through the native authenticated fetch measured 64×64, 540×302 and
  90×360 for 64×64, 1600×900 and 300×1200 images. Chromium gave the same
  sizes. Anonymous requests returned 401.

- 2026-12-04: Replaced bearer links for shared files with authenticated,
  permission-checked downloads. Browser sign-in issues a one-hour HttpOnly
  attachment cookie with an independent signing scope. Added in-app image
  preview, video preview on browser and WebView renderers, and live message
  and attachment deletion for authors and members with message-management
  permission, including the owner. The server regression covers copied
  legacy links, revoked and expired credentials, private DM access and
  authenticated byte ranges. Keep the upload directory behind the server
  so a static or cached response cannot bypass the check.

- 2026-12-04: Verified live deletion in open shared chat on the x64 AppImage
  under XWayland and in Chromium. After a second account submitted the admin
  removal, the viewing client stayed signed in and the fixture message
  disappeared. The web bundle used Dioxus CLI 0.7.10 and
  `dx build --package app --platform web --no-default-features --features web --locked`.

- 2026-12-03: Reconfirmed the local x64 AppImage checksum and verified
  native Wayland window creation with X11 disabled. Started the server on
  a copied disposable SQLite database and storage fixture. The legacy
  account, message and disk file disappeared, and both unrelated fixture
  accounts remained.

- 2026-12-03: Made account deletion permanent for both removal routes.
  Upgraded servers purge the old placeholder and its data. Stored files are
  queued for retryable disk removal, and other members' replies survive in
  shared channels. All 45 server tests passed and a disposable admin API
  run confirmed that a legacy `wipe: false` request still purges the
  account, DM and stored upload. Existing backups remain under operator
  retention.

- 2026-12-03: Made attachment signing mandatory, removed the unsigned option,
  scoped attachment signatures separately from public assets, and checked
  conversation access when renewing attachment links. A disposable loopback
  server rejected unsigned, invalid and expired downloads and denied a DM
  outsider both attachment lookup and renewal.

- 2026-12-03: Hid deleted account placeholders in Server members and
  Moderation and wired the existing deletion event into the member list.

- 2026-12-03: Fixed phantom chat spacing from Blitz counting Dioxus comment
  nodes in flex gaps. A headless Blitz layout reproduction measured 24 px
  top padding and 22 px between visible messages after the fix. The local
  x64 AppImage opened on XWayland and the first message avatar began 36
  physical pixels below the toolbar divider.

- 2026-12-03: Increased the WebSocket sign-in deadline from 10 to 60 seconds.
- 2026-12-03: Added a 10-second WebSocket sign-in deadline and a startup
  timeout message. A loopback smoke test verified that the error arrives
  before the socket closes and that missing or malformed parameters still
  fail immediately. The focused server tRPC tests passed.

- 2026-12-03: Made mandatory attachment signing a release requirement and
  recorded the reported NGINX HTTPS and Stream deployment paths.
- 2026-12-03: Reviewed the public Docker server paths. Prioritized WebSocket
  resource limits, signed attachment URLs, and the proxy trust boundary.
  Unraid configuration and deployed image advisories remain unverified.

- 2026-12-03: Both architectures failed on the `v0.1.0` Linux AppImage
  run (47242428408). The downloaded x64 log identifies a compile-time path
  error for the embedded Linux tray icon. Corrected the path to the tracked
  asset. Tagged x64 and ARM64 builds and startup checks remain pending.

- 2026-12-03: Consolidated the plan around release validation, retaining
  detailed earlier evidence in Git. The next action is a tagged Linux build
  and checksum check, with Windows runner validation and Docker recovery
  rehearsal ready to run independently.
- 2026-12-03: Added tagged AppImage release upload for x64, ARM64 and checksums.
  Local upload-script cases passed. Live GitHub release validation is pending.
- 2026-12-03: Windows Blitz built and opened on Windows 11. Tray and unsigned
  NSIS install/reinstall/uninstall passed scripted local checks. Windows
  CI, real share delivery and two-way audio remain open.
- 2026-12-03: Fixed the mediasoup transport-drop deadlock, named ICE resolution
  on native clients, and Firefox AudioContext cleanup. Linux tray restore
  passed on XWayland and the audio gate passed virtual-mic checks.
- 2026-12-02: Preserved startup refusal reasons through the client, fixed partial
  voice join cleanup, and validated copied SQLite data through migration 45.
  Shipped-feature and earlier prototype details remain in the previous plan.

## Keeping this plan current

Update the next action, completion criteria and status log when scope,
decisions, risks or validation results change. Keep detailed procedures in
their platform or deployment guides. For the earlier phase history, exact
prototype measurements, commands and decisions, run:

```sh
git show 01886e4ada6c0caffbaddb49b29a810df523a666:docs/PLAN.md
```
