# 3 · Server authority, state and persistence

[Atlas](README.md) · [Sessions](02-session.md) · [Next — chat](04-chat.md) · [Row reference](rows.md)

## Boot in dependency order

[main.rs](../crates/server/src/main.rs) is the composition point. Running the binary is potentially state-changing, even when checking a configuration.

1. Initialize tracing from `ACCORDANCE_LOG`. [Resolve paths and load config](../crates/server/src/config.rs). Create directories and initial INI when necessary. The healthcheck subcommand takes the HTTP probe path before opening the database.
2. [Open SQLite](../crates/server/src/db/mod.rs). Run migrations on a dedicated connection with foreign keys off for table rebuilds. Close it, then open the application pool with foreign keys enabled, WAL, NORMAL synchronous mode, a five-second busy timeout and at most eight connections.
3. Create the ownership table, seed a fresh installation, secure the system account, reconcile existing ownership, enforce owner rules and initialize pending account cleanup. The `migrate` subcommand closes the pool and exits here. It can seed and change data.
4. [AppState::new](../crates/server/src/state.rs) reads signing and rate settings, constructs login limits and the event bus, starts the media worker and creates a router runtime for each non-DM voice channel. It initializes the activity writer, settings mirror, presence, temp files, thumbnail cache and shared synchronization. A media startup failure can therefore prevent even HTTP startup.
5. Log startup, start [settings synchronization](../crates/server/src/settings_file.rs) and [cleanup jobs](../crates/server/src/jobs.rs), construct the router, bind and serve using peer socket information. The graceful shutdown future waits for Ctrl-C. See [deployment risks](09-priorities.md).

```mermaid
flowchart TD
    Paths[Paths and config] --> Check{Mode}
    Check -->|healthcheck| Test[Loopback GET healthz]
    Check -->|normal or migrate| Ledger[Migration ledger and optional snapshot]
    Ledger --> Pool[Pool and startup invariants]
    Pool -->|migrate| Done[Exit]
    Pool -->|normal| App[AppState]
    App --> Worker[Worker and routers]
    App --> Jobs[Activity writer and cleanup]
    App --> Watch[Settings mirror]
    Worker --> Router[Axum router]
    Jobs --> Router
    Watch --> Router
    Router --> HTTP[HTTP handlers]
    Router --> WS[Socket sessions and tasks]
    HTTP --> Shared[Shared state and database]
    WS --> Shared
    Shared --> Events[Publishers and PubSub]
    Events --> WS
```

## HTTP entry points

