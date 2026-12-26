# 2 · Client state and connection lifecycle

[Atlas](README.md) · [Architecture](01-architecture.md) · [Next — server](03-server.md) · [Route index](routes.md)

## From launch to an interactive view

[main](../crates/app/src/main.rs#L157) chooses the renderer and installs platform integration. [App](../crates/app/src/main.rs#L362) owns a single preferences signal, server list, startup state, optional Connection, reconnect state and voice resume intent. This lets one window change servers without mixing their sessions. Browser startup can derive its server from the page and retain an invite. Check [login.rs](../crates/app/src/login.rs) before assuming the development address is the production default.

```mermaid
sequenceDiagram
    participant A as App
    participant H as HTTP
    participant T as Client Session
    participant S as Server socket
    participant P as Presence and SQLite
    alt Manual sign-in
        A->>H: POST /login
        H->>P: Verify account or register under policy
        H-->>A: API token
    else Resume
        A->>A: Load saved entry for this server
    end
    A->>T: Connect with current credential
    T->>S: Upgrade root and send connectionParams
    S->>P: Check token and current user
    T->>S: Query others.handshake
    S-->>T: handshakeHash, hasPassword, serverVersion
    T->>S: Query others.joinServer with hash
    S->>P: Register connection and load visible state
    S-->>T: Joined snapshot
    T-->>A: Connection
    A->>A: Mount ServerView and start subscriptions
    A->>T: Remember and renew asynchronously
```

This is the successful path. A saved entry skips password login. It still goes through both queries. The handshake hash belongs to this connection. The server can require a separate join password according to settings and history. [The current UI](../crates/app/src/login.rs#L133) returns a denial when `hasPassword` is true. Account passwords and this server-wide requirement are different.

### Credential flow

- [ServerUrl](../crates/accordance-api/src/lib.rs#L30) normalizes the address, requires a supported scheme, excludes embedded credentials, query and fragment, restricts plaintext to recognized local addresses and preserves the trailing slash for socket requests. Use HTTPS/WSS in deployment.
- [POST /login](../crates/server/src/http/login.rs) validates submitted fields, normalizes identity for lookup and applies registration and invite rules for unknown identities. Check default role, invite role, invite usage and initial read markers together when changing registration. The [auth module](../crates/server/src/auth.rs) handles Argon2 password hashes and legacy upgrades. Signed API tokens carry user ID, token version, issue and expiry times. The nominal lifetime is 30 days.
- [Session](../crates/accordance-api/src/lib.rs#L122) shares the current credential between clones. [remember](../crates/app/src/login.rs#L166) saves the current token before attempting renewal, then saves the resulting token. A renewal failure can leave the original valid token in use. On explicit login the app also attempts a browser attachment session. It has a separate lifetime, described in [files](04-chat.md).
- [saved_sign_in.rs](../crates/app/src/saved_sign_in.rs) manages server-specific records, migration from the single-entry format and conditional removal of a rejected token. Desktop uses the OS credential store and supports a private file fallback where configured. Web uses origin-local storage. Treat browser script access and local backups as sensitive. Keep passwords out of preferences, diagnostics, snapshots and examples.
- Startup rejection, request error and transport closure have different meanings. [Failure classification](../crates/app/src/login.rs#L93) distinguishes a refused token from a denied join or unavailable server. A stale response must not erase a newer saved token. Sign-out cancels pending remember work, requests browser session cleanup, drops the current view and forgets the selected sign-in. Switching servers preserves its saved entry.

## What crosses the socket

[protocol.rs](../crates/trpc-client/src/protocol.rs) is the smallest wire specification. [transport.rs](../crates/trpc-client/src/transport.rs) adapts Tokio/Tungstenite and browser WebSocket callbacks. [Client](../crates/trpc-client/src/lib.rs) owns request correlation. [Server dispatch](../crates/server/src/trpc/mod.rs) performs the reciprocal work.

| Stage | Contract |
|---|---|
| Connect | Root URL with `?connectionParams=1`. First text frame uses method `connectionParams` with the credential in its data object. No credential in the address. |
| Request | Numeric client ID, `query`, `mutation` or `subscription` method, params with path and optional input. Omit the input key for no input. Ordinary JSON, no transformer. The [server loop](../crates/server/src/trpc/mod.rs#L427) also accepts an array of requests. |
| Response | Same ID and result of type `data` or a structured error. Void results can omit data. The client tolerates missing type and maps absent data to null. Preserve wire omission in outgoing frames. |
| Subscription | `started` acknowledges registration. Zero or more data frames follow. `subscription.stop` uses the original ID. Handle `stopped`, server errors and closed streams. |
| Keepalive | Plain text PING and PONG in either direction. Server constants use 30 seconds for ping and 10 seconds for pong wait. |
| Errors | Preserve message, code, data and available stage and reason. See [server error shaping](../crates/server/src/trpc/error.rs#L53). An early startup rejection may precede any pending request. Other uncorrelated errors do not belong to an arbitrary call. |

A pending call registers a one-shot sender before awaiting its response. [PendingCall::drop](../crates/trpc-client/src/lib.rs#L251) frees the slot on cancellation. [Subscription::drop](../crates/trpc-client/src/lib.rs#L295) unregisters and signals stop. The routing task demultiplexes by ID, resolves startup or closed state and releases waiting operations. A caller cancelling its future has no guarantee about the outcome of a server write. Socket and subscription channels in this implementation are unbounded. [Capacity recommendations](09-priorities.md) address slow readers.

## Snapshot versus changing state

[Connection](../crates/app/src/main.rs#L77) combines a Session, reference-counted join result and server version. [ServerView](../crates/app/src/server.rs#L332) initializes mutable projections from the snapshot. That snapshot is a point of departure. A later change in a sidebar signal does not rewrite every field of the initial object. The [client projection](../crates/accordance-api/src/types.rs#L204) consumes only part of the join response. Its can method derives global UI permissions from the joined roles and own user. Several fields use Serde defaults for older responses. Connection equality uses snapshot pointer identity, so replacing a snapshot differs from editing a local signal.

| Owner | Inputs | Consequences |
|---|---|---|
| Root App | Startup, close notifications, sign-in, server picker, preferences | Mount or remove the server view, cancel stale work, theme and platform settings |
| ServerView | Joined categories, channels, members, DMs, read state, voice map and event streams | Ordered sidebars, unread counts, dialogs, current View, call controls and notifications |
| [Chat](../crates/app/src/chat.rs#L33) | Active channel, history, new/update/delete subscriptions, draft | Timeline and editor lifetime tied to the selected chat. Details in [chat flow](04-chat.md). |
| [MemberSidebar](../crates/app/src/server.rs#L2610) | Activity reports, recent input, saved presence mode | Member statuses and optional activity. Dynamic mode opts into [desktop discovery](../crates/app/src/member_activity.rs). [Idle monitoring](../crates/app/src/member_idle.rs) can fall back to app activity. |
| [SettingsView](../crates/app/src/settings.rs#L135) | Page choice, preferences, join permissions, admin queries | Personal appearance, audio, alerts and updates, plus server management pages. Server-side checks still decide each operation. |
| Call state in ServerView | Join attempts, presence events, Voice and selected channel | Muting, recovery, share lifecycle, playback and participant display remain independent of chat selection. |

`View` distinguishes text, voice, direct message and settings. Dialog state is separate. [Sidebars](../crates/app/src/sidebars.rs), [appearance](../crates/app/src/appearance.rs), [branding](../crates/app/src/brand.rs), [icons](../crates/app/src/icons.rs) and [main.css](../crates/app/assets/main.css) share display responsibilities. [prefs.rs](../crates/app/src/prefs.rs) handles defaults, upgrades, persistence, theme values and per-server member volumes. A new preference needs a default for existing stores and a decision about when it takes effect.

## Losing a connection

```mermaid
stateDiagram-v2
    [*] --> Loading
    Loading --> Connecting: saved entry
    Loading --> Login: no entry
    Connecting --> Joined: snapshot received
    Connecting --> Login: credential rejected
    Connecting --> Unreachable: retryable startup problem
    Unreachable --> Connecting: retry
    Login --> Joined: sign in succeeds
    Joined --> Backoff: unexpected close
    Backoff --> Joined: fresh join
    Backoff --> Login: cancelled or failed
    Joined --> Login: sign out or kick or ban
    Joined --> Connecting: switch saved server
```

These are conceptual states. The code uses several signals. A close unmounts ServerView and saves eligible call intent. [Backoff](../crates/app/src/main.rs#L91) is 1, 2, 4, 8, 8 seconds. A generation check prevents an older loop from reclaiming the screen. Explicit kick and ban codes 4000 and 4001 bypass normal reconnect. A successful reconnect builds a fresh snapshot then attempts an eligible voice resume. Screen capture needs a new deliberate start. [Stream recovery](05-calls.md) inside an existing call is a separate mechanism.

**Debugging order.** Distinguish failure to load the web bundle, login rejection, connectionParams refusal, handshake denial, snapshot error, a missing subscription acknowledgement and media failure. Check status and error classification without recording private payloads. Use the [route index](routes.md) to compare method and path before inspecting the UI.
