# Windows 11 client

Working list for the Windows x64 desktop app. [PLAN.md](PLAN.md) is still the source of
truth for decisions and status. This file holds the Windows details and steps.

Last updated: 2026-12-03

## Status

The app runs on Windows 11, and GitHub builds an unsigned installer. Most features still
need testing by people. Current step: **6, test a real share**. Steps 3 to 5 are also open.

## What the app must do

- **Watch shares:** show other people's screen shares inside the app.
- **Choose a share:** when several people share, the user picks which one to watch.
- **Share a screen or a window:** the user chooses **Screen** or **Window**, then picks
  one from a list.
- **Tray icon:** closing the window keeps the app and any call running. The tray menu has
  **Show Accordance** and **Quit Accordance**.
- **Voice, chat and sign-in:** work as they do on Linux.
- **Quality:** readable 1080p at 30 frames per second, both watching and sharing.
  1440p at 60 comes later.

## Decisions

| Decision | Why |
|---|---|
| Use Blitz (the `native` feature) | It shows shares in the app and has tabs to choose between them. The WebView2 (`desktop`) build turns share viewing off (`IN_APP_SCREEN_PLAYBACK` in `voice.rs`). The Linux AppImage also uses Blitz. |
| Build only the `app` package | The Windows client does not need the server or its mediasoup build. |
| Treat video compression separately from Blitz | Blitz draws the window and received video. `voice-engine` and libwebrtc compress outgoing video, so either display gives the same result. |
| Get software H.264 working first | It is the smallest first version. Measure it before adding a hardware encoder. |

## What the code does today

| Part | State on Windows |
|---|---|
| Watching and choosing shares | Written for Blitz in `blitz_screen_stage.rs`. Untested on Windows. It opens the first share, then tabs switch between shares. |
| Sharing | Written and builds. No real share tested. |
| Screen or window choice | Built (`SharePicker` in `server.rs`). Being tested. |
| Capture type | Uses `Screen` and `Window`. Screen capture works in a probe. Window capture is unproven. |
| Video compression | `webrtc-sys/build.rs` adds no hardware encoder on Windows. Its code has an OpenH264 software option, enabled by `WEBRTC_USE_H264`. The Windows library lists H.264 for sending. Encoding a real frame is unverified. |
| Tray icon | Built (`tray/windows.rs`). Close, Show and Quit passed a scripted test. A call and the alert are untested. |
| Saved sign-in | Windows Credential Manager support is set up. Untested. |
| Share sound and webcam | Linux and web only. Not in the first Windows version. |

## Steps

### 1. Install the tools (done 2026-12-03)

