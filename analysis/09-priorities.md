# 9 · Findings, restructuring and optimization plan

[Atlas](README.md) · [Change guides](08-rebuild.md) · [Existing backlog](../CLEANUP.md)

This is a static engineering assessment. Priorities are proposals. Evidence below distinguishes observed code structure, inferred failure modes and work that needs measurements. No release status or runtime defect was established by executing the software.

## First decisions

1. Keep the Cargo workspace and one Dioxus client. Keep the server independently buildable and compatible with existing volumes. Consolidate repeated decisions and state transitions inside existing packages.
2. Give failed native share publication and stalled event delivery focused regression cases. Continue the [plan's](../docs/PLAN.md) restore rehearsal, packaged call and updater checks, and mention validation. A local refactor does not discharge those acceptance checks.
3. Measure before replacing the event bus, storage engine, renderer or encoder. The existing deterministic signaling and shared recovery modules are valuable test surfaces. Preserve them.

## Investigate first

### 1. Failed publication can leave native capture registered

**Observed.** [Native send](../crates/voice-engine/src/native.rs#L1589) refuses a duplicate kind. It starts a source task, [pushes SentTrack](../crates/voice-engine/src/native.rs#L1879) into the sending list and awaits `produce` with error propagation. Linux [share audio](../crates/voice-engine/src/native.rs#L1997) follows the same order. [ServerView](../crates/app/src/server.rs#L1400) maps picture-start failure to Idle. Its automatic end check runs for Sharing. The [web picture path](../crates/voice-engine/src/web.rs#L1729) explicitly stops local tracks on publication error. [Web share audio](../crates/voice-engine/src/web.rs#L1930) records sender state before the reply.

**Risk.** A rejected or lost response after capture starts can leave active local work or a stale entry blocking the next share. An unanswered request can also leave server outcome uncertain. This does not establish that anyone receives media after a rejection.

**Proposed change.** Have a pending start own cancellation and the provisional track. On error or abandoned start, stop the source immediately, preserve only work needed to finish negotiation and remote cleanup, and expose that state through the same restart gate as [Shutdown](../crates/voice-engine/src/share_shutdown.rs). Preserve microphone and working picture if only optional audio failed. Do not allow a delayed close by kind to hit a replacement.

**Proof.** Model failure before capture, after local offer, after answer, explicit produce denial, server commit with lost reply, and leave during each step. Count source tasks, stopped tracks, producer identities and device indicators. A second start in the same call must work after cleanup. Include Windows, Linux and web.

### 2. Slow event consumers have two distinct failure modes

**Observed.** [Native and browser socket adapters](../crates/trpc-client/src/transport.rs#L51) and [per-subscription delivery](../crates/trpc-client/src/lib.rs#L161) use unbounded channels. [Server output](../crates/server/src/trpc/mod.rs#L54) is bounded. A [lagged subscriber](../crates/server/src/trpc/routes.rs#L919) on the shared broadcast bus logs skipped events and continues. These limits are independent. A 500-row timeline does not bound data waiting to reach it.

**Risk.** A stalled UI or negotiation can accumulate pending events locally. A lagged server subscription can silently lose a change, leaving old state visible until a refresh. The broadcast stream receives topics before filtering, so unrelated bursts can contribute.

**Proposed change.** Define a byte and item budget per connection, explicit admission for requests, and a recovery policy by event semantics. Coalesce replaceable absolute state by entity. Never silently discard permission revocation, deletion, takeover or producer lifecycle. When consistency cannot be maintained, invalidate the affected projection and reload or close clearly for reconnect. Keep stop, error and close paths available during overload. Bound browser buffered output as well as Rust queues.

**Proof.** Feed synthetic mixed-size events into a stalled reader, behind slow attach and across socket closure. Record high-water bytes, oldest age, pending calls, RSS, latency and recovery. Assert eventual agreement with a fresh authorized snapshot and that cancellation releases all slots.

### 3. Verify consistency around concurrent history and event updates

[Chat](../crates/app/src/chat.rs#L79) waits for new-message registration, then fetches and inserts history. Updates only modify a row already in the map. Deletes remove matching rows. A history page returned after an edit or delete can restore stale content. [ServerView](../crates/app/src/server.rs#L604) and Chat also subscribe independently to new messages for legitimate reasons.

Build a deterministic timeline test that permutes page, create, edit, delete and account-wipe completion. Consider a bounded overlay only for outstanding pages or a targeted re-fetch on conflict. Preserve per-channel view lifetime. Keep unread counts and alerts live when the timeline unmounts. Before changing [read deltas](../crates/server/src/publishers.rs#L11), capture how legacy listeners treat root updates. The current publisher can send a delta on edits or reactions as well as inserts.

### 4. Close the disk and database recovery gaps

[save_file](../crates/server/src/files.rs#L515) attempts cleanup on insertion error. [Deferred deletion](../crates/server/src/jobs.rs#L41) already survives some interrupted operations. Neither guarantees atomicity between disk and database. Older [orphan cleanup](../crates/server/src/jobs.rs#L79) only sees recorded rows. [Settings writes](../crates/server/src/trpc/procedures.rs#L776) update SQLite before [write_back](../crates/server/src/settings_file.rs#L173), which can treat a read failure as empty text and writes directly to the destination.

Build on the existing durable deletion queue. Reserve names while cleanup is pending. Reconcile stale staging files, unreferenced rows, missing bytes and bytes without rows in bounded batches. Start with counts and a reviewable dry run. Quarantine uncertain files instead of destructive automatic cleanup. Give settings one serialized writer with version checks, distinguish missing from unreadable, preserve unrelated sections and replace via a same-directory temporary file. Verify interrupted writes, concurrent admin/file changes, restart, quota eviction and rollback from matching volumes.

## Consolidate responsibilities while retaining useful seams

These file sizes are physical source lines at the reviewed revision. They locate work. They do not measure complexity or performance by themselves.

| Current location | Suggested change inside the same package | Regression criterion |
|---|---|---|
| [app/settings.rs](../crates/app/src/settings.rs), 4,154 lines | Move page implementations into audio, roles, channels, storage, profile and other natural submodules. Keep page enumeration, permission filtering and navigation together. Start with an independent page. | Same page availability, help timing and actions on both renderers. Use existing controls. |
| [app/server.rs](../crates/app/src/server.rs), 3,195 lines | Keep ServerView as composition. Move member and channel projection, notification routing, call transitions, and share task ownership into separately testable modules. Represent join success, stale attempt, leave and takeover as explicit transitions with effects. | Exercise late events and switching views with fake inputs. No UI signal borrow carried into a wait. |
| [app/chat.rs](../crates/app/src/chat.rs), 1,493 lines | Separate pure ordered timeline updates from composer and attachment UI. Consider one per-session new-message owner feeding unread logic and the mounted view if duplicate delivery cost warrants it. | Preserve the subscribe-before-history guarantee, draft behavior and notification lifetime. |
| [server/trpc/routes.rs](../crates/server/src/trpc/routes.rs) and [procedures.rs](../crates/server/src/trpc/procedures.rs), 2,977 lines together | Group message, DM, thread, settings and session handlers as already done for roles and invites. Co-locate method and path metadata with dispatch or verify both via a table-driven test. Include dynamic paths and subscription audiences. | Verify all [indexed paths](routes.md), denial order, error shapes and no-input behavior with unchanged external clients. |
| [native.rs](../crates/voice-engine/src/native.rs) and [web.rs](../crates/voice-engine/src/web.rs), 4,923 lines together | Share lifecycle decisions for start, rollback and teardown. Let adapters own libwebrtc handles, browser tracks, timers and peer calls. Follow the [existing receive seam](../crates/voice-engine/src/recovery.rs#L93). | Repeat the same state traces against both adapters. Preserve native Send requirements and browser-local futures. |
| [vaapi.rs](../crates/voice-engine/src/vaapi.rs), 1,604 lines | When next touching encoder code, distinguish common FFmpeg resource ownership, backend-specific scaling, rate policy and independent tests. A broader module name would reflect NVENC and libx264 too. | Same bitstream fixtures or measured decode compatibility, keyframes, fallbacks and device release. |

**Keep distinct.** The tRPC transport handles correlation while accordance-api defines Accordance behavior. The signaling crate has no device side effects. The separate worklet requires an independent Wasm instance. The speech model has independent weights and numerical tests. The Blitz paint path carries renderer-specific dependencies. Merging these would spread platform requirements into callers. Avoid introducing a shared server/client schema crate until compatibility tests cover absence versus null, numeric behavior and error order.

## Synchronization and bounded work

- [Desktop send](../crates/voice-engine/src/native.rs#L1657) and [web screen capture](../crates/voice-engine/src/web.rs#L1585) hold the sending guard across asynchronous operations, including negotiation and, on web, the picker. A control waiting on that guard can stall. Model one owner of send-side negotiation with a bounded command interface, short-lived published snapshots and cancellation-safe cleanup. Preserve single-flight SDP ordering. Simply dropping and reacquiring a lock mid-offer can break it.
- [Presence::lock_voice](../crates/server/src/state.rs#L304) indexes 32 transition locks by member ID. [Dispatch](../crates/server/src/trpc/routes.rs#L605) holds a guard during voice work. Different members with the same stripe may wait on one another. Measure wait and hold times by operation class. If warranted, use bounded ownership tied to live sessions with explicit handoff and removal. Preserve disconnect and takeover ordering.
- Native [video_errors](../crates/voice-engine/src/native.rs#L990) clones a vector. [UI retrieval](../crates/app/src/server.rs#L915) pops the copy. Repeated failures during one long call can grow retained history and make a later clean end show a stale reason. Prefer one last error per active generation with take semantics or a small capped diagnostic buffer. Test hundreds of synthetic failures.
- [Linux share helpers](../crates/voice-engine/src/share_audio.rs) bound samples per stream but use subprocesses. Test a hung enumerator, failed recorder and rapidly changing source count. Add deadlines, child cleanup and restart limits while keeping unknown owners excluded.

## Performance experiments in priority order

| Hypothesis and evidence | Measure first | Candidate change only if supported |
|---|---|---|
| [Topic filtering](../crates/server/src/trpc/routes.rs#L919) sees a shared bus and rechecks channel access. One message can yield multiple publications. | At increasing member and subscription counts, count topic wakeups, matching recipients, SQL statements, pool wait and p50/p95 publish-to-visible time. Separate public, private and DM cases. | Route by topic earlier or batch equivalent reads. Keep delivery-time revocation checks. Test role changes while a message waits. |
| [Mounted picture](../crates/app/src/blitz_screen_stage.rs#L300) compares frame identity on a 4 ms sleep. [Speaking loop](../crates/app/src/server.rs#L960) clones level and presence state. | Wakeups, frame age, allocations, idle CPU, redraws, resident and GPU memory with zero, one, two and collapsed shares. | Coalesce frame-ready notifications or pace to display. Reuse derived state only when changed. Keep latest-frame dropping and control responsiveness. |
| [Packing](../crates/voice-engine/src/native.rs#L452) and [texture upload](../crates/blitz-screen/src/lib.rs) cross memory domains. | Instrument capture, scale, encode, pacer, network, decode, pack, upload and presentation separately. A packed even-sized 1920×1080 I420 frame has 3,110,400 bytes, about 93 MB/s at 30 fps per complete pass. This is arithmetic, not observed traffic. | Reuse storage with explicit ownership or examine GPU-resident paths only when the relevant pass dominates. Preserve stride and a portable fallback. |
| [Search](../crates/server/src/messages.rs#L65) limits returned candidates but uses substring GLOB. | Query plans and elapsed time for rare terms, common terms, no matches, non-ASCII and many visible channels. | Consider a compatible indexed candidate source only if needed. Preserve plain-text checks, escaping, file matches and visibility. |
| [Desktop DSP](../crates/voice-engine/src/native.rs#L131) keeps RNNoise available while enhanced isolation runs. | Distribution of 10 ms callback durations, missed deadlines, CPU, speech onset and echo with speakers. Compare enhanced, RNNoise and fallback with identical sources. | Optimize the measured stage. Keep detector behavior, warm fallback and separate live versus next-join semantics. |

Use the [prior experiments](../docs/PLAN-NOTES.md) as context. Record build, machine, OS, GPU and driver, codec, capture source, network, requested and delivered resolution and fps, drops by stage, added latency distribution, CPU, memory, audio/video sync and restart counts. Include idle, static small text and fast motion. Repeat with real packaged clients and a second listener. Collect aggregate counters without private content or per-frame logging. Favor a stable readable 1080p30 result before higher tiers.

## Release and maintenance checks

- Rehearse [restore](07-delivery.md) and clean container termination with active sockets. [Server main](../crates/server/src/main.rs#L91) listens for Ctrl-C while the [entrypoint](../docker/entrypoint.sh) execs the process. Add explicit Unix termination handling and a bounded drain plan in future work.
- Check failed browser attachment-session exchange and clear. The [root app](../crates/app/src/main.rs) ignores these results. A successful call or chat login does not validate browser file access.
- Treat independent update verification, installer signing and a key rotation plan as separate from checksums. Keep manual installs available while designing recovery for unsupported versions.
- Extend migration immutability evidence. [The ledger test](../crates/server/src/db/migrate.rs#L228) compares a fixed prefix of 45 entries with a 49-entry journal. Establish which later entries have shipped before extending the baseline. Do not rewrite old SQL.
- Add focused CI for client route and audience parity, packaged Linux feature tests and the standalone worklet harness. Keep manual real-device, cross-browser, Windows, ARM64 and macOS gaps explicit. Align stale phase comments with executable behavior during future maintenance.

A practical first change is a failing share-publication regression with a test adapter, followed by bounded rollback. Split settings pages independently. Make broader performance changes only after the corresponding measurements and compatibility tests exist.
