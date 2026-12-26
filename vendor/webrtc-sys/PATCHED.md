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

## Private microphone test

Keep the standalone `private_audio` bridge in both factory crates when
updating LiveKit. It runs on a blocking worker with a separate device
module and no peer connection. The transport borrows a bounded mono
buffer from Rust. Stop the device and detach the callback before returning
the buffer. Exercise selected input and output, cancellation and a muted
call with a second listener after any device module change.

## Linux screen capture

Keep the Linux `gio-2.0` pkg-config probe after static WebRTC. The portal
capturer needs its link libraries even in headless test binaries. Verify
with `cargo test --locked -p voice-engine --features vaapi` on Linux.

## Optional Linux CUDA codecs

Accordance removed the upstream NvCodec sample tree and changed `build.rs`
to opt in through `ACCORDANCE_NVCODEC_DIR`. Keep these changes when updating
LiveKit. Run the [private build wrapper](../../tools/with-nvcodec.sh) with
CUDA installed to test the encoder and decoder. Then build normally on
the same machine and verify that the WebRTC archive omits those objects.
See [NVIDIA terms](../../LICSPLIT.md#nvidia) before sharing any build.
