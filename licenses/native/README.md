# Native client notices

## LiveKit WebRTC and FFmpeg

Accordance uses LiveKit's WebRTC binaries. The FFmpeg libraries compiled into
each of the three static archives identify their license as GNU LGPL version
2.1 or later. Each archive's notice includes the FFmpeg license text and the
credits and terms for WebRTC, OpenH264, Opus, libvpx, libaom, dav1d and other
components. Use the notice for the binary you received.

| LiveKit binary | Complete upstream notice |
| --- | --- |
| Linux x86-64 | [linux-x64-release-LICENSE.md](webrtc/linux-x64-release-LICENSE.md) |
| Linux ARM64 | [linux-arm64-release-LICENSE.md](webrtc/linux-arm64-release-LICENSE.md) |
| Windows x86-64 | [win-x64-release-LICENSE.md](webrtc/win-x64-release-LICENSE.md) |

These files reproduce each archive's `LICENSE.md` byte for byte. The
[archive manifest](webrtc-archives.json) records the upstream URL, GitHub
asset ID, archive SHA-256, notice member path and notice SHA-256 for each
binary. For a build using `LK_CUSTOM_WEBRTC`, obtain the generated
`LICENSE.md` from that WebRTC build. [Pinned LiveKit release](https://github.com/livekit/rust-sdks/releases/tag/webrtc-a545de4)

The LiveKit Rust bindings also carry an [Apache-2.0 license](../../vendor/libwebrtc/LICENSE)
and [binding and patch notices](../../vendor/webrtc-sys/NOTICE.md). The
separately packaged FFmpeg shared libraries have their own build configurations
and licenses. [Release-specific findings](../../docs/UPSTREAM-LICENSES.md)

## Blitz and Mozilla

Accordance uses Blitz under its MIT option. All three upstream revisions
provide the same [MIT license text](blitz-MIT.txt).

| Vendored crate | Upstream license at the published crate revision |
| --- | --- |
| blitz-dom 0.2.4 | [0a77560](https://github.com/DioxusLabs/blitz/blob/0a77560e59440d3c6b5f14b673b9c722a08a3d4c/LICENSE-MIT) |
| blitz-paint 0.2.1 | [a1af09c](https://github.com/DioxusLabs/blitz/blob/a1af09c0ce99e488f093743c450e9d3678d7c202/LICENSE-MIT) |
| blitz-shell 0.2.3 | [20ee2f2](https://github.com/DioxusLabs/blitz/blob/20ee2f24b4751fa8b072b6f131b56d089c83467d/LICENSE-MIT) |

The Firefox-derived default stylesheet in blitz-dom carries its own MPL-2.0
notice. The standalone Mozilla Bullet font credits Mozilla and designer
Mats Palmgren. [Vendored assets](../../vendor/blitz-dom/assets/) · [Font provenance](https://bugzilla.mozilla.org/show_bug.cgi?id=1542807)
