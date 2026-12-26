# Accordance license decisions and redistribution review

Reviewed 2026-12-26. Scope includes the source tree based on `2dca7a1`, the
locked release configurations and selected [v0.2.5 artifacts](https://github.com/Zazen9/Accordance/releases/tag/v0.2.5).
See the [artifact report](docs/UPSTREAM-LICENSES.md) for hashes and inspection limits.

**Keep [MIT](LICENSE) for Accordance-authored work, copyright © 2026 Zazen9.**
Retain all upstream copyrights, license texts and file-specific terms.
A repository license cannot grant rights in third-party components. No single
license clears every build reviewed here.

**Hold further redistribution of the two v0.2.5 Linux AppImages pending review.**
Also resolve the native source and relinking requirements and the NVIDIA
source grant below before relying on these builds or republishing source
archives. This is a technical recommendation. Existing releases, tags,
distribution services and build features have not been changed by this review.

## Review conference

Four AI review roles compared findings and agreed on the source license and
the need for a separate decision for each distributed artifact. None represents
an upstream rights holder. This record provides technical evidence for legal
review and does not certify compliance.

| Review role | Terms represented | Finding agreed in review |
| --- | --- | --- |
| Project and server | MIT, ISC, BSD, Apache-2.0, Unicode, data, fonts, artwork and remaining Cargo terms | Keep MIT for original work. Deliver upstream notices with each relevant copy, including browser downloads and server images. |
| Copyleft and packaging | GPL, LGPL, MPL, AppImage and NSIS | A GPLv3 switch leaves a GPLv2-only dependency unresolved. Verify matching source, replacement and relinking for each artifact. |
| Native dependencies | WebRTC, codec credits, Apache-2.0, Blitz MIT option, Mozilla assets | Match each platform to its actual archive and preserve its notice. All three contain a separate static LGPL FFmpeg. |
| GPU integration | NVIDIA header grants, SDK sample EULA, binary terms | Distinguish the three header grants, eight sample files and FFmpeg’s independent NVENC path. Public terms do not establish permission to post the samples. |

Using an independent GPL tool during a build or placing independent programs
in a container does not automatically put Accordance under GPL. Distributing
a combined work incorporating GPL code can require licensing the whole
combination under a compatible GPL version and providing corresponding source.
Dynamic linking alone does not settle that legal question. Treat direct codec
linkage as a combined work for release planning until counsel confirms otherwise.
Private use and running a server have different consequences from distributing
the client, WebAssembly, source archives, installer or Docker image.
[GPLv2 §§2–3](https://spdx.org/licenses/GPL-2.0-only.html) ·
[GPLv3 §§5–6, 12](https://opensource.org/license/gpl-3.0) ·
[GNU linking guidance](https://www.gnu.org/licenses/gpl-faq.html#GPLStaticVsDynamic)

## Desktop releases

| Distribution | Evidence and obligations |
| --- | --- |
| Linux x64 and ARM64 AppImages v0.2.5 | Both link directly to `libavcodec.so.60`, built with GPL, x264 and x265 enabled. It reports GPL 2 or later and needs `libzvbi.so.0`. Both ZVBI binaries export `vbi_decode_teletext_8301_cni` from [GPLv2-only packet-830.c](https://github.com/zapping-vbi/zvbi/blob/v0.2.42/src/packet-830.c#L3-L17). The ARM64 [package notices](licenses/native/linux-media-v0.2.5.txt) also identify `pdc.c`. The [Apache position](https://www.apache.org/licenses/GPL-compatibility.html) allows Apache-2.0 code in GPLv3 works but identifies incompatibility with GPLv2. Neither GPL version alone resolves this combination without additional rights or a different build. |
| Windows x64 installer v0.2.5 | The six replaceable screen-sharing DLLs come from BtbN. The extracted avcodec reports LGPL 3 or later and enables version 3. Include [LGPLv3](licenses/LGPL-3.0.txt) and [GPLv3](licenses/GPL-3.0.txt), FFmpeg copyright and library notice. The updated installer supplies both files. Verify replacement with an interface-compatible modified library, allow debugging of changes, and provide matching DLL sources, dependencies, patches and build instructions. Capture the exact archive and hash because the [download](packaging/windows/get-ffmpeg.ps1) floats. Retain the [NSIS component terms and LZMA linking exception](https://nsis.sourceforge.io/Docs/AppendixI.html). |
| All three native WebRTC archives | The [per-target notices and digests](licenses/native/README.md) cover LiveKit release `webrtc-a545de4`. Library strings say LGPL 2.1 or later. Chrome FFmpeg configuration headers set GPL, NONFREE and VERSION3 to zero. Provide [LGPL 2.1](licenses/LGPL-2.1.txt) and exact FFmpeg source with changes, plus the application and WebRTC source and/or objects, scripts and tools needed to relink with a modified FFmpeg. Test the relink from a clean checkout and permit debugging. Replacing the external FFmpeg libraries leaves the static copy unchanged. Use the actual generated license for a custom WebRTC build. |

**Linux build recommendation.** Build a pinned FFmpeg without GPL, nonfree,
x264, x265, ZVBI or other incompatible dependencies and verify the complete
linked and bundled library list. The [Linux screen encoder](crates/voice-engine/src/screen/linux.rs)
uses libx264 for software selection and hardware failure. First implement and
test a compatible software path, including CPU-only screen sharing, readability
at 1080p30, hardware fallback and reconnects. Removing x264 alone would break
that behavior. Recheck VA-API and FFmpeg NVENC. An alternative needs documented
compatible grants for every component of the actual linked work.

For AppImages, ship the [runtime notice](licenses/native/appimage-runtime.txt),
its linked library notices and applicable source and relinking materials,
including libfuse. Preserve package copyright files and referenced common
licenses including [GPLv2](licenses/GPL-2.0.txt). The x64 listing lacked
package copyright files and ARM64 lacked the referenced GPLv2 text.

For downloads, provide the corresponding materials alongside the binaries,
with working per-version links, any required installation information and
the applicable source terms. A moving upstream URL or a link to this repository
alone cannot supply missing native sources. Review already distributed
v0.2.5 copies and earlier versions with qualified counsel, preserve evidence,
and provide recipients with corrections and missing materials as appropriate.
A new About page cannot update previously distributed copies.

[LGPL 2.1 §§4, 6](https://spdx.org/licenses/LGPL-2.1-only.html) ·
[LGPL 3 §4](https://opensource.org/license/lgpl-3-0) ·
[FFmpeg distributor guidance](https://ffmpeg.org/legal.html) ·
[FFmpeg build options](https://ffmpeg.org/doxygen/trunk/md_LICENSE.html)

## NVIDIA

This software contains source code provided by NVIDIA Corporation.

- [Three API headers](licenses/native/nvidia.txt) carry “Copyright (c) 2010-2022 NVIDIA Corporation” and MIT-style permission expressly scoped to each header. Preserve each notice and disclaimer.
- The six encoder and decoder files plus `include/Utils/Logger.h` and `include/Utils/NvCodecUtils.h` carry “Copyright 2017-2022 NVIDIA Corporation. All rights reserved.” They refer to the associated EULA. All original headers and notices remain intact.
- All 12 files including the README match [LiveKit webrtc-sys 0.3.55](https://github.com/livekit/rust-sdks/tree/2811b4be194b091868ed83cca0603842179fed36/webrtc-sys/src/nvidia/NvCodec). The [vendored tree](vendor/webrtc-sys/src/nvidia/NvCodec/) has Git tree ID `49c95f21a06947e4dc693bbc473bab7ef692f96a` in v0.2.5 and the audited checkout. The encode API identifies version 12.0. The README points to an [older sample distribution](https://github.com/NVIDIA/video-sdk-samples/blob/aa3544dcea2fe63122e4feb83bf805ea40e58dbe/Samples/LicenseAgreement.pdf). This evidence does not establish which agreement was accepted.

The [NVIDIA archive](https://developer.nvidia.com/video-codec-sdk-archive)
links SDK 12.0 to the [Video Codec SDK agreement](https://developer.nvidia.com/nvidia-video-codec-sdk-license-agreement).
It permits development and modification subject to its terms. Its distribution
grant covers integrated object code for supported NVIDIA GPUs, with written,
enforceable downstream protections at least as restrictive as the agreement.
It also addresses source confidentiality and rights in modifications. The
[DesignWorks terms dated May 10, 2022](https://docs.nvidia.com/PDF/license.pdf)
separately require attribution and added functionality, restrict distribution
to integrated object code and prohibit imposing open-source obligations on
SDK material. Their applicability to these exact samples remains unverified.

**Open issue.** Obtain the original applicable agreement or a written grant
from NVIDIA covering public sample source, modifications and the intended
binary distribution. Confirm any required downstream terms and grant-back
before relying on it. Public availability and attribution alone do not supply
that grant. Counsel should review the existing public history and tags.
Review codec patents separately, including [Cisco’s OpenH264 binary terms](https://www.openh264.org/BINARY_LICENSE.txt).

The [LiveKit build script](vendor/webrtc-sys/build.rs) can compile sample code
on Linux when it finds `cuda.h`, independently of Accordance's media features.
Both v0.2.5 Linux executables have the factory diagnostic for NVENC support
compiled out and lack the sample symbols checked. Windows excludes that
LiveKit path. FFmpeg can still use NVENC independently. Verify each future
build log and binary and keep all source notices regardless of detection.

## Disclosures by component

| Component and use | Retain or provide |
| --- | --- |
| [mediasoup](licenses/mediasoup.txt) server | ISC License. Copyright © 2015, Iñaki Baz Castillo &lt;ibc@aliax.net&gt;, José Luis Millán &lt;jmillan@aliax.net&gt;. Keep the permission and warranty text. |
| [Worker](licenses/worker.txt) in Docker | mediasoup-sys 0.24.1 includes WebRTC-derived BWE/SCTP and hostapd/wpa_supplicant code. The worker file retains notices for these and the five hash-verified Meson inputs libuv, OpenSSL, libsrtp, unordered_dense and FlatBuffers. Audit any overrides and final native libraries. |
| [Signaling ports](crates/mediasoup-signaling/NOTICE) in both clients | Keep the distinct ISC notices for mediasoup-client and h264-profile-level-id and MIT terms for sdp-transform. |
| [nnnoiseless](licenses/nnnoiseless.txt), [Silero VAD](crates/speech-gate/SILERO-LICENSE), [GigaEdge](crates/rustyedge-ultra/weights/LICENSE-GigaEdge.txt) | Include all five BSD credits, conditions and disclaimer for desktop and the web microphone worklet. Keep Silero’s MIT notice with the clients and Giga’s MIT text with desktop weights and test material. |
| [Fonts](crates/app/assets/fonts/) and [OpenMoji](crates/app/assets/openmoji/README.md) | Ship each font copyright and [OFL 1.1](https://openfontlicense.org/open-font-license-official-text/). Respect reserved names for modified fonts. Credit OpenMoji, identify the eight unmodified images and link [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/). Mark adaptations and license them under compatible share-alike terms. |
| [LiveKit](vendor/webrtc-sys/NOTICE.md), [Implib.so](vendor/webrtc-sys/src/lazy_load_deps_for/LICENSE.txt) and [Blitz](licenses/native/README.md) | Preserve the [Apache 2.0 license](vendor/libwebrtc/LICENSE), attribution and NOTICE, mark modified files prominently and maintain the [patch record](vendor/webrtc-sys/PATCHED.md). Use the Blitz MIT option. The [Mozilla stylesheet](vendor/blitz-dom/assets/default.css) is available under MPL 2.0 at the corresponding tag. Confirm the separate Mozilla Bullet OTF grant. Credit Mozilla and designer Mats Palmgren. |
| [Rust registry inventory](licenses/rust.txt) | Each product entry gives a version, declared expression, source URL and numbered notices. For MIT, ISC, BSD, 0BSD, Zlib and Boost, preserve applicable credits, conditions and disclaimers. Follow BSD non-endorsement clauses and mark altered Zlib source. Preserve Apache notices and applicable LLVM exceptions. For OR choose an available option, for AND satisfy every required part. Preserve alternatives such as Blue Oak, Unlicense, CC0 and WTFPL as recorded. |
| MPL 2.0, Unicode and data | Obtain unchanged MPL crate sources from the versioned links in the inventory. Distribute covered files and changes under [MPL 2.0](licenses/supplemental/MPL-2.0.txt), keep notices, and identify matching source locations to recipients. Retain the [Unicode copyright and permission](https://www.unicode.org/license.txt) and include the [CDLA-Permissive-2.0 agreement](https://cdla.dev/permissive-2-0/) for webpki-roots data. |
| Platform assets and software | Steam and the Steam logo are trademarks of Valve Corporation. Verify rights for the [activity icon](crates/app/assets/icons/steam.png) against [Valve’s branding guidelines](https://partner.steamgames.com/doc/marketing/branding). Check platform runtimes, generated assets, Rust standard library notices and codec patent coverage per release. |

The Docker recipe places project and server notices in
`/usr/local/share/accordance/licenses/`. The browser client carries its own
notices. Preserve Debian package notices, common licenses and corresponding
source access for packages conveyed in both platform images. Review the
separate Caddy image if redistributing it.

## Repeat the checks before release

1. Fetch the locked dependencies, then run `python3 tools/rust-notices.py` at the repository root. Review the diff. Seven configurations cover the Linux client and server on x64 and ARM64, Windows x64, browser and audio worklet. The 620 registry versions represent normal dependency trees excluding proc macros. The inventory can include unused alternatives and nested notices. Check generated code, native dependencies, build outputs and any other targets separately.
2. Inspect packages without bundled license files. [Dioxus](https://github.com/DioxusLabs/dioxus/blob/57d6794ad60b949e5bd8aa282f6f8c3dc97a365e/LICENSE-MIT) and [zbus](https://github.com/dbus2/zbus/blob/25876f399b068749c337374505c35e92dc9e5872/LICENSE-MIT) provide matching MIT terms. Supplementary copies include [Taffy](https://github.com/DioxusLabs/taffy/blob/8f30e394106af09dbf131d184e3cff25d20cc207/LICENSE.md), [void](https://github.com/reem/rust-void/blob/master/LICENSE-MIT) and standard license texts. Both sledgehammer packages declare MIT. Confirm any additional author notices missing from their archives. Review [Rust’s standard library terms](https://rust-lang.org/policies/licenses/) for the actual compiler version.
3. Unpack each release. Check library dependencies, exported symbols, embedded configuration strings, archive and license digests, platform notices and matching source downloads. Compare them against [Cargo.lock](Cargo.lock) and [WebRTC digests](licenses/native/webrtc-archives.json). Test replacement and relinking. Record exceptions and permission evidence.
4. Verify **Settings → About → Licenses and credits**, the GitHub README, the packaged website’s Licenses page, installer files and both Docker architectures. Keep the notices available with offline copies. Confirm the release-specific source links actually work before publishing.
