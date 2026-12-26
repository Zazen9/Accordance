# 1 · How the system fits together

[Atlas](README.md) · [Next — sessions](02-session.md) · [Source map](sources.md)

Accordance is a self-hosted chat and calling application. One Rust workspace builds a Dioxus application for several renderers and a separate Rust server. A running installation also needs persistent storage and a reachable media endpoint. To understand an operation, first identify which of three paths carries it.

| Path | Examples | What a success proves |
|---|---|---|
| HTTP over HTTPS in deployment | Web bundle, metadata, login, upload, file retrieval, previews | The HTTP handler completed. Login yields a credential, upload yields a temporary identifier. |
| tRPC v11 JSON over WebSocket | Join snapshot, chat mutations, subscriptions, permissions, call and media negotiation | The server processed that request. Some consequences arrive separately on other subscriptions. |
| WebRTC through mediasoup | Individual microphone, screen, share audio and supported video tracks | Media can flow once ICE connectivity, transport encryption, codec and local track handling all work. |

![Runtime map](runtime.svg)

The selective forwarding unit (SFU) receives and forwards media. WebRTC encryption terminates at the SFU on each leg. A message travels through the application server and SQLite. A screen frame travels via WebRTC. A soundboard trigger travels as a room event and each receiving client plays a clip locally. This distinction explains why working chat, voice channel presence and even soundboard playback do not prove that the microphone or direct media port works.

## Compile-time map

Arrows point from caller to dependency. This graph includes first-party workspace edges across feature combinations. Dotted edges are a nested build or a network relation. Third-party edges are selective. See the [root manifest](../Cargo.toml) and individual [package manifests](sources.md).

```mermaid
flowchart TB
  App[app] --> API[accordance-api]
  App --> VE[voice-engine]
  App -->|native renderer| BS[blitz-screen]
  BS --> VE
  API --> RPC[trpc-client]
  VE --> API
  VE --> SDP[mediasoup-signaling]
  VE -->|desktop| SG[speech-gate]
  VE -->|desktop| RU[rustyedge-ultra]
  VE -.->|wasm build script| RN[rnnoise-worklet]
  RN --> SG
  VE -->|desktop| LW[patched libwebrtc and webrtc-sys]
  VE -->|web| Browser[web-sys and browser WebRTC]
  Server[server] --> SQL[SQLx and SQLite]
  Server --> SFU[mediasoup]
  RPC -.->|WebSocket| Server
  API -.->|HTTP| Server
  W[web-voice-check] --> VE
  W --> API
  B[blitz-video] --> API
  B --> BS
  B --> VE
  M[blitz-mp4] --> BS
  M --> VE
```

The server has no workspace dependency on the Rust client DTOs. The interface is the wire format plus database and file compatibility. Code can compile on both sides while disagreeing about a method, audience, field, omission, enum spelling or error code. Preserve [fixtures](../tools/fixtures), migrations and the [protocol inventory](routes.md) when replacing either side.

### Where each decision belongs

| Module | Interface and implementation | What a caller should leave to it |
|---|---|---|
| [app](../crates/app/src/main.rs) | Dioxus state, platform shell and user actions | View lifetime, selection, preferences, retries visible to the member |
| [accordance-api](../crates/accordance-api/src/lib.rs) | Parsed server URL, shared Session, typed methods and event streams | HTTP vs socket, casing, payloads, token renewal. Carries media parameters as JSON. |
| [trpc-client](../crates/trpc-client/src/lib.rs) | One multiplexed connection with typed calls and stream handles | Request IDs, startup errors, keepalive, cancellation and native/browser socket adapters |
| [voice-engine](../crates/voice-engine/src/lib.rs) | Voice, devices, options, tracks, recovery, diagnostics | Device and peer lifetimes, local controls, negotiation ordering, stop and retry |
| [mediasoup-signaling](../crates/mediasoup-signaling/src/handler.rs) | Device capabilities and stateful send/receive handlers | Derive SDP and RTP parameters deterministically without opening devices or sockets |
| [speech-gate](../crates/speech-gate/src/lib.rs), [rustyedge-ultra](../crates/rustyedge-ultra/src/lib.rs), [rnnoise-worklet](../crates/rnnoise-worklet/src/lib.rs) | Shared speech decision, desktop isolation model and freestanding browser audio processor respectively | Bounded frame processing, temporal model state and sample scaling |
| [blitz-screen](../crates/blitz-screen/src/lib.rs) | Latest packed frame to a registered GPU paint source | Reuse textures and convert YUV during drawing |
| [server](../crates/server/src/main.rs) | Axum router, tRPC dispatch, Tokio tasks, data and room runtimes | Authority for identity, membership, permissions, persistence, event distribution and forwarding |

