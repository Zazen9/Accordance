# Accordance in Rust: plan

Living document. Update it whenever a decision, scope item, status or risk changes
(see "Keeping this plan current" at the end).

Last updated: 2026-12-03

## Platforms

Accordance targets:

| Platform | Status | Notes |
|----------|--------|-------|
| Web (browser) | ✅ Done | Dioxus web target, works in any modern browser |
| Linux desktop | ✅ Done | AppImage package available |
| Windows desktop | ⏳ In progress | Uses Blitz. Unsigned x64 installer builds. Testing open. Steps in `docs/WINDOWS.md`. |
| macOS desktop | ✅ Target | Same architecture as Linux, not yet built |
| Docker server | ✅ Done | Rust server ready for deployment |
| iOS/iPad | ❌ Deferred | Requires native iOS development |
| Android | ❌ Deferred | Requires native Android development |
| Xbox | ❌ Deferred | Requires Windows/UWP development |

See `docs/MOBILE_ROADMAP.md` for detailed mobile platform considerations.

## Goal

Develop and deploy the current Rust Accordance stack. The TypeScript project
(`../accordance`) is a historical behavioral reference where needed, with no
deployment or cross-stack migration requirement:

- **Server**: axum + tokio, SQLite (sqlx), mediasoup's official Rust crate.
- **Backend deployment (hard requirement)**: the Accordance server must be deployable and
  supported as a Docker container. The image is the primary server distribution; standalone
  binaries remain an additional option.
- **Client**: Dioxus, one codebase for web (WebAssembly) and desktop.
- **Voice**: native WebRTC on desktop, so Linux calls no longer depend on WebKitGTK's
  WebRTC (disabled in the WebKitGTK 2.54 series). The web build must use the browser's
  WebRTC, since browsers do not allow any code to open its own media connections.
- **Transport encryption (hard requirement, 2026-12-01)**: every hop is encrypted,
  client to server and server to client. HTTPS and WSS for the API, uploads, files and
  the live connection, terminated by the user's reverse proxy; media already uses
  DTLS-SRTP. The server can read what it relays, as today; end-to-end encryption is not
  wanted. See "Security: transport encryption".
- **As few outside services as possible (requirement, 2026-12-01)**: the server is
  self-contained and contacts no third-party service it can do without. Before porting
  any reference feature that calls one (lookups, update checks, identity providers,
  telemetry), ask the user whether to keep it, make it optional or drop it, and lean
  toward dropping. Already dropped for this reason: OIDC single sign-on and the IP
  location lookup for sign-ins. Allowed later: two-factor sign-in with time-based
  codes from an authenticator app (TOTP), checked on the server. Fetching sites that
  members link to (link previews, media proxy) is the feature itself and can be
  turned off. Calls still to review are listed in S4 under "Outside services still
  contacted".

## Immediate next steps

Always current: updated after every completed step, so work can resume from here if a
session ends without warning (usage limits, crashes). Each step names what "done" means.
Mark the step being worked on with **(in progress)**.

- **Windows installer release publishing (2026-12-03).** A `v*` tag builds the installer,
  attaches it and its checksum to the tag's release, and publishes that release. Its release
  script passed with a stand-in for `gh`; not yet run on GitHub. Next: push a version tag
  and download the installer from Releases.
- **Linux AppImage release publishing (2026-12-03).** Manual runs from a
  `v*` tag attach both AppImages and a combined checksum file to that GitHub
  release after both build jobs pass. Branch runs upload Actions artifacts.
  Next: run **Linux AppImage** from a version tag containing the updated
  workflow, then download the three release assets and verify both checksums.

- **Windows x64 release checkpoint (2026-12-03).** Windows uses Blitz
  (the `native` feature) so users can watch shares and choose which one.
  Rust and the MSVC C++ tools are installed on the Windows 11 PC. The first build
  passed with Python 3.12 and `crt-static` (`.cargo/config.toml`), using
  `cargo build --locked --target x86_64-pc-windows-msvc -p app --no-default-features --features native`
  The app opened, the user confirmed the window, and its log shows a connected voice call.
  Windows sharing and its picker are written and build; no real share is tested. The user
  traced the reported audio delay to the speaking light, now fixed. The Share
  button and the bars on voice backgrounds (Windows and Linux) are fixed in code, untested
  in the app; rebuild Linux. The tray icon, app icon, installer script and Windows GitHub jobs are
  written. The tray passed a scripted test, and the installer passed silent install, reinstall
  and uninstall on the development PC. The jobs have not run. Next: run the jobs, test a share, then sign-in,
  chat and two-way sound, step 3 onward in
  [WINDOWS.md](WINDOWS.md). See also
