# Bugbot notes

**Date:** 2026-12-04
**Scope:** `linux` at `272c611` compared with `main`. These are parked suggestions. Nothing here is a task, a requirement, or a change to scope. `docs/PLAN.md` stays the source of truth. The same defects are already open in `CLEANUP.md`.

Attachment-session auth (session cookie, DM and channel checks, legacy signed-URL rejection, token-version invalidation) matched the intended design. The notes below are the five findings from that pass.

## Quota eviction can admit an upload that does not fit

**High.** `crates/server/src/files.rs` (`storage_limits`, overflow `delete`)

With `storageOverflowAction` set to `delete`, the function deletes oldest message attachments until `freed >= exceed_by`, then returns `Ok` even when nothing was freed or the freed bytes are still short. `save_file` then stores the new file, so the server can pass its configured quota.

**Medium, same function.** Those deletes go through `remove_file`, which commits its own `DELETE` and unlinks the disk file outside the transaction that later inserts the new row. Two uploads can read the same `server_used`, delete overlapping candidates, and both pass the check before either insert lands.

Run the check, the deletes, and the new `files` insert in one `BEGIN IMMEDIATE` transaction. `pool.begin()` is deferred, so it does not take the write lock before the `SUM`. Pass that transaction into `save_file` and insert the new row on it.

Before deleting anything, sum the candidate sizes. If that sum is below `exceed_by`, roll back and return `Server storage limit exceeded.` Delete only enough rows to cover `exceed_by`, and count `RETURNING size` from rows that actually deleted. If `freed` is still short, roll back and return the same error. That covers an empty candidate list and a delete that frees nothing.

Record each deleted name in `account_file_deletions` inside the transaction. `jobs.rs` already drains that table. Unlink after commit. Keep the per-user quota check in the same transaction.

If the insert fails, the rollback restores the evicted rows and their bytes are still on disk. A crash after commit leaves names for the existing cleanup job.

## Screen-share stop is not retryable

**High.** `crates/voice-engine/src/web.rs` (`stop_screen`)

`stop_screen` takes `sending.screen` and stops the local tracks before `stop_sending` and `close_producer` finish. If renegotiation or the server close fails, a later stop finds no screen and returns `Ok` while the SFU can still have an active screen producer.

Leave `sending.screen` in place until both producer closes succeed, and return the error so a second `stop_video` can resume.

`stop_send` closes the media section before the offer is applied, and a second `close_media_section` on that mid fails. Record progress on `SentScreen`:

- Leave `audio_sent` set until that leg’s `stop_sending` and `close_producer(ScreenAudio)` have both succeeded, then clear it.
- Add a `video_detached` flag, set only after the video `stop_sending` succeeds. A retry with that flag skips renegotiation and calls `close_producer(Screen)` again.
- `take()` the screen and stop the capture tracks only after `close_producer(Screen)` returns `Ok`.

Make `close_media_section` succeed when that mid is already closed, so a retry after a failed `setLocalDescription` or `setRemoteDescription` can continue. Add a test that fails `close_producer` once, calls `stop_video` again, and checks that the producer is closed and the local tracks stop only on the successful call.

## Login follows redirects

**High.** `crates/accordance-api/src/http.rs` (`post_json`)

Native login uses `reqwest::Client::new().post(...)`, which follows redirects. The WASM `post_json` does not set `RequestRedirect::Error`. Credential-bearing login responses can follow redirects. Uploads already refuse them (`Policy::none()` and `RequestRedirect::Error`).

Use the upload policy on both login clients. Build the native client with `reqwest::redirect::Policy::none()`. On WASM, call `.redirect(web_sys::RequestRedirect::Error)` on the request builder before `.json(body)`. In `read_answer`, treat any `3xx` as `LoginError::Unexpected` before parsing the body, so a redirect page is not read as a token or a field error.

## Sign-in hides a failed attachment session

**Medium.** `crates/app/src/main.rs` (the `signed_in` spawn)

On WASM sign-in, `attachment_browser_session(true)` errors are ignored. A failed `/attachment-session` exchange leaves the HttpOnly cookies unset, so inline previews and range requests return 401 until the user opens a preview. The preview path in `crates/app/src/chat.rs` exchanges the cookie again and can recover. Sign-in currently gives no warning.

`notice` is a signal, so set it from the existing spawn when the exchange fails:

```rust
if let Err(error) = session.attachment_browser_session(true).await {
    notice.set(Some(format!(
        "Signed in, but file previews are unavailable: {error}"
    )));
}
```

Retry once on `LoginError::Network` before setting that notice. Leave the preview’s own exchange in place.

Sign-out uses the same `let _ =` on `attachment_browser_session(false)`. Surface that failure too. A failed cookie delete leaves the browser session in place after sign-out.
