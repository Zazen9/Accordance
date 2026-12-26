# Accordance architecture atlas

Static review of `main` at `c25f064722dcf563491726381c5f78715c44ebcb`. All source paths and line links refer to this checkout. The working tree was clean before this folder was created.

**Start with [the system architecture](01-architecture.md).** Accordance has one Rust client with different renderers and media implementations. A single server owns persistent data, live connections and the media worker. HTTPS, WebSocket signaling and WebRTC have different lifetimes and failure modes. Understanding who owns a resource, who authorizes its use and how a stale result is rejected is the shortest route to a safe change.

![Accordance runtime](runtime.svg)

## Read by task

| Goal | Start here | Follow with |
|---|---|---|
| Understand dependencies and runtime ownership | [1 · Architecture](01-architecture.md) | [Rust source map](sources.md) |
| Follow login, saved sign-in, UI state and reconnect | [2 · Client and sessions](02-session.md) | [WebSocket route index](routes.md) |
| Understand server boot, permissions, events and persistence | [3 · Server](03-server.md) | [Migrations and row mappings](rows.md) |
| Change messages, DMs, attachments or alerts | [4 · Chat and files](04-chat.md) | [Change guides](08-rebuild.md) |
| Debug join, SDP, producers or a missing stream | [5 · Calls](05-calls.md) | [6 · Media](06-media.md) |
| Change audio processing, screen capture or rendering | [6 · Media](06-media.md) | [Performance experiments](09-priorities.md) |
| Package, deploy, update or restore | [7 · Delivery](07-delivery.md) | [Project checklist](../CHECKLIST.md) |
| Reconstruct the program or plan a major change | [8 · Rebuild and validation](08-rebuild.md) | [Compatibility fixtures](../tools/fixtures) |
| Prioritize reliability, consolidation or optimization | [9 · Findings and priorities](09-priorities.md) | [Current plan](../docs/PLAN.md) |

## What to preserve and what to revisit

**Preserve** the separation of transport, typed client, pure signaling, media adapters and server authority. Existing database volumes and captured protocol behavior are compatibility inputs. An optimized path still needs a fallback. Desktop and web must remain viable together.

**Investigate first** the gap between local capture and server publication. A failed native start can leave a track in the sending list while the UI returns to idle. Next, bound client event buffering and define how a subscriber regains consistent state after missing changes. Both are findings from reading code. The [priorities chapter](09-priorities.md) gives specific evidence, proposed checks and tradeoffs.

**Restructure incrementally** by moving call transitions out of ServerView, separating settings pages, isolating timeline reconciliation and grouping server procedures by domain. Share lifecycle policy between platform implementations while retaining platform-specific media handles. Validate a real deployment restore before relying on a migration snapshot for recovery.

## Fast diagnostic routes

| Symptom | Trace in order |
|---|---|
| Root 404, health works | Interface path → web output directory → proxy forwarding. The API can run without the bundle. |
| Desktop dev connection fails immediately | [Development default](../crates/app/src/login.rs#L9) uses port 4995. [Server default](../crates/server/src/config.rs#L120) is 4991. Confirm the intended server address and deployment scheme. |
| Credentials accepted but workspace never opens | Connection params → handshake → server password condition → join snapshot → initial subscriptions |
| History exists but live chat stalls | Subscription started → audience and access check → broadcast lag → outgoing budget → client delivery → current view key |
| Message visible but attachment unavailable | File reference → viewer credential or browser cookie → current channel access → actual Storage volume |
| Voice sidebar shows a member but no sound | Presence → microphone producer → media address and ICE → negotiated consumer → mute, gain, output device and browser playback |
| Picture absent or second share fails | Compiled feature and source permission → produce outcome → active track registry → pending cleanup → remote discovery → decode → visible surface |
| Settings revert on restart | Preferences versus server settings → database write → INI mirror and external edits → startup overrides |

## Evidence and limits

- [sources.md](sources.md) indexes **13 workspace packages, 168 tracked Rust files and 66,141 physical Rust lines**, including build scripts, tests and examples. This count excludes vendored code and nonmember trials. It measures scope, not quality.
- [routes.md](routes.md) maps **25 queries, 74 mutations and 49 subscriptions** to server lines and matching client wrappers. A missing wrapper may represent a server-only capability. For example, thread operations exceed the standard UI and [web video sending](../crates/voice-engine/src/web.rs#L1014) currently accepts screen only despite a broader [camera capability constant](../crates/voice-engine/src/lib.rs#L107).
- [rows.md](rows.md) links **49 migrations** and catalogs 233 fields across 28 row projections. The [migration immutability test](../crates/server/src/db/migrate.rs#L228) currently pins the first 45. SQL and startup code determine the physical schema.
- This folder includes one standalone [SVG](runtime.svg) and 15 Mermaid diagrams embedded alongside the relevant explanations. A Mermaid-capable Markdown viewer displays the latter. Text and tables explain the same flows.
- The review used tracked paths, manifests, source inspection, migration and fixture metadata, workflow definitions and existing project notes. The indexes are snapshot references, not live generated documentation. Recheck line links and counts after changes. Descriptions copied from manifests in the source map may use historical prototype names.
- No builds, runtime tests, hardware checks, deployments, restore exercises or benchmarks were performed. Existing measurements belong to [PLAN-NOTES](../docs/PLAN-NOTES.md). The assessment covers first-party architecture and integration with patched dependencies. It is not a line-by-line audit of third-party code, binary weights or the installed environment.

For a future handoff, identify the target, feature combination, owning state, relevant permission, wire or storage contract, failure cleanup and narrowest test before editing. Use [AGENTS.md](../AGENTS.md) as the repository's engineering rules.
