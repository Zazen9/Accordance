Archived 2026-12-04 from `SUGGESTIONS.md`. Not maintained; may be wrong. Open questions moved to `docs/PLAN.md`.

# Suggestions from a read-only review

**Date:** 2026-12-02
**Scope:** the tree as it stood that day, including uncommitted work. No project code was changed to produce this file.

## Read this first

**These are suggestions only. They are not directions.**

Nothing in this file is a task, a requirement, an acceptance criterion, or a change to scope. It does not update `docs/PLAN.md`, and it does not replace `CLEANUP.md`. The plan remains the source of truth for what the project is doing. `CLEANUP.md` remains the list of concrete defects from the earlier review. This file is a separate set of ideas you can keep, ignore, or delete.

If a suggestion conflicts with a decision already recorded in the plan (no end-to-end encryption, no third-party services unless you ask for them, Docker as the server distribution, 1080p30 as the minimum screen share, 1440p60 as the newer target), the plan wins.

## What this looked at

The plan, `CLEANUP.md`, the crate layout, the server database and voice setup, the chat and sign-in UI, the Linux screen-share path, the Windows capture module, CI, and the website plan. It did not run the app, the server, or the test suite, and it did not re-check the defects already written in `CLEANUP.md`.

## What already looks sound

These are observations, offered so the suggestions below sit next to what is working.

- The server is a real port of the product: SQLite in WAL mode, foreign keys on after migration, a bounded activity-log queue, permission checks on the procedures sampled, and voice that refuses to guess a public address when `webRtc.announcedAddress` is empty.
- The desktop and web clients share one UI, with native WebRTC on desktop and the browser's WebRTC on the web. That split matches the hard requirement.
- Sign-in already distinguishes a rejected token from a temporary failure in the uncommitted work, and a failed voice join is written to clean itself up. Reconnect puts the user back in the same voice channel when that channel still exists.
- Screen share on Linux already prefers hardware encode, keeps the newest decoded frame, and the plan already says to measure 1440p60 before moving frames onto the GPU.
- Saved servers, themes, profile images, message times, and share mute are far enough along that more features can sit on them.

## Conversation features the server already speaks

The Rust client still renders channel history as escaped plain text (`crates/app/src/chat.rs`). It subscribes to new messages, caps the timeline at 500, and offers one attachment up to 10 MiB. The server already implements edits, deletes, reactions, pins, threads, search, typing, mentions, custom emoji, and unread deltas. A person using the older client, or a second account, can change a message and this app will keep showing the old text until the channel is opened again.

Possible order, if you want the app to catch up to the server it already ships:

1. **Live updates for the messages already on screen.** Subscribe to message updates and deletes, and to reaction changes, and patch the row in place. This is the smallest change that stops the timeline going stale.
2. **Edits, deletes, and reactions in the message itself.** The permissions and procedures exist. A small menu on each message is enough for a first version.
3. **Unread marks.** The server already publishes a per-channel delta when someone else posts. The sidebar does not show it. A dot or count on text channels and direct messages would use data the server already sends. Remembering the last channel per saved server is a natural companion, and the plan already lists it as unfinished.
4. **Search in the client.** `messages.search` exists and is capped at 25 results. The settings page can turn search on for the server, and the app has no box that calls it.
5. **Threads, pins, mentions, and custom emoji.** Each one is a larger slice. Threads need their own pane. Mentions and `:emoji:` need a composer that understands more than a single escaped paragraph. The plan already describes a richer composer; the current one sends `<p>…</p>` around plain text.
6. **Show pictures and links as pictures and links.** Image attachments are file cards. Message HTML is stripped to text, so links are visible as text and are not clickable. Link previews are generated on the server and are not drawn. The plan's leaving-the-server prompt (punycode, look-alike domains, a personal trust list) belongs with the first clickable link, because that is when it starts to matter.

Typing indicators and per-channel drafts are smaller and easy to lose track of. The composer lives inside the channel view, so switching channels drops the unsent text.

Password-protected servers are a special case. The server still asks for the server password during handshake. The app answers with "password-protected servers are not supported yet" and stops (`crates/app/src/login.rs`). If you still want that feature, the missing piece is the client prompt. If you do not, the server path can stay and the message can say so in the docs.

