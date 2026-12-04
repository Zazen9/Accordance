# Accordance cleanup

Open defects, most severe first per area. High items block a release.
Remove an item once fixed and linked from the plan's status log. Line links
as of `f427faf`.

## Release and recovery

- [ ] **High — Make pre-upgrade backups reliable.** The
  [migrator](crates/server/src/db/migrate.rs#L126) accepts a matching
  snapshot filename without checking its contents. A review saw all 45
  migrations run with a zero-byte file as the only snapshot, and a valid one
  can be stale if the old server took writes between attempts. Write a fresh
  snapshot for each attempt, verify it, and publish it atomically before
  migrating. Test an interrupted backup and a restore before retrying.
- [ ] **Medium — Shut down cleanly on `SIGTERM`.** The
  [entrypoint](docker/entrypoint.sh#L31) runs the server as PID 1, and
  [the server](crates/server/src/main.rs#L93) waits only for Ctrl-C, so a
  container stop ends with exit 137. Handle `SIGTERM` on Unix and verify
  shutdown with active HTTP and WebSocket clients.

## Sign-in and connections

- [ ] **High — Reject redirects on credential-bearing login requests.**
  [`post_json`](crates/accordance-api/src/http.rs#L231) follows redirects on
  both targets, though uploads already refuse them. Build the native client
  with `reqwest::redirect::Policy::none()`, call
  `.redirect(web_sys::RequestRedirect::Error)` on WASM before `.json(body)`,
  and treat any `3xx` as `LoginError::Unexpected` in `read_answer`. Validate
  server addresses as parsed URLs.
- [ ] **High — Bound WebSocket work and make client closure atomic.** Add
  deadlines for requests, cap per-connection work and
  [outgoing queues](crates/server/src/trpc/mod.rs#L129), and register pending
  [calls and subscriptions](crates/trpc-client/src/lib.rs#L143) under the
  same lock that marks the connection closed. The sign-in deadline (60 s) is
  done.
- [ ] **Medium — Report a failed attachment session at sign-in.** On WASM,
  [sign-in](crates/app/src/main.rs#L411) ignores
  `attachment_browser_session(true)` errors, so previews and range requests
  return 401 until the user opens a preview. Retry once on
  `LoginError::Network`, then set `notice` ("Signed in, but file previews are
  unavailable"). Surface the sign-out call's failure too
  ([line 576](crates/app/src/main.rs#L576)): a failed cookie delete leaves the
  browser session in place.

## Attachments and settings

- [ ] **High — Make quota eviction and attachment saves consistent.** With
  `storageOverflowAction = delete`,
  [quota admission](crates/server/src/files.rs#L527) deletes the oldest
  attachments until it has freed enough, then admits the upload even if it
  freed too little or nothing. Two uploads can also both pass against the same
  usage. Run the check, deletes and new `files` insert in one
  `BEGIN IMMEDIATE` transaction passed into `save_file`. Sum candidate sizes
  first and refuse if they cannot cover the excess. Count freed bytes from
  `RETURNING size`. Record deleted names in `account_file_deletions` and
  unlink after commit. Keep the per-user check in the same transaction.
- [ ] **Medium — Reconcile disk bytes with attachment records.**
  [Saving](crates/server/src/files.rs#L485) moves bytes before inserting the
  row, [deleting](crates/server/src/files.rs#L635) drops the row before
  unlinking and only logs failures, and [cleanup](crates/server/src/jobs.rs#L28)
  sees only database rows. Make failed saves and deletes recoverable across
  restarts.
- [ ] **Medium — Keep `config.ini` and the database in sync.**
  [The settings mutation](crates/server/src/trpc/procedures.rs#L773) commits
  before taking the file lock, and [the mirror](crates/server/src/settings_file.rs#L177)
  treats a failed read as an empty file and writes the live path directly.
  Serialize the updates, tell a missing file from a failed read, and replace
  the file atomically.
- [ ] **Medium — Implement or hide image recompression.**
  [Settings](crates/app/src/settings.rs#L2010) offers it, but
  [the server](crates/server/src/files.rs#L454) stores the original.

## Voice and sharing

- [ ] **High — Windows microphone goes fuzzy, then cuts out.** Reported
  2026-12-04 on the Windows app: sent audio worked for about a second,
  sounded fuzzy, then stopped. Not reproduced. The voice diagnostics
  (`server.rs`, every 5 s) go to stderr, which the release build has no
  console for. Collect them by redirecting stderr, and note the
  device, noise gate, echo cancellation and voice isolation settings.
- [ ] **High — Make screen-share stop retryable.**
  [`stop_screen`](crates/voice-engine/src/web.rs) takes `sending.screen` and
  stops local tracks before `stop_sending` and `close_producer` finish, so a
  failure leaves the SFU producer open and a second stop finds nothing. Keep
  `audio_sent` until that leg's producer is closed, add a `video_detached`
  flag so a retry skips renegotiation, and take the screen only after
  `close_producer(Screen)` succeeds. Let `close_media_section` succeed on an
  already-closed mid. Test a `close_producer` failure followed by a second
  `stop_video`.
- [ ] **Medium — Bound Linux share-audio helpers.** `pactl` and `parec` have
  no subprocess deadlines, and `parec --version` ignores its exit status.
  Document the host requirements.

## Low

- [ ] [The tRPC crate docs](crates/trpc-client/src/lib.rs#L4) link to the
  private `protocol` module. Use plain code text.
