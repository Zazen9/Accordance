# Plan notes

Evidence cited by [PLAN.md](PLAN.md). Finished records are condensed; full
text is in git history.

## A delayed screen resume after replacement

Linux ARM64, 2026-12-26. The live test
`stale_screen_resume_cannot_start_a_replacement` replayed the first
screen's resume after the same sharer published a 960×540 replacement.
Before the fix the viewer received replacement frames on the stale request.
Checking an ID only when supplied also failed when the relay replayed an
older client's request without an ID.

Native viewers now ask for `resumeById` in `voice.consume`. A supporting
server pauses that screen consumer and acknowledges the opt-in. After
installing the video sink, the viewer sends the returned consumer ID on
every resume attempt. The server first looks up the consumer in the
viewer's room and stream slot, then checks the ID on the handle it will
resume. A replacement cannot inherit a delayed request. Older servers
ignore the opt-in and forward immediately. Legacy consumers still accept
their original pause and resume requests.

- `python3 tools/ci/live-tests.py` passed all 14 cases, including the
  stale-ID and missing-ID replays, mute and unmute during a refused resume,
  repeated screen restarts and push-to-talk.
- `cargo test --locked -p server` and
  `cargo test --locked -p mediasoup-signaling -p accordance-api -p voice-engine`
  passed 153 tests including the protocol fixtures.
- The CI loopback harness ran the pre-fix viewer's lost-resume test on the
  updated server. The updated viewer completed four start/stop cycles on
  the pre-fix server. Both passed with temporary accounts.
- `cargo clippy --locked -p voice-engine -p server -p accordance-api --all-targets -- -D warnings`,
  `cargo check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web`,
  and `cargo fmt --all --check` passed. Live browser calls, Windows, macOS,
  GPU encoding and physical audio devices were not exercised in this run.

## Native screen restarts and voice troubleshooting controls

