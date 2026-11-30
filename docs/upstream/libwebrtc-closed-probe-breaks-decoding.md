# Draft issue for livekit/rust-sdks

Not posted. To post: open an issue at https://github.com/livekit/rust-sdks/issues with the
title and body below (the body is everything under "Body").

**Title:** Closing an unnegotiated PeerConnection stops all later receivers in the same
factory from decoding audio

## Body

### Summary

After a `PeerConnection` that has an audio transceiver but was never negotiated (only
`create_offer` was called) is closed, every receiver created later in the same
`PeerConnectionFactory` stops decoding audio. RTP packets still arrive, but
`totalSamplesReceived` stays at 0 and an `NativeAudioStream` on the remote track gets no
frames. Keeping that PeerConnection open, or creating it in a separate factory, avoids
it.

This is the pattern mediasoup-client uses to learn the browser's capabilities (a
throwaway PeerConnection with a `recvonly` audio transceiver, `createOffer`, `close`), so
anyone porting it to the Rust SDK hits it.

### Versions

- `libwebrtc` 0.4.2, `webrtc-sys` 0.3.55 (prebuilt WebRTC from the release)
- Linux x86_64 (kernel 7.3, PipeWire 1.6 with the PulseAudio interface), rustc 1.100.1
- No platform audio device module involved: the default factory, synthetic audio

### Reproduction

One self-contained program (tokio, futures, libwebrtc): two local PeerConnections in the
same factory, a 440 Hz tone from a `NativeAudioSource` on one, a `NativeAudioStream` on
the other's remote track, two seconds per session. It runs the session in a few
scenarios and prints the decoded sample count (`inbound-rtp.totalSamplesReceived`) and
the frames the stream received.

```rust
/// a throwaway PeerConnection with an audio transceiver, as mediasoup-client probes
async fn probe(factory: &PeerConnectionFactory) -> PeerConnection {
    let pc = factory.create_peer_connection(RtcConfiguration::default()).unwrap();

    pc.add_transceiver_for_media(MediaType::Audio, RtpTransceiverInit {
        direction: RtpTransceiverDirection::RecvOnly,
        stream_ids: vec!["s".into()],
        send_encodings: Vec::new(),
    })
    .unwrap();
    let _ = pc.create_offer(OfferOptions::default()).await.unwrap();

    pc
}

// "plain"
let factory = PeerConnectionFactory::default();
session(&factory).await;

// "probe closed first"
let factory = PeerConnectionFactory::default();
probe(&factory).await.close();
session(&factory).await;
```

`session()` creates a sender and a receiver PeerConnection in the given factory,
exchanges ICE candidates and an offer/answer, sends the tone for two seconds and reads
the receiver's stats. The full program (about 220 lines, with all scenarios) is attached
as `loopback.rs`.

### Result

```
plain: 119040 decoded/200 frames
probe closed first: 0 decoded/0 frames
probe kept open: 119520 decoded/200 frames
two sessions, same factory: 119520 decoded/200 frames, then 119520 decoded/200 frames
two sessions, a keeper PC open the whole time: 119520 decoded/200 frames, then 119040 decoded/200 frames
probe in its own factory while the main one exists: 119520 decoded/200 frames, then 119040 decoded/200 frames
fresh factory after a broken one: 119040 decoded/200 frames
```

Only "probe closed first" fails: closing the unnegotiated PeerConnection breaks
decoding for the receiver made afterwards in that factory. Keeping it open, or making
the probe in a separate factory, works, as does a fresh factory afterwards. In the
failing case the receiver's stats show packets received and the connection is
connected; nothing is decoded.

### Expected

Closing a PeerConnection, negotiated or not, does not affect other PeerConnections in the
factory, as in Chrome, where mediasoup-client does exactly this.

### Workaround

Make capability probes in a `PeerConnectionFactory` of their own and drop it afterwards.
