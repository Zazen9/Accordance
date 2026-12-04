# Accordance cleanup

Open findings from the review of commit `2268163` and follow-ups carried over from the earlier working-tree review. Unticked findings are still open.

## Release and recovery

- [ ] **High — Make pre-upgrade backups reliable.** The [migrator](crates/server/src/db/migrate.rs#L126) accepts a matching filename without checking its contents. The earlier review observed all 45 migrations running with a zero-byte file as the only snapshot. A valid snapshot can also be stale if the old server accepted writes between upgrade attempts. Write a fresh snapshot for each attempt, verify it, and publish it atomically before migrating. Test an interrupted backup and restore the replacement before retrying.
- [ ] **Medium — Shut down cleanly on `SIGTERM`.** The [Docker entrypoint](docker/entrypoint.sh#L31) runs the server as PID 1, but [the server](crates/server/src/main.rs#L90) listens only for Ctrl-C. The earlier local container check ended with exit 137. Handle `SIGTERM` on Unix and verify shutdown with active HTTP and WebSocket clients.
- [ ] **Medium — Cover both volumes in the recovery instructions.** [The Docker guide](website/docs/clients/docker.md) now covers the data and uploads volumes together. Rehearse sign-in, history, attachment downloads, upgrade, and rollback on a disposable instance.

## Sign-in and connections

- [x] **High — Distinguish a rejected token from a temporary outage.** Fixed 2026-12-02. [Record](docs/PLAN-NOTES.md#account-deletion-and-startup-refusal).
- [ ] **High — Reject redirects on credential-bearing login requests.** Both [desktop](crates/accordance-api/src/http.rs#L100) and [browser](crates/accordance-api/src/http.rs#L230) login use default redirect handling. Use explicit redirect rejection, as uploads already do, and validate server addresses using parsed URLs.
- [ ] **High — Bound WebSocket work and make client closure atomic.** Add deadlines for connection parameters and requests, cap per-connection work and [outgoing queues](crates/server/src/trpc/mod.rs#L129), and register pending [calls and subscriptions](crates/trpc-client/src/lib.rs#L143) under the same lock used to mark the connection closed.

## Attachments and settings

- [ ] **High — Make quota checks and attachment saves consistent.** [Quota admission](crates/server/src/files.rs#L527) can delete older attachments and still admit an upload that does not fit. Concurrent saves can make decisions against the same remaining space. Check recoverable space before deleting anything, coordinate admission with persistence, and test zero or insufficient candidates and simultaneous saves.
- [ ] **Medium — Reconcile disk bytes with attachment records.** [Saving](crates/server/src/files.rs#L485) moves bytes before inserting the row; [deleting](crates/server/src/files.rs#L635) drops the row before unlinking and only logs unlink failures. [Cleanup](crates/server/src/jobs.rs#L28) only sees database rows. Make failed saves and deletes recoverable across restarts and account for retained bytes.
- [ ] **Medium — Keep `config.ini` and the database in sync.** [The settings mutation](crates/server/src/trpc/procedures.rs#L773) commits before taking the file-side lock. [The mirror](crates/server/src/settings_file.rs#L177) treats read failures as an empty file and writes directly to the live path. Serialize the updates, distinguish a missing file from a failed read, and replace the file atomically.
- [ ] **Medium — Implement or hide image recompression.** [Settings](crates/app/src/settings.rs#L2010) exposes the option, but [the server](crates/server/src/files.rs#L454) stores the original. Implement bounded recompression or mark it unavailable.

## Voice and client parity

- [x] **High — Clean up after a failed desktop voice join.** Fixed 2026-12-02. [Record](docs/PLAN-NOTES.md#voice-connectivity-evidence).
- [ ] **High — Make screen-share stop retryable.** The committed [browser path](crates/voice-engine/src/web.rs) takes local screen state before renegotiation, so a failure skips the server close and a second stop has nothing to retry. In the earlier working-tree review, both engines also recorded audio as sent before `produce` succeeded, and browser audio cleanup could skip video teardown. Test refusal, stop, and restart in one call.
- [ ] **Medium — Bound and verify Linux share-audio capture.** The earlier working-tree review found that `pactl` and `parec` have no subprocess deadlines and that `parec --version` ignores its exit status. Check both commands, document host requirements, and verify real capture, mute, stop, and restart in the AppImage on PulseAudio and PipeWire.
- [ ] **Medium — Align release checks with supported clients.** [The deployment checklist](docs/PLAN.md#deployed-server-and-client-validation) includes chat edits, reactions, and search that the Rust client does not expose. Separate server API checks from UI checks. Windows screen capture remains a stub; macOS desktop capture is unverified.
- [ ] **Low — Fix the public tRPC Rustdoc link.** [The crate docs](crates/trpc-client/src/lib.rs#L4) link to a private module. Use plain code text or a public link.
- [ ] **Low — Format `ProfilePage`.** `cargo fmt --all --check` flagged its signature in [settings.rs](crates/app/src/settings.rs).

## Validation checkpoint

On `2268163`, a disposable SQLite snapshot preserved fixture history and attachment metadata, passed integrity and foreign-key checks, and upgraded the restored copy from migration 44 to 45. This exercised the committed SQL, not the Rust migrator. Website packaging and entrypoint shell syntax also passed.

The earlier working-tree review recorded passing workspace Clippy and tests, WASM checks, and targeted browser and synthetic voice checks. Full recovery through the running server, fresh Docker and AppImage builds, public HTTPS/WSS and Unraid runtime behavior, real capture, Windows/macOS/ARM64, and TypeScript compatibility remain unverified.
