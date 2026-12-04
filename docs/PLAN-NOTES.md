# Plan notes

The evidence that [PLAN.md](PLAN.md) cites. A record whose checks have all
passed collapses to a few lines; its full text stays in git.

## Linux release publish

The failed `v0.1.0` Linux AppImage run was GitHub Actions `47242428408` on
commit `52d78fc6`. That commit predates the release-upload job and the Linux
tray icon path fix. The downloaded x64 log was a compile-time path error for
the embedded tray icon (`../assets/icons/32x32.png` in `src/tray/linux.rs`).
The fix uses `../../assets/icons/32x32.png` (`79fbc9c`). Tagged x64 and ARM64
builds and startup checks are still pending. Local upload-script cases for
the x64, ARM64, and checksum release upload passed. Live GitHub release
validation has not.

Local tag `v0.1.2` (`71a1731`) predates the session-based attachment work.
Dispatch from a new tag that contains the upload job, the icon fix, the chat
spacing fix, and the attachment changes. A rerun of an old workflow uses the
old commit.

On 2026-12-03 the local x64 AppImage checksum was reconfirmed and a native
Wayland window was created with X11 disabled. The installed build's tag or
hash still needs comparing, and the one-message spacing check still needs a
capture of that Wayland window. XWayland already showed normal spacing above
the first message. Publishing needs working GitHub credentials. SSH access
returned `Permission denied (publickey)`.

Chat spacing: Blitz counted Dioxus comment placeholders in the timeline's
flex gap, so the stylesheet now spaces adjacent elements. Headless Blitz top
padding went from 156 to 24 CSS px, with 22 px between messages. In the
packaged XWayland capture the first avatar began 36 physical px below the
header divider.

## Attachment sessions

2026-12-04. Bearer links for shared files were replaced with authenticated,
permission-checked downloads. Browser sign-in issues a one-hour HttpOnly
attachment cookie with its own signing scope. The app previews images, and
browser and WebView renderers preview video. Authors and members with
message-management permission, including the owner, can delete a message or
an attachment live. The server regression covers copied legacy links, revoked
and expired credentials, private DM access, and authenticated byte ranges.
Keep the upload directory behind the server so a static or cached response
cannot bypass the check.

Image previews no longer stretch small images to the row. Blitz stretches
block-level and flex-item images to their container, so the preview sits
inline in a full-width frame. A headless Blitz check through the native
authenticated fetch measured 64×64, 540×302, and 90×360 for 64×64, 1600×900,
and 300×1200 images. The plan recorded Chromium as the same sizes. The
handover's headless Chromium pass measured 64×64, 540×304, and 90×360.
Anonymous requests returned 401.

A uinput pointer click on the 00:22 debug XWayland build
(`target/dx/accordance/debug/linux/app/accordance`) opened Preview and
rendered the protected image (solid-blue pixels went from 0 to 235307).
`xdotool` cannot move the pointer under KWin. That binary predates the frame
that keeps natural size, so the live image still stretched across the row.
Natural size remains the headless measurement. In-window video playback on
Blitz still needs a desktop playback path. Shared videos open in the
authenticated browser.

Live deletion in open shared chat passed on the x64 AppImage under XWayland
and in Chromium. After a second account submitted the admin removal, the
viewing client stayed signed in and the fixture message disappeared. The web
bundle used Dioxus CLI 0.7.10 and
`dx build --package app --platform web --no-default-features --features web --locked`.

