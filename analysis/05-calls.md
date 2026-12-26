# 5 · Call membership, negotiation and recovery

[Atlas](README.md) · [Server](03-server.md) · [Next — media](06-media.md) · [Wire index](routes.md)

## The objects in one call

[Server Voice](../crates/server/src/voice/mod.rs) keeps a WorkerManager, one mediasoup worker, a shared WebRtcServer, a map of voice channel runtimes and temporary move grants. Each [VoiceRuntime](../crates/server/src/voice/runtime.rs) owns a router and room state. Transport, producer and consumer handles keep actual media objects alive. Audit removal callbacks as well as the code that inserts handles.

```mermaid
flowchart LR
  subgraph Alice
    Mic[Mic] --> Send[Send peer]
    Screen[Screen] --> Send
    Sound[Share audio] --> Send
  end
  subgraph Room
    Incoming[A producer transport] --> P1[Audio producer]
    Incoming --> P2[Screen producer]
    Incoming --> P3[Screen audio producer]
    P1 --> C1[B audio consumer]
    P2 --> C2[B screen consumer]
    P3 --> C3[B share audio consumer]
    C1 --> Out[B consumer transport]
    C2 --> Out
    C3 --> Out
  end
  Send -->|WebRTC| Incoming
  Out -->|WebRTC| Receive[B receive peer]
  Receive --> Speaker[Speaker paths]
  Receive --> Picture[Screen view]
```

The graph shows one direction and one receiver. Bob has a separate sending peer, and Alice has a separate receiving peer. A producer represents one track published to the room. A consumer forwards one producer to a particular listener. A router forwards compatible streams. Adding listeners increases consumer count and outgoing bandwidth. For N participants each publishing one microphone and consuming all others, the logical maximum is N × (N − 1) microphone consumers before adding shares.