## Voice, screen share, and desktop

- **Finish the quality target with measurements, then decide.** 1440p60 is recorded as the target and has not been measured on a real share. The AppImage's bundled `libva` is already called out in the plan. Showing the encoder actually in use (VA-API, NVENC, or libx264) in the call UI would make those tests readable. The plan already proposes that.
- **Decoded frames are copied into a fresh I420 buffer on every frame** (`pack_i420` in `crates/voice-engine/src/native.rs`). At 2560×1440 that buffer is about 5.5 MB, and a 60 fps share is hundreds of megabytes of copies per second before the UI paints. The plan already says to keep frames on the GPU only if measurement asks for it. That measurement is the useful next fact. A 1080p30 call may be fine as it is.
- **Windows capture does not encode.** `crates/voice-engine/src/screen/windows.rs` opens a capturer and counts frames. `on_frame` discards the BGRA buffer. There is no macOS capture module. Share audio exists on Linux (PulseAudio or PipeWire through `pactl` and `parec`) and on the web. `CLEANUP.md` already asks to bound those Linux helper processes. Per-application audio, instead of every program except this one, is a later product choice.
- **One mediasoup worker and one UDP port.** A dead worker still exits the server process (`crates/server/src/voice/mod.rs`). On 2026-12-02 you revised that: keep the container up, replace the worker in the server process, and let each client rejoin the call. Recorded in `docs/PLAN.md`. A second worker is worth considering only after one worker's CPU is the measured limit.
- **Camera, per-person volume, push-to-talk, and the priority speaker** are all described in the plan and absent from the app. Priority speaker is specified in enough detail to build later. It needs a server field, a badge, and a client-side duck of everyone else while that person is talking. It does not need a new media architecture.
- **Share and voice cleanup under failure** is partly done in uncommitted work and partly still open in `CLEANUP.md` (screen-share stop that cannot be retried, share-audio helpers with no deadline). Those are defects, not new ideas.

## Reliability, beside the existing cleanup list

`CLEANUP.md` already covers backup snapshots, `SIGTERM`, login redirects, WebSocket deadlines, attachment quotas, `config.ini` writes, image recompression, and the voice cleanup gaps. This section only adds ideas that are not already written there.

- **The health check answers HTTP `/healthz`.** A dead mediasoup worker takes the process down, so Docker will notice. A worker that is alive and failing ICE, or a full disk, still looks healthy. A line in the log when the announced address is empty is already there. A startup warning when the data volume is nearly full would catch the failure mode backups and uploads actually hit.
- **The activity log is written and nothing reads it.** The comment in `crates/server/src/activity_log.rs` says so on purpose, so a data volume stays compatible. An admin page that lists recent entries would make kicks, role changes, and setting edits visible without a new table. It can wait.
- **Orphan file cleanup deletes up to 500 files per quarter hour, one at a time.** That is fine at current size. If a quota bug ever leaves a large pile of files, the job will take many hours to catch up. Making the batch larger is only useful after you have seen that happen.
- **Search uses a leading-wildcard `GLOB` and then checks plain text on at most 100 candidate rows** (`crates/server/src/messages.rs`). That matches the reference and is cheap while history is small. It will get slower as the messages table grows, because the pattern cannot use an ordinary index. The plan already says to measure before adding FTS5. That is the right gate. SQLite FTS5 would be a new index to migrate and to keep in step with edits and deletes.

## Performance ideas, only after a measurement

The project rule is to measure before optimizing. These are places where a number would tell you whether to bother.

| Place | What a measurement would answer |
| --- | --- |
| Decoded share frames copied to I420 | CPU and copy bandwidth at 1440p60 on the machine that will watch the share |
| AppImage `libva` falling back to libx264 | Whether a real share on CachyOS is software-encoding today |
| `messages.search` on a copy of a large database | Whether the 100-row candidate cap hides matches, and how long the `GLOB` takes |
| Timeline render of 500 messages | Whether opening a busy channel or receiving a burst redraws more than it needs to. `with_days` builds a new list on every render |
| Activity-log inserts, one row per event | Whether they show up in SQLite write time under a busy server. The queue already drops rather than blocking the request |
| SQLite pool of 8 connections, one writer | Whether voice joins, uploads, and preview jobs pile up on `SQLITE_BUSY` (the busy timeout is 5 seconds) |