The Unraid HTTPS follow-up is in the
[checklist](../CHECKLIST.md#server-and-docker).

## Account deletion and startup refusal

2026-12-03. Both removal routes permanently purge the account. Upgraded
servers also purge the old placeholder and its data. Stored files are queued
for retryable disk removal. Other members' replies survive in shared
channels. All 45 server tests passed. A disposable admin API run confirmed
that a legacy `wipe: false` request still purges the account, DM, and stored
upload. Existing backups stay under operator retention. Deleted-account
placeholders are hidden in Server members and Moderation, and the deletion
event updates the member list.

Startup cleanup on a copied disposable SQLite database and storage fixture
removed the legacy account, message, and disk file. Both unrelated fixture
accounts remained. Open-DM removal and a repeat against copied Unraid volumes
are still open. Code: [removal RPC](../crates/server/src/trpc/accounts.rs),
[database purge](../crates/server/src/db/account_deletion.rs).

Startup errors distinguish credential rejection from outages (fixed
2026-12-02). A later change added a 10-second WebSocket sign-in deadline and
a startup timeout message. A loopback smoke test showed the error arriving
before the socket closes, and missing or malformed parameters still fail
immediately. The deadline was then raised from 10 to 60 seconds. The focused
server tRPC tests passed. Preserve other sessions and saved sign-in when a
connection fails. Track media-only failures separately.

## Screen-share motion latency

2026-12-04. The H.264 rate buffer was 500 ms, so VA-API front-loaded bits on
fast motion and kept a standing backlog. `vaapi::tests::motion_latency`
(synthetic panning 2560×1440 source, 1080p30, 4 Mb/s, link simulated at the
target rate) measured a median link delay of 181 ms (p95 209 ms, largest
frame 2.8× budget). With a 67 ms buffer (two frames at 30 fps) it measured
34 ms (p95 37 ms, 1.4×). libx264 dropped from 61 to 28 ms median at about 16%
below the target rate.

Linux capture now skips a capture when the sent stream is more than 100 ms
ahead of the bitrate (`FrameBudget`). Keyframes are always sent. On a hybrid
NVIDIA + Intel laptop the default VA-API node was NVIDIA's decode-only driver,
so shares fell back to libx264.

Encoder selection (`voice-engine/src/gpu.rs`) reads each render node's PCI
vendor, driver and connected outputs from `/sys/class/drm`. The GPU driving a
connected display goes first. NVIDIA's own driver gets NVENC; AMD, Intel and
nouveau get VA-API on their own node; libx264 is last. The encoder that opened
is remembered for reopens. `ACCORDANCE_SCREEN_GPU=nvidia|amd|intel` or a render
node path puts that GPU first. On the development laptop (Quadro RTX 3000,
Intel UHD on the panel) the default is Intel VA-API.

NVENC uploads BGRA to CUDA, scales with `scale_cuda` (which keeps BGRA; it
cannot convert RGB to YUV) and lets NVENC convert. FFmpeg builds without
`scale_cuda` fall back to CPU scaling. Settings: baseline, p4, `tune=ull`, CBR,
`multipass=qres`, `zerolatency`, `delay=0`, `forced-idr`, `no-scenecut`; it
emits Constrained Baseline 4.2 at 1080p60 like VA-API. Same synthetic test,
serial run on that laptop, with `FrameBudget`:

| Encoder | Median / p95 link delay | Largest frame | Encode a frame |
| --- | --- | --- | --- |
| Intel VA-API | 34 / 40 ms | 1.4× | 19.6 ms |
| NVENC, CUDA scaling | 33 / 40 ms | 1.7× | 11.6 ms |
| NVENC, CPU scaling | 33 / 36 ms | 1.7× | 31.4 ms |
| libx264 | 28 / 33 ms (16% under rate) | 1.6× | 26.9 ms |

Without `multipass=qres`, NVENC measured 53 / 67 ms. FFmpeg's CLI put the CPU
cost of the CUDA route at about 3.6 ms a 1440p frame against about 25 ms for
CPU scaling. libx264 and NVENC change bitrate in place; FFmpeg's NVENC wrapper
still forces one keyframe for each change. VA-API reopens with a keyframe.

Blitz shares draw a 2 px `--accent` frame around the letterboxed picture,
rounded in the call view and square in full screen. Real shares and visual
checks are still pending. Confirm with a fast game or video at 1080p30,
`ACCORDANCE_DEBUG_ENCODE=1` on the sender (encoder in use and skipped
captures) and `ACCORDANCE_BLITZ_VIDEO_STATS=1` on the receiver. Check that
text stays readable after a keyframe with the shorter rate buffer.

An earlier synthetic and real portal run encoded a 2560×1533 source at
1804×1080 and about 60 fps with readable small text in a maximized Blitz
viewer. That run was not the current packaged app. A repeated-share test also
found higher idle RSS with the video tile mounted. Use comparable runs before
accepting performance claims. Bundled Ubuntu `libva` failed initialization on
CachyOS while the host library worked.

## Voice connectivity evidence

The mediasoup transport-drop deadlock was reproduced locally. Cleanup moved
to Tokio and passed three live runs (`dc9a26a`). The deployed image has not
been shown to include it. The historical Unraid hang, with chat still live,
remains unconfirmed.

Local Firefox timed out with hostname-only announcement and with loopback
added. A numeric LAN candidate restored audio, mute, and leave. Firefox
`AudioContext` cleanup was fixed in the same 2026-12-03 pass.

Resolving named ICE candidates before passing SDP to libwebrtc fixed the
local hostname reproduction. A native two-client call failed with `localhost`
announced and passed with `127.0.0.1`, then passed with `localhost` after the
resolver change. Failed joins now clean up. Native tests covered failures at
four requests followed by retry (fixed 2026-12-02).

On Unraid, HTTPS and TCP port 40000 answered. The unauthenticated UDP probe
gave no verdict. Both web and desktop initially failed to join. A later
desktop screenshot showed a successful join. Capture only the
`voice: WebRTC on … announcing …` startup line if it fails again.

The server sends a WebSocket ping after 30 s idle and closes after another
10 s without an incoming frame. Proxy drops, graceful close, two sessions,
and reconnect racing cleanup have not been tested.

## Linux desktop tray and microphone

2026-12-03. With a tray host, **X** hides the window on X11 or minimizes it on
Wayland and the call keeps running; the menu has **Show** and **Quit**. On
Plasma XWayland the extracted AppImage restored twice and exited cleanly from
the tray menu, and without a tray host **X** exited cleanly. The noise gate
threshold runs −72 to 0 dBFS, and the meter reads after processing and before
the gate. `mic_stress` passed all 16 join and mute combinations on a PipeWire
virtual mic: with the gate closed the meter read 0.0437 RMS and the listener
0.0000; lowering the threshold restored 0.0575. Voice dock buttons are 44×44
px with 24 px icons.

## Windows bring-up

2026-12-03, Windows 11 Pro 10.0.26200, RTX 3070 Ti laptop.

- Toolchain: Rust 1.100.1 MSVC, VS Build Tools 17.14 (MSVC 14.44, SDK
  10.0.26100), Python 3.12.10, NSIS 3.13. Without Python, `stylo` fails with
  "Can't find python". Without `crt-static`, linking fails with LNK2038.
- The debug app joined voice and sent 798 packets. Receiving audio is
  unverified. The user confirmed the window looks right.
- `windows_probe` listed H.264 for sending. A release build captured 90 frames
  in 3 s at 2560×1440. The first enumerated window gave 1×1 frames, so the
  picker must skip or explain unusable windows. Share did nothing until the
  first screen was picked by default.
- The speaking light now reads the microphone directly and polls every 30 ms;
  the user confirmed it keeps up. Blitz swapped `cover` and `contain` on large
  voice backgrounds; fixed, not yet seen in the app.
- Scripted tray test passed (close, Show, Quit, Explorer restart message).
  Silent NSIS install, reinstall and uninstall passed on the development PC;
  install and uninstall stop with code 2 while the app runs. The unsigned
  installer is 15.8 MB.
- On GitHub, Windows checks passed on `main` (`3fcca2f`) and the installer
  workflow passed for `v0.1.0`, including its install test. Attaching the
  installer to a release has not run yet.

## Earlier status

Status-log entries rotated out of the plan. Older history:
`git show 01886e4ada6c0caffbaddb49b29a810df523a666:docs/PLAN.md`. The
2026-12-02 review suggestions are in
[archive](archive/2026-12-02-suggestions.md).

- 2026-12-04: Condensed the plan; measurements moved here.
- 2026-12-03: Account deletion is permanent on both removal routes, including
  legacy `wipe: false`. Startup purge passed on copied synthetic data. Chat
  spacing fix measured 24 px top padding. WebSocket sign-in deadline is 60 s.
  [Record](#account-deletion-and-startup-refusal)
- 2026-12-03: Release-upload job added for Linux x64, ARM64, and checksums.
  `v0.1.0` failed on the tray-icon path (`52d78fc6`).
  [Record](#linux-release-publish) · [Windows](#windows-bring-up)
- 2026-12-03: Mediasoup transport-drop deadlock, named ICE resolution, and
  Firefox audio cleanup fixed locally (`dc9a26a`).
  [Record](#voice-connectivity-evidence)
- 2026-12-03: On `2268163`, a disposable SQLite snapshot passed integrity and
  foreign-key checks and the restored copy upgraded from migration 44 to 45.

- 2026-12-03: Made attachment signing mandatory, removed the unsigned option,
  scoped attachment signatures separately from public assets, and checked
  conversation access when renewing links. A disposable loopback server
  rejected unsigned, invalid, and expired downloads and denied a DM outsider
  both lookup and renewal. The same day recorded the reported NGINX HTTPS and
  Stream deployment paths and prioritized WebSocket limits, signed attachment
  URLs, and the proxy trust boundary. Unraid configuration and the deployed
  image were not verified.
- 2026-12-03: Consolidated the plan around release validation. The next action
  became a tagged Linux build and checksum check, with Windows runner
  validation and Docker recovery ready to run independently.
- 2026-12-03: Windows Blitz built and opened on Windows 11 and connected to a
  call. Tray and unsigned NSIS install, reinstall, and uninstall passed
  scripted local checks. Windows CI, real share delivery, and two-way audio
  remain open.
- 2026-12-03: Linux tray restore passed on XWayland. The audio gate passed
  virtual-mic checks. Echo cancellation and voice isolation apply on the next
  join. Native Wayland tray restore is still open. An EGL teardown SIGSEGV
  was seen on Wayland and also appears in an older AppImage.
- 2026-12-02: Preserved startup refusal reasons through the client, fixed
  partial voice join cleanup, and validated copied SQLite data through
  migration 45. Upgrade 44→45 passed on copied data and again after restoring
  an automatic snapshot. Shipped-feature and earlier prototype details remain
  in `git show 01886e4ada6c0caffbaddb49b29a810df523a666:docs/PLAN.md`.