2026-12-26, Linux ARM64. [Ubuntu CI](https://github.com/Zazen9/Accordance/actions/runs/51977395176/job/160705804250)
timed out waiting for 30 replacement frames at 960×540 after a lost share
start reply. The CI log has no decoder counters. Locally, a failing viewer
decoded hundreds of frames but delivered none to the native display handler.
The same symptom occurred on `eafff48`, before `830d831` added automatic
cleanup and the retry test. That older reproduction stopped the first share
explicitly. The introducing commit is unknown.

- `cargo test --locked -p voice-engine --test live -- --ignored --color=never --exact a_lost_screen_start_reply_allows_retry`
  with the local server and temporary accounts from `tools/ci/live-tests.py`.
  With each pair of clients and server pinned to one CPU, the original
  failed once in 12 runs. Earlier attachment alone still failed once in
  64. Requesting a paused native screen, installing the video handler and
  resuming just that consumer passed 64/64 in eight batches of eight and
  another 16/16 with the final scheduling checks. Two server startups
  failed in a separate higher-concurrency run, excluded from those counts.
- `python3 tools/ci/live-tests.py` passed all 13 cases. The new test
  `screen_waits_for_viewer_and_recovers_a_lost_resume_reply` failed before
  the change and passed after. It verifies mute and unmute during a refused
  resume, then loses one resume reply and requires a retry and visible
  video. Audio, camera and web subscriptions keep their existing requests.
- `cargo test --locked -p server` passed 93 tests. A temporary two-account
  loopback check confirmed a member could not change `showShareDiagnostics`,
  an owner could save it, and a live INI edit and a panel save both reached
  a subscribed client. The control defaults to hidden. The client no longer
  offers the synthetic test input on join or reconnect.
- `cargo test --locked -p app -p voice-engine --no-default-features --features app/native,app/vaapi`
  passed 56 client and 40 voice tests. Separately, an isolated PipeWire
  source and sink passed `private_device_cycle` and the live muted-call
  preview check. The listener heard the speaker again after unmute.
  A temporary variant of the lost-start and refused-resume tests also
  passed with `AudioInput::Microphone` fed by a synthetic PipeWire source.
  Speech filtering, echo cancellation and automatic gain were off in
  that variant so the test signal would pass through.
- `cargo test --workspace --locked` passed 230 tests with 15 ignored.
  All 15 passed separately across the live suite, device check and
  `update::tests::real_releases_have_the_updater_files`. The default
  desktop build here required temporary WebKitGTK and libxdo libraries
  and an explicit link to the installed libXtst for `XTestQueryExtension`.
  No system packages or repository linker settings changed.
- `cargo fmt --all --check` and Clippy with `-D warnings` passed for the
  changed native crates (all targets, native and VA-API features) and the
  web client, API and voice engine on `wasm32-unknown-unknown`.
  `cargo build --locked --release -p rnnoise-worklet --target wasm32-unknown-unknown`
  and `node --throw-deprecation tools/web-voice-check/check-worklets.mjs target/wasm32-unknown-unknown/release/rnnoise_worklet.wasm`
  passed. Website packaging and the Chrome offline check passed all 13 guides.
  Physical devices, live browser sharing, Windows, macOS, GPU encoding
  and the rendered settings and diagnostics dialogs remain manual checks.

## Website preview and offline guides

2026-12-26, Linux ARM64. The public v0.2.5 release asset list matched
the three desktop download links. Docker Hub reported the same digest
for `latest` and `0.2.5`. The configuration guide separates later changes.

- `python3 tools/website/package.py /tmp/accordance-website.zip` validated
  13 guides and local links. `python3 -B tools/website/check_guides.py /tmp/accordance-website.zip`
  caught a missing offline link with the previous renderer and passed with
  the new renderer. Both commands used temporary ZIP paths.
- Headless Chrome 159 on loopback and from the extracted ZIP rendered
  26 inline guide links and three tables in each mode. Checked page widths
  from 320 to 1440 pixels, the theme picker and screenshot dialog.
- `node --check website/docs/docs.js` and `actionlint .github/workflows/ci.yml`
  passed. Production HTTPS was unreachable from the review environment.
  Hosted CI, physical mobile devices and other browsers remain unverified.

## Node.js tooling

2026-12-26, Linux ARM64. The Node 20 warning came from `actions/setup-python@v5`.
The updated action uses GitHub's Node 24 runtime. The web job selects
Node 26 LTS separately for the repository's scripts.

- With Node 26.15.1, `git ls-files -z -- 'tools/*.mjs' 'tools/*.cjs' | xargs -0 -n1 node --check`
  passed for all five scripts. The four offline trials had syntax checks only.
- `cargo build --locked --release -p rnnoise-worklet --target wasm32-unknown-unknown`
  and `node --throw-deprecation tools/web-voice-check/check-worklets.mjs target/wasm32-unknown-unknown/release/rnnoise_worklet.wasm`
  passed. The default Wasm path also passed.
- `actionlint .github/workflows/*.yml` passed with actionlint 1.7.12.
  Hosted workflow execution remains unverified for these changes.

## Live configuration and upload cleanup

2026-12-26, Linux ARM64, Rust 1.100.1. A symlinked configuration previously
left registration open on a fresh database despite `allowNewUsers=false`.
A panel save over a colon-separated key reverted at the next watcher tick.
The server now validates one snapshot for file edits and panel saves.
SQLite serves the applied values. After an interruption between file
replacement and database commit, the file wins on startup. Administrators
must resolve duplicate keys left by an older version before startup.

The server follows configuration links for reading only. Existing permission
checks precede panel reads and writes. The join password stays out of the
file. An invalid edit cannot partially change registration or storage policy.
Temporary upload recovery accepts only regular files with the generated
UUIDv7 naming format under `tmp/`. The embedded timestamp supplies the
creation time. Retiring an asset checks references and queues its disk
name for retry in the same transaction. Interrupted saves before the
database insert remain open in [CLEANUP.md](../CLEANUP.md).

- `cargo test --locked -p server` passed 91 unit tests and the Unix
  shutdown integration test. Cases include symlinks, ambiguous keys,
  pending edits, upload expiration, queue rollback and failed unlink retry.
- `cargo fmt -p server -- --check` and
  `cargo clippy --locked -p server --all-targets -- -D warnings` passed.
- A disposable loopback server with a symlinked file applied registration
  restrictions on startup and a live name edit. Restart with a synthetic
  expired upload and a queued asset removed both and kept an unrelated file.
  The `accordance-api` live suite in `tools/ci/live-tests.py` passed all four
  tests. No Docker lifecycle or desktop capture checks were run.
- `python3 tools/docs/check_links.py` and
  `python3 tools/website/package.py --refresh-docs <output.zip>` passed.

## CI coverage on dev

2026-12-26, Linux ARM64, Rust 1.100.1. Run CI on pushes to `dev` as
well as `main` and pull requests. Keep the Ubuntu workspace build so
the live tests can use its server executable. The Docker publishing
workflow stays separate.

- `cargo test --locked -p blitz-dom --lib` passed 13 tests including
  the Settings scroll regression. The workspace excludes this dependency.
- `cargo test --locked -p voice-engine --features vaapi --lib` failed
  to link `g_object_unref` on both branches. Moving GIO and GObject linkage
  to the Linux WebRTC build after the static archive fixed it. The
  native Linux commands in the [README](../README.md) passed Clippy
  with warnings denied, 55 app tests and 38 voice tests. GPU probes,
  microphone preview and the public release check stay outside this job.
- `python3 tools/ci/live-tests.py` passed 4 API, 7 voice and screen
  sharing tests and 1 push-to-talk test against the debug server. In a
  trial sharing one server per suite, failed-start cleanup and remote
  recovery failed once and then passed on a fresh server. The cause
  was inconclusive. Each test now gets a fresh server and accounts to
  isolate sessions and rate limits. Verified that a missing test name
  fails the run. Video uses test patterns and audio uses synthetic tones.
- `cargo clippy --locked --target wasm32-unknown-unknown -p app
  --no-default-features --features web -- -D warnings` passed.
  `cargo tree` for that target and feature set excludes `webrtc-sys`.
  Windows and real browser screen capture were not exercised locally.

## Reaction tests and CI

2026-12-24. [CI on dev](https://github.com/Zazen9/Accordance/actions/runs/51694740254)
reported `clippy::items_after_test_module` with Rust 1.101. Moved the
reaction tests to the end of `trpc/procedures.rs` without changing the
test bodies or production code. On Linux ARM64 with Rust 1.100.1,
`cargo test --locked -p server --bin accordance-server reaction_tests`
passed both tests. The standalone server lint build needed pip. The
existing combined build passed with `cargo clippy --locked -p server
-p voice-engine --all-targets -- -D warnings`. Formatting and
`git diff --check` passed.

## Linux audio probes, settings writes and server shutdown

2026-12-24. Linux ARM64, Rust 1.100.1, working tree based on `c25f064`.
The server build used `cargo build --locked -p server` with `PYTHON`
pointing to a temporary virtual environment for mediasoup.

### Linux share audio

- A helper that slept for three seconds used to pass the recorder check.
  Both `parec --version` and `pactl` now have a two-second deadline per
  invocation and a 4 MiB output limit. A share permits one background
  scan at a time and cancels it on stop. Live recorders run for the life
  of their stream.
- `cargo test --locked -p voice-engine --lib share_audio` passed 5 tests.
  A 256 KiB pipe drained, and stalled and oversized helpers were killed
  and reaped. `cargo test --locked -p voice-engine --lib` passed 32 tests
  with the private microphone device test ignored.
- A temporary integration test ran five share cycles against a disposable
  server, with private PipeWire sockets, silent output, a test pattern and
  a microphone tone. Verified normal start, stop during a stalled rescan,
  a stalled recorder probe, a stalled list probe and successful restart.
  Checked helper PIDs disappeared, the viewer received picture and voice
  during both startup failures, and the server removed both producers on
  stop. No physical devices or desktop audio were captured.

### Server settings

- Previously, saving a name over an invalid UTF-8 file removed the original
  contents. One bounded worker now orders admin saves and watcher reloads.
  A save stages a synced file in the same directory and checks the original
  contents again before renaming. Missing files use no-clobber creation.
  Invalid files, read-only targets and symlinks are never replaced.
- The SQLite update stays uncommitted until replacement succeeds. The
  rename and database commit are separate operations. After interruption
  between them the file is authoritative for mirrored keys on reload or
  restart. A separate editor can still race the final comparison and rename.
  Mount the writable data directory so the filesystem can replace the file.
- `cargo test --locked -p server settings_file` reproduced the overwrite
  before the fix. The final suite covered invalid files, permissions,
  simultaneous panel writes, pending external edits, stale snapshots,
  interrupted staging, SQL failure and recovery after rename.

### Server shutdown

- A temporary Linux harness ran the binary as PID 1 with
  `unshare --user --map-root-user --pid --fork --kill-child`, local
  sockets and fresh data. The original process ignored SIGTERM. After
  the fix SIGTERM and SIGINT each finished an in-flight HTTP request,
  sent close code 1001 to both signed-in and pre-login WebSockets and
  exited 0 in about 0.16 s. With an intentionally incomplete HTTP body
  the server exited 0 after 7.04 s. The seven-second drain budget leaves
  room for process teardown before a ten-second container stop deadline.
- `cargo test --locked -p server --test shutdown` exercises the signal,
  a pending WebSocket login and an HTTP request paused after 100 Continue.
  `cargo test --locked -p server` passed 86 unit tests and this integration
  test. Docker socket access was denied. The packaged image still needs
  the [stop and restart check](../CHECKLIST.md#server-and-docker).

### Build and rollback

The following passed. Windows, macOS, live browser media and a production
deployment were not exercised.

```sh
cargo check --locked -p app --no-default-features --features native,vaapi
cargo check --locked -p app --no-default-features --features web --target wasm32-unknown-unknown
cargo clippy --locked -p server -p voice-engine --all-targets -- -D warnings
cargo fmt --all --check
git diff --check
```

No schema, protocol or dependency version changes. If the audio probes
regress, use the previous Linux client. For a server regression, stop
promotion, retain the database and configuration together, and return
to the previous compatible server image. Check the last saved settings
before restart and verify sign-in afterward.

## Settings Close button after scrolling

2026-12-24, Linux ARM64. Blitz added the scroll offset before checking
the pointer against the visible pane. A hidden control could then take
the click on **Close**. Hit testing now checks the fixed bounds first
and still allows children to receive clicks where overflow is visible.

- `cargo test --locked -p blitz-dom --lib scrolled_controls_cannot_intercept_the_close_button`
  initially selected the clipped control (node 4) instead of Close
  (node 2). After the fix `cargo test --locked -p blitz-dom --lib`
  passed all 13 tests.
- A temporary headless Blitz fixture using `crates/app/assets/main.css`
  and the Settings grid reproduced the issue with the old renderer at
  360 px. With the fix, Close kept its hover and click target through
  five scroll steps at 360, 719, 720, 1024, 1200 and 1600 px widths.
- `cargo test --locked -p app --no-default-features --features native,vaapi`
  with a temporary config directory passed 55 tests, 2 ignored.
- `cargo check --locked -p app --no-default-features --features native,vaapi`,
  `cargo fmt --all --check` and `git diff --check` passed. The browser
  build does not use Blitz. No packaged desktop or browser UI was tested.

## Screen-share failures and client checks

2026-12-24, Linux ARM64, working tree based on `c25f064`, Rust 1.100.1.
On the original native path, rejecting `voice.produce` left the synthetic
screen source running. Dropping the reply after publication left the
start pending at the test's 12 s limit. A user could believe sharing
had stopped while the client was still capturing.

Native screen publication now has a 5 s reply deadline. On failure the
same operation stops capture, detaches the sender and closes the producer.
The client blocks replacement until cleanup completes and offers **Retry
stopping share** if cleanup fails. A duplicate start leaves a working
share alone. No change to signaling messages or browser capture.

- `cargo build --locked -p server -j 6` with a temporary Python environment
  and target directory, then `cargo test --locked -p voice-engine --test
  live -- --ignored --test-threads=1` against a disposable local server
  and two test users. All 7 passed, including rejection, reply loss after
  observed server publication and a refused close. The viewer received the
  microphone tone and a different-sized replacement screen. Synthetic
  video and silent output do not verify an OS capture indicator.
- `cargo test --locked -p voice-engine --lib` passed 30 tests, 1 ignored.
  The recorder probe covers success, failure and a missing executable.
  A temporary integration test used private PipeWire and pipewire-pulse
  sockets with no desktop streams. Two cycles added and removed a screen
  audio producer. On the third, a wrapper exited 1 for `parec --version`.
  The picture and microphone continued without a screen audio producer.
  Real system sound and hung subprocesses remain untested.
- `cargo test --locked -p app --no-default-features --features native,vaapi`
  passed 55 tests, 2 ignored. Three saved sign-in tests first failed on
  a read-only config directory. The suite passed with a temporary
  `XDG_CONFIG_HOME` and an isolated D-Bus address. Storage help now
  describes original image retention. Keys and save logic are unchanged.
  Desktop and web form layout and the retry button still need UI checks.
- `cargo fmt --all --check`, `git diff --check` and both Clippy commands passed.

```sh
cargo clippy --locked -p app -p voice-engine --no-default-features --features app/native,app/vaapi --all-targets -- -D warnings
cargo clippy --locked --target wasm32-unknown-unknown -p app --no-default-features --features web -- -D warnings
```

The new Wasm CI step passed locally with Node 24.22.3 and 26.13.1.
An empty target directory took 2.4 s to build with dependencies cached
and the harness took 0.2 s. Hosted CI duration remains unknown. The
harness checks RNNoise, gating, microphone dynamics, playback gain,
48 kHz readiness and the 44.1 kHz fallback.

```sh
cargo build --locked --release -p rnnoise-worklet --target wasm32-unknown-unknown
node tools/web-voice-check/check-worklets.mjs target/wasm32-unknown-unknown/release/rnnoise_worklet.wasm
```

### Linux ARM64 AppImage size experiment

Compared two private repacks of the same installed AppImage. Its source
revision was unverified. The original SHA-256 was
`6003c10d32673621e86b88df41256fd7a406690e6a52d59ac1b1a4fb3657c80b`.
Used `unsquashfs -o 936456` for this runtime, `llvm-strip --strip-all`
on the candidate's `usr/bin/accordance` only, then `mksquashfs` 4.7.5
with `-all-root -comp gzip -b 131072 -all-time 0 -mkfs-time 0` for both.
Both used the original runtime prefix. `diff --no-dereference -qr` on
the unpacked copies found only the executable differed.

| ARM64 artifact | Baseline bytes | Stripped bytes | Reduction |
|---|---:|---:|---:|
| Executable | 105,650,144 | 74,426,600 | 29.55% |
| AppImage | 130,226,696 | 122,976,776 | 5.57% |

Both kept build ID `823be9df562a221966743afdf3e7a99d0e841e30`.
`addr2line -Cfe` on the original resolved `0x68e7f4` to
`accordance::main`, without source lines. Both returned
`--appimage-version` and kept a window open for 3 s after launch under
headless Sway with `APPIMAGE_EXTRACT_AND_RUN=1`.

Keep release packaging unchanged. Repeat on a known release build for
ARM64 and x64, retain matching symbols, and verify crash diagnosis,
sign-in, updates, repeated calls and 1080p30 sharing before adoption.
No Windows, macOS, physical capture or packaged call checks were run.

## Responsive sidebars

2026-12-20. Channels, members and Settings use a single local width.
The client temporarily limits the width to leave at least 480 px for
chat when panels are docked. Explicit grid placement keeps the native
renderer from allocating a column for a hidden element.

- Rebuilt the web client as below. The temporary Chromium harness
  (`python3 /tmp/ws-web.py`) passed at 320, 390, 719, 720, 959, 960,
  1199, 1200 and 1440 px. Checked drawer dismissal, collapsing members,
  resizing from both edges, reload, keyboard adjustment, reset and
  restoring the saved width after a temporary clamp. Repeated
  `python3 /tmp/settings-browser.py` successfully for all 78 cases.
- `cargo build --locked -p app --bin accordance --no-default-features
  --features native,vaapi` and `bash /tmp/ws-virtual.sh` exercised
  Blitz in a temporary Linux KWin/Xwayland session with a local server.
  A drag from 250 to 300 px persisted 300 px and Settings matched it.
  Checked the grid at 1280, 1000 and 720 px. At 720 px the members
  drawer initially opened as a sliver. Spanning the grid and limiting
  width against the viewport restored the 300 px drawer. Verified
  Escape dismissal and repeated the Chromium checks with drawer width
  assertions. In Audio, Escape closed
  the microphone picker and left Settings open.
- Repeated the app test command below with 53 passed and two ignored.
  Strict app Clippy passed for native and wasm web. The default WebView
  build passed `cargo check --locked -p app`. No live calls, physical
  touch, Windows, macOS or release builds tested in this pass.

## Shared form controls

2026-12-20. The app shares modal, switch, device and setting pickers in
`crates/app/src/controls.rs`. Form actions and fields have a 40 px
minimum height, rising to 44 px below 720 px. The modal body scrolls
separately from its header. On Blitz, Escape dismisses an open picker
before the surrounding dialog.

- `cargo build --locked -p app --no-default-features --features web
  --target wasm32-unknown-unknown` and `wasm-bindgen --target web`
  produced the browser client for the temporary local harness described
  below. Rechecked all 78 page and width combinations. Changed Appearance
  dropdowns and Audio switches, opened and closed the profile and branding
  dialogs at all six widths, and scrolled branding at 320 × 260. No page
  overflow or unexpected Settings dismissal was observed.
- `cargo test --locked -p app --bin accordance --no-default-features
  --features native,vaapi` passed 51 tests with two ignored. App Clippy
  with `-D warnings` passed for native and web. `cargo check --locked
  -p app` passed for the WebView build. See the sidebar checks above
  for the subsequent native picker test.

## Settings layout

2026-12-20. Settings occupies the full workspace while open. The channel,
member and Settings sidebars share a width of 22% clamped to 172–250
logical pixels. Below 720 px the Settings navigation becomes a horizontal
strip. The title and Close button stay visible above both scroll areas.
All pages use the same centered content column capped at 960 px including
padding. Changing pages replaces the scroll container so the next page
opens at its heading.

- Built with `cargo build --locked -p app --target wasm32-unknown-unknown
  --no-default-features --features web` and packaged with `wasm-bindgen
  --target web`. A temporary Playwright harness ran the client in headless
  Chromium against a disposable local server. A test owner opened all 13
  pages at 320, 390, 719, 720, 960 and 1440 px. At each width the page
  dimensions matched, content stayed within the viewport, and switching
  pages reset vertical scroll. Verified horizontal tab scrolling below
  720 px, the 720 × 520 desktop minimum, Close and Escape.
- `cargo test --locked -p app --bin accordance --no-default-features
  --features native,vaapi` passed 51 tests with two ignored. App Clippy
  passed with `-D warnings` for native and web. Native window resizing,
  touch devices, Windows and macOS still need manual verification.

## Push-to-talk

2026-12-20. Settings → Audio saves Off (default), F8 or F9 for the
next voice join. Bindings apply to the focused app only. A held key
must not leak speech after a missed release or reconnect. Join muted,
ignore repeats and synthetic presses, and clear the hold on focus loss,
deafen, moderator mute and leave. Private preview blocks opening the
track. Applying the local track change does not wait on signaling. One
request runs at a time with at most one pending state for the current call.

Linux checks with locked dependencies

- `cargo test --locked -p app --bin accordance --no-default-features --features native,vaapi`
  passed 51 tests. The network updater and live test were ignored.
- Ran the same test binary with `push_to_talk::live --ignored` against
  a temporary local server with two generated test accounts. The Dioxus
  harness drove the key handlers directly. The listener heard a synthetic
  tone during each hold and silence after key release and simulated
  focus loss. Component teardown also muted the local track.
- `cargo test --locked -p voice-engine --lib` passed 29 tests, with the
  isolated device test ignored. `cargo check --locked -p app --target
  wasm32-unknown-unknown --no-default-features --features web` passed.
  Native and web app Clippy passed with `-D warnings`. The desktop
  WebView build passed `cargo check --locked -p app`.

Physical key delivery, actual window focus transitions, browser calls,
moderation, Windows and macOS still need manual checks.

## Private microphone test

2026-12-20. Merged voice recovery, screen shutdown and microphone settings
into dev, retaining the echo fix. Settings → Audio records up to five
seconds of mono audio in memory. The original can be replayed with the
current noise suppression, gates and dynamics. Device echo cancellation
and automatic gain depend on live capture and are excluded from replay.

The risks are leaking playback into an open microphone or shared system
audio and keeping a device open after navigation. Require a muted call
track and no active share. Block join, unmute and sharing during a test.
Use a separate native device transport or a local browser audio graph.
Keep the clip out of signaling, logs and files. Drop it on input change,
deletion or leaving Audio. Stop late browser permission grants as well.

Linux checks used synthetic or public test audio and isolated devices.

- `cargo test --locked -p voice-engine -p speech-gate -p mediasoup-signaling --lib`
  passed after the merge (39 tests).
- `cargo check --locked -p app --no-default-features --features native,vaapi`
  and the same check with `--target wasm32-unknown-unknown --features web`
  in place of the native features passed. Voice-engine library Clippy
  passed on both targets with `-D warnings`.
- `node tools/web-voice-check/check-worklets.mjs` passed with the release
  worklet. A temporary headless Chromium harness verified a full clip,
  early stop, selected and missing inputs, both replays, unchanged raw
  samples and track cleanup with fake capture and muted output.
- `cargo test --locked -p voice-engine --lib private_device_cycle -- --ignored`
  with ACCORDANCE_PREVIEW_INPUT and ACCORDANCE_PREVIEW_OUTPUT pointing to
  isolated PipeWire devices passed full capture, both replays, invalid
  device and early stop checks.
- `cargo test --locked -p voice-engine --lib` passed 29 tests. The
  device test above ran separately. `cargo test --locked -p app --bin
  accordance --no-default-features --features native,vaapi` passed 50
  tests with one ignored.
- Built `accordance-server` locally and ran the test binary from
  `cargo test --locked -p voice-engine --test live --no-run` with
  `--ignored --test-threads=1`, two temporary accounts and the virtual
  devices above. All four passed. During capture and both playbacks,
  the remote listener stayed below 0.01 RMS and heard voice after
  unmute. Four screen share cycles preserved the mic state. Failed
  join recovery and stream recovery passed. After this run, native
  playback gained 30 ms of silence to drain the processor. The separate
  device test passed again with that change.

Physical devices, manual Settings interactions, a browser call with
another listener, Windows and macOS remain unverified.

## Inline message editing

2026-12-04. Authors can open the pencil beside the reaction button on an
editable message. The floppy-disk icon saves and the X or Escape cancels.
Failed saves keep the draft. The trash icon retains the existing message
delete permissions and confirmation. Attachments stay in place while the
text is edited.

The client sends `messages.edit` with `messageId` and escaped HTML `content`
using the same plain-text encoding as the composer. Editing rich content
through this client saves the visible text in that format. The existing
`messages.onUpdate` subscription applies the server's update.

- `cargo test --locked --offline -p accordance-api --lib types::chat_tests`
  passed against the reference chat fixture, including the `editable` flag.
- `cargo check --locked --offline -p app --no-default-features --features "native vaapi"`
  and `cargo check --locked --offline -p app --target wasm32-unknown-unknown --no-default-features --features web`
  passed.
- `cargo test --locked --offline -p blitz-dom -p app --no-default-features --features app/native --lib growing_textarea_wraps_caps_and_resets`
  passed with native autofocus enabled.
- Live handover check is still open. In an author and a second viewer session,
  save a multiline edit, verify both timelines update and an existing
  attachment remains, then verify cancel and confirmed delete. Check the
  native editor's focus and the absence of an edit button for the viewer.
  Windows and macOS builds were not run.

## Chat composer wrapping

2026-12-04. The composer wraps at the available width between its controls.
The native Blitz textarea measures the wrapped editor layout. The browser
uses a hidden sizing element with the same text metrics. Both cap the
visible field at three lines.

- `cargo test --locked --offline -p blitz-dom --lib` passed all seven tests,
  including wrapping a long word, the height cap, wheel scrolling, thumb
  dragging, and resetting the field.
- `cargo check --locked --offline -p app --no-default-features --features "native vaapi"`
  and `cargo check --locked --offline -p app --target wasm32-unknown-unknown --no-default-features --features web`
  passed.
- A headless Chromium layout check using the app CSS passed for one, two,
  and three lines, a trailing newline, a long word at reduced width, and
  resetting the field. Live chat in the native window and Windows/macOS
  builds were not checked.

## TrueNAS SCALE Custom App

2026-12-04. `docker compose -f docker/truenas.yaml config --format json`
validated the app definition, including loopback-only HTTP, direct TCP and UDP
media, and two pre-existing host datasets. The Docker daemon socket denied
access on the development machine. Live installation and upgrade on TrueNAS
were not checked.

## Unraid template URLs

2026-12-04. `curl -sSL` returned HTTP 404 for the icon and XML at the old
`Zazen9/accordance-rs` URLs and HTTP 200 at `Zazen9/Accordance`. The icon's
response was `image/png`. Updated the Unraid template and parsed it with
Python's XML parser. Updated the website's template links and refreshed the
offline docs bundle with `tools/website/package.py --refresh-docs`, which
validated 11 guides. Reloading an existing Unraid installation was not tested.

## Linux clipboard

2026-12-04. Blitz uses arboard's Wayland data-control backend when available
and retains its X11 fallback. It keeps the clipboard owner alive while the
app runs. Native chat has a Copy text action. The sign-in password and setup
token still accept paste, with copy and cut blocked in the app.

- `cargo check --locked --offline -p app --no-default-features --features "native vaapi"` passed.
- `cargo check --locked --offline -p app --target wasm32-unknown-unknown --no-default-features --features web` passed.
- Text round-tripped between processes on an isolated Hyprland Wayland
  socket and on Xvfb with both Wayland variables unset. The locally repacked
  x64 AppImage also started and quit through the tray with status 0.

The clipboard test verified the backend directly. It did not verify the
entire chat keyboard interaction on a live server.

## Chat unread counts and notification cooldown

2026-12-04. The client initializes unread counts from the join response and
increments on new top-level messages from other users. A focused text chat
or DM hides its badge and acknowledges unread messages through the existing
server API. Absolute read-state events reflect reads from other sessions.
Per-device mutes are scoped to the server and account. They hide the badge
and suppress DM alerts while preserving unread counts. Notification cooldown
limits background desktop DM banners across chats, with Off or 2–5 minutes.
Suppressed banners do not replay. Sidebar counts stay current.

- `cargo test --locked --offline -p accordance-api reads_unread_counts_from_join`
  passed the join payload check, including responses without read states.
- `cargo test --locked --offline -p app --no-default-features --features native notifications::tests`
  passed the mute and cooldown tests with the local libxdo link path.
- `cargo check --locked --offline -p app --target wasm32-unknown-unknown --no-default-features --features web` passed.

Live multi-client read and notification delivery checks were not run.

## Automatic screen-share bitrate

2026-12-04. The share dialog defaults to Auto. It scales the existing
1080p30 ceiling of 6 Mb/s by pixel throughput, rounds to 0.5 Mb/s and clamps
to the existing 2.5–16 Mb/s range. The selected ceiling uses the existing
browser and native signaling paths. Older preferences start in Auto and
retain their stored manual bitrate. Real-share readability and motion
calibration remain open.

- `cargo test --locked --offline -p app --no-default-features --features native prefs::tests::share_bitrate_defaults_to_auto_and_preserves_the_manual_value`
  passed with the local libxdo link path.
- `cargo check --locked --offline -p app --target wasm32-unknown-unknown --no-default-features --features web` passed.

## Wayland tray quit

2026-12-04. Three x64 AppImage core dumps on Omarchy showed Mesa EGL calling
into Wayland during exit. Dioxus keeps a renderer clone outside its event loop,
and wgpu's EGL backend borrows the loop's display. The Blitz launch now retains
an owned Wayland display handle until Dioxus returns.

- `cargo check --locked --offline -p app --no-default-features --features "native vaapi"`
  and the corresponding `cargo build ... --bin accordance` passed.
- The locally repacked x64 AppImage exited with status 0 on two native Wayland
  tray quits and one XWayland tray quit through the desktop D-Bus menu endpoint.
  A default-backend `WAYLAND_DEBUG=client` trace showed Mesa EGL tearing down.
- Forcing `WGPU_BACKEND=gl` hit a Vello shader initialization panic before quit.
  ARM64 and the release packaging workflow were not exercised.

## Attachment preview spacing

2026-12-04. Attachment previews stack below the file controls, and timeline
children keep their content height inside the scroll area. A headless Chromium
fixture using the shared stylesheet verified that 82 px placeholders cleared
the next message and day divider at 180, 340 and 720 px chat widths.
The packaged Blitz client and live Unraid avatar files were not checked.

## Message reactions and emoji uploads

2026-12-04. Text chat uses the existing reaction mutation and message update
subscription. The server emoji picker returns the same catalog included at
join and requires an authenticated session with `REACT_TO_MESSAGES`. The
server still checks channel access before any reaction write. The management
catalog and emoji uploads retain `MANAGE_EMOJIS`.

Emoji settings accept up to 20 images per selection, bounded to 5 MiB per
image and 20 MiB total. The bundled OpenMoji starter pack contains eight
unmodified CC BY-SA 4.0 PNGs and skips names already present on the server.
The default Member role keeps its existing permissions.

- `cargo test --locked --offline -p accordance-api -p server` passed 60 tests,
  including the reaction catalog permission and custom reaction toggle test.
- `cargo check --locked --offline -p app --no-default-features --features native` passed.
- `cargo check --locked --offline -p app --target wasm32-unknown-unknown --no-default-features --features web` passed.

Packaged-client interaction, a live upload and a multi-client reaction session
were not checked.

A headless Chromium fixture confirmed that the reaction icon, timestamp and
message actions share a vertical center. Packaged Blitz alignment was not checked.

## Storage filesystem metrics

2026-12-04. The server queries the configured storage path directly with
`statvfs`. The previous device-name filter could skip a userspace filesystem
and report an unrelated mount. `cargo check --locked -p server` passed.
Live Unraid storage was not checked.

## Compact chat previews

2026-12-04. Chat presents image attachments and server-provided link metadata
in 270 × 82 CSS pixel cards that shrink to fit narrow chat panes. Link artwork
uses the server's signed proxy. Video links use available artwork and a play
indicator. Native automatic image previews fetch up to 512 KiB per image with
four concurrent requests, with manual expansion available for larger images.
The download control sits directly to the right of the attachment filename.

- `cargo test --locked --offline -p accordance-api` passed 10 tests.
- `cargo test --locked --offline -p app` passed 23 tests with the temporary
  signature-verified libxdo used for the desktop link.
- `cargo check --locked --offline -p app --no-default-features --features "native vaapi"` passed.
- `cargo check --locked --offline -p app --target wasm32-unknown-unknown --no-default-features --features web` passed.
- A headless Chromium layout fixture verified card dimensions at 340 px and
  180 px chat widths and checked download-button adjacency.

Live preview fetching and visual inspection in the packaged clients were not run.

## Attachment downloads and chat typography

2026-12-04. Attachment preview, download, and delete use SVG buttons. Desktop
downloads stream through the authenticated attachment endpoint and replace the
destination only on success. Web downloads use the browser's save flow. Chat
font and size are client preferences. The font files and licenses are bundled.

- `cargo test --locked --offline -p accordance-api` passed 10 tests, including an
  interrupted transfer that left its existing destination intact.
- `cargo test --locked --offline -p server` passed 50 tests.
- `cargo test --locked --offline -p app` passed 23 tests using Arch's signed
  libxdo in a temporary directory on the linker and runtime library paths.
- `cargo check --locked --offline -p app --no-default-features --features "native vaapi"` passed.
- `cargo check --locked --offline -p app --target wasm32-unknown-unknown --no-default-features --features web` passed.
- Headless Chromium loaded all three fonts from the generated stylesheet offline.

The interactive Save As dialog and Windows and macOS clients were not exercised.

## Ownership and channel access

2026-12-04. Owner claims and transfers enforce a single owner. Existing
multi-owner servers keep their assignments until an owner chooses the sole
owner in Moderation. Channel visibility gates admin reads and writes, unread
counts, attachment metadata and message events. DM access requires membership.

- `cargo test --locked --offline -p server` passed all 50 tests, including legacy
  owner consolidation and private-channel and DM filtering.
- `cargo check --locked --offline -p app` passed on Linux.
- `cargo check --locked --offline -p app --target wasm32-unknown-unknown --no-default-features --features web` passed.

Live UI and voice calls, Windows and macOS were not exercised.

## Release v0.1.2

2026-12-04. Tag `v0.1.2` on `cb9d296` (PR #9 merge), pre-release. Runs:
AppImage `47307042676`, Docker `47306123218`, Windows `47306122988`, website
`47306122865`, all green. Assets: x64/ARM64 AppImages +
`accordance-linux-SHA256SUMS`, Windows installer + `.sha256`,
`accordance-website.zip`; downloads pass `sha256sum -c`. Contains
session-checked attachments, permanent account deletion, chat spacing fix,
motion-latency encoding, share accent frame, presence sidebar. Not included:
tag-trigger change `5a5c4dc`. `main` CI failed Clippy (`items after a test
module`, `crates/accordance-api/src/http.rs`).

User reported the image running on Unraid and a passing install, restart,
upgrade and rollback rehearsal on disposable volumes. `v0.1.0` (`52d78fc6`,
run `47242428408`) failed on the tray-icon path, fixed in `79fbc9c`.

Chat spacing: Blitz counted Dioxus comment placeholders in the flex gap; the
stylesheet now spaces adjacent elements. Headless top padding 156 → 24 CSS
px, 22 px between messages.

## Attachment sessions

2026-12-04. Bearer links replaced by authenticated, permission-checked
downloads. Browser sign-in sets a one-hour HttpOnly attachment cookie with
its own signing scope. Authors and members with message-management
permission can delete messages/attachments live. Server regression covers
copied legacy links, revoked/expired credentials, private DM access and
byte ranges; anonymous requests get 401.

Previews keep natural size (Blitz stretches block/flex images, so the preview
sits inline in a full-width frame); headless Blitz and Chromium measured
matching sizes. Click-to-preview rendered on a debug XWayland build
(`xdotool` can't move the pointer under KWin; use uinput). Blitz has no
in-window video playback; shared videos open in the authenticated browser.
Live deletion passed on the x64 AppImage (XWayland) and Chromium. Web build:
Dioxus CLI 0.7.10,
`dx build --package app --platform web --no-default-features --features web --locked`.

## Account deletion and startup refusal

2026-12-03. Both removal routes, including legacy `wipe: false`, permanently
purge the account; upgraded servers also purge the old placeholder. Files are
queued for retryable disk removal; others' replies in shared channels
survive. 45 server tests passed; startup purge passed on a copied disposable
database. Still open: open-DM removal and a run on copied Unraid volumes.
Code: [removal RPC](../crates/server/src/trpc/accounts.rs),
[purge](../crates/server/src/db/account_deletion.rs).

Startup errors distinguish credential rejection from outages. WebSocket
sign-in deadline is 60 s; the error arrives before the socket closes. A
failed connection must preserve other sessions and saved sign-in; track
media-only failures separately.

## Screen-share motion latency

2026-12-04. A 500 ms H.264 rate buffer let VA-API front-load bits on motion
and keep a backlog. `vaapi::tests::motion_latency` (synthetic panning
2560×1440 → 1080p30, 4 Mb/s, link simulated at target rate): median link delay
181 ms (p95 209, largest frame 2.8× budget) → 34 ms (p95 37, 1.4×) with a
67 ms buffer (two frames). libx264: 61 → 28 ms, ~16% under rate.

`FrameBudget` skips a capture when the sent stream is >100 ms ahead of the
bitrate; keyframes always go.

Encoder selection (`voice-engine/src/gpu.rs`) reads each render node's PCI
vendor, driver and connected outputs from `/sys/class/drm`. Display-driving
GPU first; NVIDIA proprietary → NVENC; AMD, Intel, nouveau → VA-API on their
own node; libx264 last. The opened encoder is reused on reopen.
`ACCORDANCE_SCREEN_GPU=nvidia|amd|intel` or a render-node path overrides. Dev
laptop (Quadro RTX 3000 + Intel UHD on the panel) defaults to Intel VA-API;
its default VA-API node was NVIDIA's decode-only driver, which previously
forced libx264.

NVENC: BGRA → CUDA, `scale_cuda` (keeps BGRA), NVENC converts; without
`scale_cuda`, CPU scaling. Baseline, p4, `tune=ull`, CBR, `multipass=qres`,
`zerolatency`, `delay=0`, `forced-idr`, `no-scenecut`; Constrained Baseline
4.2 like VA-API. Same synthetic test with `FrameBudget`:

| Encoder | Median / p95 delay | Largest frame | Encode/frame |
| --- | --- | --- | --- |
| Intel VA-API | 34 / 40 ms | 1.4× | 19.6 ms |
| NVENC, CUDA scaling | 33 / 40 ms | 1.7× | 11.6 ms |
| NVENC, CPU scaling | 33 / 36 ms | 1.7× | 31.4 ms |
| libx264 | 28 / 33 ms (16% under rate) | 1.6× | 26.9 ms |

Without `multipass=qres` NVENC was 53 / 67 ms. CUDA route CPU cost ≈3.6 ms per
1440p frame vs ≈25 ms CPU scaling. libx264 and NVENC change bitrate in place
(FFmpeg's NVENC still forces a keyframe per change); VA-API reopens with a
keyframe.

Blitz draws a 2 px `--accent` frame around the letterboxed share (rounded in
call view, square in full screen). Pending: real shares and visual checks
with a fast game/video at 1080p30, `ACCORDANCE_DEBUG_ENCODE=1` on the sender
and `ACCORDANCE_BLITZ_VIDEO_STATS=1` on the receiver; text readable after a
keyframe.

Earlier: a real portal run encoded 2560×1533 at 1804×1080 ~60 fps with
readable text (not the current packaged app). Idle RSS was higher with the
video tile mounted. Bundled Ubuntu `libva` failed on CachyOS; host lib worked.
Use comparable runs before accepting performance claims.

## Voice connectivity evidence

- Mediasoup transport-drop deadlock reproduced; cleanup moved to Tokio, three
  live runs pass (`dc9a26a`). Not yet shown in the deployed image; the
  historical Unraid hang remains unconfirmed.
- Firefox needs a numeric LAN candidate (hostname-only and loopback timed
  out). Firefox `AudioContext` cleanup fixed.
- 2026-12-04, uncommitted: the server resolves `webRtc.announcedAddress` on
  each new transport and sends a numeric copy of each named candidate, ranked
  just below it (`add_resolved_candidates`, 2 s timeout, name alone if it
  fails), since Firefox drops named candidates. Unit test passes; not yet
  tried from Firefox.
- Native: named ICE candidates are resolved before libwebrtc gets the SDP
  (fixed `localhost` announcement). Failed joins clean up and retry.
- Unraid: HTTPS and TCP 40000 answered; UDP probe inconclusive. Joins
  initially failed, later succeeded on desktop. If it fails again, capture
  only the `voice: WebRTC on … announcing …` startup line.
- Server pings after 30 s idle, closes after 10 s more silence. Untested:
  proxy drops, graceful close, two sessions, reconnect racing cleanup.

## Linux desktop tray and microphone

2026-12-03. With a tray host, **X** hides (X11) or minimizes (Wayland) and
the call continues; menu has **Show**/**Quit**. Passed on Plasma XWayland;
without a tray host **X** exits cleanly. Noise gate range −72 to 0 dBFS; the
meter reads after processing, before the gate. `mic_stress` passed all 16
join/mute combinations on a PipeWire virtual mic. Voice dock buttons 44×44 px,
24 px icons.

## Windows bring-up

2026-12-03, Windows 11 Pro 10.0.26200, RTX 3070 Ti laptop.

- Toolchain: Rust 1.100.1 MSVC, VS Build Tools 17.14 (MSVC 14.44, SDK
  10.0.26100), Python 3.12.10, NSIS 3.13. No Python → `stylo` "Can't find
  python"; no `crt-static` → LNK2038.
- Debug app joined voice and sent audio; receiving unverified. UI confirmed
  by user.
- `windows_probe` lists H.264 send; release build captured 90 frames in 3 s at
  2560×1440. The first enumerated window gave 1×1 frames: the picker must
  skip or explain unusable windows. Share needed the first screen picked by
  default.
- Speaking light reads the mic directly every 30 ms (user confirmed). Blitz
  `cover`/`contain` swap on voice backgrounds fixed, not yet seen in app.
- Tray script and silent NSIS install/reinstall/uninstall passed on the dev
  PC; install/uninstall exit code 2 while the app runs. Installer 15.8 MB,
  unsigned. CI Windows checks and installer workflow pass.

## Windows NVENC

2026-12-04, Windows 11 Pro, RTX 3070 Ti laptop (driver 32.0.16.1088),
BtbN FFmpeg `n9.1-7-gb19b76de55-20261203` LGPL shared.

- Same encoder code as Linux (`vaapi.rs`): CUDA upload + `scale_cuda`, else
  CPU scaling; `RateFollower`, `FrameBudget`, same NVENC options. Capture stays
  libwebrtc's (`screen/windows.rs`); unchanged pictures are re-encoded every
  500 ms and at once on a keyframe request.
- `native.rs` probes NVENC once per process (a 320×180 encoder) and picks the
  pass-through source only for H.264 shares not set to Software.
- libwebrtc's `webrtc.lib` defines `avcodec_*`/`av_*` (its H.264 decoder).
  Linked normally, our calls bound to it: "no h264_nvenc", CUDA device ENOMEM,
  while `avfilter`/`swscale` came from the real DLLs. `ffmpeg_dll.rs` loads
  `avutil-61`, `avcodec-63`, `avfilter-12`, `swscale-10` from the exe's folder
  (or `ACCORDANCE_FFMPEG_DIR`) and calls by address; the exe imports no
  FFmpeg DLL, so it starts without them.
- `bindgen` overflows the 1 MiB stack unoptimized; workspace profiles build
  `bindgen` and `ffmpeg-sys-next` at `opt-level = 3`.
- `motion_latency` (release, 2560×1440 → 1080p30, 4 Mb/s):

| Encoder | Median / p95 / max delay | Largest frame | Encode/frame |
| --- | --- | --- | --- |
| NVENC, CUDA scaling | 33 / 39 / 56 ms | 1.7× | 6.4 ms |
| NVENC, CPU scaling | 33 / 37 / 56 ms | 1.7× | 12.3 ms |

  Bitrate change in place: 16.7 kB → 6.4 kB a frame, one forced keyframe.
  libwebrtc's software path not measured for comparison.
- Installer 15.9 MB → 63.6 MB with `avutil`, `avcodec`, `avfilter`,
  `avformat`, `swresample`, `swscale` (`avfilter` needs `avformat`) and
  `FFmpeg-LICENSE.txt`. Dropping CUDA scaling would drop `avfilter` and
  `avformat`.
- Open: a real share (`ACCORDANCE_DEBUG_ENCODE=1`), CI on GitHub, Linux build
  of the shared code (cfg changes only), the fallback without NVIDIA or DLLs,
  and pinning the FFmpeg archive (BtbN's `latest` 9.1 is rebuilt per patch).

## Updates and About

Built 2026-12-04 on `windows` and released in `v0.1.5`. The user confirmed
that an AppImage update replaced the file and opened the new version on
Omarchy. The Downloads AppImage's mtime and `coredumpctl info 78547` put the
replacement and a Mesa EGL → Wayland SIGSEGV from the outgoing process in
the same second. The updater uses the tray Quit handler, and neither
`v0.1.4` nor `v0.1.5` contains the Wayland display-lifetime fix. A tagged
AppImage-to-AppImage run with that fix and the Windows update remain open.

- **Version:** `ACCORDANCE_VERSION` (the tag) sets the client's version
  (`crates/app/build.rs`), the Windows file version, the installer version
  (pre-release suffix dropped) and the server's `serverVersion`
  (`crates/server/build.rs`, Docker build-arg). Without it a build reports
  the package version as a "Development build" and never checks. Before
  this, every release reported `0.1.0`.
- **Check:** `GET api.github.com/repos/Zazen9/Accordance/releases`, 15 s after
  launch and every 6 h, while Settings → About → "Check automatically" is on.
  Pre-releases count by default, since every release so far is one.
- **Install:** the Windows installer is used when the app runs from
  `%LOCALAPPDATA%\Programs\Accordance`; an AppImage when `$APPIMAGE` is set.
  Anything else only links to the release. The download is checked against
  the release's `.sha256` / `SHA256SUMS`, which come from the same release:
  this guards against corruption, not a compromised release.
  Windows runs `setup.exe /S /RELAUNCH` and quits; the installer waits up to
  30 s for the tray window to close, then starts the new version. An
  AppImage replaces itself and starts the new copy.
- **Tests:** unit tests for picking releases and reading checksum files; the
  ignored `real_releases_have_the_updater_files` found `v0.1.4` with the
  installer, both AppImages and both checksum files. The installer script
  builds with `/WX`. The server's change could not be compiled on Windows
  (mediasoup's worker does not build there); Linux CI checks it.

- **Unready releases:** `v0.1.6` was public at 19:00:52 UTC; its AppImages
  arrived 19:10:04 and the Windows installer 19:18:20 (`gh api
  .../releases/tags/v0.1.6`). A Windows client that checked in between kept
  a release without its installer for 6 h, so the notice showed "Download";
  About's manual check fetched it again and offered the install. Automatic
  checks now skip a release lacking this copy's files and retry every 5 min,
  showing it anyway after 12 tries; the manual check shows it and says the
  files are still uploading. Publishing the release only after every job
  attaches its files would also close the gap.

## Per-member volume

Built 2026-12-04 on `dev`. Right-click (Blitz has no `contextmenu`, so
`onmousedown` with the secondary button) a member in the sidebar's voice
roster or on a voice tile, not yourself: a 260 px menu with a 10 % step
slider (the noise gate's), the percentage and "Reset to 100%". Escape or a
click outside closes it.

- **Desktop:** `vendor/webrtc-sys` gains `AudioTrack::set_volume`, which
  posts `AudioSourceInterface::SetVolume` (0–10) to the signaling thread,
  where the receiver applies it as the stream's playout gain (and keeps it
  across deafen). `libwebrtc` exposes it as `RtcAudioTrack::set_volume`.
  Capped at 200 % (`voice_engine::MAX_MEMBER_VOLUME`); gain past 1 can clip.
- **Web:** `HTMLAudioElement.volume`, so 0–100 %. Boosting needs the
  element muted and the track routed through a `GainNode`, which moves
  output-device choice to `AudioContext.setSinkId` (not in Firefox).
- **Saved:** `Preferences::member_volumes`, percent by
  `notifications::scope` and user id; 100 is dropped. Passed in
  `VoiceOptions::member_volumes` at join, `Voice::set_member_volume` live.
- **Checks:** `member_volumes_are_kept_per_server_and_100_is_forgotten`;
  native, web and workspace Clippy; the app's tests link the patched
  bridge. Not run: hearing the change at 0, 50 and 200 % in a call, on
  Linux and Windows; the menu's placement near window edges in Blitz.

## RNNoise noise cancellation

Desktop built 2026-12-04 on `dev`; web not started.

- **Where:** WebRTC allows one capture post-processor, already the noise
  gate (`vendor/webrtc-sys/src/peer_connection_factory.cpp`). It now calls a
  Rust `MicrophoneDenoiser` first, through a cxx `extern "Rust"` type, when
  `MicrophoneGateState::denoise` is set (`set_microphone_denoise`, live).
  Only 48 kHz blocks of 480 samples (RNNoise's frame, WebRTC's 10 ms) are
  cleaned; any other rate passes through. Up to two channels, each with its
  own state. The level meter and gate see the cleaned signal.
- **Rust:** `voice_engine::native::denoiser` holds two `DenoiseState`s and
  one input buffer, made before the call: no allocation on the audio
  thread. Samples stay on the 16-bit PCM scale both sides use.
- **Dependency:** `nnnoiseless` 0.5.2 (BSD-3, pure Rust), default features
  off; adds `rustfft`, `realfft`, `easyfft` and their helpers to the lock.
- **Measured** (synthetic, 300 blocks, energy kept after 1 s): low-passed
  noise near -22 dBFS 0 %; white noise -20 dBFS about 60 %, -40 dBFS about
  75 % (its energy reaches past RNNoise's 20 kHz top band); a 100 Hz tone
  falls from 94 % to 42 % over 6 s. Test:
  `the_denoiser_removes_steady_noise_and_ignores_odd_blocks`.
- **Not run:** a real microphone with keyboard, fan and speech, on Linux
  and Windows; whether APM ever processes at another rate on real devices
  (then RNNoise silently does nothing); CPU on the capture thread.

## Commander

Built 2026-12-04 on branch `commander` (from `0f53565`) and merged into
`dev` after `b2918eb`, at the user's request: a crown at the top left of
each voice tile.

- **Server:** `voice.setCommander { channelId, userId | null }` takes the
  wanted end state, not a toggle, so a repeated or crossed click cannot flip
  it back. It needs `SET_COMMANDER` and access to the channel, and the
  target must be in the call. `Room::commander` changes under the room's
  lock, so there is never more than one. Leaving clears it. The
  `voiceCommanderUpdate` event goes to the room and the channel's viewers
  (`voice.onCommanderUpdate`); the voice map carries `commanderId` only when
  one is set, so the TypeScript client's answer is unchanged otherwise.
- **Permission:** `SET_COMMANDER` ("Pick the Commander", in Roles). New
  servers' owner role is seeded with it; migration
  `0046_grant_set_commander` grants it to every role holding `MOVE_MEMBERS`.
- **Client:** the crown is a button for those who may pick (outlined,
  `--secondary` with a drop shadow; gold for the Commander) and a plain
  gold mark on the Commander's tile for everyone else. The voice roster
  shows a small gold crown too. The duck is decided in the speaking loop
  (`voice::ducked_for`): the Commander is lit, unmuted and not this client.
  `Voice::set_ducked_for` scales every other voice by `COMMANDER_DUCK`
  (0.3) on top of its member volume: playout gain on the desktop, element
  volume on the web. Only changes reach the tracks.
- **Checks:** `cargo test` for server (53, three new on the room), app
  native (32, the duck decision and the commander flag), accordance-api and
  voice-engine; workspace Clippy with all targets; web Clippy for the app and
  engine; `cargo fmt`. Not run: a live call (crown visibility per role,
  switching, clearing on leave, the duck heard on desktop and web), Windows
  and the TypeScript client against the new voice-map field.

## Earlier status

Rotated-out status entries. Older history:
`git show 01886e4ada6c0caffbaddb49b29a810df523a666:docs/PLAN.md`; 2026-12-02
review in [archive](archive/2026-12-02-suggestions.md).

- 2026-12-04: Built RNNoise noise cancellation on the desktop (renamed
  switch, applies live): removes low rumble almost entirely in a synthetic
  test, keeps about 60 % of plain white noise. Not heard on a real
  microphone yet; web half next. Compressor decided: on playback.
  [Record](#rnnoise-noise-cancellation)
- 2026-12-04: Screen shares no longer sit in a wider black box: the Blitz
  canvas takes the frame's shape, and the web `<video>` sizes itself (the
  sender never padded). Unchecked live. Voice isolation is wired through on
  both clients but is WebRTC's stationary noise suppression (fans, hiss),
  not speech isolation; it also applies only from the next join. An ML
  denoiser is Requested features item 10, waiting for a decision.
- 2026-12-04: Built per-member volume: right-click a member in voice for a
  0–200 % slider (0–100 % on the web), saved per server. Needs a live check
  that the gain is heard, especially above 100 %.
  [Record](#per-member-volume)
- 2026-12-04: Settings → Audio picks the microphone and speakers. Planned,
  at the user's request: per-member volume and a compressor (Requested
  features 7–8). A Windows mic that went fuzzy and cut out is in CLEANUP,
  waiting for a log.
- 2026-12-04: Fixed the Windows update notice offering "Download" instead of
  "Update now": it checked in the 17 minutes before the installer reached
  `v0.1.6`. Automatic checks now wait for this platform's files, retrying
  every 5 min for an hour. Escape now closes Settings and the newest open
  dialog (window-wide, since Blitz only focuses text fields). Neither run in a
  release yet. [Record](#updates-and-about)
- 2026-12-04: Built the voice Commander (Requested features 6) in a
  worktree while Codex edited `dev`, then merged it (migrations 0045 and
  0046 both kept). Server, desktop and web checks pass; not tried in a call.
  [Record](#commander)
- 2026-12-04: Released the updater and About page in `v0.1.5`: tag
  versions for client and server, GitHub check every 6 h, notice with Update
  now, Later and Skip, SHA-256-checked install for the Windows installer and
  AppImage. Replaced and relaunched the AppImage on Omarchy. Clean shutdown
  of the outgoing AppImage and the Windows update are pending.
  [Record](PLAN-NOTES.md#updates-and-about)
- 2026-12-04: Planned, at the user's request: urgent in-app updates with an
  About page; share bitrate from size and fps; notification sound; ring to
  join; game status; full profiles with top 5 games.
- 2026-12-04: Windows screen shares encode with NVENC through FFmpeg (`nvenc`
  feature): synthetic 1080p30 median link delay 33 ms, as on Linux. Installer
  ships FFmpeg's DLLs (15.9 → 63.6 MB). Real share pending.
  [Record](PLAN-NOTES.md#windows-nvenc)
- 2026-12-04: Text chat supports message reactions and server emoji selection.
  Emoji settings support multi-image uploads and an OpenMoji starter pack.
  [Record](PLAN-NOTES.md#message-reactions-and-emoji-uploads)
- 2026-12-04: Released `v0.1.2` (`cb9d296`) as pre-release: x64/ARM64
  AppImages, Windows installer, website ZIP; checksums verify. Docker runs on
  Unraid; recovery rehearsed. `main` CI fails Clippy (fixed on `linux`).
  [Record](PLAN-NOTES.md#release-v012)
- 2026-12-04: Doc sweep: checks only in `CHECKLIST.md`, defects only in
  `CLEANUP.md`; added `tools/docs/check_links.py`. Later condensed all
  directive docs for context size.
- 2026-12-04: Member roster moved to a right sidebar with authenticated
  presence (5-min idle, per-session input). Builds and server presence test
  pass; packaged two-account check open.
- 2026-12-04: `v*` tags start Docker, AppImage and Windows workflows. Website
  packaging is manual but attaches its ZIP when run on a tag.
- 2026-12-04: Linux encoder follows GPU vendor (display GPU first, libx264
  last). Synthetic NVENC matched VA-API at 33 ms median; real shares pending.
  [Record](PLAN-NOTES.md#screen-share-motion-latency)
- 2026-12-04: 67 ms rate buffer cut synthetic median link delay 181 → 34 ms.
  Shares get an accent frame. Real shares pending.
- 2026-12-04: Session-checked attachment downloads, preview, live deletion.
  [Record](#attachment-sessions)
- 2026-12-03: Permanent account deletion; 60 s sign-in deadline; chat spacing
  fix. [Record](#account-deletion-and-startup-refusal)
- 2026-12-03: Release-upload job for Linux x64/ARM64; `v0.1.0` failed on tray
  icon. [Record](#release-v012)
- 2026-12-03: Mediasoup deadlock, named ICE, Firefox audio cleanup fixed
  (`dc9a26a`). [Record](#voice-connectivity-evidence)
- 2026-12-03: SQLite snapshot on `2268163` passed integrity/foreign-key
  checks; restored copy upgraded 44 → 45.
- 2026-12-03: Attachment signing made mandatory and separately scoped
  (later replaced by sessions). Unraid config not verified.
- 2026-12-03: Windows Blitz built and joined a call; tray and NSIS scripted
  checks passed. [Record](#windows-bring-up)
- 2026-12-03: Linux tray restore passed on XWayland; audio gate passed. Native
  Wayland restore open; EGL teardown SIGSEGV seen on Wayland (also in older
  AppImages).
- 2026-12-02: Startup refusal reasons preserved, partial-join cleanup fixed,
  copied SQLite upgraded through migration 45 and again from a snapshot.

## Update banner and About

- The banner and About use the same in-app installer. The banner appears
  when the platform installer and checksum are available. With automatic
  checks enabled, the updater checks again every five minutes while waiting
  for those files.
- `cargo test --locked -p app --no-default-features --features native update::tests`
  passed three tests. The live release check was skipped.
- `cargo test --locked -p app update::tests` failed to link because this
  machine lacks libxdo. Windows and AppImage installs were not run.

## Member status and dynamic activity

- The centered status picker saves Automatic, Away, Appear offline or
  Dynamic on the server account. Dynamic publishes a game or a Spotify
  track from supported desktop clients. A detected game takes priority across
  sessions. Browser clients can display activity, and the existing status
  route still returns its status-string map.
- `cargo check --locked -p app --no-default-features --features native` and
  `cargo check --locked -p app --no-default-features --features web --target wasm32-unknown-unknown`
  passed. `cargo test --locked -p server db::migrate::tests` passed all three
  migration tests. The full server test run passed 43 tests, including the
  activity tests. Eight tests could not bind a local UDP socket in the sandbox.
- Windows cross-check was blocked by DNS while fetching the Rust target.
  Live status, Steam and Spotify checks are pending.

## Browser audio processing

- The web build embeds the freestanding `rnnoise-worklet` WASM module. The
  microphone worklet processes 480 samples at a time at 48 kHz before the
  noise gate. It can switch RNNoise live and falls back to browser noise
  suppression if the module or sample rate is unavailable.
- Audio settings offer separate browser playback compressor and expander
  switches. They apply to received voice on the next join. Desktop playback
  dynamics and live desktop microphone testing remain pending.
- `cargo build --locked --release --target wasm32-unknown-unknown -p rnnoise-worklet`
  and `node tools/web-voice-check/check-worklets.mjs` exercised the actual
  WASM module, 128-sample render quanta, bypass, gate, compression, expansion
  and stereo balance. The synthetic low-pass noise retained 0.01% of its input
  power after processing. A live browser call was not run.
- The native app check and the full browser WASM build passed:
  `cargo check --locked -p app --no-default-features --features native` and
  `cargo build --locked -p app --no-default-features --features web --target wasm32-unknown-unknown`.

## Pre-upgrade snapshots and recovery

- The SQLite migrator takes a fresh snapshot in a private temporary file
  for each attempt. It opens the snapshot read-only, checks integrity,
  flushes it and publishes it without replacing an existing backup.
  Snapshot failures stop the upgrade before migration SQL runs.
- `cargo test --locked -p server db::migrate::tests` passed all five tests,
  including retry with empty, partial and stale snapshots, recovery into a
  new database file, and refusal to migrate when the backup cannot be written.
- The [Docker and Unraid guide](../website/docs/clients/docker.md) now covers
  compressed full-volume archives, uncompressed SQLite snapshots and
  recovery into fresh volumes. The shell snippets passed syntax checks,
  `docker compose -f docker/compose.yaml config --quiet` passed, and a tar/gzip
  archive round-tripped disposable Appdata and Storage files. Docker daemon
  access was denied in this environment, so no live container recovery ran.

## Desktop playback dynamics and voice soundboard

- Desktop Audio settings enable compression and downward expansion on the
  next voice join. The processor runs on the platform ADM speaker output
  after the WebRTC mix. It can reduce loud output but cannot undo clipping
  earlier in that mix.
- The voice soundboard ships with Chime, Drumroll and Fanfare. The server
  sends clip IDs only to the current room and checks speaking permissions,
  moderation mute and a two-second room cooldown. Playback is local to each
  client and respects deafen.
- `cargo test --locked -p voice-engine --lib playout::tests` passed both DSP
  tests. `cargo test --locked -p server soundboard_requires_a_member` passed
  the membership, moderation mute and cooldown test.
- `cargo check --locked -p app --no-default-features --features native` and
  `cargo check --locked -p app --no-default-features --features web --target wasm32-unknown-unknown`
  passed. Windows and live mixed desktop/browser calls are pending.

## Sign-in redirects

- Desktop sign-in disables redirects in the HTTP client. Browser sign-in
  uses Fetch manual mode and rejects an opaque redirect so it can show the
  same final-address message. Neither path reads redirect response bodies.
- Server addresses are parsed and normalized before the local-network HTTP
  check. Credentials, query strings, fragments and backslashes are rejected.
- The accordance-api unit tests cover redirect status handling and ambiguous
  addresses. Loopback TCP is blocked by the sandbox, so a live redirect
  check with a disposable account remains on the release checklist.

## Member sidebar and presence dialog

- The member sidebar remains visible from 720 px up. Between 720 and 960 px,
  both sidebars narrow to make room for the center pane. Smaller windows use
  the Server members drawer.
- The status button opens the shared modal above the workspace. It shows the
  selected status and reports when the connected server needs an update.
- `cargo check --locked -p app --no-default-features --features native` and
  `cargo check --locked -p app --no-default-features --features web --target wasm32-unknown-unknown`
  passed. Live AppImage verification is pending.

## Activity in the browser

- The web status dialog explains that game and Spotify activity comes from
  a signed-in desktop client. It also shows the current shared activity.
- Linux detection checks Spotify's MPRIS instances and Steam's configured
  libraries, including libraries outside the default install location.
- Native and WASM app build checks passed. The sandbox denied access to the
  live session bus, and desktop-to-browser activity verification is on the
  release checklist.

## Voice card volume and Steam label

- Other members' voice cards show a local 0–150% gain slider and a mute
  toggle. The right-click menu uses the same saved gain. Browser gain runs
  through Web Audio, ahead of the optional playback dynamics.
- Dynamic status shows the game title with the Steam launcher icon for
  detected Steam games. Other titles are shown without the Steam icon.
- Native and WASM app checks passed, the server game-priority regression
  passed, and the Node worklet check verified the gain graph with and
  without playback dynamics. Live audio and appearance checks are pending.

## Call join and leave cues

- Calls use two short bell cues with the same soft attack and decaying
  overtones. Join rises from C5 to E5, and leave falls from E5 to C5.
  These play locally through the default system output. Desktop message
  notifications still use the operating system's sound.
- A successful local join and leaving the local call each play one cue.
  Joins and departures of other members play only in the current call.
  Routine state updates and duplicate events do not play a cue, and new
  cues from other members are skipped while deafened.
- `cargo test --locked -p app --no-default-features --features native cues`
  passed the waveform and presence tests. Native and browser build checks
  passed. Live playback on each platform remains on the checklist.

## Soundboard self-monitoring

- The soundboard event includes the member who requested it. Their client
  plays the same synthesized clip through local output, even without an
  incoming voice stream. Other listeners use normal call playback and
  deafen. The requester's clip takes a single playback path and does not
  enable monitoring of their microphone.
- The focused native test compares each preview sample with the room clip.
  A live call, including a one-person room, remains on the checklist.

## Microphone dynamics and soundboard management

- Audio settings now apply the compressor and expander to outgoing
  microphone audio, between RNNoise and the noise gate. The switches apply
  on the next join. Existing switch values carry over from the former
  playback settings. Member volume remains a playback adjustment.
- Soundboard settings are available to roles with Manage soundboard. Server
  writes check the same permission. Migration 0047 preserves the three
  built-in clips as editable items. Uploaded mono or stereo 16-bit PCM WAV
  clips are capped at five seconds and 1 MiB, converted to mono PCM and
  stored in SQLite. Replacing or removing a clip also removes its old audio.
- The sender still hears a local preview. Other members hear clips through
  normal call playback, including deafen and speaker selection.
- The Node worklet check exercises outgoing compression and expansion,
  RNNoise and the independent playback gain. The server tests exercise
  soundboard storage, WAV validation, role grants and cooldown.

## Repair review verification

The review reproduced the server and WASM Clippy failures and exercised
soundboard storage, WAV validation, permissions and rate limiting. The
implementation record below and [CLEANUP.md](../CLEANUP.md) track the
resulting work.

## December 4 repair implementation

- Registered the ownership transfer mutation and added a routing check
  against client procedures. The member dialog now requires typing the
  recipient's display name before enabling the final Transfer ownership
  button. Cancel dismisses the confirmation without changing ownership.
- Fixed the sample parsing Clippy findings and cross-device upload fallback.
  Public file responses now carry a restrictive, sandboxed content security
  policy. Channel, category and soundboard subscriptions continue receiving
  updates after an individual event error.
- Added a four-clip cache per active server view, accepted common
  streaming WAV lengths and missing final padding, and reserved the 24-upload
  allowance for user clips. Recordings above half scale are attenuated and
  desktop playout reserves mix headroom. The existing one-time local preview
  stays audible while deafened. Linux call cue players share a six-second
  deadline and stalled processes are killed and reaped.
- Passed native and WebAssembly app checks, strict server and WebAssembly
  API Clippy checks, and targeted tests for client procedure routing,
  ownership transactions, server soundboard operations, clip caching,
  playout and Linux player timeout. The release checklist tracks interactive
  ownership confirmation and live audio checks. Update signing and permission
  query measurement are in [CLEANUP.md](../CLEANUP.md).

## Attachment upload limit and 60-day protection

- Chat uses the server's Largest upload setting at sign-in and on settings
  updates. Servers that omit this field retain the legacy 10 MiB picker limit.
- Quota eviction considers attachments only after 60 days, including their
  most recent message link. The quota check, evictions and new file record use
  one immediate SQLite transaction. Failed admission rolls back attempted
  evictions. Committed evictions queue disk cleanup for retry.
- The WebSocket follow-up now tracks server caps and deadlines. Client calls
  and subscriptions already register under the lock used to mark closure.
- The server file tests and native and WebAssembly app checks passed.
  A packaged upload through the deployed reverse proxy remains a live check.

## Voice handoff across devices

- The server serializes voice requests and socket cleanup for the same
  account. After checking the destination, it removes the previous room
  membership and its media resources before granting voice to the new
  session. An old socket close has no ownership of the replacement call.
- The server sends the takeover notice only to the displaced socket.
  Desktop and web correlate it with the join attempt, close local voice and
  leave chat connected. Automatic resume and retries cannot displace voice
  held by another device. The handoff occurs at server join acceptance,
  before the new device finishes WebRTC setup.
- Tests for serialized handoff and private notification passed. The
  packaged same-account desktop/browser handoff still needs the
  two-device call check in [CHECKLIST](../CHECKLIST.md).

## WebSocket work and backpressure limits

- The server admits up to 32 simultaneous requests and 128 active
  subscriptions per WebSocket. Excess work receives a busy error;
  subscription stops bypass admission. Queue capacity is 256 frames and
  8 MiB including frame overhead. The byte budget includes the frame
  currently being written.
- Ordinary replies and subscription events wait up to five seconds for
  output capacity. If capacity remains unavailable, the writer attempts
  a 1013 close so the client can reconnect and reload. A single frame
  beyond the byte budget closes the connection immediately.
- Request deadlines are 30 seconds for ordinary calls and 60 seconds for
  voice signaling and join-server. Timed-out mutations and join-server hold
  their admission slot until they finish so writes are not interrupted
  partway through. They send only the timeout reply.
- Verification uses the server's `trpc::tests` and `state::tests` and strict
  server Clippy. The packaged test with a throttled connection remains
  on [CHECKLIST](../CHECKLIST.md).


## Retrying browser screen-share cleanup

- Stopping capture releases the browser tracks immediately. The sending
  transport retains each producer until its pending SDP answer is applied
  and the server acknowledges closing that producer. Retrying skips any
  negotiation or producer close that already finished.
- The call control offers **Retry stopping share** after an error from a
  manual stop or the browser's stop button. Starting another share waits
  for cleanup to succeed. The release checklist covers injected video and
  audio close failures followed by retry and restart.
- The soundboard review fixes were already implemented. The regression
  WAV fixture now uses byte escapes for its incomplete chunk header so
  the Rust source stays searchable as text.
- Passed `cargo test --locked -p mediasoup-signaling`, including repeated
  SDP section closure, the server soundboard tests, native soundboard cache
  and playout tests, the WebAssembly app check and strict WebAssembly
  voice-engine Clippy. A live browser cleanup retry and mixed-client audio
  call remain pending.

## One emoji reaction per member

- Message reactions use a SQLite transaction and unique message/member
  index. Choosing a different emoji replaces the member’s existing reaction.
  Choosing the same one removes it. Migration 0048 retains the newest
  legacy reaction for each member, with insertion order breaking ties.
  Plugin reactions are preserved.
- The picker includes 64 searchable built-in reactions alongside custom
  emojis. Hover or keyboard focus on a reaction shows the reacting members.
- The server reaction and migration suites and native and WebAssembly app
  checks passed. The live two-account replacement and tooltip check is in
  [CHECKLIST](../CHECKLIST.md).

## Thumbnails for existing attachments

- The desktop thumbnail request previously used the original file, with a
  512 KiB response cap. Desktop and web now request a generated thumbnail
  through the attachment route. PNG, JPEG, GIF and WebP attachments are
  resized on demand, including older files saved with a generic MIME type
  and a recognizable filename.
- The server caches up to 64 PNG thumbnails in memory after checking
  attachment access. The cache is recreated after restarting the server.
  Sources are limited to 32 MiB, 8192 pixels per side and 32 million pixels,
  with two concurrent decodes. Original downloads and expanded preview
  URLs still use the original attachment.
- Passed the thumbnail regression for an existing PNG over 512 KiB,
  strict server Clippy, and native and WebAssembly app checks. The packaged
  history and private-channel thumbnail checks remain in [CHECKLIST](../CHECKLIST.md).

## GIF picker research and Blitz MP4 spike

Requested features item 9. Researched 2026-12-04:

- **Provider.** Google shut the Tenor API down for third parties on
  2026-06-30, so GIPHY is the remaining choice. GIPHY keys start as beta
  keys (100 calls an hour, at most 50 results per search). A production key
  needs an application, and GIPHY sets its price by email. No price is
  published.
- **GIPHY's terms shape the design** (developers.giphy.com/docs/api,
  "Prohibited Integration Practices"). No proxying of API calls or media,
  no caching or storing of responses or media, no changing media URLs, no
  reordering or filtering of results, and no mixing with another provider
  in one grid. Search and trending must be called from the client, and
  "Powered By GIPHY" must be shown. So the server cannot hide the key or
  members' IP addresses: GIPHY should be an admin opt-in that says so. The
  existing media proxy for pasted GIPHY links may conflict with these terms.
  A server-hosted GIF library, like custom emojis, avoids all of this.
- **Playback.** GIPHY recommends MP4. The web plays it natively. The Blitz
  desktop builds had no video playback (`chat.rs` enables video previews
  only for the web build and the webview desktop build).

**Spike `tools/blitz-mp4`** (`cargo run --release -p blitz-mp4 --features
spike -- CLIP.mp4 [--count N] [--headless S] [--unpaced]`; Linux, FFmpeg
development files). libavformat demuxes and libavcodec decodes on one
thread per clip. Each picture is packed as I420, only the newest frame is
kept, and `blitz-screen`'s GPU path draws it. Timestamps pace playback, and
it seeks back to the start at the end. The binary needs the `spike`
feature, so CI's workspace checks skip it.

Measured on an i7-10850H (12 threads) with FFmpeg 7.1 on Hyprland. The test
clips are H.264 High, yuv420p, 30 fps, 3 s, generated with `testsrc2`, not
a real GIPHY download.

| Run | CPU (one core = 100 %) | Decode + pack per frame |
| --- | --- | --- |
| 4 × 480×270, no window | 6 % | 0.5 ms |
| 16 × 480×270, no window | 29 % | 0.4–0.8 ms |
| 4 × 1280×720, no window | 33 % | 2.7 ms |
| 1 × 480×270, unpaced | 100 % (3,250 fps) | 0.31 ms |
| 4 × 480×270 in a Blitz window | 27 % | 0.7 ms |
| 8 × 480×270 in a Blitz window | 33–42 % | 0.6–0.8 ms |

Every clip held 30 fps and looped on time (8 loops in 6 s for 4 × 3 s
clips). A screenshot showed the frames drawn in the Blitz window. Resident
memory with 8 clips in the window was 209.6 MB at 4 s, 210.4 MB at 14 s and
210.4 MB at 24 s. Most of the window's extra CPU over decoding alone is
Blitz repainting, which the spike triggers by polling every 4 ms.

Conclusion: muted, looping MP4 playback in Blitz is viable with the FFmpeg
the release builds already link. Not covered:

- Windows, which loads FFmpeg through `ffmpeg_dll.rs` and would need the
  libavformat entry points and DLL;
- how the AppImage bundles FFmpeg;
- pixel formats other than 4:2:0 (would need libswscale);
- playing from memory instead of a file (a custom AVIO context);
- pausing off-screen clips and capping how many play at once;
- a real GIPHY clip;
- audio.

## Voice transport cleanup during replacement

- A late failed-transport callback could remove an old transport, release
  the room lock, and then remove producers or consumers registered by its
  replacement. Failure cleanup and device transport replacement now detach
  the affected streams under the same room lock and drop them outside it.
- Server logs now identify an active voice transport removed after DTLS
  failure or closure. The short test-tone dropout on the reported devices
  still needs a live reproduction to determine whether this race occurred.

## Windows microphone endpoint selection

- The capture device list reads the friendly name and endpoint ID together
  from one WebRTC entry. Windows accepts a saved legacy name only when it
  matches one device. An unavailable explicit input fails the join with a
  message instead of switching the recording to another microphone.
- The platform audio proxy preserves a successfully selected endpoint when
  WebRTC initializes voice with its default communications-device request.
  The two-microphone Yeti GX check is in [CHECKLIST](../CHECKLIST.md).

## Audio routing isolation

- Linux screen-audio capture excludes marked cue helpers as well as
  Accordance streams and streams without a known process. Browser audio
  sharing accepts only a separate, identifiable browser tab and stops
  capture when its handle changes to an Accordance call.
- Linux screen audio filtering and playout tests, native and WebAssembly
  app checks, and `node tools/web-voice-check/check-worklets.mjs` passed.
  The [routing diagram](AUDIO-ROUTING.md) records the paths. Live mixer,
  browser-picker and cross-device checks remain in the release checklist.

## Exact microphone selection

- The local speaking indicator reads the outgoing track, independently
  of the other members’ playback meters. A selected microphone can
  nevertheless expose an OS loopback or virtual mixer as its input.
- Web now requests the exact selected browser device ID. Native and web
  report unavailable explicit selections instead of substituting the
  default input. System default still follows the OS or browser default.

## Windows Steam activity fallback

- Windows still prefers Steam's running app ID. If it cannot resolve a
  title, the detector checks executables in the current Windows session
  and matches install directories under `steamapps/common` to their local
  manifests. This also covers secondary libraries.
- `cargo check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web`
  passed. A standalone `cargo check --target x86_64-pc-windows-msvc` of
  the activity module passed. The full Windows app cross-check on Linux
  stopped in native dependencies that require the Windows C/C++ toolchain.
  Windows Steam launch, exit and remote member-list display remain unverified.
- `cargo test --locked -p app --bin accordance --no-default-features --features native member_activity`
  passed all three activity tests on Linux, including secondary-library
  executable matching. The default desktop test build could not link
  because this host lacks libxdo.

## Desktop session activity for presence

- Desktop clients use Windows last-input time, macOS Quartz idle time,
  Wayland idle notifications, GNOME's idle counter, or X11 Screen Saver
  idle time. Web and desktop sessions without a usable idle source use
  input inside Accordance. Wayland uses input-only notifications where
  available. Version 1 also respects compositor idle inhibitors.
- Only the existing activity boolean leaves the client. No input hooks,
  app names, event details or OS idle timestamps are sent. The server keeps
  its five-minute timeout, per-connection tracking and manual status modes.
- `cargo check --locked -p app --no-default-features --features native`
  and `cargo check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web`
  passed. A standalone locked Windows-target check of the idle module
  passed. The macOS build and two-client presence checks are pending.
- A standalone run of the idle monitor against the live Wayland session
  reported the initial active state and then an idle state after 17 seconds.
  X11, GNOME and Windows live idle transitions were not exercised.

## Chat photo paste

- The shared channel and DM composer stages pasted photos in its existing
  attachment slot. Pasting does not upload anything. Send uses the existing
  attachment route and supports a photo with or without text.
- Browsers read the image file supplied by the paste event. Desktop reads
  clipboard images on a blocking worker and encodes PNG within the upload
  limit. Blitz leaves selected draft text alone when the clipboard supplies
  no text. Clipboard reads require a paste in the composer and attachment
  permission. No clipboard data is sent until the user submits the message.
- `cargo test --locked -p app --bin accordance --no-default-features --features native clipboard_photo`
  passed the PNG and upload-limit regression. `cargo check --locked -p app`
  and `cargo check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web`
  passed. Live desktop and browser send checks remain in the checklist.

## Chat follows new messages at the bottom

- Channel and DM timelines begin at the latest message. Browser timelines
  watch the message list and viewport for size changes. Blitz checks the
  previous scroll extent during layout. Both follow when within two pixels
  of the bottom and preserve the scroll position while reading higher up.
- `cargo test --locked -p blitz-dom --lib timeline_follows_growth_only_at_the_bottom`
  passed. A headless Chromium fixture using the production CSS and script
  passed initial positioning, live growth, holding position, resuming, and
  observer teardown. The two-account chat check remains in the checklist.

## Voice call invites

- Ring a member in the call controls sends a targeted event for the caller's
  current room. The server checks that the recipient is online and can view
  and join the room, and limits both caller and recipient to one ring per
  30 seconds. Joining still requires the normal voice permissions.
- The client rings for an incoming prompt. Accept uses the existing join
  path, while Decline or the 24-second timeout dismisses it. Appear Offline
  and deafen suppress incoming rings. Browsers need an interaction to unlock
  playback before they can ring.
- `cargo test --locked -p server ring` passed recipient targeting and
  cooldown tests. Locked Linux native and web WASM checks passed. Live
  ringing, playback and acceptance remain in the checklist.

## Landscape voice cards

- Widened participant cards and put mute, slider and level on one row to
  keep the card landscape. Screen-share tiles retain their own sizing.
- A headless Chromium fixture using the app stylesheet passed the landscape
  and slider fit checks in regular, narrow and screen-sharing layouts.
  Live Blitz appearance remains unverified.

## Microphone clipping warning

- Desktop latches full-scale samples from the platform audio device before
  WebRTC capture processing. Web checks the input to Accordance's worklet
  before its effects and falls back to a raw-track analyser. Input already
  attenuated by the device, OS or browser can hide an earlier clipped peak.
- The warning appears in call controls and at the Settings audio meter for
  about 1.5 seconds. Capture keeps a single flag, with at most one browser
  worklet notification outstanding. The UI polls at about 90 ms and updates
  only when the warning becomes visible or clears. The flag stays local.
- Locked Linux native and web WASM app checks passed.
  `node tools/web-voice-check/check-worklets.mjs` passed, including peak
  detection before compression and notification coalescing. Live
  microphone checks, including on Windows and macOS, remain on the checklist.
- `cargo test --locked -p voice-engine --lib capture_dynamics` passed the
  native microphone dynamics regression.

## Copyable screen-share diagnostics

- The call controls open a report containing the app version, recent
  capture and encoder figures where available, and WebRTC screen-track
  send and receive stats. It uses an allowlist of fields and omits user
  names, capture titles, addresses and credentials.
- Desktop capture keeps one sample per share and replaces it each second.
  The pane polls WebRTC at most once every two seconds while open. Copy
  writes the visible report to the clipboard.
- `cargo check --locked -p app --no-default-features --features native,vaapi`
  and `cargo check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web`
  passed. The packaged Windows build and live sender/viewer copy checks
  remain pending.

## Optional stacked screen shares

- Stack shares is a saved local layout choice in the voice toolbar. With
  two shares, the participant cards move to the left in wide windows and
  remain below the videos in narrow windows. Blitz uses two bounded paint
  sources and keeps the existing selected-share audio behavior.
- The locked native VA-API and web app checks passed. A Chromium fixture
  verified the wide and narrow layouts. The native selected-share test
  passed. Live simultaneous playback, full screen and share teardown
  remain on the checklist.

## Message copy and text selection

- Copy is available for messages in both channels and DMs on desktop and
  web. It shares the clipboard writer with the screen-share report.
- Blitz tracks a primary-button selection from the field where the drag
  began, including when the pointer moves outside that field. Shift+click
  extends the selection. Copy leaves the text and selection in place.
- `cargo test --locked -p blitz-dom --lib` passed all nine tests,
  including a selection that extends outside the field. Live clipboard
  checks remain on the checklist.

## Call invite ringtone

- The invite plays a 3.10 s synth-pop hook in C major with an octave bass
  pattern, offbeat chord stabs and a short delay. It repeats every four
  seconds.
- `cargo test --locked -p app --bin accordance --no-default-features --features native call_cues`
  passed all four cue tests.
  `cargo check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web`
  passed. The exported 48 kHz PCM preview peaked at 0.160 full scale.
  Live incoming-call playback remains unverified.

## Call control rows

- Mute, deafen, camera, screen share and devices use a single icon bar
  above the other call actions. Camera is disabled pending implementation.
- `cargo fmt --all -- --check`, `git diff --check`,
  `cargo check --locked -p app --no-default-features --features native,vaapi`
  and `cargo check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web`
  passed. Live layout and interaction checks remain pending.

## v0.2.0 operator status

- The operator reports v0.2.0 running successfully in Docker and the
  Windows microphone dropout resolved. Call audio quality still needs a
  listener check.
- A restore rehearsal on the current deployment and packaged video
  streaming acceptance remain open.

## Single desktop instance and Windows updates

- Desktop startup holds an OS file lock in the per-user Accordance config
  directory. A duplicate launch exits before creating a window or signing
  in. The Linux AppImage replacement has a bounded wait for the old copy.
- Both Update now entry points use a root-scoped task, and download status
  prevents another install from starting while that task is active.
  Windows passes the current process ID to the installer. Installers also
  check that the executable can be opened for writing, including when an
  earlier version omits the process ID. Relaunch runs after install success.
- The installer continues to run as the current user. Its process ID is
  used only to wait for exit, and the app still verifies the downloaded
  payload before executing it. Release signing remains open.
- `cargo fmt --all -- --check`, `git diff --check`,
  `cargo check --locked -p app --no-default-features --features native,vaapi`,
  and `cargo check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web`
  passed. A standalone harness exercised duplicate rejection, the Linux
  relaunch wait and lock release, and compiled the lock module for Windows.
  `makensis -WX` compiled the installer with placeholder app and FFmpeg
  payloads. The full Windows cross-check stopped in native C dependencies
  on Linux. The Windows CI smoke test and live updates from both UI entry
  points remain unrun.

- **Update closes every instance (2026-12-13).** Reports: after an update
  the old copy did not close, the update failed, or more than one copy
  seemed to run. Likely cause: Quit drops the window, any voice session
  (libwebrtc threads) and Tokio's blocking tasks; a hang there leaves a
  process with no window or tray icon that keeps the single-instance lock
  (so opening Accordance silently does nothing) and `accordance.exe` open
  (so the installer gives up after 30 s). Changes:
  - `crates/app/src/exit.rs`: once quitting starts (tray Quit, Update now,
    closing without a tray, or the event loop ending), the process ends
    after 5 s regardless, with `TerminateProcess` on Windows.
  - The installer waits 15 s for the updating process, then ends it. It
    then asks every copy to quit through its tray window (`WM_APP + 4`,
    up to 8 s), ends any process still running this installation's
    `accordance.exe` (PowerShell `Stop-Process`, path matched through an
    environment variable), and continues only once the executable can be
    opened for writing; up to three rounds in 30 s. A manual install or
    uninstall asks first. The relaunched app gets
    `--wait-for-previous-instance`, now also honored on Windows.
  - A second launch posts `WM_APP + 3` to the running copy's tray window,
    which shows its window, instead of exiting with nothing shown.
  - Checks: `cargo clippy` and `cargo test` for `app` (native, 47 passed),
    `cargo clippy` for the default WebView and featureless builds (no new
    warnings), the wasm check, `cargo fmt --all -- --check`. A standalone crate
    type-checked the new Windows calls for `x86_64-pc-windows-msvc` with the
    app's `windows`/`windows-sys` versions (the full cross-check stops in C
    build scripts on Linux). `makensis -WX` 3.11 (Debian container)
    compiled the installer with and without FFmpeg, using placeholder
    payloads. Not run: the installer on Windows, a real hang, an update
    from the previous release.

## Rapid voice leave and rejoin

- The app used to clear the current channel before the leave request
  completed, allowing another join to begin on the same signaling session.
  The server dispatches both requests concurrently, and leave clears the
  session membership after room cleanup. The client now keeps the voice
  controls busy until leave completes and the old engine is dropped.
- `cargo fmt --all -- --check`, `git diff --check`,
  `cargo check --locked -p app --no-default-features --features native,vaapi`,
  and `cargo check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web`
  passed. The live two-account desktop and browser regression remains open.

## Voice receive recovery and update confirmation

- Native and web voice setup wait for subscription acknowledgments before
  fetching the producer snapshot. A remote leave drops the old consumers,
  then checks for current streams from that member. Producer-close events
  remove only a consumer for the stated producer ID. This uses the
  existing signaling payloads.
- The banner, About and retry buttons share the in-call confirmation.
- Locked Linux native and web app checks passed. The native updater unit
  tests passed (three local tests, one network test ignored). The
  repeated-rejoin media test compiled with
  `cargo test --locked -p voice-engine --test live --no-run`. The local
  dev server was unavailable, so the media test and a live installer
  confirmation check remain open.
- `coredumpctl --no-pager list 'COMM=accordance'` found no local Accordance
  dump. The newly reported crashes mostly happened on another device, and
  crash evidence from that device is pending.

## Rapid screen-share restart

- If a replacement stream was announced before the old producer closed,
  the viewer could skip the replacement while it still held the old
  consumer. Native and web now check for a current stream of the same
  kind after removing the old consumer. A close for an unrelated producer
  ID leaves the current consumer alone.
- Locked Linux native and web app checks passed. The live regression now
  restarts a share at a different resolution before waiting for the viewer
  to process the close. It compiled with
  `cargo test --locked -p voice-engine --test live --no-run`;
  live playback remains unverified.
- `cargo test --locked -p server upgrade_takes_a_fresh_snapshot_and_restores_it`
  passed. The Docker socket denied access, so an isolated restore of both
  Docker volumes was not rehearsed here.

## User mentions and browser notifications

- Channel composers suggest up to six uniquely named members after `@`.
  Messages use the existing escaped mention span and member ID. Duplicate
  display names stay plain text. Editing preserves recognized mention IDs
  already in the message. The recipient sees a highlight in chat history.
- Linux and Windows use the tray for unfocused mention and DM alerts.
  Browsers can opt in through Settings → Notifications on a secure
  origin that supports the Notification API. Browser alerts require an
  open Accordance tab. Both paths honor per-chat mutes and the cooldown.
- The server continues to authorize access before delivering a message
  event. The client only alerts for its own member ID on an incoming
  channel message. Mention tags carry escaped text and alerts include
  no sender, channel, or message content.
- `cargo check --locked -p app --no-default-features --features native,vaapi`
  and `cargo check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web`
  passed. The client's `mentions::tests` passed, and
  `cargo test --locked -p server preserves_client_user_mention_through_message_sanitizer`
  verified that a valid user mention survives sanitization without
  activating escaped markup. Live desktop and browser delivery and the
  Windows build remain open.

## DeepFilterNet selector feasibility

- Accordance runs RNNoise on native WebRTC capture and the web AudioWorklet.
  A model selector needs a second real-time processor. Keep RNNoise as the
  default and fallback. Applying a selection at the next join would allow
  model initialization before the call rather than on the capture thread.
- The official DeepFilterNet v0.5.6 Linux x64 release processed its public
  `noisy_snr0.wav` sample (10.60 s, mono 48 kHz PCM) in 2.49 s wall time
  including setup and file I/O on this Intel i7-10850H Linux host. Command:
  `time deep-filter -o native noisy.wav`. This is file processing evidence.
- In Node, a temporary harness fed the same clip into the Accordance RNNoise
  worklet and the `@lofcz/deepfilternet-web@0.1.0` worklet using 128-sample
  callbacks at 48 kHz. The callback budget at that rate is 2.67 ms.
  See `/tmp/accordance-deepfilter.9YX9Uy/worklet-probe.mjs`.
  `node worklet-probe.mjs rnnoise <rnnoise_worklet.wasm>` measured
  0.35 ms p99, 1 of 3,973 callbacks over budget, and 69 MiB peak process RSS.
  `node worklet-probe.mjs deepfilternet` measured 2.56 ms p99,
  25 of 3,973 callbacks over budget, and 196 MiB peak process RSS.
  The Wasm binaries were 0.45 MiB and 32.6 MiB respectively. These timings
  do not measure actual underruns, added latency, or speech quality.
- A direct swap into the browser render callback needs more headroom.
  Evaluate bounded worker or lighter model execution and a matched
  speech-plus-transient comparison before introducing the selector.
  Packaged desktop, browser and live microphone testing remain open.

## DeepFilterNet desktop trial

2026-12-13, offline only. `tools/deepfilter-trial` (own workspace and
lockfile, not linked into the app) runs the official `deep_filter` crate
(git tag v0.5.6, `tract` feature, tract 0.19) frame by frame on 10 ms
hops, as the capture thread would, on the `mic_chain` mix. Scores come
from `mic_chain --score`; SI-SDR covers residual noise and speech
distortion together. Same speech clips and machine as
[Speech-aware gate tuning](#speech-aware-gate-tuning).

| 15 dB SNR / 5 dB SNR | noise left dB | onset kept | SI-SDR dB |
| --- | --- | --- | --- |
| unprocessed | 0 / 0 | – | 12.3 / 2.3 |
| RNNoise | -28.6 / -29.5 | 91 / 72 % | 15.4 / 11.8 |
| RNNoise + gate (shipping) | -29.4 / -29.7 | 83 / 64 % | 14.2 / 11.0 |
| DFN3 | -37.3 / -42.6 | 65 / 84 % | 10.8 / 14.9 |
| DFN3 low latency | -36.2 / -46.9 | 87 / 74 % | 17.4 / 15.6 |
| DFN3 low latency + gate | -36.5 / -47.1 | 79 / 64 % | 15.6 / 13.6 |

| Model | archive | init | per 10 ms frame p50 / p99 / max | one core | delay |
| --- | --- | --- | --- | --- | --- |
| DFN3 | 8.0 MB | 120 ms | 0.22 / 1.1 / 1.4 ms | 4.5 % | 30 ms |
| DFN3 low latency | 36.4 MB | 480 ms | 0.6 / 3.9 / 4.7 ms | 16 % | 10 ms |

RNNoise adds 10 ms, and the gate's lookahead another 10 ms.

- **Reading:** DFN3 low latency is better than the shipping chain on every
  measure, at no more delay: about 7 dB less noise at 15 dB SNR and 17 dB
  less at 5 dB, more of each phrase's start, and 3–5 dB higher SI-SDR.
  Standard DFN3 cuts phrase starts at 15 dB SNR and scores below the
  unprocessed mix there. The speech gate on top of DFN removes almost no
  extra noise and costs onsets, so with DFN it should stay for rejecting
  sound between phrases only if listening shows a need.
- **Costs:** 36 MB more in the download for the model. About a sixth of
  one core on an i7-10850H, with p99 3.9 ms against a 10 ms budget on
  WebRTC's capture thread, so slower Windows laptops need measuring. 26
  MB trial binary. tract 0.19 is from 2023; the crate is MIT/Apache-2.0.
- **Limits:** synthetic fan, hum and keyboard noise; four short clips,
  one resampled from 16 kHz; SI-SDR is not a listening test. The browser
  stays on RNNoise: DFN missed the worklet budget
  ([feasibility](#deepfilternet-selector-feasibility)).
- **Commands:** `cargo build --release` in `tools/deepfilter-trial`
  (built with Rust 1.100); then the steps in its README at `--snr 15`
  and `--snr 5`.

## Member join and leave chimes

- Other members joining or leaving the current call use the same rising
  and falling intervals as the local cues, shifted up two semitones and
  played at 70% gain. The existing deafen check and cue queue apply.
- `cargo test --locked -p app --bin accordance --no-default-features --features native cues`
  passed five tests, including direct leave, channel moves and pitch checks.
  `cargo check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web`
  passed. Live two-account playback remains unverified.

## Blue and pink gradient themes

- Settings → Appearance includes Blue Hour, Neon Arcade and Cotton Candy.
  They use the existing theme previews and saved preferences. The native
  screen-share accent matches each stylesheet palette.
- `cargo test --locked -p app --bin accordance --no-default-features --features native prefs::tests`
  passed all four preference tests.
  `cargo check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web`
  passed. The lowest checked text contrast on the three palettes was
  4.95:1, sampling the gradient stops and intermediate sRGB colors.
  A headless Chromium fixture rendered all three using the app stylesheet.
  Live switching in packaged clients remains unverified.
- The website viewer uses matching swatches and gradient tokens for all
  three. `python3 tools/website/package.py /tmp/accordance-website-themes.yePpt9/accordance-website.zip`
  validated 13 guides and packaged 26 files. A headless Chromium check
  against the extracted site selected each theme, compared the computed
  swatch and workspace tokens to the app, and switched back to Sapphire
  at desktop and mobile widths.

## Settings navigation focus crash

- No matching entry appeared in `coredumpctl --no-pager --since '15 minutes ago' list`
  or the current user's journal after the report. The reported crash has
  no confirmed stack trace.
- `cargo test --locked -p blitz-dom --lib switching_pages_releases_focus_from_a_removed_input`
  reproduced an `invalid key` panic in the renderer by focusing a field,
  removing its page and focusing another field. The DOM mutator now
  clears focus before removing its owning subtree.
- `cargo test --locked -p blitz-dom --lib` passed all ten tests after
  the fix. `cargo check --locked -p app --no-default-features --features native,vaapi`
  passed. Live Settings navigation on the affected build remains open.

## Voice call button labels

- The upper call toolbar shows Share beside its icon. Every button in
  the lower row has an icon and a visible label, including share audio
  when available.
- `cargo check --locked -p app --no-default-features --features native,vaapi`
  and `cargo check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web`
  passed. Live layout remains unverified.
- Icon-only call buttons and header controls use in-app tooltips on hover
  and focus. The microphone and deafen labels track the current action,
  and hovering the disabled camera explains its state. The same locked
  Linux native and web checks passed after adding the tooltips. Live
  hover and browser keyboard focus checks remain open.

## Automatic mic gain and speech-aware gate

- Settings → Audio now controls automatic mic gain separately from noise
  cancellation, through native WebRTC audio source options and browser
  capture constraints. Automatic gain defaults on for existing profiles.
- The opt-in speech-aware gate uses RNNoise's speech probability in
  48 kHz capture. It opens with a short ramp, holds through brief gaps,
  and releases gradually. Without noise cancellation, one 10 ms frame
  of raw audio is kept to match RNNoise's output alignment and let the
  detector see the current frame before releasing the previous one.
  The volume-based gate remains independent. Other capture rates use
  the existing processing fallback. The two new settings apply on rejoin.
- `cargo test --locked -p voice-engine --lib` passed all ten tests.
  `cargo check --locked -p app --no-default-features --features native,vaapi`
  and `cargo check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web`
  passed. `node tools/web-voice-check/check-worklets.mjs <generated rnnoise_worklet.wasm>`
  passed the transient, denoise and dynamics checks. Live speech quality,
  packaged Windows and supported-browser microphone checks remain open.

## Settings navigation pointer crash

- The operator saw another crash while moving between Settings sections.
  `coredumpctl --no-pager --since '30 minutes ago' list` found no entry,
  and the current user's journal had no matching panic or abort.
- `cargo test --locked -p blitz-dom --lib dropping_a_pressed_control_clears_pointer_state`
  reproduced an `invalid key` panic by removing a pressed control and
  releasing it. The DOM mutator now clears hover, pressed, and drag state
  belonging to removed nodes, in addition to keyboard focus.
- `cargo test --locked -p blitz-dom --lib` passed all eleven tests with
  the fix. `cargo check --locked -p app --no-default-features --features native,vaapi`
  passed. The reported crash has no confirmed stack, and live Settings
  navigation in the patched app remains unverified.

## Launch at sign-in

- The Linux AppImage and installed Windows app register per-user sign-in
  startup on their first launch. Settings → About can remove that entry.
  A local initialization marker prevents later launches from undoing an
  opt-out. The startup entry uses the outer AppImage or installed executable
  path, and the Windows uninstaller removes its Run value.
- `cargo test --locked -p app --bin accordance --no-default-features --features native autostart`
  passed both isolated Linux tests. `desktop-file-validate` accepted the
  XDG fixture. `systemd-xdg-autostart-generator` produced a matching
  service and startup link for a fixture executable with spaces in its path.
- `cargo check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web`
  passed. A standalone `cargo check --offline --target x86_64-pc-windows-msvc`
  type-checked the Registry API path. `makensis -WX` compiled the installer
  with placeholder payloads. Packaged Windows CI and actual desktop sign-in
  checks were not run locally.

## Speech-aware gate tuning

2026-12-13. The speech-aware gate is on by default, including once for
stores saved before (`MicrophoneRevision` in `crates/app/src/prefs.rs`).
With the level gate also on, both must open, replacing "speech gate takes
priority". Gate: opens at RNNoise speech probability 0.6, stays open down
to 0.3, holds 200 ms, closes over 80 ms, and holds audio back one extra
10 ms frame so it is already open when a phrase starts.

- **Harness:** `cargo run --release -p voice-engine --example mic_chain --
  --snr <dB> --out <dir> <48 kHz mono WAV>...` runs the Rust half of the
  desktop chain (`offline_capture_chain`: RNNoise, speech gate, dynamics;
  no WebRTC echo canceller, gain control or level gate) on the clips mixed
  with fan rumble, 100 Hz hum and keyboard clicks, writes WAVs and prints
  speech kept, noise left in pauses, and the share of each phrase's first
  50 ms and last 150 ms that came through. Speech: the Superwhisper
  self-check clip (16 kHz, resampled) and three ALSA test-voice clips,
  40.6 s in all; Intel i7-10850H, Linux.
- **Before → after**, RNNoise + gate, onset / tail / noise left:
  15 dB SNR 81 % / 88 % / -29.9 dB → 83 % / 88 % / -29.4 dB;
  5 dB SNR 62 % / 75 % / -29.9 dB → 64 % / 76 % / -29.7 dB.
  Gate alone at 15 dB, onset 87 % → 94 %. RNNoise alone keeps 91 % (15 dB)
  and 72 % (5 dB) of onsets, so RNNoise, not the gate, now limits onsets.
  Two frames of lookahead measured the same as one with RNNoise on.
- **Compressor:** 3:1 above -18 dBFS with no makeup gain, so it lowers
  speech by about 5 dB on these clips. The expander costs a further
  10–15 % of onsets.
- **Checks:** `cargo test --locked -p voice-engine --lib` (10 passed);
  `cargo test --locked -p app --no-default-features --features native,vaapi prefs`
  (5 passed); `cargo check --locked -p app --target wasm32-unknown-unknown
  --no-default-features --features web` passed;
  `node tools/web-voice-check/check-worklets.mjs <rnnoise_worklet.wasm>`
  passed with the rebuilt worklet. Not run: a real microphone, a live call,
  the browser, Windows.

## Enhanced voice isolation

2026-12-15. `crates/rustyedge-ultra` is our own Rust engine for the GigaEdge
Enhance `quality48` model (MIT, 9 MB, embedded in the desktop app). It started in a
separate folder; the crate here is now the one to change.

- **Chain:** `capture_processor` in `crates/voice-engine/src/native.rs` runs
  RNNoise on every block for its speech probability, then the engine on the
  same input when "Enhanced voice isolation" and "Noise cancellation" are on,
  then the speech-aware gate. The engine's output is 30 ms late, against 20 ms
  for RNNoise and the gate's lookahead, so the gate needs no more delay.
- **Switching in a call:** the engine stops while off, so after it is switched on
  RNNoise's audio is used for 200 ms until the engine's older audio is gone.
- **Offline scores**, `mic_chain` on the eight ALSA test-voice clips (60.6 s),
  onset / tail / noise left / SI-SDR, RNNoise + gate → isolation + gate:
  0 dB SNR 39 % / 77 % / -30.7 / 6.6 → 72 % / 97 % / -30.8 / 10.7;
  5 dB 55 % / 89 % / -31.4 / 9.5 → 83 % / 96 % / -29.8 / 13.6;
  15 dB 74 % / 93 % / -29.3 / 12.8 → 93 % / 98 % / -30.1 / 17.5.
  Without the gate the engine scores higher SI-SDR (16.1 at 5 dB) but leaves
  about 4 dB more noise. A different clip set from the DeepFilterNet trial, so
  those numbers do not compare directly.
- **CPU:** 0.48 ms per 16 ms hop, 3 % of a core, on this aarch64 machine, when
  measured in the engine's own folder; RNNoise runs as well. x86 builds use SSE2 only and have not been timed.
- **Not checked:** a real microphone, a live call, Windows, x86.
- **Ideas, not decided**, most useful first: (1) the gate costs speech: onset
  without it is 85 / 91 / 98 % at 0 / 5 / 15 dB, so drive it from the engine's
  output or turn pauses down less, which may also make RNNoise unnecessary on
  desktop; (2) time x86 and use AVX2/FMA where available; (3) tune on real
  microphone recordings; (4) the browser. The engine is not made to remove
  other people's voices.

## Echo cancellation and shared sound

2026-12-15, after a report that echo cancellation no longer works.

- **Cause found, Linux only:** libwebrtc applies a started sender's audio
  options to the one processor all tracks share. The screen share's sound
  source asked for no processing, which turned the microphone's echo
  cancellation and automatic gain off. Unmuting the microphone turned them
  back on.
- **Evidence:** a local two-peer probe against the linked libwebrtc, reading
  its `ApplyConfig` log: echo canceller on with the first track, off after a
  share track with default options, on throughout when the share asks for the
  same as the microphone.
- **Fix:** `screen_audio_options` in `native.rs` copies the microphone's
  settings. The share itself is not processed.
- Soundboard clips were a third cause, fixed [below](#echo-in-every-call).

### Echo in every call

Reported on Linux, 2026-12-15. Measured with two local peers and a private
PipeWire loop that returns the speaker sound to the microphone, 0.15 s late.
Levels are what the far end hears of itself.

- **Cause found:** muting closed the microphone (WebRTC's default), and
  reopening it lost the echo canceller's alignment.
- **Fix:** in `vendor/webrtc-sys`, `AdmProxy` turns stop-on-mute off and ignores
  WebRTC's request to mute the system microphone. `WebRTC-MutedStateKillSwitch`
  keeps the processing running while muted; without it, muting let out about
  20 ms of raw echo.

| | Before | After |
|---|---|---|
| No echo cancellation, for scale | -23 dBFS | |
| Steady call | -85 to -93 | same |
| Moment of muting | no burst | no burst |
| While muted | silent | silent |
| First 2 s after unmuting | -16 to -24 | -73 or lower |

- **Cost:** while muted, the microphone stays open (the system shows it in use,
  and a Bluetooth headset probably stays in headset mode) and isolation keeps
  using CPU. Muted tracks still send silence.
- **Not explained:** echo that never stops. Nothing measured here causes it
  except an output delay over 1 s (about 0.5 s before the change below).
- **Ruled out:** enhanced isolation, RNNoise, the gate, deafening, and software
  echo cancellation being off on Linux.
- **Windows:** `create_device_audio_track` now asks for WebRTC's canceller;
  "automatic" prefers the built-in Windows one. From the m144 sources, not
  built or run.

Three more changes the same day, same setup but 0.05 s late unless stated:

| | Before | After |
|---|---|---|
| Soundboard clip | -18 to -30 dBFS | -87 to -94 |
| Last person leaves, then one rejoins | -31 for 0.5 s | -87 |
| Output delay 0.6, 0.8 or 1.0 s | about -24 throughout | about -91, after 3 to 6 s |

- **Soundboard:** `PlayoutMixer` runs the clips inside WebRTC's mix, before
  the canceller copies it. The device callback no longer adds audio.
- **Leaving:** `AdmProxy::StopPlayout` keeps the speakers open, playing silence,
  while platform playout is on. They then stay open while someone is alone in
  a call. Turning playout off and on still restarts them, and still gives
  about 3 s of echo. Audio returned after such a restart both with nobody in the
  call and after a rejoin, and dropping the engine mid-call ended cleanly.
- **Delay:** 11 delay filters instead of 5. At 0.05 to 0.45 s there was no
  consistent difference in level or lock-on time, including with a 0.6 s
  loop as a stand-in for a beat. It cost about 0.7 % of one core. 8 filters
  reached 0.6 s but not 0.8 s.

- **Not checked:** real speakers and room, a live call, Windows, and the full
  app build (no GTK 3 development files on this machine).

## Native microphone capture rates

- The bundled libwebrtc APM can emit 32 kHz when called directly with
  44.1 kHz input and output. The recording transport probe with a 48 kHz
  Opus sender configuration narrowed the actual bypass to 16 and 32 kHz:
  those rates reach the capture postprocessor unchanged, while 44.1 and
  48 kHz arrive at 48 kHz. Raising the APM rate cap did not fix the bypass.
- When noise cancellation or the speech-aware gate is on, the postprocessor
  uses WebRTC's floating-point sinc resamplers to adapt 16 and 32 kHz blocks
  to RNNoise's 480-sample blocks, then returns them at the original rate.
  Resamplers are set up during postprocessor initialization and reused.
  No additional frames are queued. The two filters add about 1.3 ms at
  16 kHz or 0.8 ms at 32 kHz, using WebRTC's filter delay formula.
- `/tmp/accordance-capture-probe` exercised the production postprocessor
  through the bundled recording transport using 5,000 mono 10 ms blocks
  of a synthesized 1 kHz tone per configuration, on Linux x86-64 with an
  Intel i7-10850H. Both cancellation alone and speech gating alone received
  480 samples at 48 kHz at every tested input rate. With both off, the
  callback retained its original block size. The probe stubbed the Rust
  processor. Mean callback time rose from 15.4 to 23.4 µs at 16 kHz and
  24.6 to 35.2 µs at 32 kHz with adaptation enabled. Process peak RSS was
  15.7 MiB. The probe did not encode audio or measure device drops.
- `cargo test --locked -p voice-engine --lib` passed ten tests, including
  steady noise reduction and speech-gate behavior. `cargo check --locked
  -p voice-engine --target wasm32-unknown-unknown` passed.
  `node tools/web-voice-check/check-worklets.mjs <generated rnnoise_worklet.wasm>`
  passed using the current web build artifact. Live speech quality,
  repeated call cycles, and Windows, macOS and browser device tests
  remain open.

## Microphone processing order and browser fallback

- Echo cancellation and optional automatic gain remain in the native
  WebRTC or browser capture stage. RNNoise provides desktop suppression
  and takes priority in browsers. The browser checks the worklet's
  initialization result before requesting the microphone. If RNNoise is
  unavailable, the browser uses noise suppression or voice isolation,
  depending on supported constraints. Settings shows the fallback or an
  unavailable effect during the call.
- The speech-aware gate takes priority when active. The level gate is
  available if the speech detector could not start. Compression and
  expansion follow the selected gate, so expansion cannot lower the
  signal that drives the level gate. Existing preferences still store
  both settings. Desktop adapts 8, 16 and 32 kHz APM blocks when needed.
- `cargo test --locked -p voice-engine --lib` passed ten tests.
  `cargo check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web`
  and `cargo check --locked -p app --no-default-features --features native,vaapi`
  passed. The Node worklet fixture passed readiness, fallback, gate
  priority and dynamics order checks. The local Chromium smoke test
  `node /tmp/accordance-audio-browser.mjs <generated rnnoise_worklet.wasm>`
  initialized RNNoise at 48 kHz and connected a fallback worklet at
  44.1 kHz with a generated input. Live calls, repeated joins, real
  microphone listening comparisons, and packaged Windows and macOS
  checks remain open.
- The updated `/tmp/accordance-capture-probe` passed with WebRTC's own
  suppression and echo cancellation off. Across 8, 16, 32, 44.1 and 48 kHz
  inputs, the denoiser callback received 480 samples when needed and the
  dynamics callback received the already-gated samples.

### Windows installer uninstall check

- Ran the workflow assertion via `[scriptblock]::Create` in Windows PowerShell.
  The local Run key without Accordance passed. Mocked `GetValueNames()`
  results rejected both Accordance and accordance and accepted Other.
  A missing key still raised an error. The GitHub installer run remains open.

### Earlier main-branch private microphone comparison (2026-12-21)

- Threats include sending the test to a call, acoustic pickup by a live
  mic, shared system audio and retaining samples after leaving Settings.
  The test owns its devices and in-memory clips. It has no call sender,
  storage or upload path. The UI removes it while unmuted in a call,
  sharing or transitioning. Closing the component cancels its task.
  Automatic gain and echo cancellation are outside the comparison.
- On Linux ARM64, both `cargo check --locked -p app --no-default-features --features native`
  and `cargo check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web`
  passed. `cargo test --locked -p voice-engine --lib` passed all 13 tests.
- `node tools/web-voice-check/check-worklets.mjs <generated rnnoise_worklet.wasm>`
  passed, including five-second bounds and silent monitoring at 44.1 and
  48 kHz. `node /tmp/mic-browser.mjs <generated rnnoise_worklet.wasm>`
  passed with headless Chrome, synthetic microphone, muted output and
  autoplay enabled. The initial unattended run timed out without autoplay.
- `XDG_RUNTIME_DIR=$(mktemp -d) dbus-run-session -- bash /tmp/probe.sh`
  ran a temporary Rust probe against named virtual PipeWire input/output.
  Capture timed out with the factory alone. Keeping an unnegotiated local
  connection alive initialized the audio transport and both playbacks
  completed. This probe preceded the non-48 kHz interpolation change.
  Physical devices, interactive UI, repeated live calls, remote silence
  and packaged Windows/macOS remain unchecked.

### Message search and pins client API (2026-12-21)

- Added shared queries for search, root message context and channel pins,
  plus the server-authorized pin toggle. Search replies carry the parent
  ID because messages.get rejects reply targets. File matches only carry
  the message ID, so resolve the parent before jumping to a file in a reply.
- `cargo +1.100.1 test --locked -p accordance-api --lib` passed 14 tests,
  including synthetic reply and file results. After installing the missing
  target, `cargo +1.100.1 check --locked -p accordance-api --target wasm32-unknown-unknown`
  passed. Client UI and live server checks remain open.
- `docker ps --format '{{.Names}}'` returned socket permission denied
  outside the sandbox too. The deployment restore remains open.

### Message search and pins UI (2026-12-23)

- Shared chat opens a read-only context panel so the live composer stays
  in its original channel. `messages.getOne` resolves reply attachments
  before fetching root context. Pin changes recheck state before toggling.
  Concurrent changes between read and toggle remain possible. The existing
  server enforces channel access, PIN_MESSAGES and root-only pinning.
- Linux ARM64, `cargo +1.100.1 test --locked -p accordance-api --lib`
  passed 14 tests with local socket access. `cargo +1.100.1 check --locked
  -p app --target wasm32-unknown-unknown --no-default-features --features web`
  passed.
- Three saved sign-in tests failed under default sandbox settings.
  `XDG_CONFIG_HOME=$(mktemp -d) DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent cargo +1.100.1 test --locked -p app --no-default-features --features native --bin accordance -- --test-threads=1`
  passed 49 tests including query limits and context ordering. The network
  updater test was ignored.
- Interactive desktop and browser checks with live accounts, Windows and
  macOS remain open. See CHECKLIST.md.

### Desktop isolation timing (2026-12-23)

Qualcomm ARM64, Omarchy Linux. Built with
`cargo +1.100.1 build --locked --release -p voice-engine --example mic_chain`.
For each SNR (0, 5, 15 dB) ran
`target/release/examples/mic_chain --snr "$snr" --out "$out" /usr/share/sounds/alsa/*_*.wav`
with a temporary output directory. The eight 48 kHz mono speech clips mixed
with synthetic noise reproduced the December 15 quality scores above.
With the speech gate on, RNNoise averaged 0.026–0.027 ms per 10 ms block
(p99 0.032–0.033 ms), enhanced isolation including RNNoise 0.090–0.091 ms
(p99 0.155–0.157 ms). Neither exceeded 10 ms in 18,168 blocks per mode.
These are offline wall times for Rust processing only. Live CPU, audible
switching, preference persistence and Windows x86 remain unverified.

Passed `cargo +1.100.1 test --locked -p voice-engine --lib switching_the_engine_in_a_call`
and `cargo +1.100.1 check --locked -p voice-engine --lib --target wasm32-unknown-unknown`.

## Screen-share shutdown and voice continuity (2026-12-20)

- Manual stop and capture ending use the same voice-engine shutdown. Stop
  the screen and its sound before signaling. Keep the microphone, mute state
  and call intact. Remember pending negotiation, producer closes and the
  sharing indicator until acknowledged. A temporary failure gets two retries
  after 200 and 600 ms. Each server reply has a five-second deadline. A
  permanent failure or exhausted retries leaves **Retry stopping share**.
- A cancelled request releases its tRPC reply slot. Leaving or transferring
  cancels the UI task. A new share waits for cleanup in both UI and engine.
  A delayed close could otherwise remove a replacement because the wire
  request identifies only the kind. The server checks the producer ID it
  observed before permission checks against the current ID under the room
  lock. Permission checks still apply, and revocation still removes the
  current producer. No signaling fields changed.
- Passed `cargo test --locked -p voice-engine --lib` (16),
  `cargo test --locked -p trpc-client --lib` (10),
  `cargo test --locked -p server voice::runtime::tests` (6) and
  `cargo test --locked -p mediasoup-signaling` (12 including fixtures).
  Strict Clippy passed for `cargo clippy --locked -p voice-engine --lib --tests -- -D warnings`
  and `cargo clippy --locked -p voice-engine --target wasm32-unknown-unknown --lib -- -D warnings`.
- Passed `cargo check --locked -p app --no-default-features --features native,vaapi`
  and `cargo check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web`.
- Built the local server with `PYTHON=/tmp/accordance-stop-venv/bin/python cargo build --locked -p server`
  after creating a temporary Python virtual environment for mediasoup's pip
  requirement. Ran a disposable loopback server with fresh data and two
  generated accounts. Passed `cargo test --locked -p voice-engine --test live a_screen_share_starts_stops_and_starts_again -- --ignored --test-threads=1`.
  Four Linux native test-pattern cycles covered immediate restart, refused
  close and manual retry, muted stop, and a dropped acknowledgement followed
  by a second close. The viewer detected the voice tone during pending
  cleanup and after stop. This checks sampled audio levels, not gap duration.
- Real microphones, shared system or tab audio, browser controls, device
  takeover during cleanup, packaged builds, Windows and macOS remain untested.

## Remote stream recovery (2026-12-20)

- Native and browser adapters subscribe before discovery. After the send
  connection is up, one task owns receive negotiation. Failed discovery or
  individual streams can recover while the call remains joined. Existing
  setup failures still roll back the join. No server or wire changes.
- Discovery uses the existing events and one snapshot on join or remote
  leave. Match closes by producer ID. If an announcement races a stale
  negative lookup, keep one fresh attempt. One job per member and kind plus
  one room lookup can wait. At most four requests run at once, with one
  slot reserved for voice or discovery. Retry temporary failures after
  250 ms, 1 s and 3 s. Each lookup attempt has a five-second deadline.
  Local UI status is checked on the existing half-second tick.
- Unavailable streams offer Retry and Dismiss. Codec failures explain why
  playback is unavailable. Stage receive SDP until the offer is accepted.
  If an accepted offer never gets its answer, preserve established playback
  and stop further receive negotiation on that connection. A user may need
  to rejoin. Leaving and takeover cancel the worker and its timers.
- Passed `cargo test --locked -p voice-engine --lib` (24, including 8 recovery
  tests), `cargo test --locked -p mediasoup-signaling` (12 including fixtures),
  `cargo fmt --all -- --check` and `git diff --check`.
- Passed `cargo clippy --locked -p voice-engine --lib --tests -- -D warnings`,
  `cargo clippy --locked -p voice-engine --lib --target wasm32-unknown-unknown -- -D warnings`,
  `cargo check --locked -p app --no-default-features --features native,vaapi`
  and `cargo check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web`.
- Ran `cargo test --locked -p voice-engine --test live -- --ignored --test-threads=1`
  with a fresh local server, two temporary accounts, generated tones and
  test patterns on Linux. The first suite hit the per-user join limit.
  Removed redundant sign-ins in the relay setup and all four tests passed
  with rate limits enabled. Covered rapid rejoins and share restarts,
  failed initial discovery, manual retry, a dropped consume reply, retained
  share mute and member gain, and device takeover during recovery.
  After adding the stale negative lookup regression, reran
  `cargo test --locked -p voice-engine --test live remote_recovery_keeps_voice_and_retries_missing_streams -- --ignored --test-threads=1`
  on a fresh server. It passed.
- Browser playback, packaged desktop clients, Windows, macOS, real devices,
  audible gain and the rendered controls remain manual checks.

## Microphone settings and processing order (2026-12-20)

The Audio page uses each control's timing for both help text and edits. A join
keeps its original options across retries. On success, the latest live settings
refresh the level gate, threshold, noise cancellation and desktop model choice.
Browser suppression without RNNoise takes effect on the next join, as do the
speech gate, echo cancellation, automatic gain, compressor and expander.

Keep this order for calls and the planned private mic test wherever capture
permits it. Platform echo cancellation and gain precede noise suppression,
speech gating, level gating and combined dynamics. Compression limits peaks.
Enhanced isolation replaces RNNoise output once ready. RNNoise still supplies
speech detection when required, even with suppression off.

- Passed `cargo test --locked -p voice-engine --lib` (26) and
  `cargo check --locked -p voice-engine --example mic_stress`.
- `cargo test --locked -p app --bin accordance --no-default-features --features native,vaapi`
  passed 47 including the three microphone tests. One network test was ignored.
  Three sign-in tests hit read-only storage. All five sign-in tests passed
  rerunning the command with `saved_sign_in::tests -- --test-threads=1`,
  a temporary XDG_CONFIG_HOME and DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent.
- Passed `cargo check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web`
  and `node tools/web-voice-check/check-worklets.mjs <generated rnnoise_worklet.wasm>`
  including gate ordering with compression and expansion.
- Passed `cargo fmt --all -- --check` and `git diff --check`.
  The retry test compares saved settings with a join snapshot. No live call,
  physical microphone, interactive browser, Windows or macOS checks were run.

## TEN VAD offline comparison (2026-12-20)

Keep RNNoise as the live detector pending stronger results and clarification
of [TEN VAD's extra license conditions](https://github.com/TEN-framework/ten-vad/blob/d3bf5b1719f89e81c91d42c9bdc6b23fa5cf6a76/LICENSE)
on competition with Agora and enabling third-party applications. No upstream
code, model or dependency was added. The offline trial feeds a detector and
GigaEdge Enhance the same noisy input. It uses the detector's probability to
gate the isolated audio, falling back to RNNoise on missing or invalid scores.
The measured TEN build returned -1 on the first 10 ms block of each run.

- Ryzen 7 8840U, CachyOS Linux 7.3.9, Node 26.13.1, TEN WebAssembly
  d3bf5b1719f89e81c91d42c9bdc6b23fa5cf6a76. The upstream Linux shared library
  needed unavailable libc++ and libc++abi. No native TEN measurement.
- Converted eight ALSA Front, Rear and Side test clips in filename order to
  48 kHz mono PCM16 with ffmpeg. Ran `cargo build --locked -p voice-engine --example mic_chain`
  and `target/debug/examples/mic_chain --snr <dB> --out <dir> <clips...>`
  for 0, 5 and 15 dB. Each mix was 60.56 seconds with fan, hum and clicks.
  Ran `ffmpeg -i noisy.wav -ar 16000 -ac 1 -f s16le input.pcm` then
  `node tools/web-voice-check/ten-vad-trial.mjs <lib/Web> input.pcm > scores.txt`.
  Repeated mic_chain with the same arguments plus `--vad scores.txt`. The
  RNNoise baseline matched the previous WAV byte for byte at each SNR.
- Detector loop CPU 454–461 ms per mix, p99 call time 0.159–0.163 ms,
  16 MiB WASM heap. This excludes ffmpeg resampling and GigaEdge. No live
  latency, drop, physical mic, real browser, Windows or macOS measurements.
- At the existing open/continue thresholds of 0.60/0.30, TEN preserved less
  onset energy and left more pause noise at all three SNRs. Also tested
  0.50/0.25 by mapping scores into the same gate's open/continue/closed
  ranges with `awk '{print ($1 < 0 ? -1 : ($1 >= 0.50 ? 1 : ($1 >= 0.25 ? 0.4 : 0)))}' scores.txt > adjusted.txt`
  and passing `--vad adjusted.txt`. Onset is energy retained in the first
  50 ms, not a word recognition rate. More negative pause noise is better.

| SNR | RNNoise onset / pause dB | TEN 0.60/0.30 | TEN 0.50/0.25 |
| --- | --- | --- | --- |
| 0 dB | 72% / -30.8 | 69% / -29.0 | 84% / -27.5 |
| 5 dB | 83% / -29.8 | 71% / -27.4 | 85% / -26.1 |
| 15 dB | 93% / -30.1 | 80% / -27.7 | 96% / -27.1 |

The adjusted thresholds improved SI-SDR by 1.7, 1.8 and 4.3 dB respectively,
but left 3.0–3.7 dB more noise between phrases on this small sample.

Verified on dev with `cargo test --locked -p voice-engine --lib` (14 passed),
`cargo clippy --locked -p voice-engine --lib --example mic_chain -- -D warnings`
and `cargo check --locked -p voice-engine --target wasm32-unknown-unknown`.
The Node trial reproduced all 6,056 scores for the 5 dB mix.
Passed `cargo test --locked -p voice-engine --lib` (27),
`cargo clippy --locked -p voice-engine --lib --example mic_chain -- -D warnings`,
`cargo check --locked -p app --no-default-features --features native,vaapi`,
`cargo check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web`,
`cargo fmt --all -- --check` and `git diff --check`.

## Silero VAD offline comparison (2026-12-20)

Silero at 0.30 open / 0.25 continue is the strongest candidate from this
small sweep for a live trial. Keep RNNoise live pending validation. At these
thresholds, Silero kept more onset energy than RNNoise at all three SNRs and
left less pause noise than adjusted TEN. TEN kept more of the onset at 0 dB.
The same eight public ALSA clips served for tuning and evaluation. These are
energy measures, not word accuracy or listener ratings.

| SNR | Detector (open/continue) | First 50 ms | Last 150 ms | Pause noise dB | SI-SDR dB |
| --- | --- | --- | --- | --- | --- |
| 0 | RNNoise 0.60/0.30 | 72% | 97% | -30.8 | 10.7 |
| 0 | TEN 0.50/0.25 | 84% | 98% | -27.5 | 12.4 |
| 0 | Silero 0.60/0.30 | 76% | 98% | -31.5 | 11.9 |
| 0 | Silero 0.50/0.25 | 79% | 98% | -31.5 | 12.2 |
| 0 | Silero 0.30/0.25 | 81% | 98% | -31.3 | 12.3 |
| 5 | RNNoise 0.60/0.30 | 83% | 96% | -29.8 | 13.6 |
| 5 | TEN 0.50/0.25 | 85% | 97% | -26.1 | 15.4 |
| 5 | Silero 0.60/0.30 | 84% | 97% | -29.6 | 15.3 |
| 5 | Silero 0.50/0.25 | 87% | 97% | -29.5 | 15.7 |
| 5 | Silero 0.30/0.25 | 90% | 97% | -29.5 | 16.1 |
| 15 | RNNoise 0.60/0.30 | 93% | 98% | -30.1 | 17.5 |
| 15 | TEN 0.50/0.25 | 96% | 98% | -27.1 | 21.8 |
| 15 | Silero 0.60/0.30 | 92% | 98% | -29.1 | 20.2 |
| 15 | Silero 0.50/0.25 | 94% | 98% | -29.1 | 21.1 |
| 15 | Silero 0.30/0.25 | 97% | 98% | -29.0 | 21.8 |

- Reused the TEN trial machine, 60.56 s PCM mixes and GigaEdge Enhance
  harness. More negative pause noise and higher SI-SDR are better. Used
  [Silero's 16 kHz opset 15 model](https://github.com/snakers4/silero-vad/tree/446da2ad95fc90d67a3b12e12ea3f5410b9b3ec4/src/silero_vad/data)
  and single-threaded ONNX Runtime Web in Node. No app dependency changes.
- Ran `npm install --ignore-scripts --no-audit --no-fund --prefix <trial> onnxruntime-web@1.23.2`
  and `node tools/web-voice-check/silero-vad-trial.mjs <trial> silero_vad_16k_op15.onnx input.pcm > scores.txt`.
  The 1,892 complete 32 ms windows used 64 samples of history and recurrent
  state. Each 10 ms gate block used the latest completed prediction. The
  first three blocks used RNNoise. No future scores or extra audio buffering.
- Ran `target/debug/examples/mic_chain --snr <dB> --vad <scores> --out <dir> <clips...>`
  with raw scores, the TEN trial's awk mapping and that mapping with 0.30
  replacing 0.50. All nine mixes and RNNoise baseline WAVs matched the TEN
  trial byte for byte. Both detectors reproduced their scores on rerun.
  `node --check tools/web-voice-check/silero-vad-trial.mjs` and `git diff --check` passed.
- Fresh Node processes on Ryzen 7 8840U, CachyOS Linux, Node 26.13.1.
  Silero loop CPU 1,005–1,017 ms per mix, p99 0.43–0.48 ms per window,
  session initialization 114–118 ms, peak process RSS 265–269 MiB.
  TEN loop CPU 357–366 ms, p99 0.127–0.132 ms per 10 ms, peak RSS 72–75 MiB
  measured with process.resourceUsage().maxRSS. RSS includes the runtime.
  CPU excludes resampling, initialization and isolation. No live latency,
  deadline misses, native inference, browser, physical mic, Windows or
  macOS measurements. Test new speakers and real noise before selecting a default.

## Standalone Rust Silero feasibility check (2026-12-20)

Ran the [trial commands](../tools/silero-trial/README.md) against the three
16 kHz mixes from the Silero comparison above, same Ryzen 7 8840U and CachyOS.
Both rustc -O builds passed check.mjs against the ONNX reference across
18,168 gate blocks (5,676 model windows). Maximum absolute probability
difference was below 0.000004. All decisions matched for fallback and
thresholds 0.25, 0.30, 0.50 and 0.60.

Each 60.56 s input took 111–113 ms native and 327–331 ms WASM in Node
for the detector loop, measured as elapsed time. Per-window p99 was
75–97 microseconds native and 0.210–0.234 ms WASM. The stripped WASM
module was 1,264,016 bytes with embedded weights. Linear memory was
3,735,552 bytes. Node process.resourceUsage().maxRSS on check.mjs gave
75–76 MiB including the harness, versus 265–269 MiB for the earlier ONNX
runner. These are separate harnesses, not estimates of app memory savings.
No resampling, real-time deadline, live microphone, browser AudioWorklet,
Windows or macOS checks. The trial changes no live call behavior.

## Shared Silero speech gate

2026-12-20. Desktop capture and the browser's 48 kHz worklet now use
`crates/speech-gate`. Silero at 0.30/0.25 analyzes the same raw input used
for suppression. The gate acts on the selected model's output before the
level gate and dynamics. The 63-tap decimator adds about 0.65 ms of detector
delay only. Each channel holds the last completed prediction. RNNoise at
0.60/0.30 covers startup, failed weight validation or invalid scores.
Existing browser fallback without a working 48 kHz processor still cannot
provide the speech gate. Silero's MIT notice is in Settings → About.

- Reproduced the packed weights with `node tools/silero-trial/extract.cjs <trial> <model>`
  and compared with `cmp`. The [parity check](../tools/silero-trial/README.md)
  now imports the shared Rust model. Native and WASM matched all threshold
  decisions for all three 16 kHz mixes, with maximum error under 0.000004.
- Ran `cargo build --locked -p voice-engine --example mic_chain` then
  `target/debug/examples/mic_chain --snr <dB> --vad <adjusted-silero-scores> --out <dir> <clips...>`.
  Same machine and mixes as above. With GigaEdge Enhance and the streaming
  48 kHz path, onset / tail / pause dB / SI-SDR at 0, 5, 15 dB SNR were
  81% / 98% / -31.3 / 12.3, 90% / 97% / -29.4 / 16.1 and
  96% / 98% / -29.0 / 21.7. The offline reference used ffmpeg resampling.
  The harness also reports the RNNoise baseline and external detector.
- Passed `cargo test --locked -p speech-gate -p voice-engine --lib` (5 + 26),
  `cargo clippy --locked -p speech-gate --all-targets -- -D warnings`,
  `cargo clippy --locked -p rnnoise-worklet --target wasm32-unknown-unknown -- -D warnings`
  and `cargo clippy --locked -p voice-engine --lib --example mic_chain -- -D warnings`.
  Both app checks above, `cargo fmt --all -- --check` and `git diff --check` passed.
- Passed `cargo build --locked -p rnnoise-worklet --release --target wasm32-unknown-unknown`
  and `node tools/web-voice-check/check-worklets.mjs`. Headless Chromium
  `node /tmp/accord-silero/browser.mjs` rendered the first 8 s of the 5 dB
  mix through three separate 48 kHz OfflineAudioContexts with suppression
  on/off/on. Initial pause RMS was zero, speech region RMS 0.061/0.086/0.061.
  `node /tmp/accord-silero/measure.cjs` on the 60.56 s mix, RNNoise plus
  gating, gave 888–898 ms loop CPU, 0.274 ms p99 per 10 ms block, 3.69 MiB
  linear memory, no measured inference over 2.67 ms in two passes. This is
  offline timing, not a real-time callback or drop-rate measurement.
- Passed `cargo test --locked -p voice-engine --test live -- --ignored --test-threads=1`
  on a fresh local server with generated accounts (4 tests including repeated
  screen-share shutdown, mute state and voice continuity). Generated tones
  bypass real microphone capture. Physical mic, live browser calls, Windows
  and macOS remain unverified.

## Opening Settings during a voice call on Linux ARM64

- Running the downloaded AppImage with `RUST_BACKTRACE=1` and filtering
  stderr for panic locations and frames caught exit 101 during an active
  call. Dioxus `assign_node_id` reached `node_at_path` with an invalid
  starting node at the original mutator.rs line 164.
- `cargo +1.100.1 test --locked -p blitz-dom --lib stale_element_mapping`
  reproduced the invalid key at that lookup. After subtree cleanup, an old
  child ID can refer to a fresh template root. Deferred cleanup now requires
  an explicitly detached node. Reattachment clears the flag.
- `cargo +1.100.1 test --locked -p blitz-dom --lib` passed all 12 tests.
  Live in-call verification of the patched renderer remains open.
- `cargo +1.100.1 build --locked --release -p app --no-default-features --features native,vaapi --bin accordance`
  passed on Linux ARM64. A similar Linux x86_64 report has no trace yet.

## Settings access in portrait windows

When members are undocked, the chat and voice headers now expose the same
Settings action as the members drawer. The Linux ARM64 release build
(`cargo +1.100.1 build --locked --release -p app --no-default-features --features native,vaapi --bin accordance`)
and `cargo +1.100.1 check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web`
passed. Live portrait checks are listed in CHECKLIST.md.

## Close to tray on Hyprland

- On Linux ARM64, `busctl --user get-property org.kde.StatusNotifierWatcher /StatusNotifierWatcher org.kde.StatusNotifierWatcher IsStatusNotifierHostRegistered`
  returned true. `busctl --user call org.freedesktop.Notifications /org/freedesktop/Notifications org.freedesktop.Notifications GetCapabilities`
  omitted sound. Use the existing local member-join cue when the notification
  service cannot play the named system sound.
- A disposable window verified the installed Hyprland Lua dispatcher over
  the local socket. Only the numeric process ID enters the window selector.
  The compositor worker coalesces requests and keeps IPC off the UI thread.
- `python smoke.py` in a temporary test directory drove an isolated test
  window with the app's actual close hook and tray. Two close/restore cycles
  passed via StatusNotifierItem Activate and TrayMenu Show. Tray Quit exited
  0. With the window parked, a timed synthetic mention returned a notification
  ID and a child pw-play process was observed. No account or call was used.
- Removed the temporary test entry point. `cargo +1.100.1 build --locked --release -p app --no-default-features --features native,vaapi --bin accordance`
  passed. Live call, panel restart, other compositors and Windows remain open.

## License review and redistribution evidence (2026-12-26)

- [LICSPLIT.md](../LICSPLIT.md) records the decision to keep MIT for original
  source, the review roles, distribution issues and open permissions.
  [Release findings](UPSTREAM-LICENSES.md) identify the inspected v0.2.5
  artifacts. `sha256sum`, `unsquashfs`, `7z`, `readelf -d`, `nm -D` and
  `strings` identified GPL-enabled FFmpeg and the ZVBI dependency in both
  AppImages, and LGPLv3-or-later FFmpeg DLLs on Windows. The three LiveKit
  WebRTC archives have separate LGPL FFmpeg code. Python `zipfile` and
  `hashlib` verified all three archive hashes and the exact extracted
  notices against `licenses/native/webrtc-archives.json`.
- After `cargo +1.100.1 fetch --locked` for missing targets,
  `RUSTUP_TOOLCHAIN=1.100.1 python3 tools/rust-notices.py` enumerated 620
  registry versions across seven configurations. Regeneration produced
  the same SHA-256. No lockfile change.
- `cargo +1.100.1 fmt --all --check` passed. Both `check` and `clippy`
  passed with `--locked --offline -p app --no-default-features` for
  `--features native,vaapi` on Linux ARM64 and
  `--target wasm32-unknown-unknown --features web`. CUDA headers were absent.
  `cargo +1.100.1 test --locked --offline -p app --no-default-features --features native,vaapi`
  passed 57 with 2 ignored, including notice pagination. The initial run
  hit sandbox restrictions in saved sign-in tests. The passing run used
  temporary XDG config and an isolated D-Bus address.
- Linux cross-packaging with `makensis -WX` succeeded with and without
  FFmpeg. `7z` extraction and `cmp` verified the installer payload and
  both license texts. Checked Docker notice COPY inputs and documentation
  links. Windows install and uninstall, Docker builds, live app UI, media
  sessions, replacement and relinking remain unverified.
- `python3 -B tools/website/package.py --refresh-docs` produced the website ZIP.
  `python3 -B tools/website/check_guides.py target/accordance-website.zip`
  verified the 26 About sources plus LICSPLIT.md and 13 offline guides.
  Headless Chrome at 375 and 1280 pixels found mediasoup, NVIDIA and
  OpenH264, handled empty results and clearing the search, and expanded
  a notice without horizontal overflow. No production deployment.

### 2026-12-26 — GPLv3 and private NvCodec build

The maintainer selected GPL-3.0-only for Accordance, superseding the MIT
recommendation above. Earlier grants and upstream terms remain intact.
See [LICSPLIT](../LICSPLIT.md) for the NVIDIA distribution restrictions,
Linux ZVBI conflict and unresolved source and relinking work.

- `git show 5a851d1:licenses/GPL-3.0.txt | cmp - LICENSE` passed.
  `cargo +1.100.1 metadata --locked --offline --no-deps --format-version 1`
  reported GPL-3.0-only for 13 workspace packages and, separately, the
  deepfilter trial. No dependency or lockfile changes.
- Verified private visibility and sole owner access with `gh repo view`
  and the collaborators API. Fetched private revision `9b0147a` through
  `tools/with-nvcodec.sh` from GitHub. `git rev-parse HEAD:` matched
  the original tree `49c95f21a06947e4dc693bbc473bab7ef692f96a`.
  `diff -qr --exclude=.git` confirmed all 12 files unchanged. A modified
  checkout and an unavailable repository each failed closed.
- On Linux ARM64 with CUDA 12.6.77 headers, ran
  `tools/with-nvcodec.sh cargo +1.100.1 build --locked --offline -p app --no-default-features --features native,vaapi`
  and the corresponding `test` for `settings::licenses`. The test passed.
  `ar t` showed three private codec objects. `nm -C` and a binary text
  check found the decoder and NVIDIA attribution. Repeated the public
  build without the wrapper in the same target directory with CUDA
  headers installed. The archive and executable excluded the private
  codecs and the optional attribution. The full public app tests passed
  57 with 2 ignored using isolated XDG config and D-Bus.
- `cargo +1.100.1 fmt --all --check` and `cargo +1.100.1 clippy --locked --offline -p app --no-default-features`
  passed with `--features native,vaapi` and with
  `--features web --target wasm32-unknown-unknown`. Standalone rustfmt
  reports existing layout differences in the excluded LiveKit build script.
  `rustc +1.100.1 --edition=2024 --test tools/product-notices.rs` passed
  for all four products. The Docker selector emitted 272 server packages.
- `makensis -WX` and `7z` verified the Windows payload with and without
  FFmpeg. `cmp` verified the GPL in both and the LGPL with FFmpeg.
  `python3 -B tools/website/package.py --refresh-docs target/accordance-website.zip`
  and `python3 -B tools/website/check_guides.py target/accordance-website.zip`
  verified 25 notices and 13 guides. Chrome search and layout passed at
  375 and 1280 pixels. Checked local document links.
- No GPU playback, live calls, Windows installation, macOS build, Docker
  image build, library relinking, website deployment or release was tested
  or performed in this step.

### 2026-12-26 — Protected NvCodec build on GitHub Actions

- The public workflow runs only on `cleanup` behind the `nvcodec`
  environment. Reviewed the GitHub environment, branch policy and deploy
  key metadata with `gh api`. Verified required review, disabled admin
  bypass and read-only access to the private repository. The environment
  secret is scoped to the SDK checkout. A strict host-key SSH check with
  `git ls-remote` using only the deploy key returned the pinned revision.
- The workflow excludes pull requests, caches and artifact uploads.
  Compiler output may contain private source and stays on the runner.
  Review the complete code and dependency changes before approval.
  `actionlint` passed for the protected build, AppImage and Windows
  workflows. Ruby YAML parsing and `bash -n` passed for the new job.
  A successful remote compilation still requires an approved run.

### 2026-12-26 — Automatic NvCodec builds on Accordance branches

- The owner requested automatic approval on every branch. This supersedes
  the manual review and cleanup-only settings above. GitHub ended the old
  waiting job before runner startup when the manual requirement changed.
- `gh api` verified the branch-only environment patterns `*` and `**/*`,
  no required reviewers, admin bypass disabled, and a read-only deploy key.
  Ruby `File.fnmatch` with `FNM_PATHNAME` matched all six current branches
  and a nested branch. The workflow keeps the existing path triggers and
  limits dispatch, pushes and reruns to the repository owner. Any workflow
  on an allowed branch could request this environment. Restrict write access.
- `actionlint .github/workflows/nvcodec.yml`, shell syntax checks for the
  workflow steps, and `git diff --check` passed. The all-branch policy
  does not copy the workflow or the SDK integration to older branches.

### 2026-12-26 — Linux WebRTC VA-API probe

- `gh api` confirmed that [the previous NvCodec run](https://github.com/Zazen9/Accordance/actions/runs/52008072081)
  completed without approvals or artifact uploads. Its NVIDIA checks passed.
  The [public Linux job](https://github.com/Zazen9/Accordance/actions/runs/52008078466/job/160803809223)
  repeatedly reported missing libva. The x86 WebRTC probe skipped its
  VA-API H.264 factory. Accordance separately probes FFmpeg VA-API and
  NVENC for screen sharing and retains libx264 fallback in automatic mode.
- Added `libva-dev` and `pkg-config --modversion libva libva-drm` to x64
  Linux CI, AppImage packaging and the protected build. The latter checks
  the linked VA-API factory alongside both NVIDIA codec symbols. The
  updated warning identifies the skipped encoder in local builds.
- `actionlint` and shell syntax checks passed for the three workflows.
  `python3 -B tools/website/package.py --refresh-docs target/accordance-website.zip`
  validated 13 guides. `cargo +1.100.1 check --locked --offline -p app --no-default-features --features native,vaapi`
  passed on Linux ARM64. That target skips the x86 WebRTC probe. Runtime
  acceleration still needs a compatible GPU, driver and device access.

### Website license verification after branch cleanup

- `gh api repos/Zazen9/Accordance/contents/LICSPLIT.md?ref=main` confirmed
  the review is available on `main`. Updated the website link after the
  `cleanup` branch was deleted.
- `python3 -B tools/website/package.py target/accordance-website.zip` validated
  13 guides and local links. A Python ZIP and HTML comparison matched all
  25 notice sections to their source files, including all app notice sources
  and the server worker. Of these sections, 24 cover components other than
  NVIDIA. The release issues in [LICSPLIT.md](../LICSPLIT.md) remain open.
- `curl` could not connect to `https://accordance.chat/licenses.html` from
  this environment. Live deployment remains unverified.

### 2026-12-26 — NvCodec in GitHub Linux AppImages

- The owner requested automatic private SDK checkout and downloadable x64
  and ARM64 binaries. Windows retains FFmpeg NVENC. The server uses
  mediasoup, confirmed by `cargo +1.100.1 tree --locked --offline -p server`.
  Neither workflow needs SDK credentials.
- `gh api` confirmed the existing branch rules and the added version tag
  rule for the `nvcodec` environment. Limit access to trusted code on these
  refs. Use a pinned checkout, suppress compiler output that could quote
  source, disable build cache uploads and check the extracted AppImage.
- `actionlint`, `bash -n`, Ruby YAML parsing and `git diff --check` passed.
  `bash tools/ci/check-nvcodec.sh` accepted a synthetic executable with
  codec and attribution markers, rejected a source file alongside it and
  rejected the extracted v0.2.5 ARM64 executable without NvEncoder.
- The [first packaging run](https://github.com/Zazen9/Accordance/actions/runs/52024010398)
  caught a missing ARM64 wheel hash. Verified both Linux architectures
  and both wheel tags against PyPI 12.6.77 using Python `hashlib` and
  `zipfile`, including the CUDA header path. Kept pip hash checks enabled.
- `gh workflow run linux-appimage.yml --ref dev` at `e41b436` produced
  [two downloadable AppImages](https://github.com/Zazen9/Accordance/actions/runs/52024521200).
  Both passed launch and icon checks. The release job skipped the branch
  run. [CI](https://github.com/Zazen9/Accordance/actions/runs/52024521652)
  and the [NvCodec check](https://github.com/Zazen9/Accordance/actions/runs/52024521789)
  passed on the same commit.
- `gh run download 52024521200`, `sha256sum -c SHA256SUMS`, `unsquashfs`
  and `bash tools/ci/check-nvcodec.sh` verified both downloads. Python
  matched the full NVIDIA notice in both executables and found no copies
  of the 12 SDK inputs among 152 x64 and 280 ARM64 regular files or as
  complete files embedded in either executable.
- Exercised the tag release shell step with a temporary mock `gh` and
  sample artifacts. Creation, upload to an existing release and rejection
  of a corrupted image passed. No real release tag or GPU test was run.

## Android APK runner setup

- Removed the standalone `sdkmanager` invocation after it exited 127.
  The [Ubuntu 24.04 runner inventory](https://github.com/actions/runner-images/blob/main/images/ubuntu/Ubuntu2404-Readme.md#android)
  lists Android platform 35 and Build Tools 34.0.0 under the runner SDK.
- Ruby YAML parsing, `bash -n` for both remaining shell steps and
  `git diff --check` passed locally. Hosted APK packaging is unverified.

## Android server switching

- The APK keeps selected HTTPS origins in activity preferences and reopens the
  last selection, including the single address saved by an older installation.
  Switching closes the previous WebView through the existing cleanup path.
- `gradle --project-dir apk --offline assembleDebug`, `apksigner verify` on
  the debug APK and `git diff --check` passed. Relaunch, repeated switching,
  per-server sign-in and switching during a call still need a device check.

## Android foreground refresh

- After 60 seconds stopped, the activity reopens the selected server using
  the cold-launch path. A shorter absence keeps the page. Time spent in
  an outstanding document picker or Android microphone prompt is exempt.
- `gradle --project-dir apk --offline assembleDebug`, `apksigner verify`
  and `git diff --check` passed. Screen-lock recovery, short and long app
  switches, repeated returns and picker callbacks still need a device check.