`crates/app/src/settings.rs` is about 3,300 lines, `crates/app/src/server.rs` about 1,700, `crates/voice-engine/src/native.rs` about 1,900, and `crates/server/src/trpc/procedures.rs` about 1,500. Splitting them would make later edits easier. It would not make the product faster. It is worth doing when you are already editing one of those files, and not as its own project.

## Product ideas that fit the goals already written down

All of these are optional. Several are already named in the plan as later work. They are listed here so they sit in one place with the review.

- **Two-factor sign-in with authenticator codes (TOTP).** The plan allows this and says the server checks the code. It is the account protection that does not need an outside identity provider.
- **Desktop notifications for mentions and direct messages**, after unreads exist. A tray icon and global push-to-talk are in the plan's parity table and need OS-specific code. Linux Wayland makes a global hotkey harder than on X11; that is worth knowing before promising it.
- **Link safety, with a decision about the feeds.** The leaving prompt and an admin domain list stay on the machine. The threat-feed idea downloads public lists from abuse.ch and similar sites. That is an outside service, which the plan says to ask about before adding. The prompt and the admin list can exist without the feeds.
- **A short admin view of the activity log**, as above.
- **Saved-server nicknames, the last channel, and the web picker.** Desktop switching exists in uncommitted work. The web client still needs an explicit cross-origin policy before it can do the same. The plan already says that.
- **Windows and macOS as products**, after Linux share and the deployed server are boring. Encoding on Windows is the missing piece inside an otherwise sketched capturer. macOS needs ScreenCaptureKit, a signed build, and a machine to test on. CI today runs on Ubuntu only, which matches the plan's "add the OS job when that platform is first built."
- **Mobile.** `docs/MOBILE_ROADMAP.md` already argues for a WebView shell plus a native media bridge, and argues against starting it now. That still looks right while desktop voice and Windows capture are open.

Ideas that fight the written goals, and so are listed only to be skipped unless you change the goal: end-to-end encryption, a plugin host, in-app update checks that call out, IP location lookups, and a second media stack.

## Documentation health

`docs/PLAN.md` is doing two jobs. The top, "Immediate next steps," is current. Further down, the roadmap table still says the server rewrite has S4 next, Prototype B is in progress, desktop UI goes through the system webview, and microphone capture uses `cpal`. Later sections are the history of how the project got here. A future session that trusts the roadmap table will plan work that is already done or already abandoned.

One possible tidy-up, when you next edit the plan: mark the sections below "Immediate next steps" as history, or move the stale table into the status log. That is a documentation edit. It is not a reason to restart those prototypes.

The website plan and the README match the Docker-and-AppImage release more closely than the old roadmap table does.

## Questions

Answers would change which suggestions are worth keeping.

1. For the next stretch of product work, which matters more: the chat surface catching up to the server (edits, reactions, unreads, search), or 1440p60 and the other desktop platforms?
2. Do you still want password-protected servers? The server asks; the app refuses.
3. For link safety, do you want the in-app prompt and an admin domain list only, or also the downloadable threat feeds?
4. Is TOTP something you want in the first Rust release, or after the deployed server has been lived with?
5. Share audio on Linux currently mixes every program except this app. Do you want to pick a single application later, or is the mix the feature?
6. **Answered 2026-12-02, then revised.** Recovery is on the client: rejoin the call. The container should stay up. The server still has to start a new mediasoup worker in-process, because a client cannot rejoin a worker that is gone. Recorded in `docs/PLAN.md`.
7. Should this file stay in the repository, or would you rather keep it outside the tree?

## Limits of this review

- Read-only, apart from this file. No tests were run. No browser or AppImage was opened.
- Findings in `CLEANUP.md` were not re-verified. Where this file mentions one, it is pointing at that list.
- Line counts and "the client does not subscribe" claims come from the source as of this date. Uncommitted files may land or be dropped.
- Vendor Blitz still carries its own upstream TODOs in `vendor/`. Those are upstream gaps (hit testing, some CSS), and they matter only when a screen depends on the missing piece. Password masking and window events are already patched locally, as `PATCHED.md` in those crates describes.