The executable [route builder](../crates/server/src/http/mod.rs#L21) takes precedence over historical phase comments. Its layers add common response headers, transport policy and OPTIONS preflight. [Client address resolution](../crates/server/src/client_address.rs) combines the peer and configured proxy trust. Secure forwarded HTTPS sets HSTS and informs cookie handling. By default public plaintext requests are refused except for health. Local network exceptions exist. Review proxy trust together with IP-based throttling and attachment cookies.

| Method and path | Entry and effect |
|---|---|
| GET `/` | Upgrade to tRPC when requested. Plain requests go to the web interface. |
| GET `/healthz` | Status and timestamp. A liveness signal, with no transactional or media probe. |
| GET `/info` | Public server metadata before sign-in. Compare with the authenticated join response. |
| GET `/manifest.json`, `/icon-256.png`, `/icon-512.png` and fallback | [interface.rs](../crates/server/src/http/interface.rs) serves the app manifest, artwork and static assets. Check hashed-asset caching and report-only content policy here. |
| POST `/login` | [Login](../crates/server/src/http/login.rs) under login limits. Returns a token or structured errors. |
| POST `/upload` | [Streaming upload](../crates/server/src/files.rs#L214) under HTTP throttling. Temporary file stage only. |
| GET or POST `/public/{*path}` | [File delivery](../crates/server/src/files.rs#L773) or [attachment login form](../crates/server/src/http/attachment_session.rs). |
| POST or DELETE `/attachment-session` | Exchange API authorization for a scoped browser credential or request clearing it. |
| GET `/media-proxy` | [Signed preview media proxy](../crates/server/src/media_preview.rs#L152), with its own quota. |

## Request admission and concurrency

A server [Session](../crates/server/src/trpc/mod.rs#L182) holds connection ID, shared AppState, user, client metadata, mutable authentication and move state, plus an outgoing handle. The socket loop receives messages while one writer serializes responses and events. Request tasks can finish out of order. Subscription abort handles are tracked by ID.

| Limit in [trpc/mod.rs](../crates/server/src/trpc/mod.rs#L54) | Behavior |
|---|---|
| 60 s initial sign-in | Wait for first frame and credential check. Refusal has no request ID and is given time to reach the client. |
| 32 in-flight requests and 128 subscriptions per socket | Admission can fail before a handler runs. Separate [rate limits](../crates/server/src/rate_limits.rs) apply by user and procedure or HTTP route and IP. [Login limits](../crates/server/src/login_limits.rs) are specialized. |
| 30 s request deadline, 60 s for voice and others.joinServer | [run_request](../crates/server/src/trpc/mod.rs#L636) can answer TIMEOUT while mutations and join continue to completion holding their slot. Never infer rollback from timeout. |
| 256 outgoing messages and 8 MiB byte budget | Byte accounting includes the frame being written. Waiting sends have a five-second grace. Overflow can close with 1013 and require reload. |

[Route dispatch](../crates/server/src/trpc/routes.rs#L508) recognizes handshake and join before requiring joined authentication. It checks known method/path combinations and handles presence reporting separately. Most protected calls touch presence and check quota. Voice calls also serialize per member and recheck authentication after waiting. This is distinct from a short lock over a map. Preserve serialization when changing ownership. Long network waits while holding a guard deserve explicit review.

[Join](../crates/server/src/trpc/routes.rs#L1072) validates handshake and server password conditions, records a session, checks credentials and gathers state. Concurrent reads cover categories, channels, public users, roles, emojis, permissions, read states, plugin capability data, prior joins and DMs. Followed threads and visible room snapshots depend on these. The return includes own identity, server identity, public settings and welcome/claim flags. Several plugin fields are placeholders. The reads and event subscriptions have no shared replay cursor. Test changes that occur during this interval.

## Authority and audience

- **Server permission.** [user_can](../crates/server/src/permissions.rs#L20) treats the owner role as universal for server permissions. Other members need a granting role. Administrative queries can separately restrict sensitive fields.
- **Channel permission.** [channel_user_can](../crates/server/src/permissions.rs#L122) rejects missing channels, uses participant membership for DMs, and passes the channel check for public channels. Private channels use owner access, then an explicit user override for each permission, else any granting role. Normally evaluate VIEW_CHANNEL first, then the requested operation. Server-wide permissions and settings can still veto the operation. A moderator move has a narrow voice-specific exception.
- **Event selection.** [Publishers](../crates/server/src/publishers.rs) compute recipients for channel events. [PubSub](../crates/server/src/state.rs) broadcasts through a 1,024-entry Tokio channel. Each [topic stream](../crates/server/src/trpc/routes.rs#L919) first selects topic and audience, then rechecks channel access for specified events. Room delivery checks current membership and move access. Connection delivery can reach only the displaced socket. A lagged broadcast receiver logs and skips events. This is independent of outgoing socket overflow.
- **Revocation.** Check both future calls and already-running subscriptions, producers, consumers, signed assets and attachment reads. On [socket close](../crates/server/src/trpc/mod.rs#L674) mark closed, serialize voice removal, remove the connection and its call if applicable, and publish offline on the last joined connection. Other sessions can survive.
- **Administrative paths.** [roles](../crates/server/src/trpc/roles.rs), [channel administration](../crates/server/src/trpc/channel_admin.rs), [invites](../crates/server/src/trpc/invites.rs), [profile](../crates/server/src/trpc/profile.rs), [account deletion](../crates/server/src/trpc/accounts.rs), [server administration](../crates/server/src/trpc/server_admin.rs) and [inline session and moderation handlers](../crates/server/src/trpc/routes.rs) own different checks. Search both dispatch and handler when changing a permission.

## Durable model

This graph shows logical relationships. Use [SQL migrations and row mappings](rows.md) for field names and the exact constraint in effect. Arrows run from dependent to referenced data. Some edges are logical only.

```mermaid
flowchart LR
  UR[user_roles] --> U[users]
  UR --> R[roles]
  RP[role_permissions] --> R
  CR[channel_role_permissions] --> R
  CR --> C[channels]
  CU[channel_user_permissions] --> C
  CU --> U
  C --> CA[categories]
  DM[direct_messages] --> C
  DM -->|two participants| U
  M[messages] --> U
  M --> C
  M -->|parent or reply target| M
  MR[message_reactions] --> M
  MR --> U
  MF[message_files] --> M
  MF --> F[files]
  U -->|avatar and banner| F
  E[emojis] --> F
  ST[settings] -->|logo| F
  TF[thread_followers] --> M
  TF --> U
  RS[channel_read_states] --> C
  RS --> U
  F -.->|name| Bytes[Storage public directory]
```

**Persistence has three contracts.** [build.rs](../crates/server/build.rs) compiles the journal into the binary. [migrate.rs](../crates/server/src/db/migrate.rs) selects files newer than the latest recorded timestamp, splits on the literal `--> statement-breakpoint` marker, applies the batch transactionally and records whole-file SHA-256 and journal time in `__drizzle_migrations`. Optional `VACUUM INTO` runs before pending migrations. Foreign-key violations are reported after migration. A timestamp cursor does not reapply a rewritten old file. Append migrations.

[Schema conversion](../crates/server/src/schema.rs) maps SQL column names and kinds into JSON keys, including prefixed joins. [Queries](../crates/server/src/queries.rs) and endpoint-specific code shape and filter these rows. The [mapping](rows.md) is neither a DDL generator nor a list of fields safe for public release. Preserve nullability and JSON interpretation across projection changes.

Finally, startup establishes additional invariants outside the journal. [Ownership](../crates/server/src/db/ownership.rs) uses a separate claim record, owner-role protections and transactional transfer. The initial claim is retired separately from the ongoing signing key. [Account purge](../crates/server/src/db/account_deletion.rs) queues disk removals in the transaction, handles DMs and preserves other members' shared replies as standalone messages. [System user handling](../crates/server/src/db/system_user.rs) and [seed data](../crates/server/src/db/seed.rs) also belong in any reconstruction.

## Other state and side effects

| State | Authority and lifetime |
|---|---|
| Session metadata, presence, activity, move grants, transports, producer lists | Process memory. Reconstructed by new connections and joins. Presence mode persists separately in users. |
| Settings | Database row plus selected `[settings]` and `[storage]` entries mirrored to config.ini. Nonempty file values apply on startup. Missing entries are populated. Admin changes rewrite lines and the watcher publishes runtime edits. Server join password stays out of the mirror. |
| Files | Metadata and references in SQLite, bytes under Storage. Temporary registration is in memory. [Cleanup](../crates/server/src/jobs.rs) and [file lifecycles](04-chat.md) matter after partial failures. |
| Soundboard | [soundboard_items](../crates/server/migrations/0047_soundboard_items.sql) stores presets or recorded PCM and an audio revision ID. This data lives in the database. |
| Activity and login records | [Activity writer](../crates/server/src/activity_log.rs) and [join history](../crates/server/src/trpc/routes.rs#L1290) run off the request path. Treat these as sensitive operational records. |

**Scaling consequence.** Multiple replicas with independent in-memory presence, event buses, temporary files and routers would disagree even if they could read the same database. Keep a single authoritative instance unless a design explicitly addresses all four, including session revocation and media placement.