| Wire kind | RTP media | [Publication permission](../crates/server/src/trpc/voice.rs#L417) | App behavior |
|---|---|---|---|
| `audio` | Audio | Channel SPEAK | Primary outgoing track even if initially muted |
| `video` | Video | Channel WEBCAM and global ENABLE_WEBCAM | Engine has optional Linux camera support. The normal UI sets receive_video false. |
| `screen` | Video | Channel and global SHARE_SCREEN | Screen picture, separately controlled |
| `screen_audio` | Audio | Same as screen | Optional second audio track |
| `external_video`, `external_audio` | Video, audio | Rejected by ordinary produce | Reserved in types. No ordinary app send path. |

Always apply membership and server checks in addition to this table. The server can mark a join muted when SPEAK is absent while still checking SPEAK at produce. The client attempts microphone production on setup. Verify listen-only behavior before promising it.

## Join protocol

The user clicks a voice channel. [ServerView](../crates/app/src/server.rs#L1160) rejects an overlapping private test, busy transition or same-channel join. It leaves the previous call, increments an attempt number, snapshots devices, processing, initial mute, PTT and gain choices, then invokes Voice. A retry reuses these options with `resume_only` set. Current live controls are applied on success.

```mermaid
sequenceDiagram
    participant A as App
    participant V as Voice engine
    participant P as Local WebRTC
    participant T as Session and voice routes
    participant R as Room router
    A->>V: join with channel, attempt and options
    V->>P: Prepare devices or browser capture
    V->>T: voice.join
    T->>R: Add member and publish presence
    T-->>V: Router RTP capabilities
    V->>P: Probe send and receive capabilities
    V->>V: Device.load
    V->>T: createProducerTransport
    T-->>V: Transport ID, ICE and DTLS parameters
    V->>P: Add sendonly mic and create offer
    V->>V: prepare_send
    V->>T: connectProducerTransport on first setup
    V->>P: Apply local offer and obtain mid
    V->>V: complete_send
    V->>P: Apply generated remote answer
    V->>T: produce audio with RTP parameters
    T->>R: Store producer and announce
    V->>T: createConsumerTransport
    V->>T: Subscribe to new, closed and leave events
    T-->>V: Subscription acknowledgements
    V->>P: Wait for send connectivity
    V->>V: Start receive worker
    V-->>A: Voice handle
    V->>T: getProducers from worker
```

- [Server join](../crates/server/src/trpc/voice.rs#L252) checks JOIN_VOICE_CHANNELS, channel JOIN or a move grant, room kind, non-DM status, SPEAK and runtime. A deliberate join can displace an earlier session. Resume-only attempts cannot displace another active device. A move grant is channel-specific and lasts 30 seconds before consumption. The server tracks the owning connection and attempt. The [takeover listener](../crates/app/src/server.rs#L1091) ignores stale attempts and cancels old media without sending a new leave against the replacement.
- [Native join](../crates/voice-engine/src/native.rs#L643) prepares a factory and device module. [Web join](../crates/voice-engine/src/web.rs#L467) resumes an audio context and acquires input during the gesture. Both join the server before media setup. The membership event can precede working media. On failed setup they attempt rollback. [Time budgets](../crates/voice-engine/src/lib.rs#L90) are 25 seconds for setup, 10 for connectivity and 5 for rollback. These are scoped waits, not an overall time limit for a device picker or the initial join RPC.
- [Server creation and connect](../crates/server/src/trpc/voice.rs#L367) use room-owned transports. The [runtime](../crates/server/src/voice/runtime.rs#L500) creates transports on the shared media endpoint and handles replacement and disconnection. [Publication](../crates/server/src/trpc/voice.rs#L429) creates a mediasoup producer, validates any quality layers, stores the handle and announces the member and kind to the room.

## Why the client constructs remote SDP

WebRTC peers expect Session Description Protocol (SDP) offers and answers. The server exchanges structured transport and RTP data. [mediasoup-signaling](../crates/mediasoup-signaling/src/lib.rs) translates between them, allowing the same negotiation logic for both platforms.

| Step | Implementation detail to preserve |
|---|---|
| Discover | [Device::load](../crates/mediasoup-signaling/src/handler.rs#L54) parses separate receive and send probes, normalizes router and native capabilities and intersects them in each direction. Native probes use a separate factory to avoid contaminating real receivers. |
| Match | [ortc.rs](../crates/mediasoup-signaling/src/ortc.rs) matches codecs, header extensions, feedback and payload types. [h264.rs](../crates/mediasoup-signaling/src/h264.rs) handles profile and level compatibility. [js.rs](../crates/mediasoup-signaling/src/js.rs) preserves JavaScript compatibility behavior. |
| Translate | [sdp.rs](../crates/mediasoup-signaling/src/sdp.rs) parses and writes text. [sdp_utils.rs](../crates/mediasoup-signaling/src/sdp_utils.rs) extracts transport, media and encoding details. [remote_sdp.rs](../crates/mediasoup-signaling/src/remote_sdp.rs) tracks media sections, session versions, ICE, DTLS and BUNDLE. |
| Send | [SendHandler](../crates/mediasoup-signaling/src/handler.rs#L177) prepares from a local offer, derives any first DTLS connection, then completes with the negotiated media ID, stream and track IDs and codec options. It yields the remote answer and producer RTP parameters. Compare [native](../crates/voice-engine/src/native.rs#L1448) with [web](../crates/voice-engine/src/web.rs#L1520), including which SDP is read after setLocalDescription. |
| Receive | [RecvHandler](../crates/mediasoup-signaling/src/handler.rs#L365) synthesizes a remote offer from the consumed parameters, then adjusts a locally created answer and supplies DTLS parameters when required. |
| Remove | [Media section lifecycle](../crates/mediasoup-signaling/src/remote_sdp.rs#L787) preserves the first bundled section by disabling it. Receive-side reuse matches media type. Replaying close must not damage a replacement. |

The server [explicitly restores empty extension parameter objects](../crates/server/src/voice/runtime.rs#L846). A JSON serializer refactor, changed insertion order, codec preference or first-mid behavior can break compatibility even if both ends compile. [Fixture tests](../crates/mediasoup-signaling/tests/fixtures.rs) compare capabilities, send, receive, video receive and repeated close with captured examples. Preserve old expected values when diagnosing a difference.

## Receive and recover a remote stream

1. [Recovery::subscribe](../crates/voice-engine/src/recovery.rs#L294) waits for new producer, producer closed and voice leave acknowledgements. It schedules a snapshot. The worker merges that snapshot with live events, filters self and unwanted kinds and keeps one job per key plus discovery.
2. [request](../crates/voice-engine/src/recovery.rs#L341) calls consume with remote member, kind and local receive capabilities. [Server consume](../crates/server/src/trpc/voice.rs#L489) checks room, producer, local transport and compatibility. It returns producer and consumer IDs, RTP parameters, type and quality data. The regular client omits paused, which the server defaults to false.
3. The worker serializes changes to the receiving peer. [Native attach](../crates/voice-engine/src/native.rs#L2302) and [web attach](../crates/voice-engine/src/web.rs#L1952) stage the handler, apply the remote offer, create and complete an answer, connect the consumer transport as needed, apply the local answer and bind the resulting track. Active keys retain the specific producer ID.
4. A late close for an older ID cannot remove the replacement. Leave removes that member's jobs and streams. A missing producer is checked against discovery because NOT_FOUND can also mean missing transport. An announcement during a stale lookup retains one wakeup.
5. [ReceiveSdp](../crates/voice-engine/src/recovery.rs#L71) makes the handler unavailable between accepted offer and completed answer. Do not replay a consume blindly after an accepted offer. Existing media can continue while the failed negotiation is reported.

| Failure scope | Response |
|---|---|
| Whole WebSocket lost | [Reconnect](02-session.md) rebuilds state and can request a resume. |
| Voice join fails | Up to three attempts on eligible transient errors, waits of one and two seconds. [Error classification](../crates/voice-engine/src/lib.rs#L421) excludes server refusal, signaling mismatch, explicit setup timeout and denied devices. |
| Missing remote stream | Up to four concurrent lookup requests, one slot reserved from non-priority work for audio or discovery. Five-second bounded signaling requests, transient retries at 250, 1000 and 3000 ms. Manual retry, dismiss or explicit unsupported-codec/negotiation notice. |
| Local share ends | [Screen-share cleanup](06-media.md) retains unfinished steps independently of the call. |
| Leave or takeover | Cancel recovery and PTT, reset view controls, dispose media. A normal leave also informs the server. A stale session must never tear down the new owner. |

A useful regression has two members join, both publish, one replace a screen while the other continues speaking, a stale close arrive, then both leave and rejoin twice. Verify member counts, producer identities, remote audio, subscription counts and device release, including the case where the sender disappears without a graceful leave.