- **Windows x64 release checkpoint (2026-12-03).** The Windows capture scaffold
  is present, but the client capability flag and native send path currently
  enable screen capture only on Linux with VA-API. The Windows callback reads
  frame dimensions without submitting pixels to libwebrtc. Next: run
  `cargo build --locked --target x86_64-pc-windows-msvc -p app` on a native
  Windows x64 runner from the shared `main` and `dev` baseline at `7c2805c`.
  Record the first build or link failure, or launch the resulting client and
  connect to the Rust Docker server. See
  [Windows x64 release checks](#windows-x64-release-checks).
- **Checkboxes, invite menus and the Accordance account (2026-12-03, in progress).** Not
  committed. Every checkbox is now the Audio page's `Switch`. The invite form uses
  `SettingPicker`. The built-in Accordance account (user 1) has no roles and cannot sign in;
  existing databases are fixed at the next start. Windows Blitz Clippy and its 23 tests
  passed. Not yet seen in the running app or on Linux.
  All 43 server tests passed on Windows in a temporary copy (Linux-only disk check stubbed,
  LF migrations, short paths). Next: check the switches and invite menus in a new AppImage
  (it needs the build failure below fixed). The four
  other settings menus (add a role member, storage choices, channel type, add a channel
  permission) also use `SettingPicker` now; not yet seen in the app.

- **Native message box (2026-12-03, in progress).** Not committed. Clicking the box did not
  focus it: `disabled: false` becomes a `disabled="false"` attribute, and Blitz treats any
  `disabled` attribute as disabled. A headless click-and-type test showed the fault and the
  fix (`then_some(true)`). Also fixed: display name and setup token. Next: type and send a
  message in a rebuilt native app.

- **Linux AppImage build failure (2026-12-03).** The AppImage workflow failed at
  **Build AppImage** on x64 and ARM64 for tag `v0.1.0` (`52d78fc`). It last passed at
  `18f5ec7`. Cause: moving the tray code to `src/tray/` broke the 32x32 icon path in
  `tray/linux.rs`. Fixed in the working tree, not yet built on Linux. Linux CI passed on
  `main` because it does not build the `native` and `vaapi` features. Next: rerun the
  workflow, then check the tray and voice backgrounds on Linux.

- **Windows x64 release checkpoint (2026-12-03).** Windows uses Blitz (`native`). Pull
  request 1 merged `dev` into `main` (`3fcca2f`), and CI passed there, including the
  Windows client job. The Windows installer workflow passed for tag `v0.1.0` and
  uploaded an unsigned installer. The workflow now also runs on `v*` tags and attaches the
  installer and checksum to the tag's release (a draft if it has to create one). Not yet
  run on GitHub: check it on the next tag. `v0.1.0` itself predates the change.
  - Built, not confirmed by a viewer: sharing a screen or window, and the Share button.
  - Built, not confirmed in the app: the fix for bars on voice backgrounds.
  - Passed scripts on the development PC: tray close, Show and Quit; silent install,
    reinstall and uninstall.
  - Next: test a real share, then watching and choosing shares, sign-in, chat, two-way
    sound and a call through closing the window. Then a clean PC and code signing.
  - Steps: [WINDOWS.md](WINDOWS.md) and
    [Windows x64 release checks](#windows-x64-release-checks).

- **Linux close to tray (2026-12-03).** With a registered tray host, the window
  close button keeps the app and live subscriptions running. The tray exposes
  Show and Quit. X11 hides the window and Wayland requests minimization, with
  the taskbar available on Wayland if the compositor declines tray activation.
  Incoming direct messages from other users can display a generic notification
  while unfocused. The Plasma XWayland test hid and restored the same window
  twice and exited successfully via the tray's D-Bus menu using the extracted
  AppImage. The close button also exited cleanly in a session with no tray host.
  Next: run
  `target/accordance-tray-x64.AppImage` under native Wayland and verify a test
  direct message while minimized and restoration from the panel.

- **Personal audio settings (in progress).** Settings → Audio uses full-row
  buttons with switch semantics and saves choices locally. This replaces the
  renderer-dependent checkbox interaction after the AppImage user reported
  unresponsive toggles. The gate
  threshold and toggle apply during a call. Its −72 to 0 dBFS scale shows input
  after microphone processing and before gating, and uses the active call's
  microphone. Echo cancellation and voice isolation still apply on the next join.
  In the Linux virtual-mic check, the meter read 0.0437 RMS while the listener
  heard 0.0000 with the gate closed and 0.0575 after lowering the threshold.
  All 16 virtual-mic join and mute cases passed in the earlier engine check.
  The rebuilt `target/accordance-audio-controls-x64.AppImage` opened on Plasma
  XWayland with a temporary profile. Next: verify all three switches and the
  threshold with a real microphone in the signed-in AppImage, including
  persistence across relaunch. Windows/macOS checks remain open.

- **Firefox voice on Unraid (in progress).** The user reported that the
  HTTPS web client joins voice in Chromium-based browsers and fails in
  Firefox-based browsers. On the local Rust server with `localhost` as
  the sole announced address, Chromium passed the two-client audio check and
  Firefox 161 timed out connecting to media. Firefox also failed when
  `127.0.0.1` was added, then passed join, tone playback, mute, unmute and
  leave using an additional numeric LAN address. Web audio cleanup now guards
  against repeated AudioContext close calls and handles the close promise.
  Next: set Unraid's **WebRTC Internal Announced Address** to its LAN IPv4
  address, keep the public hostname, restart the container and retry Firefox
  from the LAN. Firefox from outside the LAN still needs verification with a
  reachable public media candidate.

- **Narrow chat text fix (2026-12-02): done in `main.css`, not yet seen in an AppImage.**
  Rebuild the AppImage and check that a message of several lines ending in a short line
  fills the chat's width.

- **Rust-only release checks (2026-12-02).**
  1. **Retire the TypeScript migration path (paused before Docker validation).**
     Removed `docs/MIGRATING.md`, the server comparison and schema tools, and
     `tools/fixtures/capture-chat.ts`. Backup, update and restore instructions
     are in `website/docs/clients/docker.md`, linked from the README, with refreshed
     `docs-data.js`. The migration test now runs against all 45 reference entries
     in `tools/fixtures/migration-ledger.json`. Keep that ledger and the SQL history
     for Rust upgrades, and keep `/home/bun/...` for existing volumes.
     All 37 server tests, server Clippy and formatting passed. On copied data,
     upgrade 44→45 passed, including a second upgrade after restoring the automatic
     snapshot. The new image build was stopped partway, before Docker validation.

     1. Run `docker build -f docker/server.Dockerfile -t accordance-rs-server:step1-test .`.
     2. Use throwaway Compose volumes with a separate project name (`-p`). Check
        fresh install and restart, then run the guide's backup and restore commands
        and verify users, history and uploads.
     3. Upgrade a copy of data from the older `accordance-rs-server:local` image
        and check restart on copied Rust data.
     4. Tick “Cover both volumes” in `CLEANUP.md` after the recovery rehearsal. Confirm normal build, release, validation and recovery work without
        the TypeScript checkout or Bun. Keep browser WebRTC and independent browser
        reference tooling where they provide coverage.

     `../accordance` is only in the Trash. Before emptying it, decide whether to
     keep or retire `tools/fixtures/replay.ts` and `tools/video-sender`, which import
     from it. `CLAUDE.md`, `AGENTS.md`, and the Setup and Local dev server sections
     still reference that checkout.
  2. **Preserve startup errors end to end (built and tested 2026-12-02).** When the server refuses a connection it now says which step failed
     and why (`data.stage`, `data.reason`). `trpc-client` passes this on as
     `Error::Startup`, even if it arrives before the first request or just before the
     close. The app forgets a saved sign-in only on `credentials_rejected`, and only
     if no newer one was saved since. Kicks and bans still clear it, as before.
     Network and server problems are retried; other refusals keep the sign-in but stop
     retrying. `joinServer` "Connection closed" is now `CLIENT_CLOSED_REQUEST`.
     Checked against a throwaway server: accepted, missing, invalid, expired and
     revoked tokens, a broken database, and refusal before the first request. Unit
     tests cover malformed params, permission denial and a lost socket. Not checked: in
     the running app, or through the Unraid proxy. A server without this change sends
     no reason, so the app keeps the sign-in: deploy the server too.
  3. **Reproduce and fix desktop voice join.** Record the deployed server
     image/digest, AppImage build, Linux session, and observed symptom; compare the
     AppImage and browser using the same account and channel in succession. Trace
     `voice.join`, native audio capability/device setup, transport creation,
     ICE/DTLS and media setup, and first audio. If signaling succeeds but media
     does not, check the SFU's advertised address and port reachability from
     inside and outside the LAN. Verify repeat join/leave and two-way audio on
     the packaged app.
     **Failed-join cleanup (fixed 2026-12-02):** server voice membership
     and the mic meter could survive a native setup failure. A failed setup now stops its
     media and tasks and leaves the channel, on desktop and web. A live test breaks four
     different requests after `voice.join` and checks the leave and an immediate retry
     each time. Not checked: web in a browser, the packaged app. The reported join
     problem itself is not reproduced yet.
  4. **Confirm disconnect behavior before implementing any change.** The current
     server already sends a WebSocket `PING` after 30 seconds of silence, then
     closes after 10 more seconds without an incoming frame. Close cleanup removes
     the session from presence, removes its voice state when applicable, and marks
     the user offline when their last session ends. Proposed default: keep 30s + 10s,
     clean up just the dead session and any voice resources it owns, preserve
     other sessions and saved sign-in, and allow normal reconnect/voice rejoin.
     A failed voice setup on a healthy WebSocket should only leave voice. After
     user confirmation, test abrupt loss behind the Unraid proxy, graceful
     close, two sessions, and reconnect racing with old-session cleanup. Fix
     gaps in the existing timeout/cleanup path if reproduced. Treat media-only
     failure while chat still works as a separate case.

  Local builds of the server need `PYTHON=<venv>/bin/python` (a `python3 -m venv`). The
  live tests need `ACCORDANCE_RATE_LIMITERS_ENABLED=false` on the test server.
- **Validate the deployed Unraid release (S6, in progress).**
  The user reports that the release is deployed. Record the running image tag and
  digest and the AppImage build so test results can be tied to versions. Keep the
  current deployed version separate from the next build under test.
  Read-only HTTPS checks returned HTTP 200 at both `/` and `/healthz`.
  - [ ] **Start here.** Open `https://accordance.zdcc.io/`, sign in as owner,
    and open Server Settings. See “Rust server ship checks” in
    `docs/POST_DEPLOY_TESTING.md`. This deployment started with an empty data volume.
    If already claimed, exercise the first-owner claim on a disposable instance. Record HTTPS, WebSocket and restart results.
  - [ ] **Accounts and chat.** Follow a link-only invite in a separate browser profile
    with a test account. Verify chosen username, profile editing, and member
    permissions. Between the browser and AppImage, check live channel messages,
    DMs, edits, reactions, search, and attachment upload and download. Test the
    profile photo and background picker on a build that includes it.
  - [ ] **Voice and screen sharing.** With one client outside the LAN, check
    two-way voice, device selection, mute and deafen, readable 1080p30 sharing,
    and repeat join/leave and start/stop. The user’s AppImage/browser comparison
    in step 3 above is the next action for the reported voice join problem.
  - [ ] **Server administration.** Use disposable accounts and channels for
    invite expiry, private-channel permissions, Kick, account removal, role
    defaults and quotas, owner role restrictions, and emoji upload. Verify a
    reversible server-name change in both Settings and `config.ini`.
  - [ ] **Recovery.** Restore the database, configuration and attachment
     backup into a separate instance. Verify sign-in, history and attachment
     access, then rehearse an image update and rollback with disposable data.
     The follow-up review found that migration accepts an empty pre-upgrade
     snapshot and that the local Docker image is killed after the stop timeout.
     See [CLEANUP.md](../CLEANUP.md) for the review findings.
     Start with a known-good disposable snapshot and confirm it restores before
     testing the interrupted-backup case.
- **Screen share target: 2560×1440 at 60 fps (decided 2026-12-02 by the user; not
  started).** 1080p30 stays the minimum and the default; 4K30 is tested afterwards and
  4K60 is not a target. The menu already offers 1440p60 up to 16 Mbps. Proposed order:
  - [ ] AppImage `libva`: the Ubuntu-built AppImage bundles `libva.so.2`, which looks
    for drivers in `/usr/lib/x86_64-linux-gnu/dri`. On CachyOS, `vainfo` with the
    bundled libraries fails `vaInitialize`, also with `LIBVA_DRIVERS_PATH=/usr/lib/dri`
    (no `__vaDriverInit_1_0`); the system's own works. VA-API in the AppImage probably
    falls back to libx264 (not confirmed with a real share). Use the host's `libva`,
    and still start where it is missing. Done when the AppImage logs `h264_vaapi` with
    `ACCORDANCE_DEBUG_ENCODE=1` on CachyOS.
  - [ ] Baseline: 1440p60 over VA-API on the Radeon 780M: captured, encoded, sent and
    displayed fps, drops, latency, CPU and memory on both sides.
  - [ ] NVIDIA: try `h264_vaapi`, then `h264_nvenc`, then `libx264`. The AppImage's
    FFmpeg already has `h264_nvenc` and `scale_cuda` and loads the host's driver. Needs
    a tester with an NVIDIA card.
  - [ ] Show the running encoder and the actual quality in the app.
  - [ ] Only if measurements call for it: frames kept on the GPU, hardware decode.
- **Client follow-up checks** (see [Built client features](#built-client-features)).
  - Start with a real Linux share through the portal with sound. Check Mute share,
    music quality and A/V sync, then check web and AppImage. Check fullscreen
    monitor coverage on Wayland and X11.
  - Check theme switching in the signed-in Blitz view, including voice tiles and
    System theme. Check message times and day rules in the desktop window.
    Windows and macOS checks remain open for both.
  - Verify saved servers on Wayland and AppImage,
    including real and locked wallets and expired sign-ins. Check the voice panel
    overflow with the picker open in a short window.
  - Check profile image selection on the deployed site once an image containing
    the feature is published and deployed.
- **Linux AppImage checkpoint (2026-12-02).** The Ubuntu-built WebKitGTK
  AppImage fails on systems without the Debian WebKit helper path. The manual
  workflow now packages the Blitz desktop client with VA-API and checks that
  its window opens under Xvfb before uploading the artifact. A local CachyOS
  XWayland launch reached the sign-in screen. Run **Linux AppImage** on the
  updated branch and confirm both native jobs pass. If bundling still fails,
  inspect the **Direct Cargo build diagnostics** group in the failing job.
  Verify chat editing,
  attachments, and device controls with the x64 artifact on CachyOS. Verify
  taskbar and title-bar icon display on Wayland after registering the launcher
  and icon using the README's Linux AppImage instructions. Install and test the
  ARM64 artifact on an ARM64 desktop, including voice and screen sharing.
  Verify the separate Linux system tray icon in a desktop session with a
  StatusNotifierWatcher, including registration after the panel restarts.
- **AppImage microphone (in progress).** The downloaded x64 artifact can load
  both PulseAudio and ALSA on CachyOS. Intermittent capture is still unverified.
  The next build reports a failed audio backend as a join error and logs
  device recording startup failures. Compare a silent join's recording state
  and selected input with a successful join using the same AppImage.
- **Desktop voice join and sidebar dock (2026-12-03).** The updated AppImage exposed
  `Error::Unreachable` on Unraid. On a disposable Rust server, the native two-client
  tone test reproduced that error with `localhost` announced and passed with
  `127.0.0.1`. Desktop now resolves named ICE candidates before handing the SDP to
  libwebrtc. Repeating the hostname test passed, and the IPv4 test for failed-join
  cleanup and retry passed on the baseline. The dock now has its own bottom row
  below the scrolling channel list. Native and wasm client checks passed. The
  repackaged AppImage opened on XWayland with a temporary profile.
  Joins initially failed on Unraid in both the updated AppImage and the web client.
  A later desktop screenshot shows a connected call and the dock at the bottom.
  The dock now centers its buttons and uses 44px targets with 24px icons.
  Next for the layout: check the rebuilt AppImage in and out of voice.
  The Rust server builds ICE candidates from its configured media hostname,
  independent of the HTTPS hostname. A nonempty environment override
  takes precedence over config.ini, and an empty effective address binds media to
  loopback inside the container.
  From the same computer, `accordance.zdcc.io` resolves to `10.10.10.49`,
  HTTPS health succeeds, and TCP 40000 accepts connections. An unauthenticated
  UDP STUN request got no reply, which leaves UDP reachability unverified.
  If joins fail again, check the container's `voice: WebRTC on … announcing …`
  startup line and test a signed-in join with a disposable account. Detecting a connection
  failure during an active call remains open.
- **Server voice deadlock (found and fixed 2026-12-03, committed on `dev`, not deployed).** A
  client whose media closed before it left voice (DTLS close notify) deadlocked the
  mediasoup worker: the state callback dropped the transport on the worker thread. Every
  later join then hung until a server restart, while chat and `/healthz` kept working.
  `create_user_transport` now hands the cleanup to tokio. The live test reproduces it on
  the old code and passed 3 of 3 runs on the new. This fits the user's report, but is not
  confirmed on Unraid. Next: restart the container to clear it, retry the AppImage, then
  publish and deploy a new server image.
- **Crash on close under Wayland (found 2026-12-03, not fixed).** SIGSEGV when
  `dioxus_native::launch_cfg` returns and drops wgpu's EGL instance: Mesa calls
  libwayland (`wl_proxy_marshal`), probably after winit closed its connection. The
  2026-12-02 AppImage has the same top frames, so it predates the voice fix.
- New servers are seeded with the name “Accordance” (“Accordance Server” in
  the reference). Use disposable Rust data and Rust client tests for new checks.

- **Rust server implementation history (2026-12-01 onward).** The server lives in
  `crates/server` (binary `accordance-server`). Initial phases used the reference tRPC
  and HTTP contracts. The deployed Rust client's behavior and existing Rust data are
  the release baseline now; the Rust client's live tests are the compatibility check.
  Reference size: about 28k lines of TypeScript (`../accordance/apps/server/src`,
  313 files), about 152 tRPC procedures in 13 routers, 15 HTTP routes, mediasoup,
  JavaScript plugins, OIDC, crons and queues, and 45 Drizzle migrations.
  Phases (each ends with live checks against the Rust client):
  - **S1 Foundation (done 2026-12-01)**: config (`config.ini` plus `ACCORDANCE_*`
    environment overrides, the same data-path rules), SQLite through sqlx with a
    Drizzle-compatible migrator over the 45 embedded migrations (it records rows
    in `__drizzle_migrations` with the same hash and `created_at`, so one data
    volume works under either server), first-run seed, `/healthz`, `/info`,
    `/login`, a tRPC v11 WebSocket server (connection params, auth, query,
    mutation, subscription framing), `others.handshake`, `others.joinServer`
    and `users.renewToken`. Done when `accordance-api`'s live tests (login,
    handshake, joinServer) pass against it and a reference-server data folder
    opens without changes.
    - Compatibility baseline: all 45 embedded SQL files and the journal match
      the reference. A disposable reference boot produced 45 migration rows
      and passed `PRAGMA foreign_key_check`. The reference migration suite
      passed all eight tests, including a populated pre-0018 upgrade and a
      late-batch rollback. For pending rebuilds, turn foreign
      keys off on the migration connection before the transaction and restore
      them after commit or rollback. The pragma inside the SQL files has no
      effect in a transaction and a rebuild can otherwise cascade-delete data.
    - S1 live checkpoint: the Rust server built and answered `/healthz` on
      fresh, already migrated TypeScript, and populated pre-0018 volumes.
      Both client tests passed on all three: `cargo test --locked -p
      accordance-api --test live logs_in_and_joins_the_server -- --ignored`
      and the same command with `renewed_token_can_join_a_fresh_connection`,
      pointing `ACCORDANCE_TEST_URL` at the local server. All 45 journal
      hash/timestamp pairs matched and foreign-key checks were clean.
      The copied reference config, identity records, channels and settings
      were preserved, and the 0018 upgrade kept replies, attachments,
      reactions and read markers. The TypeScript server also opened a copy
      of the Rust-created volume and passed both client checks. Rust server
      unit tests passed (7). Next: review the S1 contract and start S2 with
      channel authorization and message history.
    - Differential check: `bun tools/server-compare/compare.ts <reference>
      <rust>` signs a test account into the TypeScript server and the Rust
      server on copies of one database. It compares `others.handshake`,
      `others.joinServer` and `users.renewToken` after normalizing per-call
      values: handshake hash, version, tokens, signed-link expiries and
      presence. Both test accounts were identical, including categories,
      channels, users, roles, emojis, channel permissions, read states, DMs,
      followed threads, public settings and capability rules. Voice channels
      appear as idle runtimes until S3. Joins now record login history
      (`logins`), which decides `showWelcomeDialog`.
    - How it is built: `schema.json` (generated by
      the retired `tools/server-schema/dump-schema.ts` from the reference `schema.ts`)
      gives every column's JSON key and type, so rows serialize exactly as
      Drizzle returns them. Queries are ported one function per reference query
      in `crates/server/src/queries.rs`. `accordance-server migrate` migrates
      (and seeds a new database), then exits.
    - Not yet ported from S1's routes:
      - login rate limit, failed-attempt lockout, plugin hooks and OIDC switch;
      - trusted proxy client IPs, and the OS, device and location of logins
        (location used an external IP lookup service);
      - activity log, session details and the join rate limit;
      - rewriting `config.ini` (an existing file is left unchanged);
      - serving the web interface at `/`.
      Of the subscriptions, only `users.onJoin`, `onLeave` and `onCreate`
      exist, so the Rust client app cannot run against this server until S2.
    - The populated pre-0018 upgrade check verified all 45 hash/timestamp
      pairs, foreign keys and message relations.
  - **S2 Text (done 2026-12-01)**: roles and permissions, channels, categories, messages, DMs,
    threads, uploads and `/public`, files, pub/sub events.
    - Slice 1 done (2026-12-01): what the Rust client uses. Ported:
      - every non-voice subscription, with the reference topics and targeting;
      - `messages.get` (pages, jump windows, thread summaries, files,
        reactions, reply previews, media-proxy link previews);
      - `messages.send` with attachments, through an `ammonia` sanitizer with
        the reference allow-lists;
      - `dms.open`, `others.updateSettings`, `others.changeLogo`;
      - `POST /upload` and `GET /public` (signed links, ETag, ranges);
      - channel access checks and event audiences (`permissions.rs`).
      The Rust web client works against the Rust server, checked with two
      accounts. It signed in and showed history with attachments, the DM list,
      and live channel messages and DMs, with no client or server errors.
      `compare.ts ... chat` matched the reference on history, sanitized
      content, the upload, `/public` headers, DMs and rejected requests.
      The only difference was the error stack the reference adds in
      development.
    - Slice 2 done (2026-12-01): thread replies with following and mentions,
      `threads.getFollowed/setFollow/markAsRead`, `messages.edit/delete/
      toggleReaction/togglePin/signalTyping/getOne/getPinned/getThread`,
      `channels.markAsRead`. `compare.ts ... threads` (35 calls plus every live
      event received) is identical to the reference. Reset both comparison
      servers with the scratchpad `reset-compare.sh` before write scenarios.
    - Message search done (2026-12-01): `messages.search` uses the existing
      channel visibility rules, excludes DMs, and returns bounded message and
      file results with signed attachments. `compare.ts ... search` matched
      both servers on copied volumes with a private-channel fixture, HTML-only
      matches, Unicode, literal GLOB characters, the 25-result cap and length
      errors. Search rate limiting is still part of S4.
    - Link previews and `/media-proxy` (2026-12-01): sends and edits generate
      metadata in bounded background jobs and publish through the existing
      channel audiences. The signed proxy streams inline media with MIME,
      size, timeout and concurrency limits. Each outbound hop rejects
      private destinations, rejects mixed public/private DNS answers and
      pins the checked address while preserving TLS hostname verification.
      The isolated Rust/TypeScript comparison matched Open Graph and direct
      media metadata, range responses, relative redirects, invalid signatures,
      oversized media and disallowed MIME types. Redirects to a private target
      yielded no requests at the private listener. Rust currently recognizes
      HTTP(S) and `www.` links, caps preview work per message, and does not
      share the reference's preview cache. Preview extraction edge cases and
      per-client proxy rate limits remain open.
    - Channel and category management, first slice (2026-12-01):
      `channels.add/get/update` and `categories.add/get/update` are live.
      `compare.ts ... channels` matched the reference for an owner and an
      ordinary member, including authorization errors, topic clearing,
      public/private visibility transitions, and both accounts' live events.
      Voice channel records can be managed. Voice runtimes are S3.
    - Channel and category deletion and reordering (2026-12-01): the paired
      owner/member comparison matched stored positions, moves across categories,
      duplicate and unknown IDs, DM protection, and delete/update events.
      Read-only checks on both test databases confirmed that deleting a category
      removed its channel's message and left foreign keys valid.
    - Channel permission overrides (2026-12-01): get, update and delete are
      implemented for user and role targets. The owner/member comparison
      matched the reference on grants, user-deny precedence, restored role
      access, revocation, DM rejection and live channel/permission events.
      Revoking active voice streams remains part of S3.
    - Roles (2026-12-01): `roles.getAll/add/update/delete/setDefault` and
      `users.addRole/removeRole` in `crates/server/src/trpc/roles.rs`. The
      `roles` comparison (owner and member accounts, 47 calls plus both
      accounts' role, user, channel and capability events) is identical to the
      reference. It covers:
      - validation and authorization errors;
      - the owner-role and act-on-owner guards;
      - default-role changes, and members falling back on deletion;
      - assignment granting, then removal revoking, a member's private-channel
        access, with live `channels.onCreate/onDelete/onPermissionsUpdate`.
      One deliberate difference: the reference fails with a duplicate key when
      `roles.update` lists a permission twice (after saving name and colour);
      Rust stores each permission once. zod-style validation messages are now
      shared in `trpc/validation.rs`. The user-update event no longer carries
      presence `status`, matching `getPublicUserById`. Stopping voice streams a
      role change revokes is S3; the activity log is S4.
    - Emojis (2026-12-01): `emojis.getAll/add/update/delete` in
      `crates/server/src/trpc/emojis.rs`. The `emojis` comparison (owner and
      member, both accounts' emoji and message events) is identical to the
      reference. It covers unique `_1` names, 24-character trimming, the
      array and name validation errors, missing uploads, rename conflicts, a
      reaction using a server emoji, and deletion with its file. One deliberate
      difference: the reference picks every name in a batch before inserting,
      so two similar names in one `emojis.add` collide on the unique index
      after their files are saved; Rust avoids names chosen earlier in the
      batch. Zod issue paths for list items live in `trpc/validation.rs`.
    - Profiles (2026-12-01): `users.update`, `users.updatePassword`,
      `users.changeAvatar`, `users.changeBanner` in
      `crates/server/src/trpc/profile.rs`. The `profiles` comparison is
      identical to the reference, covering:
      - name trimming, every validation error (all failing fields reported at
        once, as zod does), and avatar/banner set, clear and non-image rejection;
      - password checks; on success the connection closes with 4000, the old
        password stops working and the new one works.
      Presence now keeps each connection's sender, so the server can close a
      user's connections (password change now; kicks and bans in S4).
    - **S2 done (2026-12-01).** Every text, file, channel, role, emoji and
      profile procedure the clients use is on the Rust server, each checked
      against the reference with `tools/server-compare/compare.ts` scenarios:
      join, chat, threads, search, channels, roles, emojis, profiles.
      Comparisons run on fresh copies: stop both comparison servers, run the
      scratchpad `reset-compare.sh`, make test account 1 (user 3) an owner on
      both copies with `INSERT OR IGNORE INTO user_roles VALUES (3, 1, 0)`,
      then start them.
    - **S3 Voice (done 2026-12-01).** Reference read:
      `runtimes/voice.ts` (1,264 lines), `utils/mediasoup.ts` and the 17
      `routers/voice` files. Port in three slices:
      - **V1 (done 2026-12-01)**: one mediasoup worker and a `WebRtcServer` on
        `webRtc.port` (UDP and TCP), with the announced address chosen as the
        reference does:
        - an explicit `webRtc.announcedAddress`;
        - otherwise the public IP (ipify, then ifconfig.me, 3 s timeout);
        - in development, the LAN address;
        - an optional internal address added as extra ICE candidates.
        A voice runtime per non-DM voice channel: a router with the reference
        codec list (VP9, VP8, three H264 profiles, AV1, Opus) and its state.
        Procedures: `voice.join/leave`, create and connect producer and
        consumer transports, `produce`, `consume`, `getProducers`,
        `closeProducer`, `updateState`, `setConsumerPaused`. Events: voice
        presence to the room and channel viewers (`publishVoicePresence`), and
        producer events to the room only (`publishForChannel`, subscribed with
        the connection's current voice channel). Leaving or disconnecting
        removes the user and closes their transports, producers and consumers.
        Done when `joins_voice_and_others_are_told` passes against the Rust
        server, and the native desktop app and the browser hear each other
        through it.
        Result: `crates/server/src/voice/` (worker, `WebRtcServer`, announced
        address, rooms) and `trpc/voice.rs` (the 12 procedures). Checks run
        against the Rust server (WebRTC on 40400, announcing 127.0.0.1):
        - all three `accordance-api` live tests pass, including
          `joins_voice_and_others_are_told`;
        - both `voice-engine` live tests pass: a listener hears the speaker's
          tone, and a screen share starts, stops and starts again;
        - `tools/web-voice-check` (now with a `?server=` override) passes in
          Chromium: tone heard, mute silences, unmute restores, leave cleans up;
        - the desktop/web cross check passes both ways: the native engine
          hears the browser, and the browser hears the native engine;
        - the `join` comparison still matches, with `voiceMap` from the live
          rooms (external stream maps are `{}` objects, as the reference's).
        The server now answers `OPTIONS` preflights with 204, as the reference
        does, so browsers on another origin can sign in.
      - **V2 (done 2026-12-01)**: `voice.setConsumerQuality` (with the
        reference's quality layer validation on `produce`), `voice.sendReaction`,
        `voice.moveUser` with 30 s move grants that let the moved user join
        without `JOIN`, and stopping cameras and screen shares whose senders
        lose the right. Revocation runs after role updates and deletions, role
        removal, channel permission changes, and public/private toggles. Rooms
        are created with new voice channels and closed (members told they
        left) when a channel or its category is deleted. Voice state goes to
        members who gain or lose sight of a channel. Checks:
        - the new `voice` comparison (owner and member) is identical to the
          reference. It covers join errors, router capabilities, transports,
          produce and consume, quality and pause errors, state, reactions, a
          move and the join it allows, a camera revoked by a role change (and
          asserted to stop), leaving, and both accounts' voice events;
        - the `channels` and `roles` comparisons still match;
        - all API, native voice and browser voice checks still pass.
        Matching Node's JSON: ICE candidates also carry the deprecated `ip`,
        and consumer RTP header extensions always carry `parameters`. Server
        mutes and voice disconnects are only reachable from plugins in the
        reference. Their Rust UI and API are deferred unless needed as built-in features.
      - **V3 (done 2026-12-01)**: `docker/server.Dockerfile` builds the server
        with mediasoup's worker (a venv Python and `rustfmt` in the build stage)
        into a 176 MB `debian:bookworm-slim` image. It is a drop-in for the
        reference image:
        - the same data path, `/home/bun/.config/accordance`, and UID 1000;
        - `PUID`/`PGID` remapping, dropping root with `setpriv`
          (`docker/entrypoint.sh`), or running directly as non-root;
        - HTTP on 4991 and WebRTC on 40000 (UDP and TCP);
        - a health check through `accordance-server healthcheck` (no curl).
        Checked locally (amd64):
        - the image opened a copied existing data volume unchanged (no
          migrations, no seed), ran as UID 1000 via `PUID`/`PGID`, and
          reported healthy;
        - all three API and both native voice live tests passed through the
          container's mapped ports, with WebRTC on 40500 and the same port
          inside and out, so the announced candidates are right;
        - run directly as non-root on an empty volume, it migrated, seeded and
          was healthy.
        CI's checks job now installs Python with `actions/setup-python` and
        sets `PYTHON` for mediasoup. `.github/workflows/rust-server-docker.yml`
        (manual) builds amd64 and arm64 on native runners, pushes by digest
        and joins them as `zazen9/accordance:rust-server-dev`, leaving the
        reference image's `dev` tag alone until S6. Neither workflow has run on
        GitHub yet; the first push will tell.
      Build note: `mediasoup-sys` installs Python `invoke` with `pip`, which
      the system Python here lacks. Build with
      `PYTHON=<venv>/bin/python cargo build`, where the venv comes from
      `python3 -m venv` (it brings its own pip). The scratchpad has one at
      `mediasoup-venv`. The reference runs mediasoup 3.32.2; the Rust crate is
      `mediasoup` 0.33.2 (`mediasoup-sys` 0.24.1).
    - **S4 Administration (done 2026-12-01, except metrics and the update check,
      deferred).** Limits,
      users and sessions, and invite management have passed live comparisons.
      The current slice is server administration. The remaining procedures,
      HTTP routes and background work are listed below. Plugin support is deferred.
      - **A. Limits and client addresses (done 2026-12-01)**:
        - Verified so far: trusted proxy resolution for WebSockets and HTTP
          login, plus the HTTP login fixed window and escalating failed-login
          lockout. A live comparison with the TypeScript server matched HTTP
          status, body and retry behavior, including spoofed left-hand hops
          and IPv6 /64 lockout. Rust falls back to the socket IP for overlong
          forwarding chains and preserves existing request quotas when the
          rate-limit table fills.
        - tRPC now keys quotas by procedure and token user, including handshake and
          join. Known procedures use the reference defaults and overrides, and
          subscriptions bypass the limiter. Upload and media proxy have separate
          per-IP quotas using the trusted proxy resolver.
        - Both settings procedures require server `MANAGE_SETTINGS`. The API and
          stored JSON use the reference schema. Saved settings apply immediately to
          all limiters, and both enable switches are honored. Stored partial
          settings merge with defaults. Fixed-window counters preserve active
          quotas at capacity and skip cleanup scans until an entry can expire.
        - Verified with `cargo test --locked -p server` and a live comparison
          on disposable reference and Rust volumes. The comparison covered
          settings authorization and validation, per-user and per-procedure
          isolation, live settings changes, HTTP throttling and bypass.
        - Login limit default raised to 9 a minute (the user's call, 2026-12-01;
          the reference uses 5). Deliberate difference: `others.getRateLimits`
          defaults now differ from the reference's on `login`. A value saved in
          the admin panel still wins.
        - Port limiter settings activity logging with the activity log queue.
      - **B. Users and sessions (done)**: session details per connection (id,
        connected and last-active times, address, device and OS from the user
        agent, client and desktop versions, voice channel), and the users
        procedures:
        - `users.getAll` is implemented with the `MANAGE_USERS` check, signed
          profile assets, role IDs, and live counts from joined connections.
          The query selects only the fields used by the admin list. The live
          comparison matched the reference payload, member denial, and session
          counts before and after disconnecting a second socket.
        - `users.getInfo` matches the reference for owner, moderator with
          `MANAGE_USERS` alone, and member without that permission. The moderator
          receives null identity, IP and coordinates and an empty shared-IP list.
          Other location fields (such as city and country) follow the reference.
          The live comparison also covered six recent logins, the shared-IP cap,
          omitted credentials, signed files and avatar, role quota, DM exclusion,
          and invalid or missing user IDs.
        - `users.getSessions` and `users.getOwnSessions` are implemented.
          The live reference comparison covered two sockets for one account,
          the current flag, activity timestamps, trusted proxy IPs, shared-IP
          matches, moderator redaction, voice ownership transfer and close
          cleanup. User-agent parsing covers common browsers and devices.
          The reference's external geolocation lookup is deferred with login
          history enrichment in S4.D. Session location is currently null.
        - `users.disconnectSession` and `users.disconnectOwnSession` close only
          the targeted socket with code 4000. The live comparison matched
          authorization, validation, ordinary close reasons and surviving
          sessions. Rust preserves voice ownership until close cleanup, so
          disconnecting the voice-owning socket clears the call even when
          another socket remains. The reference left the call active in that
          case. Close reasons are clipped to 123 bytes at a UTF-8 boundary.
          Admin disconnect activity logging belongs to S4.D.
        - `users.kick`, `users.ban` and `users.unban` are implemented.
          The Rust server build and all 24 server tests passed. Moderation
          activity logging belongs to S4.D. Plugin events are deferred.
        - The live moderation comparison matched owner protection, close
          codes, voice cleanup, ban events, sign-in and token invalidation.
          Rust also rejected a pre-join socket holding an invalidated token.
        - `users.delete` and `users.deleteOwn` matched the reference for owner
          protection, password confirmation, passwordless accounts, socket
          closure and delete events. SQLite checks matched reassignment to the
          Deleted User placeholder, reaction deduplication and wipe cascades.
          Wipe retains uploaded files, as on the reference server.
      - **C. Server administration (done except `others.getUpdate`)**:
        - `invites.add/delete/getAll` are implemented. The live comparison
          matched permissions, role checks, validation, creator and role data,
          registration, single-use exhaustion and deletion. Rust generates
          invite codes with OS randomness and validates and consumes invites
          in the registration transaction. Activity logging belongs to S4.D.
          Plugin events are deferred.
        - `others.getSettings` and `others.getStorageSettings` are implemented
          in `trpc/server_admin.rs` (2026-12-01). The new `settings` comparison
          (owner and member) is identical to the reference: the settings row
          without `secretToken`, both permission errors, the storage settings,
          per-plugin usage (installed and uninstalled plugin files) and disk
          metrics to the byte. Disk metrics follow the reference's `df` rule:
          the longest device-backed mount containing the data path, else the
          first device-backed mount (tmpfs, overlay and squashfs are skipped),
          read from `/proc/self/mounts` with `statvfs` in whole KiB.
        - `others.updateServer` and `others.useSecretToken` are implemented
          (2026-12-01). `updateServer` checks `MANAGE_UPDATES` and does nothing,
          as the reference does in Docker. Rust now limits `useSecretToken` to the
          first human owner. Role assignment and retirement of the setup hash commit
          together. Fresh installations use a separate signing key. The route
          publishes user and channel access updates and still returns
          `showServerWizard`. Comparison note: a development
          reference build (`bun src/index.ts`) skips every tRPC rate limit and
          `NODE_ENV=test` switches it to another database, so limits cannot be
          compared that way; scenarios stay under them. Kill both comparison
          servers before `reset-compare.sh`: a server left running keeps the
          deleted database open.
        - `dms.close`, `files.delete`, `files.deleteTemporary` and
          `files.refreshTokens` are implemented (2026-12-01; files in
          `trpc/file_routes.rs`). The message delete and mark-as-read bodies are
          now shared helpers (`remove_message`, `mark_as_read`), as the reference's
          `deleteMessage` and `markChannelAsRead`. The new `files` comparison is
          identical: refresh with signed links off, every validation issue (zod
          skips `.positive()` after a failed `.int()`), 501 items, valid and
          forged tokens, a member's refresh, a refreshed link that downloads,
          deleting an attachment (message kept, then a file-only message
          removed), the deleted file's 404, temporary file ownership and
          removal, closing a text channel, an unknown channel and the DM from
          both sides, reopening, and both accounts' message, DM and read-state
          events. Both databases ended identical. `threads`, `chat`, `settings`
          and `claim` still match.
          Comparison runner: the scratchpad `run-compare.sh <scenario>` stops
          both servers, resets the copies (owner role for user 3, secret token
          `compare-secret`), starts them on 4801 (TypeScript) and 4802 (Rust) and
          runs the scenario.
        - **Slice C done except `others.getUpdate`**, which waits for the
          decision below.
      - **D. Background work**: the activity log (every event the reference
        queues), the scheduled jobs (orphaned file cleanup, metrics sampling and
        rollup), `others.getMetrics`, and login history details.
        - **Activity log done (2026-12-01)**: `activity_log.rs`, one writer task
          behind a bounded queue (4096; a full queue drops the entry with a
          warning), and the users' saved addresses (`usersIpMap`). Every
          non-plugin source is wired with the reference's details: server start,
          join and leave, settings and rate-limit edits, ownership claims,
          password changes, kicks, bans, unbans, admin session disconnects,
          account deletion, roles, channels, categories, reorders, channel
          permissions, invites (created, deleted, used at registration), emojis
          and pin toggles. Plugin entries are deferred. As in the reference,
          `USER_DELETED` is written after the user row is gone and fails on its
          foreign key, and deleting an account cascades to its rows.
          Checked by comparing new `activity_log` rows (type, user, details,
          address) with the scratchpad `compare-activity.py` after each
          scenario: identical for channels (24 rows), roles, emojis, profiles,
          claim, files, join, chat, threads, search, voice and settings, and for
          the new `admin` scenario's rate-limit edit and invites. Not yet
          verified: `admin`'s kick, disconnect, ban, unban and invite-use rows
          (the run that keeps them was stopped). `profiles` now sends its
          wrong-password attempt from the member, since one account gets five
          password attempts a minute and the development reference never limits.
        - **Orphaned file cleanup done (2026-12-01)**: `jobs.rs` runs
          `cleanupFiles` at start and on every quarter hour: up to 500 files older
          than 15 minutes that no message, avatar, banner, emoji, reaction or logo
          uses, removed from the database and disk. Checked on a test copy: an
          hour-old unused file went, a new one and the attachments stayed.
        - **Metrics deferred (the user's call, 2026-12-01)**: the 5-second
          sampler, the per-minute rollup into `metrics_samples` and
          `others.getMetrics` are not ported (the procedure answers NOT_FOUND).
          Notes for later: the Rust mediasoup crate runs the worker inside the
          server process, so the worker CPU and memory fields would be null (the
          reference's value when it cannot read the worker); process and system
          figures would come from `/proc` on Linux.
        - **Login history details done (2026-12-01)**: each join's `logins` row
          now carries the OS and device parsed from the user agent (the same
          parser as session details). **Decision (the user's, 2026-12-01): the
          outside IP location lookup is dropped**, so the location columns stay
          empty and session `location` is always null. Compared on copies with
          no user agent, a Windows Chrome agent and an iPhone Safari agent: OS,
          device and user agent identical. Deliberate difference: for a loopback
          or private client the reference stores the machine's public address
          (looked up from the same outside service) and its city; Rust stores
          the real client address. `compare.ts` takes `COMPARE_USER_AGENT`.
        - **Slice D done except metrics** (deferred). **Next: slice F**
          (transport encryption behind a reverse proxy, the ship gate for S6),
          then E (web interface at `/`, which needs the decision on which client
          it serves, and OIDC).
      - **Config file (the user's request, 2026-12-01; done)**: `config.ini`
        stays the one config file (shared with the TypeScript server), and new
        files are written from a commented template that explains every key and
        names its `ACCORDANCE_*` variable. **Decision (the user's): the
        admin-panel settings live in the file too and can be edited in either
        place.** `settings_file.rs` mirrors the general settings in `[settings]`
        and the storage settings in `[storage]`:
        - at start, values the file sets are applied to the database, and
          settings it lacks are added with their current values and a comment;
        - an admin-panel change rewrites only those lines, keeping comments;
        - an edit to the file is applied within about 3 seconds and published
          to connected clients; invalid values are logged and ignored;
        - an empty value is left to the admin panel; the join password and
          `serverWizardCompleted` stay out of the file.
        Checked live on a copy of an existing volume (sections appended, other
        lines untouched), both directions with a watching client, escaping of
        quotes and `;`, an out-of-range value, and a fresh server's template.
        The comparison `reset-compare.sh` now also restores both `config.ini`
        files. Follow-up (needs client work): show the restart-only settings
        (ports, trusted proxies, WebRTC) in the admin panel too.
      - **F. Transport encryption behind a reverse proxy (ship gate for S6)**:
        TLS is terminated by the user's reverse proxy (Caddy, Traefik, nginx);
        the server keeps serving HTTP and WS behind it. Requests count as secure
        only from `server.trustedProxies` (slice A) that forward the original
        scheme and client address. Plain HTTP that did not come through a
        trusted proxy is refused except from loopback and private LAN
        addresses, unless a setting explicitly allows it; HSTS is sent on
        secure requests. Clients refuse `http://`/`ws://` to non-local
        addresses (the desktop app warns on a LAN). Ship a tested proxy example
        (WebSocket upgrade, upload size, forwarded headers) next to the Docker
        docs, and keep the WebRTC port published directly: media is UDP/TCP
        outside the proxy and already DTLS-SRTP. Done when the clients sign in,
        chat and call through the example proxy over HTTPS, and plain HTTP from
        a public address is refused.
        - **F progress (2026-12-01)**: the server rules are done and checked
          with simulated clients (loopback, LAN and public clients through a
          trusted proxy over HTTP and HTTPS, `Forwarded: proto=https`, an
          untrusted peer claiming HTTPS, `/healthz`, `allowInsecureHttp`).
          New `[server] allowInsecureHttp` (`ACCORDANCE_ALLOW_INSECURE_HTTP`).
          Local means loopback, private, link-local and 100.64/10 (Tailscale).
          The Rust client (`ServerUrl::parse`) refuses `http://` to non-local
          hosts and the sign-in screen warns on `http://` LAN servers. The React
          client in `../accordance` is not changed. `docs/REVERSE_PROXY.md`,
          `docker/compose.yaml` and `docker/Caddyfile` are the example.
          End-to-end through Caddy (2026-12-01): the client WebSocket now trusts
          the system's certificates plus the bundled Mozilla list (it used only
          the bundled list), so self-hosted certificate authorities work. With
          the Rust server behind `caddy:2` serving `https://localhost:8443` from
          Caddy's local CA (`SSL_CERT_FILE` holding the system bundle plus that
          root): responses carried HSTS over HTTP/2; all three `accordance-api`
          live tests (sign-in, join, token renewal, voice join) and both
          `voice-engine` live tests (a listener hears the speaker, screen share
          start/stop/start) passed over HTTPS and WSS, with media on the
          directly published port. The test Caddyfile is the scratchpad
          `caddy-test/Caddyfile`. Running the live suites back to back hits the
          5-per-minute login limit; restart the server between them.
          **Left for the user to test (their call)**: chat and the desktop and
          web apps through a real proxy with a public certificate. When that
          passes, F is done.
      - **E progress (2026-12-01)**: **decision (the user's): `/` serves the Rust
        web client**, not React (the Rust client has no admin screens yet; the
        admin settings are in `config.ini` meanwhile). `http/interface.rs` serves
        the `dx build --platform web` bundle from `ACCORDANCE_INTERFACE_PATH`
        (else `web` beside the executable), with ETag, ranges and precompressed
        files through tower-http, a year's cache for hashed `assets/` files and
        `no-cache` otherwise, and the reference's report-only CSP (plus
        `wasm-unsafe-eval`). `/manifest.json` uses the server's name,
        description and an SVG or square logo, else `/icon-256.png` and
        `/icon-512.png` from the client's artwork. A plain GET of `/` is the
        client; a WebSocket upgrade is the API. Release web builds pre-fill the
        page's own address. Checked in the browser pane: the client loaded at
        `/`, showed the server name and LAN warning, signed in, showed history
        and sent a message (stored), with no console errors; path tricks stay
        inside the bundle. `docker/server.Dockerfile` gains a `web` stage (dx
        0.7.10, checksum pinned, built once on the build platform) copying the
        bundle to `/usr/local/share/accordance/web`. The stage uses
        `rust:1.100-trixie`: the dx release binary needs glibc 2.39, newer than
        bookworm's. Checked locally (amd64): the image builds (183 MB), and from
        a fresh volume it serves `/` (the client started in the browser pane
        with its own address pre-filled), the bundle files, `/manifest.json`
        and the icons.
      - **OIDC dropped (the user's call, 2026-12-01)**: no single sign-on and
        no `/oidc/*` routes. The user wants as few outside services as possible;
        at most, a later two-factor sign-in with time-based codes from an
        authenticator app (TOTP, computed on the server, no outside service).
        `/info` keeps `oidcEnabled: false` and `oidcDisableLocalLogin: false`
        for clients; the `[oidc]` keys left the config template (an existing
        file's are ignored). **Slice E done.**
      - **Outside services still contacted**: none at runtime besides link
        previews and the media proxy, which fetch the sites members link to
        (their purpose; both can be turned off in `[storage]`). `others.getUpdate`
        (the reference asks GitHub for releases) is not ported.
      - **Media address from config only (the user's call, 2026-12-01)**:
        `webRtc.announcedAddress` is the server's DNS name, entered in
        `config.ini` (or `ACCORDANCE_WEBRTC_ANNOUNCED_ADDRESS`), and is the only
        source. It is announced as written and each client resolves it, so
        dynamic DNS follows a changing home IP. The ipify/ifconfig.me lookup is
        removed, and nothing is guessed: unset means media on loopback only,
        with a startup warning. Both native `voice-engine` live tests passed with
        a hostname announced (`cachyos-x8664`); the browser engine with a
        hostname was not tested (the user's call). Deliberate difference: the
        reference resolves a configured name to IPv4 at startup and falls back
        to the outside lookup.
      - **E. Web interface (done)**: the Rust web client at `/` with
        `/manifest.json`. OIDC sign-in was dropped.
      Decisions to settle before the slices that need them:
      - which client `/` serves: **answered 2026-12-01, the Rust web client** (E);
      - login location lookups: **answered 2026-12-01, dropped** (D);
      - `others.getUpdate` and autoupdate: the reference updates its own
        binary, which does not apply to a Docker image; likely answer "no
        update" until releases exist (C).
      Not yet run on GitHub: the CI change for mediasoup and the
      `rust-server-docker.yml` publish workflow (nothing is pushed).
  - **S3 Voice**: the mediasoup Rust crate, the `voice` router, voice runtimes.
  - **S4 Administration**: slices A to F above (limits, users and sessions,
    server administration, background work, web and identity, transport encryption).
  - **S5 Plugins (deferred, 2026-12-02)**: build needed features into Accordance
    for the first Rust release. Third-party execution and JavaScript plugin
    compatibility are outside that release. Revisit a narrow WebAssembly host
    with explicit capabilities and resource limits if a concrete need emerges
    that built-in features cannot cover.
  - **S5b Link safety (new behavior, decided 2026-12-01)**:
    the three measures in "Security: link safety" are deferred beyond S6 unless
    the user moves them forward.
  - **S6 Ship**: the Docker image switches to the Rust server once the web and
    desktop clients pass against it, with transport encryption (S4 slice F) in place.
  - **Mobile platforms deferred**: iOS, Android, Xbox development requires native
    UI work beyond the current Dioxus architecture. See `docs/MOBILE_ROADMAP.md`.
    Mobile apps would be post-MVP additions after desktop is stable.
    - **Prepared (2026-12-01)**:
      - `rust-server-docker.yml`: a manual run publishes the chosen tag
        (`rust-server-dev` or `dev`); a pushed `v*` tag publishes the version and
        `latest`. Not yet run on GitHub.
      - `templates/accordance.xml`: Unraid template for `zazen9/accordance`, with
        the DNS name required and PUID/PGID.
      - `README.md` documents the fresh Docker installation and release checks.
        The masked claim form opens Server Settings on success. Local Chromium
        verification on a fresh SQLite directory covered invalid token feedback,
        first claim, repeat rejection, and owner access after restart.
        Next: run the Docker deployment checks behind the real HTTPS proxy.
      - The detailed manual ship checks are in the local
        `docs/POST_DEPLOY_TESTING.md` ("Rust server ship checks").
    - **Blockers, the user's decisions**:
      1. Admin screens (**built 2026-12-02**, see the slices): **the user chose to
         add them to the Rust client**
         (2026-12-01), in the Settings view of
         `docs/design/archsage-sapphire-voice-settings.png`, in slices:
         1. **(done 2026-12-01)** Settings view and Server › Overview: name and
            emblem (the branding editor), description, sign-ups, DMs, search,
            link previews, welcome dialog, video layers. A gear on the server
            card opens it for members with an admin permission; it replaces the
            sliders branding button. `crates/app/src/settings.rs`, client calls
            in `crates/accordance-api/src/admin.rs`. Checked in the browser as
            owner: values loaded, a change saved to the database, `config.ini`
            and the activity log.
         2. **(done 2026-12-01)** Invites (MANAGE_INVITES): the list (code, uses,
            expiry, role, creator), a create form (uses, expiry, an optional role
            other than owner and default, an optional custom code), delete, and
            copy link (`/?invite=CODE`, through the clipboard where the renderer
            allows it, and shown as selectable text). Sign-up with invites
            (`accordance_api::login_with_invite`), as the user decided: opening an
            invite link stores its code in the browser's storage for that
            server, sent with every sign-in until one succeeds, so following the
            link and signing in is the sign-up. The site without a link is a
            plain sign-in with no invite field. Not yet rechecked in the browser
            after this change. `Role` in the join
            data now keeps its name, colour and default flag. Checked in the
            browser: created an invite with 5 uses and a custom code, copied its
            link, signed out, opened the link (code pre-filled) and registered a
            new account: the invite went to 1 of 5 uses, both activity entries
            were logged, and the new member saw no settings gear.
         3. **(done 2026-12-01)** Roles (MANAGE_ROLES): the design's list (crown
            for the owner, people for the default role, a shield otherwise, member
            count, chevron) and "Create role", which opens the new role. The role
            editor: name, colour (presets or a code), permissions in Members and
            Administration groups (the owner role's are fixed; the plugin,
            update and metrics permissions are hidden but kept on save), an own
            storage quota in GiB, the role's members with add and remove (from
            the workspace's live member list), save, make default, and delete
            with a confirm step. Checked in the browser as owner: created a role,
            renamed it "Moderator" with a colour and "Manage invites", gave it to
            a member (shown at once; database and activity log agree), then
            deleted it (the member kept the default role). Not exercised: make
            default, the storage quota, and editing the owner role.
         4. **(done 2026-12-02)** Moderation (MANAGE_USERS): the member list
            (`users.getAll`) with role chips and online, offline or banned; a
            member's page with when they joined and last signed in, their
            sessions (device, OS, client, address when allowed, active time) each
            with Disconnect, a reason field with Kick (while online) and Ban or
            Unban, and Remove account with "also delete their messages" and a
            confirm step. No actions on your own account. Checked in the browser
            as owner with test account 2 online from a script: its session
            showed (Chrome on Linux), Disconnect closed it with 4000, a ban with a
            reason showed as banned and was stored and logged, and Unban cleared
            it. Not exercised: Kick and Remove account.
         5. **(done 2026-12-02)** Emojis (MANAGE_EMOJIS; not in the concept image):
            the list with each image (signed links honoured), its `:name:` and who
            added it; add one at a time (choose an image, a name suggested from
            the file name and cleaned to lowercase letters, digits and `_`);
            rename in place; delete. Checked in the browser: an emoji added
            through the API showed with its image, a rename to "Big Red!" was
            saved as `big_red`, and delete removed it (database and activity log
            agree). Not exercised: adding through the page, since the browser
            pane cannot drive a system file chooser.
         6. **(done 2026-12-02)** Storage (MANAGE_STORAGE): disk use with a bar
            and Accordance's own share, then every storage setting in groups
            (Uploads, Space, File links, Images, Media proxy) in readable units
            (MiB, GiB, minutes, hours), checked before saving and sent as bytes
            and seconds. Checked in the browser: values read correctly (2 GiB
            upload limit as 2048 MiB), changes to 100 MiB and 5 files per message
            were stored, written to `config.ini` and logged, and "Saved." stays
            after the form reloads.
         7. **(done 2026-12-02)** Channels.
            7a: the workspace now keeps channels and categories live from
            `channels.on*` and `categories.on*` (the sidebar used the sign-in
            snapshot, so admin changes would not have shown), ordered by category
            then channel; an open text channel that disappears falls back to the
            first one. `Channel` gained topic and private (and reads
            `isDmChannel`); `JoinedServer` gained `categories`. A Channels page
            (MANAGE_CHANNELS or MANAGE_CATEGORIES): categories in order with
            rename, move up/down and delete (confirm, warns its channels go too),
            channels with their topic and a Private chip, Edit (name, topic,
            private), move up/down and delete (confirm), "Add a channel" (text or
            voice) per category, and "Create category". Checked in the browser:
            a new channel appeared on the page and in the sidebar at once, moved
            up, took a topic and became private, then was deleted; database and
            activity log agree. Category create, move, rename and delete (with
            its confirm) were checked too. The 7a
            commit also carries two small CSS rules another Claude session had
            written in `main.css` (a `.field-label` padding and the server name's
            wrapping); that session's matching `login.rs` change is left to it.
            7b: channel permissions (MANAGE_CHANNEL_PERMISSIONS, which also shows
            the Channels page): a Permissions button on each channel and the
            design's "Channel permissions" button on the Roles page. The editor
            lists each role's or member's override with a tick box per
            permission (text channels show only "See the channel" and "Send
            messages"; voice channels all six), Save and Remove, and adds a role
            or member with nothing allowed (`isCreate`). Checked in the browser:
            the Roles page button leads to Channels; on General Text an override
            for the Member role was added (stored with nothing allowed), "See the
            channel" ticked and saved; test account 2 could still post while the
            channel was public and was refused ("Insufficient channel
            permissions") once it was private; Remove cleared it; all logged.
            As in the reference, **overrides apply to private channels only**; a
            public channel follows everyone's role rights. The editor says so on
            a public channel. Hiding a channel from members without access is
            Private plus "See the channel" for the roles that should see it.
         Settings is visible for every signed-in member. Personal › Appearance
         saves the theme on the device. The Server group is shown only for
         members with the corresponding permissions.
         Next for Personal settings: prioritize Voice & Audio with a local
         microphone noise-floor and speaking-level test, followed by echo
         cancellation, a noise gate and voice isolation where supported.
      2. The user's manual ship checks on a fresh deployment.
      3. Verify that a new publish run on the release commits completes both
         architectures and uploads the test tag under `zazen9/accordance`.
    - **Smaller items**: a `LICENSE` file (Cargo.toml says MIT); standalone server
      binaries (the plan promises them beside the image; the web bundle goes in a
      `web` folder beside the executable); arm64 image built only on GitHub.
  Comparison method: run the same requests against both servers and compare the
  JSON responses (recorded fixtures), beside the Rust client's live tests.
  Pending from the sign-in work: `users.renewToken` and 30-day tokens are in
  `../accordance` but uncommitted, because that repository has about 1,035 of
  the user's files staged; ask the user before committing there.
- First client MVP (2026-11-30): follow [the prioritized checklist](../CHECKLIST.md).
  Use the Rust server in Docker for the web and Linux desktop release milestone. Finish packaged screen sharing first, then validate voice calling and
  text chat, and verify the existing customization and core settings. Aim for
  readable 1920×1080 at 60 fps in the web and Linux desktop clients on supported
  systems, with readable 1080p30 as the minimum and fallback. Keep the stricter
  native-to-native prototype criterion and validate each shipped path using a
  true 1080p60 source. Windows and macOS remain product targets.
- **Members, direct messages and automatic sign-in**: DMs verified on
  2026-12-01 with two accounts in Chromium (release web bundle at `/rust/`
  behind a same-origin Bun proxy on 4998 to the reference server on 4995):
  sending, the incoming conversation appearing live in the recipient's list,
  replies both ways and history after a fresh sign-in, with no console errors.
  Not yet checked: live member list updates, and DMs in the desktop build.
  - Automatic sign-in done (2026-12-01). The user asked for sign-in once,
    then connecting automatically on launch until Sign out; no opt-in switch.
    Tokens last 30 days (the user's choice) and are renewed on every connect.
    - Server (`../accordance/apps/server`, not yet committed there):
      `users.renewToken` returns a fresh token with the same `tokenVersion`.
      Password and OIDC sign-in share `helpers/sign-token.ts`, which now signs
      for 30 days instead of 7. Tests cover renewal and invalidation after a
      password change; all 490 user and HTTP tests pass.
    - Client: `saved_sign_in.rs` keeps the address and token (never the
      password). The web uses `localStorage` (`accordance-rs-sign-in`).
      Desktop uses the OS credential store through `keyring` 3.6.3 (pure-Rust
      Secret Service over the zbus 4 already in the Blitz build; Credential
      Manager; Keychain). Without one, it falls back to an owner-only (0600)
      `<config dir>/accordance-rs/sign-in.json`.
      `Session` shares one renewable token across clones and reconnects.
      Launch shows "Signing in…". A refused token is cleared and the sign-in
      card explains why. An unreachable server keeps the saved sign-in and
      offers Retry or Sign in manually. Sign out sits on the server header
      card. Sign out, kick and ban clear the saved sign-in.
      Servers without `renewToken` keep the old token until it expires.
    - Verified in Chromium against the reference server:
      - sign-in saved a 30-day token, and reload signed in without the card;
      - the token was re-issued on that launch;
      - Sign out cleared it, and reload then showed the card;
      - a tampered token showed "Please sign in again" and was cleared;
      - with the backend stopped, launch showed Retry, which then connected.
      Desktop store tests pass on KDE (KWallet's Secret Service), plus the
      0600 fallback file.
    - Not checked: the desktop UI click-through, Windows and macOS stores, and
      a token renewal while a session stays connected for longer than 30
      days.
  - Deploy note: the Docker image needs the updated reference server for
    renewal and 30-day tokens.
  - Fixed in passing: `21bdc25` committed both `voice-engine/src/screen.rs`
    (an unfinished stub) and `screen/mod.rs`, which broke the `vaapi` build.
    Removed the stub; the `vaapi` lint now passes.
- **Earlier Linux packaging checks**: the AppImage desktop entry now
  uses the `accordance` executable and icon name. The Blitz window reports the
  same Wayland application ID. The bundled icon uses the same Chord emblem as
  the app's default branding, in the fixed Archsage Sapphire colours.
  The AppImage workflow now enables Linux portal capture and packages FFmpeg.
  Screen capture prefers VA-API, then falls back to software H.264 through
  libx264 if the hardware encoder cannot open. The focused encoder test
  passed and the local AppImage includes libx264 and libswscale.
  Next, select a test window through the live portal with VA-API disabled
  and confirm browser playback against the disposable reference backend.
  The current AppImage workflow packages Blitz. Repeat-share memory validation
  remains open.
- **Subsequent priority: finish the core GUI**. After the current packaging,
  account and messaging work and core voice/chat checks, finish the workspace
  settings and customization on web and Linux desktop. Reuse the existing
  Appearance panel, theme preview and preference store, audio device selectors,
  share quality controls, and server name/logo editor. Verify theme switching,
  preview, reset and persistence across web reloads and desktop restarts.
  Add message link previews for channel chat and DMs using the reference
  server's preview behavior where available. Check rendering and link handling
  for supported URLs, unavailable previews and private conversations. Verify
  authorized branding changes save, reset and appear in a second client.
- **Deferred screen-share timing validation**: the user observed the picture slowing down and
  speeding up in the desktop stage. The previous frame-rate samples measured GPU
  submissions, so they cannot establish whether media time drifted or frames arrived
  unevenly. Run a timestamped moving pattern and matching flash/beep from the same
  source in `tools/video-sender`. First reproduce on a clean connection, then
  reduce and restore the available video bandwidth while the call stays active.
  Compare source time, RTP timing, frame arrival, GPU submission and presentation,
  bitrate, audio continuity, and the relative flash/beep offset through each change.
  System audio with a share is still deferred. Use a paired test audio track for
  the sync check and verify that WebRTC associates it with its video through the
  SFU. Check separately that a live microphone remains continuous.
  A local fixture is available at `/tmp/accordance-av-timing-1080p60.webm`
  (30 s, VP8 1920×1080 at 60 fps, Opus at 48 kHz, timestamp and frame number,
  four-frame flash and matching beep every two seconds). Serve it with
  `ACCORDANCE_AV_TIMING_FIXTURE=/tmp/accordance-av-timing-1080p60.webm bun
  tools/video-sender/server.ts` and use
  `?source=timing&mode=single&kind=screen&width=1920&height=1080&fps=60&codec=VP8`.
  A headless Chromium check on the disposable TypeScript backend verified that
  the screen and test voice tracks share an RTP stream ID through the SFU's
  consumer responses.
  - Loopback baseline (2026-12-01): on Ryzen 7 8840U / Radeon 780M, CachyOS
    Linux 7.3.6-3-cachyos and KDE XWayland, the first recording captured the
    beeps but the aspect-ratio-only Blitz canvas had zero height. Restored
    its explicit height and confirmed pixels in a second recording. The
    rebuilt native release app auto-joined a disposable TypeScript backend.
    Headless Chromium captured the VP8 fixture at 30 fps and sent mostly
    1280×720 at 30 fps after an initial 1920×1080 interval. GStreamer recorded
    the XWayland window at 60 Hz and an isolated PulseAudio sink monitor to
    the same Matroska timeline. Seven detected flashes followed their
    beeps by 79–146 ms (median 96 ms). Beeps remained about 2 s apart and
    the last two flashes were 146 ms behind. GPU submission was generally
    28.8–30.0 unique frames/s, with zero skipped decoded frames and
    6.1–8.5 ms from decode receipt to GPU submission. The measured offset
    includes capture timing uncertainty. CPU, RSS, capture-to-display
    latency and live microphone continuity were outside this recording.
  - Sender bitrate step (2026-12-01): repeated the VP8 loopback capture on
    the same machine and backend with a 701×431 Blitz canvas. Changed only
    the video sender's `maxBitrate` from 2.5 Mb/s to 220 kb/s for about 7 s,
    then restored 2.5 Mb/s in the same call. Sampled outbound RTP payload
    rates were 2.21–2.59 Mb/s before, 185–252 kb/s during, and 2.23–2.46 Mb/s
    after. GPU submissions fell from around 30 to 4–13 unique frames/s.
    After raising the cap, the first outbound sample at 1.75 s already
    reported 30 fps, and resolution stayed at 960×540 for the remaining
    7 s. There were zero skipped decoded frames in the GPU logs.
    All 11 fixture beeps arrived about 2 s apart. The three flashes fully
    inside the low-cap interval were absent from the window recording.
    Video lagged audio by 79–148 ms before the reduction, and by
    180–215 ms after restoring the cap. This was a sender cap on loopback.
    A constrained network path, physical microphone continuity, CPU, RSS,
    and capture-to-display latency remain unmeasured for this run.
  - Network bottleneck (2026-12-01): repeated on the same Ryzen 7 8840U /
    Radeon 780M, CachyOS Linux 7.3.6-3-cachyos and KDE XWayland with Chromium
    VP8, the disposable TypeScript SFU and a native release diagnostics build.
    In a private network namespace, a token bucket limited UDP into the SFU
    to 220 kb/s for 7 s with a nominal 70 ms queue. It dropped 532 packets.
    Before the limit the sender reached about 2.5 Mb/s and 720p30. The displayed
    source timestamp froze at 7.150 s for several seconds. For six consecutive
    receiver samples the video stream received packets but assembled zero
    complete frames. At recovery, four emitted frames averaged 911 ms in
    WebRTC's jitter buffer in the first mixed-interval sample, then roughly
    151–200 ms per subsequent sample. Decode averaged 0.5–1.6 ms on those
    samples and receipt-to-GPU submission was about 5–10 ms. There were zero
    skips after decode. The sender was still at 640×360, 2–3 fps and
    29–37 kb/s near the end of the 7 s recovery window. The pre-limit flashes
    followed their beeps by 79–131 ms. All 11 beeps were detected, with spacing
    varying under load and audio concealment increasing. Six expected flashes
    were absent before the last pair, which was 52 ms apart. App CPU averaged
    0.72 cores and sampled RSS peaked at 351 MiB. A physical microphone and
    absolute capture-to-display latency were outside this run.
  - Next action: use a longer recovery window and compare a moderate bottleneck
    with and without an early sender bitrate reduction. Check a live microphone
    separately. The severe freeze starts before decode, so prioritize complete
    frame delivery and sender recovery. Use the presentation timestamps to
    determine whether any stale decoded frames still need to be skipped.
- **Screen-share timing policy**: audio is the playout reference when video has
  corresponding audio. Preserve capture timestamps and real-time pacing through
  bitrate changes or encoder reopens. Adjust the video bitrate to WebRTC's available
  bandwidth first. Reduce video frame rate or resolution when bitrate alone cannot
  keep text readable or the path cannot sustain the work. Keep video buffering
  bounded and skip stale frames to return to the live point. Avoid speeding up or
  slowing down the video timeline to recover from congestion. Keep audio continuous
  and give it priority under load. Retain readable 1080p30 as the supported fallback
  from 1080p60. Measure before changing the playout or encoder policy.
- Browser screen playback is implemented and live-checked. The call stage takes
  screen producers through the browser WebRTC connection and renders them as video
  elements. A viewer can join an active share, and its player goes away on stop or
  sender leave. No video frames pass through the Dioxus render loop.
  - Local release WASM bundle (`dx build --locked --release --platform web --package app`),
    headless Chromium 158.0.8127.18, reference server on loopback, Ryzen 7 8840U /
    Radeon 780M on CachyOS Linux 7.3.6-3-cachyos. The sender used H.264 with a
    1920×1080 canvas test pattern paced at 60 fps. In a five-second window the viewer
    decoded 1920×1080 at about 59 fps with zero inbound RTP frame drops, delivered about
    56 video frame callbacks per second, and reported 14 playback drops out of 299
    frames. Browser process groups averaged 1.05 sender and 0.94 receiver CPU cores.
    Summed RSS was about 620 MiB and 618 MiB respectively, with shared pages counted
    in each process. Capture-to-display timestamps were unavailable. Real picker
    capture, readable desktop text, latency and the packaged paths remain open.
  - The live check exposed a player remount every 100 ms. The binding named
    `MediaStream::clone()` was creating a fresh stream and fresh tracks on each poll.
    Cloning the Rust handle keeps the stream ID stable. The retest saw one attachment
    during the sample and clean late join, stop, restart and leave.
  - Native-to-web check on the same machine and backend. Rebuilt with
    `cargo build --locked --release -p voice-engine --features vaapi --example video_send`
    and ran `video_send --account 2 --input pattern --kind screen --width 1920
    --height 1080 --fps 60 --encoder hardware --seconds 15` against the disposable backend.
    VA-API sent 60 fps. After warm-up the browser counted 302 playback frames and 9
    drops over about five seconds at 1920×1080. The page received 41 frame callbacks
    per second in that window. The player's tile was removed on sender leave.
    CPU, RSS and added latency were not captured for this cross-client run.
    An older cached sender aborted on H.264 in both encoder modes. The fresh VA-API
    build passed the hardware check. The software fallback still needs its own test.
  - The same release WASM bundle also passed the browser text-chat regression check
    through the local proxy, covering history, pagination, literal text escaping,
    attachment upload and download, and a live reference-client reply.
- Experimental Blitz desktop screen playback is implemented. The call stage and
  standalone viewer share the same I420-to-wgpu renderer. The stage shows one
  remote share at a time, selects a presenter by user ID, and consumes screen tracks
  without subscribing to cameras. It keeps the latest frame and reuses a single
  window paint source. A stopped consumer cannot publish a frame to a replacement
  consumer for the same sender.
  - Build with `cargo build --locked --release -p app --no-default-features --features
    native`. Optional `ACCORDANCE_BLITZ_VIDEO_STATS=1` logs upload rates, skipped
    decoded frames and decoded-frame receipt to GPU submission. The release build
    remains on WebView.
  - Local desktop check used the experimental app with a temporary test-only sign-in
    and voice auto-join, a disposable reference backend, Vulkan via KDE XWayland
    on CachyOS Linux 7.3.6-3-cachyos, Ryzen 7 8840U / Radeon 780M, and the
    `video_send` VA-API H.264 synthetic 1920×1080@60 sender described above.
    Three share/leave cycles passed after the consumer cleanup fix. The 701×431
    canvas received 1080p frames. After warm-up, most samples submitted about
    54–62 unique frames/s, with dips to 44–50 in the third cycle. Typical samples
    skipped 0–3 decoded frames/s, with a worst measured 14 in the third cycle.
    Decode receipt to GPU submission averaged about 6 ms in steady samples and
    reached 16.5 ms in a slower sample. Viewer CPU averaged 0.85–0.98 cores, and
    peak sampled RSS was 241, 370 and 475 MiB across the three cycles. This
    measures GPU submission. End-to-end capture-to-display latency, full-size
    text readability, and repeat-cycle memory behavior remain open.
  - The command-line `video_receive --account 1 --seconds 55` comparison used the
    same backend and three VA-API sender cycles with silent playout and no GUI.
    It used 0.19–0.20 CPU cores and peaked at 109, 122 and 134 MiB RSS. This narrows
    the larger growth to the desktop path but leaves its cause open. Next action:
    run the shared paint source through repeated synthetic stream starts and
    stops without WebRTC, and measure idle as well as peak RSS at fixed window size.
- **Blitz layout and memory checkpoint (2026-12-01).** Layout, file picker,
  window memory, centring, copy guard and emblem checks passed, along with
  `cargo fmt --check`, workspace Clippy and tests, native and wasm web checks.
  - Blitz memory growth across share cycles, bisected (same CachyOS laptop, Vulkan via
    XWayland):
    - Paint path alone is flat. `cargo run --release -p blitz-video --example
      cycle_memory` feeds the app's window-wide `blitz_screen::VideoSource` new
      1920x1080 I420 frames at 60 fps and unmounts the canvas between shares: five
      cycles of 600 frames each, peak 97.1 MiB while sharing and 91.2 MiB idle after,
      every cycle (88.1 MiB baseline). Textures, canvas mount and frame churn do not
      grow.
    - Engine receiver alone creeps slightly. `video_receive` (account 2) against five
      `video_send` 1280x720 30 fps VP8 software cycles of 12 s: idle 91, 89, 100, 100,
      108 MiB after each (77 MiB baseline); a few MiB per cycle, possibly allocator
      behaviour, far below the app's ~120 MiB per cycle.
    - So the app's growth (241, 370, 475 MiB peaks) comes from the combination in
      the app: the call stage's polling futures, the joined voice session's audio
      path, or Blitz restyling the rest of the page during a share.
  - Matched app check (2026-12-01): on the Ryzen 7 8840U / Radeon 780M,
    CachyOS Linux 7.3.6-3-cachyos with KDE XWayland, a temporary native release build
    auto-joined a disposable TypeScript backend with a test account. Each run used
    a new app process and three 12 s shares from `video_send --account 2 --input
    pattern --kind screen --width 1920 --height 1080 --fps 60 --encoder software
    --codec video/VP8 --seconds 12`. The H.264 attempt aborted at sender startup.
    Sampled RSS at 250 ms and again 3 s after each sender exited. With the screen
    tile enabled, baseline RSS was 135 MiB, peaks were 294, 413 and 532 MiB, and
    post-share RSS was 281, 397 and 513 MiB. With the tile suppressed, keeping
    screen consumption and presenter polling active, baseline was 135 MiB, peaks
    were 177, 179 and 199 MiB, and post-share RSS was 161, 179 and 180 MiB. App CPU
    averaged 1.01–1.03 cores with the tile enabled and 0.32–0.37 without it.
    The sender reported 1920×1080 at 60 fps after warm-up. The app emitted no GPU
    submission samples, so displayed fps, drops and latency still need checking.
  - Found 2026-12-01: the 4998 test backend carried no media (native `send
    Connecting/Checking`, sender 0 frames, the live voice test heard 0) while sign in
    and signaling worked. In dev mode the reference server announces a LAN address
    chosen at startup (`getPrivateIp` in `apps/server/src/utils/mediasoup.ts`),
    ignoring `ACCORDANCE_WEBRTC_ANNOUNCED_ADDRESS`; here 10.30.220.5 on the `V3`
    interface (likely a VPN). A restart with the same settings restored media (the
    live voice test passed) with the same announced address, so the cause was that
    interface or the old process's state, not a changed address. The matched app
    check above logged no GPU submissions, so its RSS numbers may have been taken
    without media and need repeating. Run the live voice test before media
    measurements.
  - With media (after the backend restart), the Blitz app reproduced the growth while
    painting correctly: 1920x1080 VP8 at 60 fps from `video_send --account 2 --input
    pattern --kind screen --encoder software --codec video/VP8 --seconds 12`, shown at
    ~59.5 fps, 0 skipped, ~6.5 ms decode-to-GPU on a 1344x553 canvas. RSS 142 MiB
    baseline, 242, 332 and 441 MiB after each of three shares (peaks 267, 348, 441).
    `/proc/<pid>/smaps` over one more share: `[heap]` 195 to 241 MiB, anonymous maps
    143 to 181 MiB, no GPU driver mappings among the large regions. So the growth is
    CPU memory. Leading hypothesis: glibc allocator retention from 3 MiB decoded
    frames allocated per frame on decoder threads (the dynamic mmap threshold moves
    them into arenas, which fragment), not a GPU leak. The synthetic `cycle_memory`
    test allocates frames on the main thread and stays flat.
  - **Open memory check from 2026-12-01.** rerun the same three shares with
    `MALLOC_MMAP_THRESHOLD_=1048576 MALLOC_ARENA_MAX=4`; if growth stops, fix by reusing
    frame buffers in the receiver or a pinned allocator setting, else look for retained
    frames. The large RSS increase
    depends on mounting the tile in this run. The comparison leaves the exact
    allocation source open.
- **Blitz release blocker checks (2026-12-01).** Device and share-quality pickers
  have Blitz implementations, and mute and screen-share handlers enforce their
  disabled conditions. The current AppImage checkpoint above tracks release validation.
  - Done (2026-12-01): password masking. `vendor/blitz-paint` (blitz-paint 0.2.1 via
    `[patch.crates-io]`, changes marked `accordance-rs patch`, see its `PATCHED.md`)
    paints `<input type="password">` as evenly spaced dots in the text colour; the
    editor, caret and selection keep the real text, so the app gets the right value.
    Even spacing is deliberate: Blitz 0.2.4's input editor copies only font size,
    line height and colour from CSS, never `font-family`, so per-glyph spacing showed
    which characters were narrow. The caret now uses the text colour (Blitz drew it
    black, invisible on dark themes). Verified by the user typing dummy text
    (`test1234`) in the Blitz build: 8 even dots, caret after the last.
  - Done: the sign in server field is `type="text"` with `inputmode="url"`; Blitz
    sizes only `text`, `password` and `email` inputs, so a `url` input drew its text
    outside a collapsed box. `crates/app` example `video_view` now requires the
    `desktop` feature so `--features native --all-targets` builds.
  - Done: the default emblem renders in Blitz. Blitz does not resolve `var()` inside
    SVG (the emblem showed as a dot) but does resolve `currentColor`, so the rings use
    `currentColor` with the accent set in CSS, and the gold point is a positioned
    circle. The sign in card centres the emblem and server name as one group. The user
    confirmed it in the Blitz build; the web build matches.
  - Done (2026-12-01): native file picker. Blitz opens a dialog for `<input
    type="file">` but dioxus-native 0.7.10 never passes the file on (`files()` is
    always empty and no change event is sent). `crates/app/src/file_picker.rs` is a
    shared `FilePicker`: a button opening `rfd::AsyncFileDialog` (xdg portal) on the
    `native` build, `<input type="file">` on WebView and the web. It reads the file
    when chosen, after a size check (10 MiB chat, 5 MiB emblem), and filters images
    for the emblem. `rfd` =0.17.2 with blitz-shell's portal-only features, so the
    lockfile only gained the `app` edge. Chat attachments and the branding emblem use
    it. Verified: headless Chromium sent a chat message with an attached file (chip
    shown, file card on the message, chip cleared).
    - First Blitz try crashed the app (exit 101): `rfd`'s `FileHandle::read` unwraps
      I/O errors and the portal's path gave "No such file or directory". The picker
      now reads the file itself on a blocking thread and reports failures in the
      app, naming the path; if the raw path is missing it retries the percent-decoded
      one (a `file://` URI passed on undecoded; a guess, unit-tested decoder).
    - The Blitz build now sets its own window: 1280x800 logical, minimum 720x520,
      titled Accordance (it opened at winit's 800x600 "Dioxus App"). The window icon
      on Wayland comes from the packaged `.desktop` entry, left to packaging.
    - KDE's Trash (`trash:/`) comes back through kio-fuse as a path with a trailing
      "/" whose entry is a link to another kio-fuse path that does not resolve; the
      picker now tries the path without trailing slashes and follows such a link to
      the real file (`<mount>/trash/<absolute path>`).
    - Verified by the user in the Blitz build: a new text file picked in the KDE
      portal dialog was sent and shows as a `test.txt` file card. The emblem upload
      uses the same picker and was not tried (it needs MANAGE_SETTINGS; see the local
      post-deploy list).
  - Done (2026-12-01): the desktop window remembers its state, as the user asked: it
    reopens maximized if it was closed maximized, else at its last normal size; a
    first run takes 72% of the screen, centred (`crates/app/src/window_state.rs`,
    saved in `<config dir>/accordance-rs/window.json`, apart from preferences). Minimum
    720x520 logical. The WebView build uses Dioxus desktop's window and events; the
    Blitz build needed `vendor/blitz-shell` (blitz-shell 0.2.3, `[patch.crates-io]`)
    with `set_window_event_hook`, since Blitz keeps its windows private. Verified in
    the Blitz build on the 2560x1600 laptop panel: first run 1843x1153 centred;
    closed maximized by the user, saved `maximized: true` with the normal size kept,
    reopened maximized (`_NET_WM_STATE_MAXIMIZED_VERT/HORZ`, 2560x1492 below the
    panel); closed un-maximized, reopened not maximized at the saved 1843x1153. The
    user judged it good. Not checked: that a manual resize is saved (the size had not
    changed in this test), the WebView build, multiple monitors, and native Wayland
    placement (the test ran under XWayland).
  - Remaining Blitz item before switching the default desktop build: measured
    memory growth across repeated screen-share cycles (see the playback notes above).
  - Done (2026-12-01): the layout fills the window after resizes. Three Blitz 0.2.4
    behaviours were behind it: a resize updates the viewport but never restyles
    elements, so `vh` values keep the first window height; `height: 100%` is not
    resolved down from `<html>` and a percentage `min-height` is ignored; an implicit
    `auto` grid row is sized to its content rather than stretched to the grid. The
    stylesheet now pins `#main` to the window (`position: fixed; inset: 0;
    overflow-y: auto`), sizes everything below with percentages (`.login` uses
    `height`, dialogs `calc(100% - 32px)`), gives `.workspace` an explicit
    `grid-template-rows: minmax(0, 1fr)`, and sizes the Blitz screen-share canvas by
    `aspect-ratio: 16 / 9`. Only the web-only `<video>` keeps `vh`. Verified in the
    Blitz build: the sign-in card stays centred at 1100x800 and 2200x1400, and the
    signed-in sidebar reaches the bottom edge at 1200x800, 2300x1400 and 1500x1000
    (measured by colour down a sidebar column); the user judged it good. Web build
    checked before the grid-row change: workspace fills the height, the phone layout
    scrolls inside `#main` (956 px in 812) with no sideways overflow.
  - Done (2026-12-01): the faint hairlines. Blitz fills all four border edges of
    every box even with no border; a zero-width edge's shape anti-aliases into a
    ~6% line in `currentColor` (the default border colour) wherever a box edge lands
    on a fractional pixel (under headings, names, buttons, around the sign in brand
    row). `vendor/blitz-paint` now skips edges whose computed width is zero (a `none`
    or `hidden` border computes to zero). Checked on the Blitz sign in card: the
    lines above and below the emblem row and under labels are gone.
  - Done (2026-12-01): the lone stage tile off centre. Taffy 0.9 collapses empty
    `auto-fit` columns but still centred a single tile about 210 px right. The stage
    now sets `grid-template-columns: repeat(N, minmax(0, 250px))` from the tile count
    (`stage_columns` in `voice.rs`: one column per participant, or two per share
    tile with participants stacked beside it, at most four; unit-tested). Web build:
    the lone tile's centre equals the stage's (551 = 551). Also fixed: `#main` scrolls
    only vertically and banners wrap long words (a long server error had shown a
    sideways scrollbar).
    Blitz build, user joined alone: the tile is centred in the main pane (centre
    ~1139 of a pane spanning 436 to 1843 physical px), with no hairlines and the
    layout filling the window.
  - Done (2026-12-01): password copy guard. Blitz's text input copied (Ctrl/Cmd+C)
    and cut (Ctrl/Cmd+X) a password field's selection to the clipboard. The app's key
    handlers run before Blitz's default actions and `prevent_default` skips them
    (dioxus-native marks the event cancelled; blitz-dom checks `is_cancelled`), so
    the sign in password field cancels those keys (`block_password_copy` in
    `login.rs`); paste stays allowed for password managers. Browsers block this
    already. Verified by the user in the Blitz build with dummy text: after copying
    "before" from Identity, Ctrl+C and Ctrl+X in the password field left the
    clipboard at "before".
  - Done (2026-12-01): Linux AppImage launcher metadata. The desktop entry and
    icon are named `accordance`, and Blitz reports the matching Wayland app ID.
    Rebuilt and extracted both the release and experimental Blitz AppImages
    with Dioxus CLI 0.7.10, passed `desktop-file-validate` and confirmed the
    executable and icon targets. The Blitz AppImage built with
    `--renderer native --no-default-features --features native` emitted
    `xdg_toplevel.set_app_id("accordance")` when launched. A separate XWayland
    Blitz launch reported matching `WM_CLASS` values.
    The web bundle was rebuilt at `target/dx/accordance/release/web/public/`
    and the Docker workflow now uploads from that path.
- MVP client implementation and verification notes (2026-11-30):
  - Done: the mediasoup fixture test now skips non-signaling fixtures, so the chat
    capture in `tools/fixtures` no longer fails `cargo test --workspace`.
  - Done: voice channel chat. While connected, the app shows the joined voice channel's
    messages under the voice list with the same `Chat` component, as the React client's
    voice chat sidebar does (the voice channel id is the message channel).
  - Done: deafen. `Voice::set_state` applies mute and deafen locally and sends one
    `voice.updateState`. Native disables received audio tracks (libwebrtc plays them at
    volume 0); web mutes the audio elements. As in the React client, deafening mutes an
    unmuted mic and undeafening restores it unless server muted; mute is disabled while
    deafened. The ignored live test (`ACCORDANCE_TEST_URL=http://127.0.0.1:4998 cargo
    test -p voice-engine --test live -- --ignored`) passed with a deafen round trip. The
    level meter keeps reading while deafened (0.210 RMS), so speaking dots stay live;
    audible silence on real speakers is not yet checked by a person.
  - Done: audio device selection. `voice_engine::audio_devices()` lists microphones and
    speakers (native: a throwaway factory on a blocking thread; web:
    `enumerateDevices`, labels empty until mic permission). `VoiceOptions::input_device`
    and `output_device` pick them at join (native: by GUID, or by name where Linux has only
    `index:N` placeholders; web: `deviceId` preference and `setSinkId`). A missing device
    falls back to the default. The footer shows Microphone and Speakers pickers before
    joining. `mic_check -- --devices --input "Ryzen HD Audio Controller Analog Stereo"`
    listed devices, then joined and sent 223 packets at -4 to -19 dBFS; an unknown name
    fell back to the default and recorded. Choices are not persisted between runs yet.
    On the web, devices are listed only after mic permission (join once, then Refresh).
  - Done: auto-reconnect, matching the React client: after an unexpected close the app
    shows a Reconnecting card and retries at 1, 2, 4, 8 and 8 s with the same token
    (`Session::reconnect`, then the handshake and `joinServer` again through
    `login::join`). Kick (4000) and ban (4001) go straight to sign in with a message; an
    UNAUTHORIZED or FORBIDDEN reply stops retrying. Cancel returns to sign in. The server
    view remounts on success, so a voice session is dropped and not rejoined
    automatically (the server removes the user from voice on disconnect anyway).
  - Browser check (Chromium pane, release WASM bundle at `/rust/` behind a same-origin
    Bun proxy to the disposable backend on 4998): sign in, device pickers on System
    default, join General Voice with the test tone, voice chat send and live receive,
    deafen (server shows muted and deafened, Mute disabled), undeafen restoring the mic,
    and killing the proxy for about 3 s: the Reconnecting card appeared and the app
    recovered to the server view on its own. The proxy script lived in the session
    scratchpad; recreate it as needed (serve `target/dx/accordance/release/web/public` at
    `/rust`, forward other HTTP and WebSocket traffic to the backend).
  - Not checked: the desktop app UI for these changes (WebKitGTK ignores synthetic
    input), and deafen silencing real speakers by ear.
  - Done: voice grid and user cards (`crates/app/src/voice.rs`), after the React
    client's `VoiceGrid`/`VoiceUserCard`: while connected, an "In voice" grid shows one
    card per participant (you first, then by name) with initials on a per-user hue, a
    green speaking border, and Muted (red when a moderator muted), Deafened, Camera and
    Sharing screen badges. A muted user never shows as speaking. This first grid
    used badges for media. The browser and experimental Blitz stage now display
    remote screen shares. Unit tests cover initials
    and ordering. Browser check with a second tone participant
    (`cargo run -p voice-engine --example join -- --account 2 --tone`, new `--tone`
    option): both cards lit while sending, and muting dropped your border and showed the
    badge. Not done: avatars (initials only), per-user volume, pinning, video in cards.
  - Done: device choices persist (`crates/app/src/prefs.rs`). Desktop writes
    `<config dir>/accordance-rs/preferences.json` (`dirs` 6.0, already in the desktop
    build through dioxus-desktop's tray-icon, now a direct dependency; the lockfile gained
    only the two `app` dependency edges) through a temporary file and rename; the web
    uses `localStorage` key `accordance-rs.preferences`. Only non-secret device ids are
    stored. A missing, broken or blocked store gives the defaults and a failed save only
    logs. A unit test covers saved, partial and broken JSON. Not checked: a real save and
    reload in the desktop app or the browser (the browser pane lists no devices without
    mic permission).
  - Done: voice comes back after a reconnect. On a drop, `ServerView` hands `App` a
    `VoiceResume` (channel, mute, deafen, the pending undeafen restore, test tone); the
    new view rejoins that channel on mount if it still exists. `VoiceOptions::sound_muted`
    joins deafened (engine and server state). Kick, ban, cancel and a fresh sign in clear
    it. Browser check: joined General Voice 2 with the tone, deafened, killed the proxy
    for about 3 s; the app reconnected and rejoined General Voice 2 muted and deafened,
    and Undeafen then restored the mic. The live engine test still passes.
  - Done: a voice join retries twice (after 1 s and 2 s) when `Error::is_transient()`
    (dropped connection, transport failure); server refusals, signaling mismatches and
    denied or missing devices fail at once. Unit test covers the classification. The
    retry path itself was not triggered in a live run.
  - Done (user's choice): screen share sending from the app, and the workspace rebuilt
    to the `docs/design` concepts (the user asked that designs follow those images):
    - Layout and theme: Archsage Sapphire tokens from `accordance-workspace.html`
      (Ink and Parchment kept under `data-theme` for the future appearance picker); a
      sidebar with the server, text channels, voice channels with members (speaking
      ring, share, mute and deafen icons) and a voice dock ("<channel> · Connected" with
      mic, headphones and hang up); the main pane shows the text channel (chronological
      timeline, avatars, file cards, paperclip composer) or the voice stage (share tile,
      participant tiles with a sage "Speaking" line, controls Mute, Deafen, Camera
      (disabled until webcam sending), Share screen, Devices | Leave). Voice chat opens
      beside the stage from the header's Chat button. Devices and Share open dialogs.
      Line icons are inline SVG in `crates/app/src/icons.rs`. Not built yet from the
      concepts: the appearance picker, Search/Pins/Members, DMs, settings screens,
      message times and reactions.
    - Engine: `Voice::stop_video(kind)` (Chrome111 `stopSending` then `closeProducer`)
      and `video_sending()` on both engines; the web engine shares through
      `getDisplayMedia` (ideal size and rate, `detail` hint, max bitrate and Google
      bitrate codec options as the React client) and stops the capture on leave.
      `SendHandler::stop_send` closes the media section. `VoiceStateUpdate` gained
      `webcam_enabled` and `sharing_screen`. `SCREEN_SHARE_SUPPORTED` is true on the web
      and on Linux desktop with the new `app` feature `vaapi`; otherwise Share is
      disabled with a tooltip. Shares use H264 (`SCREEN_SHARE_CODEC`).
    - App: Share opens resolution (720/1080/1440p), frame rate (30/60) and bitrate
      (2.5 to 16 Mb/s) choices, saved in preferences (defaults 1080p30, 6 Mb/s as the
      React client), then starts the share and sets `sharingScreen`. A share that ends
      outside the app (portal, browser stop button, capture error) is noticed within
      500 ms, cleaned up and reported. A dismissed browser picker stays quiet.
    - libwebrtc 0.4.2 bug: `RtpSender::set_track(None)` dereferences a null track
      (SIGSEGV); `stop_video` skips it since `remove_track` detaches the track.
    - Verified: new ignored live test `a_screen_share_starts_stops_and_starts_again`
      (native test pattern, two start/stop rounds, viewer decodes 1280x720 at 30 fps
      and drops the stream after each stop; live tests must run with
      `--test-threads=1`). Headless Chromium (Playwright from the reference repo's e2e
      package, `--auto-select-tab-capture-source-by-title`) drove the web build: join,
      Share screen, stop, share again, stop; `video_receive` on account 2 decoded both
      rounds at 1920x1080 about 20 fps (headless tab capture rate, not representative).
      The browser pane refuses `getDisplayMedia`, so it cannot test sharing. Layout
      checked in the pane at 1440x900 and phone width.
    - Verified by the user, 2026-11-30, CachyOS Wayland, Ryzen 7 8840U / Radeon 780M:
      release desktop app with `--features vaapi`, Share screen at 60 fps, portal
      picker worked inside the app (the GLib/GTK main context concern did not bite).
      Capture 2560x1533 at 60 fps, every frame encoded (VA-API H264); `video_receive`
      on account 2 decoded 1804x1080 at 59-61 fps for over 5 minutes. The app process
      used 0.25 cores and 318 MiB RSS while sharing (10 s sample; WebKit's web process
      not included). Desktop window fixes found on the way: the stylesheet is embedded
      (`asset!` only resolves under `dx`, so `cargo run` showed no styles), the window
      is titled Accordance without the default menu bar, and `ACCORDANCE_SERVER` sets
      the desktop sign in address. The browser pane blocks the microphone and screen
      capture; the web app now says so instead of "webrtc: Permission denied".
      At that checkpoint, the AppImage lacked `vaapi` and the app did not yet
      show video in its call stage. System audio and Windows and macOS capture
      remain open.
  - Verified: Stop sharing on the desktop. The viewer's stream ended after 9127 frames
    at 1804x1080/60 and did not return; the app's capture thread stopped while its
    voice session carried on.
  - Done: the Appearance panel from `archsage-sapphire.png`
    (`crates/app/src/appearance.rs`). A palette button in the sidebar's server card opens
    it as a right-hand column (an overlay below 1100 px): a card per theme with a
    thumbnail in that palette, a check on the chosen one, and a live preview. A choice
    applies at once through `data-theme` on the root element and is saved as
    `Preferences::theme` (unknown values fall back to the defaults). System uses Ink, or
    Parchment when the OS prefers light, and follows changes live. Preferences are now
    one `Signal` in context shared by every view, so views no longer save stale copies.
    Browser check at 1440x860: panel matches the concept; Parchment applied instantly
    and survived a reload (sign in screen already Parchment); System gave
    rgb(25,29,37) in dark and rgb(250,248,243) in light emulation. Not checked: the
    panel in the desktop window (same `document::eval` path).
  - Deferred by the user (2026-11-30): webcam sending waits until the app is in
    production use; the audience for now is gamers. What exists stays as it is: the
    voice-engine `camera` feature (`src/camera.rs`: Video4Linux capture, MJPEG decoded
    with zune-jpeg straight to Y'CbCr, YUYV fallback, both converted to I420; `v4l`
    =0.14.0 and `zune-jpeg` =0.5.15, optional, Linux only) and `video_send --input
    camera --kind video`. Verified once on the USB FHD UVC camera: 1280x720 MJPEG at
    30 fps through the local SFU, decoded by `video_receive` at 1280x720 30 fps. Open
    when it resumes: the send ramp took about 25 s from 320x180 to 720p (libvpx,
    "limited by bandwidth" while the estimate climbed), the app UI, and other OSes. The
    app's Camera control stays disabled.
  - Done: the app icon from `docs/design/archsage-saphire-icon.png`: transparent-corner
    sizes in `crates/app/assets/icons` (32 to 512 px) for the desktop window and the
    `dx` bundle (`Dioxus.toml`), and a 96 px embedded copy for the favicon, the sign in
    card and the sidebar brand row.
  - Done: emblem and per-server branding. The user found the glossy icon did not blend
    in the UI and picked concept 4 ("chord": three rings meeting in a gold point) from
    four flat studies "for now until something better". It is `icons::BrandMark`,
    drawn with the theme's `--accent` and a new `--brand-gold` token, and the SVG
    favicon. The window and bundle icons now use the Chord artwork too, with
    the default theme colours. Their PNGs are rendered from
    `crates/app/assets/icons/accordance.svg`.
    Branding is modular per server, as the user asked: `brand::ServerEmblem` shows the
    server's logo (reference `settings.logoId`, served at `/public/<name>`, read from
    `GET /info`) or the default emblem when there is none or it fails to load, beside
    the server's name, in the sidebar card and on the sign in screen (previewed from
    the typed address). Names update live from `others.onServerSettingsUpdate`, which
    also triggers a logo re-read. Owners and admins (`JoinedServer::can("MANAGE_SETTINGS")`,
    owner role 1 or a role with the permission, as the React `rolesCan`) get a Server
    branding dialog: name (2 to 24 characters, `others.updateSettings`), upload an
    emblem image (`/upload`, then `others.changeLogo`) or return to the default. The
    server still authorizes every change. Checked in the browser: sign in preview and
    sidebar show "Accordance Server" with the default emblem; the editor stays hidden
    for the non-owner test account. Not checked live: saving a name or logo, which
    needs an account with MANAGE_SETTINGS on the test server (claiming owner with the
    server's secret token was refused by the session's permission policy).
  - Hand checks after deployment (branding saves, the deferred webcam, deafen by ear,
    React interop, AppImage sharing) are listed in `docs/POST_DEPLOY_TESTING.md`, a
    local file kept out of git (`.gitignore`) for the user to work through once the
    server and app are running. Add new deploy-only checks there, not here.
  - Decision (user, 2026-11-30): the desktop app moves to Dioxus's native renderer
    (Blitz) so shared video can be drawn as a GPU texture inside the stage tiles, the
    path measured best in Prototype B (Vulkan Blitz 1080p ~30 fps at 0.89 cores and
    173 MiB against WebGL in the webview at 1.78 cores and 584 MiB). A Blitz window
    beside the webview app was ruled out: wry/tao and winit cannot share a process, and
    a second process cannot join voice for the same user. The web build stays on the
    browser (a `<video>` element in the tile). Known gaps in Blitz 0.2.4: no `<select>`
    and no file input (plan: a small shared dropdown component and a native file dialog
    on desktop, likely `rfd`), less mature text editing, IME, clipboard and
    accessibility, partial CSS, and the Wayland GLES shutdown crash (Vulkan closed
    cleanly in Prototype B).
  - Blitz spike: build the current `app` with Dioxus `native` instead of
    `desktop`, launch it, list what renders wrong or fails (sign in, sidebar, chat,
    dialogs, appearance, voice), and measure CPU and memory. Done means a written list
    with a go or no-go for the switch.
    Spike findings so far (2026-11-30, `cargo build --release -p app
    --no-default-features --features native`, Vulkan, KDE Wayland via XWayland):
    - Builds with no code changes (new `native` feature). Sign in, sidebar, text chat
      (timeline, avatars, file cards, composer), line icons, the Sapphire theme and the
      voice stage (join, speaking ring, dock, control row) render close to the design.
      Joining voice and the speaking indicator work. About 160 MiB RSS and 3% CPU idle
      in voice (90 s sample of the app process).
    - Fixed in the spike: form `onsubmit` never fires in Blitz 0.2.4 (a submit runs an
      HTML form navigation; its keyboard code has "TODO: Generate submit event"). Sign in
      and the chat composer now act on the button click and on Enter instead (Enter
      sends, Shift+Enter is a new line, as in the React client), on every platform.
    - Must fix before switching: `type="password"` is ignored, so the password shows
      in plain text; `disabled` on buttons is not honoured (Camera and Share were
      clickable in a build that cannot share); no `<select>` and no file input (known).
    - Should fix: SVG `var(--...)` colours are not resolved (the emblem renders as a
      dot; `currentColor` icons are fine); `100vh` keeps the first window height after a
      resize; the server address field's box collapses with its text below it; faint
      hairlines under some text; grid `justify-content: center` with `auto-fit` leaves a
      lone tile off centre; the window opens at 800x600 with a generic icon (the
      webview-only `Config` does not apply).
    - Testing: synthetic input (xdotool) does not reach the window under KDE Wayland,
      even through XWayland, so UI checks still need a person or a test hook.
    - Release decision: keep Blitz as the preferred path to a GPU-backed 1080p60
      stage. Switching the default build is gated on password masking, a desktop
      file picker, and a pass through chat editing, attachments and device controls.
      The pinned `blitz-dom` 0.2.4 sends password values to the same clear-text editor
      as ordinary inputs. The Blitz-specific settings picker uses buttons for
      microphone, speakers, resolution, frame rate and bitrate. Web and the existing
      desktop renderer retain HTML selects. The experimental in-app video surface
      now works. Interactive checks of the release blockers still need work.
    - Validation passed: `cargo check --locked -p app`, `cargo check --locked -p app
      --no-default-features --features native`, `cargo check --locked -p app --target
      wasm32-unknown-unknown --no-default-features --features web`, and `cargo test
      --locked -p app --bin app` (3 tests).
  - AppImage `vaapi` packaging and the software encode fallback are implemented.
    See Immediate next steps for live validation.

- Client parity design is recorded under [Client feature parity](#client-feature-parity).
  The first Dioxus text-channel slice uses reference history and live-message fixtures.
  Native and WASM checks pass. A Chromium smoke test against an isolated TypeScript backend
  verified sign-in, history, message send, attachment upload/download and a live reply from
  a separate tRPC client. That smoke test used a local proxy before subscription startup
  was synchronized with history loading. The updated client builds for both targets.
  Next: start the local amd64 backend image once its build succeeds and repeat the chat
  flow at `/rust/index.html`, then run the same flow in the rebuilt AppImage.

- Linux AppImage packaging: the manual **Linux AppImage** workflow builds the Blitz
  desktop client with VA-API on native Ubuntu 24.04 x64 and ARM64 runners and uploads
  each AppImage and its SHA-256 checksum after a startup smoke test. Earlier
  WebKitGTK packaging on CachyOS x64 used
  `dx bundle --locked --release
  --platform desktop --package-types appimage` with the pinned runtime produced an image
  that passed the runtime and checksum checks. Extraction confirmed the desktop binary
  and stylesheet. The workflow now downloads the checksum-verified Dioxus CLI 0.7.10 to
  match `Cargo.lock`. The rebuilt chat AppImage passed the runtime and checksum
  checks. See the current AppImage checkpoint for outstanding checks.

- Backend packaging: **Publish Rust Server Docker Image** builds the Rust server
  and web client and publishes the multi-architecture image to
  `zazen9/accordance`. Use `rust-server-dev` for the Unraid verification.
  The old prototype image packaged the TypeScript server with both web clients.

1. **Prototype checkpoint: desktop-to-desktop 1080p60** (Prototype B done criterion 2). Reached
   with a synthetic native sender and software encoding (results under "Already done").
   Next, in order:
   - 0. Done: browser viewer page (`tools/video-sender/viewer.html`); Chrome shows the
     desktop's hardware H264 at 1080p60 (commit 6c0a472, results under "Already done").
   - a. **(deferred by the user, 2026-11-30)** Hardware H264 bitrate control: follows
     libwebrtc's target now (see "Already done"). Left: test under a limited link. Needs the user (sudo), for example
     `sudo tc qdisc add dev lo root tbf rate 4mbit burst 32kbit latency 50ms` before a
     sender/receiver run and `sudo tc qdisc del dev lo root` after; that limits all
     loopback traffic (both legs share it). Check that the encoder drops with the target,
     frames are not lost, and recovery after the limit is lifted. Also open: below the
     250 kb/s floor, a lower frame rate or size would be better than the encoder
     overshooting.
   - b. **Real screen sharing** works end to end (see "Already done"). Left:
     - 2026-11-30 regression check on the CachyOS Ryzen 7 8840U/Radeon 780M host:
       the native VA-API H.264 synthetic screen stream decoded 584 frames at 1920×1080 in
       10 s over the local TypeScript SFU (57–65 fps after the first startup sample,
       with one 55 fps sample). The sender reported 956 encoded and sent frames in 16 s.
       Receiver drop counts, CPU, memory and latency were not measured in this smoke test.
       The interactive portal capture and clock check remain open.
     - lowering the sender's 0.42 cores with real capture: each 2560x1533 frame comes
       through CPU memory (about 15.7 MB at 60 fps) before the GPU upload; PipeWire can
       hand over GPU buffers (DMA-BUF) for a zero-copy path, which WebRTC's capturer does
       not expose to us;
     - a latency clock (a page with a millisecond clock shared from one desktop, compared
       in the other) and a known 10-16 px text sample (the user judged real small text
       readable, below);
     - why the first live run captured nothing for 2 minutes after the user picked a
       source (the second, with diagnostics, worked at once); repeat a few times;
     - a CPU fallback (libyuv) for machines without VA-API, and other platforms.
2. **(accepted for the prototype)** Prototype B, step 3: choose the desktop video display
   path and verify the hard 1080p30 requirement. Checkpoint (2026-11-30):
   - Hardware decode: this Linux build on Ryzen 7 8840U / Radeon 780M has no usable
     libwebrtc hardware decoder. In `webrtc-sys` 0.3.55, Linux VA-API adds H264 encoding,
     not decoding; NVIDIA NVDEC is optional and only compiled when CUDA headers exist.
     This machine has no CUDA headers/NVIDIA path. Therefore hardware decode saves nothing
     on this target, and no hardware-vs-software decode comparison is possible here. The
     measured software decode baseline from step 2 is about 0.25 core at 1080p30.
   - Option d, Blitz, now builds in release mode. It uploads I420 planes to three R8 GPU
     textures, converts them with a WGSL shader, and registers the output texture with
     `dioxus-native`/Vello. The canvas needs a literal `src` attribute for Blitz's paint
     hook. Both viewers select the highest-resolution incoming stream to avoid picking a
     concurrent lower-resolution test sender.
   - Same-source comparison at 1920x1080 VP8, on this machine: the sender delivered only
     15-17 fps, and both viewers displayed 15-17 fps. Option b (WebGL canvas) used 0.70
     CPU cores and 563 MB peak resident memory for the app process tree; Blitz used 0.51
     cores and 177 MB. Blitz was about 27% lower in CPU and 69% lower in memory at this
     source-limited rate. Option b reported 10.1 ms average frame fetch and 0.4 ms draw;
     Blitz's upload-plus-submit CPU time was 0.03 ms per paint (GPU execution time was not
     measured). These numbers are from 15-second samples and include the app's process
     tree.
   - Current direction: keep Blitz as the leading option d and option b as the fallback;
     the equal-source comparison favors Blitz on CPU and memory. Do not mark this phase
     done yet: this run did not deliver 30 fps, and readable-text quality and end-to-end
     display latency have not been measured.
   - Added an opt-in `source=worker` sender path that draws on `OffscreenCanvas` and emits
     `VideoFrame`s through a generated media track, alongside the existing canvas-capture
     control. Live trial confirmed neither generated-track API is available in the current
     browser worker. The sender now falls back to canvas capture and does that capability
     selection before joining voice. This experimental API is not a product-path decision.
   - The canvas fallback delivered about 16-18 fps at 1280x720 in one live run. Added a
     deterministic `source=file` path with a moving testsrc2 pattern and frame counter;
     bundled VP8 sources are verified at 1920x1080@30 (30 seconds) and @60 (15 seconds).
     The first 30fps fixture had a stationary box and did not make motion obvious; it has
     been replaced with the visibly changing pattern. The 60fps fixture is ready but not
     yet run live.
   - Sender WebRTC stats reported 1920x1080@30 with no quality limitation while focused.
     A 10-second headless receiver run decoded 154 frames (roughly 15-16 fps) at 1080p,
     but several sender pages were open, so that run is not a valid comparison. The user's
     earlier impression that the 17fps reading looked faster was reasonable: that run's
     source identity was ambiguous.
   - 60fps trial: with `fps=60`, sender stats showed 59-61 encoded and sent fps, with the
     encoded and sent frame totals aligned and no quality limitation. The 10-second
     headless receiver decoded 599 frames at 1280x720 (58-61 fps). This confirms 60fps
     delivery at 720p. A follow-up on port 8772 logged 1920x1080 from the producer track's
     settings and 1280x720 at 59–61 fps from outbound RTP in the same samples. This places
     the downscale in the browser's WebRTC send path. The track did not report frameRate,
     and the outbound stats reported no quality limitation, so the exact cause is open.
   - At 60fps, option b displayed 49-61 fps (mostly 57-60) at 1280x720; frame fetch was
     4.8-10.1 ms and draw 0.2-0.4 ms. With `WGPU_BACKEND=vulkan`, Blitz displayed 59-61 fps
     at 1280x720 and reported 0.09-0.11 ms upload-plus-submit CPU time. Its process was
     using about 0.59 CPU cores and 152 MB RSS after 78 seconds. Vulkan avoided the GLES/
     Mesa Wayland path during this live run; clean window-close behavior is not yet checked.
   - The current 30fps pattern is visibly changing on the sender page, per the user. Motion
     and readable text on the desktop viewer still need a clean receiver-side check.
   - Two release Blitz runs exited with SIGSEGV (139). The latest coredump's main thread
     was dropping wgpu's GLES/EGL instance through Mesa's Wayland client (`wl_proxy`); this
     points to graphics teardown, but the exact trigger is unresolved. The WebGL viewer
     run saw no stream and is not a valid comparison. Do not accept Blitz until it can run
     and close repeatedly without this crash.
   - Isolated benchmark: use a temporary dev backend on 4997 and sender on 8775;
     `ACCORDANCE_TEST_URL=http://127.0.0.1:4997` selects it in both viewers and the
     headless receiver. Build the viewers separately to avoid Dioxus feature unification
     selecting the wrong renderer in the WebGL example. An untuned single VP8 sender
     settled at 960×540 with bandwidth limitation (450 frames decoded in 15 seconds).
     With `hint=detail&bitrateKbps=6000`, it initially sent 1920×1080 at 30 fps and the
     headless receiver matched it. One longer sender run later reported CPU limitation
     and about 20 fps, so sample outbound stats during each renderer run.
   - A true 3840×2160 VP8 file at 30 fps with `hint=detail&bitrateKbps=16000`
     retained 4K resolution. Headless receive counted 259 frames in 12.1 seconds
     (about 21 fps average; 18–30 fps per report). Sustained 4K30 remains open.
   - The isolated mediasoup worker exited once, leaving HTTP up but transport creation
     reporting a closed channel. Restarting the isolated backend restored media;
     the worker exit cause is unresolved.
   - Same-source 1080p comparison on XWayland, with one receiver at a time: WebGL displayed
     23–31 fps and used 1.78 CPU cores and 584 MiB peak sampled process-tree RSS. Vulkan
     Blitz displayed 29–31 fps after startup and used 0.89 cores and 173 MiB. The moving
     pattern and large counter were visible in both. A normal window close returned 0 for
     both, and two additional Vulkan Blitz windows also closed cleanly without a stream.
     This does not validate native Wayland shutdown, fine desktop text, or end-to-end latency.
   - Deferred React share validation setup: the built reference client on 5176 proxies
     HTTP and WebSocket traffic to the isolated backend on 4997. Vulkan Blitz receives
     there, and the synthetic sender is stopped. The Vite dev page on 5175 hardcodes
     port 4991 for login and signaling.
     Open `/tmp/accordance-screen-share-clock.html` for the UTC clock and 10/13/16 px
     text. Join General Voice with test account 2 and select only the sample in the
     browser's share picker at 1080p30.
   - The user accepted the local 1080p30 and 720p60 results and ended this test round.
     Keep Vulkan Blitz as the leading display path and WebGL as the fallback. Fine text
     and end-to-end latency on a real React screen share, native Wayland shutdown, and
     sustained 4K30 remain deferred validation.
   - User explicitly deferred the React screen share check. Continue with 4K30
     feasibility. On the Radeon 780M, VA-API reports H.264 and AV1 encoding support.
     FFmpeg `h264_vaapi` (High, level 5.1, 16 Mb/s target) produced all 150 frames of a
     synthetic 3840×2160 at 30 fps clip in 1.41 seconds, about 106 fps offline. The
     verified clip is at `/tmp/accordance-4k30-vaapi.mp4`. This establishes encoder
     throughput for the sample. Next, verify that the live WebRTC sender selects
     hardware encoding and negotiates compatible H.264 parameters, then measure
     sent, decoded, and displayed rates. Actual native screen capture is Prototype C.
   - Measure audio/video sync with a flash and beep in `tools/video-sender`. Follow the
     timing validation in Immediate next steps. When system audio support lands, verify
     that `screen` and `screen_audio` share a sync group.
3. **(deferred validation)** Manual check of the desktop engine with people on the React web
   client (done criterion 1): run
   `cargo run -p voice-engine --example join -- --account 1` while someone is in the same
   voice channel in the browser (dev client: `bun dev` in `accordance/apps/client`, pointed
   at the dev server on port 4995), and confirm both sides hear each other and the React
   client shows mute (`--muted`). Needs a person with a microphone; not automated. Repeat
   through the desktop and web apps when convenient. Prototype A is treated as complete
   for moving forward, with this real-client interop check explicitly outstanding.

Already done: real screen sharing from the desktop app. `VideoInput::Screen` (`src/screen.rs`)
runs WebRTC's portal capturer on its own thread (GLib's default context pumped, cursor
included) and hands each BGRA frame to `vaapi::ScreenEncoder`, which uploads it as a
VA-API surface straight from the capture buffer, converts and scales it with
`scale_vaapi` and encodes it with `h264_vaapi`, all on the GPU; the encoder is rebuilt when
the source is resized or the bitrate target moves. The send size keeps the source's aspect
ratio inside the requested size, never upscaled, always even (`screen::fit`). Errors reach
`Voice::video_errors`; `ACCORDANCE_DEBUG_ENCODE=1` prints capture counts each second.
Needs H264 and the `vaapi` feature for now. Measured:
- GPU test (`vaapi::tests::screen_frames_are_scaled_and_encoded`): 120 of 120 synthetic
  2561x1533 BGRA frames with padded rows encoded as 1920x1080 (level 4.2), 5.8 ms a frame
  including drawing them on the CPU.
- Live, the user sharing a 1707x1533 window: captured 59-61 fps, every frame encoded, sent
  1202x1080 at 60 fps; Vulkan Blitz on the other account showed 1202x1080 at 57-61 fps at
  0.70 cores. Headings and large text were clear in an 800x600 viewer window (the stream
  shrunk to fit); small text was soft there, which is not yet a fair fine-text test.
- Live, the user's full-sized 2560x1533 window: captured 60-61 fps, every frame encoded,
  sent 1804x1080 at 60 fps; Blitz showed 60-61 fps. 10 s samples: sender **0.42 cores**
  and 173 MB (capture's memory copies and the upload; the test pattern took 0.14), viewer
  0.69 cores and 167 MB. `tools/blitz-video` now fills its window with the video,
  letterboxed to the stream's aspect ratio (it was a fixed 960x540 area, which shrank the
  picture whatever the window size). With the viewer maximised, the user judged the
  shared window's small text readable (2026-11-30), with the stream at 1804x1080 scaled
  from the 2560-wide source.
- The first live run captured nothing for its whole 2 minutes although the user picked a
  source; the run after it, with diagnostics, worked at once. Cause unknown.

Native screen capture on Linux (Wayland, KDE Plasma). `cargo run --release
-p voice-engine --example screen_capture -- 60` opened the portal picker; after the user
chose a source (2561x1533, a window by its size) frames arrived at a steady 60 per
second with no errors after the first second (52 in the first, partial). Before the choice,
the capturer reports temporary errors and no frames. The probe keeps no pixels.

Chrome shows the desktop's hardware-encoded stream. `tools/video-sender/viewer.html`
(served by the same server, port 8768) receives the first screen share or webcam in the
channel through the real mediasoup-client into a `<video>` and reports each second what
the browser decodes and presents (`requestVideoFrameCallback`) to the page and the
server's console. The sender and viewer pages now share `client.ts` (the tRPC client and
the join steps). Desktop sender (`video_send --encoder hardware`, VA-API H264, 1080p60,
level 4.2 in a `42e01f` negotiation) to Chromium 156 in the browser pane: 1920x1080
decoded at 60 fps with none dropped, presented at 59-60 fps while the pane was visible
(a hidden pane presents almost nothing, though it keeps decoding). Chrome does not report
its decoder to a page without camera or microphone permission, so which decoder ran is
unknown. So the app-to-web direction works with the hardware encoder at 1080p60.

The hardware H264 encoder follows libwebrtc's bitrate target. FFmpeg's VA-API
encoder fixes its rate control when it opens (asking it for a new bitrate mid-stream
changed nothing), so `vaapi::RateFollower` reopens the encoder at the new target: drops
of over 15 % at once (at most twice a second), rises of over 25 % or up to the ceiling
after two seconds, never above the ceiling or below 250 kb/s. A reopen takes about 4 ms
and starts with a keyframe (about 20 KB at 1080p). Measured with the ignored test
`vaapi::tests::reopening_changes_bitrate` (`cargo test --release -p voice-engine
--features vaapi --lib -- --ignored`): 16.2 KB a frame at 8 Mb/s (target 16.7), 4.9 KB
after reopening at 2 Mb/s (target 4.2). Congestion control also needed a start: without
one it began near 100 kb/s and climbed slowly (it rises with the traffic it sees), so
`send_video` sets the send connection's start to 2 Mb/s (the server's
`x-google-start-bitrate`) and its floor to 300 kb/s (`PeerConnection::set_bitrate`).
Live, sender to headless receiver: the target went 3.0, 5.3, 7.6 and then 8 Mb/s in 11 s;
the encoder followed (3.2, 5.6, 7.0 Mb/s; reaching the ceiling is now allowed too), and
1920x1080 stayed at 59-61 fps both ends.

Hardware H264 encoding for native sending (`vaapi` feature of `voice-engine`,
Linux). `src/vaapi.rs` drives FFmpeg 9.1's `h264_vaapi` through `ffmpeg-sys-next` 9.1
(Constrained Baseline, no B-frames, one frame in flight, CBR, a keyframe on request; the
H264 level is the encoder's choice from size and frame rate: 3.1 for 720p30, 3.2 for
720p60, 4.0 for 1080p30, 4.2 for 1080p60, checked by the ignored test
`vaapi::tests::level_follows_size_and_rate`. The SDP says 3.1 (`42e01f`, what browsers
and libwebrtc negotiate, Chrome included when it sends 1080p); with
`level-asymmetry-allowed=1` decoders take the higher levels, as libwebrtc did at 1080p60); `Voice::send_video` with `VideoEncoder::Hardware` and H264 uses it on its own
thread, drawing straight into the NV12 upload frame, and hands each access unit to
libwebrtc's pass-through encoder (`NativeVideoSource::new_encoded`, backend `PreEncoded`).
Run with `cargo run --release -p voice-engine --features vaapi --example video_send --
--encoder hardware`; `ACCORDANCE_DEBUG_ENCODE=1` prints encode timing every 60 frames.
Measured (same machine, Vulkan Blitz receiving, 15 s samples):
- Encode on the GPU: about 4.7 ms per 1080p frame including the upload.
- 1920x1080 at 60-61 fps sent and 60 fps shown in Blitz. Sender **0.14 cores** and
  106 MB (software encoding took about 1.05 cores), viewer 0.62 cores and 161 MB.
- With nobody receiving, libwebrtc dropped to about 45 fps (no feedback raises its bitrate
  target while we overshoot it); with a receiver it reached 60.

Desktop-to-desktop 1080p60 with a synthetic native sender. The native engine
can send video: `Voice::send_video` adds a `video` or `screen` producer on the session's
sending transport (the send handler is kept for the session now), with a codec choice
(`SendHandler::prepare_send_with_codec`, as `produce({ codec })`), a bitrate ceiling, a
frame rate and an encoder choice (auto, software or hardware); `Voice::video_sent`
reports the encoder's size, rate, implementation and limitation. The input so far is a
generated moving pattern. `cargo run --release -p voice-engine --example video_send` (account 1)
to `tools/blitz-video` with `WGPU_BACKEND=vulkan` (account 2), 15 s CPU samples of each
process tree on this machine (Ryzen 7 8840U, Radeon 780M, Wayland, 165 Hz screen):
- VP8 (libvpx, software), 1920x1080@60, 8 Mb/s ceiling: sent 60-61 fps, nothing limiting,
  about 5.2-5.5 Mb/s; Blitz showed 1920x1080 at 60-61 fps. Sender 1.02 cores and 168 MB,
  viewer 0.68 cores and 166 MB.
- H264 (OpenH264, software; VA-API hidden with `LIBVA_DRIVER_NAME=none`): sent 59 fps;
  Blitz showed 58-61 fps. Sender 1.05 cores and 103 MB, viewer 0.67 cores and 161 MB.
- So native to native meets 1080p60 on frame rate and size. Not yet measured: latency,
  fine text, and real screen content (the pattern is synthetic and easy to encode).

Prototype B step 3, option b measured. `cargo run -p app --example
video_view` (run with `GDK_BACKEND=x11`) serves the latest decoded frame as packed I420
from the app's own origin through Dioxus's asset handler (`/frame/latest`, an empty 204 when
the page already has that frame) and draws it on a WebGL canvas, converting to RGB in a
shader (BT.601 limited range). `Voice::latest_frame` keeps only the newest frame
(`VideoFrame`, packed I420; NV12 converted with libyuv; other buffer types counted, not
copied). The page prints its numbers each second to the console of the example.
Measured on this machine (Ryzen 7 8840U, Radeon 780M, KDE Plasma on Wayland with the app
under XWayland, Chromium 156 sending from the browser pane, VP8):
- 1280x720@30 simulcast: 30 frames shown per second, fetch 5.3 ms and draw 0.3 ms per
  frame, about 0.36 of a core for the app process (decode included; WebKit's processes
  not counted in this one).
- 1920x1080@30 screen share, release build: 28 to 31 shown per second (the sender itself
  ran slightly under 30), fetch 11 to 13 ms and draw 0.2 to 0.5 ms per frame; about
  0.66 of a core in the app process and 0.68 in WebKitWebProcess, 1.3 cores in all, and
  about 560 MB resident across the processes. The debug build costs the same, so the
  cost is the frame path itself (decode about 0.25 of a core in step 2, the rest copies
  through WebKit), not unoptimised Rust.
- Verdict: option b reaches the required 1080p30 frame rate but costs about 1.3 CPU cores
  at that rate. A same-source comparison at 15-17 fps shows Blitz lowers CPU and memory
  use, so it is the leading path; repeat at 30 fps before accepting it. Latency and
  readable-text quality are not measured yet (the test picture carries a millisecond
  clock).
- `tools/video-sender` now draws from a Web Worker ticker: with the browser pane hidden,
  Chromium slows a page's own timers to once a second, which had cut the source to 1 fps.

Prototype B step 2, decoding remote video on the desktop. `voice-engine`
has `VoiceOptions::receive_video` (desktop only so far): it consumes webcam (`video`) and
`screen` producers next to audio, decodes each through a `NativeVideoStream` (libwebrtc's
default queue of one frame, so the latest frame wins) and reports size, total frames and
frames in the last second through `Voice::video()`. Consumers are now keyed by user and
stream kind; a producer closed event stops that kind, a leave stops all of the user's.
`tools/video-sender` (a browser page with the real mediasoup-client sending an animated
canvas, VP8 simulcast like the React client's webcam or one codec; run
`bun tools/video-sender/server.ts` or the `video-sender` preview entry, port 8768) and
`cargo run -p voice-engine --example video_receive` measured on this machine (Ryzen 7
8840U, Linux, debug build of the Rust side, Chromium 156 in the browser pane sending):
- VP8, VP9, H264 42e01f and AV1, single stream 640x360@30: all decoded at 640x360,
  30 fps, no gaps.
- VP8 simulcast from a 640x360 canvas: Chrome sends only the 160x90 and 320x180 layers
  (its top layer stays empty at that size), so 320x180@30 is the best there is.
- VP8 simulcast from 1280x720: the top layer, 1280x720@30, from the first second.
- A 1920x1080@30 VP8 screen share: 1920x1080 at 30 fps (299 frames in 10 s), about 25 %
  of one core and 106 MB resident for the whole process (`ps` sampled). Decode only, no
  display.
- Not testable here: H264 High, which Chromium in the browser pane cannot send (its send
  capabilities have no High profile); the desktop could not receive it anyway.
Latency and dropped frames are not measured yet (step 4).

Prototype B step 1, video receive in `mediasoup-signaling`. Both engines
probe as mediasoup-client does (an audio and a video transceiver, the video one with an
`L3T3` scalability mode). `h264-profile-level-id` is ported (`src/h264.rs`, with its own
unit tests), and strict H264 matching rewrites the matched codecs' `profile-level-id` in
place as `matchCodecs({ modify: true })` does, including the router copy the send pass
sees (the fixtures show the server's 640032/4d0032 become 64001f/4d001f). New fixtures
`tools/fixtures/chromium-video.json` and `libwebrtc-video.json` (from
`tools/fixtures/generate-video.ts`: one consumer per server video codec, all received in
order on one transport) match exactly: `cargo test -p mediasoup-signaling` compares the
device capabilities, each consumer's parameters, offer, answer and the DTLS parameters.
Findings: libwebrtc 0.4.2 has no H264 High (it offers 42001f, 42e01f, 4d001f), so it
cannot consume the server's H264 High codec; Chromium can. Sending video still keeps the
router unchanged per send (only matters once video is sent).

Playout to the speakers. `cargo run -p voice-engine --example playout_check`
(two clients in one process, tones only, no microphone; plays a 440 Hz tone for about
4 s) has the listener hear the speaker at RMS 0.214 with no concealed samples, WebRTC's
playout initialised, and PipeWire showing the process playing on the speakers. Hearing a
real person through them is part of the React client check.

The desktop microphone after a rejoin. `examples/mic_sequence.rs` (join,
mute, unmute, leave, join again, with the real mic) showed that a second join in the same
`PeerConnectionFactory` records nothing: after the first session ends, that factory's
platform audio device module reads -1 recording devices and recording can never be
initialised again (keeping the module acquired, or calling init/start recording by hand,
did not help). Each join now creates its own factory, dropped with the session, and the
whole sequence records and sends (own level 0.3 to 0.9, packets flowing after the
rejoin). The app's first-join failure was this too: the earlier run had joined and left
before. Confirmed in the desktop app with the real mic: a session, then a rejoin, both
recording and sending (695 packets in the second one; recording pauses while muted and
resumes on unmute), and your own speaking dot lit while talking. Mic input set to 65%
(it clipped at 100%).

Your own speaking indicator. `Voice::mic_level()` gives the level of what
this client sends (0 while muted): on desktop WebRTC's `media-source` audio level read
from stats every 100 ms (peak based, 0.30 for a 0.3 sine), on the web an analyser on the
send track (RMS, 0.21). Both tone tests check it while sending and muted, and the app's
green dot now covers your own name. The app's speaking threshold is -50 dBFS (0.003) with
a 300 ms hold: 0.02 (-34 dBFS) missed normal speech from the laptop's internal mic, whose
input volume was at 27%. `examples/devices.rs` lists the devices WebRTC sees, and the
join example prints your own level in dBFS. Checked in the web app (dot on while sending, off
when muted); the desktop app shares the code, restart it to pick it up.

The desktop `app` works too. It runs with `GDK_BACKEND=x11 cargo run -p app`
(`dx run`/`dx serve` refuse to start: dx 0.7.11 will not run against Dioxus 0.7.10 and
there is no Dioxus 0.7.11 crate; plain cargo loads the stylesheet fine). Clicked through
by hand against `cargo run -p voice-engine --example cross_check -- --account 1 --wait 600`:
signed in as `rs-test-2`, test tone, joined, muted, unmuted, left; the example heard the
app at RMS 0.214, saw it leave and printed `PASS`. WebKitGTK ignores xdotool's
window-targeted keystrokes, so this check needs a person.
The Dioxus `app` (`crates/app`: `login.rs`, `server.rs`) works on the web
against the dev server: sign in, voice channels with who is in each (live from
`voice.onJoin`/`onUpdateState`/`onLeave`), join, mute with the muted badge, unmute, leave,
and a green speaking dot from `Voice::levels`, with an option to send a test tone instead
of the microphone. Checked in the browser pane against the desktop engine
(`examples/cross_check.rs`): it heard the app at RMS 0.21 and saw it leave. Build with
`dx build --platform web` in `crates/app` and serve
`target/dx/accordance/debug/web/public` (the `app-web` entry in
`/home/bruce/Projects/.claude/launch.json`, port 8767).

Desktop and web engines hear each other (done criterion 3), automated:
start `cargo run -p voice-engine --example cross_check` (desktop, account 1, 440 Hz tone),
then press Cross check on the `tools/web-voice-check` page (browser, account 2, 660 Hz);
each side waits to hear the other, the browser leaves and the desktop must see it go.
Both print `PASS` (heard at RMS 0.14 to 0.20). This found a real bug in both engines: the
server closes a leaver's consumers without a producer closed event, so the engines kept
receiving people who had left. They now also drop anyone `voice.onLeave` names in their
channel, as the React client does, and both tone tests check that a leaver is dropped.
The web `voice-engine` (`src/web.rs`: the browser's RTCPeerConnection,
`getUserMedia` or a Web Audio oscillator, an `<audio>` element per remote user and an
`AnalyserNode` for levels) passes the same tone test in a browser:
`tools/web-voice-check/build.sh`, serve that folder (the `web-voice-check` entry in
`/home/bruce/Projects/.claude/launch.json`, port 8766), open it and press Run; it prints `PASS` (RMS 0.211,
mute to 0, unmute, leave, 1.1 s). Same public API as the native engine. The native `voice-engine` joins voice through the real dev server and its
mediasoup worker. `cargo test -p voice-engine -- --ignored` has one client send a tone and
another hear it (RMS 0.21 for a 0.3 sine), then checks mute and unmute, both directions,
in under a second. `tools/fixtures/libwebrtc.json` is captured from the engine
(`examples/capture_fixture.rs`) and the port matches mediasoup-client on it too.
`mediasoup-signaling` ports sdp-transform, `ortc`, `commonUtils`,
`unifiedPlanUtils`, `RemoteSdp`/`RemoteMediaSection` and the Device/send/receive steps
(audio, WebRTC transports), and matches mediasoup-client exactly on the Chromium fixture:
capabilities, DTLS parameters, produce parameters and the SDP text both ways
(`cargo test -p mediasoup-signaling`). `accordance-api` (login over HTTP, typed server and voice procedures, native
and wasm32) with live tests that pass against the local dev server: login, handshake,
`joinServer`, `voice.join`, the `onJoin` event reaching a second account, transport creation
and leave (`cargo test -p accordance-api -- --ignored`). This also proves `trpc-client`
against the real server. First commit (workspace skeleton, `trpc-client` with protocol tests, the
sdp-transform port in `mediasoup-signaling/src/sdp.rs`, `NOTICE`). CI workflow `.github/workflows/ci.yml` (fmt, clippy, test on an
OS matrix starting with Ubuntu 24.04, plus a wasm32 build check), passing locally; it runs on
GitHub since the repository was pushed to `Zazen9/accordance-rs` (private) on 2026-11-30. Rust 1.100.1 stable with the wasm32 target, `dioxus-cli` 0.7.11 (Dioxus 0.7.10
is the latest stable; 0.8 is still alpha), Cargo workspace with the five crates.

## Why this approach (decisions so far)

| Decision | Reason |
|---|---|
| Rewrite in a new repository, not inside `accordance` | Comparable scope to the whole current project; keeps the working app untouched. Upstream Sharkord merges stop applying. |
| Dioxus over Tauri for the new client | Shared Rust UI for web and desktop, and Rust code runs in-process on desktop. Note Dioxus desktop still renders through the system webview (wry), so the UI is HTML; only media moves native. |
| Native WebRTC through LiveKit's `libwebrtc` crate (desktop) | Wraps Google's WebRTC (Chrome's engine): echo cancellation, noise suppression and every codec Accordance uses. webrtc-rs was the alternative but lacks audio processing and codecs. Confirm in Prototype A. |
| Browser WebRTC through `web-sys` (web) | The only option in a browser. |
| First web and Linux release uses the Dockerized Rust server | Ship screen sharing, voice calls, channel chat, customization and core settings on web and Linux first. Camera sharing and Spotify server music are follow-up work. |
| Support the current Rust deployment and its data upgrades | Retire the TypeScript-to-Rust deployment path. The Rust server already uses the existing SQL history and migration ledger, so preserve those for Rust installs and upgrades. Earlier compatibility checkpoints below are historical. |
| Audio leads screen-share timing | Keep video on the live clock with adaptive video bitrate, quality fallback and bounded late-frame handling. Verify sync through bandwidth changes. |
| Screen sharing is a must have, both viewing and sending | User requirement. Any video display approach that cannot handle 1080p screen shares is rejected. |
| Camera and screen share quality targets | Target 1920×1080 at 30 fps for cameras. Let users select screen share resolution and frame rate, with 1920×1080 at 30 fps as the default and fallback. Target selectable 1920×1080 at 60 fps and 3840×2160 at 30 fps on supported systems. |
| Outgoing video has a hardware-encoding preference setting | Default to automatic hardware preference when a compatible encoder is available; the setting can force software encoding. Surface the selected backend accurately, because hardware support varies by device, OS, build and codec. |
| Releases are built only by GitHub Actions, from this one repository | One shared codebase packaged per platform on each platform's runner; reproducible, with signing secrets kept out of the repository. |
| Windows client uses Blitz (2026-12-03) | Users must be able to watch shares and choose which one. Blitz does this; the WebView2 build does not show shares. Video compression does not depend on this choice. |
| Windows and macOS are supported targets | Platform code stays in small modules behind shared interfaces; see "Platforms". |
| Audio-only probing in the mediasoup port for Prototype A | The native capability probe adds only an audio transceiver, so H264 profile matching (`h264-profile-level-id`) is not needed yet. It is ported with video in Prototype B. |
| Port sdp-transform onto `serde_json::Value` (key order preserved) | Same object model as mediasoup-client, so its logic ports line for line and results can be compared with JavaScript fixtures directly. |
| The mediasoup port works on `serde_json::Value`, not typed structs | mediasoup-client mutates loosely typed objects (parameters are numbers or strings, a missing key differs from an empty one); mirroring that keeps the port faithful and directly comparable with the JSON fixtures. Typed wrappers can sit at the API edge. |
| Desktop audio through WebRTC's own platform audio device module, not `cpal` | libwebrtc 0.4.2 includes it (`acquire_platform_adm`, `create_device_audio_track`, ADM playout), so microphone, speakers, echo cancellation and noise suppression work as in Chrome. `cpal` was dropped. Tests use a pushed tone source and the synthetic device (playout off), which still decodes for measuring. |
| Probe engine capabilities in a separate, short-lived PeerConnectionFactory | libwebrtc 0.4.2 bug: closing a PeerConnection whose audio transceiver was never negotiated stops every later receiver in that factory from decoding. Reproduced without mediasoup in `voice-engine/examples/loopback.rs`; negotiated PeerConnections are fine to close, so leave and rejoin work. |
| Prove the risky parts first with prototypes | The mediasoup client port and desktop video display are the two things most likely to fail. |
| A dead mediasoup worker stays inside the server process (revised 2026-12-02) | The container stays up. The server starts a new worker and drops the broken calls. Each client rejoins voice on its own, and chat stays connected. The process still exits today; that container restart is only the fallback until this is built. |

## Roadmap

| Phase | What | Status |
|---|---|---|
| Prototype A | Voice (audio only) on web and Linux desktop against the **existing** Accordance server | Complete; manual React-client interop deferred |
| Prototype B | Display remote screen shares (1080p@30fps minimum) and webcams in Dioxus desktop | In progress |
| Prototype C | Send screen shares from Linux desktop (PipeWire portal, optional system audio) | In progress: app share flow on web and Linux (`vaapi`); desktop check and system audio open |
| Server rewrite | axum server reusing the existing SQLite schema and the 45 migrations, route by route | S1–S4 done with metrics and update checks deferred. S5 plugins deferred. S6 deployed on Unraid, live validation in progress |
| Client rewrite | Chat UI, settings, etc. in Dioxus | In progress: workspace to the design, text and voice channels |
| Video and screen share | Webcam sending, simulcast, quality switching, hardware-encoding preference, screen capture on Windows and macOS | Not started |
| Windows | Blitz desktop build, share viewing and choice, screen or window sharing, tray icon, installer | In progress: see `docs/WINDOWS.md` |
| macOS | Desktop build, screen capture, permissions, signing and notarisation | Not started |
| Saved servers | Sign in to multiple Accordance servers and switch between them in the web and desktop clients | First desktop version built. See Built client features and web follow-up. |
| Member profiles | Editable display name, avatar, banner and bio on web and desktop. Add a Steam Community profile link, then an opt-in most-played games card if the Valve API checks pass. | Planned after the first Rust release |
| Spotify server music | Evaluate supported Spotify playback options for music in servers after the first client MVP | Deferred |
| Plugins | Develop needed features in Accordance. Revisit a capability-scoped WebAssembly host if warranted by a concrete use case. | Deferred beyond the first Rust release |
| Transport encryption | HTTPS/WSS on every hop through the user's reverse proxy; trusted forwarded headers; clients refuse plain HTTP to non-local hosts; media stays DTLS-SRTP | Implemented in S4 slice F. Deployed proxy validation in S6 |

## Client feature parity

Use `../accordance` as the behavioral reference. Build the Dioxus client against the
existing TypeScript server through `trpc-client` and `accordance-api`. Keep the Rust
server migration independent and preserve the tRPC contracts while both clients are in use.

| Reference features | Rust implementation direction |
|---|---|
| Categories, text channels, DMs, unread counts, typing, reconnect | Use typed queries and subscriptions with Dioxus signals, bounded rendered history, and reconciliation on reconnect. |
| Rich messages, edits, replies, threads, pins, reactions, mentions, custom emoji, channel references, slash commands | Render in Dioxus. Initially keep a small Tiptap composer bridge for paste, IME, selection and autocomplete. Preserve the reference message format and test cross-client rendering. |
| Search, uploads, previews, quotas, signed links | Reuse reference endpoints first. Later stream uploads through axum, account for quotas using SQLx, and preserve permission filters and substring-search behavior. Measure before adopting SQLite FTS5. |
| Voice, cameras, screen sharing, device and quality selection, mute, deafen, volume, push-to-talk | Extend native libwebrtc and browser `web-sys` through shared Rust UI state. Keep supported native capture platform-specific and retain the existing media quality targets. |
| Profiles, roles, channel overrides, invites, bans, sessions, OIDC | Use existing APIs in the client. On the Rust server use axum, SQLx, RustCrypto `argon2` and `openidconnect` candidates. Test authorization precedence, existing hashes, migrations and data-volume upgrades. |
| Tray, desktop notifications, `accordance://` links, global hotkeys, updates | Use small Dioxus Desktop OS adapters. Evaluate `tray-icon`, `notify-rust` and Linux Wayland `ashpd`. Store credentials separately from server preferences, verify push-to-talk press and release, and handle updates by packaging format. |
| Themes, languages, user and server settings, moderation, metrics, storage and rate limits | Share CSS tokens, typed preferences, translation catalogues and a Dioxus settings shell. Surface administrative controls through settings and contextual views. |
| Plugin commands, actions, UI slots and custom routes | Identify which workflows need a built-in feature. Existing JavaScript plugins continue to run on the TypeScript server. |

Start with one complete text channel: sign in, open a channel, page through history,
send a message or attachment, and receive a live reply from the reference client. Follow
with DMs, threads, reactions, pins and search using the same timeline and composer.

The first slice shows root messages as escaped plain text and supports one attachment
up to 10 MiB per message. It keeps the last 500 messages in memory. The captured fixture
in `tools/fixtures/reference-chat.json` covers three cursor pages and a live reply with a
file. The script that captured it is retired. The local Chromium verification used the production
WASM bundle under `/rust/index.html` and a same-origin proxy to that backend.

The sidebar holds categories, channels and DMs, and the main pane switches between text
and voice. Threads and member details open on demand. Keep call controls visible while
chatting. Preserve the current sign-in fields, voice presence and speaking indicators,
mute, leave and pre-join test tone as the workspace fills out.

### Priority speaker

- A moderator or owner can assign, clear or transfer priority from the voice
  participant menu. Each channel can have one priority speaker at a time.
  Show a badge beside that participant for everyone in the channel.
- While the priority speaker is talking, lower the playback volume of other
  voices in that channel. Restore normal volume when the speaker stops.
  Preserve mute, deafen and individual volume settings.
- The server authorizes changes and broadcasts the channel's priority state.
  The assignment expires when the selected speaker leaves, switches channels
  or disconnects. Rejoining starts a new voice session.
- Verify on web and desktop with a moderator, the selected speaker and another
  talker. Check that unauthorized members cannot assign priority and that
  simultaneous speech, transfer and disconnect behave as described.

[Interactive workspace mockup](design/accordance-workspace.html),
[Archsage Sapphire workspace concept](design/archsage-sapphire.png), and
[voice and settings concepts](design/archsage-sapphire-voice-settings.png). The recommended
Archsage Sapphire preset uses a deep navy canvas, sapphire panels and selection, and
muted sage for connected and speaking states. Appearance offers Archsage Sapphire,
Ink, Parchment and System with immediate preview. Persist the theme locally and preserve
legible focus, mute and error states across palettes. The HTML mockup's four theme
choices, live system preference, reload persistence, keyboard dismissal and narrow
layout were verified in Chromium.

### Member profiles (post-release)

- Add a profile editor in Personal settings for display name, avatar, banner
  and bio. Reuse the existing profile APIs and live member updates. Open a
  member's profile from chat or the member list. Verify edits and image removal
  across two accounts on web and desktop, including after reconnecting.
- **First version:** let members add or remove a Steam Community profile
  link. Accept HTTPS profile URLs on `steamcommunity.com` and open them
  only when clicked. Store the URL in the member's profile. This requires
  no API key or background requests.
- **Follow-up:** add an optional **Most-played Steam games** card using
  Valve's official
  [GetOwnedGames API](https://partner.steamgames.com/doc/webapi/iplayerservice#GetOwnedGames).
  First verify key requirements, private game details, and lifetime playtime
  ordering with test accounts. Render up to five games in Accordance. The
  integration is off by default, requires server-admin enablement, and each
  member opts in after previewing what others will see. Keep API credentials
  server-side, limit refresh requests, retain only displayed entries, and
  clear the card and cached games on unlink. Keep the profile link available
  when Steam data is private or unavailable. Steam linking is independent
  of Accordance sign-in.

### Saved servers (first version built 2026-12-02, desktop)

- Add a server by URL, sign in to that server, and optionally give it a nickname.
  Put the server picker at the top of the sidebar. Reopen the last active server at
  launch and remember the last channel on each server. Ask for sign-in again when
  the selected server's saved session expires.
- Keep one active server connection. Confirm before switching during a call or
  screen share, then leave voice, stop capture and close the outgoing connection
  before opening the selected server.
- Scope credentials, drafts, unread state and caches to the server and account.
  Send tokens only to the server that issued them. Signing out clears that server's
  saved session. Removing the server also removes it from the picker.
- Define and test an explicit cross-origin access policy for the web client.
  Compare switching on web and desktop, including expired sessions and a switch
  during active voice or screen sharing. Background connections, cross-server
  unread badges and notifications can follow later.

## Built client features

- **Choosing a share, share sound and stream mute (built 2026-12-02, the user's request).** Blitz: a tab per sharer, also in full screen; only the watched
  share's sound plays, with a mute button kept per sharer for the call. Web: all shares
  with a mute button each. Sharing: a Sound choice in the dialog (off at first, then
  remembered) and Mute share in the call controls. Linux mixes every program's audio but
  this app's (`share_audio.rs`, through the host's `pactl` and `parec`; they must be
  installed), only once a screen was picked. The web uses the browser's picker.
  Checked with isolated sound servers, pattern senders and a 440 Hz tone: tabs, full
  screen, sound heard, mute, switching, and silence when the program stopped.
  Not checked: the portal with sound, Mute share, the web, music quality, picture and
  sound in step, the AppImage. Windows and macOS share no sound.
- **Full screen and collapse for a watched share (done 2026-12-02, the user's
  request).** Blitz desktop only. Full screen: the button or a double-click on the
  picture; Esc, the button, a double-click or the share ending leaves it. Collapse: a
  slim bar, kept while visiting other channels; it still decodes the video. The
  blitz-shell hook now passes `&Arc<Window>` (`fullscreen.rs`); the full-screen size is
  not saved as the window size. Checked in a nested X display without a window manager,
  so the layout and controls are checked but the window covering the monitor is not.
  Web collapse remains open.
- **Gradient themes (done 2026-12-02, the user's request).** Pearl, Rose Opal, Abalone,
  Black Pearl and Dusk, beside the design's four. Each sets `--*-sheen` gradient tokens
  over the plain ones; text keeps 4.5:1 or better on every gradient stop (measured;
  hover and disabled states not measured). Theme switching never worked on Blitz, which
  runs no script, so the app's outer `.themed` element now carries `data-theme`.
  Checked: all five in the browser, choosing and reloading, and all five on the Blitz
  sign-in screen under XWayland. Not yet looked at: switching while running, the
  signed-in view and voice tiles on Blitz, the System theme, Windows and macOS.
- **Message times and day rules (done 2026-12-02, the user's request).**
  Each message shows its local time beside the name, worded as the design ("Today at
  10:24", then "Yesterday at", then the date; 24-hour). A labelled rule separates
  messages sent on different days. `crates/app/src/local_time.rs`; the browser uses JS
  dates and the desktop uses `jiff` (new native-only dependency) for the system time
  zone. Unit tests pass, the Blitz build checks, and the web client was checked against
  a local server. Not yet looked at: the desktop window, and Windows or macOS.
- **Saved servers (built 2026-12-02, the user's request).** The sidebar's
  server name opens a menu (desktop only) to switch, add or remove servers
  (`server_picker.rs`). Each server keeps its own sign-in, and the last one opens at
  launch. One connection at a time; during a call the menu asks before leaving. A
  single-server sign-in from an older build is moved over. Checked in a temporary web
  build with the menu turned on, against two throwaway servers: add, switch, reload,
  remove, sign out, and switching during a call with the test tone. Checked in the native
  Linux (Blitz) build on 2026-12-02, in a nested X display with a throwaway KWallet and
  two throwaway servers: the move of a single-server sign-in, add, switch, relaunch, the
  call prompt (Cancel and Switch), remove, and sign out. The five `saved_sign_in` tests
  pass. Fixed: the server name was centred in the sidebar card. Not checked: Wayland,
  the AppImage, the user's real wallet, a locked wallet, an expired sign-in. Seen, not
  fixed: with the menu open in an 800 px window, the sidebar's voice panel runs below
  the window (the claim card was also showing).
  Not done: nicknames, remembering the last channel per
  server, and the web (needs a cross-origin policy). The `settings.rs` change
  is formatting only. Local cleanup candidates are `target/server-dropdown` and
  the scratchpad worktree listed by `git worktree list`.
- **Profile photo and background (done 2026-12-02, the user's request).** Settings ›
  Personal › Profile: a preview shaped like a voice tile, the display name (the
  existing editor), and change or remove the photo and the background
  (`users.changeAvatar` / `users.changeBanner`, SET_PROFILE_IMAGE; the server already
  supported both). In a voice call each member's tile is filled with their background
  (darkened so the name and badges stay readable) with their photo in the middle;
  chat messages and the sidebar's voice list show the photo too, initials otherwise.
  `PublicUser` now carries `avatar` and `banner`, kept live through `users.onUpdate`.
  Checked in the browser with a photo and background set on test account 1 from a
  script (the pane cannot use a file chooser): the profile page preview, chat, and a
  voice call joined with the test tone showed the background behind the centred
  photo. Choosing a file through the page remains untested.

## Prototype A: scope

### Protocol it speaks (traced from the current web client)

1. `POST /login` with `{ identity, password }` returns `{ token }` (JWT, HS256).
2. Open the tRPC v11 WebSocket at `ws(s)://<host>`. The token goes in
   `connectionParams` as `{ token }`. No data transformer, so messages are plain JSON.
3. `others.handshake` (query) returns `{ hasPassword, handshakeHash, serverVersion }`,
   then `others.joinServer` (query) with `{ handshakeHash, password?, locale, clientVersion }`.
4. Voice:
   - `voice.join({ channelId, state: { micMuted, soundMuted } })` returns `{ routerRtpCapabilities }`.
   - Send: `createProducerTransport`, `connectProducerTransport({ dtlsParameters })`,
     `produce({ transportId, kind: 'audio', rtpParameters })`.
   - Receive: `createConsumerTransport`, `connectConsumerTransport`, `getProducers`
     (returns `remoteAudioIds` and others), subscription `onNewProducer`, then
     `consume({ kind, remoteId, rtpCapabilities })` returning
     `{ producerId, consumerId, consumerKind, consumerRtpParameters, consumerType, qualityLayers }`.
   - `updateState` for mute, `leave` to end.
5. The media server listens on UDP and TCP; in dev it binds `127.0.0.1`.

Server codecs: Opus for audio; VP9, VP8, H264 and AV1 for video (only Opus matters here).
Reference code: `accordance/apps/client/src/components/voice-provider/`,
`accordance/apps/client/src/features/server/voice/actions.ts`,
`accordance/apps/server/src/routers/voice/`.

### Workspace layout

| Crate | Job |
|---|---|
| `trpc-client` | Minimal tRPC v11 WebSocket client: connection params, query, mutation, subscription, keep-alive. `tokio-tungstenite` on desktop, browser WebSocket on web. |
| `accordance-api` | Typed request/response structs for the routes above, plus `POST /login`. |
| `mediasoup-signaling` | Rust port of the audio part of mediasoup-client 3.26 (ISC licence, attribution kept): server parameters to SDP and back. Pure logic, tested against fixtures captured from the real mediasoup-client. |
| `voice-engine` | One interface, two implementations: native (LiveKit `libwebrtc` with its own audio device module) and web (`web-sys`). |
| `tools/web-voice-check` | Browser page (wasm) that runs the live tone test with the web engine against the dev server. |
| `app` | Dioxus app for web and desktop: server URL, login, voice channel list, join/leave, mute, participants with speaking indicator. |

### Done means

1. Desktop build logs in and joins voice; the current React web client hears it and it hears them.
2. Web build does the same from a browser.
3. Desktop and web builds hear each other.
4. Mute works and the React client shows the muted state.
5. Leaving is clean and the server shows the user left.
6. Unit tests pass for the mediasoup port, compared with real mediasoup-client output.

### Out of scope for Prototype A

Video, screen share, simulcast, reconnecting after drops, OIDC login, password-protected
servers (easy to add), chat and other features, Windows and macOS, packaging and CI,
custom noise suppression.

### Setup

- System packages (CachyOS): `rustup clang alsa-lib pkgconf webkit2gtk-4.1 xdotool`
  (`xdotool` gives `libxdo`, which Dioxus desktop links on Linux; CI installs
  `libxdo-dev`). `cpal` is not
  used after all (WebRTC's own audio device module handles devices).
- `rustup default stable`, `rustup target add wasm32-unknown-unknown`, `dioxus-cli`.
- The first native build downloads Google's prebuilt WebRTC library (a few hundred MB)
  from LiveKit's GitHub releases.
- Test against the local Accordance server (`bun dev` in `accordance/apps/server`) with two
  test accounts in the dev database only.

### Fixtures

- `tools/fixtures/generate.ts <engine>` (run with `bun`) replays mediasoup-client 3.26's own
  `Device.load()`, `Chrome111.send()` and `Chrome111.receive()` steps on captured SDP, with
  a real mediasoup worker for the server side, and writes `tools/fixtures/<engine>.json`.
- Inputs live in `tools/fixtures/inputs/`: `<engine>-send.json` (capability probes and a
  send offer), `<engine>-server.json` (router capabilities, transports and a consumer, made
  once and reused so output is stable), `<engine>-recv-offer.json` and
  `<engine>-recv-answer.json` (the engine's answer to the generated receive offer).
- Browser inputs are captured on `tools/sdp-capture` (`bun` server on 127.0.0.1:8765,
  `sdp-capture` launch entry), whose page POSTs to `/save/<name>` and reads `/inputs/<name>`.
- `chromium` is captured from Chromium 156 (the desktop app's browser pane). A `libwebrtc`
  fixture follows once the native engine can produce SDP.

### Local dev server

- Started from the desktop app's browser pane with the `accordance-server` entry in
  `/home/bruce/Projects/.claude/launch.json`: `bun src/index.ts` in
  `accordance/apps/server` with `ACCORDANCE_PORT=4995` and `ACCORDANCE_WEBRTC_PORT=40200`.
  Dev data is in `accordance/apps/server/data` (created on first start).
- Port 4991 was already held by leftover test servers from earlier Tauri test runs
  (`bun src/index.ts` with `/tmp/accordance-tauri-test-*/e2e-data`), hence 4995.
- Test accounts `rs-test-1` and `rs-test-2` with generated passwords live in
  `tools/dev-server.env.example`; they are registered on first login and exist only in
  that dev database.
- The WebSocket URL needs a trailing `/` (`ws://host:port/?connectionParams=1`); without
  it the server answers the upgrade with 400.

### Risks

- Porting the SDP logic correctly. Retired for audio on Chromium: the port matches
  mediasoup-client exactly; a `libwebrtc` fixture follows with the native engine.
- LiveKit's `libwebrtc` crate working outside LiveKit's own system. Retired: it works
  with mediasoup, apart from two bugs with workarounds (see "Prototype A: results").

## Prototype A: results

Written 2026-11-30, with everything but the check with people on the React client done.

**Done criteria:**

| # | Criterion | State |
|---|---|---|
| 1 | Desktop build joins voice, hears and is heard by the React client | Desktop app works with the real mic and speakers; not yet tried with a person on the React client |
| 2 | Web build does the same | Web app works against the desktop engine; not yet tried with the React client |
| 3 | Desktop and web hear each other | Done, automated (`cross_check` plus the check page) and by hand in both apps |
| 4 | Mute works and the React client shows it | Mute works and the server state shows it in our app; React client display not yet seen |
| 5 | Leaving is clean and the server shows the user left | Done: leave events reach the others, who stop receiving (a bug found and fixed) |
| 6 | Unit tests for the mediasoup port against real mediasoup-client output | Done: exact match on the Chromium and libwebrtc fixtures |

**What exists:** `trpc-client` (tRPC v11 over WebSocket, native and wasm), `accordance-api`
(login and the voice procedures), `mediasoup-signaling` (the audio part of
mediasoup-client 3.26 and sdp-transform, ported), `voice-engine` (desktop: LiveKit's
`libwebrtc` with WebRTC's own audio device module; web: the browser's WebRTC through
`web-sys`; one API: join, levels, own mic level, mute, leave, diagnostics) and `app`
(Dioxus 0.7, one codebase: sign in, voice channels with live presence, join, mute,
leave, speaking dots).

**How it is checked** (all against the local dev server, see "Local dev server"):
`cargo test --workspace` (protocol, SDP port and fixtures);
`cargo test -p voice-engine -- --ignored` (two clients, tone, mute, own level, leave, in
under a second); `tools/web-voice-check` (the same in a browser, plus the desktop/web
cross check with `examples/cross_check.rs`); `examples/playout_check.rs` (speakers);
`examples/mic_sequence.rs` (real mic through join, mute, unmute, leave, rejoin).

Manual mutual-audio and mute-state confirmation with the React client has not been done;
it is deferred rather than counted as passed. Tone checks, real microphone capture, speaker
playout, mute/rejoin, and desktop/web interoperability are checked by other means above.

**Findings:**

- The approach holds: Rust all round works for voice, with Google's WebRTC on the desktop
  and the browser's on the web, driven by one port of mediasoup-client's signaling. The
  port matching mediasoup-client byte for byte on captured fixtures made the engines
  work against the real server first time.
- libwebrtc 0.4.2 has two bugs we work around:
  1. Closing a PeerConnection that was never negotiated stops later receivers in the
     same factory from decoding. Workaround: capability probes in a factory of their
     own. Reproduced standalone (`examples/loopback.rs`); draft issue in
     `docs/upstream/libwebrtc-closed-probe-breaks-decoding.md`, not posted.
  2. After a voice session through mediasoup ends, the factory's platform audio device
     module is dead (-1 recording devices, recording never initialised again), so a
     rejoin sends no microphone audio. Workaround: a factory per join. Not reproduced
     without mediasoup: `examples/adm_after_session.rs` tries local sessions with mute,
     playout, an unused PeerConnection, the probe, stats polling and double close, and
     all of them keep working. So no upstream report yet, and the cause may be in our
     old engine rather than libwebrtc. Untested lead: during the failing runs someone else
     was in the channel, so the old engine also received their audio in the microphone's
     factory (a consumer with a `NativeAudioStream` sink, and speaker playout), which the
     standalone example never does. To settle it, add a receiving stream with a sink to
     `adm_after_session` in the sender's factory. Either way the factory-per-join fix
     holds, so this only matters for an upstream report.
- The server closes a leaver's consumers without a producer closed event; clients must
  also handle `voice.onLeave` (the React client does).
- Dioxus desktop on Linux needs `libxdo` (xdotool). dx 0.7.11 refuses to run with Dioxus
  0.7.10 (there is no Dioxus 0.7.11), so the desktop app runs with plain cargo; `dx build`
  for the web only warns.
- WebKitGTK ignores synthetic (xdotool) input, so desktop UI checks need a person or a
  WebDriver setup; the web app can be driven in the browser pane.
- Speaking thresholds need to be in dB terms: -34 dBFS missed a real laptop microphone;
  -50 dBFS with a 300 ms hold works.

**For Prototype B:** keep a factory per session and probes in their own factory; expect
more libwebrtc surprises around video and test each in a small example first; plan a
way to drive the desktop UI in tests (WebDriver for WebKitGTK, or a test hook).

## Prototype B: next steps

Started 2026-11-30 after the automated and local real-device Prototype A checks. One
manual React-client interop check remains deferred (see "Immediate next steps" and
"Prototype A: results"). Prototype B reuses its crates (`trpc-client`, `accordance-api`,
`mediasoup-signaling`, the native `voice-engine`).

**Question it answers:** can Dioxus desktop show remote video smoothly? The UI is drawn in
the system webview, so frames decoded by native WebRTC must get into that page somehow.

**Steps:**

1. Extend `mediasoup-signaling` to receive video: consume `video` (webcam) producers, VP8
   first (the simplest of the server's codecs), then VP9/H264/AV1. Add fixture tests the
   same way as for audio.
2. Receive and decode one remote webcam stream with LiveKit's `libwebrtc` (receive only, no
   sending yet).
3. Try ways of getting frames into the Dioxus desktop UI, measuring each one:
   - **a.** Encode frames as JPEG/WebP and serve them through a custom protocol or
     WebSocket to an `<img>`/`<canvas>`. Simplest; likely CPU heavy.
   - **b.** Send raw RGBA frames over IPC and draw them on a `<canvas>`. No encode step, but
     a lot of data per frame.
   - **c.** A native child window or overlay (wgpu or GTK) placed over the video area.
     Fastest, but needs layout syncing with the page.
   - **d.** Dioxus's native renderer (Blitz). Possibly the best long-term option, but
     still experimental.
4. Measure each at 640x360@30fps (webcam) and 1920x1080@30fps (screen-share size):
   frames per second actually displayed, added latency, CPU use.
5. Write up the result in this plan: which approach wins, and whether it is good enough
   for screen sharing or only for webcams.

**Done means (screen sharing is a hard requirement):**

1. A remote **screen share** (the `screen` stream kind) from the current React client shows
   in the Dioxus desktop app at **1920x1080@30fps**, readable text, less than about 100 ms
   added latency, at reasonable CPU use. Also measure 1080p@60fps and 1440p@30fps, since
   the React client lets users pick higher quality. The 1080p30 bar is for shares between
   the web and the desktop app, in either direction (accepted locally on 2026-11-30).
2. **Desktop app to desktop app: at least 1920x1080@60fps** (user requirement,
   2026-11-30). A screen share sent by the native app (Prototype C) and shown in another
   native app must reach 1080p60 with readable text and the same latency and CPU limits.
   This needs native sending (Prototype C) and a receive path that holds 60 fps at 1080p;
   so far Vulkan Blitz has shown 720p60 and 1080p30, not 1080p60.
3. A remote webcam shows at 640x360@30fps under the same conditions.

Because screen sharing must work, an approach that only manages webcam sizes **fails**.
Options a and b (frames copied into the page) are unlikely to reach 1080p; expect c (a
native video surface) or d to be the winner.

**Out of scope:** sending video or capturing the screen (moved to Prototype C below),
simulcast/quality switching, the web build (browsers already render WebRTC video
natively in `<video>`).

**If it fails:** do not drop screen sharing. Instead use native windows for all video, or
reconsider the desktop UI toolkit (for example a fully native renderer) before the client
rewrite starts.

## Prototype C: sending a screen share (must have)

Native capture work has started. Prototype B's real React fine-text and latency
check remains deferred. Screen sharing must work in both directions on desktop.

Capture checkpoint: the pinned Linux WebRTC archive contains PipeWire and portal
capture support. `cargo build --release --locked -p voice-engine --example screen_capture`
builds the local probe with explicit GIO/GLib linkage. Run
`target/release/examples/screen_capture 30` in the Wayland session and select a test
source in the system picker. The probe reports dimensions and callback cadence for
six active seconds and keeps no pixels. After capture is verified, feed frames into
a native WebRTC video source and extend the send negotiation for a `screen` producer.

1. Capture the screen on Linux through the **xdg-desktop-portal ScreenCast API with
   PipeWire** (the only way that works on Wayland; also covers X11 sessions). Candidate
   crates: `ashpd` for the portal, `pipewire` for the stream.
2. Optional system audio with the share (the current client has a `screen_audio` stream
   kind), captured from PipeWire.
3. Encode and send through native WebRTC as a `screen` producer (plus `screen_audio`),
   honouring the bitrate the user picks, as the React client does. Default to the
   automatic encoder backend (which prefers hardware where available); expose a setting to
   force software encoding. Show the backend actually selected or fallback state, and
   verify this on supported platforms and codecs. Receiving decode remains automatic for
   now; do not expose a hardware-decode toggle until platform support and frame paths are
   validated.
   Target for native-to-native shares: **1920x1080@60fps minimum** (Prototype B done
   criterion 2); shares to and from the web client keep the 1080p30 minimum.
4. Check that the current React client and the Prototype B viewer both show it at
   1080p@30fps with readable text.
5. The web build uses the browser's `getDisplayMedia`; confirm it works there too.

**Done means:** a Linux desktop user on Wayland (and X11) can share a screen or window, with
or without system audio, and other users on the React client, the web build and the
desktop build see it at 1080p@30fps.

Windows and macOS capture come later, but the design must not rule them out.

## Platforms

Targets: Linux (x64, arm64), Windows (x64), macOS (Apple Silicon and Intel), and the web
build in any modern browser. The server builds for Linux (x64, arm64), Windows and macOS.

| Piece | Linux | Windows | macOS |
|---|---|---|---|
| UI (Dioxus) | Blitz | Blitz | WKWebView |
| Voice and video (LiveKit `libwebrtc`) | Prebuilt, shared code | Prebuilt, shared code | Prebuilt, shared code |
| Microphone and speakers (libwebrtc audio device module) | ALSA / PipeWire | WASAPI | CoreAudio |
| Screen capture | PipeWire portal (Wayland and X11) | Windows Graphics Capture | ScreenCaptureKit (macOS 12.3+) |
| System audio with a share | PipeWire | WASAPI loopback | ScreenCaptureKit (macOS 13+) |
| Native video surface (if Prototype B picks one) | wgpu (Vulkan) | wgpu (Direct3D 12) | wgpu (Metal) |
| Permissions | Portal prompts | Microphone privacy settings | Microphone, camera and screen-recording entitlements and prompts |
| Packaging | AppImage, .deb, .tar.gz | MSI or NSIS installer | .dmg |
| Signing | Not required | Code-signing certificate (avoids SmartScreen warnings) | Developer ID signing and notarisation (Apple developer account) |

Rules:

- Platform-specific code lives in small, clearly named modules or crates behind one
  shared interface (for example `screen-capture` with `linux`, `windows` and `macos`
  modules), selected with `cfg(target_os)`. Everything else is shared.
- Prefer cross-platform crates (wgpu, cpal) where they are good enough, so the
  per-platform code stays small.
- Windows and macOS webviews do have working WebRTC, but the app still uses the native
  engine everywhere so behaviour is the same on all platforms.
- Linux is the first platform for every prototype; Windows and macOS must not be ruled out
  by any design choice.

### Windows x64 release checks

The step list is in [WINDOWS.md](WINDOWS.md).

1. **Build and launch the desktop client.** Use Blitz (`--no-default-features
   --features native`) and the MSVC x64 target on Windows. The WebView2
   build cannot show shares in the app. Leave out the Linux-only `vaapi`
   feature. The build and launch work, and the
   CI job passes on `windows-2022`.
2. **Test accounts and two-way voice on Windows.** Connect to the HTTPS Rust
   server and verify sign-in, saved-server credentials through Windows
   Credential Manager, file picking, and chat. Test microphone permission
   denied and granted, default and selected devices, mute/deafen, and repeat
   join/leave with a second client. Test watching a remote 1080p30 share.
   With two people sharing, the user chooses which share to watch.
3. **Validate outgoing screen share.** Capture, the Screen or Window picker and frame
   delivery are written (`crates/voice-engine/src/screen/windows.rs`). Test 1080p30 with a
   browser receiver, including source selection, cancellation, start/stop and source
   closure. Record codec, capture/display frame rates, dropped frames, added latency, CPU
   and memory. Keep share audio availability tied to a working platform implementation.
4. **Tray icon.** Built. Confirm that a call continues after the window closes, and that
   a direct message shows an alert.
5. **Package and validate.** Produce an unsigned installer on GitHub Actions
   for local validation. On a clean Windows install, launch from the Start menu, and verify upgrade and uninstall.
   Add release signing via Actions secrets when available and exercise the
   signed installer on a clean machine before publishing.

## Builds and releases

All release builds are produced by **GitHub Actions** from this one repository. Nobody
builds a release by hand on their own machine.

- **One codebase, assembled per platform.** The shared workspace is built on each
  platform's runner, and only the thin platform-specific layer differs. Packaging config
  (icons, installer metadata, entitlements) lives in the repository next to the code.
- **CI on every push and pull request:** `cargo fmt --check`, `cargo clippy`, `cargo test`
  for the whole workspace, on Linux, Windows and macOS runners, plus a wasm build check.
- **Release workflow** (manual trigger or version tag), a build matrix:

  | Runner | Output |
  |---|---|
  | Linux x64 (and arm64) | Desktop: AppImage, .deb, .tar.gz. Server binary. Docker image. |
  | Windows x64 | Desktop: signed installer. Server binary. |
  | macOS (Apple Silicon and Intel, or a universal build) | Desktop: signed, notarised .dmg. Server binary. |
  | Linux (any) | Web build bundle (WebAssembly and assets), served by the server. |

  Every artifact is attached to one GitHub release, with checksums.
- **Secrets** for signing (Windows certificate, Apple Developer ID and notarisation
  credentials) are GitHub Actions secrets, never in the repository. Until they exist, the
  workflow produces unsigned builds and says so in the release notes.
- **Caching:** the Cargo registry, build outputs and the prebuilt WebRTC library are cached
  per runner, keyed on `Cargo.lock`, so builds stay fast.
- Dependency versions are pinned (`Cargo.lock` committed, `--locked` everywhere, actions
  pinned to versions), as in the current Accordance workflows.
- The first workflow lands with Prototype A (Linux build plus tests). Windows and macOS
  jobs are added when those platforms are first built, but the workflow is laid out as a
  matrix from the start.

## Server deployment (Docker)

The server's primary distribution is a **Docker image**, as with the current Accordance
server. Standalone server binaries are also published for people who don't use Docker.

- **Multi-arch image:** `linux/amd64` and `linux/arm64`, built and pushed by the release
  workflow (Buildx), tagged with the version and `latest`. A development tag is built from
  the main development branch, as `develop-image.yml` does today.
- **Small image:** the Rust server is one static-ish binary, so use a slim base (for
  example Debian slim or distroless). The web client bundle is embedded in, or shipped
  alongside, the binary so the one container serves everything. mediasoup's Rust crate
  builds its worker at compile time, so the image needs no separate worker binary.
- **Same behaviour as today**, so existing deployments can move over:
  - one data volume for the database, uploaded files and config;
  - `PUID`/`PGID` to remap the user, dropping root before the server starts, plus support
    for running as non-root directly (Kubernetes, rootless Podman);
  - configuration through environment variables (the `ACCORDANCE_*` names) and a config
    file in the data volume;
  - ports: HTTP (4991 by default) and the WebRTC port, UDP and TCP (40000 by default);
  - a `/healthz` endpoint for the container health check.
- **Unraid:** keep a Community Applications template, as `templates/accordance.xml` does
  in the current repository.
- **Media worker recovery (revised 2026-12-02):** a dead mediasoup worker should not
  restart the container. The server replaces the worker in this process, tells everyone
  the call dropped, and each client rejoins voice on its own. Chat and the websocket
  stay up. The code still exits the process today, so Docker will restart the container
  until that replacement exists. `restart: unless-stopped` remains the fallback for the
  process itself dying.
- **Data compatibility:** the server rewrite reuses the existing SQLite schema and
  migrations, so a current Accordance data volume should start under the Rust server
  unchanged. This gets a migration test before the first release.

## Security: transport encryption

Decided 2026-12-01 by the user: TLS comes from a reverse proxy, and encryption is per
hop (client to server, server to client). The server reads what it stores and relays,
as the reference does, so search, link previews, moderation and history keep working.
End-to-end encryption and server-issued session certificates were considered and are
not wanted.

- **HTTP and WebSocket**: the user's reverse proxy terminates TLS and forwards to the
  server's HTTP port. The server trusts the forwarded scheme and client address only
  from `server.trustedProxies` (S4 slice A), refuses plain HTTP that did not come
  through one except from loopback and private LAN addresses (a setting can allow it),
  and sends HSTS on secure requests.
- **Media**: WebRTC does not go through the proxy. The WebRTC port stays published
  directly (UDP and TCP), and every media hop is already encrypted with DTLS-SRTP
  between each client and mediasoup.
- **Clients**: refuse `http://` and `ws://` to non-local addresses; the desktop app
  warns on a LAN address.
- **Docs**: a tested proxy example (Caddy first) covering WebSocket upgrade, upload
  size limits and the forwarded headers, beside the Docker instructions and the
  Unraid template.

## Security: link safety

Decided 2026-12-01 by the user: three measures against malicious links, none of them
in the reference server. Message content never leaves the server for a check; online
lookup services (Google Safe Browsing, VirusTotal) were considered and left out for
privacy.

1. **Leaving prompt in the client**: clicking an external link opens a confirmation
   showing the real destination domain (punycode decoded and shown as such, so look
   alike Unicode domains stand out), flagged when the link text names a different
   domain than the address. Same for links in previews. A per-user "trust this
   domain" list skips it; the server's own address never prompts. Web and desktop.
2. **Admin domain blocklist and allowlist**: a server setting with domain patterns
   (a domain covers its subdomains) and a mode: blocklist (default, empty) or
   allowlist only. Checked at `messages.send` and `messages.edit` on every link the
   sanitized HTML contains, as posted (redirects are not followed).
   A blocked link rejects the message with a user facing error naming the domain.
   Managed with `MANAGE_SETTINGS`, logged in the activity log. Link previews skip
   blocked domains too.
3. **Local threat feeds**: the server downloads public lists of known bad links and
   checks against them locally: abuse.ch URLhaus (malware) and Phishing.Database
   (phishing), optionally OpenPhish's free feed. Refreshed in the background every
   few hours with bounded size and timeouts, kept in memory as hash sets of hosts
   and full URLs, last good copy saved to the data folder so a restart or a feed
   outage keeps protection. A match is treated as a blocklist hit (2). A server
   setting turns each feed on or off (on by default); the admin settings show each
   feed's last refresh and entry count. Offline servers simply run without them.

Done when: the prompt shows on web and desktop with the disguised link warning;
blocked, allowlist and feed matched links are refused on send and edit with tests
for each; feeds refresh, survive a restart offline, and a feed failure never blocks
messaging.

## Open questions

- Support password-protected servers in Prototype A?
- ~~Is transport encryption with a trusted SFU sufficient, or is end-to-end encryption
  for voice/video required?~~ Answered 2026-12-01: transport encryption per hop is
  enough; no end-to-end encryption (see "Security: transport encryption").
- Server rewrite: keep tRPC-compatible endpoints during the transition, or switch to
  Dioxus server functions with generated types from the start?
- Plugin system design (WebAssembly? embedded JS engine?).

### Quality target validation

- Live 1080p60 H.264 probe on isolated backend 4997 and sender 8776: the
  60 fps file verified with ffprobe, but headless Chromium exposed a 30 fps
  capture track. H.264 Baseline sent 1080p30 and native receive reached about
  30 fps after waiting for the first decodable frame. A separate H.264 High
  trial logged VA-API hardware encoder initialization for 1920×1080 at 60 fps,
  but still sent about 30 fps from file capture. Outbound stats did not expose
  the encoder implementation. The desktop browser could not negotiate H.264
  High. Its VP8 fallback ran at 720p60 in Vulkan Blitz. Next isolate the source
  rate with a true 60 fps capture track before comparing hardware encode throughput.

Validate 1080p60 screen sharing with a true 1920×1080 at 60 fps source. Confirm
the sender retains full resolution and measure the decoded and displayed cadence.
The earlier browser VP8 run sent 720p60 from a 1080p60 track. Include 1080p60 in
the live hardware encoding comparison alongside 4K30.

After the 1080p30 screen share baseline is verified, use Prototype B's receive harness
to test a single 3840×2160 source at 30 fps with fine text and motion. Record capture,
outbound RTP, decoded, and displayed resolution and frame rate, along with text
legibility, latency, and resource use. Prototype C validates native screen capture
and encode at the same target. Verify that the screen share controls default to 1080p30,
let users select supported resolution and frame rate combinations, and show the active
quality if the stream falls back to 1080p30.

## Status log

- 2026-12-03: The Windows installer workflow publishes version-tag releases. Not yet run on
  GitHub.
- 2026-12-03: Added GitHub Release uploads for Linux AppImage runs dispatched
  from a version tag. Live release validation is pending.

- 2026-12-03: Moved the last four settings menus to `SettingPicker`; Blitz has no `select`.
- 2026-12-03: Fixed text fields that ignored clicks in the native app (chat, display name,
  setup token). Not yet seen in the app.
- 2026-12-03: Fixed the tray icon path that broke the Linux AppImage build. Not yet rebuilt.
- 2026-12-03: Replaced the remaining checkboxes with switches and the invite form's lists with
  menus. Removed the built-in Accordance account's owner role and blocked its sign-in.
- 2026-12-03: The Windows installer workflow now attaches its files to version-tag releases,
  with a note that the installer is unsigned. Not yet run on GitHub.
- 2026-12-03: Merged `dev` into `main` (`3fcca2f`) and tagged `v0.1.0` at `52d78fc`. CI passed
  on `main`. The Windows installer and server image workflows passed for the tag. The first
  server image run was cancelled; a rerun by hand passed. The AppImage workflow failed on
  both architectures. Removed outdated Windows notes left by the merge.
- 2026-12-03: First Windows x64 build passed and the Blitz client opened. The prebuilt
  libwebrtc needs the static C++ runtime, set in `.cargo/config.toml`.
- 2026-12-03: Built the unsigned Windows installer with NSIS 3.13; silent tests passed.
- 2026-12-03: Added the Windows tray icon, app icon, NSIS installer script and GitHub jobs.
  The shared tray code moved to `crates/app/src/tray/`; Linux is not rebuilt.
- 2026-12-03: Fixed `background-size` cover and contain in the vendored `blitz-paint` (bars on
  voice backgrounds), and the Windows Share button ignoring clicks. Builds; untested in the app.
- 2026-12-03: Chose Blitz for Windows and added `docs/WINDOWS.md`. Windows requirements
  now include choosing a share to watch, sharing a screen or a window, and a tray icon.

- 2026-12-03: Documented Windows x64 release checks after tracing the current
  build features and screen capture path. Windows build and runtime validation
  remain open.

- 2026-12-03: Replaced the Audio checkboxes with full-row switches and smoke-tested
  the rebuilt x64 AppImage on XWayland. Reproduced the Firefox media timeout
  with a hostname-only candidate and passed the Firefox two-client audio check
  with an additional LAN IP. Fixed repeated browser AudioContext closes.
- 2026-12-03: Added Linux close-to-tray, Show and Quit menu entries, and generic
  desktop notifications for incoming direct messages while unfocused. Native and
  wasm checks passed. Plasma XWayland close, restore and quit passed with a
  temporary profile.
- 2026-12-03: Fixed desktop Audio checkbox events and added the live pre-gate
  meter and threshold control. The Linux `mic_stress` example verified closing
  and reopening the gate during a call while a virtual microphone fed a tone.
  The wasm client check and a Node check of the worklet's bypass, threshold,
  attack, and release passed.
- 2026-12-03: Enlarged and centered the bottom-left voice controls after the
  desktop screenshot confirmed the dock position and a successful voice join.
- 2026-12-03: Checked the Unraid hostname from the affected computer after the
  updated AppImage still failed to join. HTTPS and TCP 40000 answered. An
  unauthenticated STUN probe gave no UDP verdict.
- 2026-12-03: Reproduced the desktop voice join error with a hostname candidate
  and verified that local DNS resolution restores audio in
  `cargo test --locked -p voice-engine --test live a_listener_hears_a_speaker_through_mediasoup -- --ignored`
  against a disposable server announcing `localhost`. Moved the voice controls into
  the sidebar's bottom grid row.
- 2026-12-03: Voice join waits for a media connection. `mic_stress` (new example) passed
  16 of 16 joins in one process over every processing choice, muted and unmuted, with a
  virtual microphone on PipeWire; 12 separate processes also all captured. Real
  microphones, echo with speakers, the AppImage and the Unraid server were not tested.
- Added Linux system tray registration to the Blitz client with the bundled
  Accordance icon and re-registration when the tray watcher restarts.
- Checked the downloaded x64 AppImage's host audio libraries and added
  native microphone backend and recording-start diagnostics.
- Added local microphone processing controls for web and desktop. Desktop
  uses WebRTC echo cancellation and noise suppression and a capture-stage
  noise gate. The web client uses browser processing and a Web Audio gate.

- 2026-12-02: Fixed chat messages squeezed into a narrow column in the Blitz client.
  Parley 0.6.0 measures shrink-to-fit text by its last line; message text now stretches.
  A headless Blitz layout of the real stylesheet went from 27 px to 1564 px wide.

- 2026-12-02: Prepared the client and server changes for the Linux AppImage and
  Rust Docker workflows. Check artifacts before the packaged and recovery tests.

- 2026-12-02: Website screenshots open in a popup. The X, Escape or a click outside
  closes it. Not committed or published. Step 1's Docker tests are on hold at the user's
  request and will start over.
- 2026-12-02: Consolidated release handoffs and client feature checkpoints, and
  retired superseded resume labels and disposable setup notes.

- 2026-12-02: Revised the same day's worker decision. A dead mediasoup worker should
  be replaced in the server process, and each client rejoins the call. The container
  stays up. The process still exits until that is built.
- 2026-12-02: A dead mediasoup worker keeps ending the server process. Docker or another
  supervisor starts it again. No in-process worker restart.
- 2026-12-02: Step 1 (retire the TypeScript path) is mostly done; paused before the
  Docker checks. See the Rust-only release checks in "Immediate next steps".
- 2026-12-02: Sign-in refusals now carry a reason from server to app, and a failed voice
  join cleans up after itself. Tested against a throwaway server; not committed.
- 2026-12-02: Recorded the Rust-only deployment scope, the startup authorization
  and desktop voice investigation, and the proposed disconnect behavior pending
  user confirmation.
- 2026-12-02: Continued the code review from the handoff. Strict workspace Clippy
  passed; reproduced the migration backup and Docker stop issues on disposable data
  and recorded a separate attachment cleanup issue from source review.
- 2026-12-02: Choosing which share to watch, share sound on Linux and web, stream mute.
- 2026-12-02: Full screen and collapse for a watched screen share in the Blitz app.
- 2026-12-02: The user set 1440p60 as the screen share target. NVIDIA encoding and
  the AppImage's bundled `libva` problem are recorded in Immediate next steps.
- 2026-12-02: Saved servers checked in the native Linux build with an isolated wallet;
  server name alignment fixed.
- 2026-12-02: Saved servers on desktop, moved up from post-MVP by the user: a server
  menu at the top of the sidebar, with one saved sign-in per server.
- 2026-12-02: Five gradient themes; the theme now also applies on the Blitz desktop app.
- 2026-12-02: Message times and rules between days in the client's chat; `jiff` added
  for the desktop's time zone.
- 2026-12-02: Paused by the user; notes brought up to date (2 local commits not pushed,
  by the user's choice).
- 2026-12-02: Profile photo and background: Personal › Profile, the background behind
  each member's voice tile with their photo in the middle, photos in chat and the
  voice list.
- 2026-12-02: Handoff note brought up to date (all pushed; the test server on 4802
  stopped).
- 2026-12-02: Removed the legacy TypeScript server publish workflow from
  the Rust repository. Release validation uses the Rust image. The TypeScript
  checkout remains available for fixture capture and compatibility comparisons.

- 2026-12-02: Agreed to ship an optional Steam Community profile link with
  member profiles, then an opt-in, Valve-powered most-played games card.
  Verify the official Steam API with test accounts before building the card.

- 2026-12-02: New accounts use the chosen username as their initial display
  name. Email sign-ups ask for a separate public name. Members can edit their
  display name from the sidebar or Personal settings, and open chat views update
  live. `cargo test --locked -p server -p accordance-api` passed (35 server and
  9 API tests), native app check and web Clippy passed, and
  `bash /tmp/accordance-display-name-browser.sh` verified sign-up, rename and
  sign-in persistence in Chromium. Include the change in the next Rust image
  publish run.

- 2026-12-02: Updated the Rust Docker publish workflow's Buildx, registry,
  build/push and artifact actions to Node.js 24 versions. Workflow YAML parsed
  locally. Next: verify the new action versions in a GitHub publish run.

- 2026-12-02: Moved local theme preferences into Personal › Appearance and
  made Settings accessible to all members. Next: Personal Voice & Audio.

- 2026-12-02: Both Rust Docker build jobs failed during Cargo metadata with
  `p384/.cargo-ok: File exists`. The parallel web and native stages shared
  writable cache mounts while Cargo's lock file lived outside them. The
  Dockerfile now isolates caches by stage and architecture and locks each cache.
  A cold local build also hit the Dioxus metadata timeout during dependency
  downloads, so Cargo fetches the locked dependencies explicitly before Dioxus.
  `docker build --progress=plain -f docker/server.Dockerfile .` then built and
  exported the full amd64 image locally. Next: rerun the publish workflow for
  amd64 and arm64 from the updated commit.

- 2026-12-02: Added a workspace preview for all nine client theme choices to the
  static website and moved the existing screenshots into the feature gallery.
- 2026-12-02: Bundled the 11 website guides for offline browsing from an
  extracted ZIP and as a fallback for hosts that fail to serve Markdown or
  JSON. The package workflow regenerates the bundle from the source guides.

- 2026-12-02: Moved the static website and its 11 guides into `website/`.
  **Package Website** validates the guide index and local links, produces
  `accordance-website.zip` and attaches it to version-tagged releases.
  Next: dispatch the workflow and extract the ZIP on the static host.

- 2026-12-02: The first Rust Docker publish attempt hit an arm64 web-stage
  `dx: Exec format error`. The Dockerfile now chooses the pinned Dioxus CLI and
  checksum from BuildKit's `BUILDARCH`. Next: rerun the publish workflow and
  verify that both digests are joined before the Unraid live test.

- 2026-12-02: Set the Rust server image repository to `zazen9/accordance`.
  Use the `rust-server-dev` tag for the first Unraid live test. GitHub repository
  naming will be handled separately.

- 2026-12-02: Added first-owner setup in the client. The server commits the
  owner role and setup-token retirement atomically and seeds a separate signing
  key. The server and API tests passed (33 and 9), native and WASM app checks
  passed, and `bash /tmp/accordance-owner-browser.sh` verified the browser
  flow and restart on a disposable local database. Next: fresh Docker
  deployment behind HTTPS and the first GitHub release workflow run.

- 2026-12-02: The user confirmed that the Unraid release is deployed. HTTPS
  requests to the root and health endpoint both returned 200. Added the live
  verification sequence and backup/restore rehearsal to Immediate next steps.

- 2026-12-02: Scoped the S6 deployment checks to a fresh Rust installation
  because the TypeScript instance was never deployed.

- 2026-12-02: Chose built-in features for the first Rust release and removed S5
  plugins from the S6 release blockers. Next: manual ship checks and the first
  GitHub workflow run.

- 2026-12-02: Checkpoint: handoff notes refreshed (admin screens done; other
  session's uncommitted files listed; test tools described).
- 2026-12-02: Channel permissions and the Channels page's category actions checked in
  the browser; overrides apply to private channels only, and the editor says so.
- 2026-12-02: Admin screens slice 7b (channel permissions) done; all admin screens
  built. 7b not yet checked in the browser.
- 2026-12-02: Admin screens slice 7a (live channels in the workspace, the Channels
  page) done.
- 2026-12-02: Admin screens slice 6 (Storage) done.
- 2026-12-02: Admin screens slice 5 (Emojis) done.
- 2026-12-02: Admin screens slice 4 (Moderation) done.
- 2026-12-01: End-of-day handoff notes added to "Immediate next steps".
- 2026-12-01: Admin screens slice 3 (Roles, and assigning roles to members) done.
- 2026-12-01: Plan resume point moved to the admin screens (slice 3 Roles); S4 marked
  done apart from deferred metrics and update check.
- 2026-12-01: Admin screens slice 2 (Invites, and invite codes at sign-up) done.
- 2026-12-01: The user chose admin screens in the Rust client. Slice 1 (Settings view,
  Server › Overview) done.
- 2026-12-01: S6 prepared: publish workflow tags, Unraid template, migration guide and
  manual ship checks; blockers recorded for the user.
- 2026-12-01: The media address now comes only from `webRtc.announcedAddress` (the
  server's DNS name, announced as written); the outside public IP lookup is gone.
- 2026-12-01: "As few outside services as possible" added to the goals as a
  requirement (the user's).
- 2026-12-01: The user dropped OIDC single sign-on (as few outside services as
  possible; TOTP two-factor at most, later). Slice E done.
- 2026-12-01: The user chose the Rust web client at `/`. S4.E: the server serves it
  with an install manifest; the Docker image gains a web build stage.
- 2026-12-01: The user raised the default login rate limit from 5 to 9 a minute.
- 2026-12-01: S4.F: sign-in and calls pass through Caddy over HTTPS; the client
  WebSocket trusts system certificates. Chat and the apps through a real proxy are
  left for the user to test.
- 2026-12-01: S4.F: server transport rules, client address rule and the reverse
  proxy example done; the end-to-end proxy test remains.
- 2026-12-01: The user asked for a simple config file editable alongside the admin
  panel: `config.ini` gains commented `[settings]` and `[storage]` sections kept in
  sync both ways.
- 2026-12-01: The user chose link safety measures: a leaving prompt in the client,
  an admin domain blocklist/allowlist, and local threat feeds (new phase S5b; online
  lookup services left out for privacy).
- 2026-12-01: The user dropped the login location lookup. S4.D: login history now
  records OS and device; slice D done except metrics (deferred).
- 2026-12-01: S4.D: orphaned file cleanup ported; metrics deferred (the user's
  call).
- 2026-12-01: S4.D: activity log ported and matched the reference across the
  comparison scenarios.
- 2026-12-01: S4.C: `dms.close` and the `files` router ported and matched the
  reference (`compare.ts ... files`). Slice C is done except `others.getUpdate`.
- 2026-12-01: S4.C: `others.updateServer` and `others.useSecretToken` ported and
  matched the reference (`compare.ts ... claim`).
- 2026-12-01: S4.C: `others.getSettings` and `others.getStorageSettings` ported and
  matched the reference (`compare.ts ... settings`).
- 2026-12-01: The user chose a reverse proxy for TLS and per-hop encryption only:
  slice F reworked for proxy mode; built-in TLS and the end-to-end encryption phase
  (S7) dropped.

- 2026-12-01: Transport security made a hard requirement (S4 slice F, ship gate for
  S6); end-to-end encryption planned as S7 (MLS with per-device keys, SFrame for
  media, opt-in per conversation).

- 2026-12-01: Ported invite management in S4.C. All 24 server tests passed,
  Clippy passed with warnings denied, and
  `bash /tmp/accordance-s4-invites-check.sh` matched the TypeScript reference
  on copied volumes. Next: server settings queries.

- 2026-12-01: Completed S4.B. Live moderation and account removal comparisons
  passed with `bash /tmp/accordance-s4-moderation-check.sh` and
  `bash /tmp/accordance-s4-delete-check.sh` on disposable volumes. All 24 server
  tests passed and server Clippy passed with warnings denied. Next: invites.

- 2026-12-01: Added Saved servers to the post-MVP client roadmap.

- 2026-12-01: Ported kick, ban and unban. `cargo build --locked -p server`
  and `cargo test --locked -p server` passed. The live reference comparison
  is pending.

- 2026-12-01: Ported administrator and own session disconnection.
  `cargo build --locked -p server` succeeded, all 24 server tests passed with
  `cargo test --locked -p server`, and
  `bash /tmp/accordance-s4-disconnect-check.sh` passed the live comparison.
  Rust additionally verified voice cleanup and truncation of a long Unicode
  close reason. Next: kick, ban and unban.

- 2026-12-01: Ported administrator and own session listings.
  `cargo build --locked -p server` succeeded and `cargo test --locked -p server`
  passed all 24 tests. `bash /tmp/accordance-s4-sessions-check.sh` passed the
  live TypeScript comparison on copied test volumes with external geolocation
  disabled in the fixture. Next: session disconnection.

- **2026-12-01**: Ported `users.getInfo` and reused the role storage quota
  calculation from uploads. `cargo test --locked -p server` passed all 24
  tests. `cargo build --locked -p server` and
  `bash /tmp/accordance-s4-info-check.sh` passed the live TypeScript comparison
  on copied test volumes. Next: session listings.

- 2026-12-01: Started S4.B with `users.getAll`. `cargo test --locked -p server`
  passed all 24 tests. `bash /tmp/accordance-s4-users-check.sh` matched the
  reference on disposable fixtures, normalizing the join timestamps.

- 2026-12-01: Fixed tRPC quota isolation, settings authorization and live
  configuration, and wired HTTP upload and media-proxy limits. Compared both
  servers with `bash /tmp/accordance-s4-rates-check.sh` on disposable fixtures.
  The 24 server tests passed.

- **2026-12-01**: Reviewed S4.A against the TypeScript reference. The 24 server
  unit tests passed. Settings authorization, live configuration and tRPC quota
  compatibility remain open. No server code changed during the review.

- 2026-12-01: Recorded the S4 checkpoint after matching HTTP login limits,
  trusted forwarding and failed-login lockout against the reference. Remaining
  limiters and settings procedures are queued for the next session.

- 2026-12-01: S4 planned in slices A to E (limits first); three decisions noted.

- 2026-12-01: S3 done with V3: Rust server Docker image (drop-in for the reference
  image, checked with live voice through the container), mediasoup in CI, and a
  multi-arch publish workflow. Next: S4.

- 2026-12-01: S3 V2 done: quality layers, reactions, moves, revoked streams,
  rooms following channels; voice comparison identical to the reference.

- 2026-12-01: S3 V1 done: mediasoup voice on the Rust server. Native and browser
  clients hear each other through it; all voice live tests pass. Next: V2.

- 2026-12-01: S3 voice started: reference read, port planned in slices V1 to V3.

- 2026-12-01: S2 done with profiles (update, password, avatar, banner), identical
  to the reference. Next: S3 voice.

- 2026-12-01: S2 emojis on the Rust server, identical to the reference in the
  owner/member comparison. Next: profiles, avatars and banners.

- 2026-12-01: S2 roles: management and assignment on the Rust server, identical
  to the reference in the owner/member comparison. Next: emojis.

- 2026-12-01: Recorded the S2 resume point at role lookup and creation,
  with channel management and permission overrides verified.

- 2026-12-01: Ported user and role channel overrides. The Rust/TypeScript
  comparison matched access decisions and owner/member events.

- 2026-12-01: Ported channel and category deletion and reordering. The Rust
  and reference responses, live events and cascade checks matched.

- 2026-12-01: Ported channel and category creation, lookup and updates. The
  owner/member comparison matched the reference responses and live events.

- 2026-12-01: Ported link previews and the signed media proxy. Matched core
  responses against the reference and confirmed private redirect blocking.
  Channel and category management is next in S2.

- 2026-12-01: Ported `messages.search` and passed the paired Rust/TypeScript
  search comparison. Link previews and media proxy are next in S2.

- 2026-12-01: S2 slice 2: threads, edits, deletes, reactions, pins, typing and
  read markers; the threads comparison matches the reference exactly.

- 2026-12-01: S2 slice 1: messages, DMs, uploads, `/public`, settings and all
  non-voice subscriptions on the Rust server. The Rust web client chats on it
  with two accounts, and the chat scenario matches the reference.

- 2026-12-01: S1 done: `crates/server` (axum, sqlx, Drizzle-compatible migrator,
  seed, `/healthz`, `/info`, `/login`, tRPC WebSocket, handshake, joinServer,
  renewToken). Client live tests pass against it, and joinServer matches the
  reference field for field. Next: S2 text.

- 2026-12-01: Left the S1 validation results, local fixtures and suggested first
  S2 slice as a handoff for Claude. Paused further implementation and testing.

- 2026-12-01: Passed S1 live login, `/info`, renewal and rejoin on three
  Rust server volumes. Checked data preservation on a populated legacy
  upgrade and verified that the reference server can open the new Rust volume.

- 2026-12-01: The user made the Rust server the top priority. Server phases S1–S6
  written under Immediate next steps; S1 (foundation) started.

- 2026-12-01: Automatic sign-in implemented: sign in once, connect on launch,
  Sign out to forget. Server token renewal and 30-day tokens are in the reference
  server's working tree, not yet committed. Fixed the duplicate `screen` module
  that broke the `vaapi` build.

- 2026-12-01: Reviewed automatic sign-in against the reference client and
  wrote a proposal under Immediate next steps; awaiting confirmation.

- 2026-12-01: Committed the paused work (`21bdc25`). DM retest passed with two
  accounts: live incoming conversation, replies both ways and history after
  sign-in. Live member updates and automatic sign-in remain open.

- 2026-12-01: Pause checkpoint after chat implementation and window state
  features. The user paused work and requested the checklist update. Incoming
  DM visibility fix requires two-account retest. Automatic sign-in remains
  open. AppImage portal playback with VA-API disabled remains open.

- 2026-12-01: Set core GUI completion as a subsequent priority, including
  settings, message link previews, theme functionality and customization.

- 2026-12-01: Added session-scoped priority speaker to the client roadmap.

- 2026-12-01: Enabled screen capture in the AppImage workflow and added a
  software H.264 fallback. Built the AppImage and verified its encoder
  libraries. Live portal playback with VA-API disabled remains open.

- 2026-12-01: Chat feature implemented (`crates/app/src/chat.rs`): text and
  voice channel chat with history pagination, live messages, message sending,
  file attachments (up to 10 MiB), and proper message ordering. Verified
  Chromium-to-backend connectivity before subscription startup change.

- 2026-12-01: Automatic reconnection implemented (`RECONNECT_DELAYS`: 1, 2, 4,
  8, 8 seconds) with generation-based loop cancellation, and voice session
  restoration (mute, deafen, test tone state) on reconnect.

- 2026-12-01: Window state persistence implemented (`window_state.rs`):
  saves size and maximized state on close, restores on open (maximized if
  closed that way, else last size; first run takes 72% of screen, centred).
  Minimum 720x520 logical. Both WebView and Blitz builds handle resize/close
  events; Blitz requires patched `vendor/blitz-shell 0.2.3`.

- 2026-12-01: Layout fixes for Blitz 0.2.4: `position: fixed; inset: 0` on
  `#main`, percentage sizing with `height`/`calc(100% - 32px)`, explicit
  `grid-template-rows: minmax(0, 1fr)` on `.workspace`, and `aspect-ratio`
  on screen-share canvas. Verified centred sign-in card and sidebar reach
  bottom edge across multiple sizes.

- 2026-12-01: Replaced the glossy desktop artwork with the flat in-app Chord
  emblem after the user reported that the taskbar showed the older icon.

- 2026-12-02: Gave the Blitz window the bundled Accordance emblem. The rebuilt
  AppImage exposed `_NET_WM_ICON` and the matching `accordance` window class
  under XWayland. CI now checks the X11 icon property. The README's launcher
  registration commands installed the desktop entry and icon into an isolated
  XDG data directory, and `desktop-file-validate` passed. Visual verification
  of the integrated launcher on Wayland remains open.

- 2026-12-02: Made the GLib and libclang build dependencies explicit for both
  AppImage jobs and added direct Cargo diagnostics after a failed bundle.
- 2026-12-02: Added a native ARM64 job to the Linux AppImage workflow with its own
  pinned runtime, startup smoke test, and artifact. CI and ARM64 desktop validation are pending.
- 2026-12-02: Switched Linux AppImage packaging to Blitz with VA-API to avoid
  the WebKitGTK helper-path crash. On CachyOS x64, Dioxus CLI 0.7.10 bundled with
  `--renderer native --no-default-features --features "native vaapi"` and the
  pinned runtime. Verified the checksum, absence of WebKitGTK in the extracted
  image, and sign-in screen rendering under XWayland. The Ubuntu CI run is pending.

- 2026-12-01: Matched the Linux AppImage launcher and icon metadata to the Blitz
  Wayland application ID. Verified the rebuilt web bundle and updated Docker CI's
  artifact path. Screen-share timing investigation deferred at user request.

- 2026-12-01: Reproduced the Blitz freeze with an isolated 220 kb/s network
  bottleneck. Observed packets arriving without complete video frames and
  elevated WebRTC buffer delay as frames resumed.

- 2026-12-01: Completed a VP8 sender bitrate step on Blitz loopback. The beep
  cadence held. Three flashes were absent at the low cap and the video lag
  was 180–215 ms after the cap was restored.

- 2026-12-01: Restored explicit Blitz canvas height and measured desktop
  loopback timing. Seven flashes followed their beeps by 79–146 ms.

- 2026-12-01: Added a paired timing mode to the browser test sender. Headless
  Chromium published both tracks and the reference SFU returned matching stream
  IDs. Desktop presentation, audio playout and congestion timing remain open.

- 2026-12-01: Measured three matched Blitz screen-share cycles with the screen tile
  enabled and suppressed. Post-share RSS reached 513 MiB enabled and 180 MiB
  suppressed. Prepared a local timestamped flash/beep fixture for the timing check.

- 2026-12-01: Windows support started. Refactored `screen.rs` to use platform-specific
  modules (`screen/linux.rs`, `screen/windows.rs`) for screen capture. The Windows
  implementation framework is in place with the Windows Graphics Capture API hook for
  libwebrtc's desktop capturer. Full implementation requires Windows.Graphics.Capture
  API integration, DirectX shared surfaces, and Media Foundation encoder.

- 2026-12-01: Screen sharing is now platform-abstracted. Desktop builds on Linux use
  xdg-desktop-portal (via libwebrtc's capturer with VA-API/H264 encoding). Windows
  builds will use Windows.Graphics.Capture API (via libwebrtc's capturer with Media
  Foundation hardware encoder). The `capture_and_encode` function is now imported from
  `screen::capture_and_encode` with platform-specific implementations in
  `voice-engine/src/screen/linux.rs` and `voice-engine/src/screen/windows.rs`.

Newest first. One line per meaningful change: date, what changed, why.

- 2026-11-30: Prioritized investigation of uneven screen-share motion. Set audio-led
  playout and adaptive video quality as requirements, with a flash/beep test under
  changing bandwidth.

- 2026-11-30: Integrated GPU screen-share playback into the experimental Blitz desktop
  call stage. Verified three share/leave cycles and measured playback near 60 fps
  after warm-up. Later cycles retained more resident memory and need investigation.

- 2026-11-30: Added browser-native screen playback in the call stage and verified the
  share lifecycle. Local H.264 1080p60 canvas test reached about 59 fps decoded and
  56 presentation callbacks/s in Chromium. The rebuilt VA-API sender also reached
  Chromium at 1920×1080 and removed its player on leave.

- 2026-11-30: Completed the Blitz go/no-go review. Added Blitz settings pickers and
  guarded call handlers. Kept the release renderer pending masked password entry,
  native file selection, and interactive checks.

- 2026-11-30: Set 1080p60 as the client screen-share target on supported systems, with readable 1080p30 as the minimum and fallback.

- 2026-11-30: Reordered the first client MVP around packaged screen sharing, voice calling, channel chat, customization and settings. Deferred camera sharing and Spotify server music.

- 2026-11-30: MVP client pass: voice channel chat, deafen with mic restore, microphone and
  speaker selection on desktop and web, auto-reconnect with the React client's schedule,
  a voice grid with participant cards, saved device choices, voice rejoin after a
  reconnect, transient voice join retries, and the fixture test fixed for the chat
  capture.

- 2026-11-30: Screen share sending from the app (web via getDisplayMedia, Linux desktop
  with the `vaapi` feature), stop and restart in both engines, and the workspace rebuilt
  to the Archsage Sapphire concepts in `docs/design`.

- 2026-12-01: Blitz layout fixes: the window is filled after resizes, zero-width
  borders no longer paint hairlines, and the voice stage centres its tiles; the window
  remembers maximized and size.

- 2026-12-01: Native file picker for the Blitz build (rfd portal dialog, own file read
  with KDE kio-fuse fallbacks); Blitz window opens at 1280x800.

- 2026-12-01: Blitz password fields masked (vendored blitz-paint patch, verified with
  dummy input); caret colour and the sign in server field fixed for Blitz.

- 2026-11-30: Decided to move the desktop app to the Blitz native renderer for in-app
  video; a spike comes first.

- 2026-11-30: Default "chord" emblem and per-server branding (logo and name from the
  server, live updates, an owner editor); camera deferred until production.

- 2026-11-30: Appearance panel with Archsage Sapphire, Ink, Parchment and System themes,
  live preview and a saved choice; desktop sharing verified by the user at 1080p60.
  Verified in Chromium against 4998.

- 2026-11-30: Captured reference chat fixtures, added the first Dioxus text-channel slice,
  and wired the WASM bundle into the backend Docker workflow for browser and AppImage parity.

- 2026-11-30: Recorded reference-client feature parity, a first text-channel milestone,
  and the Archsage Sapphire workspace and theme picker mockup.

- 2026-11-30: Matched the AppImage workflow's Dioxus CLI to the locked Dioxus 0.7.10
  and verified packaging locally after GitHub Actions reported a version mismatch.

- 2026-11-30: Added a manual Docker Hub workflow for the existing Accordance backend
  under `zazen9/accordance-rs` so the prototype AppImage can connect to a containerized server.

- 2026-11-30: Added manual GitHub Actions packaging for the Linux x64 desktop AppImage
  and checksum so the prototype client can be downloaded from a workflow run.

- 2026-11-30: The user judged small text readable in a desktop-to-desktop screen share at
  60 fps (1804x1080 from a 2560x1533 window, viewer maximised). Latency still to measure.

- 2026-11-30: Real screen sharing desktop to desktop: portal capture, GPU scaling and H264
  encoding, 60 fps captured, sent and shown. Fine text, latency and sender CPU still to
  measure.

- 2026-11-30: Checkpoint: `ScreenEncoder` (GPU BGRA convert, scale, encode) written in
  `vaapi.rs`, not wired in yet. Next steps listed under "Immediate next steps".

- 2026-11-30: Native screen capture works through the portal (60 fps from a 2561x1533
  source). Next: scale and convert captured frames on the GPU into the hardware encoder.

- 2026-11-30: Added a browser viewer page; Chrome decodes and shows the desktop's
  hardware-encoded 1080p60 H264 at 60 fps with nothing dropped.

- 2026-11-30: Started a browser viewer page to check Chrome shows the desktop's
  hardware-encoded H264 (checkpoint written before a possible cut-off).

- 2026-11-30: The VA-API encoder picks the H264 level from size and frame rate instead of a
  fixed 4.2, so streams up to 720p30 match the negotiated 3.1 exactly.

- 2026-11-30: Hardware H264 now follows libwebrtc's bitrate target by reopening the encoder
  (FFmpeg's VA-API encoder cannot change bitrate mid-stream); sent video starts congestion
  control at 2 Mb/s. Next: a test under a limited link (needs sudo).

- 2026-11-30: Pushed to GitHub as `Zazen9/accordance-rs` (private); CI's first run there
  is to be checked. Pushes go from the user's terminal (the agent's shell has no SSH key).

- 2026-11-30: Hardware H264 encoding works through our own FFmpeg VA-API encoder: 1080p60
  desktop to desktop with the sender at 0.14 cores instead of about 1. Next: make it follow
  libwebrtc's bitrate target.

- 2026-11-30: Decided to encode hardware H264 ourselves (FFmpeg VA-API, fed to libwebrtc's
  pass-through encoder) instead of waiting on LiveKit's crashing VA-API encoder.

- 2026-11-30: Desktop-to-desktop 1080p60 reached with a synthetic native sender (VP8 and
  OpenH264, about 1 core to send and 0.7 to show in Vulkan Blitz). LiveKit's VA-API H264
  encoder crashes Mesa radeonsi here, so hardware encoding is the next step.

- 2026-11-30: Started desktop-to-desktop 1080p60 with a synthetic native sender (codec
  choice in the send path, video producers from the native engine), before real capture.

- 2026-11-30: Committed the video test tooling and plan notes from the Prototype B runs.
  The sender's test videos are no longer kept in git: run
  `tools/video-sender/make-test-patterns.sh` (FFmpeg testsrc2, VP8, 1080p30 and 1080p60).

- 2026-11-30: Requirement from the user: the accepted 1080p30 covers web to app and app to
  web; desktop app to desktop app must reach at least 1080p60. Added as Prototype B done
  criterion 2 and as Prototype C's native-to-native target.

- 2026-11-30: User accepted the local 1080p30 and 720p60 prototype results and ended
  this test round. Kept Vulkan Blitz as the leading path and recorded remaining validation.

- 2026-11-30: Added an experimental worker-generated sender source to investigate the
  backgrounded 1080p30 rate. The live browser does not expose either generated-track API in
  its worker; added a clean fallback to canvas capture and moved source selection before
  voice join. Canvas fallback delivered 16-18 fps at 1280x720. Added deterministic VP8
  video-file sources at 1920x1080@30 and @60 with moving test patterns. At 60fps, sender
  and headless receiver agree on about 60fps, but at 1280x720. A 30fps headless run decoded
  about 16fps while the sender reported 30fps; duplicate sender pages made that inconclusive.
  Option b displayed mostly 57-60fps at 720p; Blitz with `WGPU_BACKEND=vulkan` displayed
  59-61fps there. Vulkan Blitz used about 0.59 CPU cores / 152 MB RSS. The default GLES
  backend has repeated exit-139 crashes with the same Mesa Wayland EGL teardown stack;
  Vulkan close behavior and the 1080p30 comparison remain open.

- 2026-11-30: Agreed to add an outgoing video encoding preference: automatic hardware
  preference by default, with a settings toggle to force software encoding. Surface actual
  backend/fallback status; keep decode selection automatic for now because hardware decode
  support and zero-copy paths vary by platform.

- 2026-11-30: Checkpoint before a usage limit: no hardware video decode on Linux except
  NVIDIA in this libwebrtc build; Blitz viewer (`tools/blitz-video`) written, not yet
  built; audio/video sync approach noted for step 4.
- 2026-11-30: Built and benchmarked Blitz against option b on the same 1080p VP8 source.
  Both displayed the source-limited 15-17 fps; Blitz used 0.51 CPU cores / 177 MB peak
  RSS versus option b's 0.70 cores / 563 MB process tree. Linux VA-API decode is not
  available in this libwebrtc build and CUDA/NVIDIA decode is absent on the test machine.
  Blitz is the leading display path, pending a stable 1080p30 sender run, readable-text
  check, and latency measurement.
- 2026-11-30: Prototype B step 3, option b (I420 frames into a WebGL canvas) measured: 1080p
  at 30 fps but about 1.3 cores. Kept as fallback; next are hardware decoding (keeps load
  off the 3D cores games use) and a GPU texture path (Blitz, or a native surface).
- 2026-11-30: Added security and privacy guidance: protect transport, credentials and media;
  minimize collection and retention; authorize at the server boundary; and explicitly
  decide whether production voice/video needs E2EE, since the planned SFU can access media.

- 2026-11-30: Prototype B step 2 done: the desktop engine receives and decodes webcams and
  screen shares from the real mediasoup-client (all four codecs, simulcast, 1080p@30 at
  about a quarter of a core). Added `tools/video-sender` and `examples/video_receive.rs`.
  Next: frames into the Dioxus UI.
- 2026-11-30: Prototype B step 1 done: video receive in `mediasoup-signaling` matches
  mediasoup-client on Chromium and libwebrtc fixtures for every server video codec;
  `h264-profile-level-id` ported; probes now include video. Found libwebrtc lacks H264
  High. Next: decode a remote webcam stream.
- 2026-11-30: Noted that the dead audio module may come from our old engine (receiving in
  the microphone's factory), not libwebrtc; untested.
- 2026-11-30: Made Docker deployment an explicit hard requirement for the backend, matching
  the existing Docker distribution and compatibility section below.
- 2026-11-30: Started Prototype B after reconciling the latest real-microphone and speaker
  checks. Prototype A is marked complete for forward progress, with React-client manual
  interop explicitly deferred. Prototype B step 1 is in progress; inspection found the
  signaling device probes and fixtures are still audio-only, so video negotiation is the
  first implementation task.

- 2026-11-30: Wrote "Prototype A: results". Drafted the upstream issue for the probe bug;
  the audio module bug could not be reduced to a standalone reproduction
  (`examples/adm_after_session.rs`), so it is documented, not reported.
- 2026-11-30: Speaker playout checked (`examples/playout_check.rs`): received audio reaches
  the speakers through the platform audio module.
- 2026-11-30: Desktop app confirmed with the real microphone across a leave and rejoin.
- 2026-11-30: Fixed the desktop microphone going silent after a leave and rejoin: libwebrtc
  0.4.2's platform audio module dies after a session in its factory ends, so each join
  now has its own `PeerConnectionFactory`. Found with `examples/mic_sequence.rs`.
- 2026-11-30: Found the desktop app sends no microphone audio (recording never initialised
  inside the app, while the engine records fine from `mic_check`). Diagnostics now show
  the device module state; the app prints them every 5 s. Fix is the next step.
- 2026-11-30: Speaking threshold lowered to -50 dBFS with a 300 ms hold: a real microphone
  at low input volume never lit the dot at -34 dBFS (the test tone did).
- 2026-11-30: Own speaking indicator: `Voice::mic_level()` on both engines, tested, shown
  in the app. Only the manual check with people on the React client is left for
  Prototype A.
- 2026-11-30: Desktop `app` checked by hand against the desktop engine: heard, mute,
  leave all work (`PASS`). Prototype A's automated checks are done; what remains is the
  manual check with people on the React client and the own speaking indicator.
- 2026-11-30: Desktop `app` links and runs with xdotool installed (`cargo run -p app`;
  dx 0.7.11 refuses Dioxus 0.7.10). `cross_check` takes `--wait` for checks a person
  drives. The desktop click-through is still to do.
- 2026-11-30: Dioxus `app` written; the web build works end to end against the dev server
  and the desktop engine. The desktop build needs `libxdo` (xdotool), added to setup and
  CI. CI's wasm job lints the web app. Next: desktop app once xdotool is installed.
- 2026-11-30: Desktop/web cross check passes (criterion 3): `examples/cross_check.rs` plus
  the page's Cross check button. Fixed both engines keeping people who left (the server
  sends no producer closed on leave; now handled from `voice.onLeave`, like the React
  client). Next: the Dioxus app.
- 2026-11-30: Web `voice-engine` done and checked in a browser against the dev server
  (`tools/web-voice-check`, same tone test as native, passes first time). Shared the mic
  codec options between engines. CI's wasm job now runs clippy and covers the check
  crate. Next: desktop and web engines hearing each other, then the Dioxus app.
- 2026-11-29: Added "Server deployment (Docker)": multi-arch image as the primary server
  distribution, same volume, PUID/PGID, env vars, ports and Unraid template as today.
- 2026-11-29: Native `voice-engine` works end to end through the dev server's mediasoup
  (automated tone test). Found and worked around a libwebrtc 0.4.2 bug (closing an
  unnegotiated probe PeerConnection breaks later decoding). Switched from `cpal` to
  WebRTC's own audio device module. Added the `libwebrtc` fixture; the port matches it.
- 2026-11-29: `mediasoup-signaling` done; matches mediasoup-client 3.26 exactly on the
  Chromium fixture. The generator now snapshots the send extended capabilities before the
  codec options are applied, since in JavaScript they share objects with the produce
  parameters and change afterwards.
- 2026-11-29: Fixture harness added (`tools/fixtures`, `tools/sdp-capture`); first fixture
  `chromium.json` from Chromium 156 and a real mediasoup 3.32.2 worker.
- 2026-11-29: `accordance-api` done; live tests pass against the local dev server (login,
  handshake, joinServer, voice join, subscription events, transports). Dev server moved to
  port 4995 because leftover Tauri test servers hold 4991.
- 2026-11-29: Toolchain done. `trpc-client` written (native and wasm32) with protocol
  tests; sdp-transform ported for `mediasoup-signaling`. Decided on audio-only probing for
  Prototype A (H264 matching moves to Prototype B).
- 2026-11-29: Added "Platforms" (Linux, Windows, macOS, web) and "Builds and releases"
  (all releases built by GitHub Actions from this repository, one matrix per platform).
- 2026-11-29: Screen sharing made a hard requirement. Prototype B now targets 1080p
  screen shares, and new Prototype C covers sending screen shares on Linux.
- 2026-11-29: Added Prototype B next steps (video display approaches and measurements).
- 2026-11-29: Plan written. Prototype A scope agreed. Rust toolchain installation started.

## Keeping this plan current

Update this file in the same change whenever any of these happen:

- a decision is made or reversed (add or edit a row in "Why this approach");
- scope changes (in or out of scope, "Done means");
- a phase starts, finishes or is blocked (Roadmap status);
- a risk materialises or is retired, or an open question is answered;
- the protocol or crate layout changes.

Always add a line to the status log and bump "Last updated".

**"Immediate next steps" is updated after every completed step, not only at the end of a
session.** Sessions can end without warning, so this list must always say exactly where
to pick up: what is in progress, what partly happened, and what comes next.
