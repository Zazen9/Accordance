# 8 · Rebuild the system or change a major feature

[Atlas](README.md) · [Build inputs](07-delivery.md) · [Next — priorities](09-priorities.md)

This guide describes a reconstruction sequence and future checks. No build, test, server or release command on this page was run during the review. Use a disposable development checkout and isolated test accounts and volumes. Read [AGENTS.md](../AGENTS.md), [PLAN.md](../docs/PLAN.md) and [the glossary](../GLOSSARY.md) first. The sequence below explains dependencies. It does not change the project's current release priorities.

## Reproduce the checkout

1. Match the [workspace](../Cargo.toml), lockfile, Rust 2024 toolchain, target and patched sources. For native Linux follow the [CI dependency list](../.github/workflows/ci.yml#L53) and add the [packaging dependencies](../.github/workflows/linux-appimage.yml#L44) for sharing. Point PYTHON at a pip-capable environment for mediasoup. For web install the wasm32-unknown-unknown target and match the Dioxus CLI in the [Dockerfile](../docker/server.Dockerfile).
2. Run the smallest applicable check below. Start with deterministic transforms. Then assemble a server in its own data and storage paths. A local full-stack build from the repository root is `docker build -f docker/server.Dockerfile -t accordance:local .`. Use an isolated deployment of that image, with the proxy, media address, port and volumes in [delivery](07-delivery.md). The stock Compose file points to a published tag.
3. For a standalone server use `cargo build --locked -p server`. Configure data and storage paths before first execution. The binary is `target/debug/accordance-server` in an ordinary host debug build. Serve a matched web bundle by configuring the interface path. `migrate` mutates the database. `healthcheck` expects a running listener.
4. For the web bundle run `dx build --locked --release --platform web` in [crates/app](../crates/app). For native Linux use `cargo run --locked -p app --no-default-features --features native,vaapi` from the workspace root. For packaging, follow the exact [Windows](../.github/workflows/windows-installer.yml) or [Linux](../.github/workflows/linux-appimage.yml) workflow.
5. Claim a fresh isolated installation using the documented [first-run procedure](../README.md). Keep initial setup material private. Verify a second non-owner can join only where permitted. Follow [the checklist](../CHECKLIST.md) on the intended clients.

## Reimplement from a blank workspace

Preserve the checked-in SQL, wire fixtures, third-party notices, model artifacts, assets and patches as reference inputs. For byte- and field-level equivalence use those inputs directly. This narrative cannot substitute for all captured SDP, tensor weights or SQL.

```mermaid
flowchart TD
  Baseline[Compatibility examples and target builds] --> DB[Schema and server boot]
  Baseline --> Client[Socket and typed client]
  Baseline --> Signal[Pure RTP and SDP transforms]
  DB --> Auth[Login and authorized join]
  Client --> Auth
  Auth --> Chat[History and live events]
  Chat --> Files[Attachments and previews]
  Auth --> Room[Room membership and transports]
  Signal --> Voice[Two-client voice]
  Room --> Voice
  Voice --> Share[Screen publication and cleanup]
  Voice --> DSP[Device processing and privacy]
  Files --> Accept[Packaged acceptance and restore]
  Share --> Accept
  DSP --> Accept
```

| Stage | Implement in this order | Evidence needed before building further |
|---|---|---|
| 1. Compatibility | Pin target flags, define the HTTP and [socket contract](02-session.md), preserve [procedure paths](routes.md), migration and signaling examples. Build a minimal native and web shell. | Same normalized URL, omitted fields, error classification and fixture parsing on intended targets. Verify native media linkage and browser worklet loading early. |
| 2. Data | Reproduce [journal order](rows.md), ledger, snapshot and pool behavior, startup ownership and cleanup tables. Seed two categories, four channels, Owner and Member roles, system account and welcome message per [seed.rs](../crates/server/src/db/seed.rs). | Empty boot, second boot without duplicate seed, upgrade from an older copy, backup failure leaves the original usable, isolated restore. |
| 3. Connection | Implement HTTP login, token validation, socket writer, request IDs, quotas, connection close, handshake, join and subscriptions. Add the minimum shared state required by [server startup](03-server.md), including room initialization. | Manual login and resume, two tabs for one member, wrong credentials, disconnection, kick and reconnect. No stale token overwrite. |
| 4. First complete text path | Display joined channels, load history, submit escaped text, validate and commit it, publish to allowed sessions, merge into the ordered timeline and mark read while focused. | Two clients see the same row once. Tied timestamps paginate correctly. A third unauthorized user gets neither content nor events. |
| 5. Collaboration | Extend [chat](04-chat.md) with DMs, mentions, edits, reactions, pins, search, file ownership, previews and server thread behavior. Add role, channel, profile, storage and invite administration with revocation checks. | Reopen a DM, change a role during a subscription, expire a temporary upload, delete a file and restore references. Repeat on both platforms. |
| 6. Real-time transport | Implement [Device and handlers](05-calls.md) against fixtures. Create the worker and routers, two peers per client, publish audio, subscribe before discovery, negotiate a remote consumer and dispose resources. | Two synthetic participants hear each other through the SFU. Failure after membership rolls back. Rejoin, takeover and missing-stream recovery work. |
| 7. Real devices | Add [platform capture and playout](06-media.md), processing, live settings, PTT, private test, cues and soundboard. Implement screen picture, optional share audio and cleanup. | Second listener verifies privacy, independent mute controls and echo. Readable sustained 1080p30 on packaged builds. Check rejected publication and rapid stop/start. |
| 8. Distribution | Build the actual Docker image with web assets, proxy, direct media path, desktop packages and update handoff. Restore the data pair on fresh volumes. | Existing clients interoperate, current and prior data recover, remote networks work and repeated cycles release devices. |

## Change guides

### Add a server mutation and a live update

Follow a comparable pair such as [togglePin](../crates/server/src/trpc/procedures.rs#L1248) and [onUpdate](../crates/server/src/trpc/routes.rs#L830).

1. Define actor, resource, allowed roles, private and DM behavior, revocation and the outcome of duplicate or timed-out requests. Specify validation order, input casing, return shape and errors.
2. Register method and path in [known_procedure and call](../crates/server/src/trpc/routes.rs#L357). Select rate policy. Put domain checks and the write in the owning handler. Keep durable changes transactional. Design cleanup for external effects.
3. Reuse an existing event when its meaning is identical. Otherwise add a topic in [state](../crates/server/src/state.rs), a [publisher](../crates/server/src/publishers.rs), an audience mapping and delivery checks in [subscribe](../crates/server/src/trpc/routes.rs#L865). Decide how reconnect reconstructs the same state.
4. Add typed request and response code in [accordance-api](../crates/accordance-api/src/lib.rs) or [admin](../crates/accordance-api/src/admin.rs) and decoding in [types](../crates/accordance-api/src/types.rs). Mount the subscription at the shortest view lifetime that still sees every relevant event.
5. Exercise success, denial, malformed input, concurrent change, a lagged subscriber, disconnect and reconnect. Check both the return value and who received each event.

### Change storage or add a setting

Append a new SQL file and later journal entry when schema changes. Check the [migration tests](../crates/server/src/db/migrate.rs#L216), [ledger fixture](../tools/fixtures/migration-ledger.json), fresh defaults and whether an existing installation needs a backfill. Update [row metadata](../crates/server/schema.json) when the field participates in generic conversion. Trace selects, joins, indexes, nulls and cleanup predicates. For file references include public serving, orphan scanning, quotas and account purge.

For a server setting follow [settings extraction](../crates/server/src/settings.rs), [validation and write](../crates/server/src/trpc/procedures.rs#L738), [INI mapping](../crates/server/src/settings_file.rs), admin response allowlists, public projection, publication and [SettingsView](../crates/app/src/settings.rs). Test separate storage and general permission groups. A personal setting generally belongs in [Preferences](../crates/app/src/prefs.rs), with migration and round-trip tests. Avoid mirroring private values into public settings.

### Change media or add a platform

- **Microphone setting.** Decide live versus next join in [microphone.rs](../crates/app/src/microphone.rs). Update preferences, defaults, supported-control reporting, join snapshot and live projection. Follow through native factory or worklet, private preview, UI help and deterministic block tests. Change it during join, retry, mute and rejoin.
- **Codec.** Start with probe results and actual negotiated profiles. Trace [server codecs](../crates/server/src/voice/mod.rs), [ORTC matching](../crates/mediasoup-signaling/src/ortc.rs), SDP handlers, platform encoders, packetization and peer acceptance. Test fallback and old endpoints. Keep the original fixtures to detect accidental drift.
- **Capture platform.** Keep platform handles behind cfg selection in [voice-engine](../crates/voice-engine/src/lib.rs). Define permission refusal, source enumeration, frame format, stride, cancellation, device loss and software fallback. Use the same attempt and cleanup logic. Validate packaging and permissions on that OS.
- **Renderer change.** Preserve the latest frame contract, explicit resource release, text input, masking, focus and key-up behavior. Use [Blitz video cycling](../tools/blitz-video/examples/cycle_memory.rs) and a real call. Browser video attachment needs its own check.

## Verification ladder

These commands describe future validation. They create build artifacts. Use only the subset relevant to the change, from the workspace root unless specified.

| Purpose | Command |
|---|---|
| Wire parsing and cancellation | `cargo test --locked -p trpc-client` |
| Deterministic capability and SDP parity | `cargo test --locked -p mediasoup-signaling --test fixtures` |
| Server migration behavior | `cargo test --locked -p server db::migrate` |
| Server route coverage | `cargo test --locked -p server client_procedures_are_routed` |
| Client wrappers and server tests | `cargo test --locked -p accordance-api -p server` |
| Audio and model references | `cargo test --locked --release -p speech-gate -p rustyedge-ultra` |
| Recovery and teardown | `cargo test --locked -p voice-engine --lib` |
| Native Linux feature combination | `cargo check --locked -p app --no-default-features --features native,vaapi` |
| Shared Wasm modules | `cargo clippy --locked --target wasm32-unknown-unknown -p trpc-client -p mediasoup-signaling -p accordance-api -p voice-engine -p web-voice-check` |
| Web application | `cargo clippy --locked --target wasm32-unknown-unknown -p app --no-default-features --features web` |
| Worklet in isolation | `cargo build --locked --release -p rnnoise-worklet --target wasm32-unknown-unknown` then `node tools/web-voice-check/check-worklets.mjs` |
| Broad baseline | `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked` and `cargo test --workspace --locked` |

The [live API tests](../crates/accordance-api/tests/live.rs) and [live call tests](../crates/voice-engine/tests/live.rs) are ignored by default. With an isolated development server and test-only configuration, run `cargo test --locked -p accordance-api --test live -- --ignored --test-threads=1` and `cargo test --locked -p voice-engine --test live -- --ignored --test-threads=1`. They share accounts. Do not parallelize tests that compete for the same call membership. Check [CI](../.github/workflows/ci.yml) separately for MSVC and NVENC variants. No ordinary workspace test proves real hardware acceleration, browser permissions, live updater handoff or cross-network reachability.
