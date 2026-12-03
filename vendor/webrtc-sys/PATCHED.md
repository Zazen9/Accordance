# Native microphone processing

This directory and `vendor/libwebrtc` use the published LiveKit Rust SDK
`webrtc-sys 0.3.55` and `libwebrtc 0.4.2` sources. See their Cargo manifests
and this directory's NOTICE for provenance and licensing.

The peer connection factory accepts a session's microphone settings.
Device tracks pass echo cancellation and noise suppression to WebRTC.
The optional noise gate runs in WebRTC's capture post-processing stage
after echo cancellation and noise suppression. Existing factory constructors
keep their upstream behavior. The patch does not replace the audio device
module or the prebuilt WebRTC library.

When updating LiveKit, reapply the changes to the peer connection factory
in both crates and verify that the WebRTC builder still exposes
`SetCapturePostProcessing`. Test a real microphone call, including echo
cancellation with speakers, mute and rejoining.
