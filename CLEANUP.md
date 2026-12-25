# Accordance cleanup

Open defects, most severe first per area. High items block a release.
Remove an item once fixed and linked from the plan's status log. Line links
as of `f427faf`.

## Release and recovery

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
- [ ] **Medium — Implement or hide image recompression.**
  [Settings](crates/app/src/settings.rs#L2840) now explains that
  [the Rust server](crates/server/src/files.rs#L487) stores the original.
  Keep compatibility with servers that support these settings.

## Voice and sharing

- [ ] **Windows microphone audio quality.** The operator reports the
  dropout resolved on v0.2.0. Confirm how the microphone sounds to a
  second listener and record the device and audio settings.
- [ ] **Low — Echo after platform playout is turned off and on.** Reopening the
  speakers gives about 3 s of echo
  ([record](docs/PLAN-NOTES.md#echo-in-every-call)).

## Low

- [ ] **Measure permission queries during subscription fanout.**
  [Topic delivery](crates/server/src/trpc/routes.rs) rechecks channel access
  for each matching subscriber. Measure query volume and delivery latency
  before changing this path. If a cache is warranted, verify that role,
  membership and channel access changes invalidate it promptly, including
  permissions revoked during a live subscription.

- [ ] [The tRPC crate docs](crates/trpc-client/src/lib.rs#L4) link to the
  private `protocol` module. Use plain code text.