The other three packages are experiments or test clients. The [delivery guide](07-delivery.md) covers them, vendored patches, workflows and the separate static website.

## Two independent platform choices

1. **Renderer** is a feature of [app](../crates/app/Cargo.toml). Plain Cargo defaults to `desktop`, the desktop webview. Packaged desktop selects `--no-default-features --features native` for Dioxus Native/Blitz, with platform encoder features. Web selects `web` and wasm32. Enabling every feature simultaneously obscures which paths actually ship.
2. **Media implementation** follows the compilation target in [voice-engine](../crates/voice-engine/src/lib.rs). Desktop uses libwebrtc even for a webview renderer. Web uses the browser's WebRTC. Linux capture, Windows FFmpeg loading, camera support and the native paint path are further gated. The [screen playback predicate](../crates/app/src/voice.rs#L11) enables in-app viewing on wasm or native without desktop.

Consequently a passing default Linux build gives little evidence about a packaged screen share. A browser can have microphone access while a worklet is unavailable. A machine can encode H.264 in software even when its preferred GPU path is missing. Test the combination that will ship.

## Ownership and lifetime

```mermaid
flowchart LR
  App[App and preferences] --> C[Connection]
  C --> SS[Session clones]
  C --> J[Joined snapshot]
  C --> SV[ServerView]
  SV --> Chat[Chat for a channel]
  SV --> V[Optional Voice]
  Chat --> SS
  V --> SS
  V --> PC[Send and receive peers]
  V --> Capture[Optional share and capture tasks]
  SS --> S[One client socket]
  S -.-> T[Server Session]
  T --> A[Shared AppState]
  A --> P[Presence by member and connection]
  A --> R[Router per voice channel]
  A --> D[Pool and storage]
```

Arrows here mean ownership or use. Many `Session` clones share one client connection. The server's `Session` is a different type. One member can have several server sessions, while a call belongs to a specific connection. A new chat view can appear without ending that call. A new server connection must recreate its subscriptions and reconstruct any call. Closing a share should affect neither the microphone nor membership.

| Identity | Scope | Mistake to avoid |
|---|---|---|
| Server address and server identifier | Saved credentials and server-specific state | Reusing a token or a member ID across servers |
| User ID, connection ID, public session metadata ID | Account, live socket, session list | Disconnecting every device when one view closes |
| Channel ID and message ID | Durable within a server | Assuming a known ID grants visibility |
| Attempt number and active Voice handle | Current join in one view | Applying a late takeover or task result to a replacement |
| Remote member plus stream kind | Desired remote stream | Confusing a replacement producer with the old one |
| Producer, consumer, transport IDs and SDP mid | A particular media negotiation | Treating these as durable user identities or carrying them across a rejoin |

## A single action across layers

When a member clicks Share, [ServerView](../crates/app/src/server.rs#L1400) turns preferences into video options. Voice negotiates on the existing sending peer. The signaling crate computes SDP locally. Session sends RTP parameters to [voice.produce](../crates/server/src/trpc/voice.rs#L429). Server permission checks run before the room installs a producer. A room event prompts each eligible receiver to consume it. An independent update marks the member as sharing. The receiving engine binds the new track to browser playback or a native frame slot. The sidebar, producer registry and visible pixels can therefore disagree temporarily. Diagnose each separately.

Continue with [connection state](02-session.md), [server authority](03-server.md), [chat and files](04-chat.md), [call negotiation](05-calls.md) and [media processing](06-media.md).