- [x] Rust 1.100.1 (stable, MSVC)
- [x] Visual Studio Build Tools 2022 17.14.45, MSVC 14.44.35207, Windows SDK 10.0.26100
- [x] Python 3.12.10 (Blitz's styling library, `stylo`, needs it while building)
- [x] NSIS 3.13, for the installer (replaces the Dioxus CLI in this plan)

**Done when** `rustc --version` works and the C++ compiler is installed.

### 2. First build (built 2026-12-03)

```powershell
cargo build --locked --target x86_64-pc-windows-msvc -p app --no-default-features --features native
```

The first build downloads a prebuilt libwebrtc. Watch for problems in the vendored
`webrtc-sys`. `.cargo/config.toml` sets `crt-static`, which the prebuilt library needs.
A `RUSTFLAGS` environment variable replaces that setting, so Windows CI must set it too.

- [x] Record the Windows version, the tool versions and the first error, or success
- [x] Open the app
- [x] Confirm that the window looks right (user, 2026-12-03)

**Done when** the sign-in window opens.

### 3. Basics

- [ ] Sign in, restart, and stay signed in
- [ ] Chat, file picking, themes and window size

### 4. Voice

Deploy the server fix from `dc9a26a` first. Without it, joins can hang.

- [ ] Two-way sound, with microphone permission allowed and denied
- [ ] Device choice, mute, deafen and the noise gate
- [ ] Leave and rejoin several times

### 5. Watch shares

- [ ] A remote 1080p30 share is readable
- [ ] With two people sharing, switch between their shares several times
- [ ] Collapse, full screen, and a share ending while watched

### 6. Share a screen or window

- [x] Compile `screen` on Windows and open the Windows path in `lib.rs` and `native.rs`
- [ ] Confirm H.264 can be sent
- [x] Build the picker: **Screen** or **Window**, then the list, with Cancel
- [x] Pass the chosen source to `start_capture`
- [x] Convert each BGRA frame to I420, respecting stride, and send the newest frame
- [x] Mark the share live on its first frame
- [x] Turn on the Share button (sharing itself is unconfirmed)
- [ ] Test a browser viewer, closing the shared window, and repeat start and stop
- [ ] Record frame rates, dropped frames, delay, CPU and memory

**Done when** both choices give a browser viewer a readable 1080p30 share.

### 7. Tray icon

- [x] Split `tray.rs` into shared, Linux and Windows parts
- [x] Add the icon, Show and Quit, and closing to the tray
- [x] Put the icon back if Explorer restarts (tested with the restart message only)
- [ ] Show a generic alert for a direct message while the window is unfocused (built, not seen)
- [ ] See the icon and menu, and keep a call through closing the window

**Done when** a call stays connected after closing the window, and Quit ends the app.

### 8. Installer

- [x] Add an `.ico` icon, and hide the console window if one appears
- [x] Build an unsigned installer (NSIS 3.13)
- [x] Test install, Start menu, reinstall and uninstall on the development PC (silent mode)
- [ ] Test install, Start menu, upgrade and uninstall on a clean Windows 11 PC

### 9. Automatic builds and release

- [x] Add Windows to GitHub Actions, for checks and the installer
- [x] Attach the installer to version-tag releases (not yet run on GitHub)
- [ ] Set up signing
- [ ] Update the website and README

### Later

- Hardware encoder, if step 6 shows the software one is too slow. Candidates: Media
  Foundation (covers more graphics cards) and NVENC (NVIDIA only).
- 1440p60, share sound and webcam.

## Log

- 2026-12-03: The installer workflow runs on `v*` tags and attaches the installer and its
  `.sha256` file to the release. Not yet run on GitHub.
- 2026-12-03: On GitHub, the Windows client checks passed on `main` (`3fcca2f`) and the
  installer workflow passed for tag `v0.1.0`, including its install and uninstall test.
- 2026-12-03: Installed NSIS 3.13 and built the unsigned installer (15.8 MB). On the development
  PC, silent install, reinstall, starting from the Start menu and uninstall passed. Install and
  uninstall stop with code 2 while the app runs. Not tested: the visible installer pages, a
  newer version over an older one, and a clean PC.
- 2026-12-03: Built the Windows tray icon. A scripted test of the release app passed: close
  hides the window, Show brings it back, Quit ends the app, and the icon survives a taskbar
  restart message. Added the app icon (`build.rs`, `rc.exe`) and turned off the console window.
  Wrote the installer script (`packaging/windows/accordance.nsi`), the Windows installer
  workflow and a Windows CI job; none of these three has run. Linux tray code was split and
  not rebuilt.
- 2026-12-03: Share did nothing because no specific screen was picked, though "Screen" looked
  chosen (found by reading the code). The first screen is now picked for you. A window must
  still be picked, and Share says so. Fixed the bars on voice backgrounds: Blitz mixed up
  `cover` and `contain` for large pictures. The release app builds; neither fix is tested in
  the app, and Linux is not rebuilt.
- 2026-12-03: The user confirmed the light keeps up with the gate meter in the fixed build.
- 2026-12-03: The user saw the gate meter react before the light, still in the 14:11 app. The
  meter reads the microphone directly; that light used slower WebRTC statistics. Removed the
  120 ms fade on call tiles too.
- 2026-12-03: The user still saw a late light, but was running the older build (opened 14:11).
  Added `ACCORDANCE_DEBUG_LIGHT` timing, from the app noticing sound to the light being drawn.
  Built as `accordance-test.exe`; no timings yet.
- 2026-12-03: The speaking light polls every 30 ms instead of 100 ms and reads the microphone
  directly (10 ms updates). Built for Windows; not timed in the app. Sound delay is unmeasured.
- 2026-12-03: Wrote Windows sharing and the Screen or Window picker. The release app builds and
  3 voice-engine unit tests pass. No real share tested; Linux and web not rebuilt. Paced capture
  got 90 frames in 3 s at 2560x1440 (release, RTX 3070 Ti laptop). The earlier 18 per second came
  from the probe's own sleep.
- 2026-12-03: The user reported that sharing did not work and that audio had a bad delay. Only
  the 12:26 debug build, with sharing off, existed then. The audio cause is unknown. Added delay
  readings to the voice log.
- 2026-12-03: `cargo run -p voice-engine --example windows_probe` (debug) listed H.264 for
  sending. It found 1 screen and captured 54 frames in 3 s at 2560x1440, about 18 per second.
  It found 7 windows; the first gave 84 frames of 1x1, so the picker must skip or explain
  unusable windows. Retest speed in a release build.
- 2026-12-03: Build passed with Python and `crt-static` (without it: LNK2038, static and
  dynamic C++ runtimes mixed). The debug app opened and its window responded. In one run it
  joined voice, sent 798 packets with 2 recording devices found, then exited with code 0.
  An earlier run ended while unwatched; Windows logged no crash. Receiving audio is unverified.
  The user confirmed the window looks right.
- 2026-12-03: First build failed in `stylo` 0.8.0: "Can't find python". Windows 11 Pro 10.0.26200.
- 2026-12-03: Created this file. Chose Blitz. Added share choice, screen or window choice,
  and the tray icon as requirements.
