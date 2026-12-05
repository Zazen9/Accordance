# Accordance cleanup

Open defects, most severe first per area. High items block a release.
Remove an item once fixed and linked from the plan's status log. Line links
as of `f427faf`.

## Release and recovery

- [ ] **Medium — Shut down cleanly on `SIGTERM`.** The
  [entrypoint](docker/entrypoint.sh#L31) runs the server as PID 1, and
  [the server](crates/server/src/main.rs#L93) waits only for Ctrl-C, so a
  container stop ends with exit 137. Handle `SIGTERM` on Unix and verify
  shutdown with active HTTP and WebSocket clients.

- [ ] **Medium — Verify updates against an independently signed manifest.**
  The [updater](crates/app/src/update.rs) currently downloads the installer
  and checksum from the same release. Keep the signing key offline and embed
  its public key in each client. Sign a manifest that binds the version and
  platform asset names to their SHA-256 digests. Once the trusted key ships
  through a verified installation or bootstrap release, require a valid
  signature and matching digest before automatic installation. Plan recovery
  and key rotation before enforcement.

## Sign-in and connections

- [ ] **Medium — Report a failed attachment session at sign-in.** On WASM,
  [sign-in](crates/app/src/main.rs#L411) ignores
  `attachment_browser_session(true)` errors, so previews and range requests
  return 401 until the user opens a preview. Retry once on
  `LoginError::Network`, then set `notice` ("Signed in, but file previews are
  unavailable"). Surface the sign-out call's failure too
  ([line 576](crates/app/src/main.rs#L576)): a failed cookie delete leaves the
  browser session in place.

## Attachments and settings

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
- [ ] **Medium — Bound Linux share-audio helpers.** `pactl` and `parec` have
  no subprocess deadlines, and `parec --version` ignores its exit status.
  Document the host requirements.

## Low

- [ ] **Measure permission queries during subscription fanout.**
  [Topic delivery](crates/server/src/trpc/routes.rs) rechecks channel access
  for each matching subscriber. Measure query volume and delivery latency
  before changing this path. If a cache is warranted, verify that role,
  membership and channel access changes invalidate it promptly, including
  permissions revoked during a live subscription.

- [ ] [The tRPC crate docs](crates/trpc-client/src/lib.rs#L4) link to the
  private `protocol` module. Use plain code text.
